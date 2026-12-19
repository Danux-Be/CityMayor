//! Profil en long des routes : ponts et tunnels.
//!
//! Une route ne suit pas le terrain point par point : sa pente est bornée.
//! Le terrain (plus la surépaisseur de chaussée) donne `h(s)` le long de
//! l'axe ; deux enveloppes bornées en pente l'encadrent :
//!
//! - `haut(s) = max h(s') − g·|s − s'|` passe au-dessus des creux (remblai,
//!   pont) ;
//! - `bas(s) = min h(s') + g·|s − s'|` passe sous les bosses (déblai,
//!   tunnel).
//!
//! Le profil est leur moyenne (elle-même de pente ≤ g) : sur un terrain
//! doux, les deux enveloppes se confondent avec le sol et la route le suit
//! exactement. S'y ajoutent des contraintes dures (tirant d'air au-dessus de
//! l'eau, passage au-dessus d'une autre route), propagées avec la même pente,
//! et les deux bouts sont épinglés au sol (les carrefours restent au niveau
//! des autres routes).

use sim_core::{RoadClass, RoadSpec, World};

use crate::nature::ground_altitude_m;

/// Nature d'un point de route.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Structure {
    #[default]
    Ground,
    Bridge,
    Tunnel,
    /// Travée levante d'un pont (`lift`) : un tablier sans pile, qui monte.
    Lift,
}

/// Espacement maximal des points de profil (m).
pub const PROFILE_STEP_M: f32 = 4.0;
/// Hauteur minimale du tablier au-dessus de l'eau (m).
pub const WATER_CLEARANCE_M: f32 = 7.0;
/// Idem au-dessus d'une rivière en pente : on n'y navigue pas.
pub const STREAM_CLEARANCE_M: f32 = 2.8;
/// Hauteur minimale d'une route qui en enjambe une autre (m, de chaussée
/// à chaussée).
pub const OVERPASS_CLEARANCE_M: f32 = 7.5;
/// Passage inférieur sous une autoroute : de chaussée à chaussée (m), soit
/// environ 5,3 m sous un tablier de 1,2 m.
pub const UNDERPASS_CLEARANCE_M: f32 = 6.5;
/// Pente admise dans la tranchée d'un passage inférieur (m/m) : les
/// bretelles rejoignent l'avenue tout près de l'autoroute.
pub const UNDERPASS_GRADE: f32 = 0.10;
/// Au-delà de cette hauteur au-dessus du sol, la route est un pont ; en
/// dessous de cette profondeur, un tunnel.
const BRIDGE_ABOVE_M: f32 = 4.5;
const TUNNEL_BELOW_M: f32 = 6.0;
/// Longueur minimale d'un tunnel (m) : plus court, c'est une tranchée.
const MIN_TUNNEL_M: f32 = 24.0;

/// Pente maximale (m/m) selon la classe de route.
#[must_use]
pub fn max_grade(spec: RoadSpec) -> f32 {
    match spec.class {
        RoadClass::Highway => 0.045,
        RoadClass::Gravel => 0.09,
        _ => 0.06,
    }
}

/// Rééchantillonne une polyligne (plan) à `PROFILE_STEP_M` au plus.
#[must_use]
pub fn densify(points: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let mut out = Vec::with_capacity(points.len() * 2);
    for w in points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
        let n = (len / PROFILE_STEP_M).ceil().max(1.0) as usize;
        for k in 0..n {
            let t = k as f32 / n as f32;
            out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
        }
    }
    if let Some(last) = points.last() {
        out.push(*last);
    }
    out
}

/// Profil d'une route : points (Y = chaussée) et nature de chaque point.
/// `lift` : surépaisseur de chaussée au sol. `above` : contraintes de
/// passage supérieur `(abscisse, hauteur minimale de chaussée)`.
#[must_use]
pub fn profile(world: &World, plan: &[[f32; 2]], spec: RoadSpec, lift: f32, above: &[(f32, f32)]) -> (Vec<[f32; 3]>, Vec<Structure>) {
    profile_pinned(world, plan, spec, lift, above, [None, None], [0.0, 0.0])
}

/// Comme [`profile`], avec la hauteur imposée aux bouts (`Some`) : une
/// route qui entre dans un rond-point arrive à son niveau. `elevation` :
/// hauteur voulue au-dessus du sol à chaque bout (règles 29), interpolée
/// le long de la route ; zéro, le profil suit le sol.
#[must_use]
pub fn profile_pinned(
    world: &World,
    plan: &[[f32; 2]],
    spec: RoadSpec,
    lift: f32,
    above: &[(f32, f32)],
    ends: [Option<f32>; 2],
    elevation: [f32; 2],
) -> (Vec<[f32; 3]>, Vec<Structure>) {
    profile_under(world, plan, spec, lift, above, &[], ends, elevation)
}

/// Comme [`profile_pinned`], avec des plafonds `below` `(abscisse,
/// hauteur maximale de chaussée)` : la route passe sous une autoroute, en
/// tranchée (pente jusqu'à [`UNDERPASS_GRADE`]).
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn profile_under(
    world: &World,
    plan: &[[f32; 2]],
    spec: RoadSpec,
    lift: f32,
    above: &[(f32, f32)],
    below: &[(f32, f32)],
    ends: [Option<f32>; 2],
    elevation: [f32; 2],
) -> (Vec<[f32; 3]>, Vec<Structure>) {
    let n = plan.len();
    let mut s = Vec::with_capacity(n);
    let mut acc = 0.0;
    for i in 0..n {
        if i > 0 {
            acc += ((plan[i][0] - plan[i - 1][0]).powi(2) + (plan[i][1] - plan[i - 1][1]).powi(2)).sqrt();
        }
        s.push(acc);
    }
    let ground: Vec<f32> = plan.iter().map(|p| ground_altitude_m(world, p[0], p[1])).collect();
    let water_level = sim_core::terrain::WATER_LEVEL_CM as f32 / 100.0;
    // Surface de la rivière en pente ou du lac franchi, au-dessus de 0 m.
    let raised: Vec<Option<f32>> = plan.iter().map(|p| crate::nature::water_level_m(world, p[0], p[1]).filter(|l| *l > water_level)).collect();
    let wet: Vec<bool> = ground.iter().zip(&raised).map(|(g, r)| r.is_some() || *g < water_level + 0.3).collect();
    let level = |i: usize| raised[i].unwrap_or(water_level);
    let along = |i: usize| if acc > 0.0 { s[i] / acc } else { 0.0 };
    let wanted = |i: usize| elevation[0] + (elevation[1] - elevation[0]) * along(i);
    let mut h: Vec<f32> = ground.iter().enumerate().map(|(i, g)| g.max(level(i)) + lift + wanted(i)).collect();
    if let Some(y) = ends[0] {
        h[0] = y;
    }
    if let (Some(y), Some(last)) = (ends[1], h.last_mut()) {
        *last = y;
    }
    let g0 = if below.is_empty() { max_grade(spec) } else { max_grade(spec).max(UNDERPASS_GRADE) };
    // Bouts trop éloignés en hauteur pour la pente admise (terrain plus
    // raide) : la pente s'accroît juste assez pour que les deux bouts
    // restent au sol, sans marche au raccord du tronçon voisin.
    let g = if acc > 0.0 { g0.max((h[n - 1] - h[0]).abs() / acc * 1.02) } else { g0 };

    // Contraintes dures : tirant d'air et passages supérieurs.
    let mut hard: Vec<(f32, f32)> =
        (0..n).filter(|&i| wet[i]).map(|i| (s[i], level(i) + if raised[i].is_some() { STREAM_CLEARANCE_M } else { WATER_CLEARANCE_M })).collect();
    hard.extend_from_slice(above);

    let mut y = vec![0.0f32; n];
    for i in 0..n {
        let (mut high, mut low) = (f32::NEG_INFINITY, f32::INFINITY);
        for j in 0..n {
            let d = (s[i] - s[j]).abs() * g;
            high = high.max(h[j] - d);
            low = low.min(h[j] + d);
        }
        let mut v = (high + low) * 0.5;
        for (sj, min_y) in &hard {
            v = v.max(min_y - (s[i] - sj).abs() * g);
        }
        for (sj, max_y) in below {
            v = v.min(max_y + (s[i] - sj).abs() * g);
        }
        // Bouts épinglés au sol (carrefours, raccords).
        let (from_start, from_end) = (s[i] * g, (acc - s[i]) * g);
        v = v.clamp(h[0] - from_start, h[0] + from_start);
        v = v.clamp(h[n - 1] - from_end, h[n - 1] + from_end);
        y[i] = v;
    }

    let mut kind: Vec<Structure> = (0..n)
        .map(|i| {
            let above_ground = y[i] - (ground[i] + lift);
            if (wet[i] && y[i] > level(i) + 1.0) || above_ground > BRIDGE_ABOVE_M {
                Structure::Bridge
            } else if above_ground < -TUNNEL_BELOW_M {
                Structure::Tunnel
            } else {
                Structure::Ground
            }
        })
        .collect();
    // Tunnels trop courts : tranchée (route au sol, terrain creusé).
    let mut i = 0;
    while i < n {
        if kind[i] != Structure::Tunnel {
            i += 1;
            continue;
        }
        let start = i;
        while i < n && kind[i] == Structure::Tunnel {
            i += 1;
        }
        if s[i - 1] - s[start] < MIN_TUNNEL_M {
            kind[start..i].iter_mut().for_each(|k| *k = Structure::Ground);
        }
    }
    let points = plan.iter().zip(&y).map(|(p, y)| [p[0], *y, p[1]]).collect();
    (points, kind)
}

/// Intersection de deux segments du plan : fractions le long de chacun.
#[must_use]
pub fn cross(a: [f32; 2], b: [f32; 2], c: [f32; 2], d: [f32; 2]) -> Option<(f32, f32)> {
    let r = [b[0] - a[0], b[1] - a[1]];
    let q = [d[0] - c[0], d[1] - c[1]];
    let den = r[0] * q[1] - r[1] * q[0];
    if den.abs() < 1e-9 {
        return None;
    }
    let ac = [c[0] - a[0], c[1] - a[1]];
    let t = (ac[0] * q[1] - ac[1] * q[0]) / den;
    let u = (ac[0] * r[1] - ac[1] * r[0]) / den;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then_some((t, u))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_core::{SimConfig, Terrain};

    #[test]
    fn a_steep_ridge_gets_a_tunnel_and_a_river_a_bridge() {
        // 96 × 16 tuiles : une crête de 40 m au milieu, un fleuve à l'est.
        let (w, h) = (96u32, 16u32);
        let heights = (0..h)
            .flat_map(|_| {
                (0..w).map(|x| {
                    let ridge = (1.0 - ((x as f32 - 30.0) / 8.0).powi(2)).max(0.0) * 4_000.0;
                    let river = if (70..76).contains(&x) { -400.0 } else { 0.0 };
                    (500.0 + ridge + river) as i32
                })
            })
            .collect();
        let world = World::new(SimConfig::default(), 1, Terrain::from_heights(w, h, heights).unwrap());
        let plan = densify(&[[20.0, 64.0], [(w as f32 - 2.0) * 8.0, 64.0]]);
        let (pts, kind) = profile(&world, &plan, RoadSpec::TWO_WAY, 0.08, &[]);
        assert!(kind.contains(&Structure::Tunnel), "la crête est percée");
        assert!(kind.contains(&Structure::Bridge), "le fleuve est franchi");
        let water = sim_core::terrain::WATER_LEVEL_CM as f32 / 100.0;
        for (p, k) in pts.iter().zip(&kind) {
            if ground_altitude_m(&world, p[0], p[2]) < water {
                assert!(*k == Structure::Bridge && p[1] >= water + WATER_CLEARANCE_M - 0.3, "tablier trop bas en {p:?}");
            }
        }
    }

    #[test]
    fn flat_roads_follow_the_ground_and_overpasses_climb() {
        let world = World::new(SimConfig::default(), 1, Terrain::flat(64, 64));
        let plan = densify(&[[20.0, 200.0], [480.0, 200.0]]);
        let (pts, kind) = profile(&world, &plan, RoadSpec::HIGHWAY, 0.08, &[]);
        let g0 = ground_altitude_m(&world, 20.0, 200.0) + 0.08;
        assert!(pts.iter().all(|p| (p[1] - g0).abs() < 1e-3), "route au sol sur terrain plat");
        assert!(kind.iter().all(|k| *k == Structure::Ground));
        // Une rue croisée à mi-longueur : l'autoroute passe au-dessus, en
        // rampes de pente bornée, et redescend au sol aux bouts.
        let (pts, kind) = profile(&world, &plan, RoadSpec::HIGHWAY, 0.08, &[(230.0, g0 + OVERPASS_CLEARANCE_M)]);
        let top = pts.iter().map(|p| p[1]).fold(f32::MIN, f32::max);
        assert!(top >= g0 + OVERPASS_CLEARANCE_M - 0.2, "{top}");
        assert!(kind.contains(&Structure::Bridge));
        assert!((pts[0][1] - g0).abs() < 1e-3 && (pts[pts.len() - 1][1] - g0).abs() < 1e-3);
        for w in pts.windows(2) {
            let run = ((w[1][0] - w[0][0]).powi(2) + (w[1][2] - w[0][2]).powi(2)).sqrt();
            assert!((w[1][1] - w[0][1]).abs() <= run * max_grade(RoadSpec::HIGHWAY) + 1e-3, "pente trop forte");
        }
    }
}

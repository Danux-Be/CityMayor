//! Avions (lot T7, règles 21 et plus) : atterrissages, roulage, escales aux
//! postes de stationnement, décollages. Présentation seulement : les
//! aéroports, leurs pistes et leurs départs viennent de `sim_core::air`.
//!
//! Chaque aéroport en service voit arriver un avion toutes les
//! [`VISUAL_HOUR_S`] secondes divisées par ses départs par heure : une heure
//! de vols se joue en deux minutes, à des vitesses vraies (approche à 3°,
//! roulage, poussée arrière, course au décollage, montée). L'avion se pose,
//! dégage la piste, roule jusqu'à un poste, y reste, recule, roule jusqu'au
//! seuil et décolle ; les postes servent à tour de rôle. À l'aéroport
//! international, on atterrit sur la piste extérieure, on décolle de
//! l'intérieure.
//!
//! Repère d'un aéroport : `r` le long de la piste (à droite de la façade),
//! `f` vers la rue, depuis le milieu de la parcelle (m) ; c'est celui de
//! `sim_core::air` et des modèles de `tools/blender/make_services.py`.

use std::f32::consts::PI;
use std::sync::OnceLock;

use sim_core::World;
use sim_core::air::{AirportClass, AirwayState};

use crate::nature::ground_altitude_m;
use crate::site::PropModel;

/// Modèles (`tools/blender/make_planes.py`).
pub const PLANE_NAMES: [&str; 4] = ["tourisme", "regional", "long_courrier", "cargo"];
pub const LIGHT: usize = 0;
pub const REGIONAL: usize = 1;
pub const LONG_HAUL: usize = 2;
/// Long-courrier cargo (règles 22 : avec un terminal de fret aérien).
pub const CARGO: usize = 3;

/// Modèles embarqués, chargés une fois.
///
/// # Panics
/// Si un `.glb` embarqué est illisible (erreur de build).
#[must_use]
pub fn models() -> &'static [PropModel; 4] {
    static MODELS: OnceLock<[PropModel; 4]> = OnceLock::new();
    MODELS.get_or_init(|| {
        let load = |bytes: &[u8], name: &str| PropModel::from_glb(bytes).unwrap_or_else(|e| panic!("{name} : {e}"));
        [
            load(include_bytes!("../assets/planes/tourisme.glb"), "tourisme"),
            load(include_bytes!("../assets/planes/regional.glb"), "regional"),
            load(include_bytes!("../assets/planes/long_courrier.glb"), "long_courrier"),
            load(include_bytes!("../assets/planes/cargo.glb"), "cargo"),
        ]
    })
}

/// Une heure de vols, à l'écran (s).
pub const VISUAL_HOUR_S: f32 = 120.0;

/// Un avion à dessiner : modèle, position (sous le train principal), cap
/// (0 vers +X, `atan2(dz, dx)`), assiette (positive : nez haut).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlanePose {
    pub kind: usize,
    pub position: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
}

/// Ce qui distingue les avions.
#[derive(Clone, Copy, Debug)]
struct Perf {
    /// Du train principal au nez (m).
    nose_m: f32,
    approach: f32,
    rotate: f32,
    taxi: f32,
    /// Accélération au décollage (m/s²).
    accel: f32,
    /// Pente de montée.
    climb: f32,
}

const PERF: [Perf; 4] = [
    Perf { nose_m: 3.3, approach: 33.0, rotate: 28.0, taxi: 6.0, accel: 2.6, climb: 0.1 },
    Perf { nose_m: 14.1, approach: 58.0, rotate: 45.0, taxi: 9.0, accel: 2.6, climb: 0.09 },
    Perf { nose_m: 31.1, approach: 72.0, rotate: 70.0, taxi: 10.0, accel: 3.4, climb: 0.08 },
    Perf { nose_m: 31.1, approach: 72.0, rotate: 70.0, taxi: 10.0, accel: 3.4, climb: 0.08 },
];

/// Plan de l'aéroport, dans son repère (m) : pistes d'atterrissage et de
/// décollage (`f`), postes (r, `f` du nez), allée devant les postes (`f`),
/// trajet du dégagement de piste à l'allée, de l'allée au seuil.
struct Layout {
    land_f: f32,
    takeoff_f: f32,
    half_length: f32,
    stands: &'static [f32],
    nose_f: f32,
    lane_f: f32,
    /// De la fin de la course à l'atterrissage (r du dégagement) jusqu'à
    /// l'allée, derrière les queues des avions garés.
    exit_in: &'static [[f32; 2]],
    /// De l'allée au seuil (le dernier point est sur la piste de décollage).
    exit_out: &'static [[f32; 2]],
}

fn layout(class: AirportClass) -> Layout {
    match class {
        AirportClass::Airfield => Layout {
            land_f: 26.0 - 48.0,
            takeoff_f: 26.0 - 48.0,
            half_length: 130.0,
            stands: &[-130.0, -112.0],
            nose_f: 8.0,
            lane_f: -8.0,
            exit_in: &[[60.0, -22.0], [60.0, -8.0]],
            exit_out: &[[-90.0, -8.0], [-90.0, -22.0]],
        },
        AirportClass::Regional => Layout {
            land_f: -40.0,
            takeoff_f: -40.0,
            half_length: 250.0,
            stands: &[-93.0, -31.0, 31.0, 93.0],
            nose_f: 38.0,
            lane_f: -8.0,
            exit_in: &[[238.0, -40.0], [238.0, -8.0]],
            exit_out: &[[-238.0, -8.0], [-238.0, -40.0]],
        },
        AirportClass::International => Layout {
            land_f: -130.0,
            takeoff_f: -55.0,
            half_length: 400.0,
            stands: &[-262.0, -187.0, -112.0, -37.0, 37.0, 112.0, 187.0, 262.0],
            nose_f: 90.0,
            lane_f: -18.0,
            exit_in: &[[385.0, -130.0], [385.0, -18.0]],
            exit_out: &[[-385.0, -18.0], [-385.0, -55.0]],
        },
    }
}

/// Trajet (repère de l'aéroport, hauteur au-dessus de la piste) parcouru
/// de `v0` à `v1` à accélération constante ; `back` : en marche arrière ;
/// assiette du début à la fin.
#[derive(Clone, Debug)]
struct Leg {
    points: Vec<[f32; 3]>,
    arc: Vec<f32>,
    v0: f32,
    v1: f32,
    back: bool,
    pitch: (f32, f32),
}

impl Leg {
    fn new(points: Vec<[f32; 3]>, v0: f32, v1: f32) -> Self {
        let mut arc = vec![0.0];
        for w in points.windows(2) {
            let d = ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2) + (w[1][2] - w[0][2]).powi(2)).sqrt();
            arc.push(arc.last().copied().unwrap_or(0.0) + d);
        }
        Self { points, arc, v0, v1, back: false, pitch: (0.0, 0.0) }
    }

    fn length(&self) -> f32 {
        self.arc.last().copied().unwrap_or(0.0)
    }

    fn duration(&self) -> f32 {
        2.0 * self.length() / (self.v0 + self.v1).max(0.1)
    }

    /// Point, direction (plan) et part parcourue à l'instant `t` (s).
    fn at(&self, t: f32) -> ([f32; 3], [f32; 2], f32) {
        let len = self.length().max(1e-3);
        let t = t.clamp(0.0, self.duration());
        let a = (self.v1 * self.v1 - self.v0 * self.v0) / (2.0 * len);
        let s = (self.v0 * t + 0.5 * a * t * t).clamp(0.0, len);
        let k = self.arc.partition_point(|x| *x <= s).clamp(1, self.points.len().max(2) - 1);
        let (p, q) = (self.points[k - 1], self.points[k]);
        let seg = (self.arc[k] - self.arc[k - 1]).max(1e-4);
        let u = ((s - self.arc[k - 1]) / seg).clamp(0.0, 1.0);
        let at = [p[0] + (q[0] - p[0]) * u, p[1] + (q[1] - p[1]) * u, p[2] + (q[2] - p[2]) * u];
        let (dr, df) = (q[0] - p[0], q[1] - p[1]);
        let n = (dr * dr + df * df).sqrt().max(1e-4);
        (at, [dr / n, df / n], s / len)
    }
}

/// Coins arrondis d'une ligne brisée au sol (rayon au plus `radius`).
fn rounded(points: &[[f32; 2]], radius: f32) -> Vec<[f32; 3]> {
    let mut out = Vec::new();
    for (i, p) in points.iter().enumerate() {
        if i == 0 || i + 1 == points.len() {
            out.push([p[0], p[1], 0.0]);
            continue;
        }
        let (a, c) = (points[i - 1], points[i + 1]);
        let (la, lc) = (((p[0] - a[0]).powi(2) + (p[1] - a[1]).powi(2)).sqrt(), ((c[0] - p[0]).powi(2) + (c[1] - p[1]).powi(2)).sqrt());
        let r = radius.min(la * 0.45).min(lc * 0.45);
        if r < 0.5 {
            out.push([p[0], p[1], 0.0]);
            continue;
        }
        let from = [p[0] + (a[0] - p[0]) * r / la, p[1] + (a[1] - p[1]) * r / la];
        let to = [p[0] + (c[0] - p[0]) * r / lc, p[1] + (c[1] - p[1]) * r / lc];
        // Courbe de Bézier quadratique par le coin.
        for k in 0..=6 {
            let t = k as f32 / 6.0;
            let w = [(1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t), t * t];
            out.push([w[0] * from[0] + w[1] * p[0] + w[2] * to[0], w[0] * from[1] + w[1] * p[1] + w[2] * to[1], 0.0]);
        }
    }
    out
}

/// Le cycle d'un avion : d'approche en montée, poste compris.
#[derive(Clone, Debug)]
struct Cycle {
    kind: usize,
    legs: Vec<Leg>,
    /// Après la `park_after`-ième étape : au poste, tant de secondes.
    park_after: usize,
    park_s: f32,
}

impl Cycle {
    fn duration(&self) -> f32 {
        self.legs.iter().map(Leg::duration).sum::<f32>() + self.park_s
    }

    /// Pose dans le repère de l'aéroport : (r, f, hauteur), direction,
    /// assiette.
    fn at(&self, mut t: f32) -> Option<([f32; 3], [f32; 2], f32)> {
        for (i, leg) in self.legs.iter().enumerate() {
            if i == self.park_after {
                if t < self.park_s {
                    let (p, d, _) = self.legs[i - 1].at(f32::MAX);
                    return Some((p, d, 0.0));
                }
                t -= self.park_s;
            }
            let dur = leg.duration();
            if t < dur {
                let (p, d, u) = leg.at(t);
                let d = if leg.back { [-d[0], -d[1]] } else { d };
                return Some((p, d, leg.pitch.0 + (leg.pitch.1 - leg.pitch.0) * u));
            }
            t -= dur;
        }
        None
    }
}

/// Approche (3°) de 3 km, toucher à `touch` m du seuil.
const APPROACH_M: f32 = 3_000.0;
const GLIDE: f32 = 0.0524;
/// Distance de montée avant de disparaître (m).
const CLIMB_OUT_M: f32 = 3_500.0;

/// Cycle d'un avion de `kind` vers le poste `stand` d'un aéroport.
fn cycle(class: AirportClass, kind: usize, stand: f32, park_s: f32) -> Cycle {
    let l = layout(class);
    let p = PERF[kind];
    let (half, land, up) = (l.half_length, l.land_f, l.takeoff_f);
    let touch = -half + half * 0.12;
    let exit = l.exit_in[0][0];
    let deg = PI / 180.0;
    // Approche, arrondi et course : jusqu'à la vitesse de roulage au
    // dégagement.
    let mut approach =
        Leg::new(vec![[touch - APPROACH_M, land, APPROACH_M * GLIDE], [touch - 60.0, land, 60.0 * GLIDE], [touch, land, 0.0]], p.approach, p.approach * 0.92);
    approach.pitch = (2.0 * deg, 4.0 * deg);
    let mut rollout = Leg::new(vec![[touch, land, 0.0], [exit - 20.0, land, 0.0]], p.approach * 0.9, p.taxi);
    rollout.pitch = (3.0 * deg, 0.0);
    // Roulage jusqu'au poste.
    let stand_f = l.nose_f - p.nose_m;
    let mut route: Vec<[f32; 2]> = vec![[exit - 20.0, land]];
    route.extend_from_slice(l.exit_in);
    route.extend([[stand, l.lane_f], [stand, stand_f]]);
    let taxi_in = Leg::new(rounded(&route, 18.0), p.taxi, p.taxi * 0.4);
    // Repoussé jusqu'à l'allée, puis roulage jusqu'au seuil.
    let mut push = Leg::new(vec![[stand, stand_f, 0.0], [stand, l.lane_f, 0.0]], 2.5, 2.5);
    push.back = true;
    let mut out: Vec<[f32; 2]> = vec![[stand, l.lane_f]];
    out.extend_from_slice(l.exit_out);
    let start = l.exit_out.last().copied().unwrap_or([-half, up])[0];
    out.push([start + 15.0, up]);
    let taxi_out = Leg::new(rounded(&out, 18.0), p.taxi, 2.0);
    // Course et montée.
    let roll_m = p.rotate * p.rotate / (2.0 * p.accel);
    let lift = start + 15.0 + roll_m;
    let mut roll = Leg::new(vec![[start + 15.0, up, 0.0], [lift, up, 0.0]], 2.0, p.rotate);
    roll.pitch = (0.0, 2.0 * deg);
    let mut climb = Leg::new(vec![[lift, up, 0.0], [lift + CLIMB_OUT_M, up, CLIMB_OUT_M * p.climb]], p.rotate, p.rotate * 1.6);
    climb.pitch = (9.0 * deg, 8.0 * deg);
    Cycle { kind, legs: vec![approach, rollout, taxi_in, push, taxi_out, roll, climb], park_after: 3, park_s }
}

/// Les vols d'un aéroport.
#[derive(Clone)]
struct Airport {
    /// Milieu de la parcelle, axe `r` (droite) et `f` (avant), altitude de
    /// la piste.
    center: [f32; 2],
    right: [f32; 2],
    front: [f32; 2],
    ground: f32,
    headway_s: f32,
    /// Un cycle par poste et par modèle (dans l'ordre des postes).
    cycles: Vec<Cycle>,
}

impl Airport {
    fn world(&self, p: [f32; 3]) -> [f32; 3] {
        [self.center[0] + self.right[0] * p[0] + self.front[0] * p[1], self.ground + p[2], self.center[1] + self.right[1] * p[0] + self.front[1] * p[1]]
    }

    fn poses(&self, clock: f32, out: &mut Vec<PlanePose>) {
        let n = self.cycles.len();
        if n == 0 || self.headway_s <= 0.0 {
            return;
        }
        let longest = self.cycles.iter().map(Cycle::duration).fold(0.0, f32::max);
        let first = ((clock - longest) / self.headway_s).floor() as i64;
        let last = (clock / self.headway_s).floor() as i64;
        for k in first..=last {
            let c = &self.cycles[k.rem_euclid(n as i64) as usize];
            let Some((p, d, pitch)) = c.at(clock - k as f32 * self.headway_s) else { continue };
            let at = self.world(p);
            let dir = [self.right[0] * d[0] + self.front[0] * d[1], self.right[1] * d[0] + self.front[1] * d[1]];
            out.push(PlanePose { kind: c.kind, position: at, yaw: dir[1].atan2(dir[0]), pitch });
        }
    }
}

/// Les avions de la ville.
#[derive(Debug, Default)]
pub struct Planes {
    key: Option<u64>,
    airports: Vec<Airport>,
    clock_s: f32,
    poses: Vec<PlanePose>,
}

impl std::fmt::Debug for Airport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Airport").field("center", &self.center).field("headway_s", &self.headway_s).finish_non_exhaustive()
    }
}

impl Planes {
    /// Reprend les aéroports s'ils ont changé.
    pub fn refresh(&mut self, world: &World) {
        let Some(airways) = world.airways() else {
            self.airports.clear();
            self.poses.clear();
            return;
        };
        let key = airways.status().iter().fold(world.services().len() as u64 ^ u64::from(world.terrain_revision()) << 32, |h, s| {
            h.wrapping_mul(31).wrapping_add(u64::from(s.airport) << 8 | u64::from(s.departures) << 1 | u64::from(s.state == AirwayState::Running))
        });
        let cargo_on = world
            .freight()
            .is_some_and(|f| f.status().iter().any(|t| t.kind == sim_core::freight::TerminalKind::Air && t.state == sim_core::freight::FreightState::Running));
        let key = key.wrapping_mul(3).wrapping_add(u64::from(cargo_on));
        if self.key == Some(key) {
            return;
        }
        self.key = Some(key);
        self.airports = airways
            .status()
            .iter()
            .filter(|s| s.state == AirwayState::Running && s.departures > 0)
            .filter_map(|s| {
                let service = world.services().iter().find(|x| x.id == s.airport)?;
                let plot = service.plot;
                let (c, fr) = ([plot.center.x.to_f32(), plot.center.y.to_f32()], [plot.front.x.to_f32(), plot.front.y.to_f32()]);
                let right = [-fr[1], fr[0]];
                let headway_s = VISUAL_HOUR_S / s.departures as f32;
                let stands = layout(s.class).stands;
                // Fret aérien (règles 22) : un vol cargo par tour de postes à
                // l'aéroport international ; au régional, les cargos à
                // hélices ressemblent aux autres.
                let cargo = world.freight().is_some_and(|f| {
                    f.status().iter().any(|t| t.kind == sim_core::freight::TerminalKind::Air && t.state == sim_core::freight::FreightState::Running)
                });
                let taxi_s = 90.0;
                let park_s = (stands.len() as f32 * headway_s - 2.0 * taxi_s).clamp(15.0, 240.0);
                let cycles = stands
                    .iter()
                    .enumerate()
                    .map(|(i, r)| {
                        let kind = match s.class {
                            AirportClass::Airfield => LIGHT,
                            AirportClass::Regional => REGIONAL,
                            // Un vol régional sur quatre.
                            AirportClass::International => {
                                if cargo && i % 4 == 1 {
                                    CARGO
                                } else if i % 4 == 3 {
                                    REGIONAL
                                } else {
                                    LONG_HAUL
                                }
                            }
                        };
                        cycle(s.class, kind, *r, park_s)
                    })
                    .collect();
                Some(Airport { center: c, right, front: fr, ground: ground_altitude_m(world, c[0], c[1]), headway_s, cycles })
            })
            .collect();
        self.place();
    }

    /// Avance l'horloge des avions de `dt` secondes.
    pub fn step(&mut self, dt: f32) {
        self.clock_s += dt;
        self.place();
    }

    /// Avions à dessiner.
    #[must_use]
    pub fn poses(&self) -> &[PlanePose] {
        &self.poses
    }

    fn place(&mut self) {
        let mut out = Vec::new();
        for a in &self.airports {
            a.poses(self.clock_s, &mut out);
        }
        self.poses = out;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plane_models_stand_on_their_wheels_nose_ahead() {
        for (k, (model, name)) in models().iter().zip(PLANE_NAMES).enumerate() {
            let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
            for p in &model.positions {
                for i in 0..3 {
                    lo[i] = lo[i].min(p[i]);
                    hi[i] = hi[i].max(p[i]);
                }
            }
            // Roues au sol, nez devant l'origine.
            assert!(lo[1].abs() < 0.05, "{name} : {lo:?}");
            assert!((hi[0] - PERF[k].nose_m).abs() < 1.0, "{name} : nez à {}", hi[0]);
            let length = hi[0] - lo[0];
            let expected = [8.9, 28.2, 61.2, 61.2][k];
            assert!((length - expected).abs() < 1.0, "{name} : {length}");
        }
    }

    #[test]
    fn a_flight_lands_parks_and_takes_off() {
        for class in AirportClass::ALL {
            let l = layout(class);
            let kind = if class == AirportClass::Airfield { LIGHT } else { REGIONAL };
            let c = cycle(class, kind, l.stands[0], 60.0);
            let total = c.duration();
            assert!(total > 120.0 && total < 600.0, "{class:?} : {total}");
            // En approche, haut et loin ; au poste, à l'arrêt sur sa place ;
            // à la fin, haut et loin devant.
            let (p0, ..) = c.at(0.0).unwrap();
            assert!(p0[2] > 100.0 && p0[0] < -l.half_length - 2_000.0);
            let parked: f32 = c.legs[..3].iter().map(Leg::duration).sum::<f32>() + 30.0;
            let (p, _, pitch) = c.at(parked).unwrap();
            assert!((p[0] - l.stands[0]).abs() < 0.5 && (p[1] - (l.nose_f - PERF[kind].nose_m)).abs() < 0.5 && pitch == 0.0, "{class:?} {p:?}");
            let (end, ..) = c.at(total - 0.5).unwrap();
            assert!(end[2] > 200.0 && end[0] > l.half_length + 1_000.0, "{class:?} {end:?}");
            assert!(c.at(total + 1.0).is_none());
            // Au sol, toujours sur la parcelle.
            let (w, d) = class.kind().cells();
            let (hw, hd) = (w as f32 * 4.0, d as f32 * 4.0);
            let mut t = 0.0;
            while t < total {
                let (p, ..) = c.at(t).unwrap();
                if p[2] < 0.01 {
                    assert!(p[0].abs() <= hw + 1.0 && p[1].abs() <= hd + 1.0, "{class:?} à {t} s : {p:?}");
                }
                t += 0.5;
            }
        }
    }

    #[test]
    fn the_demo_airport_has_planes_in_the_air_and_on_the_ground() {
        let mut world = crate::scene::demo_city_with_rules(sim_core::RULES);
        world.tick();
        world.tick();
        let mut planes = Planes::default();
        planes.refresh(&world);
        let mut seen = (false, false);
        for _ in 0..400 {
            planes.step(1.0);
            for p in planes.poses() {
                let ground = ground_altitude_m(&world, p.position[0], p.position[2]);
                if p.position[1] > ground + 50.0 {
                    seen.0 = true;
                } else {
                    seen.1 = true;
                }
            }
        }
        assert!(seen.0 && seen.1, "{seen:?}");
    }
}

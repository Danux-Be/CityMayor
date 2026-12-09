//! Ponts levants (règles 23) : là où un bateau (ferry, navire,
//! porte-conteneurs) passe sous un pont routier, une travée du tablier
//! monte entre quatre pylônes, à la manière du pont Gustave-Flaubert à
//! Rouen. Les ponts ferroviaires, eux, barrent l'eau (`sim_core`).
//!
//! - [`mark`] repère les croisements des trajets sur l'eau avec les ponts
//!   et marque la travée sur le ruban ([`Structure::Lift`]) ;
//! - [`spans`] en tire les travées, [`split`] sort leur tablier du maillage
//!   de la voirie (il monte), [`towers`] et [`counterweights`] dessinent
//!   pylônes et contrepoids (ils descendent quand le tablier monte) ;
//! - [`blocks`] dit si un bateau est dans le passage de la travée : le
//!   viewer lève la travée avant qu'il y arrive et arrête les voitures.
//!
//! Présentation seulement : la simulation ne voit ni travée ni attente.

use sim_core::ferry::SeawayState;
use sim_core::freight::{FreightRoute, FreightState};
use sim_core::transit::LineState;
use sim_core::{SegmentId, World};

use crate::nature::ground_altitude_m;
use crate::profile::Structure;
use crate::roads::{Profile, slab};
use crate::scene::RoadStrip;
use crate::urban::{Layer, UrbanMesh};

/// Demi-longueur d'une travée pour un passage droit (m).
pub const HALF_SPAN_M: f32 = 28.0;
/// Demi-largeur du chenal sous la travée (m) : la travée s'allonge quand le
/// trajet croise le pont en biais.
const CHANNEL_HALF_M: f32 = 20.0;
const MAX_HALF_SPAN_M: f32 = 60.0;
/// Course du tablier (m) : de 7 m à 34 m au-dessus de l'eau.
pub const RAISE_M: f32 = 27.0;
/// Durée d'une montée ou d'une descente (s de jeu).
pub const RISE_S: f32 = 20.0;
/// La travée commence à monter quand un bateau sera dans le passage dans
/// moins de tant de secondes ; les barrières ferment un peu avant.
pub const UP_LEAD_S: f32 = 24.0;
pub const CLOSE_LEAD_S: f32 = 30.0;
/// La travée reste sur le pont, à tant des culées (m).
const END_MARGIN_M: f32 = 6.0;
/// Écart des deux points qui bornent une travée sur le ruban (m).
const CUT_GAP_M: f32 = 0.1;
/// Épaisseur du tablier sous la chaussée (m), comme `roads`.
const DECK_M: f32 = 1.4;
/// Pylônes : demi-longueur (le long de la route), demi-largeur (m), écart
/// au bord du tablier, hauteur au-dessus du tablier levé.
const TOWER_HALF_ALONG_M: f32 = 1.6;
const TOWER_HALF_ACROSS_M: f32 = 1.4;
const TOWER_GAP_M: f32 = 0.8;
const TOWER_ABOVE_M: f32 = 9.0;
const CONCRETE: [f32; 3] = [0.86, 0.85, 0.82];
const STEEL: [f32; 3] = [0.3, 0.32, 0.36];

/// Une travée levante.
#[derive(Clone, Debug, PartialEq)]
pub struct LiftSpan {
    pub segment: SegmentId,
    /// Milieu de la chaussée, tablier baissé.
    pub center: [f32; 3],
    /// Sens de la route (unitaire, plan XZ).
    pub dir: [f32; 2],
    /// Demi-longueur de la travée, bord extérieur (trottoir compris).
    pub half: f32,
    pub reach: f32,
}

impl LiftSpan {
    /// Point du plan XZ en coordonnées de la travée : (le long de la
    /// route, en travers).
    fn local(&self, x: f32, z: f32) -> (f32, f32) {
        let (dx, dz) = (x - self.center[0], z - self.center[2]);
        (dx * self.dir[0] + dz * self.dir[1], -dx * self.dir[1] + dz * self.dir[0])
    }

    fn world(&self, t: f32, l: f32, y: f32) -> [f32; 3] {
        [self.center[0] + self.dir[0] * t - self.dir[1] * l, y, self.center[2] + self.dir[1] * t + self.dir[0] * l]
    }

    /// Bord du pylône le plus proche de la chaussée, en travers (m).
    fn tower_offset(&self) -> f32 {
        self.reach + TOWER_GAP_M + TOWER_HALF_ACROSS_M
    }

    fn tower_top(&self) -> f32 {
        self.center[1] + RAISE_M + TOWER_ABOVE_M
    }
}

fn points(route: &[sim_core::Point]) -> Vec<[f32; 2]> {
    route.iter().map(|p| [p.x.to_f32(), p.y.to_f32()]).collect()
}

/// Trajets des bateaux en service (lignes de ferry, navires des ports,
/// porte-conteneurs), règles 23 et plus.
#[must_use]
pub fn boat_routes(world: &World) -> Vec<Vec<[f32; 2]>> {
    let mut out = Vec::new();
    if !world.bridges_on() {
        return out;
    }
    if let Some(transit) = world.transit() {
        for (i, _) in transit.lines().iter().enumerate().filter(|(_, l)| l.ferry) {
            let Some(status) = transit.status(i) else { continue };
            if let Some(route) = status.route.as_ref().filter(|_| status.state == LineState::Running && status.running > 0) {
                out.push(points(&route.water));
            }
        }
    }
    if let Some(seaways) = world.seaways() {
        out.extend(seaways.status().iter().filter(|s| s.state == SeawayState::Running && s.departures > 0).map(|s| points(&s.route)));
    }
    if let Some(freight) = world.freight() {
        for s in freight.status().iter().filter(|s| s.state == FreightState::Running && s.trips > 0) {
            if let Some(FreightRoute::Water(route)) = &s.route {
                out.push(points(route));
            }
        }
    }
    out
}

/// Empreinte des trajets : la voirie se redessine quand elle change.
#[must_use]
pub fn routes_key(world: &World) -> u32 {
    boat_routes(world).iter().flatten().fold(0u32, |h, p| h.wrapping_mul(0x0100_0193).wrapping_add(p[0].to_bits() ^ p[1].to_bits().rotate_left(11)))
}

fn arcs(points: &[[f32; 3]]) -> Vec<f32> {
    let mut out = Vec::with_capacity(points.len());
    let mut s = 0.0;
    for (i, p) in points.iter().enumerate() {
        if i > 0 {
            s += ((p[0] - points[i - 1][0]).powi(2) + (p[2] - points[i - 1][2]).powi(2)).sqrt();
        }
        out.push(s);
    }
    out
}

/// Marque les travées levantes des rubans : partout où un trajet de bateau
/// croise un pont.
pub fn mark(world: &World, strips: &mut [RoadStrip]) {
    let routes = boat_routes(world);
    if routes.is_empty() {
        return;
    }
    for strip in strips.iter_mut() {
        if strip.ring_center.is_some() || strip.progress < 1.0 || strip.points.len() < 2 {
            continue;
        }
        let arc = arcs(&strip.points);
        // Croisements : abscisse sur le ruban, sinus de l'angle.
        let mut hits: Vec<(f32, f32)> = Vec::new();
        for (w, pair) in strip.points.windows(2).enumerate() {
            if strip.structure[w] != Structure::Bridge || strip.structure[w + 1] != Structure::Bridge {
                continue;
            }
            let (a, b) = ([pair[0][0], pair[0][2]], [pair[1][0], pair[1][2]]);
            let d = [b[0] - a[0], b[1] - a[1]];
            let dl = (d[0] * d[0] + d[1] * d[1]).sqrt().max(1e-6);
            for route in &routes {
                for v in route.windows(2) {
                    let Some((t, _)) = crate::profile::cross(a, b, v[0], v[1]) else { continue };
                    let e = [v[1][0] - v[0][0], v[1][1] - v[0][1]];
                    let el = (e[0] * e[0] + e[1] * e[1]).sqrt().max(1e-6);
                    let sin = ((d[0] * e[1] - d[1] * e[0]) / (dl * el)).abs();
                    hits.push((arc[w] + (arc[w + 1] - arc[w]) * t, sin));
                }
            }
        }
        if hits.is_empty() {
            continue;
        }
        hits.sort_by(|x, y| x.0.total_cmp(&y.0));
        // Croisements proches : une seule travée.
        let mut groups: Vec<Vec<(f32, f32)>> = Vec::new();
        for hit in hits {
            match groups.last_mut() {
                Some(g) if hit.0 - g[g.len() - 1].0 < 2.0 * HALF_SPAN_M => g.push(hit),
                _ => groups.push(vec![hit]),
            }
        }
        let mut cuts: Vec<(f32, f32)> = Vec::new();
        for g in groups {
            let (lo, hi) = (g[0].0, g[g.len() - 1].0);
            let sin = g.iter().map(|h| h.1).fold(1.0f32, f32::min).max(0.3);
            let half = (CHANNEL_HALF_M / sin).clamp(HALF_SPAN_M, MAX_HALF_SPAN_M);
            // Le pont qui porte le croisement.
            let i = arc.partition_point(|s| *s < lo).min(arc.len() - 1);
            let (mut first, mut last) = (i, i);
            while first > 0 && strip.structure[first - 1] == Structure::Bridge {
                first -= 1;
            }
            while last + 1 < arc.len() && strip.structure[last + 1] == Structure::Bridge {
                last += 1;
            }
            let a = (lo - half).max(arc[first] + END_MARGIN_M);
            let b = (hi + half).min(arc[last] - END_MARGIN_M);
            if b - a >= 24.0 {
                cuts.push((a, b));
            }
        }
        if !cuts.is_empty() {
            cut(strip, &arc, &cuts);
        }
    }
}

/// Insère deux points serrés à chaque bout de travée et marque ceux
/// d'entre eux comme [`Structure::Lift`] : la limite tombe pile au bout.
fn cut(strip: &mut RoadStrip, arc: &[f32], spans: &[(f32, f32)]) {
    let mut marks: Vec<f32> = spans.iter().flat_map(|(a, b)| [a - CUT_GAP_M * 0.5, a + CUT_GAP_M * 0.5, b - CUT_GAP_M * 0.5, b + CUT_GAP_M * 0.5]).collect();
    marks.sort_by(f32::total_cmp);
    let mut points = Vec::with_capacity(strip.points.len() + marks.len());
    let mut kinds = Vec::with_capacity(points.capacity());
    let mut at = Vec::with_capacity(points.capacity());
    let mut next = marks.iter().peekable();
    for i in 0..strip.points.len() {
        if i > 0 {
            while let Some(&&s) = next.peek() {
                if s >= arc[i] {
                    break;
                }
                let (p, q) = (strip.points[i - 1], strip.points[i]);
                let t = ((s - arc[i - 1]) / (arc[i] - arc[i - 1]).max(1e-6)).clamp(0.0, 1.0);
                points.push([p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t, p[2] + (q[2] - p[2]) * t]);
                kinds.push(strip.structure[i]);
                at.push(s);
                next.next();
            }
        }
        points.push(strip.points[i]);
        kinds.push(strip.structure[i]);
        at.push(arc[i]);
    }
    for (k, s) in kinds.iter_mut().zip(&at) {
        if spans.iter().any(|(a, b)| s > a && s < b) {
            *k = Structure::Lift;
        }
    }
    strip.points = points;
    strip.structure = kinds;
}

/// Travées des rubans de [`crate::scene::roads`] (même ordre que les
/// segments).
#[must_use]
pub fn spans(world: &World, strips: &[RoadStrip]) -> Vec<LiftSpan> {
    if !strips.iter().any(|s| s.structure.contains(&Structure::Lift)) {
        return Vec::new();
    }
    let segments: Vec<SegmentId> =
        world.roads().segments().filter(|(id, s)| world.roads().segment_polyline(*id, s.curve.suggested_steps()).is_some()).map(|(id, _)| id).collect();
    let mut out = Vec::new();
    for (strip, segment) in strips.iter().zip(segments) {
        let arc = arcs(&strip.points);
        let reach = Profile::of(strip.spec).reach();
        let mut i = 0;
        while i < strip.points.len() {
            if strip.structure[i] != Structure::Lift {
                i += 1;
                continue;
            }
            let first = i;
            while i + 1 < strip.points.len() && strip.structure[i + 1] == Structure::Lift {
                i += 1;
            }
            let last = i;
            i += 1;
            // Bornes : au milieu des deux points serrés.
            let a = if first > 0 { (arc[first - 1] + arc[first]) * 0.5 } else { arc[first] };
            let b = if last + 1 < arc.len() { (arc[last] + arc[last + 1]) * 0.5 } else { arc[last] };
            let (p, q) = (strip.points[first], strip.points[last]);
            let d = [q[0] - p[0], q[2] - p[2]];
            let l = (d[0] * d[0] + d[1] * d[1]).sqrt().max(1e-6);
            let mid = (a + b) * 0.5;
            let k = arc.partition_point(|s| *s < mid).clamp(1, arc.len() - 1);
            let t = ((mid - arc[k - 1]) / (arc[k] - arc[k - 1]).max(1e-6)).clamp(0.0, 1.0);
            let (u, v) = (strip.points[k - 1], strip.points[k]);
            let center = [u[0] + (v[0] - u[0]) * t, u[1] + (v[1] - u[1]) * t, u[2] + (v[2] - u[2]) * t];
            out.push(LiftSpan { segment, center, dir: [d[0] / l, d[1] / l], half: (b - a) * 0.5, reach });
        }
    }
    out
}

/// Sort du maillage de la voirie les triangles du tablier de chaque
/// travée : ils iront chacun dans un maillage qui monte.
#[must_use]
pub fn split(mesh: UrbanMesh, spans: &[LiftSpan]) -> (UrbanMesh, Vec<UrbanMesh>) {
    let mut decks: Vec<UrbanMesh> = spans.iter().map(|_| UrbanMesh::default()).collect();
    if spans.is_empty() {
        return (mesh, decks);
    }
    let mut maps: Vec<std::collections::HashMap<u32, u32>> = spans.iter().map(|_| std::collections::HashMap::new()).collect();
    let mut kept = Vec::with_capacity(mesh.indices.len());
    for tri in mesh.indices.chunks_exact(3) {
        let c = tri.iter().fold([0.0f32; 3], |acc, &i| {
            let p = mesh.positions[i as usize];
            [acc[0] + p[0] / 3.0, acc[1] + p[1] / 3.0, acc[2] + p[2] / 3.0]
        });
        let inside = spans.iter().position(|span| {
            let (t, l) = span.local(c[0], c[2]);
            t.abs() < span.half - 0.02 && l.abs() < span.reach + 0.6 && c[1] > span.center[1] - DECK_M - 0.6 && c[1] < span.center[1] + 3.0
        });
        let Some(k) = inside else {
            kept.extend_from_slice(tri);
            continue;
        };
        let deck = &mut decks[k];
        for &i in tri {
            let j = *maps[k].entry(i).or_insert_with(|| {
                let i = i as usize;
                deck.positions.push(mesh.positions[i]);
                deck.normals.push(mesh.normals[i]);
                deck.uvs.push(mesh.uvs[i]);
                deck.colors.push(mesh.colors[i]);
                (deck.positions.len() - 1) as u32
            });
            deck.indices.push(j);
        }
    }
    for (deck, span) in decks.iter_mut().zip(spans) {
        // Faces des bouts de la travée.
        for end in [-1.0f32, 1.0] {
            deck_end(deck, span, end * (span.half - 0.05), end);
        }
    }
    let mut mesh = mesh;
    mesh.indices = kept;
    (mesh, decks)
}

/// Tranche du tablier à l'abscisse `t` de la travée, tournée vers `facing`
/// (+1 : vers les `t` croissants).
fn deck_end(mesh: &mut UrbanMesh, span: &LiftSpan, t: f32, facing: f32) {
    let (y0, y1) = (span.center[1] - DECK_M, span.center[1] + 1.15);
    let r = span.reach;
    let quad = [span.world(t, -r, y0), span.world(t, r, y0), span.world(t, r, y1), span.world(t, -r, y1)];
    let out = [span.dir[0] * facing, 0.0, span.dir[1] * facing];
    let [um, vm] = Layer::Concrete.size_m();
    let (w, h) = (2.0 * r, y1 - y0);
    mesh.polygon(&quad, &[[0.0, 0.0], [w / um, 0.0], [w / um, h / vm], [0.0, h / vm]], Layer::Concrete, [0.78, 0.77, 0.74], out);
}

/// Pylônes (quatre, deux à chaque bout) sur leurs socles, rails de
/// guidage du tablier, salles des machines bardées d'acier, deux portiques
/// au-dessus de la route ; et les tranches du pont fixe face à la travée.
#[must_use]
pub fn towers(world: &World, span: &LiftSpan) -> UrbanMesh {
    let mut mesh = UrbanMesh::default();
    let top = span.tower_top();
    let deck = span.center[1];
    let across = [-span.dir[1], span.dir[0]];
    let cladding = [0.42, 0.52, 0.62];
    for end in [-1.0f32, 1.0] {
        let t = end * span.half;
        deck_end(&mut mesh, span, t + end * 0.05, -end);
        for side in [-1.0f32, 1.0] {
            let o = side * span.tower_offset();
            let foot = span.world(t, o, 0.0);
            let bottom = ground_altitude_m(world, foot[0], foot[2]).min(deck - DECK_M) - 1.0;
            // Socle : plus large, jusque sous le tablier.
            let plinth = deck - DECK_M - 0.4;
            slab(
                &mut mesh,
                span.world(t, o, (bottom + plinth) * 0.5),
                span.dir,
                TOWER_HALF_ALONG_M + 0.7,
                (plinth - bottom) * 0.5,
                TOWER_HALF_ACROSS_M + 0.6,
                Layer::Concrete,
                [0.74, 0.73, 0.7],
            );
            // Fût.
            slab(
                &mut mesh,
                span.world(t, o, (plinth + top) * 0.5),
                span.dir,
                TOWER_HALF_ALONG_M,
                (top - plinth) * 0.5,
                TOWER_HALF_ACROSS_M,
                Layer::Concrete,
                CONCRETE,
            );
            // Rail de guidage sur la face qui regarde la chaussée.
            let rail = span.world(t, o - side * (TOWER_HALF_ACROSS_M + 0.12), (deck - DECK_M + top - 2.0) * 0.5);
            slab(&mut mesh, rail, span.dir, 0.35, (top - 2.0 - deck + DECK_M) * 0.5, 0.12, Layer::Concrete, STEEL);
            // Salle des machines, toit en débord.
            let room = span.world(t, o, top + 2.0);
            slab(&mut mesh, room, span.dir, TOWER_HALF_ALONG_M + 0.5, 2.0, TOWER_HALF_ACROSS_M + 0.7, Layer::Concrete, cladding);
            slab(
                &mut mesh,
                span.world(t, o, top + 4.2),
                span.dir,
                TOWER_HALF_ALONG_M + 0.8,
                0.2,
                TOWER_HALF_ACROSS_M + 1.0,
                Layer::Concrete,
                [0.3, 0.33, 0.37],
            );
        }
        // Portiques au-dessus de la route : en tête, et juste au-dessus du
        // tablier levé.
        for (y, h) in [(top - 1.2, 1.2), (deck + RAISE_M + 3.2, 0.7)] {
            slab(&mut mesh, span.world(t, 0.0, y), across, span.tower_offset(), h, TOWER_HALF_ALONG_M * 0.8, Layer::Concrete, CONCRETE);
        }
    }
    mesh
}

/// Contrepoids des quatre pylônes, tablier baissé (en haut) : ils
/// descendent de [`RAISE_M`] quand le tablier monte.
#[must_use]
pub fn counterweights(span: &LiftSpan) -> UrbanMesh {
    let mut mesh = UrbanMesh::default();
    let y = span.tower_top() - 6.0;
    for end in [-1.0f32, 1.0] {
        for side in [-1.0f32, 1.0] {
            let c = span.world(end * span.half, side * (span.tower_offset() + TOWER_HALF_ACROSS_M + 0.5), y);
            slab(&mut mesh, c, span.dir, TOWER_HALF_ALONG_M * 0.85, 3.0, 0.5, Layer::Concrete, STEEL);
        }
    }
    mesh
}

/// Un pas de `dt` secondes de jeu d'une travée à la hauteur `raise` (0 :
/// baissée, 1 : levée), un bateau attendu dans `need` secondes : nouvelle
/// hauteur, barrières fermées ?
#[must_use]
pub fn step(raise: f32, need: Option<f32>, dt: f32) -> (f32, bool) {
    let up = need.is_some_and(|t| t <= UP_LEAD_S);
    let rate = dt / RISE_S;
    let raise = if up { (raise + rate).min(1.0) } else { (raise - rate).max(0.0) };
    (raise, need.is_some() || raise > 0.0)
}

/// La coque d'un bateau (milieu `p`, cap `yaw`, demi-longueur
/// `half_len`) passe-t-elle à moins de `margin` mètres de l'emprise de la
/// travée ?
#[must_use]
pub fn blocks(span: &LiftSpan, p: [f32; 3], yaw: f32, half_len: f32, margin: f32) -> bool {
    let (sin, cos) = yaw.sin_cos();
    let n = (half_len / 2.0).ceil().max(1.0) as i32;
    (-n..=n).any(|k| {
        let f = half_len * k as f32 / n as f32;
        let (t, l) = span.local(p[0] + cos * f, p[2] + sin * f);
        t.abs() < span.half + margin && l.abs() < span.reach + margin
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demo() -> World {
        let mut world = crate::scene::demo_city();
        world.tick();
        world
    }

    #[test]
    fn boats_lift_the_bridges_they_pass_under() {
        let world = demo();
        let strips = crate::scene::roads(&world);
        let spans = spans(&world, &strips);
        // Le porte-conteneurs passe sous l'autoroute, le navire sous le
        // boulevard et l'autoroute.
        assert_eq!(spans.len(), 2, "{spans:?}");
        let roads = world.roads();
        let classes: Vec<_> = spans.iter().map(|s| roads.segment(s.segment).unwrap().spec.class).collect();
        assert!(classes.contains(&sim_core::RoadClass::Highway) && classes.contains(&sim_core::RoadClass::Boulevard), "{classes:?}");
        for s in &spans {
            assert!(s.half >= HALF_SPAN_M - 0.5 && s.half <= MAX_HALF_SPAN_M, "{s:?}");
            // Au-dessus de l'eau, tablier à 7 m.
            let water = crate::nature::water_level_m(&world, s.center[0], s.center[2]).unwrap();
            assert!(s.center[1] - water > 6.0, "{s:?} {water}");
        }
        let mesh = crate::roads::road_mesh(&world, &strips);
        let before = mesh.indices.len();
        let (rest, decks) = split(mesh, &spans);
        assert!(rest.is_sane());
        for deck in &decks {
            assert!(deck.is_sane() && deck.indices.len() > 300, "{}", deck.indices.len());
            // Rien sous le tablier : pas de pile dans le chenal.
            assert!(deck.positions.iter().all(|p| p[1] > 4.0), "pile sous la travée");
        }
        assert_eq!(rest.indices.len() + decks.iter().map(|d| d.indices.len() - 12).sum::<usize>(), before);
        for s in &spans {
            assert!(towers(&world, s).is_sane() && counterweights(s).is_sane());
        }
    }

    /// Deux heures de jeu, pas d'un quart de seconde : chaque fois qu'un
    /// bateau est sous une travée, elle est en haut.
    #[test]
    fn no_boat_meets_a_lowered_deck() {
        let world = demo();
        let spans = spans(&world, &crate::scene::roads(&world));
        let mut boats = crate::boats::Boats::default();
        boats.refresh(&world);
        let halves: Vec<f32> = (0..6).map(crate::boats::half_length).collect();
        let mut raise = vec![0.0f32; spans.len()];
        let (mut passages, mut up_time) = (0, 0.0);
        let dt = 0.25;
        for _ in 0..(7_200.0 / dt) as usize {
            boats.step(dt);
            for ((r, need), span) in raise.iter_mut().zip(boats.lift_needs(&spans, CLOSE_LEAD_S)).zip(&spans) {
                *r = step(*r, need, dt).0;
                if *r > 0.0 {
                    up_time += dt;
                }
                for b in boats.poses() {
                    // Coque au-dessus de l'emprise du pont.
                    if blocks(span, b.position, b.yaw, halves[b.kind], 0.0) {
                        assert!(*r >= 1.0, "bateau {} sous la travée {:?} à {r}", b.kind, span.segment);
                        passages += 1;
                    }
                }
            }
        }
        assert!(passages > 0, "aucun bateau sous les travées");
        // La travée ne reste pas levée tout le temps.
        assert!(up_time < 0.5 * 7_200.0 * spans.len() as f32, "{up_time}");
    }
}

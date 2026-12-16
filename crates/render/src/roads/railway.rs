#![cfg_attr(not(feature = "viewer"), allow(dead_code))]
//! Voies ferrées (lot T4) : profil en long (viaducs, ponts, rampes),
//! ballast, traverses, rails, caténaire, passages à niveau. Les trains
//! (`trains.rs`) suivent les mêmes voies ([`Track`]).
//!
//! Métro (lot T5) : même voie, sans caténaire (troisième rail) ; les voies
//! souterraines suivent le relief à `TUNNEL_DEPTH_M` sous le sol et
//! remontent en tranchée ouverte (rampe, portail) là où elles rejoignent une
//! voie de surface. La vue souterraine ([`underground_overlay`]) les montre
//! à travers le sol.

use sim_core::metro::{PLATFORM_HALF_M, TUNNEL_DEPTH_M};
use sim_core::rail::{RailNetwork, STATION_SPACING_M, STATION_STUB_M, TRACK_SPACING_M, VIADUCT_HEIGHT_M};
use sim_core::{RoadSpec, World};

use super::{Path, UP, offset, structure_runs, structures};
use crate::nature::ground_altitude_m;
use crate::profile::{Structure, profile_pinned};
use crate::urban::{Layer, UrbanMesh};

/// Dessus du rail au-dessus du profil (ballast, traverse, rail ; m).
pub const RAIL_TOP_M: f32 = 0.42;
/// Fil de contact au-dessus du rail (m, `make_train.py`).
pub const WIRE_Z_M: f32 = 6.2;
/// Profil au-dessus du sol (comme les routes).
const LIFT_M: f32 = 0.08;
/// La voie descend au niveau de la route sur cette longueur avant un
/// passage à niveau (m).
const DIP_M: f32 = 30.0;
/// Pas des points de profil (m).
const STEP_M: f32 = 4.0;
/// Écartement des rails : demi-distance entre leurs axes (m).
const GAUGE_HALF_M: f32 = 0.75;
/// Pas des traverses, des poteaux de caténaire (m).
const SLEEPER_STEP_M: f32 = 0.9;
const MAST_STEP_M: f32 = 55.0;

/// Rampe d'une voie de métro souterraine (m) : de la surface à
/// `TUNNEL_DEPTH_M` ; tranchée ouverte jusqu'à `PORTAL_DEPTH_M`, puis
/// portail et tunnel.
pub const RAMP_M: f32 = 150.0;
const PORTAL_DEPTH_M: f32 = 7.5;

const BALLAST: [f32; 3] = [0.52, 0.49, 0.45];
const SLEEPER: [f32; 3] = [0.58, 0.57, 0.55];
const STEEL: [f32; 3] = [0.42, 0.4, 0.38];
const MAST: [f32; 3] = [0.36, 0.38, 0.4];
const WIRE: [f32; 3] = [0.15, 0.15, 0.16];

/// Une voie (tronçon de double voie) telle que le rendu la montre.
#[derive(Clone, Debug)]
pub(crate) struct Track {
    pub segment: u32,
    /// Axe ; `y` : dessus des rails.
    pub(crate) path: Path,
    /// Axe ; `y` : profil (dessus du tablier, du sol).
    bed: Path,
    kinds: Vec<Structure>,
    /// Voie à quai : abscisses de l'emprise de la gare le long de l'axe.
    pub station: Option<(f32, f32)>,
    /// Passages à niveau : abscisse, demi-largeur de la route.
    crossings: Vec<(f32, f32)>,
    /// Voie de métro : pas de caténaire.
    pub metro: bool,
    /// Voie de métro souterraine.
    pub underground: bool,
}

impl Track {
    #[must_use]
    pub fn length(&self) -> f32 {
        self.path.length()
    }

    /// Demi-entraxe des deux voies à l'abscisse `s` : élargi le long du
    /// quai d'une gare.
    #[must_use]
    pub fn half_spacing(&self, s: f32) -> f32 {
        let normal = TRACK_SPACING_M * 0.5;
        let Some((a, b)) = self.station else { return normal };
        let wide = STATION_SPACING_M * 0.5;
        let d = if s < a { a - s } else { (s - b).max(0.0) };
        let t = (d / (STATION_STUB_M as f32 - 2.0)).clamp(0.0, 1.0);
        let t = t * t * (3.0 - 2.0 * t);
        wide + (normal - wide) * t
    }

    /// Dessus du rail de la voie de droite à l'abscisse `s`, pour un train
    /// qui roule de `a` vers `b` (`forward`) ou l'inverse.
    #[must_use]
    pub fn rail_at(&self, s: f32, forward: bool) -> [f32; 3] {
        let (p, n) = self.path.at(s.clamp(0.0, self.length()));
        offset(p, n, if forward { self.half_spacing(s) } else { -self.half_spacing(s) }, 0.0)
    }

    /// Abscisse la plus proche de `p` (plan).
    #[must_use]
    pub fn project(&self, p: [f32; 2]) -> f32 {
        let steps = (self.length() / 1.0).ceil().max(1.0) as usize;
        (0..=steps)
            .map(|k| self.length() * k as f32 / steps as f32)
            .min_by(|a, b| {
                let d = |s: f32| {
                    let (q, _) = self.path.at(s);
                    (q[0] - p[0]).powi(2) + (q[2] - p[1]).powi(2)
                };
                d(*a).total_cmp(&d(*b))
            })
            .unwrap_or(0.0)
    }

    /// Abscisse dans un tunnel (sous le sol, hors de la tranchée) ?
    #[must_use]
    pub fn in_tunnel(&self, s: f32) -> bool {
        let i = self.bed.arc.partition_point(|&a| a < s).min(self.kinds.len().saturating_sub(1));
        self.kinds.get(i).is_some_and(|k| *k == Structure::Tunnel)
    }

    fn in_station(&self, s: f32) -> bool {
        self.station.is_some_and(|(a, b)| s > a + 1.0 && s < b - 1.0)
    }

    fn near_crossing(&self, s: f32, margin: f32) -> bool {
        self.crossings.iter().any(|(c, half)| (s - c).abs() < half + margin)
    }
}

/// Voies de la ville, dans l'ordre des tronçons.
#[must_use]
pub(crate) fn tracks(world: &World) -> Vec<Track> {
    world.rails().map_or_else(Vec::new, |rails| net_tracks(world, rails, false))
}

/// Voies du métro (règles 19 et plus), dans l'ordre des tronçons.
#[must_use]
pub(crate) fn metro_tracks(world: &World) -> Vec<Track> {
    world.metro().map_or_else(Vec::new, |metro| net_tracks(world, metro, true))
}

/// Tranchées des rampes du métro, pour creuser le sol (`RoadCarve::
/// with_trenches`) : axe au pied du ballast, demi-largeur entre les murs.
#[must_use]
pub(crate) fn metro_trenches(world: &World) -> Vec<(Vec<[f32; 3]>, f32)> {
    let mut out = Vec::new();
    for track in metro_tracks(world).iter().filter(|t| t.underground) {
        for (kind, a, b) in structure_runs(&track.bed, &track.kinds) {
            if kind != Structure::Ground || b - a < 1.0 {
                continue;
            }
            let points = track.bed.stations(a, b).into_iter().map(|(p, _, _)| [p[0], p[1] - 0.6, p[2]]).collect();
            out.push((points, TRACK_SPACING_M * 0.5 + 3.4));
        }
    }
    out
}

/// Un nœud de surface qui touche une voie souterraine : une rampe y monte.
fn ramp_node(net: &RailNetwork, n: u32) -> bool {
    let next = net.neighbors(n);
    next.iter().any(|(s, _)| net.segment(*s).is_some_and(|g| g.underground)) && !next.iter().all(|(s, _)| net.segment(*s).is_some_and(|g| g.underground))
}

/// Enfoncement sous le sol (m) à l'abscisse `s` d'une voie souterraine de
/// longueur `length` : rampe douce depuis chaque bout de surface, plus
/// raide sur un tronçon court (le bout profond reste à `TUNNEL_DEPTH_M`).
#[must_use]
pub fn tunnel_depth(s: f32, length: f32, ramps: [bool; 2]) -> f32 {
    let count = ramps.iter().filter(|r| **r).count().max(1) as f32;
    let span = RAMP_M.min(length / count).max(1.0);
    let ramp = |d: f32| {
        let t = (d / span).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let a = if ramps[0] { ramp(s) } else { 1.0 };
    let b = if ramps[1] { ramp(length - s) } else { 1.0 };
    TUNNEL_DEPTH_M * a.min(b)
}

fn net_tracks(world: &World, rails: &RailNetwork, metro: bool) -> Vec<Track> {
    let ground = |p: [f32; 2]| {
        let g = ground_altitude_m(world, p[0], p[1]);
        crate::nature::water_level_m(world, p[0], p[1]).map_or(g, |w| g.max(w))
    };
    let pos = |n: u32| rails.node(n).map_or([0.0; 2], |n| [n.pos.x.to_f32(), n.pos.y.to_f32()]);
    // Hauteur des nœuds : en viaduc si toutes ses voies le sont.
    let node_height = |n: u32| {
        let next = rails.neighbors(n);
        let up = !next.is_empty() && next.iter().all(|(s, _)| rails.segment(*s).is_some_and(|g| g.elevated));
        let down = !next.is_empty() && next.iter().all(|(s, _)| rails.segment(*s).is_some_and(|g| g.underground));
        ground(pos(n)) + LIFT_M + if up { VIADUCT_HEIGHT_M } else { 0.0 } - if down { TUNNEL_DEPTH_M } else { 0.0 }
    };
    let crossings = if metro { Vec::new() } else { world.level_crossings() };
    let mut out = Vec::new();
    let mut samples = Vec::new();
    for (id, seg) in rails.segments() {
        let length = seg.length_m.to_f32();
        let steps = ((length / STEP_M).ceil() as u32).max(seg.curve.suggested_steps()).max(2);
        seg.curve.sample_into(steps, &mut samples);
        let plan: Vec<[f32; 2]> = samples.iter().map(|p| [p.x.to_f32(), p.y.to_f32()]).collect();
        let mut arc = vec![0.0f32];
        for w in plan.windows(2) {
            arc.push(arc.last().copied().unwrap_or(0.0) + ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2)).sqrt());
        }
        let (points, kinds) = if seg.underground {
            // Sous le sol, au relief près ; rampes vers la surface.
            let ramps = [ramp_node(rails, seg.a), ramp_node(rails, seg.b)];
            let length = arc.last().copied().unwrap_or(0.0);
            plan.iter()
                .zip(&arc)
                .map(|(p, s)| {
                    let depth = tunnel_depth(*s, length, ramps);
                    let kind = if depth > PORTAL_DEPTH_M { Structure::Tunnel } else { Structure::Ground };
                    ([p[0], ground(*p) + LIFT_M - depth, p[1]], kind)
                })
                .unzip()
        } else {
            let above: Vec<(f32, f32)> =
                if seg.elevated { plan.iter().zip(&arc).map(|(p, s)| (*s, ground(*p) + LIFT_M + VIADUCT_HEIGHT_M)).collect() } else { Vec::new() };
            let ends = [Some(node_height(seg.a)), Some(node_height(seg.b))];
            profile_pinned(world, &plan, RoadSpec::HIGHWAY, LIFT_M, &above, ends, [0.0, 0.0])
        };
        let bed = Path::new(&points);
        // Passages à niveau : abscisse et demi-largeur de la route.
        let here: Vec<(f32, f32)> = crossings
            .iter()
            .filter(|c| c.rail == id)
            .map(|c| {
                let at = [c.at.x.to_f32(), c.at.y.to_f32()];
                let s = arc.iter().zip(&plan).min_by(|a, b| dist2(*a.1, at).total_cmp(&dist2(*b.1, at))).map_or(0.0, |(s, _)| *s);
                let half = world.roads().segment(c.road).map_or(4.0, |r| r.spec.reach_m().to_f32());
                (s, half)
            })
            .collect();
        let dip = |s: f32| here.iter().map(|(c, half)| (((s - c).abs() - half - 2.0) / DIP_M).clamp(0.0, 1.0)).fold(1.0f32, f32::min);
        let top: Vec<[f32; 3]> = points.iter().zip(&arc).map(|(p, s)| [p[0], p[1] + RAIL_TOP_M * dip(*s), p[2]]).collect();
        let station = seg.station.and_then(|sid| world.services().iter().find(|s| s.id == sid)).map(|s| {
            let half = if metro { PLATFORM_HALF_M as f32 } else { s.plot.half_width.to_f32() };
            let mid = length * 0.5;
            (mid - half, mid + half)
        });
        out.push(Track { segment: id, path: Path::new(&top), bed, kinds, station, crossings: here, metro, underground: seg.underground });
    }
    out
}

fn dist2(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)
}

/// Quadrilatère horizontal entre deux décalages variables, de `s0` à `s1`.
#[allow(clippy::too_many_arguments)]
fn strip(mesh: &mut UrbanMesh, path: &Path, o0: impl Fn(f32) -> f32, o1: impl Fn(f32) -> f32, s0: f32, s1: f32, dy: [f32; 2], layer: Layer, tint: [f32; 3]) {
    if s1 - s0 < 0.01 {
        return;
    }
    let st = path.stations(s0, s1);
    for w in st.windows(2) {
        let ((pa, na, sa), (pb, nb, sb)) = (w[0], w[1]);
        let quad = [offset(pa, na, o0(sa), dy[0]), offset(pa, na, o1(sa), dy[1]), offset(pb, nb, o1(sb), dy[1]), offset(pb, nb, o0(sb), dy[0])];
        let n = [(na[0] + nb[0]) * 0.5, (na[1] + nb[1]) * 0.5];
        // Face vers le haut, penchée vers l'extérieur si le bord descend.
        let tilt = if (dy[1] - dy[0]).abs() > 1e-3 { (dy[0] - dy[1]).signum() * (o1(sa) - o0(sa)).signum() } else { 0.0 };
        mesh.surface(&quad, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], layer, tint, [n[0] * tilt, 1.0, n[1] * tilt]);
    }
}

/// Paroi verticale au décalage variable `o`, tournée vers `side`.
#[allow(clippy::too_many_arguments)]
fn side_wall(mesh: &mut UrbanMesh, path: &Path, o: impl Fn(f32) -> f32, s0: f32, s1: f32, dy0: f32, dy1: f32, side: f32, tint: [f32; 3]) {
    if s1 - s0 < 0.01 {
        return;
    }
    let st = path.stations(s0, s1);
    for w in st.windows(2) {
        let ((pa, na, _), (pb, nb, _)) = (w[0], w[1]);
        let (oa, ob) = (o(w[0].2), o(w[1].2));
        let quad = [offset(pa, na, oa, dy0), offset(pb, nb, ob, dy0), offset(pb, nb, ob, dy1), offset(pa, na, oa, dy1)];
        mesh.surface(&quad, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], Layer::Concrete, tint, [na[0] * side, 0.0, na[1] * side]);
    }
}

/// Tronçons de `[s0, s1]` hors de la halle d'une gare et (si `crossings`)
/// hors des passages à niveau.
fn open_runs(track: &Track, s0: f32, s1: f32, crossings: bool) -> Vec<(f32, f32)> {
    let mut cuts: Vec<(f32, f32)> = Vec::new();
    if let Some((a, b)) = track.station {
        cuts.push((a + 1.0, b - 1.0));
    }
    if crossings {
        cuts.extend(track.crossings.iter().map(|(c, half)| (c - half - 0.5, c + half + 0.5)));
    }
    cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = Vec::new();
    let mut at = s0;
    for (a, b) in cuts {
        if a > at {
            out.push((at, a.min(s1)));
        }
        at = at.max(b);
    }
    if at < s1 {
        out.push((at, s1));
    }
    out.retain(|(a, b)| b - a > 0.05);
    out
}

/// Maillage de toutes les voies (sans les barrières, qui bougent).
#[must_use]
pub(crate) fn rail_mesh(world: &World, tracks: &[Track]) -> UrbanMesh {
    let mut mesh = UrbanMesh::default();
    for track in tracks {
        push_track(world, &mut mesh, track);
    }
    for site in crossing_sites(world, tracks) {
        push_crossing(&mut mesh, &site);
    }
    mesh
}

fn push_track(world: &World, mesh: &mut UrbanMesh, track: &Track) {
    let length = track.length();
    let path = &track.path;
    // Viaducs, ponts et tunnels : ceux des routes, à la largeur des voies.
    let runs = structure_runs(&track.bed, &track.kinds);
    let half = TRACK_SPACING_M * 0.5 + 2.6;
    structures(world, mesh, &track.bed, &runs, half, half + 0.6, false, [u32::MAX; 2]);
    let hs = |s: f32| track.half_spacing(s);
    for (s0, s1) in open_runs(track, 0.0, length, true) {
        // Ballast : plateforme, puis talus jusqu'au sol (sauf sur un pont).
        strip(mesh, path, |s| -hs(s) - 2.0, |s| hs(s) + 2.0, s0, s1, [-0.2, -0.2], Layer::Gravel, BALLAST);
        for side in [-1.0f32, 1.0] {
            let edge = move |s: f32| side * (hs(s) + 2.0);
            let foot = move |s: f32| side * (hs(s) + 3.0);
            strip(mesh, path, edge, foot, s0, s1, [-0.2, -0.65], Layer::Gravel, [BALLAST[0] * 0.9, BALLAST[1] * 0.9, BALLAST[2] * 0.9]);
        }
    }
    for (s0, s1) in open_runs(track, 0.0, length, false) {
        for side in [-1.0f32, 1.0] {
            let center = move |s: f32| side * hs(s);
            // Traverses.
            let mut s = s0 + SLEEPER_STEP_M * 0.5;
            while s + 0.25 < s1 {
                if !track.near_crossing(s, 0.5) {
                    strip(mesh, path, move |q| center(q) - 1.3, move |q| center(q) + 1.3, s, s + 0.25, [-0.12, -0.12], Layer::Concrete, SLEEPER);
                }
                s += SLEEPER_STEP_M;
            }
            // Rails : champignon et âme.
            for g in [-GAUGE_HALF_M, GAUGE_HALF_M] {
                let at = move |s: f32| center(s) + g;
                strip(mesh, path, move |q| at(q) - 0.04, move |q| at(q) + 0.04, s0, s1, [0.0, 0.0], Layer::Concrete, STEEL);
                for f in [-1.0f32, 1.0] {
                    side_wall(mesh, path, move |q| at(q) + f * 0.04, s0, s1, -0.14, 0.0, f, STEEL);
                }
            }
        }
    }
    if track.metro {
        // Troisième rail, pas de caténaire ; murs de la tranchée des rampes.
        if track.underground {
            for &(kind, a, b) in &runs {
                if kind == Structure::Ground {
                    trench_walls(world, mesh, track, a, b);
                }
            }
        }
        return;
    }
    // Caténaire : poteaux, consoles, fil de contact au-dessus de chaque voie.
    let underground = |s: f32| runs.iter().any(|(k, a, b)| *k == Structure::Tunnel && s >= *a && s <= *b);
    let count = (length / MAST_STEP_M).ceil().max(1.0) as usize;
    let masts: Vec<f32> = (0..=count).map(|k| length * k as f32 / count as f32).filter(|s| !track.in_station(*s) && !underground(*s)).collect();
    for &s in &masts {
        let (p, n) = path.at(s);
        for side in [-1.0f32, 1.0] {
            let o = side * (hs(s) + 2.7);
            let foot = offset(p, n, o, -0.6);
            let head = offset(p, n, o, WIRE_Z_M + 1.2);
            crate::urban::tube(mesh, foot, head, 0.13, Layer::Concrete, MAST);
            let arm_end = offset(p, n, side * (hs(s) - 0.4), WIRE_Z_M + 1.0);
            crate::urban::tube(mesh, offset(p, n, o, WIRE_Z_M + 1.0), arm_end, 0.05, Layer::Concrete, MAST);
        }
    }
    for w in masts.windows(2) {
        let (a, b) = (w[0], w[1]);
        if b - a > MAST_STEP_M * 1.5 {
            continue;
        }
        let steps = ((b - a) / 12.0).ceil().max(1.0) as usize;
        for side in [-1.0f32, 1.0] {
            let wire = |s: f32, dz: f32| {
                let (p, n) = path.at(s);
                offset(p, n, side * hs(s), dz)
            };
            for k in 0..steps {
                let (sa, sb) = (a + (b - a) * k as f32 / steps as f32, a + (b - a) * (k + 1) as f32 / steps as f32);
                crate::urban::tube(mesh, wire(sa, WIRE_Z_M), wire(sb, WIRE_Z_M), 0.02, Layer::Concrete, WIRE);
                let sag = |s: f32| 0.6 * (1.0 - (2.0 * (s - a) / (b - a) - 1.0).powi(2));
                crate::urban::tube(mesh, wire(sa, WIRE_Z_M + 1.0 - sag(sa)), wire(sb, WIRE_Z_M + 1.0 - sag(sb)), 0.015, Layer::Concrete, WIRE);
            }
        }
    }
}

/// Murs de soutènement d'une rampe de métro, de `s0` à `s1` : du pied
/// du ballast jusqu'à un garde-corps au-dessus du sol, de chaque côté.
fn trench_walls(world: &World, mesh: &mut UrbanMesh, track: &Track, s0: f32, s1: f32) {
    const CONCRETE: [f32; 3] = [0.7, 0.69, 0.66];
    let st = track.bed.stations(s0, s1);
    for side in [-1.0f32, 1.0] {
        let o = |s: f32| side * (track.half_spacing(s) + 3.4);
        let top = |p: [f32; 3], n: [f32; 2], s: f32| {
            let q = offset(p, n, o(s), 0.0);
            (ground_altitude_m(world, q[0], q[2]) + 1.0).max(p[1] + 1.0) - p[1]
        };
        for w in st.windows(2) {
            let ((pa, na, sa), (pb, nb, sb)) = (w[0], w[1]);
            let (ta, tb) = (top(pa, na, sa), top(pb, nb, sb));
            for (face, d) in [(-side, 0.0f32), (side, 0.4 * side)] {
                let quad = [offset(pa, na, o(sa) + d, -0.8), offset(pb, nb, o(sb) + d, -0.8), offset(pb, nb, o(sb) + d, tb), offset(pa, na, o(sa) + d, ta)];
                let quad = if face * side > 0.0 { quad } else { [quad[1], quad[0], quad[3], quad[2]] };
                mesh.surface(&quad, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], Layer::Concrete, CONCRETE, [na[0] * face, 0.0, na[1] * face]);
            }
            let cap = [offset(pa, na, o(sa), ta), offset(pb, nb, o(sb), tb), offset(pb, nb, o(sb) + 0.4 * side, tb), offset(pa, na, o(sa) + 0.4 * side, ta)];
            mesh.surface(&cap, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], Layer::Concrete, CONCRETE, UP);
        }
    }
}

/// Caisse vue d'en haut : demi-longueur, milieu, direction, couleur.
pub type BodyMark = (f32, [f32; 3], [f32; 3], [f32; 3]);

/// Vue souterraine : bande sombre le long des tunnels du métro (quais plus
/// clairs) et caisses des rames qui y roulent, à la couleur de leur ligne ;
/// dessinée par-dessus le sol.
#[must_use]
pub fn underground_overlay(tracks: &[Track], bodies: &[BodyMark]) -> UrbanMesh {
    let mut mesh = UrbanMesh::default();
    let quad = |mesh: &mut UrbanMesh, q: [[f32; 3]; 4], color: [f32; 4]| {
        let base = mesh.positions.len() as u32;
        mesh.positions.extend_from_slice(&q);
        mesh.colors.extend_from_slice(&[color; 4]);
        mesh.indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    };
    for track in tracks.iter().filter(|t| t.underground) {
        let st = track.bed.stations(0.0, track.length());
        for w in st.windows(2) {
            let ((pa, na, sa), (pb, nb, sb)) = (w[0], w[1]);
            let mid = (sa + sb) * 0.5;
            let deep = track.in_tunnel(mid);
            let platform = track.in_station(mid);
            let half = |s: f32| track.half_spacing(s) + if platform { 4.0 } else { 2.2 };
            let color = if platform {
                [0.92, 0.92, 0.95, 0.85]
            } else if deep {
                [0.16, 0.2, 0.3, 0.8]
            } else {
                [0.35, 0.38, 0.45, 0.5]
            };
            quad(
                &mut mesh,
                [offset(pa, na, -half(sa), 0.0), offset(pb, nb, -half(sb), 0.0), offset(pb, nb, half(sb), 0.0), offset(pa, na, half(sa), 0.0)],
                color,
            );
            // Les deux voies.
            for side in [-1.0f32, 1.0] {
                let (oa, ob) = (side * track.half_spacing(sa), side * track.half_spacing(sb));
                quad(
                    &mut mesh,
                    [offset(pa, na, oa - 0.8, 0.05), offset(pb, nb, ob - 0.8, 0.05), offset(pb, nb, ob + 0.8, 0.05), offset(pa, na, oa + 0.8, 0.05)],
                    [0.55, 0.6, 0.7, 0.9],
                );
            }
        }
    }
    // Caisses : milieu, direction (unitaire), couleur ; demi-longueur.
    for &(half, p, d, rgb) in bodies {
        let l = (d[0] * d[0] + d[2] * d[2]).sqrt().max(1e-4);
        let (f, r) = ([d[0] / l * half, d[2] / l * half], [-d[2] / l * 1.5, d[0] / l * 1.5]);
        let y = p[1] + 0.3;
        let at = |a: f32, b: f32| [p[0] + f[0] * a + r[0] * b, y, p[2] + f[1] * a + r[1] * b];
        quad(&mut mesh, [at(-1.0, -1.0), at(1.0, -1.0), at(1.0, 1.0), at(-1.0, 1.0)], [rgb[0], rgb[1], rgb[2], 1.0]);
    }
    mesh.normals = vec![[0.0, 1.0, 0.0]; mesh.positions.len()];
    mesh.uvs = vec![[0.0, 0.0]; mesh.positions.len()];
    mesh
}

/// Un passage à niveau : centre, axe de la route (unitaire), demi-largeur
/// de la route, distance du bord des voies, voie.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CrossingSite {
    pub center: [f32; 3],
    pub road_dir: [f32; 2],
    pub road_half: f32,
    pub gap: f32,
    pub rail_dir: [f32; 2],
}

impl CrossingSite {
    /// Pivot et direction de la lisse (fermée) de la barrière `k` (0 : pour
    /// les voitures qui roulent selon `road_dir`, 1 : l'inverse).
    #[must_use]
    pub fn barrier(&self, k: usize) -> ([f32; 3], [f32; 2]) {
        let sign = if k == 0 { 1.0 } else { -1.0 };
        let (r, q) = (self.road_dir, [-self.road_dir[1], self.road_dir[0]]);
        let o = self.road_half + 0.6;
        let pivot = [self.center[0] - sign * r[0] * self.gap + sign * q[0] * o, self.center[1], self.center[2] - sign * r[1] * self.gap + sign * q[1] * o];
        (pivot, [-sign * q[0], -sign * q[1]])
    }
}

/// Passages à niveau à dessiner.
#[must_use]
pub(crate) fn crossing_sites(world: &World, tracks: &[Track]) -> Vec<CrossingSite> {
    let mut out = Vec::new();
    for c in world.level_crossings() {
        let Some(track) = tracks.iter().find(|t| !t.metro && t.segment == c.rail) else { continue };
        let Some(road) = world.roads().segment(c.road) else { continue };
        let d = road.curve.derivative(c.road_t);
        let l = (d.x.to_f32().powi(2) + d.y.to_f32().powi(2)).sqrt().max(1e-6);
        let road_dir = [d.x.to_f32() / l, d.y.to_f32() / l];
        let s = track.project([c.at.x.to_f32(), c.at.y.to_f32()]);
        let (p, n) = track.path.at(s);
        let rail_dir = [n[1], -n[0]];
        let sin = (road_dir[0] * rail_dir[1] - road_dir[1] * rail_dir[0]).abs().max(0.3);
        let gap = ((track.half_spacing(s) + 3.2) / sin).min(24.0);
        out.push(CrossingSite { center: p, road_dir, road_half: road.spec.reach_m().to_f32(), gap, rail_dir });
    }
    out
}

/// Platelage entre les rails, croix de Saint-André et feux.
fn push_crossing(mesh: &mut UrbanMesh, site: &CrossingSite) {
    let (c, r, t) = (site.center, site.road_dir, site.rail_dir);
    // Platelage : un losange qui suit la route sur la largeur des voies.
    let along = site.gap - 1.6;
    let w = site.road_half;
    let q = [-r[1], r[0]];
    let at = |a: f32, b: f32| [c[0] + r[0] * a + q[0] * b, c[1] + 0.015, c[2] + r[1] * a + q[1] * b];
    let quad = [at(-along, -w), at(along, -w), at(along, w), at(-along, w)];
    mesh.surface(&quad, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], Layer::Asphalt, [0.33, 0.33, 0.34], UP);
    let _ = t;
    for k in 0..2 {
        let (pivot, dir) = site.barrier(k);
        // Mât de la barrière, coffret, croix et feux, au bord de la route.
        let foot = [pivot[0], pivot[1] - 0.3, pivot[2]];
        crate::urban::tube(mesh, foot, [pivot[0], pivot[1] + 1.2, pivot[2]], 0.22, Layer::Concrete, [0.85, 0.84, 0.8]);
        let back = [pivot[0] - dir[0] * 0.9, pivot[1], pivot[2] - dir[1] * 0.9];
        crate::urban::tube(mesh, [back[0], back[1] - 0.3, back[2]], [back[0], back[1] + 3.4, back[2]], 0.07, Layer::Concrete, [0.9, 0.9, 0.9]);
        let top = [back[0], back[1] + 3.0, back[2]];
        let side = [dir[0] * 0.55, dir[1] * 0.55];
        for f in [-1.0f32, 1.0] {
            let a = [top[0] - side[0], top[1] - 0.45 * f, top[2] - side[1]];
            let b = [top[0] + side[0], top[1] + 0.45 * f, top[2] + side[1]];
            crate::urban::tube(mesh, a, b, 0.06, Layer::Concrete, [0.75, 0.08, 0.06]);
        }
        let lamps = [back[0], back[1] + 2.15, back[2]];
        crate::urban::tube(
            mesh,
            [lamps[0] - side[0], lamps[1], lamps[2] - side[1]],
            [lamps[0] + side[0], lamps[1], lamps[2] + side[1]],
            0.16,
            Layer::Concrete,
            [0.05, 0.05, 0.05],
        );
        for f in [-1.0f32, 1.0] {
            let l = [lamps[0] + side[0] * 0.6 * f, lamps[1], lamps[2] + side[1] * 0.6 * f];
            crate::urban::tube(
                mesh,
                [l[0] - r[0] * 0.2, l[1], l[2] - r[1] * 0.2],
                [l[0] + r[0] * 0.2, l[1], l[2] + r[1] * 0.2],
                0.12,
                Layer::Lamp,
                [0.95, 0.12, 0.08],
            );
        }
    }
}

/// Lisses des barrières, `open` de 0 (baissée) à 1 (levée) par passage.
#[must_use]
pub fn barrier_mesh(sites: &[CrossingSite], open: &[f32]) -> UrbanMesh {
    let mut mesh = UrbanMesh::default();
    for (site, &o) in sites.iter().zip(open) {
        let angle = o.clamp(0.0, 1.0) * 1.45;
        let length = site.road_half + 0.2;
        for k in 0..2 {
            let (pivot, dir) = site.barrier(k);
            let base = [pivot[0], pivot[1] + 1.05, pivot[2]];
            let (h, v) = (angle.cos(), angle.sin());
            let pieces = 6;
            for i in 0..pieces {
                let (a, b) = (length * i as f32 / pieces as f32, length * (i + 1) as f32 / pieces as f32);
                let p = |d: f32| [base[0] + dir[0] * d * h, base[1] + d * v, base[2] + dir[1] * d * h];
                let tint = if i % 2 == 0 { [0.85, 0.1, 0.08] } else { [0.95, 0.95, 0.95] };
                crate::urban::tube(&mut mesh, p(a), p(b), 0.06, Layer::Concrete, tint);
            }
        }
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn station_tracks_widen_to_the_platforms() {
        let path = Path::new(&[[0.0, 0.0, 0.0], [100.0, 0.0, 0.0]]);
        let track = Track {
            segment: 0,
            bed: path.clone(),
            path,
            kinds: vec![Structure::Ground; 2],
            station: Some((20.0, 80.0)),
            crossings: Vec::new(),
            metro: false,
            underground: false,
        };
        assert!((track.half_spacing(50.0) - STATION_SPACING_M * 0.5).abs() < 1e-4);
        assert!((track.half_spacing(0.0) - TRACK_SPACING_M * 0.5).abs() < 1e-4);
        assert!(track.half_spacing(10.0) > TRACK_SPACING_M * 0.5 && track.half_spacing(10.0) < STATION_SPACING_M * 0.5);
        // Voie de droite : de part et d'autre de l'axe selon le sens.
        let (f, b) = (track.rail_at(50.0, true), track.rail_at(50.0, false));
        assert!((f[2] - b[2]).abs() > 8.0);
        assert_eq!(open_runs(&track, 0.0, 100.0, false), vec![(0.0, 21.0), (79.0, 100.0)]);
    }

    #[test]
    fn metro_ramps_dive_from_the_surface_to_the_tunnel() {
        let l = 600.0;
        assert!(tunnel_depth(0.0, l, [true, false]).abs() < 1e-4);
        assert!((tunnel_depth(l, l, [true, false]) - TUNNEL_DEPTH_M).abs() < 1e-4);
        assert!((tunnel_depth(RAMP_M, l, [true, true]) - TUNNEL_DEPTH_M).abs() < 1e-4);
        assert!(tunnel_depth(l - 10.0, l, [true, true]) < 1.0);
        // Tronçon court : la rampe se raidit, le bout profond reste au fond.
        assert!((tunnel_depth(0.0, 60.0, [false, true]) - TUNNEL_DEPTH_M).abs() < 1e-4);
        assert!(tunnel_depth(60.0, 60.0, [false, true]).abs() < 1e-4);
        let mut last = 0.0;
        for k in 0..=30 {
            let d = tunnel_depth(k as f32 * 5.0, l, [true, false]);
            assert!(d >= last - 1e-4);
            last = d;
        }
    }
}

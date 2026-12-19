//! Voirie : profils en travers, marquages, chantiers, carrefours, ronds-points.
//!
//! # Profil en travers
//! Chaque classe de route (`RoadClass`) a son profil (`Profile`) : largeur
//! de voie, terre-plein central (planté pour les boulevards, séparateur en
//! béton pour les autoroutes), bandes d'arrêt d'urgence, trottoirs,
//! glissières. Le décalage latéral `o` se mesure depuis l'axe, positif à
//! **droite** du sens `a → b` : en circulation à droite, les voies « aller »
//! (`forward_lanes`) sont du côté positif.
//!
//! # Marquages
//! Les lignes ne sont pas peintes dans la texture de chaussée : ce sont des
//! bandes de géométrie (couche `Marking`) posées juste au-dessus de
//! l'asphalte. Un seul asphalte sert donc à toutes les configurations
//! (1 à 6 voies, sens unique, autoroute), et les flèches suivent les voies.
//!
//! # Chantier
//! Une route en travaux (`RoadSegment::opens_at` dans le futur) montre son
//! avancement : la partie déjà revêtue est en asphalte nu, le reste en terre
//! compactée, avec des balises rayées aux deux bouts et au front de pose.
//! Marquages, trottoirs et glissières n'apparaissent qu'à l'ouverture.

use std::collections::HashMap;

use sim_core::{RoadClass, RoadFeatures, RoadSpec, World};

use crate::nature::RoadCarve;
use crate::nature::ground_altitude_m;
use crate::profile::Structure;
use crate::scene::RoadStrip;
use crate::urban::{Layer, UrbanMesh};

pub(crate) mod railway;

const WHITE: [f32; 3] = [1.0, 1.0, 1.0];
const UP: [f32; 3] = [0.0, 1.0, 0.0];
/// Hauteur des bordures (trottoirs, terre-plein, îlot).
pub const CURB_M: f32 = 0.15;
/// Bord du trottoir laissé aux lampadaires, et marge côté façades (m).
const WALK_CURB_M: f32 = 0.7;
const WALK_WALL_M: f32 = 0.3;

/// Milieu de la bande marchable d'un trottoir, depuis la bordure (m).
pub(crate) fn walk_center(sidewalk: f32) -> f32 {
    (WALK_CURB_M + sidewalk - WALK_WALL_M) * 0.5
}

/// Demi-largeur de la bande marchable (m).
pub(crate) fn walk_half_band(sidewalk: f32) -> f32 {
    ((sidewalk - WALK_WALL_M - WALK_CURB_M) * 0.5).max(0.0)
}

/// Surélévation des marquages au-dessus de l'asphalte.
const PAINT_LIFT_M: f32 = 0.03;
/// Largeur d'une ligne peinte.
const LINE_M: f32 = 0.15;

/// Profil en travers d'une route.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Profile {
    pub lane: f32,
    /// Largeur du terre-plein central (0 si aucun).
    pub median: f32,
    /// Terre-plein planté (boulevard) plutôt qu'un séparateur en béton.
    pub planted_median: bool,
    /// Bande dérasée côté terre-plein et côté extérieur.
    pub inner_shoulder: f32,
    pub outer_shoulder: f32,
    pub sidewalk: f32,
    pub surface: Layer,
    pub guardrails: bool,
    pub forward: u8,
    pub backward: u8,
    /// Bande de stationnement (m) entre les voies et la bordure, par côté.
    pub parking: f32,
    /// Piste cyclable (m) contre la bordure, par côté.
    pub bike: f32,
    /// Alignement d'arbres dans le trottoir.
    pub trees: bool,
    /// Voie de droite de chaque sens réservée aux bus.
    pub bus: bool,
    /// Murs antibruit au bord des bandes d'arrêt.
    pub noise_walls: bool,
}

impl Profile {
    #[must_use]
    pub fn of(spec: RoadSpec) -> Self {
        let (f, b) = (spec.forward_lanes, spec.backward_lanes);
        let base = Self {
            lane: 3.25,
            median: 0.0,
            planted_median: false,
            inner_shoulder: 0.0,
            outer_shoulder: 0.0,
            sidewalk: 2.0,
            surface: Layer::Asphalt,
            guardrails: false,
            forward: f,
            backward: b,
            parking: 0.0,
            bike: 0.0,
            trees: false,
            bus: false,
            noise_walls: false,
        };
        let class = match spec.class {
            RoadClass::Gravel => Self { lane: 2.75, sidewalk: 0.0, outer_shoulder: 0.4, surface: Layer::Gravel, ..base },
            RoadClass::Street => base,
            RoadClass::Avenue => Self { lane: 3.5, sidewalk: 2.5, ..base },
            RoadClass::Boulevard => Self { lane: 3.5, median: 4.0, planted_median: true, inner_shoulder: 0.3, sidewalk: 3.0, ..base },
            RoadClass::Highway => Self {
                lane: 3.75,
                median: if f > 0 && b > 0 { 1.2 } else { 0.0 },
                inner_shoulder: if f > 0 && b > 0 { 0.75 } else { 1.0 },
                outer_shoulder: 2.5,
                sidewalk: 0.0,
                guardrails: true,
                ..base
            },
        };
        // Profil en travers (règles 32) : même emprise que
        // `RoadSpec::reach_m`.
        let features = spec.features;
        let mut profile = class;
        if features.has(RoadFeatures::ALLEY) {
            (profile.lane, profile.sidewalk) = (2.5, 1.0);
        }
        if features.has(RoadFeatures::WIDE_WALK) {
            profile.sidewalk += 2.0;
        }
        if features.has(RoadFeatures::PARKING) {
            profile.parking = 2.2;
        }
        if features.has(RoadFeatures::BIKE) {
            profile.bike = 1.8;
        }
        profile.trees = features.has(RoadFeatures::TREES) && profile.sidewalk > 0.0;
        profile.bus = features.has(RoadFeatures::BUS);
        profile.noise_walls = features.has(RoadFeatures::NOISE_WALL) && profile.guardrails;
        profile
    }

    /// Zone hachurée d'un double sens asymétrique : `(o0, o1)` côté axe du
    /// sens le moins chargé.
    #[must_use]
    pub fn hatched(&self) -> Option<(f32, f32)> {
        if !self.two_way() || self.forward == self.backward || self.median > 0.0 {
            return None;
        }
        let gap = f32::from(self.forward.abs_diff(self.backward)) * self.lane;
        let inner = self.inner_shoulder;
        Some(if self.forward < self.backward { (inner, inner + gap) } else { (-inner - gap, -inner) })
    }

    /// Demi-largeur des voies, bandes et terre-plein, sans stationnement ni
    /// piste cyclable.
    #[must_use]
    pub fn carriage_half(&self) -> f32 {
        if self.two_way() {
            // Asymétrique : le côté le plus chargé fixe la largeur.
            let side = f32::from(self.forward.max(self.backward));
            self.median * 0.5 + self.inner_shoulder + side * self.lane + self.outer_shoulder
        } else {
            // Sens unique : voies centrées sur l'axe.
            let lanes = f32::from(self.forward + self.backward);
            lanes * self.lane * 0.5 + self.inner_shoulder.max(self.outer_shoulder)
        }
    }

    #[must_use]
    pub fn two_way(&self) -> bool {
        self.forward > 0 && self.backward > 0
    }

    /// Demi-largeur revêtue (chaussées + terre-plein + bandes), sans trottoir.
    #[must_use]
    pub fn half_width(&self) -> f32 {
        self.carriage_half() + self.parking + self.bike
    }

    /// Demi-largeur totale (trottoir compris) : ce qu'aucune parcelle ne doit
    /// toucher.
    #[must_use]
    pub fn reach(&self) -> f32 {
        self.half_width() + self.sidewalk
    }

    /// Voies : `(décalage du bord gauche, décalage du bord droit, sens aller)`
    /// pour chaque voie, de gauche à droite.
    #[must_use]
    pub fn lanes(&self) -> Vec<(f32, f32, bool)> {
        let mut lanes = Vec::new();
        if self.two_way() {
            // Asymétrique : le sens le moins chargé laisse une zone
            // hachurée côté axe (`Profile::hatched`).
            let inner = self.median * 0.5 + self.inner_shoulder;
            let side = self.forward.max(self.backward);
            let back = inner + f32::from(side - self.backward) * self.lane;
            let fore = inner + f32::from(side - self.forward) * self.lane;
            for i in (0..self.backward).rev() {
                let o = back + f32::from(i) * self.lane;
                lanes.push((-(o + self.lane), -o, false));
            }
            for i in 0..self.forward {
                let o = fore + f32::from(i) * self.lane;
                lanes.push((o, o + self.lane, true));
            }
        } else {
            let count = self.forward + self.backward;
            let start = -(f32::from(count) * self.lane) * 0.5;
            let forward = self.forward > 0;
            for i in 0..count {
                let o = start + f32::from(i) * self.lane;
                lanes.push((o, o + self.lane, forward));
            }
        }
        lanes
    }
}

/// Polyligne d'axe ré-échantillonnable : stations (abscisse curviligne),
/// normales en onglet (à droite du sens de marche).
#[derive(Clone, Debug)]
pub(crate) struct Path {
    points: Vec<[f32; 3]>,
    normals: Vec<[f32; 2]>,
    arc: Vec<f32>,
}

impl Path {
    pub(crate) fn new(points: &[[f32; 3]]) -> Self {
        let n = points.len();
        let mut normals = Vec::with_capacity(n);
        let mut arc = Vec::with_capacity(n);
        let mut s = 0.0;
        for i in 0..n {
            if i > 0 {
                s += ((points[i][0] - points[i - 1][0]).powi(2) + (points[i][2] - points[i - 1][2]).powi(2)).sqrt();
            }
            arc.push(s);
            let prev = points[i.saturating_sub(1)];
            let next = points[(i + 1).min(n - 1)];
            let d = [next[0] - prev[0], next[2] - prev[2]];
            let l = (d[0] * d[0] + d[1] * d[1]).sqrt().max(1e-6);
            // Droite du sens de marche (Y vers le haut) : d × Y = (-dz, dx).
            normals.push([-d[1] / l, d[0] / l]);
        }
        Self { points: points.to_vec(), normals, arc }
    }

    /// Axe d'un ruban : aux continuités, la normale commune des deux rubans.
    pub(crate) fn capped(points: &[[f32; 3]], caps: &[EndCap; 2]) -> Self {
        let mut path = Self::new(points);
        if let Some(n) = caps[0].normal {
            path.normals[0] = n;
        }
        if let (Some(n), Some(last)) = (caps[1].normal, path.normals.last_mut()) {
            *last = n;
        }
        path
    }

    /// Boucle (premier point = dernier) : même normale des deux côtés de la
    /// couture.
    pub(crate) fn close(&mut self) {
        let n = self.normals.len();
        let (a, b) = (self.normals[0], self.normals[n - 1]);
        let m = [a[0] + b[0], a[1] + b[1]];
        let l = (m[0] * m[0] + m[1] * m[1]).sqrt();
        if l > 1e-3 {
            self.normals[0] = [m[0] / l, m[1] / l];
            self.normals[n - 1] = self.normals[0];
        }
    }

    pub(crate) fn length(&self) -> f32 {
        *self.arc.last().unwrap_or(&0.0)
    }

    /// Point et normale à l'abscisse `s`.
    pub(crate) fn at(&self, s: f32) -> ([f32; 3], [f32; 2]) {
        let n = self.points.len();
        let i = self.arc.partition_point(|&a| a < s).clamp(1, n - 1);
        let t = ((s - self.arc[i - 1]) / (self.arc[i] - self.arc[i - 1]).max(1e-6)).clamp(0.0, 1.0);
        let (a, b) = (self.points[i - 1], self.points[i]);
        let p = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];
        let (na, nb) = (self.normals[i - 1], self.normals[i]);
        let (nx, nz) = (na[0] + (nb[0] - na[0]) * t, na[1] + (nb[1] - na[1]) * t);
        let l = (nx * nx + nz * nz).sqrt().max(1e-6);
        (p, [nx / l, nz / l])
    }

    /// Stations de `s0` à `s1` : les deux bornes et les sommets entre elles.
    pub(crate) fn stations(&self, s0: f32, s1: f32) -> Vec<([f32; 3], [f32; 2], f32)> {
        let mut out = vec![{
            let (p, n) = self.at(s0);
            (p, n, s0)
        }];
        for (i, &a) in self.arc.iter().enumerate() {
            if a > s0 && a < s1 {
                out.push((self.points[i], self.normals[i], a));
            }
        }
        let (p, n) = self.at(s1);
        out.push((p, n, s1));
        out
    }
}

fn offset(p: [f32; 3], n: [f32; 2], o: f32, dy: f32) -> [f32; 3] {
    [p[0] + n[0] * o, p[1] + dy, p[2] + n[1] * o]
}

/// Bande horizontale entre deux décalages, de `s0` à `s1`, texture
/// projetée en coordonnées monde (pas de couture d'un segment à l'autre).
#[allow(clippy::too_many_arguments)]
fn band(mesh: &mut UrbanMesh, path: &Path, o0: f32, o1: f32, s0: f32, s1: f32, dy: f32, layer: Layer, tint: [f32; 3]) {
    if s1 - s0 < 0.01 {
        return;
    }
    let st = path.stations(s0, s1);
    for w in st.windows(2) {
        let ((pa, na, _), (pb, nb, _)) = (w[0], w[1]);
        let quad = [offset(pa, na, o0, dy), offset(pa, na, o1, dy), offset(pb, nb, o1, dy), offset(pb, nb, o0, dy)];
        mesh.surface(&quad, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], layer, tint, UP);
    }
}

/// Paroi verticale le long de l'axe, au décalage `o`, de `dy0` à `dy1`
/// (relatifs à la chaussée), tournée vers `side` (±1 : droite/gauche).
#[allow(clippy::too_many_arguments)]
fn wall(mesh: &mut UrbanMesh, path: &Path, o: f32, s0: f32, s1: f32, dy0: f32, dy1: f32, side: f32, layer: Layer, tint: [f32; 3]) {
    if s1 - s0 < 0.01 {
        return;
    }
    let [um, vm] = layer.size_m();
    let st = path.stations(s0, s1);
    for w in st.windows(2) {
        let ((pa, na, sa), (pb, nb, sb)) = (w[0], w[1]);
        let quad = [offset(pa, na, o, dy0), offset(pb, nb, o, dy0), offset(pb, nb, o, dy1), offset(pa, na, o, dy1)];
        let uv = [[sa / um, (dy1 - dy0) / vm], [sb / um, (dy1 - dy0) / vm], [sb / um, 0.0], [sa / um, 0.0]];
        let facing = [na[0] * side, 0.0, na[1] * side];
        mesh.polygon(&quad, &uv, layer, tint, facing);
    }
}

/// Talus : du bord `o` (à hauteur `dy`) jusqu'au terrain, légèrement enterré.
#[allow(clippy::too_many_arguments)]
fn skirt(
    world: &World,
    carve: Option<&RoadCarve>,
    mesh: &mut UrbanMesh,
    path: &Path,
    o: f32,
    s0: f32,
    s1: f32,
    dy: f32,
    side: f32,
    layer: Layer,
    tint: [f32; 3],
) {
    if s1 - s0 < 0.01 {
        return;
    }
    let st = path.stations(s0, s1);
    for w in st.windows(2) {
        let ((pa, na, _), (pb, nb, _)) = (w[0], w[1]);
        let (ta, tb) = (offset(pa, na, o, dy), offset(pb, nb, o, dy));
        // Pied du talus : sur le sol terrassé (petit talus d'herbe, pas de
        // jour sous le trottoir), sinon sur le terrain naturel.
        let ground =
            |p: [f32; 3]| carve.map_or_else(|| ground_altitude_m(world, p[0], p[2]) - 0.6, |c| crate::nature::carved_ground_at(world, c, p[0], p[2]) - 0.05);
        // Au bord de l'eau : un quai en pierre, pas un talus qui y plonge.
        let wet = |p: [f32; 3], n: [f32; 2]| {
            let q = offset(p, n, o + 1.5 * side, 0.0);
            let level = crate::nature::water_level_m(world, q[0], q[2]).unwrap_or(WATER_LEVEL_M);
            (ground_altitude_m(world, q[0], q[2]) < level - 0.3).then_some(level)
        };
        if let Some(level) = wet(pa, na).or_else(|| wet(pb, nb)) {
            quay(mesh, [(ta, na, w[0].2), (tb, nb, w[1].2)], side, level);
            continue;
        }
        let (ga, gb) = (ground(ta), ground(tb));
        // Déblai (terrain plus haut que la route) : le sol creusé suffit.
        if ga >= ta[1] && gb >= tb[1] {
            continue;
        }
        // Le pied s'écarte en pente douce (1 pour 1,2) ; sans sol terrassé,
        // petite hauteur en paroi verticale qui s'enfonce dans le sol.
        let spread = if carve.is_some() { (ta[1] - ga.min(gb)).max(0.0) * 1.2 } else { (ta[1] - ga.min(gb) - 1.2).max(0.0) * 0.9 };
        let (fa, fb) = (offset(pa, na, o + spread * side, 0.0), offset(pb, nb, o + spread * side, 0.0));
        let quad = [ta, tb, [fb[0], gb, fb[2]], [fa[0], ga, fa[2]]];
        mesh.surface(&quad, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], layer, tint, [na[0] * side, 0.6, na[1] * side]);
    }
}

/// Niveau de la mer et des lacs (m).
const WATER_LEVEL_M: f32 = sim_core::terrain::WATER_LEVEL_CM as f32 / 100.0;
/// Pierre des quais, béton des murs de soutènement.
const QUAY_STONE: [f32; 3] = [0.78, 0.74, 0.66];
const RETAINING: [f32; 3] = [0.74, 0.73, 0.7];
/// Écart des bollards d'amarrage le long d'un quai (m).
const BOLLARD_STEP_M: f32 = 16.0;

/// Quai entre deux stations (bord de la route, normale, abscisse) :
/// parement de pierre jusque sous l'eau, couronnement, et
/// un bollard tous les [`BOLLARD_STEP_M`]. `level` : surface de l'eau.
fn quay(mesh: &mut UrbanMesh, st: [([f32; 3], [f32; 2], f32); 2], side: f32, level: f32) {
    let [(ta, na, sa), (tb, nb, sb)] = st;
    let [um, vm] = Layer::Ashlar.size_m();
    let at = |t: [f32; 3], n: [f32; 2], d: f32, y: f32| [t[0] + n[0] * d * side, y, t[2] + n[1] * d * side];
    let foot = level - 2.0;
    let face = [at(ta, na, 0.25, foot), at(tb, nb, 0.25, foot), at(tb, nb, 0.25, tb[1] - 0.25), at(ta, na, 0.25, ta[1] - 0.25)];
    let uv = [[sa / um, (ta[1] - foot) / vm], [sb / um, (tb[1] - foot) / vm], [sb / um, 0.0], [sa / um, 0.0]];
    let out = [(na[0] + nb[0]) * 0.5 * side, 0.0, (na[1] + nb[1]) * 0.5 * side];
    mesh.polygon(&face, &uv, Layer::Ashlar, QUAY_STONE, out);
    // Couronnement : dalle qui déborde un peu du parement.
    let lip = [at(ta, na, 0.32, ta[1] - 0.25), at(tb, nb, 0.32, tb[1] - 0.25), at(tb, nb, 0.32, tb[1] + 0.04), at(ta, na, 0.32, ta[1] + 0.04)];
    mesh.surface(&lip, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], Layer::Concrete, QUAY_STONE, out);
    let top = [at(ta, na, -0.1, ta[1] + 0.04), at(tb, nb, -0.1, tb[1] + 0.04), at(tb, nb, 0.32, tb[1] + 0.04), at(ta, na, 0.32, ta[1] + 0.04)];
    mesh.surface(&top, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], Layer::Concrete, QUAY_STONE, UP);
    if (sa / BOLLARD_STEP_M).floor() != (sb / BOLLARD_STEP_M).floor() {
        let b = at(tb, nb, 0.05, tb[1] + 0.04);
        crate::urban::tube(mesh, b, [b[0], b[1] + 0.45, b[2]], 0.14, Layer::Concrete, [0.2, 0.21, 0.22]);
        crate::urban::tube(mesh, [b[0], b[1] + 0.42, b[2]], [b[0], b[1] + 0.5, b[2]], 0.19, Layer::Concrete, [0.2, 0.21, 0.22]);
    }
}

/// Mur de soutènement au bord `o` d'une route murée (hauteur voulue,
/// règles 29), de `s0` à `s1`, `dy` au-dessus de la chaussée. En remblai,
/// le mur descend jusque sous le terrain et porte un garde-corps plein
/// au-delà de 1,2 m ; en déblai, il retient le sol et le dépasse un peu.
#[allow(clippy::too_many_arguments)]
fn retaining(world: &World, mesh: &mut UrbanMesh, path: &Path, o: f32, s0: f32, s1: f32, dy: f32, side: f32) {
    if s1 - s0 < 0.01 {
        return;
    }
    const THICK_M: f32 = 0.4;
    let [um, vm] = Layer::Concrete.size_m();
    let ground = |p: [f32; 3], n: [f32; 2]| {
        let q = offset(p, n, o + (THICK_M + 0.8) * side, 0.0);
        ground_altitude_m(world, q[0], q[2])
    };
    let top = |r: f32, g: f32| {
        if g > r {
            g + 0.5
        } else if r - g > 1.2 {
            r + 1.0
        } else {
            r + 0.25
        }
    };
    let st = path.stations(s0, s1);
    for w in st.windows(2) {
        let ((pa, na, sa), (pb, nb, sb)) = (w[0], w[1]);
        let (ra, rb) = (pa[1] + dy, pb[1] + dy);
        let (ga, gb) = (ground(pa, na), ground(pb, nb));
        let (ha, hb) = (top(ra, ga), top(rb, gb));
        let (fa, fb) = (ra.min(ga) - 0.8, rb.min(gb) - 0.8);
        let at = |p: [f32; 3], n: [f32; 2], d: f32, y: f32| {
            let q = offset(p, n, o + d * side, 0.0);
            [q[0], y, q[2]]
        };
        let normal = |s: f32| [(na[0] + nb[0]) * 0.5 * s, 0.0, (na[1] + nb[1]) * 0.5 * s];
        // Parement extérieur, du pied au sommet.
        let face = [at(pa, na, THICK_M, fa), at(pb, nb, THICK_M, fb), at(pb, nb, THICK_M, hb), at(pa, na, THICK_M, ha)];
        let uv = [[sa / um, (ha - fa) / vm], [sb / um, (hb - fb) / vm], [sb / um, 0.0], [sa / um, 0.0]];
        mesh.polygon(&face, &uv, Layer::Concrete, RETAINING, normal(side));
        // Côté route : de la chaussée au sommet.
        let inner = [at(pa, na, 0.0, ra), at(pb, nb, 0.0, rb), at(pb, nb, 0.0, hb), at(pa, na, 0.0, ha)];
        let uv = [[sa / um, (ha - ra) / vm], [sb / um, (hb - rb) / vm], [sb / um, 0.0], [sa / um, 0.0]];
        mesh.polygon(&inner, &uv, Layer::Concrete, RETAINING, normal(-side));
        let cap = [at(pa, na, 0.0, ha), at(pb, nb, 0.0, hb), at(pb, nb, THICK_M, hb), at(pa, na, THICK_M, ha)];
        mesh.surface(&cap, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], Layer::Concrete, [0.82, 0.81, 0.78], UP);
    }
}

/// Ligne pointillée (ou continue si `gap == 0`) au décalage `o`.
#[allow(clippy::too_many_arguments)]
fn line(mesh: &mut UrbanMesh, path: &Path, o: f32, s0: f32, s1: f32, dash: f32, gap: f32, dy: f32) {
    if gap <= 0.0 {
        band(mesh, path, o - LINE_M * 0.5, o + LINE_M * 0.5, s0, s1, dy + PAINT_LIFT_M, Layer::Marking, WHITE);
        return;
    }
    let mut s = s0 + gap * 0.5;
    while s < s1 {
        let e = (s + dash).min(s1);
        band(mesh, path, o - LINE_M * 0.5, o + LINE_M * 0.5, s, e, dy + PAINT_LIFT_M, Layer::Marking, WHITE);
        s += dash + gap;
    }
}

/// Stationnement, piste cyclable, voie de bus, arbres d'alignement et murs
/// antibruit d'une route ouverte (`Profile`, règles 32).
#[allow(clippy::too_many_arguments)]
fn cross_section(
    mesh: &mut UrbanMesh,
    path: &Path,
    profile: &Profile,
    runs: &[(Structure, f32, f32)],
    caps: &[EndCap; 2],
    (s0, s1): (f32, f32),
    (m0, m1): (f32, f32),
    total: f32,
    inner_side: Option<f32>,
    aux_w: &dyn Fn(f32, f32) -> f32,
) {
    let half = profile.half_width();
    let ch = profile.carriage_half();
    let paint = profile.surface == Layer::Asphalt && m1 - m0 > 0.5;
    for side in [-1.0f32, 1.0] {
        if inner_side == Some(side) {
            continue;
        }
        let o = |d: f32| d * side;
        let span = |a: f32, b: f32| (o(a).min(o(b)), o(a).max(o(b)));
        // Stationnement : bord de voie continu, places de 5,5 m.
        if paint && profile.parking > 0.0 {
            let (a, b) = (ch, ch + profile.parking);
            let (lo, hi) = span(a, b);
            band(mesh, path, lo, hi, m0, m1, 0.01, Layer::Asphalt, [0.82, 0.82, 0.84]);
            line(mesh, path, o(a + LINE_M * 0.5), m0, m1, 0.0, 0.0, 0.0);
            let mut s = m0 + 1.0;
            while s <= m1 - 1.0 {
                band(mesh, path, lo, hi, s - 0.06, s + 0.06, PAINT_LIFT_M, Layer::Marking, WHITE);
                s += 5.5;
            }
        }
        // Piste cyclable verte contre la bordure, ligne côté voitures.
        if paint && profile.bike > 0.0 {
            let (a, b) = (ch + profile.parking, half);
            let (lo, hi) = span(a, b);
            band(mesh, path, lo, hi, m0, m1, PAINT_LIFT_M * 0.5, Layer::Marking, [0.3, 0.6, 0.36]);
            line(mesh, path, o(a + LINE_M * 0.5), m0, m1, 0.0, 0.0, 0.0);
        }
    }
    // Zone hachurée d'un double sens asymétrique : deux lignes continues et
    // des bandes à 45° tous les 6 m.
    if let Some((h0, h1)) = profile.hatched().filter(|_| paint) {
        // Voie de tourne (règles 35) : au bout où arrive le sens léger, la
        // zone devient une poche de 35 m, ouverte côté voies, flèche à gauche.
        let light_forward = h0 > 0.0;
        let pocket = if light_forward { caps[1].turn_lane } else { caps[0].turn_lane };
        let room = (m1 - m0 - 10.0).clamp(0.0, POCKET_M);
        let (a, b) = if pocket && room > 12.0 { if light_forward { (m0, m1 - room) } else { (m0 + room, m1) } } else { (m0, m1) };
        let lane_side = if light_forward { h1 - LINE_M * 0.5 } else { h0 + LINE_M * 0.5 };
        let (p0, p1) = if light_forward { (b, m1) } else { (m0, a) };
        // Côté voies : la ligne s'ouvre (tirets) le long de la poche.
        for (o, solid) in [(h0 + LINE_M * 0.5, h0 + LINE_M * 0.5 != lane_side), (h1 - LINE_M * 0.5, h1 - LINE_M * 0.5 != lane_side)] {
            if solid || p1 - p0 < 1.0 {
                line(mesh, path, o, m0, m1, 0.0, 0.0, 0.0);
            } else if light_forward {
                line(mesh, path, o, m0, p0, 0.0, 0.0, 0.0);
                line(mesh, path, o, p0, p1, 2.0, 2.0, 0.0);
            } else {
                line(mesh, path, o, p0, p1, 2.0, 2.0, 0.0);
                line(mesh, path, o, p1, m1, 0.0, 0.0, 0.0);
            }
        }
        if p1 - p0 >= 1.0 {
            let tip = if light_forward { m1 - 6.0 } else { m0 + 6.0 };
            left_arrow(mesh, path, (h0 + h1) * 0.5, tip, light_forward);
        }
        let (m0, m1) = (a, b);
        let w = h1 - h0;
        let mut s = m0 + 2.0;
        while s + w + 0.5 < m1 {
            let at = |s: f32, o: f32| offset_point(path, s, o);
            let lift = |p: [f32; 3]| [p[0], p[1] + PAINT_LIFT_M, p[2]];
            let quad = [lift(at(s, h0)), lift(at(s + 0.5, h0)), lift(at(s + 0.5 + w, h1)), lift(at(s + w, h1))];
            mesh.surface(&quad, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], Layer::Marking, WHITE, UP);
            s += 6.0;
        }
    }
    // Voie de bus : la voie de droite de chaque sens, peinte en rouge.
    if paint && profile.bus {
        let lanes = profile.lanes();
        let right = lanes.iter().filter(|l| l.2).max_by(|a, b| a.1.total_cmp(&b.1));
        let left = lanes.iter().filter(|l| !l.2).min_by(|a, b| a.0.total_cmp(&b.0));
        for (o0, o1, forward) in right.into_iter().chain(left) {
            band(mesh, path, o0 + 0.12, o1 - 0.12, m0, m1, PAINT_LIFT_M * 0.5, Layer::Marking, [0.72, 0.26, 0.22]);
            // Losanges blancs tous les 40 m, comme un marquage « BUS ».
            let mut s = m0 + 12.0;
            while s < m1 - 6.0 {
                let c = (o0 + o1) * 0.5;
                let at = if *forward { s } else { m1 - (s - m0) };
                band(mesh, path, c - 0.5, c + 0.5, at - 1.2, at + 1.2, PAINT_LIFT_M, Layer::Marking, WHITE);
                band(mesh, path, c - 0.3, c + 0.3, at - 1.0, at + 1.0, PAINT_LIFT_M * 1.2, Layer::Marking, [0.72, 0.26, 0.22]);
                s += 40.0;
            }
        }
    }
    let on_ground = |s: f32| runs.iter().any(|r| r.0 == Structure::Ground && s >= r.1 + 2.0 && s <= r.2 - 2.0);
    // Arbres d'alignement dans le trottoir, entre lampadaires et bancs.
    if profile.trees && inner_side.is_none() {
        let kit = crate::kit::Kit::get();
        let lamp = |s: f32, side: f32| {
            let k = ((s - s0 - 8.0) / 32.0).round();
            let on = if k.rem_euclid(2.0) < 0.5 { 1.0 } else { -1.0 };
            k >= 0.0 && on == side && (s - (s0 + 8.0 + 32.0 * k)).abs() < 3.0
        };
        let bench = |s: f32, side: f32| {
            let k = ((s - s0 - 24.0) / 64.0).round();
            let on = if k.rem_euclid(2.0) < 0.5 { 1.0 } else { -1.0 };
            k >= 0.0 && on == side && (s - (s0 + 24.0 + 64.0 * k)).abs() < 2.5
        };
        let inset = (profile.sidewalk * 0.5).clamp(0.7, 1.1);
        for side in [-1.0f32, 1.0] {
            let (w0, w1) = sidewalk_span(caps, usize::from(side > 0.0), total);
            let mut s = w0 + 5.0;
            while s < w1 - 4.0 {
                if on_ground(s) && !lamp(s, side) && !bench(s, side) {
                    let (p, n) = path.at(s);
                    let at = offset(p, n, (half + inset) * side, CURB_M);
                    let pick = (s * 0.37 + side * 3.1).floor().rem_euclid(3.0) as usize;
                    place_part(mesh, kit.part(&format!("sol.arbre_rue_{pick}")), at, s * 1.7 + side);
                }
                s += 9.0;
            }
        }
    }
    // Murs antibruit : panneaux de 4 m au-delà des glissières.
    if profile.noise_walls {
        for side in [-1.0f32, 1.0] {
            let mut s = s0;
            while s < s1 - 0.5 {
                let e = (s + 2.0).min(s1);
                let o = (half + aux_w(side, (s + e) * 0.5) + 0.35) * side;
                wall(mesh, path, o, s, e, -0.2, 4.0, side, Layer::Concrete, [0.62, 0.68, 0.64]);
                wall(mesh, path, o, s, e, -0.2, 4.0, -side, Layer::Concrete, [0.7, 0.76, 0.72]);
                band(mesh, path, o - 0.12, o + 0.12, s, e, 4.0, Layer::Concrete, [0.55, 0.58, 0.56]);
                s = e;
            }
        }
    }
}

/// Pose une pièce du kit (`sol.*`) au point `at`, tournée de `angle`
/// autour de la verticale.
fn place_part(mesh: &mut UrbanMesh, part: &crate::catalog::Part, at: [f32; 3], angle: f32) {
    let (c, sn) = (angle.cos(), angle.sin());
    let base = mesh.positions.len() as u32;
    for p in &part.positions {
        mesh.positions.push([at[0] + p[0] * c - p[2] * sn, at[1] + p[1], at[2] + p[0] * sn + p[2] * c]);
    }
    for n in &part.normals {
        mesh.normals.push([n[0] * c - n[2] * sn, n[1], n[0] * sn + n[2] * c]);
    }
    mesh.uvs.extend_from_slice(&part.uvs);
    mesh.colors.extend_from_slice(&part.colors);
    mesh.indices.extend(part.indices.iter().map(|i| i + base));
}

/// Point de l'axe décalé de `o` à l'abscisse `s`.
fn offset_point(path: &Path, s: f32, o: f32) -> [f32; 3] {
    let (p, n) = path.at(s.clamp(0.0, path.length()));
    offset(p, n, o, 0.0)
}

/// Passage piéton : bandes blanches de 0,5 m parallèles à la route, de
/// `o0` à `o1` en travers, entre les abscisses `sa` et `sb`.
fn zebra(mesh: &mut UrbanMesh, path: &Path, o0: f32, o1: f32, sa: f32, sb: f32) {
    let (s0, s1) = (sa.min(sb), sa.max(sb));
    let width = o1 - o0;
    let count = ((width + 0.5) / 1.0).floor().max(1.0) as i32;
    let start = o0 + (width - (count as f32 - 0.5)) * 0.5;
    for k in 0..count {
        let o = start + k as f32;
        band(mesh, path, o, o + 0.5, s0, s1, PAINT_LIFT_M, Layer::Marking, WHITE);
    }
}

/// Ligne de cédez-le-passage : tirets courts en travers de la voie.
fn give_way_line(mesh: &mut UrbanMesh, path: &Path, o0: f32, o1: f32, s: f32) {
    let mut o = o0 + 0.15;
    while o + 0.5 <= o1 {
        band(mesh, path, o, o + 0.5, s - 0.25, s + 0.25, PAINT_LIFT_M, Layer::Marking, WHITE);
        o += 0.8;
    }
}

/// Flèche au sol centrée sur la voie `(o0, o1)` à l'abscisse `s`.
fn arrow(mesh: &mut UrbanMesh, path: &Path, o0: f32, o1: f32, s: f32, forward: bool) {
    let [_, len] = Layer::Arrow.size_m();
    let (s0, s1) = (s - len * 0.5, s + len * 0.5);
    if s0 < 0.0 || s1 > path.length() {
        return;
    }
    let (pa, na) = path.at(s0);
    let (pb, nb) = path.at(s1);
    let dy = PAINT_LIFT_M * 0.5;
    let quad = [offset(pa, na, o0, dy), offset(pa, na, o1, dy), offset(pb, nb, o1, dy), offset(pb, nb, o0, dy)];
    // La flèche de la texture pointe vers v = 0 (haut de l'image).
    let uv = if forward { [[1.0, 1.0], [0.0, 1.0], [0.0, 0.0], [1.0, 0.0]] } else { [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]] };
    mesh.polygon(&quad, &uv, Layer::Arrow, WHITE, UP);
}

/// Longueur d'une poche de tourne à gauche (m).
const POCKET_M: f32 = 35.0;

/// Flèche de tourne-à-gauche peinte, pointe à l'abscisse `s`, au milieu
/// de la voie (décalage `o`), pour un sens de marche (`forward` : `s`
/// croissant). La gauche du sens de marche est du côté des décalages
/// négatifs.
fn left_arrow(mesh: &mut UrbanMesh, path: &Path, o: f32, s: f32, forward: bool) {
    let (dir, lat) = if forward { (1.0, -1.0) } else { (-1.0, 1.0) };
    if s - 4.0 < 0.0 || s + 4.0 > path.length() {
        return;
    }
    let lift = |p: [f32; 3]| [p[0], p[1] + PAINT_LIFT_M, p[2]];
    let at = |ds: f32, dl: f32| lift(offset_point(path, s + dir * ds, o + lat * dl));
    // Hampe (3 m), coude, pointe vers la gauche.
    let parts: [Vec<[f32; 3]>; 3] = [
        vec![at(-3.2, -0.09), at(-0.3, -0.09), at(-0.3, 0.09), at(-3.2, 0.09)],
        vec![at(-0.48, -0.09), at(-0.3, -0.09), at(-0.3, 0.9), at(-0.48, 0.9)],
        vec![at(-0.95, 0.9), at(0.15, 0.9), at(-0.4, 1.55)],
    ];
    for mut part in parts {
        // Même sens de tour que les bandes hachurées, vues d'en haut (le
        // repère (avancée, gauche) est l'inverse de (s, décalage)).
        part.reverse();
        mesh.surface(&part, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], Layer::Marking, WHITE, UP);
    }
}

/// Balises de chantier en travers de la chaussée à l'abscisse `s`.
fn beacons(mesh: &mut UrbanMesh, path: &Path, s: f32, half: f32) {
    let (p, n) = path.at(s.clamp(0.0, path.length()));
    let d = [n[1], -n[0]]; // sens de marche
    let [bw, bh] = Layer::Beacon.size_m();
    let count = ((2.0 * half) / (bw + 0.4)).floor().max(1.0) as i32;
    for k in 0..count {
        let c = -half + (k as f32 + 0.5) * (2.0 * half / count as f32);
        let a = offset(p, n, c - bw * 0.5, 0.0);
        let b = offset(p, n, c + bw * 0.5, 0.0);
        let quad = [[a[0], a[1] + 0.2, a[2]], [b[0], b[1] + 0.2, b[2]], [b[0], b[1] + 0.2 + bh, b[2]], [a[0], a[1] + 0.2 + bh, a[2]]];
        let uv = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
        mesh.polygon(&quad, &uv, Layer::Beacon, WHITE, [d[0], 0.0, d[1]]);
        mesh.polygon(&quad, &uv, Layer::Beacon, WHITE, [-d[0], 0.0, -d[1]]);
    }
}

/// Écartement des rails (m), hauteur du fil de contact au-dessus de la
/// chaussée (m, comme `tools/blender/make_tram.py`), espacement des poteaux
/// de la caténaire (m).
const TRACK_GAUGE_M: f32 = 1.435;
pub(crate) const WIRE_M: f32 = 5.6;
const MAST_SPACING_M: f32 = 30.0;
const STEEL: [f32; 3] = [0.62, 0.63, 0.66];
const CABLE: [f32; 3] = [0.14, 0.14, 0.15];

/// Voies de tram d'un profil : décalage de l'axe de chaque voie ferrée,
/// sous la voie du bord de chaque sens (celle où roulent les rames).
pub(crate) fn tram_track_offsets(profile: &Profile) -> Vec<f32> {
    let lanes = profile.lanes();
    let forward = lanes.iter().filter(|l| l.2).map(|l| (l.0 + l.1) * 0.5).reduce(f32::max);
    let backward = lanes.iter().filter(|l| !l.2).map(|l| (l.0 + l.1) * 0.5).reduce(f32::min);
    forward.into_iter().chain(backward).collect()
}

/// Barre de section carrée `w` de `a` à `b` (poteaux, fils).
fn bar(mesh: &mut UrbanMesh, a: [f32; 3], b: [f32; 3], w: f32, layer: Layer, tint: [f32; 3]) {
    let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if len < 1e-3 {
        return;
    }
    let d = [d[0] / len, d[1] / len, d[2] / len];
    // Deux axes en travers : horizontal, puis le troisième.
    let flat = (d[0] * d[0] + d[2] * d[2]).sqrt();
    let side = if flat > 1e-3 { [-d[2] / flat, 0.0, d[0] / flat] } else { [1.0, 0.0, 0.0] };
    let up = [d[1] * side[2] - d[2] * side[1], d[2] * side[0] - d[0] * side[2], d[0] * side[1] - d[1] * side[0]];
    let h = w * 0.5;
    let corner = |p: [f32; 3], sx: f32, sy: f32| {
        [p[0] + (side[0] * sx + up[0] * sy) * h, p[1] + (side[1] * sx + up[1] * sy) * h, p[2] + (side[2] * sx + up[2] * sy) * h]
    };
    let uv = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    for (sx0, sy0, sx1, sy1, n) in [(-1.0, -1.0, 1.0, -1.0, -1.0), (1.0, -1.0, 1.0, 1.0, 1.0), (1.0, 1.0, -1.0, 1.0, 1.0), (-1.0, 1.0, -1.0, -1.0, -1.0)] {
        let facing = if sy0 == sy1 { [up[0] * n, up[1] * n, up[2] * n] } else { [side[0] * n, side[1] * n, side[2] * n] };
        let quad = [corner(a, sx0, sy0), corner(a, sx1, sy1), corner(b, sx1, sy1), corner(b, sx0, sy0)];
        mesh.polygon(&quad, &uv, layer, tint, facing);
    }
}

/// Rails de tram noyés dans la chaussée (plateforme en béton, deux rails
/// par voie ferrée), et la caténaire : poteaux sur les trottoirs, fil
/// transversal, fil de contact au-dessus de chaque voie ferrée.
fn tram_tracks(mesh: &mut UrbanMesh, path: &Path, profile: &Profile, s0: f32, s1: f32) {
    let tracks = tram_track_offsets(profile);
    for &c in &tracks {
        band(mesh, path, c - 1.0, c + 1.0, s0, s1, 0.012, Layer::Concrete, [0.78, 0.77, 0.74]);
        for r in [c - TRACK_GAUGE_M * 0.5, c + TRACK_GAUGE_M * 0.5] {
            band(mesh, path, r - 0.04, r + 0.04, s0, s1, 0.022, Layer::Guardrail, STEEL);
        }
    }
    if s1 - s0 < 4.0 {
        return;
    }
    // Fil de contact, tronçon par tronçon le long de l'axe.
    let stations = path.stations(s0, s1);
    for &c in &tracks {
        for w in stations.windows(2) {
            let ((pa, na, _), (pb, nb, _)) = (w[0], w[1]);
            bar(mesh, offset(pa, na, c, WIRE_M), offset(pb, nb, c, WIRE_M), 0.035, Layer::Concrete, CABLE);
        }
    }
    // Poteaux de part et d'autre, reliés par un fil transversal.
    let reach = profile.half_width() + 0.45;
    let span = s1 - s0 - 6.0;
    let count = if span > 0.0 { (span / MAST_SPACING_M).floor() as i32 + 1 } else { 1 };
    for k in 0..count {
        let s = if count == 1 { (s0 + s1) * 0.5 } else { s0 + 3.0 + span * k as f32 / (count - 1) as f32 };
        let (p, n) = path.at(s);
        let top = WIRE_M + 0.55;
        for side in [-1.0, 1.0] {
            bar(mesh, offset(p, n, side * reach, CURB_M), offset(p, n, side * reach, top + 0.3), 0.2, Layer::Guardrail, [0.36, 0.38, 0.40]);
        }
        bar(mesh, offset(p, n, -reach, top), offset(p, n, reach, top), 0.03, Layer::Concrete, CABLE);
        for &c in &tracks {
            bar(mesh, offset(p, n, c, WIRE_M), offset(p, n, c, top), 0.025, Layer::Concrete, CABLE);
        }
    }
}

/// Raccord d'un bout de route avec son carrefour.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct EndCap {
    /// Longueur prise par le carrefour : la chaussée propre commence là.
    pub core: f32,
    /// Début des trottoirs côté gauche (`[0]`) et droit (`[1]`) du sens
    /// `a → b` : après l'arrondi de bordure du carrefour.
    pub side: [f32; 2],
    /// Passage piéton et ligne d'arrêt à l'entrée du carrefour.
    pub crossing: bool,
    /// Régime de l'entrée : ligne au sol et signalisation.
    pub control: Control,
    /// Carrefour de ce bout (1 et plus ; 0 : aucun).
    pub junction: u32,
    /// Feux : groupe (axe du carrefour) et graine du cycle (`light`).
    pub light: (u8, f32),
    /// Continuité sans carrefour : normale commune (droite du sens `a → b`
    /// de ce ruban) pour que les deux rubans se coupent sur la même ligne.
    pub normal: Option<[f32; 2]>,
    /// Voie d'accélération ou de décélération qui part de ce bout (une
    /// bretelle s'y branche) : côté `±1` de la normale du ruban, longueur
    /// voulue (m). Plus courte que [`AUX_LANE_M`] : la voie se prolonge
    /// sous la bretelle jusqu'à ce qu'elle s'en détache, sans biseau.
    pub aux: Option<(f32, f32)>,
    /// Côté bretelle d'un musoir : bord extérieur de la bretelle cachée
    /// sous la voie, `(distance au nœud, décalage du bord, décalage de sa
    /// ligne de rive intérieure)` depuis l'axe, en cinq points jusqu'à ce
    /// qu'elle se détache. La voie s'élargit jusqu'au bord : rive, glissière
    /// et talus rejoignent ceux de la bretelle ; sa ligne intérieure part de
    /// la rive de la chaussée (musoir en V).
    pub flare: Option<[[f32; 3]; 5]>,
    /// Voie de tourne à gauche à l'entrée du carrefour (règles 35).
    pub turn_lane: bool,
    /// Tourner à gauche interdit à l'entrée (règles 35).
    pub no_left: bool,
}

/// Longueur d'une voie d'accélération ou de décélération, biseau compris.
pub(crate) const AUX_LANE_M: f32 = 150.0;
/// Biseau au bout de la voie.
const AUX_TAPER_M: f32 = 60.0;

/// Largeur de la voie d'accélération ou de décélération du côté `side`,
/// à l'abscisse `s` d'un ruban de chaussée propre `s0..s1`.
fn aux_width(caps: &[EndCap; 2], lane: f32, half: f32, side: f32, s: f32, s0: f32, s1: f32) -> f32 {
    let mut w = 0.0f32;
    for (k, cap) in caps.iter().enumerate() {
        let Some((reach, taper)) = aux_reach(cap, side, s1 - s0) else { continue };
        let d = if k == 0 { s - s0 } else { s1 - s };
        let here = if d < 0.0 || d > reach {
            0.0
        } else if d <= reach - taper {
            lane.max(cap.flare.map_or(0.0, |f| flare_at(&f, d, 1) - half))
        } else {
            lane * (reach - d) / taper
        };
        w = w.max(here);
    }
    w
}

/// Décalage `j` (1 : bord, 2 : ligne intérieure) de la bretelle à `d`
/// mètres du nœud (linéaire entre les cinq points).
fn flare_at(f: &[[f32; 3]; 5], d: f32, j: usize) -> f32 {
    if d <= f[0][0] {
        return f[0][j];
    }
    for w in f.windows(2) {
        if d <= w[1][0] {
            let k = (d - w[0][0]) / (w[1][0] - w[0][0]).max(1e-4);
            return w[0][j] + (w[1][j] - w[0][j]) * k;
        }
    }
    f[4][j]
}

/// Musoirs du côté `side` : tronçons du ruban où la ligne intérieure de la
/// bretelle s'écarte de la rive de la chaussée (décalage `edge`), avec le
/// bout et la table de la bretelle.
fn gore_spans(caps: &[EndCap; 2], side: f32, edge: f32, s0: f32, s1: f32) -> Vec<(f32, f32, usize)> {
    let mut spans = Vec::new();
    for (k, cap) in caps.iter().enumerate() {
        let (Some(flare), Some((s, _))) = (cap.flare, cap.aux) else { continue };
        if s != side {
            continue;
        }
        let reach = flare[4][0].min(s1 - s0);
        let mut d = 0.0;
        while d < reach && flare_at(&flare, d, 2) < edge {
            d += 0.25;
        }
        if d < reach {
            spans.push(if k == 0 { (s0 + d, s0 + reach, k) } else { (s1 - reach, s1 - d, k) });
        }
    }
    spans
}

/// Morceaux de `a..b` : 2 m, ou 0,5 m là où `width` varie (glissières et
/// talus d'une voie qui s'évase, sans marches).
fn pieces_along(a: f32, b: f32, width: impl Fn(f32) -> f32) -> Vec<(f32, f32)> {
    pieces_of(a, b)
        .flat_map(|(x, y)| {
            let n = if (width(y) - width(x)).abs() > 0.05 { 4 } else { 1 };
            let step = (y - x) / n as f32;
            (0..n).map(move |i| (x + step * i as f32, x + step * (i + 1) as f32))
        })
        .collect()
}

/// Longueur et biseau de la voie d'un bout, du côté `side`, sur un ruban
/// de `room` mètres : la voie finit avant l'autre bout.
fn aux_reach(cap: &EndCap, side: f32, room: f32) -> Option<(f32, f32)> {
    let (s, length) = cap.aux?;
    if s != side || room < 1.0 {
        return None;
    }
    if length < AUX_LANE_M {
        return Some((length.min(room), 0.0));
    }
    let reach = length.min(room - 2.0).max(1.0);
    Some((reach, AUX_TAPER_M.min(reach * 0.4).max(0.5)))
}

/// Tronçons `(début, fin)` du ruban où la voie existe du côté `side`.
fn aux_spans(caps: &[EndCap; 2], side: f32, s0: f32, s1: f32) -> Vec<(f32, f32)> {
    let mut spans: Vec<(f32, f32)> = Vec::new();
    if let Some((reach, _)) = aux_reach(&caps[0], side, s1 - s0) {
        spans.push((s0, (s0 + reach).min(s1)));
    }
    if let Some((reach, _)) = aux_reach(&caps[1], side, s1 - s0) {
        let span = ((s1 - reach).max(s0), s1);
        match spans.first_mut() {
            Some(first) if first.1 >= span.0 => first.1 = span.1,
            _ => spans.push(span),
        }
    }
    spans
}

/// Bande entre deux décalages variables `o0(s)` et `o1(s)`.
#[allow(clippy::too_many_arguments)]
fn band_with(mesh: &mut UrbanMesh, path: &Path, o0: impl Fn(f32) -> f32, o1: impl Fn(f32) -> f32, s0: f32, s1: f32, dy: f32, layer: Layer, tint: [f32; 3]) {
    if s1 - s0 < 0.01 {
        return;
    }
    // Tous les 2 m : les décalages varient même sur une ligne droite.
    for (sa, sb) in pieces_of(s0, s1) {
        let ((pa, na), (pb, nb)) = (path.at(sa), path.at(sb));
        let quad = [offset(pa, na, o0(sa), dy), offset(pa, na, o1(sa), dy), offset(pb, nb, o1(sb), dy), offset(pb, nb, o0(sb), dy)];
        mesh.surface(&quad, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], layer, tint, UP);
    }
}

/// Parties de `a..b` hors des tronçons `spans`, puis celles dedans.
/// Tronçons `(début, fin)` le long d'un ruban.
type Spans = Vec<(f32, f32)>;

fn split_spans(a: f32, b: f32, spans: &[(f32, f32)]) -> (Spans, Spans) {
    let (mut outside, mut inside) = (Vec::new(), Vec::new());
    let mut at = a;
    for &(x, y) in spans {
        let (x, y) = (x.max(a), y.min(b));
        if y <= x {
            continue;
        }
        if x > at {
            outside.push((at, x));
        }
        inside.push((x, y));
        at = at.max(y);
    }
    if b > at {
        outside.push((at, b));
    }
    (outside, inside)
}

/// Morceaux de 2 m de `a..b` : le bord suit une voie qui s'élargit.
fn pieces_of(a: f32, b: f32) -> impl Iterator<Item = (f32, f32)> {
    let n = ((b - a) / 2.0).ceil().max(1.0) as usize;
    let step = (b - a) / n as f32;
    (0..n).map(move |i| (a + step * i as f32, a + step * (i + 1) as f32))
}

/// Régime d'une entrée de carrefour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Control {
    /// Axe prioritaire (ou pas de carrefour) : ni ligne ni panneau.
    #[default]
    Priority,
    /// Panneau stop, ligne d'arrêt continue.
    Stop,
    /// Cédez-le-passage, ligne en tirets.
    GiveWay,
    /// Feux tricolores, ligne d'arrêt continue.
    Lights,
}

/// Recul du passage piéton depuis le bord du carrefour, sa largeur, et la
/// ligne d'arrêt juste avant.
pub(crate) const CROSSING_GAP_M: f32 = 0.8;
pub(crate) const CROSSING_WIDTH_M: f32 = 3.0;
const STOP_LINE_GAP_M: f32 = 0.9;
/// Longueur sans marquage de voie ni terre-plein à l'approche d'un carrefour.
fn approach_m(cap: &EndCap) -> f32 {
    if cap.crossing {
        CROSSING_GAP_M + CROSSING_WIDTH_M + STOP_LINE_GAP_M + 1.0
    } else if cap.core > 0.0 {
        1.0
    } else {
        0.0
    }
}

/// Une route complète : chaussée(s), terre-plein, marquages, trottoirs,
/// glissières, talus. `caps` : raccords aux carrefours des deux bouts.
/// `inner_side` : côté de l'îlot pour un anneau de rond-point (pas de
/// trottoir de ce côté).
fn road(world: &World, carve: Option<&RoadCarve>, mesh: &mut UrbanMesh, strip: &RoadStrip, caps: [EndCap; 2], inner_side: Option<f32>) -> Vec<BenchSpot> {
    let mut benches = Vec::new();
    if strip.points.len() < 2 {
        return benches;
    }
    let path = Path::capped(&strip.points, &caps);
    let total = path.length();
    let profile = Profile::of(strip.spec);
    let half = profile.half_width();
    let open = strip.progress >= 1.0;
    let runs = structure_runs(&path, &strip.structure);
    // Talus seulement là où la route est au sol.
    let on_ground = |a: f32, b: f32| -> Vec<(f32, f32)> {
        runs.iter().filter(|r| r.0 == Structure::Ground).map(|r| (r.1.max(a), r.2.min(b))).filter(|(x, y)| y > x).collect()
    };
    // Chaussée propre entre les deux carrefours ; marquages et terre-plein
    // s'arrêtent avant les passages piétons.
    let (s0, s1) = (caps[0].core.min(total * 0.5), (total - caps[1].core).max(total * 0.5));
    let (m0, m1) = ((s0 + approach_m(&caps[0])).min(total * 0.5), (s1 - approach_m(&caps[1])).max(total * 0.5));

    // --- revêtement (asphalte / gravier / chantier)
    let paved_to = if open { total } else { total * strip.progress };
    let median_half = if profile.planted_median { profile.median * 0.5 } else { 0.0 };
    let carriageways: Vec<(f32, f32)> = if median_half > 0.0 { vec![(-half, -median_half), (median_half, half)] } else { vec![(-half, half)] };
    for (o0, o1) in &carriageways {
        band(mesh, &path, *o0, *o1, s0, paved_to.clamp(s0, s1), 0.0, profile.surface, WHITE);
        band(mesh, &path, *o0, *o1, paved_to.clamp(s0, s1), s1, 0.0, Layer::Works, WHITE);
    }
    if !open {
        beacons(mesh, &path, 0.4, half);
        beacons(mesh, &path, total - 0.4, half);
        if paved_to > 1.0 && paved_to < total - 1.0 {
            beacons(mesh, &path, paved_to, half);
        }
        for (a, b) in on_ground(s0, s1) {
            for side in [-1.0f32, 1.0] {
                if strip.walled {
                    retaining(world, mesh, &path, half * side, a, b, 0.0, side);
                } else {
                    skirt(world, carve, mesh, &path, half * side, a, b, 0.0, side, Layer::Works, WHITE);
                }
            }
        }
        structures(world, mesh, &path, &runs, half, half, false, strip.nodes);
        return benches;
    }

    // --- voies d'accélération et de décélération : revêtement en plus, au
    // bord de la chaussée, côté bretelle.
    let aux_w = |side: f32, s: f32| aux_width(&caps, profile.lane, half, side, s, s0, s1);
    let aux_of = |side: f32| aux_spans(&caps, side, s0, s1);
    for side in [-1.0f32, 1.0] {
        for (a, b) in aux_of(side) {
            if side > 0.0 {
                band_with(mesh, &path, |_| half, |s| half + aux_w(side, s), a, b, 0.0, profile.surface, WHITE);
            } else {
                band_with(mesh, &path, |s| -half - aux_w(side, s), |_| -half, a, b, 0.0, profile.surface, WHITE);
            }
        }
    }

    // --- terre-plein
    if profile.planted_median {
        band(mesh, &path, -median_half, median_half, m0, m1, CURB_M, Layer::Lawn, [0.85, 1.0, 0.85]);
        wall(mesh, &path, -median_half, m0, m1, 0.0, CURB_M, -1.0, Layer::Concrete, [0.95, 0.95, 0.95]);
        wall(mesh, &path, median_half, m0, m1, 0.0, CURB_M, 1.0, Layer::Concrete, [0.95, 0.95, 0.95]);
        // Nez du terre-plein face au carrefour.
        wall(
            mesh,
            &Path::new(&[offset_point(&path, m0, -median_half), offset_point(&path, m0, median_half)]),
            0.0,
            0.0,
            median_half * 2.0,
            0.0,
            CURB_M,
            -1.0,
            Layer::Concrete,
            [0.95, 0.95, 0.95],
        );
        wall(
            mesh,
            &Path::new(&[offset_point(&path, m1, median_half), offset_point(&path, m1, -median_half)]),
            0.0,
            0.0,
            median_half * 2.0,
            0.0,
            CURB_M,
            -1.0,
            Layer::Concrete,
            [0.95, 0.95, 0.95],
        );
        // Avant le carrefour, la chaussée continue sous le terre-plein.
        band(mesh, &path, -median_half, median_half, s0, m0, 0.0, Layer::Asphalt, WHITE);
        band(mesh, &path, -median_half, median_half, m1, s1, 0.0, Layer::Asphalt, WHITE);
    } else if profile.median > 0.0 {
        // Séparateur en béton (type GBA) : deux flancs et un dessus.
        let m = 0.3;
        wall(mesh, &path, -m, m0, m1, 0.0, 0.85, -1.0, Layer::Concrete, [0.9, 0.9, 0.88]);
        wall(mesh, &path, m, m0, m1, 0.0, 0.85, 1.0, Layer::Concrete, [0.9, 0.9, 0.88]);
        band(mesh, &path, -m, m, m0, m1, 0.85, Layer::Concrete, [0.9, 0.9, 0.88]);
    }

    if strip.tram {
        tram_tracks(mesh, &path, &profile, s0, s1);
    }

    // --- marquages
    if profile.surface == Layer::Asphalt {
        let lanes = profile.lanes();
        // Passages piétons et lignes d'arrêt (ou de cédez-le-passage).
        for (k, cap) in caps.iter().enumerate() {
            let at_start = k == 0;
            let edge = if at_start { s0 } else { s1 };
            let dir = if at_start { 1.0 } else { -1.0 };
            // Voie de tourne (règles 35) : la voie entrante la plus au centre,
            // deux flèches à gauche avant la ligne d'arrêt.
            let incoming: Vec<&(f32, f32, bool)> = lanes.iter().filter(|l| l.2 != at_start).collect();
            if cap.turn_lane && incoming.len() >= 2 {
                let inner = if at_start { incoming.iter().max_by(|a, b| a.1.total_cmp(&b.1)) } else { incoming.iter().min_by(|a, b| a.0.total_cmp(&b.0)) };
                if let Some(lane) = inner {
                    let first = edge + dir * (CROSSING_GAP_M + CROSSING_WIDTH_M + STOP_LINE_GAP_M + 6.0);
                    for step in [0.0, 14.0] {
                        left_arrow(mesh, &path, (lane.0 + lane.1) * 0.5, first + dir * step, !at_start);
                    }
                }
            }
            if !cap.crossing && cap.control == Control::Priority {
                continue;
            }
            let mut line_at = edge + dir * 0.6;
            if cap.crossing {
                zebra(mesh, &path, -half + 0.4, half - 0.4, edge + dir * CROSSING_GAP_M, edge + dir * (CROSSING_GAP_M + CROSSING_WIDTH_M));
                line_at = edge + dir * (CROSSING_GAP_M + CROSSING_WIDTH_M + STOP_LINE_GAP_M * 0.5);
            }
            // Voies qui arrivent au carrefour : vers `a` au début, vers `b` à la fin.
            for (o0, o1, forward) in &lanes {
                if *forward == at_start {
                    continue;
                }
                match cap.control {
                    Control::Priority => {}
                    Control::GiveWay => give_way_line(mesh, &path, *o0, *o1, line_at),
                    Control::Stop | Control::Lights => {
                        band(mesh, &path, *o0, *o1, line_at - 0.2, line_at + 0.2, PAINT_LIFT_M, Layer::Marking, WHITE);
                    }
                }
            }
        }
        let highway = strip.spec.class == RoadClass::Highway;
        let (dash, gap) = if highway { (6.0, 12.0) } else { (3.0, 5.0) };
        for pair in lanes.windows(2) {
            let ((_, right, dir_a), (left, _, dir_b)) = (pair[0], pair[1]);
            if (right - left).abs() > 0.01 {
                continue; // terre-plein entre les deux
            }
            if dir_a == dir_b {
                line(mesh, &path, right, m0, m1, dash, gap, 0.0);
            } else if strip.spec.class == RoadClass::Avenue {
                // Double ligne continue entre les sens.
                line(mesh, &path, right - 0.15, m0, m1, 0.0, 0.0, 0.0);
                line(mesh, &path, right + 0.15, m0, m1, 0.0, 0.0, 0.0);
            } else {
                line(mesh, &path, right, m0, m1, 3.0, 5.0, 0.0);
            }
        }
        if highway || profile.planted_median {
            // Lignes de rive continues le long des voies extrêmes.
            if let (Some(first), Some(last)) = (lanes.first(), lanes.last()) {
                for (o, side) in [(first.0 + LINE_M, -1.0f32), (last.1 - LINE_M, 1.0)] {
                    let (outside, inside) = split_spans(m0, m1, &aux_of(side));
                    for (a, b) in outside {
                        line(mesh, &path, o, a, b, 0.0, 0.0, 0.0);
                    }
                    // Le long d'une voie d'accélération : ligne discontinue
                    // courte, et la rive suit le bord de la voie.
                    // Au musoir, la rive redevient continue et la ligne
                    // intérieure de la bretelle s'en écarte en V.
                    let gores = gore_spans(&caps, side, o.abs(), s0, s1);
                    let gore_cuts: Vec<(f32, f32)> = gores.iter().map(|g| (g.0, g.1)).collect();
                    for (a, b) in inside {
                        let edge = |s: f32| o + side * aux_w(side, s);
                        band_with(mesh, &path, |s| edge(s) - LINE_M * 0.5, |s| edge(s) + LINE_M * 0.5, a, b, PAINT_LIFT_M, Layer::Marking, WHITE);
                        let (dashed, solid) = split_spans(a, b, &gore_cuts);
                        for (x, y) in dashed {
                            line(mesh, &path, o, x, y, 3.0, 3.5, 0.0);
                        }
                        for (x, y) in solid {
                            line(mesh, &path, o, x, y, 0.0, 0.0, 0.0);
                        }
                    }
                    for &(a, b, k) in &gores {
                        let Some(flare) = caps[k].flare else { continue };
                        let inner = |s: f32| side * flare_at(&flare, if k == 0 { s - s0 } else { s1 - s }, 2);
                        band_with(mesh, &path, |s| inner(s) - LINE_M * 0.5, |s| inner(s) + LINE_M * 0.5, a, b, PAINT_LIFT_M, Layer::Marking, WHITE);
                    }
                }
            }
            if profile.two_way() {
                let inner = profile.median * 0.5 + profile.inner_shoulder;
                line(mesh, &path, -inner - LINE_M, m0, m1, 0.0, 0.0, 0.0);
                line(mesh, &path, inner + LINE_M, m0, m1, 0.0, 0.0, 0.0);
            }
        }
        // Flèches : voies à sens unique, tous les 45 m.
        if strip.spec.is_one_way() && inner_side.is_none() {
            let mut s = m0 + 8.0;
            while s < m1 - 6.0 {
                for (o0, o1, forward) in &lanes {
                    arrow(mesh, &path, *o0 + 0.3, *o1 - 0.3, s, *forward);
                }
                s += 45.0;
            }
        }
    }

    // --- profil en travers (règles 32) : stationnement, piste cyclable,
    // voie de bus, arbres, murs antibruit.
    cross_section(mesh, &path, &profile, &runs, &caps, (s0, s1), (m0, m1), total, inner_side, &aux_w);

    // --- lampadaires : en quinconce, au bord du trottoir, crosse au-dessus
    // de la chaussée ; jamais dans les carrefours.
    if profile.sidewalk > 0.0 && inner_side.is_none() {
        let spacing = 32.0;
        let mut s = s0 + 8.0;
        let mut side = 1.0f32;
        while s < s1 - 4.0 {
            let in_tunnel = runs.iter().any(|r| matches!(r.0, Structure::Tunnel | Structure::Lift) && s >= r.1 - 2.0 && s <= r.2 + 2.0);
            if !in_tunnel {
                street_lamp(mesh, &path, s, (half + 0.45) * side, side);
            }
            s += spacing;
            side = -side;
        }
        // --- bancs : un tous les 64 m, en alternance, entre deux
        // lampadaires du même côté ; dossier vers la chaussée.
        if open {
            let mut s = s0 + 24.0;
            let mut side = 1.0f32;
            while s < s1 - 4.0 {
                let (w0, w1) = sidewalk_span(&caps, usize::from(side > 0.0), total);
                let ground = runs.iter().any(|r| r.0 == Structure::Ground && s >= r.1 + 3.0 && s <= r.2 - 3.0);
                if ground && s > w0 + 6.0 && s < w1 - 6.0 {
                    let (p, n) = path.at(s);
                    let center = offset(p, n, (half + BENCH_CURB_M) * side, CURB_M);
                    let facing = [n[0] * side, n[1] * side];
                    bench(mesh, center, facing);
                    benches.push(BenchSpot { center, facing });
                }
                s += 2.0 * spacing;
                side = -side;
            }
        }
    }

    // --- trottoirs (bordure, dessus pavé) ou talus
    for side in [-1.0f32, 1.0] {
        let edge = half * side;
        let k = usize::from(side > 0.0);
        // Trottoir de ce côté : après les arrondis de bordure des carrefours.
        let (w0, w1) = sidewalk_span(&caps, k, total);
        if profile.sidewalk > 0.0 && inner_side != Some(side) {
            let outer = (half + profile.sidewalk) * side;
            let (lo, hi) = if side > 0.0 { (edge, outer) } else { (outer, edge) };
            band(mesh, &path, lo, hi, w0, w1, CURB_M, Layer::Sidewalk, WHITE);
            wall(mesh, &path, edge, w0, w1, 0.0, CURB_M, -side, Layer::Concrete, [0.95, 0.95, 0.95]);
            for (a, b) in on_ground(w0, w1) {
                if strip.walled {
                    retaining(world, mesh, &path, outer, a, b, CURB_M, side);
                } else {
                    skirt(world, carve, mesh, &path, outer, a, b, CURB_M, side, Layer::Lawn, [0.62, 0.7, 0.45]);
                }
            }
        } else if inner_side == Some(side) {
            // Côté îlot : bordure seule (l'îlot est dessiné à part).
            wall(mesh, &path, edge, w0, w1, 0.0, CURB_M, -side, Layer::Concrete, [0.95, 0.95, 0.95]);
        } else {
            // Le bord suit la voie d'accélération, par morceaux de 2 m.
            let spans = aux_of(side);
            for (a, b) in on_ground(w0, w1) {
                let (outside, inside) = split_spans(a, b, &spans);
                let pieces = outside.into_iter().map(|(x, y)| (x, y, edge)).chain(
                    inside
                        .into_iter()
                        .flat_map(|(x, y)| pieces_along(x, y, |s| aux_w(side, s)))
                        .map(|(x, y)| (x, y, (half + aux_w(side, (x + y) * 0.5)) * side)),
                );
                for (x, y, o) in pieces {
                    if strip.walled {
                        retaining(world, mesh, &path, o, x, y, 0.0, side);
                    } else {
                        // Talus d'autoroute engazonné (pas de terre nue).
                        skirt(world, carve, mesh, &path, o, x, y, 0.0, side, Layer::Lawn, [0.62, 0.7, 0.45]);
                    }
                }
            }
        }
        // Glissières : lisse à 0,45–0,77 m sur poteaux tous les 4 m.
        if profile.guardrails {
            let rail = |s: f32| (half + aux_w(side, s) - 0.4) * side;
            let (outside, inside) = split_spans(s0, s1, &aux_of(side));
            let pieces = outside.into_iter().chain(inside.into_iter().flat_map(|(x, y)| pieces_along(x, y, |s| aux_w(side, s))));
            for (a, b) in pieces {
                let o = rail((a + b) * 0.5);
                wall(mesh, &path, o, a, b, 0.45, 0.77, side, Layer::Guardrail, WHITE);
                wall(mesh, &path, o, a, b, 0.45, 0.77, -side, Layer::Guardrail, WHITE);
            }
            let mut s = s0 + 2.0;
            while s < s1 {
                let o = rail(s);
                let (p, n) = path.at(s);
                let d = [n[1], -n[0]];
                let c = offset(p, n, o + 0.1 * side, 0.0);
                let corners = [
                    [c[0] - d[0] * 0.07 - n[0] * 0.07, c[2] - d[1] * 0.07 - n[1] * 0.07],
                    [c[0] + d[0] * 0.07 - n[0] * 0.07, c[2] + d[1] * 0.07 - n[1] * 0.07],
                    [c[0] + d[0] * 0.07 + n[0] * 0.07, c[2] + d[1] * 0.07 + n[1] * 0.07],
                    [c[0] - d[0] * 0.07 + n[0] * 0.07, c[2] - d[1] * 0.07 + n[1] * 0.07],
                ];
                for i in 0..4 {
                    let (a, b) = (corners[i], corners[(i + 1) % 4]);
                    let mid = [(a[0] + b[0]) * 0.5 - c[0], (a[1] + b[1]) * 0.5 - c[2]];
                    let quad = [[a[0], c[1], a[1]], [b[0], c[1], b[1]], [b[0], c[1] + 0.72, b[1]], [a[0], c[1] + 0.72, a[1]]];
                    mesh.surface(&quad, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], Layer::Concrete, [0.45, 0.46, 0.48], [mid[0], 0.0, mid[1]]);
                }
                s += 4.0;
            }
        }
    }
    let reach = if profile.sidewalk > 0.0 { half + profile.sidewalk } else { half };
    structures(world, mesh, &path, &runs, half, reach, profile.sidewalk > 0.0, strip.nodes);
    benches
}

/// Tronçons d'une route par nature : `(nature, abscisse de début, de fin)`.
fn structure_runs(path: &Path, kinds: &[Structure]) -> Vec<(Structure, f32, f32)> {
    let mut runs: Vec<(Structure, f32, f32)> = Vec::new();
    for (i, &s) in path.arc.iter().enumerate() {
        let kind = kinds.get(i).copied().unwrap_or_default();
        match runs.last_mut() {
            Some(last) if last.0 == kind => last.2 = s,
            Some(last) => {
                // La limite est au milieu entre deux points de nature différente.
                let mid = (last.2 + s) * 0.5;
                last.2 = mid;
                runs.push((kind, mid, s));
            }
            None => runs.push((kind, 0.0, s)),
        }
    }
    runs
}

/// Épaisseur du tablier d'un pont sous la chaussée (m).
const DECK_M: f32 = 1.4;
/// Hauteur libre d'un tunnel au-dessus de la chaussée (m).
const TUNNEL_HEIGHT_M: f32 = 5.6;

/// Ponts (tablier, garde-corps, piles) et tunnels (parois, voûte,
/// portails) d'une route. `half` : demi-chaussée ; `reach` : bord extérieur
/// (trottoir compris) ; `own` : nœuds de la route (ses piles évitent les
/// autres routes, pas elle).
#[allow(clippy::too_many_arguments)]
fn structures(world: &World, mesh: &mut UrbanMesh, path: &Path, runs: &[(Structure, f32, f32)], half: f32, reach: f32, walk: bool, own: [u32; 2]) {
    let concrete = [0.78, 0.77, 0.74];
    let top = if walk { CURB_M } else { 0.0 };
    for (k, &(kind, a, b)) in runs.iter().enumerate() {
        if b - a < 0.5 {
            continue;
        }
        match kind {
            Structure::Ground => {}
            Structure::Bridge | Structure::Lift => {
                // Bandeau du tablier et sous-face.
                for side in [-1.0f32, 1.0] {
                    wall(mesh, path, reach * side, a, b, -DECK_M, top, side, Layer::Concrete, concrete);
                    // Garde-corps en béton.
                    let o = (reach - 0.12) * side;
                    wall(mesh, path, o + 0.12 * side, a, b, top, top + 1.0, side, Layer::Concrete, concrete);
                    wall(mesh, path, o - 0.12 * side, a, b, top, top + 1.0, -side, Layer::Concrete, concrete);
                    band(mesh, path, o - 0.12, o + 0.12, a, b, top + 1.0, Layer::Concrete, concrete);
                }
                for st in path.stations(a, b).windows(2) {
                    let ((pa, na, _), (pb, nb, _)) = (st[0], st[1]);
                    let quad =
                        [offset(pa, na, -reach, -DECK_M), offset(pb, nb, -reach, -DECK_M), offset(pb, nb, reach, -DECK_M), offset(pa, na, reach, -DECK_M)];
                    mesh.surface(&quad, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], Layer::Concrete, [0.6, 0.6, 0.58], [0.0, -1.0, 0.0]);
                }
                // Culées : mur en travers sous le bout du tablier, là où le
                // pont quitte le sol.
                if kind == Structure::Bridge {
                    let ground_before = k > 0 && runs[k - 1].0 == Structure::Ground;
                    let ground_after = runs.get(k + 1).is_some_and(|r| r.0 == Structure::Ground);
                    for (at, inward) in [(a, 1.0f32), (b, -1.0)].into_iter().zip([ground_before, ground_after]).filter(|(_, g)| *g).map(|(x, _)| x) {
                        abutment(world, mesh, path, at + inward * 0.6, reach, concrete);
                    }
                }
                // Piles tous les 30 m, avec chevêtre sous le tablier ; pas
                // sous une travée levante (le chenal), portée par ses pylônes.
                // Une pile qui tomberait sur une autre route glisse le long du
                // pont (jusqu'à 15 m), sinon on s'en passe.
                let span = b - a;
                let count = if kind == Structure::Lift { 0 } else { (span / 30.0).floor() as i32 };
                let columns: Vec<f32> = if half > 6.0 { vec![-half * 0.55, half * 0.55] } else { vec![0.0] };
                let clear = |s: f32| {
                    let (c, n) = path.at(s);
                    columns.iter().all(|o| {
                        let foot = offset(c, n, *o, 0.0);
                        !on_other_road(world, [foot[0], foot[2]], own)
                    })
                };
                for p in 1..=count.max(0) {
                    let wanted = a + span * p as f32 / (count + 1) as f32;
                    let Some(s) = [0.0f32, 5.0, -5.0, 10.0, -10.0, 15.0, -15.0].iter().map(|d| wanted + d).find(|s| *s > a + 4.0 && *s < b - 4.0 && clear(*s))
                    else {
                        continue;
                    };
                    let (c, n) = path.at(s);
                    let under = c[1] - DECK_M;
                    for &o in &columns {
                        let foot = offset(c, n, o, 0.0);
                        let ground = ground_altitude_m(world, foot[0], foot[2]) - 1.5;
                        if under - ground > 0.5 {
                            crate::urban::tube(mesh, [foot[0], ground, foot[2]], [foot[0], under, foot[2]], 0.6, Layer::Concrete, concrete);
                        }
                    }
                    let (l, r) = (offset(c, n, -reach * 0.85, -DECK_M - 0.5), offset(c, n, reach * 0.85, -DECK_M - 0.5));
                    crate::urban::tube(mesh, l, r, 0.5, Layer::Concrete, concrete);
                }
            }
            Structure::Tunnel => {
                let wall_o = half + if walk { reach - half } else { 0.5 };
                let dark = [0.32, 0.32, 0.33];
                for side in [-1.0f32, 1.0] {
                    wall(mesh, path, wall_o * side, a, b, 0.0, TUNNEL_HEIGHT_M, -side, Layer::Concrete, dark);
                }
                for st in path.stations(a, b).windows(2) {
                    let ((pa, na, _), (pb, nb, _)) = (st[0], st[1]);
                    let quad = [
                        offset(pa, na, -wall_o, TUNNEL_HEIGHT_M),
                        offset(pb, nb, -wall_o, TUNNEL_HEIGHT_M),
                        offset(pb, nb, wall_o, TUNNEL_HEIGHT_M),
                        offset(pa, na, wall_o, TUNNEL_HEIGHT_M),
                    ];
                    mesh.surface(&quad, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], Layer::Concrete, [0.18, 0.18, 0.19], [0.0, -1.0, 0.0]);
                }
                // Portails aux bouts qui donnent à l'air libre.
                if k > 0 {
                    portal(mesh, path, a, wall_o, -1.0);
                }
                if k + 1 < runs.len() {
                    portal(mesh, path, b, wall_o, 1.0);
                }
            }
        }
    }
}

/// Le point `p` (plan, m) est-il sur l'emprise d'une route au sol autre que
/// celle des nœuds `own` (marge d'un mètre) ?
fn on_other_road(world: &World, p: [f32; 2], own: [u32; 2]) -> bool {
    let to_fixed = |v: f32| sim_core::Fixed::from_raw((f64::from(v) * 65536.0).round() as i64);
    let roads = world.roads();
    let point = sim_core::Point::new(to_fixed(p[0]), to_fixed(p[1]));
    let keep = |seg: &sim_core::RoadSegment| {
        let at_grade = |n: sim_core::NodeId| roads.node(n).is_none_or(|n| n.elevation.to_f32().abs() < sim_core::road::GRADE_SEPARATION_M as f32);
        [seg.a.raw(), seg.b.raw()] != own && [seg.b.raw(), seg.a.raw()] != own && at_grade(seg.a) && at_grade(seg.b)
    };
    roads
        .nearest_on_road_where(point, sim_core::Fixed::from_int(20), keep)
        .and_then(|(id, _, d)| roads.segment(id).map(|seg| d.to_f32() < seg.spec.reach_m().to_f32() + 1.0))
        .unwrap_or(false)
}

/// Culée d'un pont à l'abscisse `s` : voile en travers, du terrain au
/// dessous du tablier.
fn abutment(world: &World, mesh: &mut UrbanMesh, path: &Path, s: f32, reach: f32, tint: [f32; 3]) {
    let (c, n) = path.at(s.clamp(0.0, path.length()));
    let under = c[1] - DECK_M;
    let foot = [-reach, 0.0, reach]
        .iter()
        .map(|o| {
            let q = offset(c, n, *o, 0.0);
            ground_altitude_m(world, q[0], q[2])
        })
        .fold(f32::INFINITY, f32::min)
        - 1.0;
    if under - foot < 0.6 {
        return;
    }
    let mid = [c[0], (under + foot) * 0.5, c[2]];
    slab(mesh, mid, n, reach + 0.3, (under - foot) * 0.5, 0.6, Layer::Concrete, tint);
}

/// Portail de tunnel à l'abscisse `s` : tête en béton autour de
/// l'ouverture, tournée vers l'extérieur (`outward` = +1 : vers les `s`
/// croissants).
fn portal(mesh: &mut UrbanMesh, path: &Path, s: f32, opening: f32, outward: f32) {
    let (c, n) = path.at(s.clamp(0.0, path.length()));
    let d = [n[1] * outward, -n[0] * outward];
    let width = opening + 5.0;
    let height = TUNNEL_HEIGHT_M + 3.5;
    let concrete = [0.72, 0.71, 0.68];
    let p = |o: f32, y: f32, depth: f32| [c[0] + n[0] * o + d[0] * depth, c[1] + y, c[2] + n[1] * o + d[1] * depth];
    // Trois pans : gauche, droite, linteau ; face avant et arrière.
    let pieces = [(-width, -opening, 0.0, height), (opening, width, 0.0, height), (-opening, opening, TUNNEL_HEIGHT_M, height)];
    for (o0, o1, y0, y1) in pieces {
        for (depth, facing) in [(0.3, 1.0f32), (-0.3, -1.0)] {
            let quad = [p(o0, y0, depth), p(o1, y0, depth), p(o1, y1, depth), p(o0, y1, depth)];
            mesh.surface(&quad, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], Layer::Concrete, concrete, [d[0] * facing, 0.0, d[1] * facing]);
        }
        let cap = [p(o0, y1, -0.3), p(o1, y1, -0.3), p(o1, y1, 0.3), p(o0, y1, 0.3)];
        mesh.surface(&cap, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], Layer::Concrete, concrete, UP);
    }
}

/// Un banc de rue : milieu du siège au sol, et direction du regard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BenchSpot {
    pub center: [f32; 3],
    pub facing: [f32; 2],
}

/// Milieu du siège depuis la bordure (m), hauteur du siège, demi-longueur.
const BENCH_CURB_M: f32 = 0.42;
pub(crate) const BENCH_SEAT_M: f32 = 0.43;
pub(crate) const BENCH_HALF_M: f32 = 0.9;

/// Pavé orienté : centre, axe horizontal `x` (unitaire), demi-tailles le
/// long de `x`, en hauteur et en travers.
#[allow(clippy::too_many_arguments)]
pub(crate) fn slab(mesh: &mut UrbanMesh, c: [f32; 3], x: [f32; 2], hx: f32, hy: f32, hz: f32, layer: Layer, tint: [f32; 3]) {
    let z = [-x[1], x[0]];
    let p = |a: f32, b: f32, h: f32| [c[0] + x[0] * a * hx + z[0] * b * hz, c[1] + h * hy, c[2] + x[1] * a * hx + z[1] * b * hz];
    let [um, vm] = layer.size_m();
    let uv = |w: f32, h: f32| [[0.0, 0.0], [w / um, 0.0], [w / um, h / vm], [0.0, h / vm]];
    let (lx, ly, lz) = (2.0 * hx, 2.0 * hy, 2.0 * hz);
    mesh.polygon(&[p(-1.0, -1.0, 1.0), p(1.0, -1.0, 1.0), p(1.0, 1.0, 1.0), p(-1.0, 1.0, 1.0)], &uv(lx, lz), layer, tint, UP);
    mesh.polygon(&[p(-1.0, -1.0, -1.0), p(1.0, -1.0, -1.0), p(1.0, 1.0, -1.0), p(-1.0, 1.0, -1.0)], &uv(lx, lz), layer, tint, [0.0, -1.0, 0.0]);
    for (b, out) in [(-1.0f32, [-z[0], 0.0, -z[1]]), (1.0, [z[0], 0.0, z[1]])] {
        mesh.polygon(&[p(-1.0, b, -1.0), p(1.0, b, -1.0), p(1.0, b, 1.0), p(-1.0, b, 1.0)], &uv(lx, ly), layer, tint, out);
    }
    for (a, out) in [(-1.0f32, [-x[0], 0.0, -x[1]]), (1.0, [x[0], 0.0, x[1]])] {
        mesh.polygon(&[p(a, -1.0, -1.0), p(a, 1.0, -1.0), p(a, 1.0, 1.0), p(a, -1.0, 1.0)], &uv(lz, ly), layer, tint, out);
    }
}

/// Banc : siège et dossier en lattes de bois, deux piètements d'acier.
fn bench(mesh: &mut UrbanMesh, c: [f32; 3], facing: [f32; 2]) {
    let along = [facing[1], -facing[0]];
    let at = |f: f32, a: f32, y: f32| [c[0] + facing[0] * f + along[0] * a, c[1] + y, c[2] + facing[1] * f + along[1] * a];
    let wood = [0.62, 0.42, 0.26];
    let steel = [0.16, 0.17, 0.18];
    // Siège : trois lattes ; dossier : deux.
    for f in [-0.14, 0.0, 0.14] {
        slab(mesh, at(f, 0.0, BENCH_SEAT_M - 0.02), along, BENCH_HALF_M, 0.02, 0.06, Layer::Concrete, wood);
    }
    for y in [0.62, 0.78] {
        slab(mesh, at(-0.24, 0.0, y), along, BENCH_HALF_M, 0.05, 0.015, Layer::Concrete, wood);
    }
    for a in [-0.7, 0.7] {
        crate::urban::tube(mesh, at(0.17, a, 0.0), at(0.17, a, BENCH_SEAT_M - 0.04), 0.025, Layer::Concrete, steel);
        crate::urban::tube(mesh, at(-0.22, a, 0.0), at(-0.22, a, 0.86), 0.025, Layer::Concrete, steel);
        crate::urban::tube(mesh, at(-0.22, a, BENCH_SEAT_M - 0.06), at(0.19, a, BENCH_SEAT_M - 0.06), 0.02, Layer::Concrete, steel);
    }
}

/// Hauteur des lampadaires (m).
pub const LAMP_HEIGHT_M: f32 = 8.0;

/// Lampadaire : mât, crosse vers la chaussée, diffuseur (couche `Lamp`, qui
/// s'allume la nuit).
fn street_lamp(mesh: &mut UrbanMesh, path: &Path, s: f32, offset_m: f32, side: f32) {
    let (p, n) = path.at(s);
    let foot = offset(p, n, offset_m, CURB_M);
    let top = [foot[0], foot[1] + LAMP_HEIGHT_M, foot[2]];
    let reach = 1.9;
    let tip = [top[0] - n[0] * side * reach, top[1] + 0.25, top[2] - n[1] * side * reach];
    let steel = [0.32, 0.33, 0.35];
    crate::urban::tube(mesh, foot, top, 0.09, Layer::Concrete, steel);
    crate::urban::tube(mesh, top, tip, 0.05, Layer::Concrete, steel);
    // Diffuseur : un pavé sous le bout de la crosse.
    let d = [n[1], -n[0]];
    let c = [tip[0], tip[1] - 0.12, tip[2]];
    let (hl, hw, hh) = (0.38, 0.18, 0.1);
    let corner = |a: f32, b: f32, y: f32| [c[0] + d[0] * a + n[0] * b, c[1] + y, c[2] + d[1] * a + n[1] * b];
    let bottom = [corner(-hl, -hw, -hh), corner(hl, -hw, -hh), corner(hl, hw, -hh), corner(-hl, hw, -hh)];
    let uv = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    mesh.polygon(&bottom, &uv, Layer::Lamp, WHITE, [0.0, -1.0, 0.0]);
    let top_face = [corner(-hl, -hw, hh), corner(hl, -hw, hh), corner(hl, hw, hh), corner(-hl, hw, hh)];
    mesh.polygon(&top_face, &uv, Layer::Concrete, steel, UP);
    for i in 0..4 {
        let (a, b) = (i, (i + 1) % 4);
        let quad = [bottom[a], bottom[b], top_face[b], top_face[a]];
        let mid = [(bottom[a][0] + bottom[b][0]) * 0.5 - c[0], 0.0, (bottom[a][2] + bottom[b][2]) * 0.5 - c[2]];
        mesh.polygon(&quad, &uv, Layer::Lamp, WHITE, mid);
    }
}

/// Toute la voirie : routes, carrefours, îlots des ronds-points.
#[must_use]
pub fn road_mesh(world: &World, strips: &[RoadStrip]) -> UrbanMesh {
    road_network(world, strips).mesh
}

/// Bout d'un trottoir : ruban, côté (`false` gauche, `true` droit du sens
/// `a → b`), bout (`false` début, `true` fin).
pub(crate) type WalkEnd = (usize, bool, bool);

/// Deux trottoirs qui se suivent : au coin d'un carrefour (points du milieu
/// du coin, dessus du trottoir), ou dans le prolongement l'un de l'autre.
#[derive(Clone, Debug)]
pub(crate) struct WalkJoint {
    pub ends: [WalkEnd; 2],
    pub points: Vec<[f32; 3]>,
}

/// La voirie dessinée et ce qu'il faut pour y circuler.
pub(crate) struct RoadNetworkMesh {
    pub mesh: UrbanMesh,
    /// Rubans fusionnés, raccords de chacun à ses carrefours, et côté de
    /// l'îlot des anneaux.
    pub strips: Vec<RoadStrip>,
    pub caps: Vec<[EndCap; 2]>,
    pub inner_sides: Vec<Option<f32>>,
    pub walks: Vec<WalkJoint>,
    pub benches: Vec<BenchSpot>,
}

/// Abscisses du trottoir d'un côté (`0` gauche, `1` droit), après les
/// arrondis de bordure des carrefours.
pub(crate) fn sidewalk_span(caps: &[EndCap; 2], side: usize, total: f32) -> (f32, f32) {
    (caps[0].side[side].clamp(0.0, total * 0.5), (total - caps[1].side[side]).clamp(total * 0.5, total))
}

/// Voirie, raccords de chaque ruban à ses carrefours, suite des trottoirs.
pub(crate) fn road_network(world: &World, strips: &[RoadStrip]) -> RoadNetworkMesh {
    road_network_cached(world, strips, None)
}

/// Maillage d'un ruban gardé d'une construction à l'autre.
#[derive(Clone, Debug)]
struct CachedStrip {
    strip: RoadStrip,
    caps: [EndCap; 2],
    inner: Option<f32>,
    mesh: UrbanMesh,
    benches: Vec<BenchSpot>,
}

/// Rubans déjà maillés : à la pose d'une route, seuls les rubans changés et
/// leurs voisins (talus creusés dans le même sol) sont refaits.
#[derive(Debug, Default)]
pub(crate) struct RoadMeshCache {
    terrain: Option<u32>,
    strips: Vec<CachedStrip>,
}

/// Emprise `[x0, z0, x1, z1]` d'un ruban, élargie de `pad` (m).
fn strip_bounds(strip: &RoadStrip, pad: f32) -> [f32; 4] {
    let (mut x0, mut z0, mut x1, mut z1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in &strip.points {
        (x0, z0, x1, z1) = (x0.min(p[0]), z0.min(p[2]), x1.max(p[0]), z1.max(p[2]));
    }
    [x0 - pad, z0 - pad, x1 + pad, z1 + pad]
}

/// Comme [`road_network`], en reprenant du cache les rubans intacts (même
/// ruban, mêmes raccords, aucun ruban changé à portée de creusement).
pub(crate) fn road_network_cached(world: &World, strips: &[RoadStrip], cache: Option<&mut RoadMeshCache>) -> RoadNetworkMesh {
    // Le sol terrassé (même calcul que le maillage du sol) : les talus de
    // la voirie descendent jusqu'à lui.
    let carve = crate::nature::RoadCarve::new(strips);
    let per_segment = strips;
    let merged = merge_continuations(strips);
    let strips = merged.as_slice();
    let mut mesh = UrbanMesh::default();
    let mut ends: HashMap<u32, Vec<(usize, bool)>> = HashMap::new();
    for (i, strip) in strips.iter().enumerate() {
        ends.entry(strip.nodes[0]).or_default().push((i, true));
        ends.entry(strip.nodes[1]).or_default().push((i, false));
    }
    let mut caps = vec![[EndCap::default(); 2]; strips.len()];
    let mut junctions = 0u32;
    let mut walks = Vec::new();
    let inner_sides: Vec<Option<f32>> = strips
        .iter()
        .map(|strip| {
            strip.ring_center.map(|c| {
                let path = Path::new(&strip.points);
                let (p, n) = path.at(0.0);
                if (c[0] - p[0]) * n[0] + (c[1] - p[2]) * n[1] > 0.0 { 1.0 } else { -1.0 }
            })
        })
        .collect();
    // Ordre déterministe des nœuds (le HashMap n'est pas ordonné).
    let mut nodes: Vec<_> = ends.into_iter().collect();
    nodes.sort_by_key(|(id, _)| *id);
    for (node, list) in &nodes {
        let arms: Vec<Arm> = list.iter().map(|&(i, start)| Arm::new(&strips[i], i, start, inner_sides[i])).collect();
        // Musoir : une bretelle quitte (ou rejoint) une chaussée en biais.
        // Pas de carrefour : la chaussée continue, la bretelle commence là
        // où son bord quitte celui de la chaussée.
        if let Some((main_a, main_b, ramp, along, core)) = gore(&arms) {
            let (ka, kb) = (list[main_a], list[main_b]);
            let end_normal = |k: usize, start: bool| {
                let path = Path::new(&strips[k].points);
                if start { path.normals[0] } else { *path.normals.last().unwrap_or(&[0.0, 1.0]) }
            };
            let (na, nb) = (end_normal(ka.0, ka.1), end_normal(kb.0, kb.1));
            let flip = if ka.1 == kb.1 { -1.0 } else { 1.0 };
            let m = [na[0] + nb[0] * flip, na[1] + nb[1] * flip];
            let l = (m[0] * m[0] + m[1] * m[1]).sqrt();
            if l > 1e-3 {
                let m = [m[0] / l, m[1] / l];
                caps[ka.0][usize::from(!ka.1)].normal = Some(m);
                caps[kb.0][usize::from(!kb.1)].normal = Some([m[0] * flip, m[1] * flip]);
            }
            let kr = list[ramp];
            caps[kr.0][usize::from(!kr.1)].core = core;
            // Voie d'accélération (bretelle qui entre) ou de décélération
            // (qui sort) : sur la chaussée d'en face, côté bretelle.
            // Et sur la chaussée qui suit la bretelle, jusqu'à ce qu'elle
            // s'en détache (pas d'encoche au musoir).
            {
                let (r, main, opposite) = (&arms[ramp], &arms[along], if along == main_a { main_b } else { main_a });
                let (p, _) = r.track_at(core.max(4.0));
                // Bord extérieur de la bretelle, du nœud au détachement.
                let ramp_lanes = Profile::of(r.spec).lanes();
                let lanes_half = ramp_lanes.last().map_or(0.0, |l| l.1).max(-ramp_lanes.first().map_or(0.0, |l| l.0));
                let flare: [[f32; 3]; 5] = std::array::from_fn(|i| {
                    let (q, _) = r.track_at(core * i as f32 / 4.0);
                    let (dx, dz) = (q[0] - r.node[0], q[1] - r.node[2]);
                    let center = (dx * main.dir[1] - dz * main.dir[0]).abs();
                    [(dx * main.dir[0] + dz * main.dir[1]).max(0.0), center + r.half, center - lanes_half + LINE_M]
                });
                for (k, length, flare) in [(list[opposite], AUX_LANE_M, None), (list[along], flare[4][0], Some(flare))] {
                    let n = end_normal(k.0, k.1);
                    let lateral = (p[0] - r.node[0]) * n[0] + (p[1] - r.node[2]) * n[1];
                    if lateral.abs() > 0.5 && length > 1.0 {
                        let cap = &mut caps[k.0][usize::from(!k.1)];
                        cap.aux = Some((lateral.signum(), length));
                        cap.flare = flare;
                    }
                }
            }
            continue;
        }
        if !junction_needed(&arms) {
            if let [(i, si), (j, sj)] = list.as_slice() {
                // Continuité : normale commune aux deux bouts (moyenne).
                let end_normal = |k: usize, start: bool| {
                    let path = Path::new(&strips[k].points);
                    if start { path.normals[0] } else { *path.normals.last().unwrap_or(&[0.0, 1.0]) }
                };
                let (na, nb) = (end_normal(*i, *si), end_normal(*j, *sj));
                // Même sens de marche ⇔ l'un finit où l'autre commence.
                let flip = if si == sj { -1.0 } else { 1.0 };
                let m = [na[0] + nb[0] * flip, na[1] + nb[1] * flip];
                let l = (m[0] * m[0] + m[1] * m[1]).sqrt();
                if l > 1e-3 {
                    let m = [m[0] / l, m[1] / l];
                    caps[*i][usize::from(!*si)].normal = Some(m);
                    caps[*j][usize::from(!*sj)].normal = Some([m[0] * flip, m[1] * flip]);
                    let walk = |k: usize, right: bool| {
                        Profile::of(strips[k].spec).sidewalk > 0.0 && strips[k].progress >= 1.0 && inner_sides[k] != Some(if right { 1.0 } else { -1.0 })
                    };
                    for right in [false, true] {
                        let other = right == (flip > 0.0);
                        if walk(*i, right) && walk(*j, other) {
                            walks.push(WalkJoint { ends: [(*i, right, !*si), (*j, other, !*sj)], points: Vec::new() });
                        }
                    }
                }
            }
            continue;
        }
        let ring_node = arms.iter().any(|a| strips[a.strip].ring_center.is_some());
        junctions += 1;
        let setting = world.roads().junction(sim_core::NodeId::new(*node));
        junction(world, &carve, &mut mesh, &arms, (ring_node, setting), junctions, &mut caps, &mut walks);
    }

    // Les rubans sont indépendants : calculés en parallèle, assemblés dans
    // l'ordre (même maillage qu'en série, quatre à huit fois plus vite).
    let mut benches = Vec::new();
    let threads = std::thread::available_parallelism().map_or(1, std::num::NonZero::get).min(16);
    // Rubans repris du cache : identiques, et loin de tout ruban changé.
    let terrain = world.terrain_revision();
    let old: &[CachedStrip] = match cache.as_deref() {
        Some(c) if c.terrain == Some(terrain) => &c.strips,
        _ => &[],
    };
    let mut reused: Vec<Option<usize>> = vec![None; strips.len()];
    if !old.is_empty() {
        let mut by_nodes: HashMap<[u32; 2], Vec<usize>> = HashMap::new();
        for (k, c) in old.iter().enumerate() {
            by_nodes.entry(c.strip.nodes).or_default().push(k);
        }
        let same = |i: usize| by_nodes.get(&strips[i].nodes).and_then(|ks| ks.iter().copied().find(|&k| old[k].strip == strips[i]));
        // Emprises des rubans ajoutés ou retirés, élargies de la portée du
        // creusement du sol (comme pour le sol).
        let pad = |s: &RoadStrip| Profile::of(s.spec).reach() + 24.0;
        let mut kept = vec![false; old.len()];
        let mut touched: Vec<[f32; 4]> = Vec::new();
        for (i, strip) in strips.iter().enumerate() {
            match same(i) {
                Some(k) => kept[k] = true,
                None => touched.push(strip_bounds(strip, pad(strip))),
            }
        }
        touched.extend(old.iter().zip(&kept).filter(|(_, k)| !**k).map(|(c, _)| strip_bounds(&c.strip, pad(&c.strip))));
        let overlaps = |a: [f32; 4], b: [f32; 4]| a[2] >= b[0] && a[0] <= b[2] && a[3] >= b[1] && a[1] <= b[3];
        for i in 0..strips.len() {
            let Some(k) = same(i) else { continue };
            let c = &old[k];
            let bounds = strip_bounds(&strips[i], Profile::of(strips[i].spec).reach() + 2.0);
            if c.caps == caps[i] && c.inner == inner_sides[i] && !touched.iter().any(|t| overlaps(bounds, *t)) {
                reused[i] = Some(k);
            }
        }
    }
    let jobs: Vec<_> = strips.iter().zip(&caps).zip(&inner_sides).enumerate().filter(|(i, _)| reused[*i].is_none()).collect();
    // Chaque fil prend le ruban libre suivant (les longs rubans d'autoroute
    // ne bloquent pas un lot entier).
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut pieces: Vec<(usize, (UrbanMesh, Vec<BenchSpot>))> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..threads)
            .map(|_| {
                let (carve, jobs, next) = (&carve, &jobs, &next);
                scope.spawn(move || {
                    let mut done = Vec::new();
                    loop {
                        let n = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some((i, ((strip, cap), inner))) = jobs.get(n) else { break };
                        let i = *i;
                        let mut piece = UrbanMesh::default();
                        let spots = road(world, Some(carve), &mut piece, strip, **cap, **inner);
                        done.push((i, (piece, spots)));
                    }
                    done
                })
            })
            .collect();
        handles.into_iter().flat_map(|h| h.join().expect("tronçon de voirie")).collect()
    });
    for (i, k) in reused.iter().enumerate() {
        if let Some(k) = k {
            pieces.push((i, (old[*k].mesh.clone(), old[*k].benches.clone())));
        }
    }
    pieces.sort_unstable_by_key(|(i, _)| *i);
    for (_, (piece, spots)) in &pieces {
        mesh.append(piece);
        benches.extend_from_slice(spots);
    }
    if let Some(cache) = cache {
        cache.terrain = Some(terrain);
        cache.strips = pieces
            .into_iter()
            .map(|(i, (piece, spots))| CachedStrip { strip: strips[i].clone(), caps: caps[i], inner: inner_sides[i], mesh: piece, benches: spots })
            .collect();
    }
    // Îlots centraux des ronds-points : pelouse surélevée bordée.
    for roundabout in world.roads().roundabouts() {
        let Some(strip) = strips
            .iter()
            .find(|s| s.ring_center.is_some_and(|c| (c[0] - roundabout.center.x.to_f32()).abs() < 0.01 && (c[1] - roundabout.center.y.to_f32()).abs() < 0.01))
        else {
            continue;
        };
        let c = [roundabout.center.x.to_f32(), strip.points[0][1], roundabout.center.y.to_f32()];
        let r = roundabout.radius_m.to_f32() - Profile::of(roundabout.spec).half_width();
        if r > 1.0 {
            draw_island(&mut mesh, c, r, roundabout.island, roundabout.center.x.to_f32() * 0.37 + roundabout.center.y.to_f32() * 0.11);
            skirt_disc(world, &mut mesh, c, r);
        }
    }
    // Raquettes au bout des impasses.
    for cul in cul_de_sacs(strips) {
        draw_cul_de_sac(world, &carve, &mut mesh, &cul);
    }
    // Chaussées usées (règles 37) : fissures, rapiéçages.
    wear_decals(world, per_segment, &mut mesh);
    RoadNetworkMesh { mesh, strips: merged, caps, inner_sides, walks, benches }
}

// ------------------------------------------------------------------ usure

/// Segment d'un ruban (ses deux nœuds en désignent un seul).
fn strip_segment(world: &World, strip: &RoadStrip) -> Option<sim_core::SegmentId> {
    let roads = world.roads();
    roads.neighbors(sim_core::NodeId::new(strip.nodes[0])).iter().map(|e| e.segment).find(|id| {
        roads.segment(*id).is_some_and(|s| {
            let ends = [s.a.raw(), s.b.raw()];
            ends.contains(&strip.nodes[0]) && ends.contains(&strip.nodes[1])
        })
    })
}

/// Fissures et rapiéçages sur les chaussées usées (règles 37) : d'autant
/// plus nombreux que l'usure est avancée, placés par un tirage propre à
/// chaque segment (la même route se dessine toujours pareil).
fn wear_decals(world: &World, strips: &[RoadStrip], mesh: &mut UrbanMesh) {
    if !world.roads().wear_rules() {
        return;
    }
    for strip in strips {
        if strip.progress < 1.0 || strip.points.len() < 2 || strip.ring_center.is_some() {
            continue;
        }
        let Some(id) = strip_segment(world, strip) else { continue };
        let stage = world.roads().wear_stage(id);
        if stage == 0 {
            continue;
        }
        let profile = Profile::of(strip.spec);
        if profile.surface != Layer::Asphalt {
            continue;
        }
        let path = Path::new(&strip.points);
        let length = path.length();
        let ch = profile.carriage_half() - 0.4;
        if length < 8.0 || ch < 0.5 {
            continue;
        }
        let mut seed = u64::from(id.raw()).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 40) as f32 / (1u64 << 24) as f32
        };
        let lift = |p: [f32; 3], dy: f32| [p[0], p[1] + dy, p[2]];
        let quad = |mesh: &mut UrbanMesh, corners: [(f32, f32); 4], dy: f32, tint: [f32; 3]| {
            let pts = corners.map(|(s, o)| lift(offset_point(&path, s.clamp(0.0, length), o), dy));
            mesh.surface(&pts, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], Layer::Asphalt, tint, UP);
        };
        // Rapiéçages (chaussée abîmée) : rectangles d'enrobé plus sombre.
        if stage >= 2 {
            for _ in 0..(length / 14.0) as usize {
                let (s0, o0) = (3.0 + next() * (length - 8.0), -ch + next() * (2.0 * ch - 1.0));
                let (ls, lo) = (1.2 + next() * 1.8, 0.7 + next() * 0.9);
                let o1 = (o0 + lo).min(ch);
                quad(mesh, [(s0, o0), (s0 + ls, o0), (s0 + ls, o1), (s0, o1)], PAINT_LIFT_M * 0.3, [0.5, 0.5, 0.53]);
            }
        }
        // Fissures : lignes brisées, surtout dans le sens de la route.
        let per = if stage >= 2 { 5.0 } else { 11.0 };
        for _ in 0..(length / per) as usize {
            let mut at = (2.0 + next() * (length - 4.0), -ch + next() * 2.0 * ch);
            for _ in 0..(3 + (next() * 3.0) as usize) {
                let step = (0.5 + next() * 0.8, (next() - 0.5) * 0.9);
                let to = (at.0 + step.0, (at.1 + step.1).clamp(-ch, ch));
                let (ds, d_o) = (to.0 - at.0, to.1 - at.1);
                let l = (ds * ds + d_o * d_o).sqrt().max(1e-3);
                let w = 0.025 + next() * 0.02;
                let n = (-d_o / l * w, ds / l * w);
                let corners = [(at.0 - n.0, at.1 - n.1), (to.0 - n.0, to.1 - n.1), (to.0 + n.0, to.1 + n.1), (at.0 + n.0, at.1 + n.1)];
                quad(mesh, corners, PAINT_LIFT_M * 0.6, [0.16, 0.16, 0.17]);
                at = to;
            }
        }
    }
}

// ------------------------------------------------------------------ carrefours
//
// Chaque route qui aboutit à un carrefour en est un « bras », de direction
// `d` (s'éloignant du nœud) et de normale `r` (d tourné d'un quart de tour
// vers les angles croissants). Entre deux bras voisins (dans l'ordre des
// angles), la bordure suit un arc tangent aux deux bords de chaussée : son
// rayon dépend des trottoirs, et il est réduit si les bras sont courts. Le
// carrefour est le polygone fermé par ces arcs et par les extrémités des
// bras ; les trottoirs font le tour des coins en arcs concentriques.

/// Fusionne les rubans qui se prolongent simplement (même type, même état
/// de chantier, nœud de passage sans carrefour) : un carrefour voit alors la
/// vraie longueur de ses bras, et la chaussée n'a pas de couture entre deux
/// tronçons. Les anneaux de rond-point restent séparés.
#[must_use]
pub(crate) fn merge_continuations(strips: &[RoadStrip]) -> Vec<RoadStrip> {
    merge_with_pieces(strips).into_iter().map(|(strip, _)| strip).collect()
}

/// Comme [`merge_continuations`], avec pour chaque ruban fusionné les rubans
/// d'origine qui le composent, dans l'ordre : (indice, parcouru à l'endroit).
#[must_use]
pub(crate) fn merge_with_pieces(strips: &[RoadStrip]) -> Vec<(RoadStrip, Vec<(usize, bool)>)> {
    let mut ends: HashMap<u32, Vec<(usize, bool)>> = HashMap::new();
    for (i, strip) in strips.iter().enumerate() {
        ends.entry(strip.nodes[0]).or_default().push((i, true));
        ends.entry(strip.nodes[1]).or_default().push((i, false));
    }
    let mergeable = |a: &RoadStrip, b: &RoadStrip| {
        a.spec == b.spec && (a.progress - b.progress).abs() < 1e-6 && a.ring_center.is_none() && b.ring_center.is_none() && a.walled == b.walled
    };
    // Voisin de continuité de chaque bout : (ruban, son bout).
    let mut link: HashMap<(usize, bool), (usize, bool)> = HashMap::new();
    let mut nodes: Vec<_> = ends.iter().collect();
    nodes.sort_by_key(|(id, _)| **id);
    for (_, list) in nodes {
        if let [(i, si), (j, sj)] = list.as_slice() {
            if i == j || !mergeable(&strips[*i], &strips[*j]) {
                continue;
            }
            // Deux bouts de même nature (deux débuts ou deux fins) : l'un est
            // retourné, ce qui échange ses voies ; seulement si symétrique.
            let spec = strips[*i].spec;
            if si == sj && spec.forward_lanes != spec.backward_lanes {
                continue;
            }
            let arms = [Arm::new(&strips[*i], *i, *si, None), Arm::new(&strips[*j], *j, *sj, None)];
            if junction_needed(&arms) {
                continue;
            }
            link.insert((*i, *si), (*j, *sj));
            link.insert((*j, *sj), (*i, *si));
        }
    }
    let mut used = vec![false; strips.len()];
    let mut out = Vec::with_capacity(strips.len());
    for first in 0..strips.len() {
        if used[first] {
            continue;
        }
        // Remonte jusqu'au début de la chaîne (côté `a` du premier ruban).
        let (mut k, mut entry_start) = (first, true);
        let mut guard = 0;
        while let Some(&(prev, prev_start)) = link.get(&(k, entry_start)) {
            if prev == first || guard > strips.len() {
                break;
            }
            // On entre dans `prev` par le bout `prev_start` : son autre bout
            // est l'entrée suivante vers l'amont.
            k = prev;
            entry_start = !prev_start;
            guard += 1;
        }
        // Parcourt la chaîne de l'amont vers l'aval.
        let mut chain: Vec<(usize, bool)> = Vec::new(); // (ruban, à l'endroit ?)
        let (mut cur, mut forward) = (k, entry_start);
        loop {
            if used[cur] {
                break;
            }
            used[cur] = true;
            chain.push((cur, forward));
            let exit = !forward; // bout de sortie : la fin si à l'endroit
            match link.get(&(cur, exit)) {
                Some(&(next, next_start)) if !used[next] => {
                    cur = next;
                    forward = next_start;
                }
                _ => break,
            }
        }
        let mut merged: Option<RoadStrip> = None;
        let pieces = chain.clone();
        for (index, forward) in chain {
            let mut piece = strips[index].clone();
            if !forward {
                piece.points.reverse();
                piece.structure.reverse();
                piece.nodes.swap(0, 1);
                // Sens de circulation inversé : les voies « aller » changent
                // de côté.
                std::mem::swap(&mut piece.spec.forward_lanes, &mut piece.spec.backward_lanes);
            }
            merged = Some(match merged {
                None => piece,
                Some(mut m) => {
                    m.points.extend(piece.points.into_iter().skip(1));
                    m.structure.extend(piece.structure.into_iter().skip(1));
                    m.nodes[1] = piece.nodes[1];
                    m
                }
            });
        }
        out.extend(merged.map(|m| (m, pieces)));
    }
    out
}

/// Un bras de carrefour.
#[derive(Clone, Copy, Debug)]
struct Arm {
    strip: usize,
    /// Le bras part-il du début (`a`) du ruban ?
    start: bool,
    node: [f32; 3],
    dir: [f32; 2],
    angle: f32,
    half: f32,
    /// Trottoir à gauche (`-r`) et à droite (`+r`) en s'éloignant du nœud.
    walk: [f32; 2],
    length: f32,
    open: bool,
    ring: bool,
    class: RoadClass,
    surface: Layer,
    spec: RoadSpec,
    /// Tracé réel du bras depuis le nœud : points et normale `r` locale,
    /// tous les `track_step` mètres (un bras courbe ne suit pas sa tangente).
    track: [([f32; 2], [f32; 2]); ARM_SAMPLES],
    track_step: f32,
    /// Hauteur de chaussée du tracé aux mêmes échantillons (le carrefour
    /// suit la pente de ses bras : pas de marche à leur raccord).
    heights: [f32; ARM_SAMPLES],
}

/// Échantillons du tracé d'un bras.
const ARM_SAMPLES: usize = 17;

impl Arm {
    fn new(strip: &RoadStrip, index: usize, start: bool, inner_side: Option<f32>) -> Self {
        let path = Path::new(&strip.points);
        let length = path.length();
        let probe = (length * 0.5).min(3.0);
        let (node, far) = if start { (strip.points[0], path.at(probe).0) } else { (strip.points[strip.points.len() - 1], path.at(length - probe).0) };
        let d = [far[0] - node[0], far[2] - node[2]];
        let l = (d[0] * d[0] + d[1] * d[1]).sqrt().max(1e-6);
        let dir = [d[0] / l, d[1] / l];
        let profile = Profile::of(strip.spec);
        let has = |side: f32| if profile.sidewalk > 0.0 && inner_side != Some(side) { profile.sidewalk } else { 0.0 };
        // À droite en s'éloignant = côté droit du ruban s'il part d'ici.
        let walk = if start { [has(-1.0), has(1.0)] } else { [has(1.0), has(-1.0)] };
        let reach_len = (length * 0.5).min(48.0);
        let track_step = reach_len / (ARM_SAMPLES - 1) as f32;
        let mut track = [([0.0f32; 2], [0.0f32; 2]); ARM_SAMPLES];
        let mut heights = [0.0f32; ARM_SAMPLES];
        for (k, slot) in track.iter_mut().enumerate() {
            let t = track_step * k as f32;
            let (p, n) = path.at(if start { t } else { length - t });
            heights[k] = p[1];
            // `r` (vers les angles croissants) = droite du ruban s'il part
            // d'ici, sa gauche sinon.
            let r = if start { n } else { [-n[0], -n[1]] };
            *slot = ([p[0], p[2]], r);
        }
        Self {
            strip: index,
            start,
            node,
            dir,
            angle: dir[1].atan2(dir[0]),
            half: profile.half_width(),
            walk,
            length,
            open: strip.progress >= 1.0,
            ring: strip.ring_center.is_some(),
            class: strip.spec.class,
            surface: profile.surface,
            spec: strip.spec,
            track,
            track_step,
            heights,
        }
    }

    /// Hauteur de chaussée du tracé à `t` mètres du nœud.
    fn height_at(&self, t: f32) -> f32 {
        let step = self.track_step.max(1e-4);
        let f = (t.max(0.0) / step).min((ARM_SAMPLES - 1) as f32);
        let i = (f.floor() as usize).min(ARM_SAMPLES - 2);
        let k = f - i as f32;
        self.heights[i] + (self.heights[i + 1] - self.heights[i]) * k
    }

    /// Point et normale `r` du tracé à `t` mètres du nœud (au-delà des
    /// échantillons : prolongé en ligne droite).
    fn track_at(&self, t: f32) -> ([f32; 2], [f32; 2]) {
        let step = self.track_step.max(1e-4);
        let f = (t.max(0.0) / step).min((ARM_SAMPLES - 1) as f32);
        let i = (f.floor() as usize).min(ARM_SAMPLES - 2);
        let k = f - i as f32;
        let ((pa, na), (pb, nb)) = (self.track[i], self.track[i + 1]);
        let mut p = [pa[0] + (pb[0] - pa[0]) * k, pa[1] + (pb[1] - pa[1]) * k];
        let n = [na[0] + (nb[0] - na[0]) * k, na[1] + (nb[1] - na[1]) * k];
        let l = (n[0] * n[0] + n[1] * n[1]).sqrt().max(1e-6);
        let n = [n[0] / l, n[1] / l];
        let beyond = t - step * (ARM_SAMPLES - 1) as f32;
        if beyond > 0.0 {
            // Tangente = normale tournée d'un quart de tour (s'éloigne du nœud).
            p = [p[0] + n[1] * beyond, p[1] - n[0] * beyond];
        }
        (p, n)
    }

    fn normal(&self) -> [f32; 2] {
        [-self.dir[1], self.dir[0]]
    }

    /// Point du tracé à `t` mètres du nœud, décalé de `o` le long de `r`,
    /// à la hauteur de la chaussée en ce point, plus `lift`.
    fn at(&self, t: f32, o: f32, lift: f32) -> [f32; 3] {
        let (p, r) = self.track_at(t);
        [p[0] + r[0] * o, self.height_at(t) + lift, p[1] + r[1] * o]
    }
}

/// Un nœud demande-t-il un carrefour ? Oui dès trois bras, ou deux bras qui
/// ne se prolongent pas (coude).
fn junction_needed(arms: &[Arm]) -> bool {
    match arms {
        [] | [_] => false,
        [a, b] => a.dir[0] * b.dir[0] + a.dir[1] * b.dir[1] > -0.94,
        _ => true,
    }
}

/// Musoir d'autoroute : trois bras d'autoroute, deux qui se prolongent
/// (la chaussée) et une bretelle à moins de 35° de l'un d'eux. Renvoie les
/// deux bras de la chaussée, la bretelle, et la longueur de bretelle
/// cachée sous la chaussée (jusqu'à ce que leurs bords se quittent).
fn gore(arms: &[Arm]) -> Option<(usize, usize, usize, usize, f32)> {
    if arms.len() != 3 || arms.iter().any(|a| a.class != RoadClass::Highway) {
        return None;
    }
    let dot = |a: [f32; 2], b: [f32; 2]| a[0] * b[0] + a[1] * b[1];
    // La bretelle est le bras le plus étroit (une boucle de trèfle part
    // presque dans l'axe : la chaussée passerait sinon pour la bretelle).
    let mut candidates = [0usize, 1, 2];
    candidates.sort_by(|&a, &b| arms[a].half.total_cmp(&arms[b].half).then(a.cmp(&b)));
    for ramp in candidates {
        let (i, j) = ((ramp + 1) % 3, (ramp + 2) % 3);
        if dot(arms[i].dir, arms[j].dir) > -0.94 {
            continue;
        }
        let r = &arms[ramp];
        let along = if dot(r.dir, arms[i].dir) >= dot(r.dir, arms[j].dir) { i } else { j };
        let main = &arms[along];
        if dot(r.dir, main.dir) < 0.82 {
            continue;
        }
        let clear = main.half + r.half - 0.6;
        let mut core = r.length * 0.6;
        let mut t = 0.0;
        while t < r.length * 0.6 {
            let (p, _) = r.track_at(t);
            let (dx, dy) = (p[0] - r.node[0], p[1] - r.node[2]);
            if (dx * main.dir[1] - dy * main.dir[0]).abs() >= clear {
                core = t;
                break;
            }
            t += 1.0;
        }
        return Some((i, j, ramp, along, core));
    }
    None
}

/// Coin entre deux bras voisins.
#[derive(Clone, Copy, Debug)]
enum CornerShape {
    /// Arc de bordure de centre `c`, rayon `r`, de l'angle `a0` sur `sweep`.
    Fillet { c: [f32; 2], r: f32, r_end: f32, a0: f32, sweep: f32 },
    /// Bras presque opposés ou angle rentrant : arc autour du nœud.
    Around { a0: f32, sweep: f32 },
    /// Pan coupé droit de `pa` à `pb` (angle trop aigu pour un arrondi,
    /// anneau de rond-point côté îlot).
    Straight { pa: [f32; 2], pb: [f32; 2], out: [f32; 2] },
}

#[derive(Clone, Copy, Debug)]
struct Corner {
    /// Tangence sur le bord droit du premier bras, gauche du second.
    t_a: f32,
    t_b: f32,
    shape: CornerShape,
}

/// Rayon de bordure entre deux bras.
fn corner_radius(a: &Arm, b: &Arm, walk: f32) -> f32 {
    if a.class == RoadClass::Highway || b.class == RoadClass::Highway {
        12.0
    } else if walk > 0.0 {
        walk + 3.5
    } else {
        6.0
    }
}

fn corner(a: &Arm, b: &Arm) -> Corner {
    use std::f32::consts::PI;
    let delta = (b.angle - a.angle).rem_euclid(std::f32::consts::TAU);
    let (ra, rb) = (a.normal(), b.normal());
    let straight = |t_a: f32, t_b: f32| {
        let pa = a.at(t_a, a.half, 0.0);
        let pb = b.at(t_b, -b.half, 0.0);
        let (pa, pb) = ([pa[0], pa[2]], [pb[0], pb[2]]);
        let d = [pb[0] - pa[0], pb[1] - pa[1]];
        let l = (d[0] * d[0] + d[1] * d[1]).sqrt().max(1e-6);
        let mut out = [d[1] / l, -d[0] / l];
        let mid = [(pa[0] + pb[0]) * 0.5 - a.node[0], (pa[1] + pb[1]) * 0.5 - a.node[2]];
        if out[0] * mid[0] + out[1] * mid[1] < 0.0 {
            out = [-out[0], -out[1]];
        }
        Corner { t_a, t_b, shape: CornerShape::Straight { pa, pb, out } }
    };
    // Deux tronçons d'anneau, côté îlot : l'anneau continue, sans arrondi.
    if a.ring && b.ring && delta < PI {
        return straight(0.0, 0.0);
    }
    if delta < 0.9 * PI && delta > 0.05 {
        // Bord droit de `a` : nœud + ra·ha + da·t ; bord gauche de `b` :
        // nœud − rb·hb + db·u. Intersection des deux droites.
        let rhs = [-(rb[0] * b.half + ra[0] * a.half), -(rb[1] * b.half + ra[1] * a.half)];
        let det = -a.dir[0] * b.dir[1] + b.dir[0] * a.dir[1];
        let (t, u) =
            if det.abs() < 1e-6 { (0.0, 0.0) } else { ((rhs[0] * -b.dir[1] + b.dir[0] * rhs[1]) / det, (a.dir[0] * rhs[1] - a.dir[1] * rhs[0]) / det) };
        let walk = a.walk[1].max(b.walk[0]);
        let half_tan = (delta * 0.5).tan().max(1e-3);
        let mut r = corner_radius(a, b, walk);
        let mut reach = r / half_tan;
        // Les bras courts gardent un bout de chaussée propre.
        let room = 0.42 * a.length.min(b.length) - t.max(u).max(0.0);
        if reach > room {
            reach = room.max(0.2);
            r = reach * half_tan;
        }
        let (t_a, t_b) = ((t + reach).max(0.0), (u + reach).max(0.0));
        // Géométrie dégénérée (bras trop courts, angle très aigu) : pan coupé.
        if t < 0.0 || u < 0.0 || r < 1.0 {
            return straight(t_a, t_b);
        }
        // Bras courbes : l'arrondi est recalculé entre les tangentes *locales*
        // des deux bords, là où il les touche (tangent des deux côtés, pas
        // de marche avec les trottoirs des bras).
        let away = |arm: &Arm, t: f32| {
            let (_, n) = arm.track_at(t);
            [n[1], -n[0]]
        };
        let (pa0, pb0) = (a.at(t_a, a.half, 0.0), b.at(t_b, -b.half, 0.0));
        let (pa0, pb0) = ([pa0[0], pa0[2]], [pb0[0], pb0[2]]);
        let (da, db) = (away(a, t_a), away(b, t_b));
        let det = da[0] * -db[1] + db[0] * da[1];
        if det.abs() < 1e-4 {
            return straight(t_a, t_b);
        }
        let q = [pb0[0] - pa0[0], pb0[1] - pa0[1]];
        let lambda = (q[0] * -db[1] + db[0] * q[1]) / det;
        let mu = (da[0] * q[1] - da[1] * q[0]) / det;
        let corner_p = [pa0[0] + da[0] * lambda, pa0[1] + da[1] * lambda];
        let phi = (da[0] * db[0] + da[1] * db[1]).clamp(-1.0, 1.0).acos();
        let local_tan = (phi * 0.5).tan().max(1e-3);
        let reach_local = r / local_tan;
        // Le coin P est à `t + λ` le long de `a` (et `t + μ` le long de `b`) ;
        // les points de tangence sont au-delà, à `reach_local`.
        let (t_a, t_b) = (t_a + lambda + reach_local, t_b + mu + reach_local);
        if t_a < 0.0 || t_b < 0.0 || t_a > 0.45 * a.length || t_b > 0.45 * b.length {
            return straight(t_a.max(0.0), t_b.max(0.0));
        }
        let pa = [corner_p[0] + da[0] * reach_local, 0.0, corner_p[1] + da[1] * reach_local];
        let pb = [corner_p[0] + db[0] * reach_local, 0.0, corner_p[1] + db[1] * reach_local];
        let bis = [da[0] + db[0], da[1] + db[1]];
        let bl = (bis[0] * bis[0] + bis[1] * bis[1]).sqrt().max(1e-6);
        let dist_c = r / (phi * 0.5).sin().max(1e-3);
        let c = [corner_p[0] + bis[0] / bl * dist_c, corner_p[1] + bis[1] / bl * dist_c];
        let r_end = r;
        let a0 = (pa[2] - c[1]).atan2(pa[0] - c[0]);
        let a1 = (pb[2] - c[1]).atan2(pb[0] - c[0]);
        // L'arc fait le petit tour, du côté de la chaussée.
        let mut sweep = (a1 - a0).rem_euclid(std::f32::consts::TAU);
        if sweep > PI {
            sweep -= std::f32::consts::TAU;
        }
        if (r_end - r).abs() > r * 0.5 {
            return straight(t_a, t_b);
        }
        Corner { t_a, t_b, shape: CornerShape::Fillet { c, r, r_end, a0, sweep } }
    } else {
        let a0 = ra[1].atan2(ra[0]);
        let sweep = (delta - PI).max(0.0);
        Corner { t_a: 0.0, t_b: 0.0, shape: CornerShape::Around { a0, sweep } }
    }
}

/// Point (et normale extérieure) d'un coin à la fraction `f` de son arc.
type CornerCurve = Box<dyn Fn(f32) -> ([f32; 2], [f32; 2])>;

/// Points d'un coin, du bord droit de `a` au bord gauche de `b`, décalés de
/// `inset` vers l'extérieur de la chaussée (0 : la bordure). Renvoie aussi la
/// normale horizontale vers l'extérieur (côté trottoir) de chaque point.
fn corner_points(cn: &Corner, a: &Arm, b: &Arm, inset: [f32; 2], lift: f32) -> Vec<([f32; 3], [f32; 2])> {
    // La hauteur passe de celle du bras `a` (au point de tangence) à celle
    // du bras `b`.
    let (ya, yb) = (a.height_at(cn.t_a) + lift, b.height_at(cn.t_b) + lift);
    let (steps, pts): (usize, CornerCurve) = match cn.shape {
        CornerShape::Fillet { c, r, r_end, a0, sweep } => {
            let steps = ((sweep.abs().to_degrees() / 9.0).ceil() as usize).max(2);
            (
                steps,
                Box::new(move |f: f32| {
                    let ang = a0 + sweep * f;
                    let k = inset[0] + (inset[1] - inset[0]) * f;
                    let rr = (r + (r_end - r) * f - k).max(0.3);
                    ([c[0] + rr * ang.cos(), c[1] + rr * ang.sin()], [-ang.cos(), -ang.sin()])
                }),
            )
        }
        CornerShape::Straight { pa, pb, out } => (
            1,
            Box::new(move |f: f32| {
                let k = inset[0] + (inset[1] - inset[0]) * f;
                ([pa[0] + (pb[0] - pa[0]) * f + out[0] * k, pa[1] + (pb[1] - pa[1]) * f + out[1] * k], out)
            }),
        ),
        CornerShape::Around { a0, sweep } => {
            let steps = ((sweep.to_degrees() / 9.0).ceil() as usize).max(1);
            let (node, ha, hb) = ([a.node[0], a.node[2]], a.half, b.half);
            (
                steps,
                Box::new(move |f: f32| {
                    let ang = a0 + sweep * f;
                    let rr = ha + (hb - ha) * f + inset[0] + (inset[1] - inset[0]) * f;
                    ([node[0] + rr * ang.cos(), node[1] + rr * ang.sin()], [ang.cos(), ang.sin()])
                }),
            )
        }
    };
    (0..=steps)
        .map(|k| {
            let f = k as f32 / steps as f32;
            let (p, n) = pts(f);
            ([p[0], ya + (yb - ya) * f, p[1]], n)
        })
        .collect()
}

/// Carrefour : polygone de chaussée, coins de trottoir arrondis, raccords
/// des bras (`caps`).
#[allow(clippy::too_many_arguments)]
fn junction(
    world: &World,
    carve: &RoadCarve,
    mesh: &mut UrbanMesh,
    arms: &[Arm],
    (ring_node, setting): (bool, sim_core::JunctionSetting),
    id: u32,
    caps: &mut [[EndCap; 2]],
    joints: &mut Vec<WalkJoint>,
) {
    let mut arms = arms.to_vec();
    arms.sort_by(|a, b| a.angle.total_cmp(&b.angle));
    let n = arms.len();
    let y = arms.iter().map(|a| a.node[1]).fold(f32::NEG_INFINITY, f32::max);
    let corners: Vec<Corner> = (0..n).map(|k| corner(&arms[k], &arms[(k + 1) % n])).collect();

    // --- raccords des bras
    let mut cores = vec![0.0f32; n];
    for (k, arm) in arms.iter().enumerate() {
        let (tl, tr) = (corners[(k + n - 1) % n].t_b, corners[k].t_a);
        let core = tl.max(tr).max(0.5).min(arm.length * 0.45);
        cores[k] = core;
        let cap = &mut caps[arm.strip][usize::from(!arm.start)];
        cap.core = core;
        // Gauche en s'éloignant = gauche du ruban s'il part d'ici.
        cap.side = if arm.start { [tl, tr] } else { [tr, tl] };
        cap.crossing = setting.crossings && n >= 3 && !arm.ring && arm.open && arm.walk.iter().any(|w| *w > 0.0) && arm.class != RoadClass::Highway;
        let turns = world.roads().turn_rules() && n >= 3 && !ring_node && arm.open && arm.class != RoadClass::Highway;
        cap.turn_lane = turns && setting.turn_lanes;
        cap.no_left = turns && setting.no_left;
    }
    let controls = controls(&arms, ring_node, setting.mode);
    for (arm, control) in arms.iter().zip(&controls) {
        let cap = &mut caps[arm.strip][usize::from(!arm.start)];
        cap.control = *control;
        cap.junction = id;
        cap.light = light_of(&arms, arm);
    }
    signals(mesh, &arms, &cores, &controls, caps);

    // --- chaussée du carrefour : éventail autour du nœud
    let mut ring = Vec::new();
    for (k, arm) in arms.iter().enumerate() {
        let (tl, tr) = (corners[(k + n - 1) % n].t_b, corners[k].t_a);
        ring.push(arm.at(tl.min(cores[k]), -arm.half, 0.0));
        ring.push(arm.at(cores[k], -arm.half, 0.0));
        ring.push(arm.at(cores[k], arm.half, 0.0));
        ring.push(arm.at(tr.min(cores[k]), arm.half, 0.0));
        let pts = corner_points(&corners[k], arm, &arms[(k + 1) % n], [0.0, 0.0], 0.0);
        ring.extend(pts[1..pts.len() - 1].iter().map(|(p, _)| *p));
    }
    let surface = if arms.iter().all(|a| !a.open) {
        Layer::Works
    } else if arms.iter().all(|a| a.surface == Layer::Gravel) {
        Layer::Gravel
    } else {
        Layer::Asphalt
    };
    let mut fan = vec![[arms[0].node[0], y, arms[0].node[2]]];
    fan.extend(ring.iter().copied());
    fan.push(ring[0]);
    mesh.surface(&fan, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], surface, WHITE, UP);

    // --- coins : trottoir arrondi (bordure, dessus, talus) ou talus seul
    for k in 0..n {
        let (a, b) = (&arms[k], &arms[(k + 1) % n]);
        let walks = [a.walk[1], b.walk[0]];
        let curb = corner_points(&corners[k], a, b, [0.0, 0.0], 0.0);
        if walks[0] <= 0.0 && walks[1] <= 0.0 {
            // Côté îlot d'un anneau : rien (l'îlot est dessiné à part).
            if !(a.ring && b.ring) {
                arc_skirt(world, carve, mesh, &curb, 0.0, Layer::Gravel, [0.85, 0.85, 0.8]);
            }
            continue;
        }
        let outer = corner_points(&corners[k], a, b, walks, 0.0);
        if walks[0] > 0.0 && walks[1] > 0.0 && a.open && b.open {
            // Droite du bras `a` et gauche du bras `b`, en s'éloignant.
            let middle = corner_points(&corners[k], a, b, [walk_center(walks[0]), walk_center(walks[1])], CURB_M);
            joints
                .push(WalkJoint { ends: [(a.strip, a.start, !a.start), (b.strip, !b.start, !b.start)], points: middle.into_iter().map(|(p, _)| p).collect() });
        }
        let lift = |p: [f32; 3]| [p[0], p[1] + CURB_M, p[2]];
        for w in 0..curb.len() - 1 {
            let quad = [lift(curb[w].0), lift(curb[w + 1].0), lift(outer[w + 1].0), lift(outer[w].0)];
            mesh.surface(&quad, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], Layer::Sidewalk, WHITE, UP);
            // Bordure tournée vers la chaussée.
            let (p0, p1) = (curb[w].0, curb[w + 1].0);
            let face = [p0, p1, lift(p1), lift(p0)];
            let len = ((p1[0] - p0[0]).powi(2) + (p1[2] - p0[2]).powi(2)).sqrt();
            let [um, vm] = Layer::Concrete.size_m();
            let uv = [[0.0, CURB_M / vm], [len / um, CURB_M / vm], [len / um, 0.0], [0.0, 0.0]];
            let out = curb[w].1;
            mesh.polygon(&face, &uv, Layer::Concrete, [0.95, 0.95, 0.95], [-out[0], 0.0, -out[1]]);
        }
        arc_skirt(world, carve, mesh, &outer, CURB_M, Layer::Lawn, [0.62, 0.7, 0.45]);
    }
}

/// Régime de chaque bras d'un carrefour.
///
/// - Entrées de rond-point : cédez-le-passage.
/// - Carrefour d'une avenue ou d'un boulevard : feux sur toutes les entrées.
/// - Carrefour de rues : l'axe le plus droit est prioritaire ; les autres
///   bras ont un stop (croisement) ou un cédez-le-passage (T).
fn controls(arms: &[Arm], ring_node: bool, mode: sim_core::JunctionMode) -> Vec<Control> {
    use sim_core::JunctionMode;
    let n = arms.len();
    let mut out = vec![Control::Priority; n];
    let usable = |a: &Arm| a.open && a.class != RoadClass::Highway && !a.ring;
    if ring_node {
        for (k, arm) in arms.iter().enumerate() {
            if usable(arm) {
                out[k] = Control::GiveWay;
            }
        }
        return out;
    }
    if n < 3 {
        return out;
    }
    // Régime voulu (règles 34) ; automatique : feux dès qu'une avenue ou
    // un boulevard s'y croise.
    let wide = arms.iter().any(|a| matches!(a.class, RoadClass::Avenue | RoadClass::Boulevard));
    let all = match mode {
        JunctionMode::Lights => Some(Control::Lights),
        JunctionMode::AllStop => Some(Control::Stop),
        JunctionMode::Auto if wide => Some(Control::Lights),
        JunctionMode::Auto | JunctionMode::Priority => None,
    };
    if let Some(control) = all {
        for (k, arm) in arms.iter().enumerate() {
            if usable(arm) {
                out[k] = control;
            }
        }
        return out;
    }
    // Axe prioritaire : la paire de bras la plus alignée.
    let mut best = (0, 1, f32::INFINITY);
    for i in 0..n {
        for j in i + 1..n {
            let d = arms[i].dir[0] * arms[j].dir[0] + arms[i].dir[1] * arms[j].dir[1];
            if d < best.2 {
                best = (i, j, d);
            }
        }
    }
    for (k, arm) in arms.iter().enumerate() {
        if k != best.0 && k != best.1 && usable(arm) {
            out[k] = if n >= 4 { Control::Stop } else { Control::GiveWay };
        }
    }
    out
}

/// Voies entrantes d'un bras : bords `(o0, o1)` le long de `r` (le côté
/// droit du conducteur qui arrive est `-r`).
fn incoming_lanes(arm: &Arm) -> Vec<(f32, f32)> {
    Profile::of(arm.spec)
        .lanes()
        .into_iter()
        // Vers le nœud : vers `a` si le bras part du début du ruban.
        .filter(|(_, _, forward)| *forward != arm.start)
        .map(|(o0, o1, _)| if arm.start { (o0, o1) } else { (-o1, -o0) })
        .collect()
}

/// Panneaux et feux à l'entrée de chaque bras, à droite des conducteurs
/// qui arrivent, juste avant la ligne d'arrêt.
fn signals(mesh: &mut UrbanMesh, arms: &[Arm], cores: &[f32], controls: &[Control], caps: &[[EndCap; 2]]) {
    for (k, arm) in arms.iter().enumerate() {
        let control = controls[k];
        let lanes = incoming_lanes(arm);
        let cap = caps[arm.strip][usize::from(!arm.start)];
        if (control == Control::Priority && !cap.no_left) || lanes.is_empty() {
            continue;
        }
        let t = cores[k] + if cap.crossing { CROSSING_GAP_M + CROSSING_WIDTH_M + STOP_LINE_GAP_M } else { 0.8 } + 0.4;
        let o = lanes.iter().map(|l| l.0).fold(f32::INFINITY, f32::min).min(-arm.half) - 0.7;
        let foot = arm.at(t, o, if arm.walk[0] > 0.0 { CURB_M } else { 0.0 });
        // Interdit de tourner à gauche (règles 35) : sous le panneau du
        // régime, ou sur son propre poteau (feux, axe prioritaire).
        let no_left: &[(SignFace, f32)] = if cap.no_left { &[(SignFace::NoLeft, 2.2)] } else { &[] };
        match control {
            Control::Stop if cap.no_left => sign_post(mesh, arm, foot, &[(SignFace::NoLeft, 2.0), (SignFace::Stop, 2.85)]),
            Control::Stop => sign_post(mesh, arm, foot, &[(SignFace::Stop, 2.2)]),
            Control::GiveWay if arm_ring_entry(arms) => sign_post(mesh, arm, foot, &[(SignFace::GiveWay, 2.0), (SignFace::Roundabout, 2.85)]),
            Control::GiveWay if cap.no_left => sign_post(mesh, arm, foot, &[(SignFace::NoLeft, 2.0), (SignFace::GiveWay, 2.85)]),
            Control::GiveWay => sign_post(mesh, arm, foot, &[(SignFace::GiveWay, 2.2)]),
            Control::Priority => sign_post(mesh, arm, foot, no_left),
            Control::Lights => {
                if cap.no_left {
                    sign_post(mesh, arm, arm.at(t + 2.5, o, if arm.walk[0] > 0.0 { CURB_M } else { 0.0 }), no_left);
                }
                let (group, seed) = light_of(arms, arm);
                let group = f32::from(group);
                let mast = lanes.len() >= 2;
                let over = lanes.iter().map(|l| (l.0 + l.1) * 0.5).sum::<f32>() / lanes.len() as f32;
                traffic_light(mesh, arm, foot, o, over, mast, group, seed);
                if cap.crossing {
                    walk_lights(mesh, arm, t, o, group, seed);
                }
            }
        }
    }
}

/// Feux d'un bras : groupe (0 pour l'axe du premier bras, 1 en travers) et
/// graine du carrefour, qui décale son cycle.
fn light_of(arms: &[Arm], arm: &Arm) -> (u8, f32) {
    let base = arms[0].dir;
    let seed = ((arms[0].node[0] * 0.37 + arms[0].node[2] * 0.73).abs() as i32 % 97) as f32;
    let along = (arm.dir[0] * base[0] + arm.dir[1] * base[1]).abs() > 0.7;
    (u8::from(!along), seed)
}

/// Couleur d'un feu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Light {
    Green,
    Amber,
    Red,
}

/// Durée d'un cycle de feux (s) : vert 17 s, orange 3 s, rouge 20 s, les
/// deux axes décalés d'un demi-cycle.
pub(crate) const LIGHT_CYCLE_S: f32 = 40.0;

/// Couleur d'un feu à l'horloge `clock` (s), comme `shaders/urban.wesl`.
#[must_use]
pub(crate) fn light(clock: f32, (group, seed): (u8, f32)) -> Light {
    let phase = (clock + (seed * 0.618).fract() * LIGHT_CYCLE_S + f32::from(group) * 20.0).rem_euclid(LIGHT_CYCLE_S);
    if phase < 17.0 {
        Light::Green
    } else if phase < 20.0 {
        Light::Amber
    } else {
        Light::Red
    }
}

/// Secondes de rouge restantes pour les voitures d'un bras (0 hors du
/// rouge) : le temps des piétons qui le traversent.
#[must_use]
pub(crate) fn red_left_s(clock: f32, (group, seed): (u8, f32)) -> f32 {
    let phase = (clock + (seed * 0.618).fract() * LIGHT_CYCLE_S + f32::from(group) * 20.0).rem_euclid(LIGHT_CYCLE_S);
    if phase >= 20.0 { LIGHT_CYCLE_S - phase } else { 0.0 }
}

/// Un carrefour de rond-point a au moins un bras d'anneau.
fn arm_ring_entry(arms: &[Arm]) -> bool {
    arms.iter().any(|a| a.ring)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SignFace {
    Stop,
    GiveWay,
    Roundabout,
    /// Interdit de tourner à gauche (règles 35).
    NoLeft,
}

/// Poteau et panneaux (forme découpée, face vers les conducteurs qui
/// arrivent, dos en aluminium).
fn sign_post(mesh: &mut UrbanMesh, arm: &Arm, foot: [f32; 3], faces: &[(SignFace, f32)]) {
    let top = faces.iter().map(|(_, h)| *h).fold(0.0, f32::max) + 0.45;
    crate::urban::tube(mesh, foot, [foot[0], foot[1] + top, foot[2]], 0.035, Layer::Concrete, [0.6, 0.61, 0.63]);
    let r = arm.normal();
    // Face tournée vers +d ; la droite du conducteur qui la regarde est -r.
    let lateral = [-r[0], -r[1]];
    for (face, height) in faces {
        let (cell, shape): ([f32; 2], Vec<[f32; 2]>) = match face {
            SignFace::Stop => ([0.0, 0.0], regular(8, 0.4, std::f32::consts::PI / 8.0)),
            SignFace::GiveWay => ([0.5, 0.0], regular(3, 0.5, -std::f32::consts::FRAC_PI_2)),
            SignFace::Roundabout => ([0.0, 0.5], regular(24, 0.33, 0.0)),
            SignFace::NoLeft => ([0.5, 0.5], regular(24, 0.33, 0.0)),
        };
        // Rayon de la forme dans sa case de 1 m (texture : rayon 0,5).
        let extent = match face {
            SignFace::Stop => 0.4 / 0.5,
            SignFace::GiveWay => 0.5 / 0.56,
            SignFace::Roundabout | SignFace::NoLeft => 0.33 / 0.48,
        };
        let ty = if *face == SignFace::GiveWay { 0.1 } else { 0.0 };
        let c = [foot[0] + arm.dir[0] * 0.06, foot[1] + height, foot[2] + arm.dir[1] * 0.06];
        let pts: Vec<[f32; 3]> = shape.iter().map(|p| [c[0] + lateral[0] * p[0], c[1] + p[1], c[2] + lateral[1] * p[0]]).collect();
        let uvs: Vec<[f32; 2]> = shape
            .iter()
            .map(|p| {
                // Case d'un mètre = 0,5 en UV ; v vers le bas de l'image.
                let (u, v) = (p[0] / extent, p[1] / extent + ty);
                [cell[0] + 0.25 + u * 0.5, cell[1] + 0.25 - v * 0.5]
            })
            .collect();
        mesh.polygon(&pts, &uvs, Layer::Signs, WHITE, [arm.dir[0], 0.0, arm.dir[1]]);
        let back: Vec<[f32; 3]> = pts.iter().rev().map(|p| [p[0] - arm.dir[0] * 0.02, p[1], p[2] - arm.dir[1] * 0.02]).collect();
        // Dos en aluminium : le coin de la quatrième case.
        let back_uv = vec![[0.97, 0.97]; back.len()];
        mesh.polygon(&back, &back_uv, Layer::Signs, WHITE, [-arm.dir[0], 0.0, -arm.dir[1]]);
    }
}

fn regular(sides: usize, radius: f32, start: f32) -> Vec<[f32; 2]> {
    (0..sides)
        .map(|k| {
            let a = start + k as f32 * std::f32::consts::TAU / sides as f32;
            [radius * a.cos(), radius * a.sin()]
        })
        .collect()
}

/// Feu tricolore : mât (avec potence au-dessus des voies s'il y en a
/// plusieurs), caisson à trois optiques face aux conducteurs.
#[allow(clippy::too_many_arguments)]
fn traffic_light(mesh: &mut UrbanMesh, arm: &Arm, foot: [f32; 3], o_pole: f32, o_over: f32, mast: bool, group: f32, seed: f32) {
    let steel = [0.2, 0.21, 0.23];
    let height = if mast { 6.4 } else { 3.9 };
    crate::urban::tube(mesh, foot, [foot[0], foot[1] + height, foot[2]], 0.09, Layer::Concrete, steel);
    signal_head(mesh, [foot[0] + arm.dir[0] * 0.25, foot[1] + 2.5, foot[2] + arm.dir[1] * 0.25], arm.dir, 3, group, seed);
    if mast {
        let r = arm.normal();
        let reach = o_over - o_pole;
        let top = foot[1] + height - 0.35;
        let tip = [foot[0] + r[0] * reach, top, foot[2] + r[1] * reach];
        crate::urban::tube(mesh, [foot[0], top, foot[2]], tip, 0.07, Layer::Concrete, steel);
        signal_head(mesh, [tip[0] + arm.dir[0] * 0.2, top - 1.25, tip[2] + arm.dir[1] * 0.2], arm.dir, 3, group, seed);
    }
}

/// Feux piétons d'un passage à feux : un poteau de chaque côté de la
/// chaussée, juste après le passage, caisson tourné vers l'autre rive (ceux
/// qui vont traverser le regardent). Le côté droit des conducteurs porte
/// déjà le feu tricolore.
fn walk_lights(mesh: &mut UrbanMesh, arm: &Arm, t: f32, o_right: f32, group: f32, seed: f32) {
    let r = arm.normal();
    let steel = [0.2, 0.21, 0.23];
    // Groupe + 2 : le shader y lit un feu piéton (vert pendant le rouge des
    // voitures de ce bras).
    let walk = group + 2.0;
    let near = arm.at(t, o_right, if arm.walk[0] > 0.0 { CURB_M } else { 0.0 });
    signal_head(mesh, [near[0] + r[0] * 0.12, near[1] + 2.1, near[2] + r[1] * 0.12], r, 2, walk, seed);
    if arm.walk[1] > 0.0 {
        let o = arm.half + 0.7;
        let far = arm.at(t, o, CURB_M);
        crate::urban::tube(mesh, far, [far[0], far[1] + 3.0, far[2]], 0.06, Layer::Concrete, steel);
        signal_head(mesh, [far[0] - r[0] * 0.12, far[1] + 2.1, far[2] - r[1] * 0.12], [-r[0], -r[1]], 2, walk, seed);
    }
}

/// Caisson de feu à `optics` optiques (3 : tricolore, 2 : piéton) : bas en
/// `base`, face avant (couche `Signal`) vers `facing`.
fn signal_head(mesh: &mut UrbanMesh, base: [f32; 3], facing: [f32; 2], optics: u8, group: f32, seed: f32) {
    let (w, h, d) = (0.36, 0.333 * f32::from(optics), 0.26);
    // Droite de qui regarde la face.
    let lateral = [facing[1], -facing[0]];
    let p = |x: f32, yy: f32, z: f32| [base[0] + lateral[0] * x + facing[0] * z, base[1] + yy, base[2] + lateral[1] * x + facing[1] * z];
    let front = [p(-w / 2.0, 0.0, d / 2.0), p(w / 2.0, 0.0, d / 2.0), p(w / 2.0, h, d / 2.0), p(-w / 2.0, h, d / 2.0)];
    // u : groupe + bande centrale de la texture (optiques rondes) ;
    // v : graine + position (v = 0 en haut de l'image), un tiers par optique.
    let (u0, u1) = (group + 0.5 - 0.18, group + 0.5 + 0.18);
    let bottom = seed + f32::from(optics) / 3.0;
    let uv = [[u0, bottom], [u1, bottom], [u1, seed], [u0, seed]];
    mesh.polygon(&front, &uv, Layer::Signal, WHITE, [facing[0], 0.0, facing[1]]);
    let dark = [0.12, 0.12, 0.13];
    let corners = |z: f32| [p(-w / 2.0, 0.0, z), p(w / 2.0, 0.0, z), p(w / 2.0, h, z), p(-w / 2.0, h, z)];
    let (f, b) = (corners(d / 2.0), corners(-d / 2.0));
    let plain = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    mesh.polygon(&[b[1], b[0], b[3], b[2]], &plain, Layer::Concrete, dark, [-facing[0], 0.0, -facing[1]]);
    for i in 0..4 {
        let j = (i + 1) % 4;
        let quad = [f[i], f[j], b[j], b[i]];
        let mid = [
            (f[i][0] + f[j][0]) * 0.5 - (base[0] + facing[0] * d / 2.0),
            (f[i][1] + f[j][1]) * 0.5 - (base[1] + h / 2.0),
            (f[i][2] + f[j][2]) * 0.5 - (base[2] + facing[1] * d / 2.0),
        ];
        mesh.polygon(&quad, &plain, Layer::Concrete, dark, mid);
    }
}

/// Talus le long d'une ligne de coin, vers l'extérieur, jusqu'au terrain.
fn arc_skirt(world: &World, carve: &RoadCarve, mesh: &mut UrbanMesh, line: &[([f32; 3], [f32; 2])], lift: f32, layer: Layer, tint: [f32; 3]) {
    for w in line.windows(2) {
        let ((pa, na), (pb, nb)) = (w[0], w[1]);
        let (ta, tb) = ([pa[0], pa[1] + lift, pa[2]], [pb[0], pb[1] + lift, pb[2]]);
        let y = ta[1].min(tb[1]);
        let ga = crate::nature::carved_ground_at(world, carve, ta[0], ta[2]) - 0.05;
        let gb = crate::nature::carved_ground_at(world, carve, tb[0], tb[2]) - 0.05;
        if ga >= y && gb >= y {
            continue;
        }
        let spread = (y - ga.min(gb)).max(0.0) * 1.2;
        let fa = [ta[0] + na[0] * spread, ga, ta[2] + na[1] * spread];
        let fb = [tb[0] + nb[0] * spread, gb, tb[2] + nb[1] * spread];
        let out = [(na[0] + nb[0]) * 0.5, 0.6, (na[1] + nb[1]) * 0.5];
        mesh.surface(&[ta, tb, fb, fa], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], layer, tint, out);
    }
}

// ------------------------------------------------------------------ raquettes
//
// Une rue qui s'arrête sans croiser personne (nœud d'un seul bras) se
// termine en raquette : un anneau de chaussée autour d'un îlot planté, le
// trottoir en couronne. Le cercle est posé au-delà du bout de la rue, tangent
// à ses bords : les parcelles riveraines n'y touchent pas.

/// Raquette au bout d'une impasse.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CulDeSac {
    /// Centre (altitude de la chaussée au bout de la rue).
    pub center: [f32; 3],
    /// Direction du centre vers la rue.
    pub dir: [f32; 2],
    /// Rayon de la chaussée, de l'îlot, et largeur du trottoir.
    pub radius: f32,
    pub island: f32,
    pub walk: f32,
    /// Demi-largeur de la rue (l'embouchure).
    pub half: f32,
}

impl CulDeSac {
    /// Rayon extérieur, trottoir compris.
    #[must_use]
    pub fn outer(&self) -> f32 {
        self.radius + self.walk
    }
}

/// Rayon de chaussée d'une raquette au bout d'une rue de demi-largeur `half`.
fn turning_radius(half: f32) -> f32 {
    (half + 6.0).max(9.0)
}

/// Distance d'un point à une polyligne (plan horizontal).
fn distance_to_polyline(p: [f32; 2], points: &[[f32; 3]]) -> f32 {
    let mut best = f32::INFINITY;
    for w in points.windows(2) {
        let (a, b) = ([w[0][0], w[0][2]], [w[1][0], w[1][2]]);
        let (abx, abz) = (b[0] - a[0], b[1] - a[1]);
        let len2 = abx * abx + abz * abz;
        let t = if len2 < 1e-9 { 0.0 } else { (((p[0] - a[0]) * abx + (p[1] - a[1]) * abz) / len2).clamp(0.0, 1.0) };
        best = best.min((p[0] - a[0] - abx * t).hypot(p[1] - a[1] - abz * t));
    }
    if points.len() == 1 {
        best = (p[0] - points[0][0]).hypot(p[1] - points[0][2]);
    }
    best
}

/// Raquettes des impasses, sur les rubans fusionnés
/// ([`merge_continuations`]) : rues ouvertes à double sens et trottoirs,
/// au sol, assez longues, sans autre route à portée du cercle.
#[must_use]
pub(crate) fn cul_de_sacs(strips: &[RoadStrip]) -> Vec<CulDeSac> {
    let mut degree: HashMap<u32, u32> = HashMap::new();
    for strip in strips {
        *degree.entry(strip.nodes[0]).or_default() += 1;
        *degree.entry(strip.nodes[1]).or_default() += 1;
    }
    let mut out = Vec::new();
    for (i, strip) in strips.iter().enumerate() {
        let profile = Profile::of(strip.spec);
        let eligible = strip.progress >= 1.0
            && strip.ring_center.is_none()
            && !strip.walled
            && strip.spec.class != RoadClass::Highway
            && profile.surface == Layer::Asphalt
            && profile.sidewalk > 0.0
            && profile.two_way()
            && strip.points.len() >= 2;
        if !eligible {
            continue;
        }
        let half = profile.half_width();
        let radius = turning_radius(half);
        if Path::new(&strip.points).length() < radius * 2.0 {
            continue;
        }
        for start in [true, false] {
            let node = strip.nodes[usize::from(!start)];
            if degree.get(&node) != Some(&1) || strip.nodes[0] == strip.nodes[1] {
                continue;
            }
            let (end, structure) = if start { (0, strip.structure.first()) } else { (strip.points.len() - 1, strip.structure.last()) };
            if structure.is_some_and(|s| *s != Structure::Ground) {
                continue;
            }
            let p = strip.points[end];
            // Direction vers la rue : le premier point à plus d'un mètre.
            let inward = |k: usize| if start { strip.points[k] } else { strip.points[strip.points.len() - 1 - k] };
            let Some(q) = (1..strip.points.len()).map(inward).find(|q| (q[0] - p[0]).hypot(q[2] - p[2]) > 1.0) else { continue };
            let l = (q[0] - p[0]).hypot(q[2] - p[2]);
            let dir = [(q[0] - p[0]) / l, (q[2] - p[2]) / l];
            let back = (radius * radius - half * half).sqrt();
            let center = [p[0] - dir[0] * back, p[1], p[2] - dir[1] * back];
            let walk = profile.sidewalk;
            let outer = radius + walk;
            let c = [center[0], center[2]];
            // Une autre route (ou la rue elle-même, si elle revient) trop près.
            let crowded = strips.iter().enumerate().any(|(k, other)| {
                let reach = outer + Profile::of(other.spec).reach() + 1.0;
                if k == i {
                    // La rue elle-même : seulement ce qui est loin de son bout.
                    let far: Vec<[f32; 3]> = strip.points.iter().copied().filter(|q| (q[0] - p[0]).hypot(q[2] - p[2]) > outer * 2.5).collect();
                    return far.len() >= 2 && distance_to_polyline(c, &far) < reach;
                }
                distance_to_polyline(c, &other.points) < reach
            });
            if crowded {
                continue;
            }
            let island = (radius - 2.0 * profile.lane - 0.5).max(2.0);
            out.push(CulDeSac { center, dir, radius, island, walk, half });
        }
    }
    out
}

/// Dessine une raquette : chaussée, bordure et trottoir en couronne (sauf
/// l'embouchure), talus, îlot planté.
fn draw_cul_de_sac(world: &World, carve: &RoadCarve, mesh: &mut UrbanMesh, cul: &CulDeSac) {
    let CulDeSac { center: c, dir, radius, island, walk, half } = *cul;
    let n = [-dir[1], dir[0]];
    let at = |phi: f32, r: f32, dy: f32| {
        let (u, v) = (phi.cos() * r, phi.sin() * r);
        [c[0] + dir[0] * u + n[0] * v, c[1] + dy, c[2] + dir[1] * u + n[1] * v]
    };
    // Chaussée : le disque entier (l'îlot le recouvre au centre).
    disc(mesh, c, radius, 0.0, Layer::Asphalt, WHITE);
    // Couronne du trottoir, bordure et talus, hors de l'embouchure.
    let mouth = (half / radius).clamp(-1.0, 1.0).asin();
    let steps = 36;
    let span = std::f32::consts::TAU - 2.0 * mouth;
    let out_tint = [0.62, 0.7, 0.45];
    for k in 0..steps {
        let (a0, a1) = (mouth + span * k as f32 / steps as f32, mouth + span * (k + 1) as f32 / steps as f32);
        let mid = (a0 + a1) * 0.5;
        let radial = |dy: f32| {
            let o = at(mid, 1.0, 0.0);
            [o[0] - c[0], dy, o[2] - c[2]]
        };
        let top = [at(a0, radius, CURB_M), at(a1, radius, CURB_M), at(a1, radius + walk, CURB_M), at(a0, radius + walk, CURB_M)];
        mesh.surface(&top, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], Layer::Sidewalk, WHITE, UP);
        // Bordure, face à la chaussée.
        let curb = [at(a1, radius, 0.0), at(a0, radius, 0.0), at(a0, radius, CURB_M), at(a1, radius, CURB_M)];
        let inward = radial(0.0);
        mesh.surface(&curb, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], Layer::Concrete, [0.95, 0.95, 0.95], [-inward[0], 0.0, -inward[2]]);
        // Talus jusqu'au sol terrassé.
        let (ta, tb) = (at(a0, radius + walk, CURB_M), at(a1, radius + walk, CURB_M));
        let (ga, gb) = (crate::nature::carved_ground_at(world, carve, ta[0], ta[2]) - 0.05, crate::nature::carved_ground_at(world, carve, tb[0], tb[2]) - 0.05);
        if ga < ta[1] || gb < tb[1] {
            let spread = (ta[1] - ga.min(gb)).max(0.0) * 1.2;
            let (fa, fb) = (at(a0, radius + walk + spread, 0.0), at(a1, radius + walk + spread, 0.0));
            let quad = [ta, tb, [fb[0], gb, fb[2]], [fa[0], ga, fa[2]]];
            let o = radial(0.0);
            mesh.surface(&quad, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], Layer::Lawn, out_tint, [o[0], 0.6, o[2]]);
        }
    }
    // Îlot : pelouse bordée et un arbre au centre.
    disc(mesh, c, island, CURB_M, Layer::Lawn, [0.62, 0.82, 0.55]);
    ring_wall(mesh, c, island, CURB_M);
    let kit = crate::kit::Kit::get();
    let pick = ((c[0] * 0.13 + c[2] * 0.07).floor()).rem_euclid(3.0) as usize;
    place_part(mesh, kit.part(&format!("sol.arbre_rue_{pick}")), [c[0], c[1] + CURB_M, c[2]], c[0] + c[2]);
}

fn disc(mesh: &mut UrbanMesh, center: [f32; 3], radius: f32, dy: f32, layer: Layer, tint: [f32; 3]) {
    let n = 32;
    let pts: Vec<[f32; 3]> = (0..n)
        .map(|k| {
            let a = k as f32 / n as f32 * std::f32::consts::TAU;
            [center[0] + radius * a.cos(), center[1] + dy, center[2] + radius * a.sin()]
        })
        .collect();
    mesh.surface(&pts, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], layer, tint, UP);
}

/// Aménagement de l'îlot (assez grand) : allée de gravier en couronne,
/// massif central plus sombre et butte arbustive (pavé feuillu bas).
fn island_bed(mesh: &mut UrbanMesh, center: [f32; 3], radius: f32) {
    if radius < 6.0 {
        return;
    }
    let ring = radius * 0.62;
    let n = 40;
    for k in 0..n {
        let (a0, a1) = (k as f32 / n as f32 * std::f32::consts::TAU, (k + 1) as f32 / n as f32 * std::f32::consts::TAU);
        let at = |a: f32, rr: f32| [center[0] + rr * a.cos(), center[1] + CURB_M + 0.02, center[2] + rr * a.sin()];
        let quad = [at(a0, ring + 0.9), at(a1, ring + 0.9), at(a1, ring), at(a0, ring)];
        mesh.surface(&quad, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], Layer::Gravel, [0.92, 0.86, 0.76], UP);
    }
    disc(mesh, center, ring - 0.05, CURB_M + 0.03, Layer::Lawn, [0.62, 0.82, 0.55]);
    // Massif arbustif : deux gradins feuillus, flancs comme `ring_wall`.
    let y0 = center[1] + CURB_M + 0.03;
    for (rr, h, tint) in [(ring * 0.5, 0.5, [0.42, 0.58, 0.34]), (ring * 0.3, 1.1, [0.38, 0.54, 0.3])] {
        let m = 24;
        for k in 0..m {
            let (a0, a1) = (k as f32 / m as f32 * std::f32::consts::TAU, (k + 1) as f32 / m as f32 * std::f32::consts::TAU);
            let p0 = [center[0] + rr * a0.cos(), center[2] + rr * a0.sin()];
            let p1 = [center[0] + rr * a1.cos(), center[2] + rr * a1.sin()];
            let quad = [[p0[0], y0, p0[1]], [p1[0], y0, p1[1]], [p1[0], y0 + h, p1[1]], [p0[0], y0 + h, p0[1]]];
            let mid = (a0 + a1) * 0.5;
            mesh.surface(&quad, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], Layer::Lawn, tint, [mid.cos(), 0.0, mid.sin()]);
        }
        disc(mesh, center, rr, CURB_M + 0.03 + h, Layer::Lawn, tint);
    }
}

/// Îlot central d'un rond-point (règles 42 : aménagement au choix).
/// `seed` varie la pose des plantes d'un rond-point à l'autre.
fn draw_island(mesh: &mut UrbanMesh, c: [f32; 3], r: f32, island: sim_core::RoundaboutIsland, seed: f32) {
    use sim_core::RoundaboutIsland as I;
    let kit = crate::kit::Kit::get();
    disc(mesh, c, r - 0.05, 0.0, Layer::Asphalt, WHITE);
    if island == I::Mountable {
        // Dôme pavé franchissable, bordure basse, couronne peinte.
        let low = 0.08;
        disc(mesh, c, r, low, Layer::Concrete, [0.78, 0.76, 0.72]);
        ring_wall(mesh, c, r, low);
        annulus(mesh, c, r * 0.72, r * 0.72 + 0.3, low + 0.01, Layer::Marking, WHITE);
        drum(mesh, c, r * 0.55, low, low + 0.07, Layer::Concrete, [0.72, 0.7, 0.66]);
        return;
    }
    disc(mesh, c, r, CURB_M, Layer::Lawn, [0.85, 1.0, 0.85]);
    ring_wall(mesh, c, r, CURB_M);
    let top = c[1] + CURB_M + 0.03;
    let on = |rr: f32, a: f32| [c[0] + rr * a.cos(), top, c[2] + rr * a.sin()];
    match island {
        I::Lawn => island_bed(mesh, c, r),
        I::Flowers => {
            // Couronnes fleuries de couleurs alternées, bordées de pierre,
            // séparées de pelouse ; massifs et arbuste au centre.
            const BLOOMS: [[f32; 3]; 5] = [[0.9, 0.24, 0.28], [0.98, 0.8, 0.22], [0.66, 0.4, 0.82], [0.98, 0.96, 0.9], [0.98, 0.52, 0.22]];
            let first = (seed.abs() * 10.0) as usize;
            let rim = [c[0], c[1] + CURB_M, c[2]];
            let mut rr = r - 0.7;
            let mut k = 0usize;
            while rr > 2.4 {
                let w = (rr * 0.28).clamp(1.0, 2.2);
                annulus(mesh, c, rr - w, rr, CURB_M + 0.16, Layer::Lawn, BLOOMS[(first + k) % BLOOMS.len()]);
                ring_wall(mesh, rim, rr, 0.16);
                ring_wall(mesh, rim, rr - w, 0.16);
                rr -= w + (rr * 0.12).clamp(0.6, 1.4);
                k += 1;
            }
            drum(mesh, c, rr.max(1.0), CURB_M, CURB_M + 0.2, Layer::Lawn, BLOOMS[(first + k) % BLOOMS.len()]);
            place_part(mesh, kit.part("sol.arbuste_21"), [c[0], top + 0.17, c[2]], seed);
        }
        I::Trees => {
            // Bosquet : une couronne d'arbres, un arbre au centre.
            place_part(mesh, kit.part("sol.arbre_rue_0"), [c[0], top, c[2]], seed);
            let mut rr = r * 0.58;
            let mut k = 0usize;
            while rr > 4.0 {
                let n = ((std::f32::consts::TAU * rr) / 7.0).floor().max(3.0) as usize;
                for i in 0..n {
                    let a = i as f32 / n as f32 * std::f32::consts::TAU + seed * 1.3 + k as f32;
                    place_part(mesh, kit.part(&format!("sol.arbre_rue_{}", (i + k + 1) % 3)), on(rr, a), a * 2.1);
                }
                rr -= 6.5;
                k += 1;
            }
            // Arbustes au pied, près de la bordure.
            if r > 5.0 {
                let n = ((std::f32::consts::TAU * (r - 1.2)) / 4.5).floor() as usize;
                for i in 0..n {
                    let a = (i as f32 + 0.5) / n as f32 * std::f32::consts::TAU + seed;
                    place_part(mesh, kit.part(["sol.arbuste_00", "sol.arbuste_11", "sol.arbuste_02"][i % 3]), on(r - 1.2, a), a);
                }
            }
        }
        I::Fountain => {
            // Allée de gravier, bassin de pierre, vasque et jet d'eau.
            let basin = (r * 0.55).clamp(1.6, 7.0);
            annulus(mesh, c, basin, (basin + 1.4).min(r - 0.4), CURB_M + 0.02, Layer::Gravel, [0.92, 0.86, 0.76]);
            let rim = [c[0], c[1] + CURB_M, c[2]];
            ring_wall(mesh, rim, basin, 0.55);
            ring_wall(mesh, rim, basin - 0.35, 0.55);
            annulus(mesh, c, basin - 0.35, basin, CURB_M + 0.55, Layer::Stone, [0.86, 0.83, 0.78]);
            disc(mesh, c, basin - 0.35, CURB_M + 0.4, Layer::Plaster, [0.32, 0.52, 0.66]);
            let base = c[1] + CURB_M + 0.4;
            let column = (basin * 0.12).clamp(0.25, 0.6);
            crate::urban::tube(mesh, [c[0], base, c[2]], [c[0], base + 1.1, c[2]], column, Layer::Stone, [0.86, 0.83, 0.78]);
            let bowl = (basin * 0.38).clamp(0.7, 2.4);
            drum(mesh, [c[0], c[1], c[2]], bowl, CURB_M + 1.5, CURB_M + 1.7, Layer::Stone, [0.86, 0.83, 0.78]);
            disc(mesh, c, bowl - 0.15, CURB_M + 1.71, Layer::Plaster, [0.4, 0.6, 0.74]);
            // Jet et retombée.
            crate::urban::tube(mesh, [c[0], base + 1.3, c[2]], [c[0], base + 1.3 + basin * 0.6 + 1.0, c[2]], 0.09, Layer::Plaster, [0.82, 0.92, 1.0]);
            drum(mesh, c, bowl * 0.45, CURB_M + 1.72, CURB_M + 1.95, Layer::Plaster, [0.75, 0.88, 0.98]);
            if r - basin > 3.0 {
                let n = ((std::f32::consts::TAU * (r - 1.0)) / 2.2).floor() as usize;
                for i in 0..n {
                    let a = (i as f32 + 0.5) / n as f32 * std::f32::consts::TAU + seed;
                    place_part(mesh, kit.part(&format!("sol.massif_{}", i % 3)), on(r - 1.0, a), a + std::f32::consts::FRAC_PI_2);
                }
            }
        }
        I::Monument => {
            // Parterre de gravier, socle à gradins, obélisque.
            let yard = (r * 0.5).clamp(1.8, 6.0);
            disc(mesh, c, yard, CURB_M + 0.025, Layer::Gravel, [0.9, 0.86, 0.78]);
            let s = (yard * 0.45).clamp(1.0, 2.2);
            prism(mesh, c, s, s, CURB_M, CURB_M + 0.5, Layer::Stone, [0.82, 0.79, 0.74]);
            prism(mesh, c, s * 0.72, s * 0.72, CURB_M + 0.5, CURB_M + 1.6, Layer::Stone, [0.86, 0.83, 0.78]);
            let h = (s * 5.0).clamp(4.0, 10.0);
            prism(mesh, c, s * 0.42, s * 0.22, CURB_M + 1.6, CURB_M + 1.6 + h, Layer::Stone, [0.9, 0.87, 0.82]);
            if r - yard > 2.5 {
                let n = ((std::f32::consts::TAU * (yard + 0.9)) / 2.0).floor() as usize;
                for i in 0..n {
                    let a = i as f32 / n as f32 * std::f32::consts::TAU + seed;
                    place_part(mesh, kit.part("sol.buis"), on(yard + 0.9, a), a);
                }
            }
        }
        I::Mountable => {}
    }
}

/// Couronne plate entre les rayons `r0` et `r1`, à `dy` au-dessus du centre.
fn annulus(mesh: &mut UrbanMesh, c: [f32; 3], r0: f32, r1: f32, dy: f32, layer: Layer, tint: [f32; 3]) {
    if r1 <= r0 {
        return;
    }
    let n = 40;
    for k in 0..n {
        let (a0, a1) = (k as f32 / n as f32 * std::f32::consts::TAU, (k + 1) as f32 / n as f32 * std::f32::consts::TAU);
        let at = |a: f32, rr: f32| [c[0] + rr * a.cos(), c[1] + dy, c[2] + rr * a.sin()];
        let quad = [at(a0, r1), at(a1, r1), at(a1, r0), at(a0, r0)];
        mesh.surface(&quad, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], layer, tint, UP);
    }
}

/// Cylindre plein de rayon `r`, de `y0` à `y1` au-dessus du centre.
fn drum(mesh: &mut UrbanMesh, c: [f32; 3], r: f32, y0: f32, y1: f32, layer: Layer, tint: [f32; 3]) {
    let n = 24;
    for k in 0..n {
        let (a0, a1) = (k as f32 / n as f32 * std::f32::consts::TAU, (k + 1) as f32 / n as f32 * std::f32::consts::TAU);
        let p = |a: f32, y: f32| [c[0] + r * a.cos(), c[1] + y, c[2] + r * a.sin()];
        let mid = (a0 + a1) * 0.5;
        mesh.surface(&[p(a0, y0), p(a1, y0), p(a1, y1), p(a0, y1)], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], layer, tint, [mid.cos(), 0.0, mid.sin()]);
    }
    disc(mesh, c, r, y1, layer, tint);
}

/// Prisme carré qui s'amincit (demi-côté `h0` en bas, `h1` en haut), de
/// `y0` à `y1` au-dessus du centre ; pointe en pyramide s'il s'amincit.
#[allow(clippy::too_many_arguments)]
fn prism(mesh: &mut UrbanMesh, c: [f32; 3], h0: f32, h1: f32, y0: f32, y1: f32, layer: Layer, tint: [f32; 3]) {
    let corner = |h: f32, k: usize, y: f32| {
        let (sx, sz) = [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)][k % 4];
        [c[0] + sx * h, c[1] + y, c[2] + sz * h]
    };
    let normals = [[0.0, 0.0, 1.0], [-1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [1.0, 0.0, 0.0]];
    for (k, normal) in normals.iter().enumerate() {
        let quad = [corner(h0, k, y0), corner(h0, k + 1, y0), corner(h1, k + 1, y1), corner(h1, k, y1)];
        mesh.surface(&quad, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], layer, tint, *normal);
    }
    if h1 < h0 * 0.8 {
        let apex = [c[0], c[1] + y1 + h1 * 1.4, c[2]];
        for (k, normal) in normals.iter().enumerate() {
            let tri = [corner(h1, k, y1), corner(h1, k + 1, y1), apex];
            mesh.surface(&tri, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], layer, tint, *normal);
        }
    } else {
        let top: Vec<[f32; 3]> = (0..4).map(|k| corner(h1, k, y1)).collect();
        mesh.surface(&top, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], layer, tint, UP);
    }
}

fn ring_wall(mesh: &mut UrbanMesh, center: [f32; 3], radius: f32, height: f32) {
    let n = 32;
    for k in 0..n {
        let (a0, a1) = (k as f32 / n as f32 * std::f32::consts::TAU, (k + 1) as f32 / n as f32 * std::f32::consts::TAU);
        let p0 = [center[0] + radius * a0.cos(), center[2] + radius * a0.sin()];
        let p1 = [center[0] + radius * a1.cos(), center[2] + radius * a1.sin()];
        let quad = [[p0[0], center[1], p0[1]], [p1[0], center[1], p1[1]], [p1[0], center[1] + height, p1[1]], [p0[0], center[1] + height, p0[1]]];
        let mid = (a0 + a1) * 0.5;
        mesh.surface(&quad, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], Layer::Concrete, [0.95, 0.95, 0.95], [mid.cos(), 0.0, mid.sin()]);
    }
}

/// Sous l'îlot : rien à cacher (la chaussée de l'anneau l'entoure) ; on
/// ferme seulement le dessous pour les vues rasantes.
fn skirt_disc(_world: &World, _mesh: &mut UrbanMesh, _center: [f32; 3], _radius: f32) {}

#[cfg(test)]
mod tests {
    use super::*;

    /// Le cache des rubans redonne exactement la voirie refaite en entier,
    /// après une route posée.
    /// Terrain de 48 × 16 tuiles à 5 m ; `river` : un fleuve à −4 m sur
    /// les colonnes 24 à 31.
    fn banked(river: bool) -> sim_core::World {
        let (w, h) = (48u32, 16u32);
        let heights = (0..h).flat_map(|_| (0..w).map(move |x| if river && (24..32).contains(&x) { -400 } else { 500 })).collect();
        sim_core::World::new(sim_core::SimConfig::default(), 1, sim_core::Terrain::from_heights(w, h, heights).expect("relief"))
    }

    fn at(x: f32, z: f32) -> sim_core::Point {
        sim_core::Point::new(sim_core::Fixed::from_int(x as i32), sim_core::Fixed::from_int(z as i32))
    }

    #[test]
    fn streets_along_the_water_get_a_quay() {
        let quay = |river: bool| {
            let mut world = banked(river);
            // Le bord du trottoir côté fleuve tombe sur la berge.
            world.queue(sim_core::Command::BuildRoad { from: at(186.0, 16.0), to: at(186.0, 112.0), spec: RoadSpec::TWO_WAY });
            world.tick();
            let strips = scene::roads(&world);
            assert_eq!(strips.len(), 1, "rue posée");
            layers(&road_network(&world, &strips).mesh).contains(&Layer::Ashlar.index())
        };
        assert!(quay(true), "un quai en pierre borde le fleuve");
        assert!(!quay(false), "pas de quai loin de l'eau");
    }

    #[test]
    fn raised_roads_stand_between_walls_without_fill() {
        let mut world = banked(false);
        world.queue(sim_core::Command::BuildRoadAt {
            from: at(40.0, 64.0),
            to: at(200.0, 64.0),
            from_handle: sim_core::Point::default(),
            to_handle: sim_core::Point::default(),
            spec: RoadSpec::TWO_WAY,
            elevation: [sim_core::Fixed::ZERO, sim_core::Fixed::from_int(4)],
        });
        world.tick();
        let strips = scene::roads(&world);
        assert!(strips.len() == 1 && strips[0].walled, "rampe murée");
        // Près du bout haut (≈ 3,5 m au-dessus du sol), à 3 m de l'axe : le
        // sol n'est pas remblayé, les murs tiennent la chaussée.
        let carve = crate::nature::RoadCarve::new(&strips);
        let _ = super::road_network_cached(&world, &strips, None);
        let ground = carve.grade(190.0, 67.0, 5.0);
        assert!((ground - 5.0).abs() < 0.01, "sol naturel sous la rampe : {ground}");
        let mut plain = strips.clone();
        plain[0].walled = false;
        let filled = crate::nature::RoadCarve::new(&plain).grade(190.0, 67.0, 5.0);
        assert!(filled > 6.0, "une route sans murs garde son remblai : {filled}");
    }

    #[test]
    fn piers_keep_off_other_streets() {
        let mut world = banked(false);
        world.queue(sim_core::Command::BuildRoad { from: at(40.0, 64.0), to: at(200.0, 64.0), spec: RoadSpec::TWO_WAY });
        world.tick();
        let (_, seg) = world.roads().segments().next().expect("rue");
        let own = [seg.a.raw(), seg.b.raw()];
        assert!(on_other_road(&world, [120.0, 66.0], [u32::MAX; 2]), "sur la chaussée");
        assert!(!on_other_road(&world, [120.0, 80.0], [u32::MAX; 2]), "à 16 m de l'axe");
        assert!(!on_other_road(&world, [120.0, 66.0], own), "sa propre route ne compte pas");
    }

    #[test]
    fn cached_road_mesh_matches_a_full_rebuild() {
        let mut world = scene::demo_city_with_rules(sim_core::RULES);
        for _ in 0..40 {
            world.tick();
        }
        let mut cache = RoadMeshCache::default();
        let before = scene::roads(&world).len();
        let _ = road_network_cached(&world, &scene::roads(&world), Some(&mut cache));
        let [x, _, z] = scene::start_focus(&world);
        let at = |p: [f32; 2]| sim_core::Point::new(sim_core::Fixed::from_int(p[0] as i32), sim_core::Fixed::from_int(p[1] as i32));
        world.queue(sim_core::Command::BuildRoad { from: at([x + 40.0, z + 120.0]), to: at([x + 200.0, z + 140.0]), spec: sim_core::RoadSpec::TWO_WAY });
        world.tick();
        let strips = scene::roads(&world);
        assert!(strips.len() > before, "la route est posée");
        let reused = cache.strips.len();
        let cached = road_network_cached(&world, &strips, Some(&mut cache));
        let full = road_network(&world, &strips);
        assert!(reused > 10, "{reused} rubans en cache");
        assert_eq!(cached.mesh.positions, full.mesh.positions);
        assert_eq!(cached.mesh.indices, full.mesh.indices);
        assert_eq!(cached.mesh.colors, full.mesh.colors);
        assert_eq!(cached.benches, full.benches);
    }
    use crate::scene;
    use crate::urban::LAYER_ENCODING;
    use std::collections::HashSet;

    fn layers(mesh: &UrbanMesh) -> HashSet<usize> {
        mesh.colors.iter().map(|c| (c[3] * LAYER_ENCODING).round() as usize).collect()
    }

    #[test]
    fn profiles_are_consistent_for_the_whole_catalogue() {
        for (key, spec) in RoadSpec::CATALOGUE {
            let p = Profile::of(spec);
            let lanes = p.lanes();
            assert_eq!(lanes.len(), usize::from(spec.total_lanes()), "{key}");
            // Les voies sont dans la chaussée et ne se chevauchent pas.
            for w in lanes.windows(2) {
                assert!(w[0].1 <= w[1].0 + 1e-4, "{key} : voies qui se chevauchent");
            }
            for (o0, o1, _) in &lanes {
                assert!(*o0 >= -p.half_width() - 1e-4 && *o1 <= p.half_width() + 1e-4, "{key} : voie hors chaussée");
            }
            // Circulation à droite : les voies aller sont à droite de l'axe.
            if p.two_way() {
                assert!(lanes.iter().all(|(o0, o1, f)| if *f { *o0 >= 0.0 } else { *o1 <= 0.0 }), "{key}");
            }
            assert!(p.reach() >= p.half_width());
        }
        assert!(Profile::of(RoadSpec::HIGHWAY).half_width() > Profile::of(RoadSpec::AVENUE).half_width());
        assert_eq!(Profile::of(RoadSpec::HIGHWAY).sidewalk, 0.0);
        assert!(Profile::of(RoadSpec::BOULEVARD).planted_median);
    }

    fn strip(spec: RoadSpec, progress: f32) -> RoadStrip {
        RoadStrip {
            points: (0..=20).map(|i| [10.0 + i as f32 * 5.0, 1.0, 50.0]).collect(),
            half_width_m: Profile::of(spec).half_width(),
            spec,
            nodes: [0, 1],
            progress,
            ring_center: None,
            structure: vec![crate::profile::Structure::Ground; 21],
            tram: false,
            walled: false,
        }
    }

    #[test]
    fn dead_end_streets_get_a_turning_circle() {
        // Une rue seule : une raquette à chaque bout, tangente aux bords.
        let street = strip(RoadSpec::TWO_WAY, 1.0);
        let culs = cul_de_sacs(std::slice::from_ref(&street));
        assert_eq!(culs.len(), 2);
        let half = Profile::of(RoadSpec::TWO_WAY).half_width();
        for cul in &culs {
            assert!(cul.radius > half + 4.0 && cul.island >= 2.0 && cul.island < cul.radius - 5.0);
            let end =
                if (cul.center[0] - street.points[0][0]).abs() < (cul.center[0] - street.points[20][0]).abs() { street.points[0] } else { street.points[20] };
            let back = (cul.center[0] - end[0]).hypot(cul.center[2] - end[2]);
            assert!((back * back + half * half - cul.radius * cul.radius).abs() < 0.01, "bords tangents");
        }
        // Pas de raquette en chantier, sur une autoroute, ou près d'une autre route.
        assert!(cul_de_sacs(&[strip(RoadSpec::TWO_WAY, 0.5)]).is_empty());
        assert!(cul_de_sacs(&[strip(RoadSpec::HIGHWAY, 1.0)]).is_empty());
        let mut beside = strip(RoadSpec::TWO_WAY, 1.0);
        beside.nodes = [7, 8];
        for p in &mut beside.points {
            p[2] += 14.0;
        }
        assert!(cul_de_sacs(&[street.clone(), beside]).is_empty());
        // Dessinée : chaussée, trottoir, pelouse de l'îlot.
        let world = sim_core::World::new(sim_core::SimConfig::default(), 1, sim_core::Terrain::flat(32, 32));
        let carve = crate::nature::RoadCarve::new(std::slice::from_ref(&street));
        let mut mesh = UrbanMesh::default();
        draw_cul_de_sac(&world, &carve, &mut mesh, &culs[0]);
        assert!(mesh.is_sane());
        let drawn = layers(&mesh);
        for layer in [Layer::Asphalt, Layer::Sidewalk, Layer::Lawn] {
            assert!(drawn.contains(&layer.index()));
        }
    }

    #[test]
    fn each_road_type_gets_its_details() {
        let world = sim_core::World::new(sim_core::SimConfig::default(), 1, sim_core::Terrain::flat(32, 32));
        let mesh_of = |spec, progress| {
            let mut mesh = UrbanMesh::default();
            road(&world, None, &mut mesh, &strip(spec, progress), [EndCap::default(); 2], None);
            assert!(mesh.is_sane());
            mesh
        };
        let street = layers(&mesh_of(RoadSpec::TWO_WAY, 1.0));
        assert!(street.contains(&Layer::Sidewalk.index()) && street.contains(&Layer::Marking.index()));
        assert!(street.contains(&Layer::Lamp.index()), "lampadaires des rues");
        let one_way = layers(&mesh_of(RoadSpec::ONE_WAY, 1.0));
        assert!(one_way.contains(&Layer::Arrow.index()), "flèches de sens unique");
        let highway = layers(&mesh_of(RoadSpec::HIGHWAY, 1.0));
        assert!(highway.contains(&Layer::Guardrail.index()) && !highway.contains(&Layer::Sidewalk.index()));
        assert!(!highway.contains(&Layer::Lamp.index()));
        let boulevard = layers(&mesh_of(RoadSpec::BOULEVARD, 1.0));
        assert!(boulevard.contains(&Layer::Lawn.index()), "terre-plein planté");
        let gravel = layers(&mesh_of(RoadSpec::GRAVEL, 1.0));
        assert!(gravel.contains(&Layer::Gravel.index()) && !gravel.contains(&Layer::Marking.index()));
        let works = layers(&mesh_of(RoadSpec::AVENUE, 0.4));
        assert!(works.contains(&Layer::Works.index()) && works.contains(&Layer::Beacon.index()));
        assert!(!works.contains(&Layer::Marking.index()) && !works.contains(&Layer::Sidewalk.index()));
    }

    #[test]
    fn junction_controls_follow_the_roads() {
        let arm = |angle: f32, class: RoadClass, ring: bool| {
            let spec = match class {
                RoadClass::Avenue => RoadSpec::AVENUE,
                _ => RoadSpec::TWO_WAY,
            };
            Arm {
                strip: 0,
                start: true,
                node: [0.0, 0.0, 0.0],
                dir: [angle.cos(), angle.sin()],
                angle,
                half: 3.25,
                walk: [2.0, 2.0],
                length: 80.0,
                open: true,
                ring,
                class,
                surface: Layer::Asphalt,
                spec,
                track: std::array::from_fn(|k| {
                    let t = k as f32 * 3.0;
                    ([angle.cos() * t, angle.sin() * t], [-angle.sin(), angle.cos()])
                }),
                track_step: 3.0,
                heights: [0.0; ARM_SAMPLES],
            }
        };
        use std::f32::consts::{FRAC_PI_2, PI};
        // Croisement de rues : l'axe le plus droit passe, les autres s'arrêtent.
        let cross = [
            arm(0.0, RoadClass::Street, false),
            arm(FRAC_PI_2, RoadClass::Street, false),
            arm(PI, RoadClass::Street, false),
            arm(-FRAC_PI_2, RoadClass::Street, false),
        ];
        let c = controls(&cross, false, sim_core::JunctionMode::Auto);
        assert_eq!(c.iter().filter(|c| **c == Control::Priority).count(), 2);
        assert_eq!(c.iter().filter(|c| **c == Control::Stop).count(), 2);
        // T de rues : la branche cède le passage.
        let tee = [arm(0.0, RoadClass::Street, false), arm(FRAC_PI_2, RoadClass::Street, false), arm(PI, RoadClass::Street, false)];
        assert_eq!(controls(&tee, false, sim_core::JunctionMode::Auto), vec![Control::Priority, Control::GiveWay, Control::Priority]);
        // Avec une avenue : des feux partout.
        let big = [arm(0.0, RoadClass::Avenue, false), arm(FRAC_PI_2, RoadClass::Street, false), arm(PI, RoadClass::Avenue, false)];
        assert!(controls(&big, false, sim_core::JunctionMode::Auto).iter().all(|c| *c == Control::Lights));
        // Régime voulu (règles 34) : priorité même entre avenues, feux ou
        // stops entre rues.
        assert!(!controls(&big, false, sim_core::JunctionMode::Priority).contains(&Control::Lights));
        assert!(controls(&cross, false, sim_core::JunctionMode::Lights).iter().all(|c| *c == Control::Lights));
        assert!(controls(&cross, false, sim_core::JunctionMode::AllStop).iter().all(|c| *c == Control::Stop));
        // Rond-point : l'anneau garde la priorité, l'entrée cède.
        let ring = [arm(0.0, RoadClass::Street, true), arm(FRAC_PI_2, RoadClass::Street, false), arm(PI, RoadClass::Street, true)];
        assert_eq!(controls(&ring, true, sim_core::JunctionMode::Auto), vec![Control::Priority, Control::GiveWay, Control::Priority]);
    }

    /// Triangles (plan XZ) d'une couche.
    fn triangles(mesh: &UrbanMesh, layer: Layer) -> Vec<[[f32; 2]; 3]> {
        let li = layer.index();
        mesh.indices
            .chunks(3)
            .filter(|t| (mesh.colors[t[0] as usize][3] * LAYER_ENCODING).round() as usize == li)
            .map(|t| [0, 1, 2].map(|k| [mesh.positions[t[k] as usize][0], mesh.positions[t[k] as usize][2]]))
            .collect()
    }

    fn covered(tris: &[[[f32; 2]; 3]], p: [f32; 2]) -> bool {
        tris.iter().any(|t| {
            let s = |a: [f32; 2], b: [f32; 2]| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
            let (d0, d1, d2) = (s(t[0], t[1]), s(t[1], t[2]), s(t[2], t[0]));
            let eps = 1e-3;
            (d0 >= -eps && d1 >= -eps && d2 >= -eps) || (d0 <= eps && d1 <= eps && d2 <= eps)
        })
    }

    #[test]
    fn roundabout_and_junction_carriageways_have_no_holes() {
        let mut world = scene::demo_city();
        for _ in 0..300 {
            world.tick();
        }
        let strips = scene::roads(&world);
        let mesh = road_mesh(&world, &strips);
        let asphalt = triangles(&mesh, Layer::Asphalt);
        // Anneau du rond-point : toute la chaussée, sur tout le tour.
        let ring = &world.roads().roundabouts()[0];
        let (c, r) = ([ring.center.x.to_f32(), ring.center.y.to_f32()], ring.radius_m.to_f32());
        let half = Profile::of(ring.spec).half_width();
        let mut holes = Vec::new();
        for k in 0..720 {
            let a = k as f32 / 720.0 * std::f32::consts::TAU;
            for o in [-0.8f32, -0.4, 0.0, 0.4, 0.8] {
                let rr = r + o * half;
                let p = [c[0] + rr * a.cos(), c[1] + rr * a.sin()];
                if !covered(&asphalt, p) {
                    holes.push(p);
                }
            }
        }
        // Carrefours : un disque de 3 m autour de chaque nœud à 3 bras ou plus.
        for (id, node) in world.roads().nodes() {
            let degree = world.roads().segments().filter(|(_, s)| s.a == id || s.b == id).count();
            if degree < 3 {
                continue;
            }
            let n = [node.pos.x.to_f32(), node.pos.y.to_f32()];
            for k in 0..24 {
                let a = k as f32 / 24.0 * std::f32::consts::TAU;
                for rr in [0.0f32, 1.5, 3.0] {
                    let p = [n[0] + rr * a.cos(), n[1] + rr * a.sin()];
                    if !covered(&asphalt, p) {
                        holes.push(p);
                    }
                }
            }
        }
        assert!(holes.is_empty(), "{} trous dans la chaussée, ex. {:?}", holes.len(), &holes[..holes.len().min(6)]);
    }

    #[test]
    fn sidewalks_never_cover_the_carriageway() {
        let mut world = scene::demo_city();
        for _ in 0..300 {
            world.tick();
        }
        let strips = scene::roads(&world);
        let RoadNetworkMesh { mesh, strips, caps, .. } = road_network(&world, &strips);
        let walks = triangles(&mesh, Layer::Sidewalk);
        let mut bad = Vec::new();
        for (strip, cap) in strips.iter().zip(&caps) {
            let path = Path::new(&strip.points);
            let half = Profile::of(strip.spec).half_width();
            let total = path.length();
            // Chaussée propre du ruban (hors carrefours).
            let mut s = cap[0].core + 0.3;
            while s < total - cap[1].core - 0.3 {
                let (p, n) = path.at(s);
                for o in [-0.85f32, -0.5, 0.0, 0.5, 0.85] {
                    let q = offset(p, n, o * half, 0.0);
                    if covered(&walks, [q[0], q[2]]) {
                        bad.push([q[0], q[2]]);
                    }
                }
                s += 1.0;
            }
        }
        assert!(bad.is_empty(), "{} points de chaussée sous un trottoir, ex. {:?}", bad.len(), &bad[..bad.len().min(6)]);
    }

    #[test]
    fn pedestrians_walk_on_the_drawn_sidewalks() {
        let mut world = scene::demo_city();
        for _ in 0..300 {
            world.tick();
        }
        let roads = road_network(&world, &scene::roads(&world));
        let walks = triangles(&roads.mesh, Layer::Sidewalk);
        let points = crate::pedestrians::WalkNetwork::build(&roads).samples();
        let off: Vec<_> = points.iter().filter(|p| !covered(&walks, [p[0], p[2]])).collect();
        assert!(
            points.len() > 5_000 && off.len() * 200 < points.len(),
            "{} points hors trottoir sur {}, ex. {:?}",
            off.len(),
            points.len(),
            &off[..off.len().min(6)]
        );
    }

    #[test]
    fn the_ground_never_rises_above_roads_or_sidewalks() {
        let mut world = scene::demo_city();
        for _ in 0..300 {
            world.tick();
        }
        let strips = scene::roads(&world);
        let carve = crate::nature::RoadCarve::new(&strips);
        let _ = super::road_network_cached(&world, &strips, None);
        let mesh = road_mesh(&world, &strips);
        let (w, h) = crate::nature::play_size_m(&world);
        let mut bad = Vec::new();
        for layer in [Layer::Asphalt, Layer::Sidewalk] {
            let li = layer.index();
            for t in mesh.indices.chunks(3) {
                if (mesh.colors[t[0] as usize][3] * LAYER_ENCODING).round() as usize != li {
                    continue;
                }
                let p = [0, 1, 2].map(|k| mesh.positions[t[k] as usize]);
                // Surfaces horizontales seulement (pas les bordures).
                let nrm = {
                    let (u, v) = ([p[1][0] - p[0][0], p[1][1] - p[0][1], p[1][2] - p[0][2]], [p[2][0] - p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]]);
                    let c = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
                    c[1].abs() / (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt().max(1e-9)
                };
                if nrm < 0.9 {
                    continue;
                }
                let mix = |a: [f32; 3], b: [f32; 3], c: [f32; 3], wa: f32, wb: f32| {
                    let wc = 1.0 - wa - wb;
                    [a[0] * wa + b[0] * wb + c[0] * wc, a[1] * wa + b[1] * wb + c[1] * wc, a[2] * wa + b[2] * wb + c[2] * wc]
                };
                for (wa, wb) in [(1.0, 0.0), (0.0, 1.0), (0.0, 0.0), (0.5, 0.5), (0.5, 0.0), (0.0, 0.5), (1.0 / 3.0, 1.0 / 3.0)] {
                    let q = mix(p[0], p[1], p[2], wa, wb);
                    if q[0] < 8.0 || q[2] < 8.0 || q[0] > w - 8.0 || q[2] > h - 8.0 {
                        continue;
                    }
                    let g = crate::nature::carved_ground_at(&world, &carve, q[0], q[2]);
                    if g > q[1] + 0.01 {
                        bad.push((q, g - q[1]));
                    }
                }
            }
        }
        bad.sort_by(|a, b| b.1.total_cmp(&a.1));
        assert!(bad.is_empty(), "{} points où le sol passe au-dessus, pires : {:?}", bad.len(), &bad[..bad.len().min(6)]);
    }

    #[test]
    fn sidewalks_never_float_above_the_ground() {
        let mut world = scene::demo_city();
        for _ in 0..300 {
            world.tick();
        }
        let strips = scene::roads(&world);
        let carve = crate::nature::RoadCarve::new(&strips);
        let _ = super::road_network_cached(&world, &strips, None);
        let RoadNetworkMesh { mesh, strips: merged, caps, .. } = road_network(&world, &strips);
        let banks = triangles(&mesh, Layer::Lawn);
        let (w, h) = crate::nature::play_size_m(&world);
        let mut floating = Vec::new();
        for (strip, cap) in merged.iter().zip(&caps) {
            let profile = Profile::of(strip.spec);
            if profile.sidewalk <= 0.0 || strip.ring_center.is_some() {
                continue;
            }
            let path = Path::new(&strip.points);
            let total = path.length();
            let mut s = cap[0].core + 2.0;
            while s < total - cap[1].core - 2.0 {
                let i = path.arc.partition_point(|a| *a < s).min(strip.structure.len() - 1);
                if strip.structure[i] == Structure::Ground {
                    let (p, n) = path.at(s);
                    for side in [-1.0f32, 1.0] {
                        let q = offset(p, n, (profile.reach() + 0.6) * side, 0.0);
                        if q[0] < 16.0 || q[2] < 16.0 || q[0] > w - 16.0 || q[2] > h - 16.0 {
                            continue;
                        }
                        let natural = ground_altitude_m(&world, q[0], q[2]);
                        // Ravin plus profond que le remblai autorisé : talus de route.
                        if natural < p[1] - crate::nature::MAX_FILL_M + 0.2 {
                            continue;
                        }
                        let g = crate::nature::carved_ground_at(&world, &carve, q[0], q[2]);
                        // Un petit écart est couvert par le talus d'herbe au
                        // pied du trottoir ; jamais de jour visible.
                        let foot = offset(p, n, (profile.reach() + 0.15) * side, 0.0);
                        let banked = covered(&banks, [foot[0], foot[2]]);
                        if g < p[1] - 0.7 || (g < p[1] - 0.2 && !banked) {
                            floating.push((q, p[1] - g));
                        }
                    }
                }
                s += 2.0;
            }
        }
        floating.sort_by(|a, b| b.1.total_cmp(&a.1));
        assert!(floating.is_empty(), "{} bords de trottoir au-dessus du sol, pires : {:?}", floating.len(), &floating[..floating.len().min(6)]);
    }

    #[test]
    fn demo_network_renders_with_roundabout_island() {
        let mut world = scene::demo_city();
        for _ in 0..3000 {
            world.tick();
        }
        assert!(!world.roads().roundabouts().is_empty(), "la démo a un rond-point");
        let strips = scene::roads(&world);
        let mesh = road_mesh(&world, &strips);
        assert!(mesh.is_sane());
        let used = layers(&mesh);
        for layer in [Layer::Asphalt, Layer::Marking, Layer::Sidewalk, Layer::Lawn, Layer::Guardrail, Layer::Gravel, Layer::Signs, Layer::Signal] {
            assert!(used.contains(&layer.index()), "{layer:?} absent de la démo");
        }
    }
}

#[cfg(test)]
mod gore_tests {
    use super::*;

    /// Musoir d'une boucle de trèfle (partie presque dans l'axe) : la
    /// bretelle est la boucle, jamais la chaussée (qui serait cachée).
    #[test]
    fn a_cloverleaf_loop_is_the_ramp_not_the_carriageway() {
        let mut world = crate::scene::large_map_world(sim_core::MapType::Valley, 3);
        for _ in 0..4 {
            world.tick();
        }
        let strips = crate::scene::roads(&world);
        let merged = merge_continuations(&strips);
        let mut ends: HashMap<u32, Vec<(usize, bool)>> = HashMap::new();
        for (i, s) in merged.iter().enumerate() {
            ends.entry(s.nodes[0]).or_default().push((i, true));
            ends.entry(s.nodes[1]).or_default().push((i, false));
        }
        let mut gores = 0;
        for list in ends.values() {
            let arms: Vec<Arm> = list.iter().map(|&(i, start)| Arm::new(&merged[i], i, start, None)).collect();
            if let Some((a, b, ramp, _, _)) = gore(&arms) {
                assert!(arms[ramp].half < arms[a].half && arms[ramp].half < arms[b].half, "bretelle plus large que la chaussée");
                gores += 1;
            }
        }
        assert!(gores >= 8, "{gores} musoirs");
    }
}

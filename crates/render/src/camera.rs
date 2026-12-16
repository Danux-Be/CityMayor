//! Collision de la caméra : l'œil n'entre ni dans un bâtiment ni sous terre.
//!
//! Les bâtiments dessinés sont réduits à un relief (altitude du point le plus
//! haut, maille de 1 m). L'œil est une sphère : quand l'orbite le mettrait
//! dans un mur, il se rapproche du point visé ou passe au-dessus du toit,
//! selon le plus court, et il glisse au lieu de sauter.

// Clés entières : un hacheur rapide (une clé par mètre de route ou de mur).
use rustc_hash::FxHashMap as HashMap;

use crate::urban::UrbanMesh;

/// Rayon dégagé autour de l'œil (m) : plus que le coin du plan proche
/// (1,3 m en 16:9, 1,6 m en 32:9).
pub const EYE_RADIUS_M: f32 = 2.5;
/// Hauteur de l'œil au-dessus d'un toit (m).
pub const ROOF_CLEARANCE_M: f32 = 2.0;
/// Côté d'un bloc du relief, en mailles de 1 m.
const BLOCK: i32 = 16;
const BLOCK_CELLS: usize = (BLOCK * BLOCK) as usize;
/// Distance horizontale minimale au point visé quand l'œil se rapproche (m).
const MIN_PULL_M: f32 = 6.0;
/// Pas d'exploration (m).
const STEP_M: f32 = 0.5;
/// Vitesse de montée minimale le long d'un mur (m/s).
const CLIMB_M_S: f32 = 40.0;

/// Vitesse de retour maximale vers l'orbite (m/s).
const RETURN_M_S: f32 = 120.0;

type Cells = Box<[f32; BLOCK_CELLS]>;

fn cell(x: f32, z: f32) -> (i32, i32) {
    (x.floor() as i32, z.floor() as i32)
}

fn slot(cx: i32, cz: i32) -> ((i32, i32), usize) {
    let (bx, bz) = (cx.div_euclid(BLOCK), cz.div_euclid(BLOCK));
    ((bx, bz), ((cz - bz * BLOCK) * BLOCK + cx - bx * BLOCK) as usize)
}

/// Relief des bâtiments d'un morceau de ville.
#[derive(Clone, Debug, Default)]
pub struct SolidPatch {
    blocks: HashMap<(i32, i32), Cells>,
}

impl SolidPatch {
    fn raise(&mut self, cx: i32, cz: i32, y: f32) {
        let (block, i) = slot(cx, cz);
        let cells = self.blocks.entry(block).or_insert_with(|| Box::new([f32::NEG_INFINITY; BLOCK_CELLS]));
        cells[i] = cells[i].max(y);
    }

    /// Ajoute les triangles à partir de l'indice `from`. `keep` limite
    /// l'emprise (une flèche de grue au-dessus de la rue n'est pas un mur).
    pub fn add(&mut self, mesh: &UrbanMesh, from: usize, keep: impl Fn(f32, f32) -> bool) {
        for t in mesh.indices[from..].chunks_exact(3) {
            let p = [0, 1, 2].map(|k| mesh.positions[t[k] as usize]);
            self.triangle(p, &keep);
        }
    }

    /// Ajoute les chaussées au sol : en remblai, elles dépassent le terrain.
    /// Les ponts restent franchissables par-dessous.
    pub fn add_roads(&mut self, strips: &[crate::scene::RoadStrip]) {
        for s in strips {
            for (w, k) in s.points.windows(2).zip(s.structure.windows(2)) {
                if k.iter().any(|k| *k != crate::profile::Structure::Ground) {
                    continue;
                }
                let (dx, dz) = (w[1][0] - w[0][0], w[1][2] - w[0][2]);
                let l = dx.hypot(dz).max(1e-3);
                let (nx, nz) = (-dz / l * s.half_width_m, dx / l * s.half_width_m);
                let side = |p: [f32; 3], k: f32| [p[0] + nx * k, p[1], p[2] + nz * k];
                let q = [side(w[0], 1.0), side(w[0], -1.0), side(w[1], -1.0), side(w[1], 1.0)];
                self.triangle([q[0], q[1], q[2]], &|_, _| true);
                self.triangle([q[0], q[2], q[3]], &|_, _| true);
            }
        }
    }

    fn triangle(&mut self, p: [[f32; 3]; 3], keep: &impl Fn(f32, f32) -> bool) {
        // Les arêtes : un mur vertical n'a que cela en plan.
        for (a, b) in [(p[0], p[1]), (p[1], p[2]), (p[2], p[0])] {
            let n = ((b[0] - a[0]).hypot(b[2] - a[2]) / 0.5).ceil().max(1.0) as usize;
            for k in 0..=n {
                let t = k as f32 / n as f32;
                let q = [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t);
                if keep(q[0], q[2]) {
                    let (cx, cz) = cell(q[0], q[2]);
                    self.raise(cx, cz, q[1]);
                }
            }
        }
        // L'intérieur : le plan au centre de chaque maille.
        let (ux, uz) = (p[1][0] - p[0][0], p[1][2] - p[0][2]);
        let (vx, vz) = (p[2][0] - p[0][0], p[2][2] - p[0][2]);
        let area = ux * vz - uz * vx;
        if area.abs() < 1e-4 {
            return;
        }
        let min = |i: usize| p[0][i].min(p[1][i]).min(p[2][i]);
        let max = |i: usize| p[0][i].max(p[1][i]).max(p[2][i]);
        let ((x0, z0), (x1, z1)) = (cell(min(0), min(2)), cell(max(0), max(2)));
        for cz in z0..=z1 {
            for cx in x0..=x1 {
                let (x, z) = (cx as f32 + 0.5, cz as f32 + 0.5);
                let (dx, dz) = (x - p[0][0], z - p[0][2]);
                let (s, t) = ((dx * vz - dz * vx) / area, (ux * dz - uz * dx) / area);
                if s >= 0.0 && t >= 0.0 && s + t <= 1.0 && keep(x, z) {
                    self.raise(cx, cz, p[0][1] + (p[1][1] - p[0][1]) * s + (p[2][1] - p[0][1]) * t);
                }
            }
        }
    }
}

/// Morceau de ville (coin, en tuiles).
pub type Source = (u32, u32);

/// Source du relief des routes.
pub const ROADS: Source = (u32::MAX, u32::MAX);

/// Relief de tous les bâtiments, par morceau de ville.
#[derive(Clone, Debug, Default)]
pub struct Solids {
    blocks: HashMap<(i32, i32), Vec<(Source, Cells)>>,
    sources: HashMap<Source, (Vec<(i32, i32)>, f32)>,
    tallest: Option<f32>,
}

impl Solids {
    /// Remplace le relief d'un morceau.
    pub fn replace(&mut self, source: Source, patch: SolidPatch) {
        if let Some((blocks, _)) = self.sources.remove(&source) {
            for b in blocks {
                if let Some(list) = self.blocks.get_mut(&b) {
                    list.retain(|(s, _)| *s != source);
                    if list.is_empty() {
                        self.blocks.remove(&b);
                    }
                }
            }
        }
        if !patch.blocks.is_empty() {
            let top = patch.blocks.values().flat_map(|c| c.iter()).fold(f32::NEG_INFINITY, |m, y| m.max(*y));
            self.sources.insert(source, (patch.blocks.keys().copied().collect(), top));
            for (b, cells) in patch.blocks {
                self.blocks.entry(b).or_default().push((source, cells));
            }
        }
        self.tallest = self.sources.values().map(|s| s.1).reduce(f32::max);
    }

    /// Altitude du plus haut bâtiment.
    #[must_use]
    pub fn tallest(&self) -> f32 {
        self.tallest.unwrap_or(f32::NEG_INFINITY)
    }

    /// Point le plus haut à moins de `radius` (m) ; −∞ si rien.
    #[must_use]
    pub fn top(&self, x: f32, z: f32, radius: f32) -> f32 {
        let ((x0, z0), (x1, z1)) = (cell(x - radius, z - radius), cell(x + radius, z + radius));
        let mut top = f32::NEG_INFINITY;
        for cz in z0..=z1 {
            for cx in x0..=x1 {
                // Distance à la maille, pas à son centre.
                let dx = x - x.clamp(cx as f32, cx as f32 + 1.0);
                let dz = z - z.clamp(cz as f32, cz as f32 + 1.0);
                if dx * dx + dz * dz > radius * radius {
                    continue;
                }
                let (block, i) = slot(cx, cz);
                if let Some(list) = self.blocks.get(&block) {
                    top = list.iter().fold(top, |m, (_, c)| m.max(c[i]));
                }
            }
        }
        top
    }

    /// Altitude minimale de l'œil au-dessus des bâtiments.
    #[must_use]
    pub fn floor(&self, x: f32, z: f32) -> f32 {
        self.top(x, z, EYE_RADIUS_M) + ROOF_CLEARANCE_M
    }
}

/// Position de l'œil, retenue d'une image à l'autre.
#[derive(Clone, Copy, Debug, Default)]
pub struct Rig {
    eye: Option<[f32; 3]>,
    /// Écart à l'orbite : nul quand rien ne gêne.
    offset: [f32; 3],
    pulled: bool,
}

impl Rig {
    /// La prochaine position sera un saut (vue imposée).
    pub fn jump(&mut self) {
        *self = Self::default();
    }

    /// Où l'œil devrait être : sur l'orbite si elle est libre, sinon
    /// rapproché du point visé ou au-dessus du toit.
    fn target(&mut self, aim: [f32; 3], wanted: [f32; 3], solids: &Solids, ground: &impl Fn(f32, f32) -> f32) -> [f32; 3] {
        let lifted = |p: [f32; 3]| [p[0], p[1].max(ground(p[0], p[2])), p[2]];
        let wanted = lifted(wanted);
        let floor = solids.floor(wanted[0], wanted[2]);
        if wanted[1] >= floor {
            self.pulled = false;
            return wanted;
        }
        let over = [wanted[0], floor, wanted[2]];
        // Dernier point libre en partant du point visé, sans traverser de mur.
        let flat = (wanted[0] - aim[0]).hypot(wanted[2] - aim[2]);
        let n = (flat / STEP_M).ceil().clamp(1.0, 800.0) as usize;
        let mut free = None;
        for k in 1..=n {
            let t = k as f32 / n as f32;
            let p = lifted([0, 1, 2].map(|i| aim[i] + (wanted[i] - aim[i]) * t));
            if p[1] < solids.floor(p[0], p[2]) {
                // Un obstacle contre le point visé ne compte pas encore.
                if flat * t < MIN_PULL_M {
                    continue;
                }
                break;
            }
            free = Some((p, flat * t));
        }
        // Le choix ne change pas pour un rien.
        let bias = if self.pulled { 1.5 } else { 0.8 };
        let hidden = !sees(over, aim, solids);
        let near = free.filter(|(_, d)| *d >= MIN_PULL_M).map(|(p, _)| p).filter(|p| hidden || dist(*p, wanted) < (floor - wanted[1]) * bias);
        self.pulled = near.is_some();
        near.unwrap_or(over)
    }

    /// Avance d'une image. `ground` donne l'altitude minimale au-dessus du
    /// sol ou de l'eau.
    pub fn advance(&mut self, aim: [f32; 3], wanted: [f32; 3], solids: &Solids, ground: impl Fn(f32, f32) -> f32, dt: f32) -> [f32; 3] {
        let target = self.target(aim, wanted, solids, &ground);
        let Some(prev) = self.eye else {
            let y = target[1].max(solids.floor(target[0], target[2]));
            return self.settle([target[0], y, target[2]], wanted);
        };
        let k = 1.0 - (-8.0 * dt).exp();
        let gap = [0, 1, 2].map(|i| target[i] - wanted[i] - self.offset[i]);
        // Retour amorti et plafonné : pas de chute du haut d'une tour.
        let speed = k.min(RETURN_M_S * dt / dist(gap, [0.0; 3]).max(1e-3));
        for i in 0..3 {
            self.offset[i] += gap[i] * speed;
        }
        let to = [0, 1, 2].map(|i| wanted[i] + self.offset[i]);
        let eye = slide(prev, to, solids, &ground, dt);
        self.settle(eye, wanted)
    }

    fn settle(&mut self, eye: [f32; 3], wanted: [f32; 3]) -> [f32; 3] {
        self.eye = Some(eye);
        self.offset = [0, 1, 2].map(|i| eye[i] - wanted[i]);
        eye
    }
}

fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// Rien ne cache-t-il `aim` depuis `eye` ?
fn sees(eye: [f32; 3], aim: [f32; 3], solids: &Solids) -> bool {
    let flat = (eye[0] - aim[0]).hypot(eye[2] - aim[2]);
    let n = (flat / STEP_M).ceil().clamp(1.0, 800.0) as usize;
    (0..n).all(|k| {
        let t = k as f32 / n as f32;
        let p = [0, 1, 2].map(|i| aim[i] + (eye[i] - aim[i]) * t);
        // Le pied du point visé ne compte pas (bordure, mobilier).
        flat * t < 3.0 || p[1] >= solids.top(p[0], p[2], 0.0)
    })
}

/// Va vers `to` sans traverser de bâtiment : devant un mur, l'œil s'arrête
/// et monte, puis passe au-dessus.
fn slide(from: [f32; 3], to: [f32; 3], solids: &Solids, ground: &impl Fn(f32, f32) -> f32, dt: f32) -> [f32; 3] {
    let level = |x: f32, y: f32, z: f32| [x, y.max(ground(x, z)).max(solids.floor(x, z)), z];
    let flat = (to[0] - from[0]).hypot(to[2] - from[2]);
    if from[1].min(to[1]) > solids.tallest() + ROOF_CLEARANCE_M {
        return level(to[0], to[1], to[2]);
    }
    let n = (flat / STEP_M).ceil().clamp(1.0, 2_000.0) as usize;
    // Là où l'œil se trouve, il ne peut pas déjà être dans un mur (un
    // bâtiment vient peut-être d'y pousser).
    let mut at = level(from[0], from[1], from[2]);
    let mut climb = None;
    for k in 1..=n {
        let t = k as f32 / n as f32;
        let (x, z) = (from[0] + (to[0] - from[0]) * t, from[2] + (to[2] - from[2]) * t);
        let y = at[1].max(from[1] + (to[1] - from[1]) * t).max(ground(x, z));
        let rise = solids.floor(x, z) - y;
        if rise > 0.0 {
            let left = climb.get_or_insert((CLIMB_M_S.max(rise * 2.5)) * dt);
            if rise > *left {
                at[1] = y.max(at[1]) + *left;
                return at;
            }
            *left -= rise;
        }
        at = [x, y + rise.max(0.0), z];
    }
    level(at[0], to[1], at[2])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(x0: f32, z0: f32, x1: f32, z1: f32, h: f32) -> SolidPatch {
        let mesh = UrbanMesh { positions: vec![[x0, h, z0], [x1, h, z0], [x1, h, z1], [x0, h, z1]], indices: vec![0, 1, 2, 0, 2, 3], ..UrbanMesh::default() };
        let mut patch = SolidPatch::default();
        patch.add(&mesh, 0, |_, _| true);
        patch
    }

    /// Une rue est-ouest de 20 m entre deux rangées, la seconde très haute.
    fn street() -> Solids {
        let mut s = Solids::default();
        s.replace((0, 0), block(-200.0, 10.0, 200.0, 30.0, 15.0));
        s.replace((1, 0), block(-200.0, -30.0, 200.0, -10.0, 90.0));
        s
    }

    fn orbit(aim: [f32; 3], yaw: f32, pitch: f32, d: f32) -> [f32; 3] {
        let h = d * pitch.cos();
        [aim[0] + h * yaw.sin(), aim[1] + d * pitch.sin(), aim[2] + h * yaw.cos()]
    }

    #[test]
    fn the_relief_matches_the_mesh() {
        let mut s = street();
        assert_eq!(s.top(0.0, 20.0, 0.0), 15.0);
        assert_eq!(s.top(0.0, 8.0, 2.5), 15.0);
        assert_eq!(s.top(0.0, 0.0, 2.5), f32::NEG_INFINITY);
        assert_eq!(s.tallest(), 90.0);
        s.replace((1, 0), SolidPatch::default());
        assert_eq!(s.tallest(), 15.0);
        assert_eq!(s.top(0.0, -20.0, 1.0), f32::NEG_INFINITY);
    }

    #[test]
    fn a_crane_jib_outside_its_site_is_ignored() {
        let mesh = UrbanMesh { positions: vec![[0.0, 40.0, 0.0], [60.0, 40.0, 0.0], [60.0, 40.0, 1.0]], indices: vec![0, 1, 2], ..UrbanMesh::default() };
        let mut patch = SolidPatch::default();
        patch.add(&mesh, 0, |x, _| x < 20.0);
        let mut s = Solids::default();
        s.replace((0, 0), patch);
        assert_eq!(s.top(10.0, 0.5, 0.5), 40.0);
        assert_eq!(s.top(40.0, 0.5, 0.5), f32::NEG_INFINITY);
    }

    #[test]
    fn roads_on_embankments_hold_the_eye_but_bridges_do_not() {
        use crate::profile::Structure;
        let strip = |structure| crate::scene::RoadStrip {
            points: vec![[0.0, 5.0, 0.0], [40.0, 5.0, 0.0]],
            half_width_m: 6.0,
            spec: sim_core::RoadSpec::TWO_WAY,
            nodes: [0, 1],
            progress: 1.0,
            ring_center: None,
            structure: vec![structure; 2],
            tram: false,
            walled: false,
        };
        for (structure, top) in [(Structure::Ground, 5.0), (Structure::Bridge, f32::NEG_INFINITY)] {
            let mut patch = SolidPatch::default();
            patch.add_roads(&[strip(structure)]);
            let mut s = Solids::default();
            s.replace(ROADS, patch);
            assert_eq!(s.top(20.0, 3.0, 0.5), top);
        }
    }

    #[test]
    fn the_orbit_is_untouched_in_the_open() {
        let s = street();
        let mut rig = Rig::default();
        let aim = [0.0, 0.0, 0.0];
        for k in 0..100 {
            let wanted = orbit(aim, 1.57, 0.3, 30.0 + k as f32);
            assert_eq!(rig.advance(aim, wanted, &s, |_, _| 2.0, 0.016), wanted, "{k}");
        }
    }

    #[test]
    fn a_wall_behind_the_eye_brings_it_closer_and_a_low_roof_lifts_it() {
        let s = street();
        let aim = [0.0, 0.0, 0.0];
        // Tour de 90 m derrière : on reste dans la rue.
        let eye = Rig::default().advance(aim, orbit(aim, std::f32::consts::PI, 0.3, 25.0), &s, |_, _| 2.0, 0.016);
        assert!(eye[2] > -8.0 && eye[2] < -5.0 && eye[1] < 10.0, "{eye:?}");
        // Au bord d'un toit de 15 m, œil à 15,1 m : on passe au-dessus.
        let eye = Rig::default().advance(aim, orbit(aim, 0.0, 1.0, 18.0), &s, |_, _| 2.0, 0.016);
        assert!((eye[1] - 17.0).abs() < 0.01 && eye[2] > 9.0, "{eye:?}");
    }

    #[test]
    fn a_roof_that_hides_the_focus_is_not_worth_climbing() {
        // Un mur de 14 m devant un toit de 11 m : du toit, on ne voit rien.
        let mut s = Solids::default();
        s.replace((0, 0), block(-50.0, 12.0, 50.0, 14.0, 14.0));
        s.replace((1, 0), block(-50.0, 14.0, 50.0, 60.0, 11.0));
        let aim = [0.0, 1.6, 0.0];
        let eye = Rig::default().advance(aim, orbit(aim, 0.0, 0.45, 24.0), &s, |_, _| 2.0, 0.016);
        assert!(eye[2] < 12.0, "{eye:?}");
        assert!(sees(eye, aim, &s));
    }

    #[test]
    fn no_motion_ever_enters_a_building_or_the_ground() {
        let s = street();
        let ground = |x: f32, _: f32| 2.0 + 3.0 * (x * 0.02).sin();
        let mut rig = Rig::default();
        let mut aim = [0.0, 0.0, 0.0];
        let mut prev: Option<[f32; 3]> = None;
        for k in 0..20_000u32 {
            let t = k as f32 * 0.016;
            // Déplacements, rotations et zooms mêlés, y compris brusques.
            aim = [aim[0] + 0.6 * (t * 0.31).sin(), 0.0, 45.0 * (t * 0.23).sin()];
            let wanted = orbit(aim, t * 0.7, 0.65 + 0.55 * (t * 0.17).sin(), 60.0 + 50.0 * (t * 0.41).sin());
            let eye = rig.advance(aim, wanted, &s, ground, 0.016);
            assert!(eye.iter().all(|v| v.is_finite()));
            assert!(eye[1] >= s.floor(eye[0], eye[2]) - 0.01, "image {k} : dans un bâtiment, {eye:?}");
            assert!(eye[1] >= ground(eye[0], eye[2]) - 0.01, "image {k} : sous terre, {eye:?}");
            if let Some(p) = prev {
                assert!(dist(p, eye) < 6.0, "image {k} : saut de {} m", dist(p, eye));
            }
            prev = Some(eye);
        }
    }

    #[test]
    fn the_eye_climbs_over_a_tower_and_comes_back_down() {
        let s = street();
        let mut rig = Rig::default();
        let (mut highest, mut last) = (0.0f32, [0.0; 3]);
        for k in 0..2_000 {
            // Panoramique vers le nord, à travers la rangée de tours.
            let aim = [0.0, 0.0, 10.0 - (k as f32 * 0.1).min(90.0)];
            last = rig.advance(aim, orbit(aim, 0.0, 0.3, 12.0), &s, |_, _| 2.0, 0.016);
            highest = highest.max(last[1]);
        }
        assert!(highest >= 92.0, "{highest}");
        assert!(dist(last, orbit([0.0, 0.0, -80.0], 0.0, 0.3, 12.0)) < 0.5, "{last:?}");
    }

    #[test]
    fn a_building_growing_on_the_eye_pushes_it_out() {
        let mut s = Solids::default();
        let mut rig = Rig::default();
        let aim = [0.0, 0.0, 0.0];
        let wanted = orbit(aim, 0.0, 0.4, 30.0);
        assert_eq!(rig.advance(aim, wanted, &s, |_, _| 2.0, 0.016), wanted);
        s.replace((0, 0), block(-50.0, 15.0, 50.0, 40.0, 30.0));
        let eye = rig.advance(aim, wanted, &s, |_, _| 2.0, 0.016);
        assert!(eye[1] >= s.floor(eye[0], eye[2]), "{eye:?}");
    }
}

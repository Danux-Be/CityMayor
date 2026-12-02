//! Piétons : des habitants animés sur les trottoirs.
//!
//! Présentation seule : rien ici ne revient dans la simulation. La foule est
//! un échantillon des habitants, dosé par l'heure et la pluie.
//!
//! - **Promenades** ([`WalkNetwork`]) : les trottoirs dessinés par `roads`,
//!   mis bout à bout d'un coin à l'autre. Sans traversée (lot suivant), un
//!   îlot est une boucle : on y marche d'une porte à une autre.
//! - **Marche** ([`CrowdView`]) : chacun tient sa droite, double les plus
//!   lents s'il y a la place, se serre quand on le croise, s'arrête parfois.
//! - **Pose** : les mouvements des modèles sont échantillonnés en matrices
//!   d'os ([`People::bones`], une ligne de texture par image) ; l'étiquette
//!   d'instance dit au shader quelle ligne lire. La phase de marche suit la
//!   distance parcourue : les pieds ne glissent pas.

use std::collections::HashMap;
use std::sync::OnceLock;

use sim_core::{BuildingKind, World};

use crate::roads::{sidewalk_span, walk_center, walk_half_band, Path, Profile, RoadNetworkMesh, WalkEnd, CURB_M};
use crate::vehicles::activity;

// --------------------------------------------------------------------- modèles

/// Niveaux de détail d'un modèle.
pub const LOD_COUNT: usize = 3;
/// Os de chaque squelette (le même pour tous).
pub const BONE_COUNT: usize = 23;
/// Largeur de la texture d'os : trois texels (lignes d'une matrice 3 × 4)
/// par os.
pub const BONE_TEXELS: usize = BONE_COUNT * 3;

/// Maillage d'un niveau. `weights[i]` : quatre influences, `os + poids`
/// (poids dans `[0, 1[`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PersonMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub weights: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
}

/// Mouvements utilisés dans la rue.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Motion {
    Walk,
    Run,
    Idle,
    Phone,
}

const MOTIONS: [(Motion, &str); 4] = [(Motion::Walk, "marche"), (Motion::Run, "course"), (Motion::Idle, "attente"), (Motion::Phone, "telephone")];

/// Images d'un mouvement dans la texture d'os : `frames` intervalles à partir
/// de la ligne `start` (`frames + 1` lignes, la dernière répète la première).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Clip {
    pub start: u32,
    pub frames: u32,
    pub seconds: f32,
}

/// Âge d'un modèle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Age {
    Child,
    Teen,
    Adult,
    Senior,
}

/// Modèles : nom, vitesses de marche et de course (m/s, `personnages.json`),
/// fréquence, âge.
const PEOPLE: [(&str, f32, f32, u32, Age); 16] = [
    ("homme_chemise", 1.4, 2.9, 8, Age::Adult),
    ("homme_sweat", 1.45, 2.9, 8, Age::Adult),
    ("homme_veste", 1.35, 2.9, 7, Age::Adult),
    ("homme_decontracte", 1.4, 2.9, 8, Age::Adult),
    ("homme_costume", 1.45, 2.9, 6, Age::Adult),
    ("ouvrier", 1.35, 2.9, 5, Age::Adult),
    ("femme_casual", 1.35, 2.9, 9, Age::Adult),
    ("femme_ville", 1.35, 2.9, 9, Age::Adult),
    ("femme_tailleur", 1.35, 2.9, 7, Age::Adult),
    ("femme_sport", 1.45, 2.9, 5, Age::Adult),
    ("adolescent", 1.45, 2.9, 5, Age::Teen),
    ("adolescente", 1.4, 2.9, 5, Age::Teen),
    ("garcon", 1.15, 2.6, 4, Age::Child),
    ("fille", 1.15, 2.6, 4, Age::Child),
    ("senior_homme", 1.05, 2.0, 6, Age::Senior),
    ("senior_femme", 1.0, 2.0, 6, Age::Senior),
];
const SPORTY: usize = 9;

/// Couches de texture, dans l'ordre des modèles.
pub const PERSON_NAMES: [&str; PEOPLE.len()] = {
    let mut names = [""; PEOPLE.len()];
    let mut i = 0;
    while i < PEOPLE.len() {
        names[i] = PEOPLE[i].0;
        i += 1;
    }
    names
};

/// Teintes des hauts et des cheveux ; l'indice 0 garde la couleur du modèle.
pub const TOP_TINTS: [[f32; 3]; 16] = [
    [0.0; 3],
    [0.86, 0.85, 0.82],
    [0.09, 0.10, 0.12],
    [0.34, 0.36, 0.39],
    [0.12, 0.18, 0.32],
    [0.24, 0.38, 0.58],
    [0.45, 0.10, 0.12],
    [0.16, 0.30, 0.22],
    [0.42, 0.43, 0.28],
    [0.62, 0.52, 0.38],
    [0.76, 0.56, 0.16],
    [0.70, 0.32, 0.24],
    [0.55, 0.38, 0.55],
    [0.36, 0.56, 0.58],
    [0.78, 0.60, 0.62],
    [0.30, 0.22, 0.17],
];
pub const HAIR_TINTS: [[f32; 3]; 8] =
    [[0.0; 3], [0.06, 0.05, 0.045], [0.16, 0.10, 0.06], [0.28, 0.17, 0.09], [0.45, 0.30, 0.15], [0.60, 0.46, 0.26], [0.38, 0.15, 0.06], [0.50, 0.49, 0.48]];

/// Luminance linéaire moyenne du haut et des cheveux de chaque modèle (mesurée
/// sur les textures ; 1 = pas de zone reteintable).
pub const SHADES: [[f32; 2]; PEOPLE.len()] = [
    [0.0585, 0.0486], // homme_chemise
    [0.0613, 0.0028], // homme_sweat
    [1.0, 0.0119], // homme_veste
    [0.3822, 0.0602], // homme_decontracte
    [1.0, 0.0102], // homme_costume
    [1.0, 0.0107], // ouvrier
    [0.4688, 0.0265], // femme_casual
    [0.2369, 0.0612], // femme_ville
    [1.0, 0.0033], // femme_tailleur
    [0.0889, 0.0537], // femme_sport
    [0.3612, 0.0286], // adolescent
    [0.0796, 0.0123], // adolescente
    [0.1799, 0.0031], // garcon
    [0.2034, 0.0292], // fille
    [1.0, 0.2452], // senior_homme
    [1.0, 0.3349], // senior_femme
];

#[derive(Clone, Debug)]
pub struct PersonModel {
    pub name: &'static str,
    pub lods: [PersonMesh; LOD_COUNT],
    clips: [Clip; MOTIONS.len()],
}

impl PersonModel {
    #[must_use]
    pub fn clip(&self, motion: Motion) -> Clip {
        self.clips[motion as usize]
    }
}

/// Tous les modèles et leur texture d'os.
#[derive(Clone, Debug, Default)]
pub struct People {
    pub models: Vec<PersonModel>,
    /// Lignes de `BONE_TEXELS` texels.
    pub bones: Vec<[f32; 4]>,
}

type Mat = [[f32; 4]; 4];

/// Produit de matrices en colonnes.
fn mul(a: &Mat, b: &Mat) -> Mat {
    let mut out = [[0.0; 4]; 4];
    for (c, col) in out.iter_mut().enumerate() {
        for (r, x) in col.iter_mut().enumerate() {
            *x = (0..4).map(|k| a[k][r] * b[c][k]).sum();
        }
    }
    out
}

/// Courbe d'un os : instants et valeurs.
#[derive(Default)]
struct Curve {
    times: Vec<f32>,
    values: Vec<[f32; 4]>,
}

impl Curve {
    fn at(&self, t: f32, rest: [f32; 4], rotation: bool) -> [f32; 4] {
        let (Some(first), Some(last)) = (self.values.first(), self.values.last()) else { return rest };
        let i = self.times.partition_point(|&x| x <= t);
        if i == 0 {
            return *first;
        }
        if i >= self.times.len() {
            return *last;
        }
        let k = (t - self.times[i - 1]) / (self.times[i] - self.times[i - 1]).max(1e-6);
        let (a, mut b) = (self.values[i - 1], self.values[i]);
        if rotation && a.iter().zip(&b).map(|(x, y)| x * y).sum::<f32>() < 0.0 {
            b = b.map(|x| -x);
        }
        let mut out = [0.0; 4];
        for (o, (x, y)) in out.iter_mut().zip(a.iter().zip(&b)) {
            *o = x + (y - x) * k;
        }
        if rotation {
            let l = out.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-6);
            out = out.map(|x| x / l);
        }
        out
    }
}

impl People {
    fn add(&mut self, name: &'static str, bytes: &[u8]) -> Result<(), String> {
        let gltf = gltf::Gltf::from_slice(bytes).map_err(|e| e.to_string())?;
        let blob = gltf.blob.as_deref();
        let source = |b: gltf::Buffer| match b.source() {
            gltf::buffer::Source::Bin => blob,
            gltf::buffer::Source::Uri(_) => None,
        };
        let skin = gltf.skins().next().ok_or("squelette absent")?;
        let joints: Vec<usize> = skin.joints().map(|j| j.index()).collect();
        if joints.len() != BONE_COUNT {
            return Err(format!("{} os", joints.len()));
        }
        let inverse: Vec<Mat> = skin.reader(source).read_inverse_bind_matrices().ok_or("pose de repos absente")?.collect();

        let mut lods: [PersonMesh; LOD_COUNT] = Default::default();
        for node in gltf.nodes() {
            let (Some(mesh), Some(level)) = (node.mesh(), node.name().and_then(|n| n.strip_prefix("lod"))) else { continue };
            let out = lods.get_mut(level.parse::<usize>().map_err(|e| e.to_string())?).ok_or("niveau inconnu")?;
            for primitive in mesh.primitives() {
                let reader = primitive.reader(source);
                let base = out.positions.len() as u32;
                out.positions.extend(reader.read_positions().ok_or("positions absentes")?);
                out.normals.extend(reader.read_normals().ok_or("normales absentes")?);
                out.uvs.extend(reader.read_tex_coords(0).ok_or("uv absentes")?.into_f32());
                out.indices.extend(reader.read_indices().ok_or("indices absents")?.into_u32().map(|i| i + base));
                let bones = reader.read_joints(0).ok_or("os absents")?.into_u16();
                let weights = reader.read_weights(0).ok_or("poids absents")?.into_f32();
                out.weights.extend(bones.zip(weights).map(|(b, w)| {
                    let mut packed = [0.0; 4];
                    for (p, (b, w)) in packed.iter_mut().zip(b.iter().zip(&w)) {
                        *p = f32::from(*b) + w.clamp(0.0, 0.998);
                    }
                    packed
                }));
            }
        }

        // Parent de chaque nœud, pour remonter jusqu'à la racine.
        let nodes: Vec<gltf::Node> = gltf.nodes().collect();
        let mut parent = vec![None; nodes.len()];
        for node in &nodes {
            for child in node.children() {
                parent[child.index()] = Some(node.index());
            }
        }
        let mut clips = [Clip::default(); MOTIONS.len()];
        for (clip, (motion, label)) in clips.iter_mut().zip(MOTIONS) {
            let animation = gltf.animations().find(|a| a.name() == Some(label)).ok_or_else(|| format!("{label} absent"))?;
            let mut curves: HashMap<(usize, u8), Curve> = HashMap::new();
            let mut seconds = 0.0f32;
            for channel in animation.channels() {
                use gltf::animation::util::ReadOutputs;
                let reader = channel.reader(source);
                let times: Vec<f32> = reader.read_inputs().ok_or("instants absents")?.collect();
                seconds = seconds.max(times.last().copied().unwrap_or(0.0));
                let (kind, values): (u8, Vec<[f32; 4]>) = match reader.read_outputs().ok_or("valeurs absentes")? {
                    ReadOutputs::Translations(v) => (0, v.map(|v| [v[0], v[1], v[2], 0.0]).collect()),
                    ReadOutputs::Rotations(v) => (1, v.into_f32().collect()),
                    ReadOutputs::Scales(v) => (2, v.map(|v| [v[0], v[1], v[2], 0.0]).collect()),
                    ReadOutputs::MorphTargetWeights(_) => continue,
                };
                curves.insert((channel.target().node().index(), kind), Curve { times, values });
            }
            let moving = matches!(motion, Motion::Walk | Motion::Run);
            let frames = if moving { (seconds * 30.0).round().max(4.0) as u32 } else { 20 };
            *clip = Clip { start: (self.bones.len() / BONE_TEXELS) as u32, frames, seconds };
            let empty = Curve::default();
            for frame in 0..=frames {
                let t = seconds * frame as f32 / frames as f32;
                let local = |i: usize| -> Mat {
                    let (p, r, s) = nodes[i].transform().decomposed();
                    let curve = |kind: u8| curves.get(&(i, kind)).unwrap_or(&empty);
                    let p = curve(0).at(t, [p[0], p[1], p[2], 0.0], false);
                    let r = curve(1).at(t, r, true);
                    let s = curve(2).at(t, [s[0], s[1], s[2], 0.0], false);
                    gltf::scene::Transform::Decomposed { translation: [p[0], p[1], p[2]], rotation: r, scale: [s[0], s[1], s[2]] }.matrix()
                };
                for (joint, inverse) in joints.iter().zip(&inverse) {
                    let mut world = local(*joint);
                    let mut up = parent[*joint];
                    while let Some(i) = up {
                        world = mul(&local(i), &world);
                        up = parent[i];
                    }
                    let m = mul(&world, inverse);
                    self.bones.extend((0..3).map(|r| [m[0][r], m[1][r], m[2][r], m[3][r]]));
                }
            }
        }
        self.models.push(PersonModel { name, lods, clips });
        Ok(())
    }

    /// Lignes de la texture d'os.
    #[must_use]
    pub fn rows(&self) -> usize {
        self.bones.len() / BONE_TEXELS
    }
}

/// Modèles embarqués, chargés une fois.
///
/// # Panics
/// Si un `.glb` embarqué est illisible (erreur de build).
#[must_use]
pub fn people() -> &'static People {
    static LOADED: OnceLock<People> = OnceLock::new();
    macro_rules! files {
        ($($name:literal),* $(,)?) => {
            [$(include_bytes!(concat!("../assets/people/", $name, ".glb")).as_slice()),*]
        };
    }
    const FILES: [&[u8]; PEOPLE.len()] = files!(
        "homme_chemise", "homme_sweat", "homme_veste", "homme_decontracte", "homme_costume", "ouvrier", "femme_casual", "femme_ville",
        "femme_tailleur", "femme_sport", "adolescent", "adolescente", "garcon", "fille", "senior_homme", "senior_femme",
    );
    LOADED.get_or_init(|| {
        let mut all = People::default();
        for (name, bytes) in PERSON_NAMES.into_iter().zip(FILES) {
            all.add(name, bytes).unwrap_or_else(|e| panic!("{name} : {e}"));
        }
        all
    })
}

// ------------------------------------------------------------------ promenades

/// Point d'un trottoir et demi-largeur marchable.
type WalkPoint = ([f32; 3], f32);

/// Trottoirs mis bout à bout.
#[derive(Clone, Debug)]
struct Promenade {
    path: Path,
    length: f32,
    closed: bool,
    /// Abscisses des points et demi-largeur marchable en chacun.
    arc: Vec<f32>,
    bands: Vec<f32>,
    /// Côté des façades : +1 à droite du sens des abscisses, −1 à gauche.
    outer: f32,
}

impl Promenade {
    /// Ramène une abscisse dans la promenade.
    fn wrap(&self, s: f32) -> f32 {
        if self.closed { s.rem_euclid(self.length) } else { s.clamp(0.0, self.length) }
    }

    fn band(&self, s: f32) -> f32 {
        let i = self.arc.partition_point(|&a| a < s).clamp(1, self.arc.len() - 1);
        let t = ((s - self.arc[i - 1]) / (self.arc[i] - self.arc[i - 1]).max(1e-6)).clamp(0.0, 1.0);
        self.bands[i - 1] + (self.bands[i] - self.bands[i - 1]) * t
    }

    /// Distance à parcourir de `a` à `b` dans le sens `dir`.
    fn ahead(&self, a: f32, b: f32, dir: f32) -> f32 {
        let d = (b - a) * dir;
        if self.closed { d.rem_euclid(self.length) } else { d }
    }

    /// Point et direction (sens des abscisses).
    fn at(&self, s: f32, lat: f32) -> ([f32; 3], [f32; 2]) {
        let (p, n) = self.path.at(s);
        ([p[0] + n[0] * lat, p[1], p[2] + n[1] * lat], [n[1], -n[0]])
    }
}

/// Côté d'un carré de l'index des promenades, et pas d'échantillonnage (m).
const CELL_M: f32 = 8.0;
const SAMPLE_M: f32 = 2.0;

/// Trottoirs de toute la ville.
#[derive(Clone, Debug, Default)]
pub struct WalkNetwork {
    walks: Vec<Promenade>,
    index: HashMap<(i32, i32), Vec<(u32, f32)>>,
}

impl WalkNetwork {
    pub(crate) fn build(roads: &RoadNetworkMesh) -> Self {
        // --- un côté de rue : points du milieu de la bande marchable
        let mut sides: HashMap<(usize, bool), Vec<WalkPoint>> = HashMap::new();
        let mut order = Vec::new();
        for (i, (strip, caps)) in roads.strips.iter().zip(&roads.caps).enumerate() {
            let profile = Profile::of(strip.spec);
            if profile.sidewalk <= 0.0 || strip.progress < 1.0 || strip.points.len() < 2 {
                continue;
            }
            let path = Path::capped(&strip.points, caps);
            let offset = profile.half_width() + walk_center(profile.sidewalk);
            let band = walk_half_band(profile.sidewalk);
            for right in [false, true] {
                let side = if right { 1.0 } else { -1.0 };
                if roads.inner_sides[i] == Some(side) {
                    continue;
                }
                let (s0, s1) = sidewalk_span(caps, usize::from(right), path.length());
                let points = path.stations(s0, s1).into_iter().map(|(p, n, _)| ([p[0] + n[0] * offset * side, p[1] + CURB_M, p[2] + n[1] * offset * side], band));
                sides.insert((i, right), points.collect());
                order.push((i, right));
            }
        }
        // --- suite de chaque bout
        let mut links: HashMap<WalkEnd, (WalkEnd, usize, bool)> = HashMap::new();
        for (k, joint) in roads.walks.iter().enumerate() {
            let [a, b] = joint.ends;
            if sides.contains_key(&(a.0, a.1)) && sides.contains_key(&(b.0, b.1)) && !links.contains_key(&a) && !links.contains_key(&b) && a != b {
                links.insert(a, (b, k, true));
                links.insert(b, (a, k, false));
            }
        }
        // --- chaînes
        let mut used: HashMap<(usize, bool), bool> = HashMap::new();
        let mut network = Self::default();
        for &first in &order {
            if used.contains_key(&first) {
                continue;
            }
            // Remonte au début de la chaîne (ou fait le tour).
            let (mut key, mut forward, mut closed) = (first, true, false);
            while let Some(&((i, right, end), _, _)) = links.get(&(key.0, key.1, !forward)) {
                key = (i, right);
                forward = end;
                if key == first {
                    closed = true;
                    break;
                }
            }
            let outer = if key.1 == forward { 1.0 } else { -1.0 };
            let start = key;
            let mut points: Vec<WalkPoint> = Vec::new();
            let mut push = |p: [f32; 3], band: f32| {
                if points.last().is_none_or(|(q, _)| (q[0] - p[0]).powi(2) + (q[2] - p[2]).powi(2) > 0.01) {
                    points.push((p, band));
                }
            };
            loop {
                used.insert(key, true);
                let side = &sides[&key];
                let band = side[0].1;
                if forward {
                    side.iter().for_each(|(p, b)| push(*p, *b));
                } else {
                    side.iter().rev().for_each(|(p, b)| push(*p, *b));
                }
                let Some(&((i, right, end), joint, along)) = links.get(&(key.0, key.1, forward)) else { break };
                let corner = &roads.walks[joint].points;
                let band = band.min(sides[&(i, right)][0].1);
                let count = corner.len();
                for k in 1..count.saturating_sub(1) {
                    push(corner[if along { k } else { count - 1 - k }], band);
                }
                key = (i, right);
                forward = !end;
                if key == start {
                    break;
                }
            }
            if closed {
                let head = points[0];
                if points.last().is_some_and(|(q, _)| (q[0] - head.0[0]).powi(2) + (q[2] - head.0[2]).powi(2) <= 0.01) {
                    points.pop();
                }
                points.push(head);
            }
            if points.len() < 2 {
                continue;
            }
            let axis: Vec<[f32; 3]> = points.iter().map(|p| p.0).collect();
            let mut path = Path::new(&axis);
            if closed {
                path.close();
            }
            let mut arc = vec![0.0];
            for w in axis.windows(2) {
                arc.push(arc[arc.len() - 1] + ((w[1][0] - w[0][0]).powi(2) + (w[1][2] - w[0][2]).powi(2)).sqrt());
            }
            let length = path.length();
            let id = network.walks.len() as u32;
            let count = (length / SAMPLE_M).ceil().max(1.0) as usize;
            for k in 0..=count {
                let s = length * k as f32 / count as f32;
                let (p, _) = path.at(s);
                network.index.entry(cell(p[0], p[2])).or_default().push((id, s));
            }
            network.walks.push(Promenade { path, length, closed, arc, bands: points.iter().map(|p| p.1).collect(), outer });
        }
        network
    }

    /// Promenade la plus proche d'un point, à moins de `CELL_M` : (indice,
    /// abscisse, distance).
    fn nearest(&self, x: f32, z: f32) -> Option<(usize, f32, f32)> {
        let (cx, cz) = cell(x, z);
        let mut best: Option<(usize, f32, f32)> = None;
        for dz in -1..=1 {
            for dx in -1..=1 {
                for &(id, s) in self.index.get(&(cx + dx, cz + dz)).into_iter().flatten() {
                    let walk = &self.walks[id as usize];
                    // Affine entre deux échantillons.
                    for k in -2..=2 {
                        let s = walk.wrap(s + k as f32 * SAMPLE_M * 0.25);
                        let (p, _) = walk.at(s, 0.0);
                        let d = ((p[0] - x).powi(2) + (p[2] - z).powi(2)).sqrt();
                        if best.is_none_or(|b| d < b.2) {
                            best = Some((id as usize, s, d));
                        }
                    }
                }
            }
        }
        best.filter(|b| b.2 <= CELL_M)
    }

    /// Points des promenades, aux deux bords de la bande marchable.
    #[cfg(test)]
    pub(crate) fn samples(&self) -> Vec<[f32; 3]> {
        let mut out = Vec::new();
        for w in &self.walks {
            for k in 0..(w.length / 2.0) as usize {
                let s = k as f32 * 2.0 + 0.5;
                out.extend([-1.0, 0.0, 1.0].map(|side| w.at(s, side * w.band(s)).0));
            }
        }
        out
    }

    /// Longueur totale des trottoirs (m).
    #[must_use]
    pub fn length_m(&self) -> f32 {
        self.walks.iter().map(|w| w.length).sum()
    }
}

fn cell(x: f32, z: f32) -> (i32, i32) {
    ((x / CELL_M).floor() as i32, (z / CELL_M).floor() as i32)
}

// ----------------------------------------------------------------------- foule

/// Une entrée de bâtiment sur le trottoir.
#[derive(Clone, Copy, Debug)]
struct Door {
    walk: usize,
    s: f32,
    home: bool,
}

/// Un piéton.
#[derive(Clone, Debug)]
pub struct Walker {
    pub model: usize,
    top: u32,
    hair: u32,
    walk: usize,
    s: f32,
    dir: f32,
    /// Écart à la ligne médiane (droite des abscisses).
    lat: f32,
    /// Place préférée sur la moitié droite (part de la bande).
    habit: f32,
    cruise: f32,
    speed: f32,
    motion: Motion,
    /// Chemin restant.
    left: f32,
    /// Pause prévue : chemin restant à ce moment, durée, téléphone.
    pause: Option<(f32, f32, bool)>,
    /// Durée d'arrêt restante.
    still: f32,
    /// Avancement du mouvement courant (0..1).
    phase: f32,
    heading: f32,
    scale: f32,
    leaving: bool,
}

/// Ce qu'il faut pour dessiner un piéton.
#[derive(Clone, Copy, Debug)]
pub struct WalkerPose {
    pub position: [f32; 3],
    pub direction: [f32; 2],
    pub scale: f32,
    /// Ligne de la texture d'os (fraction : entre deux images).
    pub row: f32,
}

/// Encombrement : deux personnes plus proches que cela se gênent (m).
const BODY_M: f32 = 0.5;
/// Regard vers l'avant (m).
const LOOK_M: f32 = 5.0;
const ACCEL: f32 = 2.5;
const SIDE_SPEED: f32 = 0.7;
const MAX_STEP_S: f32 = 0.1;
/// Part des habitants dehors à l'heure de pointe (‰).
const OUTSIDE_PERMILLE: f32 = 60.0;
/// Trajets à pied (m).
const TRIP_M: [f32; 2] = [35.0, 600.0];

/// Toute la foule visible.
#[derive(Clone, Debug)]
pub struct CrowdView {
    network: WalkNetwork,
    walkers: Vec<Walker>,
    doors: Vec<Door>,
    /// Portes de chaque promenade, et cumul des poids (logements, autres).
    by_walk: Vec<Vec<usize>>,
    homes: Vec<(u64, usize)>,
    others: Vec<(u64, usize)>,
    residents: u32,
    signature: (u32, u32, u32),
    revision: u32,
    seed: u64,
    credit: f32,
    populated: bool,
    /// Nombre maximal de piétons (préréglage graphique).
    pub limit: usize,
}

impl Default for CrowdView {
    fn default() -> Self {
        Self {
            network: WalkNetwork::default(),
            walkers: Vec::new(),
            doors: Vec::new(),
            by_walk: Vec::new(),
            homes: Vec::new(),
            others: Vec::new(),
            residents: 0,
            signature: (u32::MAX, 0, 0),
            revision: 0,
            seed: 0x5EED_F007,
            credit: 0.0,
            populated: false,
            limit: 800,
        }
    }
}

impl CrowdView {
    #[must_use]
    pub fn walkers(&self) -> &[Walker] {
        &self.walkers
    }

    fn random(&mut self) -> u64 {
        self.seed = self.seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut x = self.seed;
        x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        x ^ (x >> 31)
    }

    fn unit(&mut self) -> f32 {
        (self.random() >> 40) as f32 / (1u64 << 24) as f32
    }

    /// Nouveaux trottoirs : chacun se replace ; ceux dont le trottoir a
    /// disparu s'en vont.
    pub fn set_network(&mut self, network: WalkNetwork) {
        let old = std::mem::replace(&mut self.network, network);
        let network = &self.network;
        self.walkers.retain_mut(|w| {
            let (p, t) = old.walks[w.walk].at(w.s, w.lat);
            let Some((walk, s, gap)) = network.nearest(p[0], p[2]) else { return false };
            if gap > 1.5 {
                return false;
            }
            let (q, u) = network.walks[walk].at(s, 0.0);
            let along = t[0] * u[0] + t[1] * u[1];
            w.dir = if along < 0.0 { -w.dir } else { w.dir };
            // Droite des abscisses : (−u.z, u.x).
            w.lat = (p[0] - q[0]) * -u[1] + (p[2] - q[2]) * u[0];
            (w.walk, w.s) = (walk, s);
            let promenade = &network.walks[walk];
            if !promenade.closed {
                w.left = w.left.min(if w.dir > 0.0 { promenade.length - s } else { s });
            }
            true
        });
        self.revision = self.revision.wrapping_add(1);
    }

    /// Portes des bâtiments livrés, d'après la ville du moment.
    fn refresh_doors(&mut self, world: &World) {
        let signature = (world.traffic().generation(), world.buildings().live_count(), self.revision);
        if signature == self.signature {
            return;
        }
        self.signature = signature;
        self.doors.clear();
        self.homes.clear();
        self.others.clear();
        self.by_walk = vec![Vec::new(); self.network.walks.len()];
        self.residents = 0;
        let (mut homes, mut others) = (0u64, 0u64);
        for (_, b) in world.buildings().iter().filter(|(_, b)| b.complete) {
            let Some(lot) = world.lots().at(b.tile) else { continue };
            let home = b.kind == BuildingKind::Household;
            if home {
                self.residents += b.occupants;
            }
            let reach = lot.depth.to_f32() * 0.5;
            let (x, z) = (lot.center.x.to_f32() + lot.front.x.to_f32() * reach, lot.center.y.to_f32() + lot.front.y.to_f32() * reach);
            let Some((walk, s, _)) = self.network.nearest(x, z) else { continue };
            let door = self.doors.len();
            self.doors.push(Door { walk, s, home });
            self.by_walk[walk].push(door);
            if home {
                homes += u64::from(b.occupants);
                self.homes.push((homes, door));
            } else {
                // Un commerce attire plus de monde qu'une usine.
                others += u64::from(b.capacity) * if b.kind == BuildingKind::Shop { 4 } else { 1 };
                self.others.push((others, door));
            }
        }
    }

    /// Piétons visés à cette heure (`rain` : part qui sort quand même).
    #[must_use]
    pub fn target(&self, hour: f32, rain: f32) -> usize {
        if self.doors.is_empty() {
            return 0;
        }
        ((self.residents as f32 * OUTSIDE_PERMILLE / 1000.0 * activity(hour) * rain) as usize).min(self.limit)
    }

    /// Avance de `dt` secondes de jeu.
    pub fn step(&mut self, world: &World, hour: f32, dt: f32) {
        self.refresh_doors(world);
        let rain = if world.climate().is_some_and(|c| c.precipitation_mm() > 0) { 0.6 } else { 1.0 };
        let target = self.target(hour, rain);
        if !self.populated && target > 0 {
            self.populated = true;
            for _ in 0..target {
                self.spawn(hour, true);
            }
        }
        if dt <= 0.0 {
            return;
        }
        if self.walkers.len() < target {
            self.credit = (self.credit + dt * ((target - self.walkers.len()) as f32 * 0.12).max(0.5)).min(8.0);
            while self.credit >= 1.0 {
                self.credit -= 1.0;
                self.spawn(hour, false);
            }
        }
        let steps = (dt / MAX_STEP_S).ceil().clamp(1.0, 8.0);
        let h = (dt / steps).min(MAX_STEP_S);
        for _ in 0..steps as u32 {
            self.advance(h);
        }
    }

    fn pick(list: &[(u64, usize)], roll: u64) -> Option<usize> {
        let total = list.last()?.0;
        if total == 0 {
            return None;
        }
        let roll = roll % total;
        list.get(list.partition_point(|(c, _)| *c <= roll)).map(|(_, d)| *d)
    }

    /// Quelqu'un sort d'un bâtiment (ou est déjà en chemin : `anywhere`).
    fn spawn(&mut self, hour: f32, anywhere: bool) {
        // Matin : on sort surtout de chez soi ; soir : on y rentre.
        let from_home = self.unit() < if hour < 11.0 { 0.85 } else if hour < 15.0 { 0.5 } else { 0.35 };
        let roll = self.random();
        let (first, second) = if from_home { (&self.homes, &self.others) } else { (&self.others, &self.homes) };
        let Some(door) = Self::pick(first, roll).or_else(|| Self::pick(second, roll)) else { return };
        let Door { walk, s: start, home } = self.doors[door];
        let promenade = &self.network.walks[walk];
        let (length, closed) = (promenade.length, promenade.closed);
        // Destination : une autre porte du même îlot, de l'autre sorte de
        // préférence ; sinon une simple promenade.
        let mut goal: Option<(f32, f32)> = None;
        for attempt in 0..8 {
            let count = self.by_walk[walk].len() as u64;
            let roll = (self.random() % count.max(1)) as usize;
            let other = self.by_walk[walk][roll];
            let Door { s, home: h, .. } = self.doors[other];
            let promenade = &self.network.walks[walk];
            let (ahead, back) = if closed { (promenade.ahead(start, s, 1.0), promenade.ahead(start, s, -1.0)) } else { (s - start, start - s) };
            let (dir, left) = if !closed { if ahead > 0.0 { (1.0, ahead) } else { (-1.0, back) } } else if ahead < back { (1.0, ahead) } else { (-1.0, back) };
            if (TRIP_M[0]..TRIP_M[1]).contains(&left) && (h != home || attempt >= 4) {
                goal = Some((dir, left));
                break;
            }
        }
        let (dir, left) = match goal {
            Some(g) => g,
            None => {
                let dir = if self.random() % 2 == 0 { 1.0 } else { -1.0 };
                let room = if closed { length } else if dir > 0.0 { length - start } else { start };
                if room < 25.0 {
                    return;
                }
                (dir, room.min(60.0 + self.unit() * 140.0))
            }
        };
        // Qui : ni enfants ni adolescents seuls la nuit.
        let late = !(6.5..21.5).contains(&hour);
        let weight = |p: &(&str, f32, f32, u32, Age)| if late && matches!(p.4, Age::Child | Age::Teen) { 0 } else { p.3 };
        let total: u32 = PEOPLE.iter().map(weight).sum();
        let mut roll = (self.random() % u64::from(total)) as u32;
        let mut model = 0;
        for (i, p) in PEOPLE.iter().enumerate() {
            let w = weight(p);
            if roll < w {
                model = i;
                break;
            }
            roll -= w;
        }
        let jog = self.unit() < if model == SPORTY { 0.6 } else if matches!(PEOPLE[model].4, Age::Adult | Age::Teen) { 0.02 } else { 0.0 };
        let pace = 0.9 + 0.2 * self.unit();
        let cruise = if jog { PEOPLE[model].2 } else { PEOPLE[model].1 } * pace;
        let gone = if anywhere { left * self.unit() * 0.9 } else { 0.0 };
        let left = left - gone;
        let promenade = &self.network.walks[walk];
        let s = promenade.wrap(start + dir * gone);
        let band = promenade.band(s);
        let outer = promenade.outer;
        let (_, t) = promenade.at(s, 0.0);
        let habit = 0.3 + 0.5 * self.unit();
        let lat = if anywhere { dir * habit * band } else { outer * band };
        if self.walkers.iter().any(|w| w.walk == walk && (w.s - s).abs() < 1.0 && (w.lat - lat).abs() < BODY_M) {
            return;
        }
        let (a, b) = (self.random(), self.random());
        // Les cheveux blancs des seniors restent blancs.
        let hair = if PEOPLE[model].4 == Age::Senior { 0 } else { (b % HAIR_TINTS.len() as u64) as u32 };
        let pause = (!jog && left > 30.0 && self.unit() < 0.15).then(|| (left * (0.3 + 0.5 * self.unit()), 6.0 + 14.0 * self.unit(), self.unit() < 0.5));
        let phase = self.unit();
        self.walkers.push(Walker {
            model,
            top: (a % TOP_TINTS.len() as u64) as u32,
            hair,
            walk,
            s,
            dir,
            lat,
            habit,
            cruise,
            speed: if anywhere { cruise } else { 0.0 },
            motion: if jog { Motion::Run } else { Motion::Walk },
            left,
            pause,
            still: 0.0,
            phase,
            heading: (t[0] * dir).atan2(t[1] * dir),
            scale: if anywhere { 1.0 } else { 0.0 },
            leaving: false,
        });
    }

    /// Un pas de marche.
    fn advance(&mut self, dt: f32) {
        let models = &people().models;
        // Voisins : les marcheurs de chaque promenade, par abscisse.
        let mut rows: HashMap<usize, Vec<(f32, usize)>> = HashMap::new();
        for (i, w) in self.walkers.iter().enumerate() {
            rows.entry(w.walk).or_default().push((w.s, i));
        }
        for row in rows.values_mut() {
            row.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        // (vitesse visée, écart visé, poussée latérale)
        let mut plans = Vec::with_capacity(self.walkers.len());
        for (i, w) in self.walkers.iter().enumerate() {
            let walk = &self.network.walks[w.walk];
            let band = walk.band(w.s);
            let mut speed = if w.still > 0.0 || w.leaving { 0.0 } else { w.cruise };
            let mut side = if w.still > 0.0 || (w.left < 4.0 && w.motion == Motion::Walk) { walk.outer * band } else { w.dir * w.habit * band };
            let mut push = 0.0f32;
            let mut around: Vec<(f32, &Walker)> = Vec::new();
            let row = &rows[&w.walk];
            let here = row.partition_point(|(s, _)| *s < w.s);
            // De part et d'autre dans l'ordre des abscisses (boucle comprise).
            for (step, reach) in [(1i64, LOOK_M), (-1, LOOK_M)] {
                let mut k = here as i64 + if step > 0 { 0 } else { -1 };
                for _ in 0..row.len().min(24) {
                    let n = row.len() as i64;
                    if !walk.closed && !(0..n).contains(&k) {
                        break;
                    }
                    let (s, j) = row[k.rem_euclid(n) as usize];
                    k += step;
                    let gap = walk.ahead(w.s, s, step as f32);
                    if gap > reach {
                        break;
                    }
                    if j != i {
                        around.push((gap * step as f32 * w.dir, &self.walkers[j]));
                    }
                }
            }
            for &(gap, o) in &around {
                let dl = w.lat - o.lat;
                // Contact : on s'écarte.
                if gap.abs() < BODY_M && dl.abs() < BODY_M {
                    push += if dl > 0.0 || (dl == 0.0 && i % 2 == 0) { 1.0 } else { -1.0 };
                }
            }
            if speed > 0.0 {
                // Le plus proche devant, qui gêne.
                around.sort_by(|a, b| a.0.total_cmp(&b.0));
                let blocker = around.iter().find(|(gap, o)| *gap > 0.05 && (w.lat - o.lat).abs() < BODY_M && {
                    let v = o.speed * o.dir * w.dir;
                    v < w.cruise - 0.05 || *gap < 0.8
                });
                if let Some(&(gap, o)) = blocker {
                    let v = o.speed * o.dir * w.dir;
                    if v < -0.05 {
                        // Face à face : chacun se serre à sa droite.
                        side = w.dir * band;
                        if gap < 0.9 {
                            speed *= 0.4;
                        }
                    } else {
                        // Plus lent ou arrêté : le doubler si la place est libre.
                        let free = |lat: f32| {
                            lat.abs() <= band
                                && around.iter().all(|(g, q)| {
                                    let oncoming = q.speed * q.dir * w.dir < -0.05;
                                    let near = if oncoming { *g > -0.3 && *g < LOOK_M } else { *g > -0.8 && *g < gap + 0.8 };
                                    !near || (q.lat - lat).abs() >= BODY_M * 0.95 || std::ptr::eq(*q, o)
                                })
                        };
                        let clear = BODY_M + 0.04;
                        let options = [o.lat - clear, o.lat + clear];
                        let best = options.into_iter().filter(|l| free(*l)).min_by(|a, b| (a - w.lat).abs().total_cmp(&(b - w.lat).abs()));
                        if let Some(lat) = best {
                            side = lat;
                        }
                        if gap < 1.6 {
                            speed = speed.min((v.max(0.0) + (gap - 0.75).max(0.0) * 1.2).max(0.0));
                        }
                    }
                }
                // Ne pas se rabattre sur quelqu'un.
                let blocked = around.iter().any(|(g, o)| g.abs() < 0.8 && (o.lat - w.lat) * (side - w.lat) > 0.0 && (o.lat - w.lat).abs() < BODY_M + 0.08);
                if blocked {
                    side = w.lat;
                }
            }
            plans.push((speed, side, push));
        }
        for (w, (speed, side, push)) in self.walkers.iter_mut().zip(plans) {
            let walk = &self.network.walks[w.walk];
            w.speed += (speed - w.speed).clamp(-2.0 * ACCEL * dt, ACCEL * dt);
            let before = w.lat;
            w.lat += (side - w.lat).clamp(-SIDE_SPEED * dt, SIDE_SPEED * dt) + push.clamp(-1.0, 1.0) * 0.5 * dt;
            // Dans un virage, l'écart change la longueur du chemin : la
            // vitesse vaut pour la ligne médiane, l'écart reste faible.
            let travel = (w.speed * dt).min(w.left.max(0.0));
            w.s = walk.wrap(w.s + w.dir * travel);
            let band = walk.band(w.s);
            w.lat = w.lat.clamp(-band, band);
            w.left -= travel;
            // --- arrêts
            if w.still > 0.0 {
                w.still -= dt;
                if w.still <= 0.0 {
                    w.motion = Motion::Walk;
                    w.phase = 0.0;
                }
            } else if let Some((at, seconds, phone)) = w.pause {
                if w.left <= at {
                    w.pause = None;
                    w.still = seconds;
                    w.motion = if phone { Motion::Phone } else { Motion::Idle };
                    w.phase = 0.0;
                }
            }
            // --- mouvement
            let clip = models[w.model].clip(w.motion);
            let person = &PEOPLE[w.model];
            let stride = match w.motion {
                Motion::Walk => Some(person.1 * clip.seconds),
                Motion::Run => Some(person.2 * clip.seconds),
                Motion::Idle | Motion::Phone => None,
            };
            w.phase = (w.phase + stride.map_or(dt / clip.seconds, |m| travel / m)).fract();
            // --- orientation
            let (_, t) = walk.at(w.s, w.lat);
            let normal = [-t[1], t[0]];
            let (dx, dz) = if w.still > 0.0 {
                // À l'arrêt : face à la rue.
                (-normal[0] * walk.outer, -normal[1] * walk.outer)
            } else {
                let drift = ((w.lat - before) / dt.max(1e-4)) / w.speed.max(0.6);
                (t[0] * w.dir + normal[0] * drift * 0.7, t[1] * w.dir + normal[1] * drift * 0.7)
            };
            let mut turn = dx.atan2(dz) - w.heading;
            turn = (turn + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
            w.heading += turn.clamp(-5.0 * dt, 5.0 * dt);
            // --- apparition, arrivée
            if w.left <= 0.05 {
                w.leaving = true;
            }
            w.scale = (w.scale + if w.leaving { -dt } else { dt } * 3.0).clamp(0.0, 1.0);
        }
        self.walkers.retain(|w| !(w.leaving && w.scale <= 0.0));
    }

    /// Pose d'un piéton.
    #[must_use]
    pub fn pose(&self, w: &Walker) -> WalkerPose {
        let (position, _) = self.network.walks[w.walk].at(w.s, w.lat);
        let clip = people().models[w.model].clip(w.motion);
        WalkerPose {
            position,
            direction: [w.heading.sin(), w.heading.cos()],
            scale: w.scale,
            row: clip.start as f32 + w.phase * clip.frames as f32,
        }
    }
}

/// Étiquette d'instance (`MeshTag`) lue par `shaders/person.wesl` : ligne
/// 11 bits, fraction 4 bits, modèle 4 bits, haut 4 bits, cheveux 3 bits.
#[must_use]
pub fn instance_tag(walker: &Walker, pose: &WalkerPose) -> u32 {
    let row = (pose.row.max(0.0) * 16.0) as u32 & 0x7FFF;
    (row >> 4) | (row & 15) << 11 | (walker.model as u32 & 15) << 15 | (walker.top & 15) << 19 | (walker.hair & 7) << 23
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demo() -> (World, WalkNetwork) {
        let mut world = crate::scene::demo_city();
        for _ in 0..crate::session::NEW_GAME_TICKS {
            world.tick();
        }
        let strips = crate::scene::roads(&world);
        let (_, _, walks) = crate::vehicles::LaneNetwork::with_mesh(&world, &strips);
        (world, walks)
    }

    fn walk_demo(seconds: f32, hour: f32, mut check: impl FnMut(&CrowdView, f32)) -> CrowdView {
        let (world, walks) = demo();
        let mut view = CrowdView::default();
        view.set_network(walks);
        let dt = 0.05;
        for _ in 0..(seconds / dt) as u32 {
            view.step(&world, hour, dt);
            check(&view, dt);
        }
        view
    }

    /// Position d'un sommet posé par une ligne de la texture d'os.
    fn skinned(all: &People, mesh: &PersonMesh, v: usize, row: usize) -> [f32; 3] {
        let p = mesh.positions[v];
        let mut out = [0.0; 3];
        let total: f32 = mesh.weights[v].iter().map(|w| w.fract()).sum();
        for packed in mesh.weights[v] {
            let bone = &all.bones[row * BONE_TEXELS + packed as usize * 3..][..3];
            for (o, m) in out.iter_mut().zip(bone) {
                *o += packed.fract() / total * (m[0] * p[0] + m[1] * p[1] + m[2] * p[2] + m[3]);
            }
        }
        out
    }

    #[test]
    fn models_load_within_budget() {
        let all = people();
        assert_eq!(all.models.len(), PERSON_NAMES.len());
        assert!(all.rows() <= 2048, "{} lignes : l'étiquette en code 2048", all.rows());
        for m in &all.models {
            let tris = m.lods.each_ref().map(|l| l.indices.len() / 3);
            assert!(tris[0] <= 3_300 && tris[1] <= 1_100 && tris[2] <= 350, "{} : {tris:?}", m.name);
            for l in &m.lods {
                assert_eq!(l.positions.len(), l.weights.len());
                assert!(l.weights.iter().flatten().all(|w| (*w as usize) < BONE_COUNT));
            }
        }
    }

    #[test]
    fn every_pose_stands_on_the_ground() {
        let all = people();
        for (m, person) in all.models.iter().zip(&PEOPLE) {
            for (motion, label) in MOTIONS {
                let clip = m.clip(motion);
                let mesh = &m.lods[1];
                for row in [0, clip.frames / 3, clip.frames / 2, clip.frames] {
                    let ys: Vec<f32> = (0..mesh.positions.len()).map(|v| skinned(all, mesh, v, (clip.start + row) as usize)[1]).collect();
                    let (low, high) = ys.iter().fold((f32::MAX, f32::MIN), |(a, b), y| (a.min(*y), b.max(*y)));
                    assert!((-0.06..0.16).contains(&low), "{} {label} {row} : pieds à {low}", m.name);
                    assert!((1.1..2.0).contains(&(high - low)), "{} {label} : taille {}", m.name, high - low);
                }
                // La boucle se referme.
                for v in (0..mesh.positions.len()).step_by(37) {
                    let a = skinned(all, mesh, v, clip.start as usize);
                    let b = skinned(all, mesh, v, (clip.start + clip.frames) as usize);
                    assert!(a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 0.01), "{} {label} : saut", m.name);
                }
            }
            assert!(person.1 < person.2);
        }
    }

    #[test]
    fn speeds_match_the_models() {
        let json = include_str!("../assets/people/personnages.json");
        for p in PEOPLE {
            let part = json.split(&format!("\"{}\"", p.0)).nth(1).expect("modèle absent");
            let speeds: Vec<f32> = part.split("\"vitesse_m_s\":").skip(1).take(2).filter_map(|t| t.split([',', '}', '\n']).next()?.trim().parse().ok()).collect();
            assert_eq!(speeds, [p.1, p.2], "{}", p.0);
        }
    }

    #[test]
    fn promenades_follow_the_sidewalks() {
        let (_, walks) = demo();
        let closed: f32 = walks.walks.iter().filter(|w| w.closed).map(|w| w.length).sum();
        assert!(walks.length_m() > 8_000.0, "{} m", walks.length_m());
        assert!(closed > walks.length_m() * 0.3, "{closed} m en boucle sur {}", walks.length_m());
        for w in &walks.walks {
            let mut s = 0.5;
            while s < w.length {
                let (a, _) = w.at(s - 0.5, 0.0);
                let (b, _) = w.at(s, 0.0);
                let d = ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
                assert!(d < 0.7 && (a[1] - b[1]).abs() < 0.4, "saut de {d} m, {} m de haut", (a[1] - b[1]).abs());
                s += 0.5;
            }
        }
    }

    #[test]
    fn walkers_stay_on_the_sidewalk_and_apart() {
        let (mut pairs, mut touching, mut moved) = (0usize, 0usize, 0.0f32);
        let view = walk_demo(40.0, 8.0, |view, dt| {
            let mut spots: HashMap<(i32, i32), Vec<[f32; 3]>> = HashMap::new();
            for w in view.walkers() {
                let walk = &view.network.walks[w.walk];
                assert!(w.lat.abs() <= walk.band(w.s) + 1e-3 && w.s.is_finite());
                moved += w.speed * dt;
                let p = view.pose(w).position;
                spots.entry(((p[0] / 4.0) as i32, (p[2] / 4.0) as i32)).or_default().push(p);
            }
            for list in spots.values() {
                for (i, a) in list.iter().enumerate() {
                    for b in &list[i + 1..] {
                        let d = ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
                        pairs += usize::from(d < 1.5);
                        touching += usize::from(d < 0.3);
                    }
                }
            }
        });
        assert!(view.walkers().len() > 100, "{} piétons", view.walkers().len());
        assert!(moved > 3_000.0, "{moved} m");
        assert!(pairs > 500 && touching * 100 < pairs * 6, "{touching} contacts sur {pairs}");
        eprintln!("{} piétons, {touching} contacts / {pairs} voisinages", view.walkers().len());
    }

    #[test]
    fn rebuilt_sidewalks_keep_walkers_in_place() {
        let mut view = walk_demo(5.0, 8.0, |_, _| {});
        let before: Vec<[f32; 3]> = view.walkers().iter().map(|w| view.pose(w).position).collect();
        let network = view.network.clone();
        view.set_network(network);
        assert!(view.walkers().len() * 10 >= before.len() * 9, "{} / {}", view.walkers().len(), before.len());
    }

    #[test]
    fn crowd_follows_the_hour_and_the_rain() {
        let view = walk_demo(1.0, 8.0, |_, _| {});
        assert!(view.target(8.0, 1.0) > view.target(3.0, 1.0));
        assert!(view.target(8.0, 0.6) < view.target(8.0, 1.0) || view.target(8.0, 1.0) == view.limit);
    }

    #[test]
    fn tag_packs_every_field() {
        let mut view = walk_demo(0.1, 8.0, |_, _| {});
        let w = &mut view.walkers[0];
        (w.model, w.top, w.hair) = (13, 9, 5);
        let pose = WalkerPose { position: [0.0; 3], direction: [0.0, 1.0], scale: 1.0, row: 1234.5 };
        let tag = instance_tag(w, &pose);
        assert_eq!(tag & 0x7FF, 1234);
        assert_eq!(tag >> 11 & 15, 8);
        assert_eq!(tag >> 15 & 15, 13);
        assert_eq!(tag >> 19 & 15, 9);
        assert_eq!(tag >> 23 & 7, 5);
    }
}

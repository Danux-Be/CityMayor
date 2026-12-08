//! Piétons : des habitants animés sur les trottoirs.
//!
//! Présentation seule : rien ici ne revient dans la simulation. La foule est
//! un échantillon des habitants, dosé par l'heure et la pluie.
//!
//! - **Promenades** ([`WalkNetwork`]) : les trottoirs dessinés par `roads`,
//!   mis bout à bout d'un coin à l'autre (un îlot est une boucle), reliés
//!   par les passages piétons dessinés aux carrefours ([`Crossing`]).
//! - **Trajets** : de porte à porte, au plus court par les trottoirs et les
//!   passages.
//! - **Traversées** : au bord du passage, on attend qu'aucune voiture ne soit
//!   dessus ni trop près pour s'arrêter ; une fois engagé, les voitures dont
//!   la voie croise le chemin s'arrêtent (`vehicles`, par [`CrossingTraffic`]).
//! - **Marche** ([`CrowdView`]) : chacun tient sa droite, double les plus
//!   lents s'il y a la place, se serre quand on le croise. On s'arrête
//!   parfois : téléphone, vitrine, banc ; on va aussi au parc.
//! - **Saisons** : l'hiver, la plupart portent un manteau (une coque tirée
//!   du corps au chargement, montrée par le shader).
//! - **Pose** : les mouvements des modèles sont échantillonnés en matrices
//!   d'os ([`People::bones`], une ligne de texture par image) ; l'étiquette
//!   d'instance dit au shader quelle ligne lire. La phase de marche suit la
//!   distance parcourue : les pieds ne glissent pas.

use std::collections::HashMap;
use std::sync::OnceLock;

use sim_core::{BuildingKind, ServiceGroup, ServiceKind, World};

use crate::roads::{
    BenchSpot, CROSSING_GAP_M, CROSSING_WIDTH_M, CURB_M, Control, Path, Profile, RoadNetworkMesh, WalkEnd, sidewalk_span, walk_center, walk_half_band,
};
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
    Sit,
}

const MOTIONS: [(Motion, &str); 5] =
    [(Motion::Walk, "marche"), (Motion::Run, "course"), (Motion::Idle, "attente"), (Motion::Phone, "telephone"), (Motion::Sit, "assis")];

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
    [1.0, 0.0119],    // homme_veste
    [0.3822, 0.0602], // homme_decontracte
    [1.0, 0.0102],    // homme_costume
    [1.0, 0.0107],    // ouvrier
    [0.4688, 0.0265], // femme_casual
    [0.2369, 0.0612], // femme_ville
    [1.0, 0.0033],    // femme_tailleur
    [0.0889, 0.0537], // femme_sport
    [0.3612, 0.0286], // adolescent
    [0.0796, 0.0123], // adolescente
    [0.1799, 0.0031], // garcon
    [0.2034, 0.0292], // fille
    [1.0, 0.2452],    // senior_homme
    [1.0, 0.3349],    // senior_femme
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

        for lod in &mut lods {
            add_coat(lod);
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

/// Décalage des coordonnées de texture qui marque la coque du manteau.
pub const COAT_UV: f32 = 8.0;
/// Os habillés par le manteau : bassin, dos, clavicules, bras, cuisses.
const COAT_BONES: [usize; 12] = [1, 2, 3, 4, 5, 6, 7, 9, 10, 11, 15, 19];
/// Bas du manteau (part de la taille) et épaisseur (m).
const COAT_HEM: f32 = 0.44;
const COAT_THICKNESS_M: f32 = 0.022;

/// Couleurs des manteaux ; l'indice 0 veut dire « sans manteau ».
pub const COAT_TINTS: [[f32; 3]; 8] =
    [[0.0; 3], [0.10, 0.13, 0.22], [0.06, 0.06, 0.07], [0.22, 0.23, 0.25], [0.55, 0.40, 0.24], [0.36, 0.08, 0.11], [0.25, 0.28, 0.17], [0.62, 0.12, 0.10]];

/// Ajoute au maillage une coque gonflée du haut du corps (os de
/// `COAT_BONES`, au-dessus de l'ourlet), marquée par `COAT_UV` : le shader
/// la montre l'hiver et l'efface sinon.
fn add_coat(mesh: &mut PersonMesh) {
    let tall = mesh.positions.iter().map(|p| p[1]).fold(0.0f32, f32::max);
    let hem = tall * COAT_HEM;
    let covered: Vec<bool> = mesh
        .positions
        .iter()
        .zip(&mesh.weights)
        .map(|(p, w)| {
            let main = w.iter().max_by(|a, b| a.fract().total_cmp(&b.fract())).map_or(0, |b| *b as usize);
            p[1] >= hem && COAT_BONES.contains(&main)
        })
        .collect();
    let mut copy: HashMap<u32, u32> = HashMap::new();
    let mut extra = Vec::new();
    for t in mesh.indices.chunks_exact(3) {
        if t.iter().all(|&i| covered[i as usize]) {
            for &i in t {
                let next = mesh.positions.len() as u32 + copy.len() as u32;
                extra.push(*copy.entry(i).or_insert(next));
            }
        }
    }
    let mut order: Vec<(u32, u32)> = copy.into_iter().collect();
    order.sort_by_key(|(_, new)| *new);
    for (old, _) in order {
        let (p, n, uv, w) = (mesh.positions[old as usize], mesh.normals[old as usize], mesh.uvs[old as usize], mesh.weights[old as usize]);
        mesh.positions.push([p[0] + n[0] * COAT_THICKNESS_M, p[1] + n[1] * COAT_THICKNESS_M, p[2] + n[2] * COAT_THICKNESS_M]);
        mesh.normals.push(n);
        mesh.uvs.push([uv[0] + COAT_UV, uv[1]]);
        mesh.weights.push(w);
    }
    mesh.indices.extend(extra);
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
        "homme_chemise",
        "homme_sweat",
        "homme_veste",
        "homme_decontracte",
        "homme_costume",
        "ouvrier",
        "femme_casual",
        "femme_ville",
        "femme_tailleur",
        "femme_sport",
        "adolescent",
        "adolescente",
        "garcon",
        "fille",
        "senior_homme",
        "senior_femme",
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

/// Un passage piéton : deux bouts de trottoir de part et d'autre d'une
/// chaussée.
#[derive(Clone, Debug)]
pub struct Crossing {
    /// Ruban (fusionné : même ordre que `LaneNetwork`) et abscisses du
    /// passage le long de ce ruban.
    pub strip: u32,
    pub s: [f32; 2],
    /// Axe de la chaussée au milieu du passage, normale du ruban, demi-largeur.
    center: [f32; 3],
    normal: [f32; 2],
    half: f32,
    /// Promenade et abscisse de chaque bout : côté −normale, puis +normale.
    ends: [(usize, f32); 2],
    /// Bras à feux : groupe et graine du cycle (`roads::light`).
    pub signal: Option<(u8, f32)>,
}

impl Crossing {
    /// Écart en travers d'un point (le long de la normale du ruban).
    fn across(&self, p: [f32; 3]) -> f32 {
        (p[0] - self.center[0]) * self.normal[0] + (p[2] - self.center[2]) * self.normal[1]
    }

    /// Bord de chaussée du côté `side` (0 : −normale), décalé de `along`
    /// dans la largeur du passage.
    fn edge(&self, side: usize, along: f32) -> [f32; 3] {
        let (n, t) = (self.normal, [self.normal[1], -self.normal[0]]);
        let o = if side == 0 { -self.half } else { self.half };
        [self.center[0] + n[0] * o + t[0] * along, self.center[1], self.center[2] + n[1] * o + t[1] * along]
    }
}

/// Ce que se disent la foule et la circulation, pour un passage.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CrossingTraffic {
    pub strip: u32,
    pub s: [f32; 2],
    /// Piétons engagés : position en travers (décalage le long de la
    /// normale du ruban, comme la position latérale des voitures), sens
    /// (±1) et allure (m/s).
    pub busy: Vec<[f32; 3]>,
    /// Quelqu'un attend au bord depuis un moment : les voitures qui le
    /// peuvent s'arrêtent.
    pub waiting: bool,
    /// Une voiture est dessus, ou trop près pour s'arrêter : on attend.
    pub danger: bool,
    /// Feux du bras traversé (groupe, graine), s'il en a.
    pub signal: Option<(u8, f32)>,
    /// Feux : secondes de « vert piéton » restantes (rempli par la
    /// circulation, qui tient l'horloge).
    pub walk_s: f32,
}

/// Une étape d'un trajet à pied.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hop {
    /// Le long d'une promenade, dans un sens, sur une longueur.
    Walk { walk: usize, dir: f32, length: f32 },
    /// Traversée d'un passage, depuis le bout `from`.
    Cross { id: usize, from: usize },
}

/// Attente au bord d'un passage avant que les voitures s'arrêtent pour
/// laisser passer (s) ; avant, on profite des trous.
const PATIENCE_S: f32 = 5.0;

/// Attente au bord d'un passage avant de renoncer (s).
const GIVE_UP_S: f32 = 60.0;

/// Détour accepté pour une traversée (attente comprise, m).
const CROSSING_COST_M: f32 = 12.0;

/// Trottoirs de toute la ville.
#[derive(Clone, Debug, Default)]
pub struct WalkNetwork {
    walks: Vec<Promenade>,
    index: HashMap<(i32, i32), Vec<(u32, f32)>>,
    crossings: Vec<Crossing>,
    /// Bouts de passage de chaque promenade : (abscisse, bout = 2 × passage + côté).
    ends_by_walk: Vec<Vec<(f32, usize)>>,
    benches: Vec<Bench>,
}

/// Un banc au bord d'une promenade, à deux places.
#[derive(Clone, Debug)]
struct Bench {
    walk: usize,
    /// Écart du banc à la ligne médiane (hors de la bande marchable).
    lat: f32,
    /// Place de chacun (au sol) et son abscisse sur la promenade.
    seats: [[f32; 3]; 2],
    seat_s: [f32; 2],
    facing: [f32; 2],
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
                let points =
                    path.stations(s0, s1).into_iter().map(|(p, n, _)| ([p[0] + n[0] * offset * side, p[1] + CURB_M, p[2] + n[1] * offset * side], band));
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
        network.link_crossings(roads);
        network.link_benches(&roads.benches);
        network
    }

    /// Bancs dessinés (`roads::bench`) au bord d'une promenade.
    fn link_benches(&mut self, spots: &[BenchSpot]) {
        for spot in spots {
            let c = spot.center;
            let Some((walk, s, gap)) = self.nearest(c[0], c[2]) else { continue };
            if gap > 3.0 {
                continue;
            }
            let (q, u) = self.walks[walk].at(s, 0.0);
            let lat = (c[0] - q[0]) * -u[1] + (c[2] - q[2]) * u[0];
            let along = [spot.facing[1], -spot.facing[0]];
            // Assis un peu en avant du milieu du siège.
            let seat = |a: f32| [c[0] + along[0] * a + spot.facing[0] * 0.05, c[1], c[2] + along[1] * a + spot.facing[1] * 0.05];
            let seats = [seat(-0.45), seat(0.45)];
            let promenade = &self.walks[walk];
            let seat_s = seats.map(|p| promenade.wrap(s + ((p[0] - c[0]) * u[0] + (p[2] - c[2]) * u[1])));
            self.benches.push(Bench { walk, lat, seats, seat_s, facing: spot.facing });
        }
    }

    /// Nombre de bancs reliés aux promenades.
    #[must_use]
    pub fn bench_count(&self) -> usize {
        self.benches.len()
    }

    /// Passages dessinés (`roads`, `EndCap::crossing`) dont les deux bouts
    /// touchent une promenade.
    fn link_crossings(&mut self, roads: &RoadNetworkMesh) {
        for (i, (strip, caps)) in roads.strips.iter().zip(&roads.caps).enumerate() {
            let profile = Profile::of(strip.spec);
            if profile.sidewalk <= 0.0 || strip.progress < 1.0 || strip.points.len() < 2 {
                continue;
            }
            let path = Path::capped(&strip.points, caps);
            let total = path.length();
            // Mêmes abscisses que le marquage (`roads::road`).
            let cores = [caps[0].core.min(total * 0.5), (total - caps[1].core).max(total * 0.5)];
            for (k, cap) in caps.iter().enumerate() {
                if !cap.crossing {
                    continue;
                }
                let dir = if k == 0 { 1.0 } else { -1.0 };
                let (a, b) = (cores[k] + dir * CROSSING_GAP_M, cores[k] + dir * (CROSSING_GAP_M + CROSSING_WIDTH_M));
                let (center, normal) = path.at((a + b) * 0.5);
                let half = profile.half_width();
                let reach = half + walk_center(profile.sidewalk);
                let end = |side: f32| {
                    let q = [center[0] + normal[0] * reach * side, center[2] + normal[1] * reach * side];
                    self.nearest(q[0], q[1]).filter(|e| e.2 < 3.0).map(|e| (e.0, e.1))
                };
                if let (Some(e0), Some(e1)) = (end(-1.0), end(1.0)) {
                    let signal = (cap.control == Control::Lights).then_some(cap.light);
                    self.crossings.push(Crossing { strip: i as u32, s: [a.min(b), a.max(b)], center, normal, half, ends: [e0, e1], signal });
                }
            }
        }
        self.ends_by_walk = vec![Vec::new(); self.walks.len()];
        for (c, crossing) in self.crossings.iter().enumerate() {
            for (side, (walk, s)) in crossing.ends.iter().enumerate() {
                self.ends_by_walk[*walk].push((*s, 2 * c + side));
            }
        }
        for list in &mut self.ends_by_walk {
            list.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
    }

    /// Passages piétons.
    #[must_use]
    pub fn crossings(&self) -> &[Crossing] {
        &self.crossings
    }

    /// Sens et longueur du plus court chemin de `a` à `b` sur une promenade.
    fn along(&self, walk: usize, a: f32, b: f32) -> (f32, f32) {
        let w = &self.walks[walk];
        if w.closed {
            let (up, down) = (w.ahead(a, b, 1.0), w.ahead(a, b, -1.0));
            if up <= down { (1.0, up) } else { (-1.0, down) }
        } else if b >= a {
            (1.0, b - a)
        } else {
            (-1.0, a - b)
        }
    }

    /// Plus court trajet à pied de `from` à `to` (promenade, abscisse), au
    /// plus `max` mètres : étapes et longueur.
    fn route(&self, from: (usize, f32), to: (usize, f32), max: f32) -> Option<(Vec<Hop>, f32)> {
        let ends = 2 * self.crossings.len();
        let end_at = |e: usize| self.crossings[e / 2].ends[e % 2];
        let width = |e: usize| self.crossings[e / 2].half * 2.0 + CROSSING_COST_M;
        // Coût pour se tenir au bout `e`, et d'où l'on vient (`None` : départ).
        let mut best = vec![f32::INFINITY; ends];
        let mut came: Vec<Option<(usize, bool)>> = vec![None; ends];
        let mut done = vec![false; ends];
        let mut finish = (f32::INFINITY, None::<usize>);
        if from.0 == to.0 {
            finish.0 = self.along(from.0, from.1, to.1).1;
        }
        for &(s, e) in &self.ends_by_walk[from.0] {
            best[e] = self.along(from.0, from.1, s).1;
        }
        // Quelques centaines de bouts : une recherche linéaire suffit.
        while let Some(u) = (0..ends).filter(|e| !done[*e] && best[*e] < finish.0.min(max)).min_by(|a, b| best[*a].total_cmp(&best[*b])) {
            done[u] = true;
            let (walk, s) = end_at(u);
            if walk == to.0 {
                let total = best[u] + self.along(walk, s, to.1).1;
                if total < finish.0 {
                    finish = (total, Some(u));
                }
            }
            // Traverser.
            let v = u ^ 1;
            let crossed = best[u] + width(u);
            if crossed < best[v] {
                best[v] = crossed;
                came[v] = Some((u, true));
            }
            // Longer le trottoir vers un autre passage (seulement après une
            // traversée : sinon le départ l'a déjà fait).
            if came[u].is_some_and(|c| c.1) {
                for &(t, w) in &self.ends_by_walk[walk] {
                    let d = best[u] + self.along(walk, s, t).1;
                    if w != u && d < best[w] {
                        best[w] = d;
                        came[w] = Some((u, false));
                    }
                }
            }
        }
        if finish.0 > max {
            return None;
        }
        // Remonte la chaîne des bouts.
        let mut chain = Vec::new();
        let mut at = finish.1;
        while let Some(e) = at {
            chain.push(e);
            at = came[e].map(|c| c.0);
        }
        chain.reverse();
        let mut hops = Vec::new();
        let mut here = from;
        for (k, &e) in chain.iter().enumerate() {
            let (walk, s) = end_at(e);
            if walk == here.0 && !(k > 0 && came[e].is_some_and(|c| c.1)) {
                let (dir, length) = self.along(walk, here.1, s);
                hops.push(Hop::Walk { walk, dir, length });
                here = (walk, s);
            }
            if chain.get(k + 1) == Some(&(e ^ 1)) {
                hops.push(Hop::Cross { id: e / 2, from: e % 2 });
                here = end_at(e ^ 1);
            }
        }
        let (dir, length) = self.along(to.0, here.1, to.1);
        hops.push(Hop::Walk { walk: to.0, dir, length });
        hops.retain(|h| !matches!(h, Hop::Walk { length, .. } if *length < 1e-3));
        Some((hops, finish.0))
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
    shop: bool,
    /// Entrée d'une école : niveau enseigné (0 primaire, 1 secondaire).
    school: Option<u8>,
}

/// Ce que l'on fait en s'arrêtant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StopKind {
    Idle,
    Phone,
    /// Devant une vitrine, face à la façade.
    Window,
    /// Assis sur un banc : banc, place.
    Bench(usize, usize),
}

/// Arrêt prévu : chemin restant à ce moment, durée.
#[derive(Clone, Copy, Debug)]
struct Stop {
    at: f32,
    seconds: f32,
    kind: StopKind,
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
    /// Arrêt prévu, et celui en cours.
    stop: Option<Stop>,
    doing: Option<StopKind>,
    /// Durée d'arrêt restante.
    still: f32,
    /// Manteau (indice de `COAT_TINTS`, 0 : sans).
    coat: u32,
    /// Avancement du mouvement courant (0..1).
    phase: f32,
    heading: f32,
    scale: f32,
    leaving: bool,
    /// Étapes suivantes, la prochaine à la fin.
    plan: Vec<Hop>,
    /// Sur un passage (ou au bord, à attendre).
    cross: Option<OnCrossing>,
}

impl Walker {
    /// Place de banc retenue ou occupée.
    fn seat(&self) -> Option<(usize, usize)> {
        match self.doing.or(self.stop.map(|s| s.kind)) {
            Some(StopKind::Bench(b, p)) => Some((b, p)),
            _ => None,
        }
    }

    /// Assis, ou en route vers un banc tout proche : le banc.
    fn near_bench(&self) -> Option<(usize, usize)> {
        match (self.doing, self.stop) {
            (Some(StopKind::Bench(b, p)), _) => Some((b, p)),
            (None, Some(Stop { at, kind: StopKind::Bench(b, p), .. })) if self.left - at < 5.0 => Some((b, p)),
            _ => None,
        }
    }
}

impl CrossingTraffic {
    /// Une voiture centrée en `lat` en travers, qui aurait dégagé le passage
    /// dans `clear_s` secondes, doit-elle s'arrêter ? Oui si un piéton est
    /// sur sa voie, ou l'atteindrait avant qu'elle soit passée (avec marge).
    #[must_use]
    pub fn blocks(&self, lat: f32, clear_s: f32) -> bool {
        const HALF_M: f32 = 2.4;
        self.busy.iter().any(|&[o, dir, speed]| {
            let ahead = dir * (lat - o);
            if ahead < -HALF_M {
                return false; // déjà passé
            }
            let reach = (ahead - HALF_M).max(0.0) / speed.max(0.5);
            reach < clear_s + 1.5
        })
    }
}

/// Une traversée en cours.
#[derive(Clone, Debug)]
struct OnCrossing {
    id: usize,
    /// Bout de départ (0 : côté −normale).
    from: usize,
    /// Trottoir de départ, bords de chaussée, trottoir d'arrivée.
    points: [[f32; 3]; 4],
    /// Chemin fait le long des points, et longueur totale.
    t: f32,
    length: f32,
    waiting: bool,
    /// Temps passé à attendre (s).
    waited: f32,
}

impl OnCrossing {
    /// Point à `t` mètres du départ, et direction de marche.
    fn at(&self, t: f32) -> ([f32; 3], [f32; 2]) {
        let mut left = t.clamp(0.0, self.length);
        for k in 0..3 {
            let (a, b) = (self.points[k], self.points[k + 1]);
            let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let l = (d[0] * d[0] + d[2] * d[2]).sqrt();
            if left <= l || k == 2 {
                let f = if l > 1e-4 { (left / l).min(1.0) } else { 1.0 };
                let dir = if l > 1e-4 { [d[0] / l, d[2] / l] } else { self.across() };
                return ([a[0] + d[0] * f, a[1] + d[1] * f, a[2] + d[2] * f], dir);
            }
            left -= l;
        }
        (self.points[3], self.across())
    }

    /// Direction d'un bord de chaussée à l'autre.
    fn across(&self) -> [f32; 2] {
        let (a, b) = (self.points[1], self.points[2]);
        let l = ((b[0] - a[0]).powi(2) + (b[2] - a[2]).powi(2)).sqrt().max(1e-3);
        [(b[0] - a[0]) / l, (b[2] - a[2]) / l]
    }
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
/// Part des habitants dehors à l'heure de pointe (‰), quand la simulation
/// ne compte pas la marche (parties aux règles 1 ou 2).
const OUTSIDE_PERMILLE: f32 = 60.0;
/// Sinon : part visible des actifs qui vont à pied (comme les voitures,
/// `vehicles::VISIBLE_PERMILLE`), plus des promeneurs (‰ des habitants).
const WALKERS_SHOWN_PERMILLE: f32 = 260.0;
const STROLLING_PERMILLE: f32 = 20.0;
/// Trajets à pied (m).
const TRIP_M: [f32; 2] = [35.0, 600.0];
/// Part des sorties de jour qui vont au parc ou en reviennent.
const LEISURE_SHARE: f32 = 0.25;
/// Part des sorties qui vont à l'école ou en reviennent, aux heures de
/// classe.
const SCHOOL_SHARE: f32 = 0.45;

/// Listes de portes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Places {
    Homes,
    Others,
    Parks,
    Schools,
}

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
    /// Entrées des parcs (loisirs), pondérées par la surface.
    parks: Vec<(u64, usize)>,
    /// Entrées des écoles (primaire, secondaire), pondérées par les élèves.
    schools: Vec<(u64, usize)>,
    residents: u32,
    /// Hiver (0..1, `SeasonLook::winter`) et pluie du moment.
    winter: f32,
    raining: bool,
    /// Actifs à pied selon la simulation, et si elle les compte (règles 3).
    on_foot: u64,
    counts_walking: bool,
    signature: (u32, u32, u32, usize, u32),
    revision: u32,
    seed: u64,
    credit: f32,
    populated: bool,
    /// Nombre maximal de piétons (préréglage graphique).
    pub limit: usize,
    /// État des passages, partagé avec la circulation.
    pub crossings: Vec<CrossingTraffic>,
    /// Traversées terminées (mesure).
    pub crossed: u64,
    /// Voyageurs aux arrêts de bus (règles 15), arrêts et apports en cours.
    riders: Vec<Rider>,
    rider_stops: Vec<RiderStop>,
    riders_tick: Option<sim_core::Tick>,
    /// Montés dans un bus (mesure).
    pub boarded: u64,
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
            parks: Vec::new(),
            schools: Vec::new(),
            residents: 0,
            winter: 0.0,
            raining: false,
            on_foot: 0,
            counts_walking: true,
            signature: (u32::MAX, 0, 0, 0, 0),
            revision: 0,
            seed: 0x5EED_F007,
            credit: 0.0,
            populated: false,
            limit: 800,
            crossings: Vec::new(),
            crossed: 0,
            riders: Vec::new(),
            rider_stops: Vec::new(),
            riders_tick: None,
            boarded: 0,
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
        self.crossings = network.crossings.iter().map(|c| CrossingTraffic { strip: c.strip, s: c.s, signal: c.signal, ..CrossingTraffic::default() }).collect();
        self.walkers.retain_mut(|w| {
            // Les passages ont changé : on finit le trottoir en cours.
            if w.cross.is_some() {
                return false;
            }
            w.plan.clear();
            // Les bancs ont changé : on se relève.
            if w.seat().is_some() {
                w.stop = None;
                if w.doing.is_some() {
                    (w.doing, w.still, w.motion, w.phase) = (None, 0.0, Motion::Walk, 0.0);
                }
            }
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
        // Élèves inscrits, arrondis à la centaine : les portes des écoles
        // suivent les inscriptions sans tout recalculer à chaque tournée.
        let pupils = world.education().map_or(0, |e| (e.enrolled_total[0] + e.enrolled_total[1]) / 100);
        let signature = (world.traffic().generation(), world.buildings().live_count(), self.revision, world.services().len(), pupils);
        if signature == self.signature {
            return;
        }
        self.signature = signature;
        self.doors.clear();
        self.homes.clear();
        self.others.clear();
        self.parks.clear();
        self.schools.clear();
        self.by_walk = vec![Vec::new(); self.network.walks.len()];
        self.residents = 0;
        self.on_foot = world.traffic().modes().0;
        self.counts_walking = world.rules() >= 3;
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
            self.doors.push(Door { walk, s, home, shop: b.kind == BuildingKind::Shop, school: None });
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
        // Parcs : une entrée au milieu de la façade sur rue.
        let mut parks = 0u64;
        for service in world.services() {
            if service.kind.group() != ServiceGroup::Parks || service.kind == ServiceKind::ParkMaintenance {
                continue;
            }
            let plot = &service.plot;
            let reach = plot.half_depth.to_f32();
            let (x, z) = (plot.center.x.to_f32() + plot.front.x.to_f32() * reach, plot.center.y.to_f32() + plot.front.y.to_f32() * reach);
            let Some((walk, s, gap)) = self.network.nearest(x, z) else { continue };
            if gap > 12.0 {
                continue;
            }
            let door = self.doors.len();
            self.doors.push(Door { walk, s, home: false, shop: false, school: None });
            self.by_walk[walk].push(door);
            let (w, d) = service.kind.cells();
            parks += (w * d).max(1) as u64;
            self.parks.push((parks, door));
        }
        // Écoles : une entrée au milieu de la façade, pondérée par les
        // élèves inscrits (primaire et secondaire : on y va à pied).
        let mut pupils = 0u64;
        if let Some(education) = world.education() {
            for (index, service) in world.services().iter().enumerate() {
                let Some(level) = service.kind.school_level().filter(|l| *l < 2) else { continue };
                let students = education.students(index);
                if students == 0 {
                    continue;
                }
                let plot = &service.plot;
                let reach = plot.half_depth.to_f32();
                let (x, z) = (plot.center.x.to_f32() + plot.front.x.to_f32() * reach, plot.center.y.to_f32() + plot.front.y.to_f32() * reach);
                let Some((walk, s, gap)) = self.network.nearest(x, z) else { continue };
                if gap > 12.0 {
                    continue;
                }
                let door = self.doors.len();
                self.doors.push(Door { walk, s, home: false, shop: false, school: Some(level as u8) });
                self.by_walk[walk].push(door);
                pupils += u64::from(students);
                self.schools.push((pupils, door));
            }
        }
    }

    /// Piétons visés à cette heure (`rain` : part qui sort quand même).
    #[must_use]
    pub fn target(&self, hour: f32, rain: f32) -> usize {
        if self.doors.is_empty() {
            return 0;
        }
        let peak = if self.counts_walking {
            self.on_foot as f32 * WALKERS_SHOWN_PERMILLE / 1000.0 + self.residents as f32 * STROLLING_PERMILLE / 1000.0
        } else {
            self.residents as f32 * OUTSIDE_PERMILLE / 1000.0
        };
        ((peak * activity(hour) * rain) as usize).min(self.limit)
    }

    /// Avance de `dt` secondes de jeu. Lit `crossings[..].danger` (rempli par
    /// la circulation) et y écrit les bandes occupées.
    pub fn step(&mut self, world: &World, hour: f32, dt: f32) {
        self.refresh_doors(world);
        self.raining = world.climate().is_some_and(|c| c.precipitation_mm() > 0);
        self.winter = crate::season::SeasonLook::forced().unwrap_or_else(|| crate::season::SeasonLook::of(world)).winter;
        let rain = if self.raining { 0.6 } else { 1.0 };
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
        self.publish_crossings();
    }

    /// Bandes occupées sur chaque passage : la place de chacun, étendue vers
    /// où il va.
    fn publish_crossings(&mut self) {
        for c in &mut self.crossings {
            c.busy.clear();
            c.waiting = false;
        }
        for w in &self.walkers {
            // Aux feux, on attend son vert : pas de courtoisie à demander.
            if let Some(state) = w
                .cross
                .as_ref()
                .filter(|c| c.waiting && c.waited > PATIENCE_S && !w.leaving)
                .and_then(|c| self.crossings.get_mut(c.id))
                .filter(|c| c.signal.is_none())
            {
                state.waiting = true;
            }
            let Some(on) = w.cross.as_ref().filter(|c| !c.waiting) else { continue };
            let (Some(state), Some(crossing)) = (self.crossings.get_mut(on.id), self.network.crossings.get(on.id)) else { continue };
            let (p, _) = on.at(on.t);
            let dir = if on.from == 0 { 1.0 } else { -1.0 };
            state.busy.push([crossing.across(p), dir, w.speed.max(w.cruise * 0.8)]);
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
        let from_home = self.unit()
            < if hour < 11.0 {
                0.85
            } else if hour < 15.0 {
                0.5
            } else {
                0.35
            };
        // Loisirs : du parc ou vers le parc, en journée, moins sous la pluie.
        let leisure = !self.parks.is_empty() && (9.0..20.5).contains(&hour) && self.unit() < if self.raining { 0.08 } else { LEISURE_SHARE };
        // Heures de classe : beaucoup d'élèves vont à l'école (le matin) ou
        // en reviennent (l'après-midi).
        let schooling = !self.schools.is_empty() && crate::vehicles::school_run(hour) && self.unit() < SCHOOL_SHARE;
        let (origin, target) = match (schooling, leisure, from_home) {
            (true, ..) if hour < 12.0 => (Places::Homes, Places::Schools),
            (true, ..) => (Places::Schools, Places::Homes),
            (false, true, true) => (Places::Homes, Places::Parks),
            (false, true, false) => (Places::Parks, Places::Homes),
            (false, false, true) => (Places::Homes, Places::Others),
            (false, false, false) => (Places::Others, Places::Homes),
        };
        let roll = self.random();
        let Some(door) = Self::pick(self.places(origin), roll).or_else(|| Self::pick(self.places(target), roll)) else { return };
        let Door { walk, s: start, home, school: from_school, .. } = self.doors[door];
        // Niveau de l'école du trajet, s'il en est un.
        let mut level = from_school;
        let target = if home == (origin == Places::Homes) { target } else { origin };
        let promenade = &self.network.walks[walk];
        let (length, closed) = (promenade.length, promenade.closed);
        // Destination : une porte de l'autre sorte, à pied, en traversant au
        // besoin ; sinon une porte du même îlot ; sinon une simple promenade.
        let mut plan: Vec<Hop> = Vec::new();
        let mut goal: Option<(f32, f32)> = None;
        let (here, _) = self.network.walks[walk].at(start, 0.0);
        for _ in 0..6 {
            let roll = self.random();
            let Some(other) = Self::pick(self.places(target), roll) else { break };
            let Door { walk: to, s: at, school: to_school, .. } = self.doors[other];
            let (there, _) = self.network.walks[to].at(at, 0.0);
            let crow = ((there[0] - here[0]).powi(2) + (there[2] - here[2]).powi(2)).sqrt();
            if !(TRIP_M[0]..TRIP_M[1] * 0.75).contains(&crow) {
                continue;
            }
            let Some((hops, length)) = self.network.route((walk, start), (to, at), TRIP_M[1]) else { continue };
            if length < TRIP_M[0] || hops.is_empty() {
                continue;
            }
            let Hop::Walk { dir, length, .. } = hops[0] else { continue };
            goal = Some((dir, length));
            plan = hops[1..].iter().rev().copied().collect();
            level = level.or(to_school);
            break;
        }
        for attempt in 0..8 {
            if goal.is_some() {
                break;
            }
            let count = self.by_walk[walk].len() as u64;
            let roll = (self.random() % count.max(1)) as usize;
            let other = self.by_walk[walk][roll];
            let Door { s, home: h, .. } = self.doors[other];
            let promenade = &self.network.walks[walk];
            let (ahead, back) = if closed { (promenade.ahead(start, s, 1.0), promenade.ahead(start, s, -1.0)) } else { (s - start, start - s) };
            let (dir, left) = if !closed {
                if ahead > 0.0 { (1.0, ahead) } else { (-1.0, back) }
            } else if ahead < back {
                (1.0, ahead)
            } else {
                (-1.0, back)
            };
            if (TRIP_M[0]..TRIP_M[1]).contains(&left) && (h != home || attempt >= 4) {
                goal = Some((dir, left));
                break;
            }
        }
        let (dir, left) = match goal {
            Some(g) => g,
            None => {
                let dir = if self.random() % 2 == 0 { 1.0 } else { -1.0 };
                let room = if closed {
                    length
                } else if dir > 0.0 {
                    length - start
                } else {
                    start
                };
                if room < 25.0 {
                    return;
                }
                (dir, room.min(60.0 + self.unit() * 140.0))
            }
        };
        // Qui : ni enfants ni adolescents seuls la nuit ; vers l'école ou en
        // revenant, des écoliers (quelques parents au primaire) ou des
        // lycéens.
        let late = !(6.5..21.5).contains(&hour);
        let weight = |p: &(&str, f32, f32, u32, Age)| match (level, p.4) {
            (Some(0), Age::Child) => 10,
            (Some(0), Age::Adult) => p.3 / 4,
            (Some(0), _) => 0,
            (Some(_), Age::Teen) => 10,
            (Some(_), _) => 0,
            (None, Age::Child | Age::Teen) if late => 0,
            (None, _) => p.3,
        };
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
        let fit = matches!(PEOPLE[model].4, Age::Adult | Age::Teen);
        let jog = self.unit()
            < if model == SPORTY {
                0.6
            } else if fit && leisure {
                0.2
            } else if fit {
                0.02
            } else {
                0.0
            };
        let pace = 0.9 + 0.2 * self.unit();
        let cruise = if jog { PEOPLE[model].2 } else { PEOPLE[model].1 } * pace;
        let gone = if anywhere { left * self.unit() * 0.9 } else { 0.0 };
        // Un trajet est court : la pause n'a lieu que sur la dernière étape.
        let last = plan.is_empty();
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
        let stop = if last && !jog && left > 30.0 { self.plan_stop(model, walk, s, dir, left, hour) } else { None };
        let coat = if !jog && self.unit() < self.winter * 0.9 { 1 + (self.random() % (COAT_TINTS.len() as u64 - 1)) as u32 } else { 0 };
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
            stop,
            doing: None,
            still: 0.0,
            coat,
            phase,
            heading: (t[0] * dir).atan2(t[1] * dir),
            scale: if anywhere { 1.0 } else { 0.0 },
            leaving: false,
            plan,
            cross: None,
        });
        // Déjà là au chargement : certains sont déjà assis.
        if let Some(Stop { at, seconds, kind: StopKind::Bench(b, p) }) = stop
            && anywhere
            && self.unit() < 0.6
        {
            let roll = self.unit();
            let bench = &self.network.benches[b];
            let (seat_s, bench_lat, facing) = (bench.seat_s[p], bench.lat, bench.facing);
            let Some(w) = self.walkers.last_mut() else { return };
            (w.s, w.lat, w.left, w.speed) = (seat_s, bench_lat, at, 0.0);
            (w.stop, w.doing, w.still, w.motion) = (None, Some(StopKind::Bench(b, p)), seconds * roll.max(0.1), Motion::Sit);
            w.heading = facing[0].atan2(facing[1]);
        }
    }

    fn places(&self, which: Places) -> &[(u64, usize)] {
        match which {
            Places::Homes => &self.homes,
            Places::Others => &self.others,
            Places::Parks => &self.parks,
            Places::Schools => &self.schools,
        }
    }

    /// Arrêt en chemin, sur la dernière étape (`left` mètres depuis `s`) :
    /// un banc libre, une vitrine, ou une pause sur place.
    fn plan_stop(&mut self, model: usize, walk: usize, s: f32, dir: f32, left: f32, hour: f32) -> Option<Stop> {
        let (roll_sit, roll_shop, roll_pause, roll_at, roll_long, roll_phone) = (self.unit(), self.unit(), self.unit(), self.unit(), self.unit(), self.unit());
        let promenade = &self.network.walks[walk];
        let ahead = |t: f32| promenade.ahead(s, t, dir);
        let age = PEOPLE[model].4;
        // Banc : pas les enfants (leurs pieds ne touchent pas le sol), ni la
        // nuit, ni sous la pluie ; moins l'hiver.
        let sit = match age {
            Age::Child => 0.0,
            Age::Senior => 0.6,
            Age::Teen | Age::Adult => 0.25,
        } * (1.0 - 0.75 * self.winter);
        if !self.raining && (8.0..21.0).contains(&hour) && roll_sit < sit {
            let taken: Vec<(usize, usize)> = self.walkers.iter().filter_map(Walker::seat).collect();
            let free = self
                .network
                .benches
                .iter()
                .enumerate()
                .filter(|(_, b)| b.walk == walk)
                .flat_map(|(i, b)| (0..2).map(move |p| (i, p, b.seat_s[p])))
                .filter(|(i, p, _)| !taken.contains(&(*i, *p)))
                .map(|(i, p, t)| (i, p, ahead(t)))
                .filter(|(_, _, d)| *d > 6.0 && *d < left - 3.0)
                .min_by(|a, b| a.2.total_cmp(&b.2));
            if let Some((bench, place, d)) = free {
                return Some(Stop { at: left - d, seconds: 25.0 + 75.0 * roll_long, kind: StopKind::Bench(bench, place) });
            }
        }
        // Vitrine : la première devant soi.
        if (9.0..20.0).contains(&hour) && roll_shop < 0.3 {
            let shop = self.by_walk[walk]
                .iter()
                .filter(|d| self.doors[**d].shop)
                .map(|d| ahead(self.doors[*d].s))
                .filter(|d| *d > 5.0 && *d < left - 3.0)
                .min_by(f32::total_cmp);
            if let Some(d) = shop {
                return Some(Stop { at: left - d, seconds: 4.0 + 8.0 * roll_long, kind: StopKind::Window });
            }
        }
        (roll_pause < 0.15).then_some(Stop {
            at: left * (0.3 + 0.5 * roll_at),
            seconds: 6.0 + 14.0 * roll_long,
            kind: if roll_phone < 0.5 { StopKind::Phone } else { StopKind::Idle },
        })
    }

    /// Un pas de marche.
    fn advance(&mut self, dt: f32) {
        let models = &people().models;
        // Voisins : les marcheurs de chaque promenade, par abscisse.
        let mut rows: HashMap<usize, Vec<(f32, usize)>> = HashMap::new();
        for (i, w) in self.walkers.iter().enumerate() {
            // Sur la chaussée, on n'est plus sur le trottoir.
            if w.cross.as_ref().is_none_or(|c| c.waiting) {
                rows.entry(w.walk).or_default().push((w.s, i));
            }
        }
        for row in rows.values_mut() {
            row.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        // (vitesse visée, écart visé, poussée latérale)
        let mut plans = Vec::with_capacity(self.walkers.len());
        for (i, w) in self.walkers.iter().enumerate() {
            if w.cross.is_some() {
                plans.push((0.0, w.lat, 0.0));
                continue;
            }
            let walk = &self.network.walks[w.walk];
            let band = walk.band(w.s);
            let mut speed = if w.still > 0.0 || w.leaving { 0.0 } else { w.cruise };
            let arriving = w.plan.is_empty() && w.left < 4.0 && w.motion == Motion::Walk;
            // Bientôt au bord d'un passage : côté chaussée.
            let kerb = !w.plan.is_empty() && w.left < 4.0;
            let bench = w.near_bench().and_then(|(b, _)| self.network.benches.get(b));
            let mut side = if let Some(b) = bench {
                b.lat
            } else if w.still > 0.0 || arriving || w.stop.is_some_and(|s| s.kind == StopKind::Window && w.left - s.at < 4.0) {
                // À l'arrêt, à l'arrivée ou devant une vitrine : côté façades.
                walk.outer * band
            } else if kerb {
                -walk.outer * band * 0.6
            } else {
                w.dir * w.habit * band
            };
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
                let blocker = around.iter().find(|(gap, o)| {
                    *gap > 0.05 && (w.lat - o.lat).abs() < BODY_M && {
                        let v = o.speed * o.dir * w.dir;
                        v < w.cruise - 0.05 || *gap < 0.8
                    }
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
            if bench.is_some() && w.still <= 0.0 {
                // On ralentit pour s'asseoir.
                speed = speed.min(0.5 + (w.left - w.stop.map_or(0.0, |s| s.at)).max(0.0) * 0.3);
                push = 0.0;
            }
            plans.push((speed, side, push));
        }
        let mut crossed = 0;
        for (index, (w, (speed, side, push))) in self.walkers.iter_mut().zip(plans).enumerate() {
            if w.cross.is_some() {
                crossed += u64::from(cross_step(w, &self.network, &self.crossings, dt, index));
                continue;
            }
            let walk = &self.network.walks[w.walk];
            w.speed += (speed - w.speed).clamp(-2.0 * ACCEL * dt, ACCEL * dt);
            let before = w.lat;
            w.lat += (side - w.lat).clamp(-SIDE_SPEED * dt, SIDE_SPEED * dt) + push.clamp(-1.0, 1.0) * 0.5 * dt;
            // Dans un virage, l'écart change la longueur du chemin : la
            // vitesse vaut pour la ligne médiane, l'écart reste faible.
            let travel = (w.speed * dt).min(w.left.max(0.0));
            w.s = walk.wrap(w.s + w.dir * travel);
            let band = walk.band(w.s);
            let bench = w.near_bench().and_then(|(b, p)| self.network.benches.get(b).map(|b| (b, p)));
            // Relevé d'un banc : on regagne la bande sans saut.
            let room = bench.map_or(band, |(b, _)| band.max(b.lat.abs())).max(before.abs() - SIDE_SPEED * dt);
            w.lat = w.lat.clamp(-room, room);
            w.left -= travel;
            // --- arrêts
            if w.still > 0.0 {
                w.still -= dt;
                if w.still <= 0.0 {
                    w.motion = Motion::Walk;
                    w.phase = 0.0;
                    w.doing = None;
                }
            } else if let Some(stop) = w.stop
                && w.left <= stop.at
            {
                w.stop = None;
                w.doing = Some(stop.kind);
                w.still = stop.seconds;
                w.speed = 0.0;
                w.phase = 0.0;
                w.motion = match stop.kind {
                    StopKind::Phone => Motion::Phone,
                    StopKind::Idle | StopKind::Window => Motion::Idle,
                    StopKind::Bench(..) => Motion::Sit,
                };
                if let Some((b, _)) = bench {
                    // Assis : face au banc, d'un coup.
                    w.heading = b.facing[0].atan2(b.facing[1]);
                }
            }
            // --- mouvement
            let clip = models[w.model].clip(w.motion);
            let person = &PEOPLE[w.model];
            let stride = match w.motion {
                Motion::Walk => Some(person.1 * clip.seconds),
                Motion::Run => Some(person.2 * clip.seconds),
                Motion::Idle | Motion::Phone | Motion::Sit => None,
            };
            w.phase = (w.phase + stride.map_or(dt / clip.seconds, |m| travel / m)).fract();
            // --- orientation
            let (_, t) = walk.at(w.s, w.lat);
            let normal = [-t[1], t[0]];
            let (dx, dz) = if let (Some(StopKind::Bench(..)), Some((b, _))) = (w.doing, bench) {
                (b.facing[0], b.facing[1])
            } else if w.doing == Some(StopKind::Window) {
                // Devant une vitrine : face à la façade.
                (normal[0] * walk.outer, normal[1] * walk.outer)
            } else if w.still > 0.0 {
                // À l'arrêt : face à la rue.
                (-normal[0] * walk.outer, -normal[1] * walk.outer)
            } else {
                let drift = ((w.lat - before) / dt.max(1e-4)) / w.speed.max(0.6);
                (t[0] * w.dir + normal[0] * drift * 0.7, t[1] * w.dir + normal[1] * drift * 0.7)
            };
            let mut turn = dx.atan2(dz) - w.heading;
            turn = (turn + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
            w.heading += turn.clamp(-5.0 * dt, 5.0 * dt);
            // --- apparition, arrivée, ou bord d'un passage
            if w.left <= 0.05 && w.still <= 0.0 {
                match w.plan.pop() {
                    Some(Hop::Cross { id, from }) if id < self.network.crossings.len() => {
                        let crossing = &self.network.crossings[id];
                        // Chacun garde sa droite dans la largeur du passage.
                        let along = if from == 0 { -0.7 } else { 0.7 } + (w.habit - 0.55) * 0.6;
                        let (p0, _) = walk.at(w.s, w.lat);
                        let (end, s_end) = crossing.ends[1 - from];
                        let (p3, _) = self.network.walks[end].at(s_end, 0.0);
                        let points = [p0, crossing.edge(from, along), crossing.edge(1 - from, along), p3];
                        let length = points.windows(2).map(|q| ((q[1][0] - q[0][0]).powi(2) + (q[1][2] - q[0][2]).powi(2)).sqrt()).sum();
                        w.cross = Some(OnCrossing { id, from, points, t: 0.0, length, waiting: true, waited: 0.0 });
                    }
                    _ => {
                        w.plan.clear();
                        w.leaving = true;
                    }
                }
            }
            w.scale = (w.scale + if w.leaving { -dt } else { dt } * 3.0).clamp(0.0, 1.0);
        }
        self.crossed += crossed;
        self.walkers.retain(|w| !(w.leaving && w.scale <= 0.0));
    }

    /// Pose d'un piéton.
    #[must_use]
    pub fn pose(&self, w: &Walker) -> WalkerPose {
        let seated = match w.doing {
            Some(StopKind::Bench(b, p)) => self.network.benches.get(b).map(|b| b.seats[p]),
            _ => None,
        };
        let position = match (&w.cross, seated) {
            (Some(on), _) => on.at(on.t).0,
            (None, Some(seat)) => seat,
            (None, None) => self.network.walks[w.walk].at(w.s, w.lat).0,
        };
        let clip = people().models[w.model].clip(w.motion);
        WalkerPose { position, direction: [w.heading.sin(), w.heading.cos()], scale: w.scale, row: clip.start as f32 + w.phase * clip.frames as f32 }
    }
}

/// Au plus de voyageurs dessinés à un arrêt.
pub const RIDERS_PER_STOP: usize = 8;
/// Bus assez près d'un arrêt pour qu'on y monte (avant du bus, m).
const DOOR_REACH_M: f32 = 16.0;

/// Voyageur qui attend son bus à un arrêt (règles 15).
#[derive(Clone, Debug)]
pub struct Rider {
    pub model: usize,
    top: u32,
    hair: u32,
    coat: u32,
    /// Arrêt (identifiant) et place sur le trottoir.
    stop: u32,
    place: usize,
    position: [f32; 3],
    heading: f32,
    phase: f32,
    scale: f32,
    motion: Motion,
    /// Porte où il monte, et attente avant de s'y diriger (s).
    door: Option<[f32; 2]>,
    delay: f32,
}

/// Bus de ligne à l'arrêt, portes ouvertes : son avant au sol, sa ligne.
#[derive(Clone, Copy, Debug)]
pub struct OpenDoor {
    pub at: [f32; 2],
    pub line: u32,
    /// Places : un bus prend tout le monde, un taxi un voyageur.
    pub seats: u8,
}

/// Un arrêt vu par la foule : où se tenir, combien attendent, lignes.
#[derive(Clone, Debug)]
struct RiderStop {
    id: u32,
    spot: crate::transit::StopSpot,
    floor: f32,
    target: usize,
    lines: Vec<u32>,
    credit: f32,
}

/// Part des voyageurs du matin qui attendent à cette heure.
fn rush(hour: f32) -> f32 {
    let h = hour.rem_euclid(24.0);
    if (6.5..9.5).contains(&h) || (16.0..19.5).contains(&h) {
        1.0
    } else if (9.5..22.0).contains(&h) {
        0.45
    } else {
        0.1
    }
}

impl CrowdView {
    /// Voyageurs aux arrêts.
    #[must_use]
    pub fn riders(&self) -> &[Rider] {
        &self.riders
    }

    /// Fait attendre les voyageurs aux arrêts desservis et monter ceux d'un
    /// arrêt où un bus de leur ligne ouvre ses portes (`doors`).
    pub fn step_riders(&mut self, world: &World, hour: f32, doors: &[OpenDoor], dt: f32) {
        let Some(transit) = world.transit() else {
            self.riders.clear();
            self.rider_stops.clear();
            return;
        };
        // Arrêts et attente visée : relus à chaque tick de simulation.
        if self.riders_tick != Some(world.current_tick()) {
            self.riders_tick = Some(world.current_tick());
            let traffic = world.traffic();
            let mut stops = Vec::with_capacity(transit.stops().len());
            for (index, stop) in transit.stops().iter().enumerate() {
                let lines: Vec<u32> = if stop.kind == sim_core::transit::StopKind::Taxi {
                    // Station de taxis : ses taxis, s'il y en a.
                    if transit.taxi_fleet() > 0 { vec![crate::vehicles::TAXI_DOOR | stop.id] } else { Vec::new() }
                } else {
                    transit.lines_at(stop.id).into_iter().filter(|&i| transit.status(i).is_some_and(|s| s.running > 0)).map(|i| transit.lines()[i].id).collect()
                };
                let Some(spot) = crate::transit::stop_spot(world, index) else { continue };
                if lines.is_empty() {
                    continue;
                }
                let boarding = traffic.stop_use(index).0 as f32 * rush(hour);
                let target = if boarding > 0.0 { ((boarding / 10.0).ceil() as usize).clamp(1, RIDERS_PER_STOP) } else { 0 };
                let floor = crate::nature::ground_altitude_m(world, spot.edge[0], spot.edge[1]) + if spot.sidewalk > 0.0 { crate::roads::CURB_M } else { 0.0 };
                let credit = self.rider_stops.iter().find(|s| s.id == stop.id).map_or(target as f32, |s| s.credit);
                stops.push(RiderStop { id: stop.id, spot, floor, target, lines, credit });
            }
            self.rider_stops = stops;
            // Arrêt supprimé ou plus desservi : ses voyageurs s'en vont.
            let (kept, stops) = (&mut self.riders, &self.rider_stops);
            kept.retain(|r| stops.iter().any(|s| s.id == r.stop));
        }
        if dt <= 0.0 {
            return;
        }
        // Portes ouvertes : les voyageurs des lignes de ce bus y montent.
        for door in doors {
            for k in 0..self.rider_stops.len() {
                let stop = &self.rider_stops[k];
                let (e, a) = (stop.spot.edge, stop.spot.along);
                let ahead = (door.at[0] - e[0]) * a[0] + (door.at[1] - e[1]) * a[1];
                let side = ((door.at[0] - e[0]).powi(2) + (door.at[1] - e[1]).powi(2) - ahead * ahead).max(0.0).sqrt();
                if !stop.lines.contains(&door.line) || ahead.abs() > DOOR_REACH_M || side > 8.0 {
                    continue;
                }
                // La porte avant, au bord du trottoir.
                let at = [e[0] + a[0] * (ahead - 1.5), e[1] + a[1] * (ahead - 1.5)];
                let id = stop.id;
                // Un taxi : un seul voyageur (déjà en route vers la portière ?).
                let going = self.riders.iter().filter(|r| r.stop == id && r.door.is_some()).count();
                let seats = usize::from(door.seats).saturating_sub(if door.seats == u8::MAX { 0 } else { going });
                for (n, r) in self.riders.iter_mut().filter(|r| r.stop == id && r.door.is_none()).take(seats).enumerate() {
                    r.door = Some(at);
                    r.delay = 0.3 + 0.9 * n as f32;
                }
            }
        }
        // Arrivées : peu à peu, jusqu'à l'attente visée.
        for k in 0..self.rider_stops.len() {
            let id = self.rider_stops[k].id;
            let waiting = self.riders.iter().filter(|r| r.stop == id && r.door.is_none()).count();
            let boarding = self.riders.iter().any(|r| r.stop == id && r.door.is_some());
            let target = self.rider_stops[k].target;
            if waiting >= target || boarding {
                continue;
            }
            let credit = (self.rider_stops[k].credit + dt * target as f32 / 60.0).min(target as f32);
            self.rider_stops[k].credit = credit;
            for _ in 0..(credit as usize).min(target - waiting) {
                self.rider_stops[k].credit -= 1.0;
                self.spawn_rider(k);
            }
        }
        // Marche vers la porte, puis montée.
        let before = self.riders.len();
        for r in &mut self.riders {
            let clip = people().models[r.model].clip(r.motion);
            match r.door {
                Some(_) if r.delay > 0.0 => r.delay -= dt,
                Some(at) => {
                    let (dx, dz) = (at[0] - r.position[0], at[1] - r.position[2]);
                    let left = (dx * dx + dz * dz).sqrt();
                    if left > 0.4 {
                        let speed = PEOPLE[r.model].1;
                        let step = (speed * dt).min(left);
                        r.position[0] += dx / left * step;
                        r.position[2] += dz / left * step;
                        r.heading = dx.atan2(dz);
                        if r.motion != Motion::Walk {
                            (r.motion, r.phase) = (Motion::Walk, 0.0);
                        }
                        let clip = people().models[r.model].clip(Motion::Walk);
                        r.phase = (r.phase + step / (speed * clip.seconds)).fract();
                        continue;
                    }
                    r.scale -= dt * 3.0;
                }
                None => r.scale = (r.scale + dt * 2.0).min(1.0),
            }
            if r.motion != Motion::Walk {
                r.phase = (r.phase + dt / clip.seconds).fract();
            }
        }
        self.riders.retain(|r| r.scale > 0.0);
        self.boarded += (before - self.riders.len()) as u64;
    }

    /// Un voyageur de plus à l'arrêt `k`, à la première place libre.
    fn spawn_rider(&mut self, k: usize) {
        let stop = &self.rider_stops[k];
        let (id, spot, floor) = (stop.id, stop.spot, stop.floor);
        let Some(place) = (0..RIDERS_PER_STOP).find(|p| !self.riders.iter().any(|r| r.stop == id && r.place == *p)) else { return };
        let total: u32 = PEOPLE.iter().map(|p| p.3).sum();
        let mut roll = (self.random() % u64::from(total)) as u32;
        let mut model = 0;
        for (i, p) in PEOPLE.iter().enumerate() {
            if roll < p.3 {
                model = i;
                break;
            }
            roll -= p.3;
        }
        let (a, b) = (self.random(), self.random());
        let hair = if PEOPLE[model].4 == Age::Senior { 0 } else { (b % HAIR_TINTS.len() as u64) as u32 };
        let coat = if self.unit() < self.winter * 0.9 { 1 + (self.random() % (COAT_TINTS.len() as u64 - 1)) as u32 } else { 0 };
        // En rang le long de la bordure, sous l'abri ou près du poteau.
        let along = place as f32 * 0.85 - 2.5 + (self.unit() - 0.5) * 0.3;
        let back = if spot.sidewalk > 0.0 { spot.sidewalk * (0.3 + 0.3 * (place % 2) as f32) } else { 1.0 } + 0.2;
        let x = spot.edge[0] + spot.along[0] * along + spot.outward[0] * back;
        let z = spot.edge[1] + spot.along[1] * along + spot.outward[1] * back;
        // Face à la rue, le regard vers le bus qui arrive.
        let look = [-spot.outward[0] * 0.7 - spot.along[0] * 0.7, -spot.outward[1] * 0.7 - spot.along[1] * 0.7];
        let motion = if self.unit() < 0.3 { Motion::Phone } else { Motion::Idle };
        let phase = self.unit();
        self.riders.push(Rider {
            model,
            top: (a % TOP_TINTS.len() as u64) as u32,
            hair,
            coat,
            stop: id,
            place,
            position: [x, floor, z],
            heading: look[0].atan2(look[1]),
            phase,
            scale: 0.0,
            motion,
            door: None,
            delay: 0.0,
        });
    }

    /// Pose d'un voyageur.
    #[must_use]
    pub fn rider_pose(&self, r: &Rider) -> WalkerPose {
        let clip = people().models[r.model].clip(r.motion);
        WalkerPose {
            position: r.position,
            direction: [r.heading.sin(), r.heading.cos()],
            scale: r.scale,
            row: clip.start as f32 + r.phase * clip.frames as f32,
        }
    }
}

/// Un pas au bord d'un passage ou dessus ; `true` à l'arrivée en face.
fn cross_step(w: &mut Walker, network: &WalkNetwork, states: &[CrossingTraffic], dt: f32, index: usize) -> bool {
    let Some(on) = w.cross.as_mut() else { return false };
    let mut arrived = false;
    if on.waiting {
        on.waited += dt;
        // Une voiture sur le passage ou trop près pour s'arrêter : on attend.
        let state = states.get(on.id);
        let danger = state.is_none_or(|c| c.danger);
        // Aux feux : assez de vert piéton pour finir la traversée.
        let left = (on.length - on.t).max(0.0) / w.cruise.max(0.5) + 1.0;
        let red_man = state.is_some_and(|c| c.signal.is_some() && c.walk_s < left);
        // Ceux qui attendaient ne partent pas tous à la même image.
        if on.waited > GIVE_UP_S {
            // Trop long : on renonce (on rentre).
            w.leaving = true;
        } else if !danger && !red_man && on.waited > 0.3 + (index % 7) as f32 * 0.1 {
            on.waiting = false;
            w.motion = if w.cruise > PEOPLE[w.model].1 * 1.3 { Motion::Run } else { Motion::Walk };
            w.phase = 0.0;
        } else if w.speed < 0.2 && w.motion != Motion::Idle {
            w.motion = Motion::Idle;
            w.phase = 0.0;
        }
    }
    let target = if on.waiting { 0.0 } else { w.cruise };
    w.speed += (target - w.speed).clamp(-2.0 * ACCEL * dt, ACCEL * dt);
    let travel = w.speed * dt;
    on.t += travel;
    let clip = people().models[w.model].clip(w.motion);
    let person = &PEOPLE[w.model];
    w.phase = (w.phase
        + match w.motion {
            Motion::Walk => travel / (person.1 * clip.seconds),
            Motion::Run => travel / (person.2 * clip.seconds),
            Motion::Idle | Motion::Phone | Motion::Sit => dt / clip.seconds,
        })
    .fract();
    // Face au passage en attendant, dans le sens de la marche ensuite.
    let d = if on.waiting { on.across() } else { on.at(on.t + 0.5).1 };
    let mut turn = d[0].atan2(d[1]) - w.heading;
    turn = (turn + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
    w.heading += turn.clamp(-5.0 * dt, 5.0 * dt);
    if on.t >= on.length {
        let crossing = &network.crossings[on.id];
        let (walk, s) = crossing.ends[1 - on.from];
        (w.walk, w.s, w.lat) = (walk, s, 0.0);
        w.cross = None;
        arrived = true;
        match w.plan.pop() {
            Some(Hop::Walk { walk: next, dir, length }) if next == walk => (w.dir, w.left) = (dir, length),
            _ => {
                w.plan.clear();
                w.left = 0.0;
                w.leaving = true;
            }
        }
    }
    w.scale = (w.scale + if w.leaving { -dt } else { dt } * 3.0).clamp(0.0, 1.0);
    arrived
}

/// Étiquette d'instance (`MeshTag`) lue par `shaders/person.wesl` : ligne
/// 11 bits, fraction 4 bits, modèle 4 bits, haut 4 bits, cheveux 3 bits.
#[must_use]
pub fn instance_tag(walker: &Walker, pose: &WalkerPose) -> u32 {
    tag_of(walker.model, walker.top, walker.hair, walker.coat, pose)
}

/// Étiquette d'instance d'un voyageur (comme [`instance_tag`]).
#[must_use]
pub fn rider_tag(rider: &Rider, pose: &WalkerPose) -> u32 {
    tag_of(rider.model, rider.top, rider.hair, rider.coat, pose)
}

fn tag_of(model: usize, top: u32, hair: u32, coat: u32, pose: &WalkerPose) -> u32 {
    let row = (pose.row.max(0.0) * 16.0) as u32 & 0x7FFF;
    (row >> 4) | (row & 15) << 11 | (model as u32 & 15) << 15 | (top & 15) << 19 | (hair & 7) << 23 | (coat & 7) << 26
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demo() -> (World, WalkNetwork) {
        let (world, _, walks) = demo_with_lanes();
        (world, walks)
    }

    /// Démo (règles 15) : des voyageurs attendent sur le trottoir des
    /// arrêts, face à la rue, et montent dans les bus de leur ligne.
    #[test]
    fn riders_wait_at_bus_stops_and_board_the_buses() {
        let (world, lanes, walks) = demo_with_lanes();
        let mut traffic = crate::vehicles::TrafficView::default();
        traffic.set_network(lanes);
        let mut crowd = CrowdView::default();
        crowd.set_network(walks);
        let transit = world.transit().unwrap();
        let spots: Vec<_> = (0..transit.stops().len()).filter_map(|i| crate::transit::stop_spot(&world, i)).collect();
        let (dt, mut most) = (0.05, 0);
        // Stations de taxis (règles 16) : on y attend aussi, un par taxi.
        let stands: Vec<u32> = transit.stops().iter().filter(|s| s.kind == sim_core::transit::StopKind::Taxi).map(|s| s.id).collect();
        let (mut at_stands, mut to_taxis) = (0, 0);
        for _ in 0..(420.0 / dt) as u32 {
            traffic.step(&world, 8.0, dt);
            let doors: Vec<OpenDoor> = traffic.vehicles().iter().filter_map(crate::vehicles::Vehicle::open_door).collect();
            crowd.step_riders(&world, 8.0, &doors, dt);
            most = most.max(crowd.riders().len());
            at_stands = at_stands.max(crowd.riders().iter().filter(|r| stands.contains(&r.stop)).count());
            to_taxis = to_taxis.max(crowd.riders().iter().filter(|r| stands.contains(&r.stop) && r.door.is_some()).count());
            for r in crowd.riders().iter().filter(|r| r.door.is_none()) {
                // Sur le trottoir de son arrêt, à quelques pas du poteau.
                let spot = spots.iter().zip(transit.stops()).find(|(_, s)| s.id == r.stop).unwrap().0;
                let (dx, dz) = (r.position[0] - spot.edge[0], r.position[2] - spot.edge[1]);
                let out = dx * spot.outward[0] + dz * spot.outward[1];
                let along = dx * spot.along[0] + dz * spot.along[1];
                assert!(out > 0.1 && out <= spot.sidewalk.max(1.0) + 0.3 && along.abs() < 4.0, "voyageur à {out} m du bord, {along} m le long");
            }
        }
        eprintln!("{most} voyageurs au plus, {} montés ; {at_stands} aux stations de taxis, {to_taxis} vers un taxi", crowd.boarded);
        assert!(!stands.is_empty() && at_stands > 0 && to_taxis > 0, "personne ne prend de taxi à sa station");
        assert!(most > 0 && most <= RIDERS_PER_STOP * transit.stops().len());
        assert!(crowd.boarded > 0, "personne n'est monté");
    }

    fn demo_with_lanes() -> (World, crate::vehicles::LaneNetwork, WalkNetwork) {
        let mut world = crate::scene::demo_city();
        for _ in 0..crate::session::NEW_GAME_TICKS {
            world.tick();
        }
        let strips = crate::scene::roads(&world);
        let (_, lanes, walks) = crate::vehicles::LaneNetwork::with_mesh(&world, &strips);
        (world, lanes, walks)
    }

    #[test]
    fn the_compact_demo_city_walks_more_than_it_drives() {
        let run = |rules| {
            let mut world = crate::scene::demo_city_with_rules(rules);
            world.set_rules(rules);
            for _ in 0..crate::session::NEW_GAME_TICKS {
                world.tick();
            }
            let traffic = world.traffic();
            let (walkers, vehicles) = traffic.modes();
            let saturations: Vec<f32> = world.roads().segments().map(|(id, _)| traffic.saturation(world.roads(), id).to_f32()).collect();
            let jammed = saturations.iter().filter(|s| **s >= 1.0).count();
            let busy = saturations.iter().filter(|s| **s >= 0.75).count();
            (walkers, vehicles, jammed, busy, saturations.len())
        };
        // Règles 3 (marche) contre 2, sur la même ville (avant l'électricité).
        let (walkers, vehicles, jammed, busy, roads) = run(3);
        let (old_walkers, old_vehicles, old_jammed, old_busy, _) = run(2);
        eprintln!(
            "règles 3 : {walkers} à pied, {vehicles} en voiture, {jammed} routes saturées, {busy} chargées à 75 % ; règles 2 : {old_vehicles} en voiture, {old_jammed} saturées, {old_busy} chargées ; {roads} routes"
        );
        assert_eq!(old_walkers, 0);
        assert_eq!(walkers + vehicles, old_vehicles);
        // Médiane des trajets ≈ 500 m : la marche l'emporte, sans tout prendre.
        assert!(walkers > vehicles && vehicles * 5 > walkers, "{walkers} / {vehicles}");
        assert!(jammed < old_jammed.max(1), "{jammed} contre {old_jammed}");
    }

    #[test]
    fn the_crowd_follows_the_save_rules() {
        let crowd = |rules| {
            let mut world = crate::scene::demo_city();
            world.set_rules(rules);
            for _ in 0..crate::session::NEW_GAME_TICKS {
                world.tick();
            }
            let strips = crate::scene::roads(&world);
            let (_, _, walks) = crate::vehicles::LaneNetwork::with_mesh(&world, &strips);
            let mut view = CrowdView { limit: usize::MAX, ..CrowdView::default() };
            view.set_network(walks);
            view.refresh_doors(&world);
            (view.target(8.0, 1.0), view.residents, view.on_foot)
        };
        let (old, residents, _) = crowd(2);
        assert_eq!(old, (residents as f32 * OUTSIDE_PERMILLE / 1000.0 * activity(8.0)) as usize);
        let (new, residents, on_foot) = crowd(sim_core::RULES);
        let peak = on_foot as f32 * WALKERS_SHOWN_PERMILLE / 1000.0 + residents as f32 * STROLLING_PERMILLE / 1000.0;
        assert_eq!(new, (peak * activity(8.0)) as usize);
        assert!(on_foot > 0);
    }

    #[test]
    fn crossings_join_the_sidewalks_across_the_drawn_zebras() {
        let (_, walks) = demo();
        let crossings = walks.crossings();
        assert!(crossings.len() > 40, "{} passages", crossings.len());
        for c in crossings {
            assert!(c.s[1] - c.s[0] > 2.9 && c.half > 1.5, "{:?} {}", c.s, c.half);
            for side in 0..2 {
                // Le bout de trottoir est en face du bord de chaussée.
                let (walk, s) = c.ends[side];
                let (p, _) = walks.walks[walk].at(s, 0.0);
                let o = c.across(p);
                assert!(
                    o.signum() == if side == 0 { -1.0 } else { 1.0 } && (o.abs() - c.half) < 4.5 && o.abs() > c.half,
                    "bout à {o} m, chaussée de {} m",
                    c.half
                );
            }
            assert_ne!(c.ends[0].0, c.ends[1].0, "un passage relie deux trottoirs");
        }
    }

    #[test]
    fn trips_cross_the_street_when_it_is_shorter() {
        let (_, walks) = demo();
        let (mut crossing, mut found) = (0, 0);
        for c in walks.crossings().iter().step_by(3) {
            let [(a, sa), (b, sb)] = c.ends;
            // D'un peu avant un bout à un peu après l'autre.
            let from = (a, walks.walks[a].wrap(sa - 6.0));
            let to = (b, walks.walks[b].wrap(sb + 6.0));
            let Some((hops, length)) = walks.route(from, to, 600.0) else { continue };
            found += 1;
            crossing += usize::from(hops.iter().any(|h| matches!(h, Hop::Cross { .. })));
            // Chaque étape part de là où la précédente arrive.
            let mut here = from;
            let mut total = 0.0;
            for h in &hops {
                match *h {
                    Hop::Walk { walk, dir, length } => {
                        assert_eq!(walk, here.0);
                        here = (walk, walks.walks[walk].wrap(here.1 + dir * length));
                        total += length;
                    }
                    Hop::Cross { id, from } => {
                        let end = walks.crossings()[id].ends[from];
                        assert_eq!(end.0, here.0);
                        assert!((walks.walks[end.0].ahead(here.1, end.1, 1.0).min(walks.walks[end.0].ahead(here.1, end.1, -1.0))) < 0.01);
                        here = walks.crossings()[id].ends[1 - from];
                        total += walks.crossings()[id].half * 2.0 + CROSSING_COST_M;
                    }
                }
            }
            assert_eq!(here.0, to.0);
            assert!((total - length).abs() < 0.1, "{total} / {length}");
        }
        assert!(found > 10 && crossing * 10 >= found * 9, "{crossing} traversées sur {found} trajets");
    }

    /// Voitures et piétons ensemble à l'heure de pointe : (traversées,
    /// images-piéton sur la chaussée, contacts, attente la plus longue,
    /// distance parcourue par les voitures).
    /// Traversées, images sur la chaussée, contacts, plus longue attente,
    /// distance des voitures, images sur la chaussée d'un bras à feux vert
    /// depuis plus de 2 s, images sur la chaussée d'un bras à feux.
    fn rush_hour(with_crossings: bool) -> (u64, usize, usize, f32, f32, usize, usize) {
        let (world, lanes, walks) = demo_with_lanes();
        let mut crowd = CrowdView::default();
        crowd.set_network(walks);
        let mut traffic = crate::vehicles::TrafficView::default();
        traffic.set_network(lanes);
        let (dt, hour) = (0.05, 8.0);
        let (mut hits, mut on_road, mut longest, mut driven) = (0, 0usize, 0.0f32, 0.0f32);
        let (mut on_green, mut signalled) = (0usize, 0usize);
        for _ in 0..(150.0 / dt) as u32 {
            let crossings = if with_crossings { &mut crowd.crossings[..] } else { &mut [][..] };
            traffic.step_with(&world, hour, dt, crossings);
            crowd.step(&world, hour, dt);
            driven += traffic.vehicles().iter().map(crate::vehicles::Vehicle::speed).sum::<f32>() * dt;
            // Caisse autour du milieu des essieux : porte-à-faux avant et
            // arrière (inégaux, un bus scolaire a l'arrière long).
            let cars: Vec<_> = traffic
                .vehicles()
                .iter()
                .map(|v| {
                    let m = &crate::vehicles::fleet()[v.model];
                    (v.pose(traffic.network()), m.wheelbase * 0.5 + m.front, m.wheelbase * 0.5 + m.rear)
                })
                .collect();
            for w in crowd.walkers() {
                let Some(on) = &w.cross else { continue };
                if on.waiting {
                    longest = longest.max(on.waited);
                    continue;
                }
                let c = &crowd.network.crossings[on.id];
                let p = crowd.pose(w).position;
                // Seulement sur la chaussée.
                if c.across(p).abs() > c.half - 0.3 {
                    continue;
                }
                on_road += 1;
                if let Some(signal) = c.signal {
                    signalled += 1;
                    let green = |t: f32| crate::roads::light(t, signal) == crate::roads::Light::Green;
                    on_green += usize::from(green(traffic.clock()) && green(traffic.clock() - 2.0));
                }
                // Le piéton dans la caisse (élargie de 20 cm) d'une voiture.
                for (pose, ahead, behind) in &cars {
                    let d = pose.direction;
                    let rel = [p[0] - pose.position[0], p[2] - pose.position[2]];
                    let flat = (d[0] * d[0] + d[2] * d[2]).sqrt().max(1e-3);
                    let along = (rel[0] * d[0] + rel[1] * d[2]) / flat;
                    let side = (rel[0] * d[2] - rel[1] * d[0]).abs() / flat;
                    hits += usize::from(along < ahead + 0.2 && -along < behind + 0.2 && side < 1.1 && pose.scale > 0.5);
                }
            }
        }
        (crowd.crossed, on_road, hits, longest, driven, on_green, signalled)
    }

    #[test]
    fn cars_stop_for_people_on_crossings_and_people_wait_for_cars() {
        let (crossed, on_road, hits, longest, driven, on_green, signalled) = rush_hour(true);
        let (_, _, ignored, _, free, _, _) = rush_hour(false);
        eprintln!(
            "{crossed} traversées, {on_road} images-piéton sur la chaussée, {hits} contacts (sans priorité : {ignored}) ; attente la plus longue {longest:.0} s ; voitures : {driven:.0} m contre {free:.0} m ; aux feux : {signalled} images dont {on_green} au vert des voitures"
        );
        // Aux feux, on traverse pendant le rouge des voitures.
        assert!(signalled > 1_000, "{signalled} images aux feux");
        assert!(on_green * 100 <= signalled, "{on_green} images au vert sur {signalled}");
        assert!(crossed > 300, "{crossed} traversées");
        assert_eq!(hits, 0, "{hits} contacts pour {on_road}");
        assert!(ignored > 1_000, "sans priorité, l'essai doit voir des contacts ({ignored})");
        // Qui renonce s'efface en un tiers de seconde.
        assert!(longest <= GIVE_UP_S + 0.5, "{longest} s");
        // Les piétons coûtent du temps aux voitures, sans tout bloquer.
        assert!(driven > free * 0.45, "{driven} m contre {free} m");
    }

    #[test]
    fn signals_keep_running_without_cars() {
        let (world, lanes, walks) = demo_with_lanes();
        let mut crowd = CrowdView::default();
        crowd.set_network(walks);
        let mut traffic = crate::vehicles::TrafficView::default();
        traffic.set_network(lanes);
        let before = crowd.crossed;
        let dt = 0.05;
        for _ in 0..(120.0 / dt) as u32 {
            traffic.step_signals(dt, &mut crowd.crossings);
            crowd.step(&world, 8.0, dt);
        }
        let signalled = crowd.network.crossings.iter().filter(|c| c.signal.is_some()).count();
        assert!(signalled > 0, "la démo a des passages à feux");
        assert!(crowd.crossings.iter().any(|c| c.walk_s > 0.0), "vert piéton publié");
        assert!(crowd.crossed > before + 100, "{} traversées", crowd.crossed - before);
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
            // Corps, puis coque du manteau.
            let coat = |l: &PersonMesh| l.indices.chunks_exact(3).filter(|t| l.uvs[t[0] as usize][0] > COAT_UV * 0.5).count();
            let tris = m.lods.each_ref().map(|l| l.indices.len() / 3 - coat(l));
            let coats = m.lods.each_ref().map(coat);
            assert!(tris[0] <= 3_300 && tris[1] <= 1_100 && tris[2] <= 350, "{} : {tris:?}", m.name);
            // La tête porte la moitié des sommets : la coque reste légère.
            assert!(coats.iter().zip(&tris).all(|(c, t)| *c * 100 >= *t * 6 && *c * 100 <= *t * 40), "{} : manteau {coats:?} pour {tris:?}", m.name);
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
                    let tall = if motion == Motion::Sit { 0.75..1.6 } else { 1.1..2.0 };
                    assert!(tall.contains(&(high - low)), "{} {label} : taille {}", m.name, high - low);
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
            let speeds: Vec<f32> =
                part.split("\"vitesse_m_s\":").skip(1).take(2).filter_map(|t| t.split([',', '}', '\n']).next()?.trim().parse().ok()).collect();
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
                // Les bancs sont hors de la bande : assis, ou en s'y rendant
                // ou en s'en relevant.
                let room = view.network.benches.iter().filter(|b| b.walk == w.walk).map(|b| b.lat.abs()).fold(0.0, f32::max);
                assert!(w.lat.abs() <= walk.band(w.s).max(room) + 1e-3 && w.s.is_finite());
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
        w.coat = 6;
        assert_eq!(instance_tag(w, &pose) >> 26 & 7, 6);
    }

    #[test]
    fn benches_stand_at_the_kerb_beside_the_walk() {
        let (_, walks) = demo();
        let count = walks.bench_count();
        eprintln!("{count} bancs pour {:.0} m de promenades", walks.length_m());
        assert!(count > 60, "{count} bancs");
        for b in &walks.benches {
            let walk = &walks.walks[b.walk];
            let s = b.seat_s[0];
            let band = walk.band(s);
            // Côté chaussée, hors de la bande marchable mais tout près.
            assert!(b.lat * walk.outer < 0.0 && b.lat.abs() > band && b.lat.abs() < band + 1.2, "écart {} pour une bande de {band}", b.lat);
            let d = ((b.seats[0][0] - b.seats[1][0]).powi(2) + (b.seats[0][2] - b.seats[1][2]).powi(2)).sqrt();
            assert!((d - 0.9).abs() < 0.01);
        }
    }

    #[test]
    fn people_sit_on_benches_and_look_at_shop_windows() {
        let (mut sitting, mut windows, mut seen) = (0usize, 0usize, std::collections::HashSet::new());
        let view = walk_demo(150.0, 15.0, |view, _| {
            let mut seats = std::collections::HashSet::new();
            for w in view.walkers() {
                if let Some(seat) = w.seat() {
                    assert!(seats.insert(seat), "deux personnes sur la même place");
                }
                match w.doing {
                    Some(StopKind::Bench(b, p)) if w.still > 0.0 => {
                        sitting += 1;
                        seen.insert((b, p));
                        assert_eq!(w.motion, Motion::Sit);
                        assert_ne!(PEOPLE[w.model].4, Age::Child);
                        let at = view.pose(w).position;
                        let seat = view.network.benches[b].seats[p];
                        assert!(at.iter().zip(&seat).all(|(a, b)| (a - b).abs() < 1e-4));
                    }
                    Some(StopKind::Window) => windows += 1,
                    _ => {}
                }
            }
        });
        eprintln!("{} piétons ; {sitting} images assises sur {} places, {windows} devant une vitrine", view.walkers().len(), seen.len());
        assert!(seen.len() > 10 && sitting > 5_000, "{sitting} images assises, {} places", seen.len());
        assert!(windows > 1_000, "{windows}");
    }

    #[test]
    fn coats_come_out_in_winter() {
        let mut view = walk_demo(0.1, 15.0, |_, _| {});
        let count = |view: &CrowdView| view.walkers().iter().filter(|w| w.coat > 0).count();
        assert_eq!(count(&view), 0, "la démo est en été");
        view.walkers.clear();
        view.winter = 1.0;
        for _ in 0..400 {
            view.spawn(15.0, true);
        }
        let coats = count(&view);
        let joggers = view.walkers().iter().filter(|w| w.motion == Motion::Run).count();
        assert!(coats * 10 >= (view.walkers().len() - joggers) * 8, "{coats} manteaux sur {}", view.walkers().len());
        assert!(view.walkers().iter().all(|w| w.coat == 0 || w.motion != Motion::Run));
    }

    #[test]
    fn parks_draw_people_on_their_free_time() {
        let mut world = crate::scene::service_parade();
        for _ in 0..crate::session::NEW_GAME_TICKS {
            world.tick();
        }
        let strips = crate::scene::roads(&world);
        let (_, _, walks) = crate::vehicles::LaneNetwork::with_mesh(&world, &strips);
        let mut view = CrowdView::default();
        view.set_network(walks);
        view.refresh_doors(&world);
        let parks = world.services().iter().filter(|s| s.kind.group() == ServiceGroup::Parks && s.kind != ServiceKind::ParkMaintenance).count();
        assert_eq!(view.parks.len(), parks, "une entrée par parc");
    }
}

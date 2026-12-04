//! Véhicules animés : le trafic simulé, rendu visible.
//!
//! La simulation (`sim_core::traffic`) décide *qui va où* ; ce module fait
//! rouler un échantillon de ces trajets sur la géométrie réelle des routes.
//! C'est de la présentation : rien ici ne revient dans la simulation.
//!
//! - **Voies** ([`LaneNetwork`]) : les rubans fusionnés de `roads`, avec la
//!   part prise par chaque carrefour. Un véhicule suit une voie, puis une
//!   courbe de raccord dans le carrefour, puis la voie suivante.
//! - **Conduite** : modèle IDM (distance de sécurité, accélération et freinage
//!   bornés), vitesse réduite dans les courbes, voie choisie selon le
//!   prochain virage.
//! - **Pose** : l'essieu avant suit la trajectoire, l'essieu arrière est tiré
//!   derrière lui ; la caisse prend donc les virages et les pentes comme une
//!   vraie voiture.
//!
//! Feux et priorités : lot suivant (les flux qui se coupent dans un carrefour
//! s'ignorent encore).

use std::collections::HashMap;
use std::sync::OnceLock;

use sim_core::{BuildingId, BuildingKind, SegmentId, World};

use crate::roads::{light, merge_with_pieces, road_network, Control, EndCap, Light, Path, Profile, CROSSING_GAP_M, CROSSING_WIDTH_M};
use crate::pedestrians::{CrossingTraffic, WalkNetwork};
use crate::scene::RoadStrip;
use crate::urban::UrbanMesh;

// --------------------------------------------------------------------- modèles

/// Niveaux de détail d'un modèle.
pub const LOD_COUNT: usize = 3;

/// Maillage d'un niveau : `hubs[i]` = moyeu (xyz) de la roue du sommet et
/// w = 0 carrosserie, 1 roue arrière, 2 roue avant (directrice).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VehicleMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub hubs: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
}

/// Un type de véhicule (avant vers +Z, origine au sol au milieu de
/// l'empattement).
#[derive(Clone, Debug)]
pub struct VehicleModel {
    pub name: &'static str,
    pub lods: [VehicleMesh; LOD_COUNT],
    pub wheelbase: f32,
    pub wheel_radius: f32,
    /// Porte-à-faux avant et arrière, depuis les essieux (m).
    pub front: f32,
    pub rear: f32,
    pub half_width: f32,
    /// Fréquence relative dans la circulation ordinaire.
    weight: u32,
}

impl VehicleModel {
    fn from_glb(name: &'static str, bytes: &[u8], weight: u32) -> Result<Self, String> {
        let gltf = gltf::Gltf::from_slice(bytes).map_err(|e| e.to_string())?;
        let blob = gltf.blob.as_deref();
        let mut lods: [VehicleMesh; LOD_COUNT] = Default::default();
        let (mut front_axle, mut rear_axle, mut radius) = (f32::MIN, f32::MAX, 0.0f32);
        for node in gltf.nodes() {
            let Some((lod, part)) = node.name().and_then(|n| n.strip_prefix("lod")).and_then(|n| n.split_once('_')) else { continue };
            let lod: usize = lod.parse().map_err(|_| "niveau illisible")?;
            let out = lods.get_mut(lod).ok_or("niveau inconnu")?;
            let hub = node.transform().decomposed().0;
            let wheel = part.starts_with("roue");
            let Some(mesh) = node.mesh() else { continue };
            for primitive in mesh.primitives() {
                let reader = primitive.reader(|b| match b.source() {
                    gltf::buffer::Source::Bin => blob,
                    gltf::buffer::Source::Uri(_) => None,
                });
                let base = out.positions.len() as u32;
                let positions: Vec<[f32; 3]> = reader.read_positions().ok_or("positions absentes")?.collect();
                out.normals.extend(reader.read_normals().ok_or("normales absentes")?);
                out.uvs.extend(reader.read_tex_coords(0).ok_or("uv absentes")?.into_f32());
                out.indices.extend(reader.read_indices().ok_or("indices absents")?.into_u32().map(|i| i + base));
                let kind = if !wheel {
                    0.0
                } else if hub[2] > 0.0 {
                    2.0
                } else {
                    1.0
                };
                for p in positions {
                    out.positions.push([p[0] + hub[0], p[1] + hub[1], p[2] + hub[2]]);
                    out.hubs.push(if wheel { [hub[0], hub[1], hub[2], kind] } else { [0.0; 4] });
                    if wheel && lod == 0 {
                        radius = radius.max(p[1].abs());
                    }
                }
            }
            if wheel {
                front_axle = front_axle.max(hub[2]);
                rear_axle = rear_axle.min(hub[2]);
            }
        }
        let body = &lods[0];
        if body.positions.is_empty() || radius <= 0.0 {
            return Err("modèle incomplet".into());
        }
        let extent = |axis: usize| {
            body.positions.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p[axis]), b.max(p[axis])))
        };
        let (z0, z1) = extent(2);
        Ok(Self {
            name,
            wheelbase: front_axle - rear_axle,
            wheel_radius: radius,
            front: z1 - front_axle,
            rear: rear_axle - z0,
            half_width: extent(0).1,
            lods,
            weight,
        })
    }

    /// Longueur hors tout (m).
    #[must_use]
    pub fn length(&self) -> f32 {
        self.front + self.wheelbase + self.rear
    }
}

/// Couches de texture, dans l'ordre des modèles (`fleet`).
pub const VEHICLE_NAMES: [&str; 13] = [
    "citadine", "compacte", "berline", "break", "coupe", "monospace", "suv", "tout_terrain", "pickup", "sportive", "taxi", "fourgon", "camion",
];
const VAN: usize = 11;
const TRUCK: usize = 12;

/// Modèles embarqués, chargés une fois.
///
/// # Panics
/// Si un `.glb` embarqué est illisible (erreur de build).
#[must_use]
pub fn fleet() -> &'static [VehicleModel] {
    static FLEET: OnceLock<Vec<VehicleModel>> = OnceLock::new();
    macro_rules! models {
        ($($name:literal => $weight:literal),* $(,)?) => {
            vec![$(($name, include_bytes!(concat!("../assets/vehicles/", $name, ".glb")).as_slice(), $weight)),*]
        };
    }
    FLEET.get_or_init(|| {
        models!(
            "citadine" => 14, "compacte" => 18, "berline" => 18, "break" => 10, "coupe" => 5, "monospace" => 8,
            "suv" => 12, "tout_terrain" => 3, "pickup" => 5, "sportive" => 1, "taxi" => 4, "fourgon" => 5, "camion" => 2,
        )
        .into_iter()
        .map(|(name, bytes, weight): (&'static str, &[u8], u32)| VehicleModel::from_glb(name, bytes, weight).unwrap_or_else(|e| panic!("{name} : {e}")))
        .collect()
    })
}

/// Teintes de carrosserie (sRGB) et leur fréquence.
const PAINTS: [([f32; 3], u32); 12] = [
    ([0.88, 0.88, 0.87], 24), // blanc
    ([0.10, 0.10, 0.11], 18), // noir
    ([0.40, 0.42, 0.44], 16), // gris
    ([0.68, 0.70, 0.71], 13), // argent
    ([0.16, 0.26, 0.46], 9),  // bleu
    ([0.52, 0.10, 0.10], 7),  // rouge
    ([0.14, 0.20, 0.30], 4),  // bleu nuit
    ([0.62, 0.56, 0.46], 3),  // sable
    ([0.20, 0.31, 0.24], 3),  // vert
    ([0.34, 0.20, 0.14], 2),  // brun
    ([0.78, 0.40, 0.10], 1),  // orange
    ([0.42, 0.60, 0.72], 2),  // bleu ciel
];

// ----------------------------------------------------------------------- voies

/// Un ruban ouvert à la circulation.
#[derive(Clone, Debug)]
struct Strip {
    path: Path,
    length: f32,
    /// Longueur prise par le carrefour à chaque bout (début, fin).
    core: [f32; 2],
    /// Début du bord droit de chaussée (après l'arrondi), pour un conducteur
    /// qui suit le sens `[retour, aller]`, à `[l'entrée, la sortie]`.
    curb: [[f32; 2]; 2],
    half: f32,
    speed: f32,
    open: bool,
    /// Centres des voies (décalage à droite du ruban), de la bordure vers
    /// l'axe, pour chaque sens : `[retour, aller]`.
    lanes: [Vec<f32>; 2],
    /// Entrée du carrefour à chaque bout (début, fin).
    ends: [Entry; 2],
}

/// Entrée d'un carrefour, pour qui y arrive.
#[derive(Clone, Copy, Debug, Default)]
struct Entry {
    /// Carrefour (0 : aucun, simple continuité).
    junction: u32,
    control: Control,
    /// Feux : groupe et graine.
    light: (u8, f32),
    /// Ligne d'arrêt : recul depuis la fin utile du tronçon (m).
    line: f32,
}

/// Un tronçon d'itinéraire : un ruban, dans un sens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Leg {
    strip: u32,
    forward: bool,
}

/// Voies de circulation de toute la ville.
#[derive(Clone, Debug, Default)]
pub struct LaneNetwork {
    strips: Vec<Strip>,
    /// Segment de la simulation → (ruban, même sens, abscisses de ses bouts).
    pieces: HashMap<u32, (u32, bool, f32, f32)>,
}

impl LaneNetwork {
    /// Voirie, voies et trottoirs, calculés ensemble.
    #[must_use]
    pub fn with_mesh(world: &World, strips: &[RoadStrip]) -> (UrbanMesh, Self, WalkNetwork) {
        let roads = road_network(world, strips);
        let lanes = Self::build(world, strips, &roads.strips, &roads.caps);
        let walks = WalkNetwork::build(&roads);
        (roads.mesh, lanes, walks)
    }

    fn build(world: &World, strips: &[RoadStrip], merged: &[RoadStrip], caps: &[[EndCap; 2]]) -> Self {
        // `scene::roads` suit l'ordre des segments ayant une polyligne.
        let segments: Vec<u32> = world
            .roads()
            .segments()
            .filter(|(id, s)| world.roads().segment_polyline(*id, s.curve.suggested_steps()).is_some())
            .map(|(id, _)| id.raw())
            .collect();
        let mut network = Self::default();
        for (index, ((strip, (_, pieces)), cap)) in merged.iter().zip(merge_with_pieces(strips)).zip(caps).enumerate() {
            let path = Path::new(&strip.points);
            let length = path.length();
            let profile = Profile::of(strip.spec);
            let mut lanes: [Vec<f32>; 2] = Default::default();
            for (o0, o1, forward) in profile.lanes() {
                lanes[usize::from(forward)].push((o0 + o1) * 0.5);
            }
            // De la bordure vers l'axe : la droite du conducteur d'abord.
            lanes[1].sort_by(|a, b| b.total_cmp(a));
            lanes[0].sort_by(f32::total_cmp);
            network.strips.push(Strip {
                length,
                core: [cap[0].core.min(length * 0.45), cap[1].core.min(length * 0.45)],
                // Gauche / droite du ruban → droite du conducteur.
                curb: [[cap[1].side[0], cap[0].side[0]], [cap[0].side[1], cap[1].side[1]]].map(|c| c.map(|x| x.min(length * 0.45))),
                half: profile.half_width(),
                speed: f32::from(strip.spec.speed_kph) / 3.6,
                open: strip.progress >= 1.0,
                lanes,
                ends: cap.map(|c| Entry {
                    junction: c.junction,
                    control: c.control,
                    light: c.light,
                    // Comme le marquage de `roads::road`.
                    line: if c.crossing { CROSSING_GAP_M + CROSSING_WIDTH_M + 0.45 } else { 0.6 },
                }),
                path,
            });
            let mut s = 0.0;
            for (k, forward) in pieces {
                let len = Path::new(&strips[k].points).length();
                if let Some(id) = segments.get(k) {
                    network.pieces.insert(*id, (index as u32, forward, s, s + len));
                }
                s += len;
            }
        }
        network
    }

    /// Itinéraire de la simulation → tronçons, ou `None` si une route manque.
    fn legs(&self, route: &[(SegmentId, bool)]) -> Option<Vec<Leg>> {
        let mut legs: Vec<Leg> = Vec::with_capacity(route.len());
        for (segment, along) in route {
            let &(strip, same, _, _) = self.pieces.get(&segment.raw())?;
            let leg = Leg { strip, forward: *along == same };
            let s = &self.strips[strip as usize];
            if !s.open || s.lanes[usize::from(leg.forward)].is_empty() {
                return None;
            }
            if legs.last() != Some(&leg) {
                legs.push(leg);
            }
        }
        Some(legs)
    }

    /// Distance le long du tronçon du point le plus proche de `p`, parmi la
    /// portion correspondant au segment.
    fn project(&self, segment: SegmentId, leg: Leg, p: [f32; 2]) -> f32 {
        let Some(&(_, _, s0, s1)) = self.pieces.get(&segment.raw()) else { return 0.0 };
        let strip = &self.strips[leg.strip as usize];
        let steps = ((s1 - s0) / 2.0).ceil().max(1.0) as usize;
        let mut best = (f32::MAX, s0);
        for k in 0..=steps {
            let s = s0 + (s1 - s0) * k as f32 / steps as f32;
            let (q, _) = strip.path.at(s);
            let d = (q[0] - p[0]).powi(2) + (q[2] - p[1]).powi(2);
            if d < best.0 {
                best = (d, s);
            }
        }
        if leg.forward { best.1 } else { strip.length - best.1 }
    }

    /// Point, normale droite du ruban et tangente de marche à la distance
    /// `d` du tronçon, au décalage `lat`.
    fn pose(&self, leg: Leg, d: f32, lat: f32) -> ([f32; 3], [f32; 2]) {
        let strip = &self.strips[leg.strip as usize];
        let s = if leg.forward { d } else { strip.length - d };
        let (p, n) = strip.path.at(s);
        let t = if leg.forward { [n[1], -n[0]] } else { [-n[1], n[0]] };
        ([p[0] + n[0] * lat, p[1], p[2] + n[1] * lat], t)
    }

    fn lanes(&self, leg: Leg) -> &[f32] {
        &self.strips[leg.strip as usize].lanes[usize::from(leg.forward)]
    }

    /// Entrée du carrefour au bout du tronçon.
    fn entry(&self, leg: Leg) -> &Entry {
        &self.strips[leg.strip as usize].ends[usize::from(leg.forward)]
    }

    /// Début et fin utiles du tronçon (hors carrefours).
    fn range(&self, leg: Leg) -> (f32, f32) {
        let s = &self.strips[leg.strip as usize];
        if leg.forward { (s.core[0], s.length - s.core[1]) } else { (s.core[1], s.length - s.core[0]) }
    }

    /// Angle du virage (rad, positif à droite) entre la fin d'un tronçon et
    /// le début du suivant.
    fn turn(&self, a: Leg, b: Leg) -> f32 {
        let (_, ta) = self.pose(a, self.range(a).1, 0.0);
        let (_, tb) = self.pose(b, self.range(b).0, 0.0);
        // Y vers le haut : la droite de d est (-dz, dx).
        let side = -ta[1] * tb[0] + ta[0] * tb[1];
        side.atan2(ta[0] * tb[0] + ta[1] * tb[1])
    }

    /// Vitesse confortable à la distance `d` (courbure locale).
    fn curve_speed(&self, leg: Leg, d: f32) -> f32 {
        let strip = &self.strips[leg.strip as usize];
        let (_, t0) = self.pose(leg, (d - 4.0).max(0.0), 0.0);
        let (_, t1) = self.pose(leg, (d + 4.0).min(strip.length), 0.0);
        let angle = (t0[0] * t1[1] - t0[1] * t1[0]).abs().min(1.0).asin();
        if angle < 0.01 { strip.speed } else { (LATERAL_ACC * 8.0 / angle).sqrt().min(strip.speed) }
    }
}

/// Accélération latérale acceptée en virage (m/s²).
const LATERAL_ACC: f32 = 2.6;

// ------------------------------------------------------------------- véhicules

/// Véhicule qui s'insère : distance restante, longueur derrière l'origine, vitesse.
type Merging = (f32, f32, f32);

/// Raccord dans un carrefour : tout droit jusqu'à l'arrondi de bordure, une
/// courbe, puis tout droit dans la nouvelle voie. Polyligne à abscisses.
#[derive(Clone, Debug, PartialEq)]
struct Connector {
    points: Vec<([f32; 3], f32)>,
    length: f32,
    speed: f32,
}

impl Connector {
    /// `lead` : points avant la courbe ; `tail` : points après elle.
    fn new(lead: &[[f32; 3]], t0: [f32; 2], t1: [f32; 2], tail: &[[f32; 3]]) -> Self {
        let (p0, p1) = (lead[lead.len() - 1], tail[0]);
        let dist = ((p1[0] - p0[0]).powi(2) + (p1[2] - p0[2]).powi(2)).sqrt();
        let angle = (t0[0] * t1[0] + t0[1] * t1[1]).clamp(-1.0, 1.0).acos();
        // Poignées d'un arc de cercle de même angle.
        let k = if angle > 0.05 { (4.0 / 3.0 * (angle / 4.0).tan() / (2.0 * (angle / 2.0).sin())).min(0.9) } else { 1.0 / 3.0 };
        let h = dist * k;
        let p = [
            p0,
            [p0[0] + t0[0] * h, p0[1] + (p1[1] - p0[1]) * 0.33, p0[2] + t0[1] * h],
            [p1[0] - t1[0] * h, p0[1] + (p1[1] - p0[1]) * 0.67, p1[2] - t1[1] * h],
            p1,
        ];
        let mut points: Vec<([f32; 3], f32)> = Vec::with_capacity(lead.len() + tail.len() + 15);
        let mut push = |q: [f32; 3]| {
            let s = points.last().map_or(0.0, |(l, s)| s + ((q[0] - l[0]).powi(2) + (q[2] - l[2]).powi(2)).sqrt());
            points.push((q, s));
            s
        };
        let mut start = 0.0;
        for q in lead {
            start = push(*q);
        }
        let mut end = start;
        for i in 1..16 {
            let t = i as f32 / 16.0;
            let u = 1.0 - t;
            let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            let mut q = [0.0; 3];
            for (p, w) in p.iter().zip(w) {
                for (a, b) in q.iter_mut().zip(p) {
                    *a += b * w;
                }
            }
            end = push(q);
        }
        for q in tail {
            push(*q);
        }
        let length = points[points.len() - 1].1.max(0.1);
        let radius = (end - start).max(0.5) / angle.max(1e-3);
        Self { points, length, speed: (LATERAL_ACC * radius).sqrt().max(2.5) }
    }

    /// Point à la distance `d`.
    fn at(&self, d: f32) -> [f32; 3] {
        let i = self.points.partition_point(|(_, s)| *s < d).clamp(1, self.points.len() - 1);
        let ((a, sa), (b, sb)) = (self.points[i - 1], self.points[i]);
        let t = ((d - sa) / (sb - sa).max(1e-4)).clamp(0.0, 1.0);
        [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
    }
}

/// Clé d'une file : voie d'un tronçon, ou raccord de carrefour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Track {
    Lane(Leg, u8),
    Connector(Leg, Leg, u8, u8),
}

/// Un véhicule en circulation.
#[derive(Clone, Debug)]
pub struct Vehicle {
    pub model: usize,
    /// Teinte de carrosserie (sRGB).
    pub paint: [f32; 3],
    /// Itinéraire d'origine : permet de se retrouver si la voirie change.
    route: Vec<(SegmentId, bool)>,
    legs: Vec<Leg>,
    leg: usize,
    connector: Option<Connector>,
    /// Distance de l'essieu avant le long du tronçon (ou du raccord).
    d: f32,
    end: f32,
    lane: u8,
    next_lane: u8,
    lat: f32,
    /// Préférence de voie (aucun virage en vue).
    habit: u8,
    /// Allure propre au conducteur (± 10 %).
    pace: f32,
    speed: f32,
    braking: bool,
    /// Essieux (m).
    front: [f32; 3],
    back: [f32; 3],
    roll: f32,
    /// Apparition / disparition (0..1).
    scale: f32,
    leaving: bool,
    stuck: f32,
    /// Arrêt marqué au stop de ce tronçon.
    halted: bool,
    /// Numéro unique (suivi d'une image à l'autre, dans les tests).
    #[cfg_attr(not(test), allow(dead_code))]
    serial: u32,
}

/// Ce qu'il faut pour dessiner un véhicule.
#[derive(Clone, Copy, Debug)]
pub struct VehiclePose {
    /// Milieu de l'empattement, au sol.
    pub position: [f32; 3],
    /// Direction de marche (unitaire, pente comprise).
    pub direction: [f32; 3],
    pub scale: f32,
    /// Angle des roues (rad) et braquage (rad, positif à droite).
    pub roll: f32,
    pub steer: f32,
    pub braking: bool,
}

impl Vehicle {
    /// Pose courante.
    #[must_use]
    pub fn pose(&self, network: &LaneNetwork) -> VehiclePose {
        let d = sub(self.front, self.back);
        let direction = normalize(d);
        let t = self.tangent(network);
        let flat = normalize([d[0], 0.0, d[2]]);
        let steer = (-flat[2] * t[0] + flat[0] * t[1]).atan2(flat[0] * t[0] + flat[2] * t[1]).clamp(-0.6, 0.6);
        VehiclePose {
            position: [(self.front[0] + self.back[0]) * 0.5, (self.front[1] + self.back[1]) * 0.5, (self.front[2] + self.back[2]) * 0.5],
            direction,
            scale: self.scale,
            roll: self.roll,
            steer,
            braking: self.braking,
        }
    }

    fn tangent(&self, network: &LaneNetwork) -> [f32; 2] {
        match &self.connector {
            Some(c) => {
                let d = self.d.clamp(0.0, (c.length - 0.3).max(0.0));
                let (a, b) = (c.at(d), c.at(d + 0.3));
                let v = normalize([b[0] - a[0], 0.0, b[2] - a[2]]);
                [v[0], v[2]]
            }
            None => network.pose(self.legs[self.leg], self.d, 0.0).1,
        }
    }

    fn track(&self) -> Track {
        let leg = self.legs[self.leg];
        match self.connector {
            Some(_) => Track::Connector(leg, self.legs[self.leg + 1], self.lane, self.next_lane),
            None => Track::Lane(leg, self.lane),
        }
    }
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l < 1e-6 { [0.0, 0.0, 1.0] } else { [v[0] / l, v[1] / l, v[2] / l] }
}

/// Conduite (IDM).
const ACCEL: f32 = 1.9;
const BRAKE: f32 = 2.6;
const HEADWAY_S: f32 = 1.2;
const MIN_GAP_M: f32 = 2.0;
/// Regard vers l'avant, au-delà du tronçon courant (m).
const LOOK_AHEAD_M: f32 = 60.0;
/// Pas de simulation au plus (s).
const MAX_STEP_S: f32 = 0.06;
/// Part des véhicules de l'heure de pointe visibles en même temps (‰).
const VISIBLE_PERMILLE: f32 = 260.0;

/// Un passage piéton devant un véhicule.
#[derive(Clone, Copy, Debug)]
struct ZebraAhead {
    id: usize,
    /// Distance de l'avant au début du passage.
    gap: f32,
    /// Longueur du passage le long de la voie.
    span: f32,
    /// Position latérale du véhicule quand il y sera.
    lat: f32,
}

/// Attente à un stop ou un cédez-le-passage après laquelle on s'engage
/// quand même (s).
const GIVE_UP_YIELD_S: f32 = 20.0;
/// Créneau demandé devant un véhicule prioritaire (s).
const GAP_S: f32 = 3.0;

/// Un véhicule autour d'un carrefour.
#[derive(Clone, Copy, Debug)]
struct Approach {
    vehicle: usize,
    /// Tronçon d'où il arrive.
    from: Leg,
    control: Control,
    light_group: u8,
    /// Dans le carrefour (sur un raccord), ou temps avant d'y entrer (s).
    inside: bool,
    eta: f32,
}

/// À qui céder.
#[derive(Clone, Copy, Debug)]
enum Yield {
    /// Axe prioritaire : à qui est entré depuis une branche secondaire.
    InJunctionFromMinor,
    /// Feu vert : à qui est encore dedans, venu de l'autre axe.
    InJunctionCrossAxis(u8),
    /// Stop, cédez-le-passage : à tous ceux qui sont dedans, et aux
    /// prioritaires qui arrivent.
    Everyone,
}

/// Temps pour parcourir `d` mètres depuis la vitesse `v`, en accélérant
/// (un véhicule arrêté tout près repart vite).
fn arrival_s(d: f32, v: f32) -> f32 {
    (-v + (v * v + 2.0 * ACCEL * d).sqrt()) / ACCEL
}

/// Faut-il attendre avant d'entrer dans le carrefour `junction` ?
fn conflict(junctions: &HashMap<u32, Vec<Approach>>, junction: u32, me: usize, from: Leg, rule: Yield) -> bool {
    junctions.get(&junction).into_iter().flatten().any(|a| {
        if a.vehicle == me || a.from == from {
            return false;
        }
        match rule {
            Yield::InJunctionFromMinor => a.inside && matches!(a.control, Control::Stop | Control::GiveWay),
            Yield::InJunctionCrossAxis(group) => a.inside && (a.control != Control::Lights || a.light_group != group),
            Yield::Everyone => a.inside || (a.control == Control::Priority && a.eta < GAP_S),
        }
    })
}

/// Attente au bord d'un passage après laquelle une voiture passe (s).
const TURN_S: f32 = 6.0;

/// Distance pour s'arrêter sans brusquer (réaction comprise), marge
/// comprise : plus près, un piéton n'oserait pas s'engager (m).
fn stopping_m(speed: f32) -> f32 {
    speed * speed / (2.0 * 3.5) + speed * 0.5 + 2.0
}

/// Activité de la circulation selon l'heure (1 = pointe).
#[must_use]
pub fn activity(hour: f32) -> f32 {
    let bump = |center: f32, width: f32| {
        let mut d = (hour - center).abs();
        d = d.min(24.0 - d);
        (-(d / width).powi(2)).exp()
    };
    (0.12 + 0.42 * bump(13.0, 5.0) + 0.75 * bump(8.0, 1.6) + 0.8 * bump(17.8, 2.0)).min(1.0)
}

/// Toute la circulation visible.
#[derive(Clone, Debug)]
pub struct TrafficView {
    network: LaneNetwork,
    vehicles: Vec<Vehicle>,
    seed: u64,
    spawn_credit: f32,
    /// Villes déjà animées : la première fois, la rue est déjà peuplée.
    populated: bool,
    /// Nombre maximal de véhicules (préréglage graphique).
    pub limit: usize,
    /// Génération de trafic et cumul des poids des trajets.
    generation: u32,
    cumulative: Vec<u64>,
    shops: Vec<BuildingId>,
    factories: Vec<BuildingId>,
    /// Passages piétons de chaque ruban (abscisses) : on n'y naît ni ne s'y gare.
    zebras: HashMap<u32, Vec<[f32; 2]>>,
    /// Horloge des feux (s de jeu), partagée avec leur dessin.
    clock: f32,
    serials: u32,
}

impl Vehicle {
    /// Vitesse (m/s).
    #[must_use]
    pub fn speed(&self) -> f32 {
        self.speed
    }
}

impl Default for TrafficView {
    fn default() -> Self {
        Self {
            network: LaneNetwork::default(),
            vehicles: Vec::new(),
            seed: 0x5EED_CA25,
            spawn_credit: 0.0,
            populated: false,
            limit: 1_200,
            generation: u32::MAX,
            cumulative: Vec::new(),
            shops: Vec::new(),
            factories: Vec::new(),
            zebras: HashMap::new(),
            clock: 0.0,
            serials: 0,
        }
    }
}

impl TrafficView {
    #[must_use]
    pub fn vehicles(&self) -> &[Vehicle] {
        &self.vehicles
    }

    #[must_use]
    pub fn network(&self) -> &LaneNetwork {
        &self.network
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

    fn weighted(&mut self, weights: &[u32]) -> usize {
        let total: u64 = weights.iter().map(|w| u64::from(*w)).sum();
        let mut roll = self.random() % total.max(1);
        for (i, w) in weights.iter().enumerate() {
            if roll < u64::from(*w) {
                return i;
            }
            roll -= u64::from(*w);
        }
        0
    }

    /// Nouvelle voirie : les véhicules se replacent sur leur itinéraire ; ceux
    /// dont la route a disparu (ou a bougé) s'en vont.
    pub fn set_network(&mut self, network: LaneNetwork) {
        self.network = network;
        let network = &self.network;
        self.vehicles.retain_mut(|v| {
            let Some(legs) = network.legs(&v.route) else { return false };
            let mut best = (f32::MAX, 0usize, 0.0f32);
            for (segment, along) in &v.route {
                let Some(&(strip, same, _, _)) = network.pieces.get(&segment.raw()) else { return false };
                let leg = Leg { strip, forward: *along == same };
                let Some(k) = legs.iter().position(|l| *l == leg) else { continue };
                let d = network.project(*segment, leg, [v.front[0], v.front[2]]);
                let (p, _) = network.pose(leg, d, v.lat);
                let gap = (p[0] - v.front[0]).powi(2) + (p[2] - v.front[2]).powi(2);
                if gap < best.0 {
                    best = (gap, k, d);
                }
            }
            if best.0 > 9.0 {
                return false;
            }
            let last = legs.len() - 1;
            let end = network.project(v.route[v.route.len() - 1].0, legs[last], [v.front[0], v.front[2]]);
            (v.legs, v.leg, v.d, v.connector) = (legs, best.1, best.2, None);
            v.lane = v.lane.min(network.lanes(v.legs[v.leg]).len().saturating_sub(1) as u8);
            if v.leg == last {
                v.end = v.end.max(end).min(network.range(v.legs[last]).1);
            }
            true
        });
    }

    /// Trajets et destinations, d'après le dernier balayage de la simulation.
    fn refresh_trips(&mut self, world: &World) {
        let traffic = world.traffic();
        if traffic.generation() == self.generation {
            return;
        }
        self.generation = traffic.generation();
        self.cumulative.clear();
        let mut sum = 0;
        for trip in traffic.trips() {
            sum += u64::from(trip.vehicles);
            self.cumulative.push(sum);
        }
        let of = |kind| world.buildings().iter().filter(|(_, b)| b.kind == kind && b.complete).map(|(id, _)| id).collect();
        self.shops = of(BuildingKind::Shop);
        self.factories = of(BuildingKind::Factory);
    }

    /// Véhicules visés à cette heure.
    #[must_use]
    pub fn target(&self, hour: f32) -> usize {
        let total = self.cumulative.last().copied().unwrap_or(0) as f32;
        ((total * VISIBLE_PERMILLE / 1000.0 * activity(hour)) as usize).min(self.limit)
    }

    /// Horloge des feux (s) : `shaders/urban.wesl` la reçoit pour les dessiner.
    #[must_use]
    pub fn clock(&self) -> f32 {
        self.clock
    }

    /// Avance de `dt` secondes de jeu, sans piétons.
    pub fn step(&mut self, world: &World, hour: f32, dt: f32) {
        self.step_with(world, hour, dt, &mut []);
    }

    /// Avance de `dt` secondes de jeu. Cède le passage aux piétons engagés
    /// (`crossings[..].busy`) et dit où une voiture ne pourrait plus
    /// s'arrêter (`crossings[..].danger`).
    pub fn step_with(&mut self, world: &World, hour: f32, dt: f32, crossings: &mut [CrossingTraffic]) {
        // Avant les apparitions : personne ne naît sur un passage.
        let mut by_strip: HashMap<u32, Vec<usize>> = HashMap::new();
        self.zebras.clear();
        for (i, c) in crossings.iter().enumerate() {
            // Voirie et trottoirs viennent du même calcul ; par prudence,
            // un passage d'une autre voirie est ignoré.
            if self.network.strips.get(c.strip as usize).is_some_and(|s| c.s[1] <= s.length + 0.5) {
                by_strip.entry(c.strip).or_default().push(i);
                self.zebras.entry(c.strip).or_default().push(c.s);
            }
        }
        self.refresh_trips(world);
        let target = self.target(hour);
        if !self.populated && target > 0 {
            self.populated = true;
            for _ in 0..target {
                self.spawn(world, hour, true);
            }
        }
        if dt <= 0.0 {
            return;
        }
        if self.vehicles.len() < target {
            // La circulation rejoint sa cible en une dizaine de secondes.
            self.spawn_credit = (self.spawn_credit + dt * ((target - self.vehicles.len()) as f32 * 0.12).max(0.5)).min(8.0);
            while self.spawn_credit >= 1.0 {
                self.spawn_credit -= 1.0;
                self.spawn(world, hour, false);
            }
        }
        let steps = (dt / MAX_STEP_S).ceil().clamp(1.0, 8.0);
        let h = (dt / steps).min(MAX_STEP_S);
        for _ in 0..steps as u32 {
            self.drive(h, crossings, &by_strip);
            // Un cycle suffit : l'horloge reste précise.
            self.clock = (self.clock + h) % (crate::roads::LIGHT_CYCLE_S * 1_000.0);
        }
        self.publish_walk(crossings);
    }

    /// Feux seuls, sans voitures (véhicules désactivés) : l'horloge avance
    /// et les piétons gardent leur vert.
    pub fn step_signals(&mut self, dt: f32, crossings: &mut [CrossingTraffic]) {
        self.clock = (self.clock + dt) % (crate::roads::LIGHT_CYCLE_S * 1_000.0);
        self.publish_walk(crossings);
    }

    /// Vert piéton : le rouge des voitures du bras traversé.
    fn publish_walk(&self, crossings: &mut [CrossingTraffic]) {
        for c in crossings.iter_mut() {
            c.walk_s = c.signal.map_or(0.0, |signal| crate::roads::red_left_s(self.clock, signal));
        }
    }

    /// Ni départ ni arrêt sur un passage piéton : tout le véhicule juste
    /// avant, ou juste après, sans sortir de `[lo, hi]` (la partie utile de
    /// la voie). `None` si ni l'un ni l'autre n'y tient.
    fn off_zebra(&self, leg: Leg, d: f32, length: f32, lo: f32, hi: f32) -> Option<f32> {
        let total = self.network.strips[leg.strip as usize].length;
        let mut d = d;
        for z in self.zebras.get(&leg.strip).into_iter().flatten() {
            let (z0, z1) = if leg.forward { (z[0], z[1]) } else { (total - z[1], total - z[0]) };
            // `d` est l'essieu avant ; avec toute la longueur, on est large.
            let (before, after) = (z0 - 1.0 - length, z1 + length);
            if d > before && d < after {
                let fits = |x: f32| (lo..=hi).contains(&x);
                d = match (fits(before), fits(after)) {
                    (true, true) => if d - before < after - d { before } else { after },
                    (true, false) => before,
                    (false, true) => after,
                    (false, false) => return None,
                };
            }
        }
        Some(d)
    }

    /// Met un véhicule en circulation sur un trajet tiré au sort.
    fn spawn(&mut self, world: &World, hour: f32, anywhere: bool) {
        let Some(total) = self.cumulative.last().copied().filter(|t| *t > 0) else { return };
        let freight = !self.shops.is_empty() && !self.factories.is_empty() && self.unit() < 0.06;
        let (from, to, route) = if freight {
            // Livraison : d'une usine à un commerce, ou retour.
            let (i, j) = (self.random(), self.random());
            let f = self.factories[(i % self.factories.len() as u64) as usize];
            let s = self.shops[(j % self.shops.len() as u64) as usize];
            let (a, b) = if self.unit() < 0.5 { (f, s) } else { (s, f) };
            (a, b, None)
        } else {
            let roll = self.random() % total;
            let index = self.cumulative.partition_point(|c| *c <= roll);
            let Some(trip) = world.traffic().trips().get(index) else { return };
            // Matin : surtout vers le travail ; soir : surtout le retour.
            let home_bound = if hour < 11.0 { 0.15 } else if hour < 15.0 { 0.5 } else { 0.85 };
            if self.unit() < home_bound { (trip.work, trip.home, None) } else { (trip.home, trip.work, Some(trip.route.clone())) }
        };
        let route = route.or_else(|| sim_core::traffic::route(world.roads(), world.lots(), world.buildings(), from, to, world.current_tick()));
        let Some(mut route) = route else { return };
        let lot = |id: BuildingId| world.buildings().get(id).and_then(|b| world.lots().at(b.tile)).map(|l| [l.center.x.to_f32(), l.center.y.to_f32()]);
        let (Some(a), Some(b)) = (lot(from), lot(to)) else { return };
        if let [(segment, along)] = route.as_mut_slice() {
            // Même rue : le sens dépend des positions.
            let Some(&(strip, same, _, _)) = self.network.pieces.get(&segment.raw()) else { return };
            let leg = Leg { strip, forward: *along == same };
            if self.network.project(*segment, leg, a) > self.network.project(*segment, leg, b) {
                *along = !*along;
            }
        }
        let Some(legs) = self.network.legs(&route) else { return };
        let (Some(first), Some(last)) = (legs.first().copied(), legs.last().copied()) else { return };
        let start = self.network.project(route[0].0, first, a);
        let end = self.network.project(route[route.len() - 1].0, last, b);
        let (r0, r1) = self.network.range(first);
        let (e0, e1) = self.network.range(last);
        let length = fleet().iter().map(VehicleModel::length).fold(4.5, f32::max);
        let (e0, e1) = (e0.min(e1), e1.max(e0));
        let Some(end) = self.off_zebra(last, end.clamp(e0, e1), length, e0, e1) else { return };
        let r1 = (r1 - 1.0).max(r0);
        let Some(mut d) = self.off_zebra(first, start.clamp(r0, r1), length, r0, r1) else { return };
        if legs.len() == 1 && end - d < 12.0 {
            return;
        }
        let mut leg = 0;
        if anywhere {
            // Répartit les véhicules le long de leur trajet.
            leg = (self.random() % legs.len() as u64) as usize;
            let (a, b) = self.network.range(legs[leg]);
            let lo = if leg == 0 { d } else { a };
            let hi = if leg + 1 == legs.len() { end } else { b };
            if hi - lo < 6.0 {
                return;
            }
            let at = lo + (hi - lo) * self.unit() * 0.9;
            let Some(at) = self.off_zebra(legs[leg], at, length, lo, hi) else { return };
            d = at;
        }
        let model = if freight {
            if self.unit() < 0.6 { TRUCK } else { VAN }
        } else {
            let weights: Vec<u32> = fleet().iter().enumerate().map(|(i, m)| if i == TRUCK { 0 } else { m.weight }).collect();
            self.weighted(&weights)
        };
        let paint = if model == TRUCK || (model == VAN && self.unit() < 0.7) {
            PAINTS[0].0
        } else {
            PAINTS[self.weighted(&PAINTS.map(|p| p.1))].0
        };
        let lanes = self.network.lanes(legs[leg]).len() as u8;
        let habit = (self.random() % 8) as u8;
        let lane = if anywhere { habit % lanes.max(1) } else { 0 };
        // Place libre ?
        let length = fleet()[model].length();
        let key = Track::Lane(legs[leg], lane);
        if self.vehicles.iter().any(|v| v.track() == key && (v.d - d).abs() < length + 6.0) {
            return;
        }
        let strip = &self.network.strips[legs[leg].strip as usize];
        let side = if legs[leg].forward { 1.0 } else { -1.0 };
        // Au départ, le véhicule quitte le bord de la chaussée.
        let lat = if anywhere { self.network.lanes(legs[leg])[lane as usize] } else { side * (strip.half - 0.9) };
        // Lancé, mais de quoi s'arrêter avant la prochaine ligne d'arrêt.
        let cruise = if anywhere {
            let line = self.network.range(legs[leg]).1 - self.network.entry(legs[leg]).line - d - fleet()[model].front;
            let room = if leg + 1 < legs.len() { line.max(0.0) } else { f32::MAX };
            (strip.speed * 0.7).min((2.0 * BRAKE * 0.6 * room).sqrt())
        } else {
            0.0
        };
        let (front, t) = self.network.pose(legs[leg], d, lat);
        let wheelbase = fleet()[model].wheelbase;
        let back = [front[0] - t[0] * wheelbase, front[1], front[2] - t[1] * wheelbase];
        let pace = 0.88 + 0.2 * self.unit();
        self.serials = self.serials.wrapping_add(1);
        self.vehicles.push(Vehicle {
            model,
            paint,
            route,
            legs,
            leg,
            connector: None,
            d,
            end,
            lane,
            next_lane: 0,
            lat,
            habit,
            pace,
            speed: cruise,
            braking: false,
            front,
            back,
            roll: 0.0,
            scale: if anywhere { 1.0 } else { 0.0 },
            leaving: false,
            stuck: 0.0,
            halted: false,
            serial: self.serials,
        });
    }

    /// Véhicules autour de chaque carrefour : dedans, ou qui arrivent par un
    /// axe prioritaire.
    fn junction_traffic(&self) -> HashMap<u32, Vec<Approach>> {
        let network = &self.network;
        let models = fleet();
        let mut out: HashMap<u32, Vec<Approach>> = HashMap::new();
        for (k, v) in self.vehicles.iter().enumerate() {
            let mut push = |junction: u32, from: Leg, inside: bool, eta: f32| {
                let entry = network.entry(from);
                out.entry(junction).or_default().push(Approach { vehicle: k, from, control: entry.control, light_group: entry.light.0, inside, eta });
            };
            // Dedans : le carrefour au bout du tronçon qu'on quitte.
            let mut leg = v.leg;
            let mut ahead = match &v.connector {
                Some(c) => {
                    push(network.entry(v.legs[leg]).junction, v.legs[leg], true, 0.0);
                    leg += 1;
                    let n = v.legs[leg];
                    c.length - v.d + network.range(n).1 - network.range(n).0
                }
                None => network.range(v.legs[leg]).1 - v.d - models[v.model].front,
            };
            // Puis le premier carrefour devant, à travers les simples
            // continuités, s'il est proche.
            while ahead < 45.0 && leg + 1 < v.legs.len() {
                let from = v.legs[leg];
                let entry = network.entry(from);
                if entry.junction != 0 {
                    push(entry.junction, from, false, arrival_s(ahead.max(0.0), v.speed));
                    break;
                }
                leg += 1;
                let n = v.legs[leg];
                ahead += network.range(n).1 - network.range(n).0;
            }
        }
        out
    }

    /// Passages devant l'avant du véhicule.
    fn crossings_ahead(&self, v: &Vehicle, by_strip: &HashMap<u32, Vec<usize>>, crossings: &[CrossingTraffic]) -> Vec<ZebraAhead> {
        let network = &self.network;
        let m = &fleet()[v.model];
        let mut out = Vec::new();
        let mut on_leg = |leg: Leg, offset: f32, lat: f32, from: f32| {
            let length = network.strips[leg.strip as usize].length;
            for &id in by_strip.get(&leg.strip).into_iter().flatten() {
                let c = &crossings[id];
                let d0 = if leg.forward { c.s[0] } else { length - c.s[1] };
                if d0 + 0.5 >= from {
                    out.push(ZebraAhead { id, gap: offset + d0, span: c.s[1] - c.s[0], lat });
                }
            }
        };
        let leg = v.legs[v.leg];
        let next = v.legs.get(v.leg + 1).copied();
        match &v.connector {
            Some(c) => {
                // L'arrière peut encore être sur le passage qu'on quitte.
                let exit = network.range(leg).1;
                on_leg(leg, -(exit + v.d + m.front), v.lat, exit - 6.0);
                if let Some(n) = next {
                    let start = network.range(n).0;
                    let lat = network.lanes(n).get(v.next_lane as usize).copied().unwrap_or(0.0);
                    on_leg(n, c.length - v.d - m.front - start, lat, start);
                }
            }
            None => {
                let nose = v.d + m.front;
                // Ceux qu'on a déjà passés ne comptent plus (l'arrière y est encore).
                on_leg(leg, -nose, v.lat, v.d - m.wheelbase - m.rear - 3.5);
                let exit = network.range(leg).1;
                if let Some(n) = next.filter(|_| exit - nose < 30.0) {
                    let start = network.range(n).0;
                    let (p, _) = network.pose(leg, exit, 0.0);
                    let (q, _) = network.pose(n, start, 0.0);
                    let hop = ((p[0] - q[0]).powi(2) + (p[2] - q[2]).powi(2)).sqrt();
                    let lat = network.lanes(n).get(v.next_lane as usize).copied().unwrap_or(0.0);
                    on_leg(n, exit - nose + hop - start, lat, start);
                }
            }
        }
        out
    }

    /// Un pas de conduite.
    #[allow(clippy::too_many_lines)]
    fn drive(&mut self, dt: f32, crossings: &mut [CrossingTraffic], by_strip: &HashMap<u32, Vec<usize>>) {
        let models = fleet();
        // Passages : qui doit s'arrêter, et où une voiture ne le pourrait plus.
        let ahead_of: Vec<Vec<ZebraAhead>> =
            if by_strip.is_empty() { Vec::new() } else { self.vehicles.iter().map(|v| self.crossings_ahead(v, by_strip, crossings)).collect() };
        // Qui s'arrête pour quel passage (décidé plus bas).
        let mut yielding: Vec<(usize, usize)> = Vec::new();
        let junctions = self.junction_traffic();
        let clock = self.clock;
        let network = &self.network;
        // Files : véhicules de chaque voie, triés par position.
        let mut queues: HashMap<Track, Vec<(f32, f32, f32)>> = HashMap::with_capacity(self.vehicles.len());
        for v in &self.vehicles {
            // (avant, arrière, vitesse) le long de la file.
            let m = &models[v.model];
            queues.entry(v.track()).or_default().push((v.d + m.front, v.d - m.wheelbase - m.rear, v.speed));
        }
        for q in queues.values_mut() {
            q.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        // Insertions : véhicules des raccords qui mènent à une même voie, avec
        // la distance qui leur reste. Le plus proche de la voie passe devant.
        let mut merges: HashMap<(Leg, u8), Vec<Merging>> = HashMap::new();
        for v in &self.vehicles {
            if let (Some(c), Some(n)) = (&v.connector, v.legs.get(v.leg + 1)) {
                let m = &models[v.model];
                merges.entry((*n, v.next_lane)).or_default().push((c.length - v.d, m.wheelbase + m.rear, v.speed));
            }
        }
        // Premier véhicule devant `d` (son arrière, sa vitesse).
        let ahead = |track: &Track, d: f32| -> Option<(f32, f32)> {
            let q = queues.get(track)?;
            let i = q.partition_point(|e| e.0 <= d + 1e-3);
            q.get(i).map(|e| (e.1, e.2))
        };
        for (k, v) in self.vehicles.iter_mut().enumerate() {
            let m = &models[v.model];
            let leg = v.legs[v.leg];
            let nose = v.d + m.front;
            let final_leg = v.leg + 1 == v.legs.len();
            let next = v.legs.get(v.leg + 1).copied();

            // --- vitesse visée
            let mut limit;
            let stop_at; // distance restante avant une fin de course
            let mut leader = ahead(&v.track(), nose).map(|(rear, s)| (rear - nose, s));
            if let Some(c) = &v.connector {
                limit = c.speed.min(network.strips[leg.strip as usize].speed) * v.pace;
                stop_at = f32::MAX;
                if let Some(n) = next {
                    let mine = c.length - v.d;
                    for &(left, tail, s) in merges.get(&(n, v.next_lane)).into_iter().flatten() {
                        if left < mine - 1e-3 {
                            let gap = mine - left - tail - m.front;
                            if leader.is_none_or(|(g, _)| gap < g) {
                                leader = Some((gap, s));
                            }
                        }
                    }
                    if leader.is_none() {
                        let start = network.range(n).0;
                        leader = ahead(&Track::Lane(n, v.next_lane), start - 1.0).map(|(rear, s)| (c.length - v.d + rear - start - m.front, s));
                    }
                }
            } else {
                let strip = &network.strips[leg.strip as usize];
                limit = strip.speed.min(network.curve_speed(leg, v.d)).min(network.curve_speed(leg, v.d + v.speed * 1.2 + 4.0)) * v.pace;
                let exit = network.range(leg).1;
                if final_leg {
                    stop_at = v.end - v.d;
                } else {
                    stop_at = f32::MAX;
                    if let Some(n) = next {
                        // Ralentir pour le virage.
                        let angle = network.turn(leg, n).abs();
                        if angle > 0.15 {
                            let reach = (network.strips[leg.strip as usize].half + network.strips[n.strip as usize].half + 4.0).max(6.0);
                            let turn_speed = (LATERAL_ACC * reach / angle).sqrt().max(3.0);
                            let room = (exit - v.d).max(0.0);
                            limit = limit.min((turn_speed * turn_speed + 2.0 * BRAKE * 0.7 * room).sqrt());
                        }
                        if leader.is_none() && exit - v.d < LOOK_AHEAD_M {
                            let target = v.next_lane.min(network.lanes(n).len().saturating_sub(1) as u8);
                            leader = ahead(&Track::Connector(leg, n, v.lane, target), 0.0)
                                .map(|(rear, s)| (exit - nose + rear, s))
                                .or_else(|| {
                                    let start = network.range(n).0;
                                    let (p, _) = network.pose(leg, exit, 0.0);
                                    let (q, _) = network.pose(n, start, 0.0);
                                    let hop = ((p[0] - q[0]).powi(2) + (p[2] - q[2]).powi(2)).sqrt();
                                    ahead(&Track::Lane(n, target), start - 1.0).map(|(rear, s)| (exit - nose + hop + rear - start, s))
                                });
                        }
                    }
                }
            }
            if stop_at < f32::MAX {
                limit = limit.min((2.0 * BRAKE * 0.6 * stop_at.max(0.0)).sqrt() + 0.15);
            }
            // Feux, stop, cédez-le-passage aux entrées des carrefours à venir :
            // celle du tronçon (ou du suivant, depuis un raccord), et celle
            // d'après si elle est proche.
            let mut lines: Vec<(Leg, f32, bool)> = Vec::with_capacity(2);
            {
                // (tronçon, distance de l'avant à sa fin utile)
                let (here, to_exit, first) = match &v.connector {
                    Some(c) => match next {
                        Some(n) => (Some(n), c.length - v.d - m.front + network.range(n).1 - network.range(n).0, v.leg + 2 < v.legs.len()),
                        None => (None, 0.0, false),
                    },
                    None => (Some(leg), network.range(leg).1 - nose, next.is_some()),
                };
                if let (Some(l), true) = (here, first) {
                    lines.push((l, to_exit - network.entry(l).line, v.connector.is_none()));
                    let after = if v.connector.is_some() { v.leg + 2 } else { v.leg + 1 };
                    if let (Some(&n), true) = (v.legs.get(after), after + 1 < v.legs.len()) {
                        let start = network.range(n).0;
                        let (p, _) = network.pose(l, network.range(l).1, 0.0);
                        let (q, _) = network.pose(n, start, 0.0);
                        let hop = ((p[0] - q[0]).powi(2) + (p[2] - q[2]).powi(2)).sqrt();
                        let far = to_exit + hop + network.range(n).1 - start - network.entry(n).line;
                        lines.push((n, far, false));
                    }
                }
            }
            // Place pour tout le véhicule à la sortie du carrefour ?
            let jammed = match (&v.connector, next) {
                (None, Some(n)) => {
                    let start = network.range(n).0;
                    let target = v.next_lane.min(network.lanes(n).len().saturating_sub(1) as u8);
                    ahead(&Track::Lane(n, target), start - 1.0).is_some_and(|(rear, s)| s < 2.0 && rear - start < m.length() + 2.0 * MIN_GAP_M)
                }
                _ => false,
            };
            for &(at, to_line, current) in &lines {
                let entry = network.entry(at);
                if entry.junction != 0 && to_line > -0.3 && to_line < LOOK_AHEAD_M {
                    let blocked = current && jammed;
                    let hold = blocked || match entry.control {
                        Control::Priority => current && conflict(&junctions, entry.junction, k, at, Yield::InJunctionFromMinor),
                        Control::Lights => match light(clock, entry.light) {
                            Light::Green => current && conflict(&junctions, entry.junction, k, at, Yield::InJunctionCrossAxis(entry.light.0)),
                            // À l'orange, on passe si l'on ne peut plus s'arrêter.
                            Light::Amber => to_line >= v.speed * v.speed / (2.0 * 3.0) - 0.5,
                            Light::Red => true,
                        },
                        Control::Stop | Control::GiveWay => {
                            if current && entry.control == Control::Stop && !v.halted && v.speed < 0.15 && to_line < 2.0 {
                                v.halted = true;
                            }
                            let must_halt = entry.control == Control::Stop && !(current && v.halted);
                            // Longue attente : on finit par s'engager (pas d'interblocage).
                            must_halt || (current && v.stuck < GIVE_UP_YIELD_S && conflict(&junctions, entry.junction, k, at, Yield::Everyone))
                        }
                    };
                    if hold {
                        // L'avant s'arrête 50 cm avant la ligne (point fixe : qui l'a
                        // dépassé freine au lieu de glisser).
                        let stop = to_line - 0.5 + MIN_GAP_M;
                        if leader.is_none_or(|(g, _)| stop < g) {
                            leader = Some((stop, 0.0));
                        }
                    }
                }
            }
            // Piéton engagé sur sa voie, ou qui attend au bord quand on peut
            // encore s'arrêter en douceur (sauf après une longue attente :
            // c'est alors notre tour) : arrêt avant le passage.
            let body = m.front + m.wheelbase + m.rear;
            // Le véhicule de devant avant les passages (la file du carrefour).
            let queue = leader;
            for &ZebraAhead { id: i, gap, span, lat } in ahead_of.get(k).into_iter().flatten() {
                let c = &crossings[i];
                // On s'arrête 80 cm avant les bandes.
                let stop = (gap - 0.8).max(0.0) + MIN_GAP_M;
                // Ne pas s'arrêter sur un passage : sans place derrière lui
                // pour tout le véhicule, on attend avant.
                let blocked_after = queue.is_some_and(|(g, s)| s < 2.0 && g < gap + span + body + MIN_GAP_M);
                if blocked_after && gap > 0.3 && gap < LOOK_AHEAD_M && leader.is_none_or(|(g, _)| stop < g) {
                    leader = Some((stop, 0.0));
                }
                // Temps pour dégager le passage à l'allure actuelle : seulement
                // lancé et sans personne devant dans cette longueur ; sinon le
                // piéton garde la voie jusqu'à l'avoir franchie.
                let room = gap.max(0.0) + span + body + 0.5;
                let free = queue.is_none_or(|(g, _)| g > room + 2.0 * MIN_GAP_M);
                let clear_s = if v.speed > 3.0 && free { room / v.speed } else { f32::INFINITY };
                let engaged = gap > -0.2 && c.blocks(lat, clear_s);
                let courtesy = c.waiting && v.stuck <= TURN_S && gap - 0.8 >= v.speed * v.speed / (2.0 * 3.5);
                if (engaged || courtesy) && gap < LOOK_AHEAD_M {
                    yielding.push((k, i));
                    if leader.is_none_or(|(g, _)| stop < g) {
                        leader = Some((stop, 0.0));
                    }
                }
            }

            // --- accélération (IDM)
            let v0 = limit.max(0.1);
            let mut acc = ACCEL * (1.0 - (v.speed / v0).powi(4));
            if let Some((gap, other)) = leader {
                let gap = gap.max(0.4);
                let wish = MIN_GAP_M + (v.speed * HEADWAY_S + v.speed * (v.speed - other) / (2.0 * (ACCEL * BRAKE).sqrt())).max(0.0);
                acc -= ACCEL * (wish / gap).powi(2);
            }
            acc = acc.clamp(-7.0, ACCEL);
            v.speed = (v.speed + acc * dt).max(0.0);
            v.braking = acc < -0.6 || (v.speed < 0.3 && acc < 0.3);
            let advance = v.speed * dt;
            v.d += advance;
            v.roll = (v.roll + advance / m.wheel_radius) % std::f32::consts::TAU;
            v.stuck = if v.speed < 0.1 { v.stuck + dt } else { 0.0 };

            // --- voie : celle du prochain virage, si la place est libre
            if v.connector.is_none() {
                let lanes = network.lanes(leg);
                let count = lanes.len().max(1) as u8;
                let (_, exit) = network.range(leg);
                let wanted = if final_leg {
                    if v.end - v.d < 90.0 { 0 } else { v.habit % count }
                } else {
                    match next.map(|n| network.turn(leg, n)) {
                        Some(a) if a > 0.5 => 0,
                        Some(a) if a < -0.5 => count - 1,
                        _ => v.habit % count,
                    }
                };
                if wanted != v.lane && v.lane < count && exit - v.d > 14.0 && v.speed > 2.0 {
                    let step = if wanted > v.lane { v.lane + 1 } else { v.lane - 1 };
                    let target = Track::Lane(leg, step);
                    let clear = queues.get(&target).is_none_or(|q| {
                        q.iter().all(|e| e.1 > v.d + m.front + 4.0 || e.0 < v.d - m.wheelbase - m.rear - 4.0 - (e.2 - v.speed).max(0.0) * 2.0)
                    });
                    let centered = (v.lat - lanes[v.lane as usize]).abs() < 0.3;
                    if clear && centered {
                        v.lane = step;
                    }
                }
                v.lane = v.lane.min(count - 1);
                // Arrivée : le véhicule se range au bord.
                let parking = final_leg && v.end - v.d < 14.0;
                let strip = &network.strips[leg.strip as usize];
                let aim = if parking { (if leg.forward { 1.0 } else { -1.0 }) * (strip.half - 0.9) } else { lanes[v.lane as usize] };
                let slide = (v.speed * 0.16).min(1.5) * dt;
                v.lat += (aim - v.lat).clamp(-slide, slide);
                if let Some(n) = next {
                    let m = network.lanes(n).len().max(1) as u8;
                    v.next_lane = match network.turn(leg, n) {
                        a if a > 0.5 => 0,
                        a if a < -0.5 => m - 1,
                        _ => v.lane.min(m - 1),
                    };
                }
            }

            // --- passage d'un élément au suivant
            if let Some(length) = v.connector.as_ref().map(|c| c.length) {
                if v.d >= length {
                    v.d = network.range(v.legs[v.leg + 1]).0 + (v.d - length);
                    v.leg += 1;
                    v.lane = v.next_lane;
                    v.lat = network.lanes(v.legs[v.leg])[v.lane as usize];
                    v.connector = None;
                    v.halted = false;
                }
            } else if let Some(n) = next {
                let exit = network.range(leg).1;
                if v.d >= exit {
                    let (p0, t0) = network.pose(leg, exit, v.lat);
                    let start = network.range(n).0;
                    let (p1, t1) = network.pose(n, start, network.lanes(n)[v.next_lane as usize]);
                    let dist = ((p1[0] - p0[0]).powi(2) + (p1[2] - p0[2]).powi(2)).sqrt();
                    let excess = v.d - exit;
                    // Pas à travers un carrefour, même compact : sur un
                    // raccord, la voiture y compte comme présente.
                    if dist < 4.0 && t0[0] * t1[0] + t0[1] * t1[1] > 0.9 && network.entry(leg).junction == 0 {
                        // Continuité : on garde sa position latérale.
                        let (c, _) = network.pose(n, start, 0.0);
                        let (q, _) = network.pose(n, start, 1.0);
                        v.lat = (p0[0] - c[0]) * (q[0] - c[0]) + (p0[2] - c[2]) * (q[2] - c[2]);
                        v.leg += 1;
                        v.lane = v.next_lane;
                        v.d = start + excess;
                        v.halted = false;
                    } else {
                        // Virage à droite : la courbe ne commence qu'à l'arrondi
                        // de bordure (sinon elle mord sur le trottoir).
                        let right = network.turn(leg, n) > 0.3;
                        let (pre, post) = if right {
                            let curb = |l: Leg, end: usize| network.strips[l.strip as usize].curb[usize::from(l.forward)][end];
                            let from = network.strips[leg.strip as usize].length - curb(leg, 1);
                            ((from - exit).max(0.0), (start - curb(n, 0)).max(0.0))
                        } else {
                            (0.0, 0.0)
                        };
                        let to_lat = network.lanes(n)[v.next_lane as usize];
                        let lead: Vec<[f32; 3]> = (0..=4).map(|i| network.pose(leg, exit + pre * i as f32 / 4.0, v.lat).0).collect();
                        let tail: Vec<[f32; 3]> = (0..=4).map(|i| network.pose(n, start - post * (1.0 - i as f32 / 4.0), to_lat).0).collect();
                        let (ta, tb) = (network.pose(leg, exit + pre, 0.0).1, network.pose(n, start - post, 0.0).1);
                        v.connector = Some(Connector::new(&lead, ta, tb, &tail));
                        v.d = excess;
                    }
                }
            }

            // --- essieux
            v.front = match &v.connector {
                Some(c) => c.at(v.d),
                None => network.pose(v.legs[v.leg], v.d, v.lat).0,
            };
            let dir = normalize(sub(v.front, v.back));
            v.back = [v.front[0] - dir[0] * m.wheelbase, v.front[1] - dir[1] * m.wheelbase, v.front[2] - dir[2] * m.wheelbase];

            // --- apparition, départ
            let arrived = v.leg + 1 == v.legs.len() && v.connector.is_none() && v.end - v.d < 0.6;
            if arrived || v.stuck > 45.0 {
                v.leaving = true;
            }
            v.scale = (v.scale + if v.leaving { -dt } else { dt } * 2.5).clamp(0.0, 1.0);
        }
        // Où un piéton ne peut pas s'engager : une voiture dessus, une qui ne
        // cède pas et ne pourrait plus s'arrêter, ou une qui attend depuis
        // longtemps (son tour).
        for c in crossings.iter_mut() {
            c.danger = false;
        }
        for (k, (v, list)) in self.vehicles.iter().zip(&ahead_of).enumerate() {
            let m = &models[v.model];
            let body = m.front + m.wheelbase + m.rear;
            for &ZebraAhead { id: i, gap, span, .. } in list {
                let on_it = gap < 0.0 && gap + span + body > 0.0;
                let rushing = v.speed > 0.3 && gap < stopping_m(v.speed) && !yielding.contains(&(k, i));
                let turn = gap < 4.0 && v.stuck > TURN_S;
                if on_it || (gap >= 0.0 && (rushing || turn)) {
                    crossings[i].danger = true;
                }
            }
        }
        self.vehicles.retain(|v| !(v.leaving && v.scale <= 0.0));
    }
}

/// Étiquette d'instance (`MeshTag`) lue par `shaders/vehicle.wesl` : teinte
/// RVB 5 bits, modèle 4 bits, roues 7 bits, braquage 5 bits, freinage 1 bit.
#[must_use]
pub fn instance_tag(model: usize, paint: [f32; 3], pose: &VehiclePose) -> u32 {
    let five = |c: f32| (c.clamp(0.0, 1.0) * 31.0).round() as u32;
    let roll = ((pose.roll / std::f32::consts::TAU).rem_euclid(1.0) * 128.0) as u32 & 127;
    let steer = ((pose.steer / 0.6 * 15.0).round() as i32 + 16).clamp(0, 31) as u32;
    five(paint[0]) | five(paint[1]) << 5 | five(paint[2]) << 10 | (model as u32 & 15) << 15 | roll << 19 | steer << 26 | u32::from(pose.braking) << 31
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_load_within_budget() {
        assert_eq!(fleet().len(), VEHICLE_NAMES.len());
        for (m, name) in fleet().iter().zip(VEHICLE_NAMES) {
            assert_eq!(m.name, name);
            let tris: Vec<usize> = m.lods.iter().map(|l| l.indices.len() / 3).collect();
            assert!(tris[0] <= 6_000 && tris[1] <= 2_600 && tris[2] <= 900, "{name} : {tris:?}");
            assert!(tris[0] > tris[1] && tris[1] > tris[2]);
            assert!((2.0..4.5).contains(&m.wheelbase) && (0.25..0.5).contains(&m.wheel_radius), "{name} : {} {}", m.wheelbase, m.wheel_radius);
            assert!((3.5..7.6).contains(&m.length()) && (0.8..1.3).contains(&m.half_width), "{name} : {} {}", m.length(), m.half_width);
            for (level, lod) in m.lods.iter().enumerate() {
                assert_eq!(lod.positions.len(), lod.uvs.len());
                assert!(lod.hubs.iter().any(|h| h[3] == 2.0) && lod.hubs.iter().any(|h| h[3] == 1.0));
                assert!(lod.positions.iter().all(|p| p[1] > if level < 2 { -0.02 } else { -0.1 }), "{name} niveau {level} sous le sol");
            }
        }
    }

    #[test]
    fn lights_cycle_like_the_shader() {
        use crate::roads::{light, Light};
        // Graine 0 : vert 17 s, orange 3 s, rouge 20 s ; l'autre axe décalé.
        assert_eq!(light(0.0, (0, 0.0)), Light::Green);
        assert_eq!(light(16.9, (0, 0.0)), Light::Green);
        assert_eq!(light(18.0, (0, 0.0)), Light::Amber);
        assert_eq!(light(25.0, (0, 0.0)), Light::Red);
        assert_eq!(light(0.0, (1, 0.0)), Light::Red);
        assert_eq!(light(25.0, (1, 0.0)), Light::Green);
        // Jamais vert sur les deux axes à la fois.
        for seed in [0.0, 13.0, 96.0] {
            for t in 0..400 {
                let t = t as f32 * 0.1;
                assert!(!(light(t, (0, seed)) == Light::Green && light(t, (1, seed)) == Light::Green));
            }
        }
    }

    #[test]
    fn drivers_obey_lights_stops_and_give_way() {
        let (mut reds, mut red_stops, mut stops, mut unhalted, mut cut_in, mut entered) = (0, 0, 0, 0, 0, 0);
        let mut moved = 0.0;
        let mut was: HashMap<u32, (usize, f32, bool, usize, bool)> = HashMap::new();
        // Attente la plus longue de chacun sur son tronçon.
        let mut waited: HashMap<(u32, usize), f32> = HashMap::new();
        let view = drive_demo(180.0, |view, dt| {
            let network = &view.network;
            let junctions = view.junction_traffic();
            let now: HashMap<u32, (usize, f32, bool, usize, bool)> = view.vehicles.iter().map(|v| (v.serial, (v.leg, v.d + fleet()[v.model].front, v.connector.is_some(), v.legs.len(), v.halted))).collect();
            for (k, v) in view.vehicles.iter().enumerate() {
                let w = waited.entry((v.serial, v.leg)).or_insert(0.0);
                *w = w.max(v.stuck);
                moved += v.speed * dt;
                let Some(&(leg, nose, inside, legs, halted)) = was.get(&v.serial) else { continue };
                if legs != v.legs.len() || inside || leg + 1 >= legs || leg != v.leg {
                    continue;
                }
                let l = v.legs[leg];
                let entry = network.entry(l);
                if entry.junction == 0 {
                    continue;
                }
                let line = network.range(l).1 - entry.line;
                let ahead = now[&v.serial].1;
                let crossed = nose < line && ahead >= line;
                if entry.control == Control::Lights && v.speed < 0.1 && (line - ahead).abs() < 3.0 && light(view.clock, entry.light) == Light::Red {
                    red_stops += 1;
                }
                if !crossed {
                    continue;
                }
                match entry.control {
                    // Rouge franc : allumé depuis au moins une seconde (un orange
                    // engagé peut finir juste après).
                    Control::Lights => reds += usize::from(light(view.clock, entry.light) == Light::Red && light(view.clock - 1.0, entry.light) == Light::Red),
                    Control::Stop | Control::GiveWay => {
                        entered += 1;
                        stops += usize::from(entry.control == Control::Stop);
                        unhalted += usize::from(entry.control == Control::Stop && !halted && !v.halted);
                        // Un prioritaire à moins d'une seconde du carrefour.
                        let late = waited.get(&(v.serial, leg)).is_some_and(|w| *w >= GIVE_UP_YIELD_S - 0.1);
                        let close = junctions.get(&entry.junction).into_iter().flatten().any(|a| a.vehicle != k && a.from != l && a.control == Control::Priority && !a.inside && a.eta < 1.0);
                        cut_in += usize::from(close && !late);
                    }
                    Control::Priority => {}
                }
            }
            was = now;
        });
        eprintln!("{reds} passages au rouge franc, {red_stops} images à l'arrêt au rouge ; {entered} entrées secondaires dont {stops} au stop ({unhalted} sans arrêt), {cut_in} sans créneau ; {moved:.0} m parcourus, {} véhicules", view.vehicles.len());
        assert_eq!(reds, 0, "{reds} passages au rouge");
        assert!(red_stops > 1_000, "personne ne s'arrête au rouge ({red_stops})");
        assert!(entered > 30 && stops > 5, "{entered} entrées, {stops} stops");
        assert_eq!(unhalted, 0);
        assert!(cut_in * 50 <= entered, "{cut_in} entrées sans créneau sur {entered}");
        assert!(moved > 100_000.0, "{moved} m");
    }

    #[test]
    fn trips_start_and_end_inside_their_lanes_beside_zebras() {
        let mut world = crate::scene::demo_city();
        for _ in 0..crate::session::NEW_GAME_TICKS {
            world.tick();
        }
        let strips = crate::scene::roads(&world);
        let (_, network, walks) = LaneNetwork::with_mesh(&world, &strips);
        let mut crowd = crate::pedestrians::CrowdView::default();
        crowd.set_network(walks);
        let mut view = TrafficView::default();
        view.set_network(network);
        let mut seen = 0;
        for _ in 0..200 {
            view.step_with(&world, 8.0, 0.05, &mut crowd.crossings);
            for v in &view.vehicles {
                let (e0, e1) = view.network.range(v.legs[v.legs.len() - 1]);
                assert!(v.end >= e0.min(e1) - 1e-3 && v.end <= e1.max(e0) + 1e-3, "fin à {} hors de {e0}..{e1}", v.end);
                // Fin de trajet à l'écart des passages.
                let last = v.legs[v.legs.len() - 1];
                let total = view.network.strips[last.strip as usize].length;
                for z in view.zebras.get(&last.strip).into_iter().flatten() {
                    let (z0, z1) = if last.forward { (z[0], z[1]) } else { (total - z[1], total - z[0]) };
                    assert!(v.end <= z0 - 1.0 || v.end >= z1, "fin à {} sur le passage {z0}..{z1}", v.end);
                }
                seen += 1;
            }
        }
        assert!(seen > 10_000 && !view.zebras.is_empty());
    }

    /// Ville de démonstration animée pendant `seconds`, vue par `check` à
    /// chaque pas.
    fn drive_demo(seconds: f32, mut check: impl FnMut(&TrafficView, f32)) -> TrafficView {
        let mut world = crate::scene::demo_city();
        for _ in 0..crate::session::NEW_GAME_TICKS {
            world.tick();
        }
        let strips = crate::scene::roads(&world);
        let (_, network, _) = LaneNetwork::with_mesh(&world, &strips);
        let mut view = TrafficView::default();
        view.set_network(network);
        let dt = 0.05;
        for _ in 0..(seconds / dt) as u32 {
            view.step(&world, 8.0, dt);
            check(&view, dt);
        }
        view
    }

    #[test]
    fn vehicles_move_smoothly_and_stay_on_the_road() {
        let mut last: HashMap<(usize, u32), [f32; 3]> = HashMap::new();
        let mut travelled = 0.0;
        let mut worst_gap = 0.0f32;
        let view = drive_demo(40.0, |view, dt| {
            let mut now = HashMap::new();
            for v in view.vehicles() {
                assert!(v.front.iter().chain(&v.back).all(|x| x.is_finite()));
                // Identité : modèle et itinéraire (adresse stable du Vec).
                let key = (v.route.as_ptr() as usize, v.model as u32);
                if let Some(p) = last.get(&key) {
                    let d = sub(v.front, *p);
                    let step = (d[0] * d[0] + d[2] * d[2]).sqrt();
                    travelled += step;
                    // Pas de saut : au plus la vitesse plus le déport latéral.
                    worst_gap = worst_gap.max(step - (v.speed * dt * 1.35 + 0.35));
                }
                now.insert(key, v.front);
            }
            last = now;
        });
        assert!(view.vehicles().len() > 50, "{} véhicules", view.vehicles().len());
        assert!(travelled > 5_000.0, "{travelled} m parcourus");
        assert!(worst_gap < 1.2, "saut de {worst_gap} m");
    }

    #[test]
    fn vehicles_keep_their_distance_in_a_lane() {
        let mut overlaps = 0usize;
        let mut pairs = 0usize;
        drive_demo(30.0, |view, _| {
            let mut queues: HashMap<Track, Vec<(f32, f32)>> = HashMap::new();
            for v in view.vehicles().iter().filter(|v| v.connector.is_none()) {
                let m = &fleet()[v.model];
                queues.entry(v.track()).or_default().push((v.d - m.wheelbase - m.rear, v.d + m.front));
            }
            for q in queues.values_mut() {
                q.sort_by(|a, b| a.0.total_cmp(&b.0));
                for w in q.windows(2) {
                    pairs += 1;
                    overlaps += usize::from(w[0].1 > w[1].0 + 0.2);
                }
            }
        });
        assert!(pairs > 1_000);
        // Les insertions venant de deux raccords peuvent encore se gêner
        // (priorités : lot suivant), mais cela doit rester rare.
        assert!(overlaps * 100 < pairs * 2, "{overlaps} chevauchements sur {pairs}");
    }

    #[test]
    fn vehicles_drive_on_the_right() {
        let view = drive_demo(5.0, |_, _| {});
        assert!(view.vehicles().len() > 50);
        for v in view.vehicles().iter().filter(|v| v.connector.is_none()) {
            let strip = &view.network.strips[v.legs[v.leg].strip as usize];
            if !strip.lanes[0].is_empty() && !strip.lanes[1].is_empty() {
                let right = if v.legs[v.leg].forward { v.lat } else { -v.lat };
                assert!(right > 0.0, "à gauche : {right}");
            }
        }
    }

    #[test]
    fn rebuilt_network_keeps_vehicles_in_place() {
        let mut view = drive_demo(5.0, |_, _| {});
        assert!(view.vehicles().len() > 50);
        let before: Vec<[f32; 3]> = view.vehicles().iter().map(|v| v.front).collect();
        let network = view.network.clone();
        view.set_network(network);
        assert!(view.vehicles().len() * 10 >= before.len() * 8, "{} / {}", view.vehicles().len(), before.len());
    }

    #[test]
    fn rush_hours_are_busier() {
        assert!(activity(8.0) > activity(3.0) * 3.0);
        assert!(activity(18.0) > activity(11.0));
        assert!((0..240).all(|h| (0.0..=1.0).contains(&activity(h as f32 / 10.0))));
    }

    #[test]
    fn tag_packs_every_field() {
        let pose = VehiclePose { position: [0.0; 3], direction: [0.0, 0.0, 1.0], scale: 1.0, roll: std::f32::consts::PI, steer: 0.0, braking: true };
        let tag = instance_tag(12, [1.0, 0.0, 1.0], &pose);
        assert_eq!(tag & 31, 31);
        assert_eq!(tag >> 5 & 31, 0);
        assert_eq!(tag >> 15 & 15, 12);
        assert_eq!(tag >> 19 & 127, 64);
        assert_eq!(tag >> 26 & 31, 16);
        assert_eq!(tag >> 31, 1);
    }
}

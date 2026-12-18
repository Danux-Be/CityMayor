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

use crate::pedestrians::{CrossingTraffic, WalkNetwork};
use crate::roads::{CROSSING_GAP_M, CROSSING_WIDTH_M, Control, EndCap, Light, Path, Profile, light, merge_with_pieces};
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
        let extent = |axis: usize| body.positions.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p[axis]), b.max(p[axis])));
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
pub const VEHICLE_NAMES: [&str; 30] = [
    "citadine",
    "compacte",
    "berline",
    "break",
    "coupe",
    "monospace",
    "suv",
    "tout_terrain",
    "pickup",
    "sportive",
    "taxi",
    "fourgon",
    "camion",
    "ambulance",
    "police",
    "pompiers",
    "benne",
    "bus_scolaire",
    "bus",
    "voirie",
    "autocar",
    "tram",
    "tram_milieu",
    "train",
    "train_milieu",
    "intercite",
    "metro",
    "metro_milieu",
    "fret_loco",
    "wagon_conteneurs",
];
/// Taxi (règles 16 et plus : seulement les courses de la simulation).
pub const TAXI: usize = 10;
const VAN: usize = 11;
const TRUCK: usize = 12;
/// Benne à ordures (les véhicules de service suivent `TRUCK` et ne roulent
/// pas dans la circulation ordinaire).
pub const GARBAGE_TRUCK: usize = 16;
/// Ambulance.
pub const AMBULANCE: usize = 13;
/// Voiture de police.
pub const POLICE_CAR: usize = 14;
/// Camion de pompiers.
pub const FIRE_TRUCK: usize = 15;
/// Bus scolaire.
pub const SCHOOL_BUS: usize = 17;
/// Bus urbain (lignes de bus).
pub const CITY_BUS: usize = 18;
/// Autocar (cars interurbains, règles 16 et plus).
pub const COACH: usize = 20;
/// Rame de tram (règles 17 et plus) : caisse de tête (la queue est la même,
/// retournée) et caisse du milieu.
pub const TRAM: usize = 21;
pub const TRAM_MIDDLE: usize = 22;
/// Trains (règles 18 et plus, `tools/blender/make_train.py`) : tête
/// d'automotrice de ville, voiture du milieu, motrice des trains de
/// l'extérieur. Hors de la circulation : `trains.rs` les place.
pub const TRAIN: usize = 23;
pub const TRAIN_MIDDLE: usize = 24;
pub const INTERCITY: usize = 25;
/// Rame de métro (règles 19 et plus, `tools/blender/make_metro.py`) :
/// caisse de tête (la queue est la même, retournée), voiture du milieu.
pub const METRO: usize = 26;
pub const METRO_MIDDLE: usize = 27;
/// Trains de fret (règles 22 et plus, `tools/blender/make_freight_train.py`) :
/// locomotive, wagon porte-conteneurs.
pub const FREIGHT_LOCO: usize = 28;
pub const CONTAINER_WAGON: usize = 29;
/// Rame de tram (`tools/blender/make_tram.py`) : du milieu de la caisse de
/// tête au bout de son soufflet, demi-longueur de la caisse du milieu
/// soufflets compris, caisse de queue du soufflet au nez (m).
const TRAM_HEAD_REAR_M: f32 = 4.76;
/// Demi-largeur de rue où une rame peut barrer un passage (m).
const TRAM_STREET_HALF_M: f32 = 11.0;
const TRAM_MIDDLE_HALF_M: f32 = 3.46;
const TRAM_TAIL_M: f32 = 9.36;
/// Longueur des caisses qui suivent la tête (m).
const TRAM_TRAIL_M: f32 = 2.0 * TRAM_MIDDLE_HALF_M + TRAM_TAIL_M;
/// Attente (s) après laquelle une rame s'engage avec la place de sa seule
/// tête à la sortie d'un carrefour encombré.
const TRAM_PATIENCE_S: f32 = 8.0;
/// Livrée des autocars (sRGB).
const COACH_PAINT: [f32; 3] = [0.12, 0.33, 0.52];
/// Portière ouverte d'un taxi à sa station (s).
const HAIL_S: f32 = 5.0;
/// Un taxi attend au plus ceci une place au bord de sa station (s).
const HAIL_RETRY_S: f32 = 30.0;
/// Portes des taxis pour la foule : identifiant de station marqué.
pub const TAXI_DOOR: u32 = 0x8000_0000;
/// Attente d'un bus de ligne à un arrêt (s affichées).
const DWELL_S: f32 = 12.0;
/// Élèves par bus scolaire.
const PUPILS_PER_BUS: u64 = 50;
/// Teinte des corbillards (fourgon noir).
const HEARSE_PAINT: [f32; 3] = [0.04, 0.04, 0.05];

/// Rôle d'un véhicule de service.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Duty {
    Garbage,
    Ambulance,
    Hearse,
    Police,
    Fire,
    SchoolBus,
    /// Bus d'une ligne (règles 15 et plus) : il tourne sur son tracé.
    Line,
    /// Taxi d'une course de la simulation (règles 16 et plus).
    Taxi,
    /// Car interurbain, de la gare routière à la sortie de la carte.
    Coach,
}

/// Bus de ligne : ses arrêts sur son tracé, le prochain, l'attente.
#[derive(Clone, Debug, PartialEq)]
struct LineRun {
    line: u32,
    /// Pour chaque arrêt, dans l'ordre : tronçon (indice dans `legs`) et
    /// abscisse de l'essieu avant à l'arrêt.
    stops: Vec<(usize, f32)>,
    next: usize,
    /// Attente restante à l'arrêt (s) ; 0 : en route.
    dwell: f32,
}

/// Ce qu'on met en route.
#[derive(Clone, Copy, Debug)]
struct Launch {
    duty: Option<Duty>,
    freight: bool,
    /// Taxi pris à cette station (portière ouverte au départ).
    hail: Option<u32>,
}

/// Un taxi qui attend une place au bord de sa station.
#[derive(Clone, Debug)]
struct Hail {
    route: Vec<(SegmentId, bool)>,
    a: [f32; 2],
    b: [f32; 2],
    stand: u32,
    /// Temps encore accordé (s).
    wait: f32,
}

/// Cars d'une gare routière, vus dans la ville.
#[derive(Clone, Debug)]
struct CoachPlan {
    /// Route de la gare à la sortie, et le retour.
    out: Vec<(SegmentId, bool)>,
    back: Option<Vec<(SegmentId, bool)>>,
    /// Gare (devant), sortie.
    station: [f32; 2],
    exit: [f32; 2],
    /// Cars sur la carte en même temps.
    visible: usize,
}

/// Ce que montrent les bus d'une ligne qui roule.
#[derive(Clone, Debug)]
struct LinePlan {
    line: u32,
    route: Vec<(SegmentId, bool)>,
    legs: Vec<Leg>,
    stops: Vec<(usize, f32)>,
    /// Bus en service (simulation).
    running: usize,
    paint: [f32; 3],
    /// Ligne de tram : des rames.
    tram: bool,
}

/// Heures du ramassage scolaire : le matin vers l'école, l'après-midi
/// retour.
const SCHOOL_RUNS: [(f32, f32); 2] = [(7.0, 8.75), (15.5, 17.25)];

/// Le ramassage scolaire roule à cette heure.
#[must_use]
pub fn school_run(hour: f32) -> bool {
    SCHOOL_RUNS.iter().any(|(a, b)| (*a..*b).contains(&hour))
}

/// Tournée d'une installation : où vont ses véhicules.
#[derive(Clone, Debug)]
struct ServiceRound {
    service: usize,
    duty: Duty,
    /// Bâtiments à desservir.
    served: Vec<BuildingId>,
    /// Véhicules en route au plus.
    busy: usize,
}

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
            "ambulance" => 0, "police" => 0, "pompiers" => 0, "benne" => 0, "bus_scolaire" => 0, "bus" => 0, "voirie" => 0, "autocar" => 0,
            "tram" => 0, "tram_milieu" => 0, "train" => 0, "train_milieu" => 0, "intercite" => 0,
            "metro" => 0, "metro_milieu" => 0, "fret_loco" => 0, "wagon_conteneurs" => 0,
        )
        .into_iter()
        .map(|(name, bytes, weight): (&'static str, &[u8], u32)| {
            let mut model = VehicleModel::from_glb(name, bytes, weight).unwrap_or_else(|e| panic!("{name} : {e}"));
            // La tête d'une rame tient la place de toute la rame derrière elle.
            if name == "tram" {
                model.rear += TRAM_TRAIL_M;
            }
            model
        })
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
        Self::with_mesh_cached(world, strips, None)
    }

    /// Comme [`Self::with_mesh`], en reprenant les rubans intacts du cache.
    pub(crate) fn with_mesh_cached(world: &World, strips: &[RoadStrip], cache: Option<&mut crate::roads::RoadMeshCache>) -> (UrbanMesh, Self, WalkNetwork) {
        let roads = crate::roads::road_network_cached(world, strips, cache);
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

    /// Ruban et abscisse (dans le sens du ruban) du point `p` de la route
    /// `segment` : où un passage à niveau la coupe.
    #[must_use]
    pub fn strip_at(&self, segment: SegmentId, p: [f32; 2]) -> Option<(u32, f32)> {
        let &(strip, _, _, _) = self.pieces.get(&segment.raw())?;
        Some((strip, self.project(segment, Leg { strip, forward: true }, p)))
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

    /// Côté où part le tronçon `b` au bout de `a` : `+1` à droite, `-1` à
    /// gauche, `0` dans l'axe (à moins de 1,5 m).
    fn branch_side(&self, a: Leg, b: Leg) -> f32 {
        let (p, t) = self.pose(a, self.range(a).1, 0.0);
        let (q, _) = self.pose(b, self.range(b).0, 0.0);
        // Droite du sens de marche : la tangente tournée d'un quart de tour.
        let right = [-t[1], t[0]];
        let lateral = (q[0] - p[0]) * right[0] + (q[2] - p[2]) * right[1];
        if lateral.abs() < 1.5 { 0.0 } else { lateral.signum() }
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

    /// Raccord pour passer de `leg` (au décalage `lat`) à la voie `lane` de
    /// `n`, ou `None` pour une simple continuité (on garde son décalage).
    fn connector(&self, leg: Leg, n: Leg, lat: f32, lane: u8) -> Option<Connector> {
        let exit = self.range(leg).1;
        let start = self.range(n).0;
        let to_lat = self.lanes(n).get(lane as usize).copied().unwrap_or(0.0);
        let (p0, t0) = self.pose(leg, exit, lat);
        let (p1, t1) = self.pose(n, start, to_lat);
        let dist = ((p1[0] - p0[0]).powi(2) + (p1[2] - p0[2]).powi(2)).sqrt();
        // Pas à travers un carrefour, même compact : sur un raccord, la
        // voiture y compte comme présente.
        if dist < 4.0 && t0[0] * t1[0] + t0[1] * t1[1] > 0.9 && self.entry(leg).junction == 0 {
            return None;
        }
        // Virage à droite : la courbe ne commence qu'à l'arrondi de bordure
        // (sinon elle mord sur le trottoir). Pas au musoir d'une bretelle :
        // ni carrefour ni bordure, le raccord partirait du milieu de la
        // chaussée.
        let (pre, post) = if self.turn(leg, n) > 0.3 && self.entry(leg).junction != 0 {
            let curb = |l: Leg, end: usize| self.strips[l.strip as usize].curb[usize::from(l.forward)][end];
            let from = self.strips[leg.strip as usize].length - curb(leg, 1);
            ((from - exit).max(0.0), (start - curb(n, 0)).max(0.0))
        } else {
            (0.0, 0.0)
        };
        let lead: Vec<[f32; 3]> = (0..=4).map(|i| self.pose(leg, exit + pre * i as f32 / 4.0, lat).0).collect();
        let tail: Vec<[f32; 3]> = (0..=4).map(|i| self.pose(n, start - post * (1.0 - i as f32 / 4.0), to_lat).0).collect();
        let (ta, tb) = (self.pose(leg, exit + pre, 0.0).1, self.pose(n, start - post, 0.0).1);
        Some(Connector::new(&lead, ta, tb, &tail))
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
    /// Véhicule de service : son rôle.
    pub duty: Option<Duty>,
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
    /// Temps passé retenu à un cédez-le-passage ou un stop (s).
    held: f32,
    /// Bus de ligne : sa tournée.
    run: Option<Box<LineRun>>,
    /// Taxi pris à sa station : portière ouverte encore (s), station.
    hail: f32,
    stand: u32,
    /// Rame de tram : arrière de la caisse du milieu, nez de la caisse de
    /// queue (traînés derrière la tête, comme une remorque).
    trail: [[f32; 3]; 2],
    /// Numéro unique (suivi d'une image à l'autre, dans les tests).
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
    /// Milieu de l'essieu avant (m, repère du monde).
    #[must_use]
    pub fn front(&self) -> [f32; 3] {
        self.front
    }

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

    /// Caisses qui suivent la tête d'une rame de tram : (modèle, pose).
    #[must_use]
    pub fn sections(&self) -> Vec<(usize, VehiclePose)> {
        if self.model != TRAM {
            return Vec::new();
        }
        let coupling = self.coupling();
        let [joint, nose] = self.trail;
        let middle = normalize(sub(coupling, joint));
        let tail = normalize(sub(joint, nose));
        let pose = |position: [f32; 3], direction: [f32; 3], roll: f32| VehiclePose {
            position,
            direction,
            scale: self.scale,
            roll,
            steer: 0.0,
            braking: self.braking,
        };
        let mid = [(coupling[0] + joint[0]) * 0.5, (coupling[1] + joint[1]) * 0.5, (coupling[2] + joint[2]) * 0.5];
        let back = [joint[0] - tail[0] * TRAM_HEAD_REAR_M, joint[1] - tail[1] * TRAM_HEAD_REAR_M, joint[2] - tail[2] * TRAM_HEAD_REAR_M];
        vec![(TRAM_MIDDLE, pose(mid, middle, self.roll)), (TRAM, pose(back, [-tail[0], -tail[1], -tail[2]], -self.roll))]
    }

    /// Caisses du véhicule : (pose, porte-à-faux avant, arrière), mesurés
    /// depuis la pose. Une rame de tram en a trois, chacune à sa place.
    #[must_use]
    pub fn boxes(&self, network: &LaneNetwork) -> Vec<(VehiclePose, f32, f32)> {
        let m = &fleet()[self.model];
        let ahead = m.wheelbase * 0.5 + m.front;
        if self.model != TRAM {
            return vec![(self.pose(network), ahead, m.wheelbase * 0.5 + m.rear)];
        }
        let mut boxes = vec![(self.pose(network), ahead, TRAM_HEAD_REAR_M)];
        for (model, pose) in self.sections() {
            boxes.push(if model == TRAM { (pose, ahead, TRAM_HEAD_REAR_M) } else { (pose, TRAM_MIDDLE_HALF_M, TRAM_MIDDLE_HALF_M) });
        }
        boxes
    }

    /// Bout du soufflet arrière de la tête d'une rame.
    fn coupling(&self) -> [f32; 3] {
        let u = normalize(sub(self.front, self.back));
        let h = [(self.front[0] + self.back[0]) * 0.5, (self.front[1] + self.back[1]) * 0.5, (self.front[2] + self.back[2]) * 0.5];
        [h[0] - u[0] * TRAM_HEAD_REAR_M, h[1] - u[1] * TRAM_HEAD_REAR_M, h[2] - u[2] * TRAM_HEAD_REAR_M]
    }

    /// Les caisses d'une rame suivent la tête : chacune est tirée par son
    /// attelage (comme l'essieu arrière par l'avant). `straight` : remises
    /// dans l'axe (apparition).
    fn drag_trail(&mut self, straight: bool) {
        let coupling = self.coupling();
        let u = normalize(sub(self.front, self.back));
        let pull = |from: [f32; 3], old: [f32; 3], span: f32| {
            let d = if straight { u } else { normalize(sub(from, old)) };
            [from[0] - d[0] * span, from[1] - d[1] * span, from[2] - d[2] * span]
        };
        self.trail[0] = pull(coupling, self.trail[0], 2.0 * TRAM_MIDDLE_HALF_M);
        self.trail[1] = pull(self.trail[0], self.trail[1], TRAM_TAIL_M);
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
    /// Dans le carrefour (sur un raccord), ou temps avant d'y entrer (s).
    inside: bool,
    eta: f32,
    speed: f32,
}

/// Temps pour parcourir `d` mètres depuis la vitesse `v`, en accélérant
/// (un véhicule arrêté tout près repart vite).
fn arrival_s(d: f32, v: f32) -> f32 {
    (-v + (v * v + 2.0 * ACCEL * d).sqrt()) / ACCEL
}

/// Depuis un stop ou un cédez-le-passage : un prioritaire arrive-t-il dans
/// moins de `GAP_S` ? (Ceux qui sont déjà dans le carrefour : couche des
/// conflits, seulement si les trajectoires se coupent.)
fn conflict(junctions: &HashMap<u32, Vec<Approach>>, junction: u32, me: usize, from: Leg) -> bool {
    // (un prioritaire arrêté avant le carrefour n'arrive pas : il attend)
    junctions
        .get(&junction)
        .into_iter()
        .flatten()
        .any(|a| a.vehicle != me && a.from != from && !a.inside && a.control == Control::Priority && a.speed > 1.0 && a.eta < GAP_S)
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

// ------------------------------------------------------------- collisions

/// Écart vertical au-delà duquel deux véhicules ne peuvent pas se toucher
/// (pont au-dessus d'une route, tunnel) (m).
const LEVEL_GAP_M: f32 = 3.0;

/// Contour au sol d'un véhicule : rectangle orienté (coins xz), hauteur.
#[derive(Clone, Copy, Debug)]
struct Shape {
    corners: [[f32; 2]; 4],
    center: [f32; 2],
    y: f32,
}

impl Shape {
    /// Contour du modèle dont l'essieu avant est en `front`, l'arrière en
    /// `back`, élargi de `grow` mètres de chaque côté.
    fn of(model: &VehicleModel, front: [f32; 3], back: [f32; 3], grow: f32) -> Self {
        let d = normalize([front[0] - back[0], 0.0, front[2] - back[2]]);
        let (t, n) = ([d[0], d[2]], [-d[2], d[0]]);
        let (a, b) = (model.front + grow, -(model.wheelbase + model.rear + grow));
        let w = model.half_width + grow;
        let c = |l: f32, s: f32| [front[0] + t[0] * l + n[0] * s, front[2] + t[1] * l + n[1] * s];
        Self { corners: [c(a, w), c(a, -w), c(b, -w), c(b, w)], center: c((a + b) * 0.5, 0.0), y: (front[1] + back[1]) * 0.5 }
    }

    fn vehicle(v: &Vehicle) -> Self {
        let model = &fleet()[v.model];
        if v.model == TRAM {
            // Rame entière : de l'avant de la tête au nez de la queue, en
            // corde. Prolongée tout droit dans l'axe de la tête, la boîte
            // déborderait dans la voie d'en face au sortir d'une courbe (et
            // bloquerait la voiture qui y roule, qui la bloquerait à son tour).
            let nose = v.trail[1];
            let span = ((v.front[0] - nose[0]).powi(2) + (v.front[2] - nose[2]).powi(2)).sqrt();
            if span > 5.0 && span < 40.0 {
                let d = [(v.front[0] - nose[0]) / span, (v.front[2] - nose[2]) / span];
                let n = [-d[1], d[0]];
                let (a, b, w) = (model.front, -span, model.half_width);
                let c = |l: f32, s: f32| [v.front[0] + d[0] * l + n[0] * s, v.front[2] + d[1] * l + n[1] * s];
                return Self { corners: [c(a, w), c(a, -w), c(b, -w), c(b, w)], center: c((a + b) * 0.5, 0.0), y: (v.front[1] + v.back[1]) * 0.5 };
            }
        }
        Self::of(model, v.front, v.back, 0.0)
    }

    /// Les deux rectangles se coupent-ils (axes séparateurs) ?
    fn touches(&self, o: &Self) -> bool {
        if (self.y - o.y).abs() > LEVEL_GAP_M || (self.center[0] - o.center[0]).abs() > 9.0 || (self.center[1] - o.center[1]).abs() > 9.0 {
            return false;
        }
        for poly in [&self.corners, &o.corners] {
            for i in 0..2 {
                let (p, q) = (poly[i], poly[i + 1]);
                let axis = [q[1] - p[1], p[0] - q[0]];
                let span =
                    |x: &[[f32; 2]; 4]| x.iter().map(|c| c[0] * axis[0] + c[1] * axis[1]).fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
                let (a, b) = (span(&self.corners), span(&o.corners));
                if a.1 <= b.0 || b.1 <= a.0 {
                    return false;
                }
            }
        }
        true
    }
}

/// Hachage rapide (multiplicatif, façon « Fx ») pour les tables refaites à
/// chaque pas : petites clés entières, aucune entrée extérieure.
#[derive(Default, Clone, Copy)]
struct FastHasher(u64);

impl std::hash::Hasher for FastHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.write_u64(u64::from(*b));
        }
    }
    fn write_u8(&mut self, i: u8) {
        self.write_u64(u64::from(i));
    }
    fn write_u32(&mut self, i: u32) {
        self.write_u64(u64::from(i));
    }
    fn write_i32(&mut self, i: i32) {
        self.write_u64(u64::from(i as u32));
    }
    fn write_usize(&mut self, i: usize) {
        self.write_u64(i as u64);
    }
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

type FastMap<K, V> = HashMap<K, V, std::hash::BuildHasherDefault<FastHasher>>;

/// Grille des véhicules par cases de `GRID_M` mètres.
const GRID_M: f32 = 10.0;

fn cell(p: [f32; 2]) -> (i32, i32) {
    ((p[0] / GRID_M).floor() as i32, (p[1] / GRID_M).floor() as i32)
}

/// Véhicules dont le centre est dans les 9 cases autour de `p` : tous ceux
/// qui peuvent toucher un véhicule centré en `p`.
fn near(grid: &FastMap<(i32, i32), Vec<usize>>, p: [f32; 2]) -> impl Iterator<Item = usize> + '_ {
    let (x, z) = cell(p);
    (-1..=1).flat_map(move |i| (-1..=1).map(move |j| (x + i, z + j))).flat_map(move |c| grid.get(&c).into_iter().flatten().copied())
}

/// Pas de la trajectoire prévue (m).
const PLAN_STEP_M: f32 = 1.5;
/// Longueur de trajectoire prévue autour d'un carrefour (m).
const PLAN_REACH_M: f32 = 60.0;
/// Marge latérale entre deux véhicules qui se croisent (m).
const SIDE_MARGIN_M: f32 = 0.3;
/// Freinage d'urgence (m/s²) : en deçà, un véhicule est engagé.
const HARD_BRAKE: f32 = 6.0;
/// Distance minimale entre une place de stationnement et le bout de la rue
/// (m) : l'avant d'un véhicule garé reste hors du carrefour.
const PARK_MARGIN_M: f32 = 3.0;
/// Place d'un véhicule dans une file : avant, arrière, vitesse.
type QueueEntry = (f32, f32, f32);
/// Au-delà de cette longueur (bus), on s'arrête et on repart dans sa voie.
const LONG_M: f32 = 10.0;
/// Décalage d'un bus vers le bord, dans la voie du bord (m).
const LONG_HUG_M: f32 = 0.28;
/// Pas de changement de voie si près de l'entrée d'une rue (m) : ceux qui
/// sortent encore du carrefour n'y sont pas encore visibles.
const NO_LANE_CHANGE_AFTER_JUNCTION_M: f32 = 12.0;
/// Créneau demandé pour passer avant un véhicule prioritaire (s).
const CROSS_GAP_S: f32 = 1.5;
/// Attente après laquelle un conducteur force le passage (s).
const IMPATIENT_S: f32 = 12.0;

/// Trajectoire prévue de l'essieu avant : points tous les `PLAN_STEP_M`, le
/// premier à sa position actuelle.
#[derive(Clone, Debug, Default)]
struct Plan {
    axle: Vec<[f32; 3]>,
    /// Corps actuel : pare-chocs arrière, essieu arrière (avant `axle`).
    tail: [[f32; 3]; 2],
    /// Pare-chocs avant à chaque point de `axle`.
    nose: Vec<[f32; 3]>,
    half_width: f32,
    /// Débordement en virage : l'arrière coupe vers l'intérieur, l'avant
    /// déborde vers l'extérieur (m).
    swing: f32,
    /// Ligne médiane de tout ce que le véhicule occupe et occupera, simplifiée
    /// (les quatre premiers points, autour du corps, restent tels quels), et
    /// sa boîte englobante.
    occupied: Vec<[f32; 3]>,
    bounds: [f32; 4],
}

fn sample(out: &mut Vec<[f32; 3]>, f: impl Fn(f32) -> [f32; 3], run: f32, carry: &mut f32) {
    // `carry` : distance déjà parcourue depuis le dernier point posé.
    let mut x = PLAN_STEP_M - *carry;
    while x <= run {
        out.push(f(x));
        x += PLAN_STEP_M;
    }
    *carry = run - (x - PLAN_STEP_M);
}

impl LaneNetwork {
    /// Voie prise sur `n` en venant de `leg` par la voie `lane`.
    fn next_lane(&self, leg: Leg, n: Leg, lane: u8) -> u8 {
        let m = self.lanes(n).len().max(1) as u8;
        let count = self.lanes(leg).len().max(1) as u8;
        // On tourne dans la voie de même rang, comptée depuis l'intérieur du
        // virage : deux voitures qui tournent côte à côte ne se coupent pas.
        match self.turn(leg, n) {
            a if a < -0.5 => (m - 1).saturating_sub(count.saturating_sub(1).saturating_sub(lane)),
            _ => lane.min(m - 1),
        }
    }

    /// Trajectoire prévue de `v` sur `reach` mètres (raccords compris).
    fn plan(&self, v: &Vehicle, reach: f32) -> Plan {
        let m = &fleet()[v.model];
        let mut axle = vec![v.front];
        let mut carry = 0.0;
        let mut left = reach + m.front;
        let mut i = v.leg;
        let (mut lane, mut lat, mut d) = (v.lane, v.lat, v.d);
        let mut next_lane = v.next_lane;
        if let Some(c) = &v.connector {
            let run = (c.length - d).max(0.0).min(left);
            sample(&mut axle, |x| c.at(d + x), run, &mut carry);
            left -= run;
            i += 1;
            lane = v.next_lane;
            if let Some(&n) = v.legs.get(i) {
                lat = self.lanes(n).get(lane as usize).copied().unwrap_or(0.0);
                d = self.range(n).0;
            }
        }
        while left > 0.0 && i < v.legs.len() {
            let leg = v.legs[i];
            let last = i + 1 == v.legs.len();
            let stop = if last { v.end } else { self.range(leg).1 };
            let run = (stop - d).max(0.0).min(left);
            sample(&mut axle, |x| self.pose(leg, d + x, lat).0, run, &mut carry);
            left -= run;
            if last || left <= 0.0 {
                break;
            }
            let n = v.legs[i + 1];
            if i != v.leg {
                next_lane = self.next_lane(leg, n, lane);
            }
            let exit_lat = if i == v.leg { lat } else { self.lanes(leg).get(lane as usize).copied().unwrap_or(lat) };
            if let Some(c) = self.connector(leg, n, exit_lat, next_lane) {
                let run = c.length.min(left);
                sample(&mut axle, |x| c.at(x), run, &mut carry);
                left -= run;
            }
            i += 1;
            lane = next_lane;
            lat = self.lanes(n).get(lane as usize).copied().unwrap_or(0.0);
            d = self.range(n).0;
        }
        // Pare-chocs : le point situé `front` plus loin sur la trajectoire,
        // prolongée tout droit au besoin.
        let k = (m.front / PLAN_STEP_M).round() as usize;
        let count = axle.len();
        let nose = (0..count.saturating_sub(k).max(1))
            .map(|j| {
                if j + k < count {
                    axle[j + k]
                } else {
                    let dir = normalize(sub(v.front, v.back));
                    let a = axle[count - 1];
                    [a[0] + dir[0] * m.front, a[1], a[2] + dir[2] * m.front]
                }
            })
            .collect();
        let dir = normalize(sub(v.front, v.back));
        let rear = [v.back[0] - dir[0] * m.rear, v.back[1], v.back[2] - dir[2] * m.rear];
        // Courbure la plus forte de la trajectoire, lissée sur 6 m (les
        // raccords sont des polylignes).
        let mut curvature = 0.0f32;
        let pts: Vec<[f32; 3]> = std::iter::once(v.back).chain(axle.iter().copied()).collect();
        for k in 0..pts.len().saturating_sub(4) {
            let (p0, p1, p2) = (pts[k], pts[k + 2], pts[k + 4]);
            let (a, b) = (normalize(sub(p1, p0)), normalize(sub(p2, p1)));
            let len = ((p2[0] - p0[0]).powi(2) + (p2[2] - p0[2]).powi(2)).sqrt().max(1.0) * 0.5;
            let angle = (a[0] * b[0] + a[2] * b[2]).clamp(-1.0, 1.0).acos();
            curvature = curvature.max(angle / len);
        }
        // L'essieu arrière coupe le virage : déport de l'ordre de e²/2R.
        let swing = (m.wheelbase * m.wheelbase * curvature * 0.5).min(0.6);
        let mut plan = Plan { axle, tail: [rear, v.back], nose, half_width: m.half_width, swing, occupied: Vec::new(), bounds: [0.0; 4] };
        plan.occupied = simplify(&plan.occupancy().collect::<Vec<_>>(), 4);
        plan.bounds = plan
            .occupied
            .iter()
            .chain(&plan.nose)
            .fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |r, q| [r[0].min(q[0]), r[1].min(q[2]), r[2].max(q[0]), r[3].max(q[2])]);
        plan
    }
}

impl Plan {
    /// Ligne médiane de tout ce que le véhicule occupe et occupera : son
    /// corps puis sa trajectoire jusqu'au pare-chocs.
    fn occupancy(&self) -> impl Iterator<Item = [f32; 3]> + '_ {
        self.tail.iter().copied().chain(self.axle.iter().copied()).chain(self.nose.last().copied())
    }
}

/// Carré de la distance au sol de `p` au segment `ab` (infini si les
/// niveaux diffèrent : pont, tunnel).
fn segment_distance2(p: [f32; 3], a: [f32; 3], b: [f32; 3]) -> f32 {
    let (ab, ap) = ([b[0] - a[0], b[2] - a[2]], [p[0] - a[0], p[2] - a[2]]);
    let len = ab[0] * ab[0] + ab[1] * ab[1];
    let t = if len < 1e-6 { 0.0 } else { ((ap[0] * ab[0] + ap[1] * ab[1]) / len).clamp(0.0, 1.0) };
    if (p[1] - (a[1] + (b[1] - a[1]) * t)).abs() > LEVEL_GAP_M {
        return f32::MAX;
    }
    let (dx, dz) = (ap[0] - ab[0] * t, ap[1] - ab[1] * t);
    dx * dx + dz * dz
}

/// Polyligne sans les points intermédiaires des portions droites (écart de
/// moins de 5 cm à la corde), en gardant tels quels les `keep` premiers.
fn simplify(points: &[[f32; 3]], keep: usize) -> Vec<[f32; 3]> {
    let keep = keep.min(points.len());
    let mut out: Vec<[f32; 3]> = points[..keep].to_vec();
    let mut anchor = keep.saturating_sub(1);
    let mut i = keep;
    while i < points.len() {
        // Allonge la corde tant que tous les points restent tout près.
        let mut j = i;
        while j + 1 < points.len() {
            let (a, b) = (points[anchor], points[j + 1]);
            if points[anchor + 1..=j].iter().all(|p| segment_distance2(*p, a, b) < 0.0025) {
                j += 1;
            } else {
                break;
            }
        }
        out.push(points[j]);
        anchor = j;
        i = j + 1;
    }
    out
}

/// Où le pare-chocs de `a` entre dans ce qu'occupe `b`, en mètres parcourus
/// par `a`.
#[derive(Clone, Copy, Debug)]
struct Contact {
    s_in: f32,
    s_out: f32,
    /// Même sens de marche à l'endroit touché (`a` suit `b`).
    along: bool,
    /// Touché : le corps actuel de `b` (et non sa trajectoire à venir).
    body: bool,
}

fn contact(a: &Plan, b: &Plan) -> Option<Contact> {
    let reach = a.half_width + b.half_width + SIDE_MARGIN_M + a.swing + b.swing;
    let occupied = &b.occupied;
    let bb = b.bounds;
    let mut hit: Option<Contact> = None;
    // Écart (au-delà de la marge) du point précédent, pour situer l'entrée
    // entre deux points.
    let mut before = f32::MAX;
    let reach2 = reach * reach;
    for (j, p) in a.nose.iter().enumerate() {
        let s = j as f32 * PLAN_STEP_M;
        // Loin de tout ce qu'occupe `b` : rien à mesurer.
        if p[0] < bb[0] - reach || p[0] > bb[2] + reach || p[2] < bb[1] - reach || p[2] > bb[3] + reach {
            if hit.is_some() {
                break;
            }
            before = f32::MAX;
            continue;
        }
        let mut closest = (f32::MAX, 0usize);
        for (i, w) in occupied.windows(2).enumerate() {
            let d2 = segment_distance2(*p, w[0], w[1]);
            if d2 < closest.0 {
                closest = (d2, i);
            }
        }
        let touching = closest.0 < reach2;
        match (touching, &mut hit) {
            (true, None) => {
                let margin = closest.0.sqrt() - reach;
                let w = &occupied[closest.1..closest.1 + 2];
                let theirs = normalize(sub(w[1], w[0]));
                let (p0, p1) = if j + 1 < a.nose.len() { (a.nose[j], a.nose[j + 1]) } else { (a.tail[1], a.axle[0]) };
                let mine = normalize(sub(p1, p0));
                let s_in = if j == 0 || before == f32::MAX { s } else { s - PLAN_STEP_M * (-margin / (before - margin)).clamp(0.0, 1.0) };
                // Segments 0 et 1 : arrière → essieu arrière → essieu avant ;
                // le 2 porte le pare-chocs avant.
                hit = Some(Contact { s_in, s_out: s, along: mine[0] * theirs[0] + mine[2] * theirs[2] > 0.7, body: closest.1 <= 2 });
            }
            (true, Some(h)) => h.s_out = s,
            (false, Some(_)) => break,
            (false, None) => before = closest.0.sqrt() - reach,
        }
    }
    hit
}

/// Un cycle du graphe « qui cède à qui » (indices des arêtes), s'il y en a.
fn find_cycle(nodes: usize, edges: &[(usize, usize, f32, f32, bool)]) -> Option<Vec<usize>> {
    let mut out: Vec<Vec<usize>> = vec![Vec::new(); nodes];
    for (i, e) in edges.iter().enumerate() {
        out[e.0].push(i);
    }
    // 0 : pas vu, 1 : sur la pile, 2 : fini.
    let mut state = vec![0u8; nodes];
    let mut path: Vec<usize> = Vec::new();
    for start in 0..nodes {
        if state[start] != 0 {
            continue;
        }
        let mut stack: Vec<(usize, usize)> = vec![(start, 0)];
        state[start] = 1;
        while let Some(&mut (node, ref mut next)) = stack.last_mut() {
            if let Some(&e) = out[node].get(*next) {
                *next += 1;
                let to = edges[e].1;
                match state[to] {
                    0 => {
                        state[to] = 1;
                        path.push(e);
                        stack.push((to, 0));
                    }
                    1 => {
                        // Remonte le chemin jusqu'à `to`.
                        let mut cycle = vec![e];
                        for &p in path.iter().rev() {
                            cycle.push(p);
                            if edges[p].0 == to {
                                break;
                            }
                        }
                        if edges[e].1 == edges[e].0 {
                            return Some(vec![e]);
                        }
                        return Some(cycle);
                    }
                    _ => {}
                }
            } else {
                state[node] = 2;
                stack.pop();
                path.pop();
            }
        }
    }
    None
}

/// Un véhicule face à un conflit, pour décider qui passe.
#[derive(Clone, Copy, Debug)]
struct Side {
    /// Distance du pare-chocs à la zone de conflit, et à sa sortie (corps
    /// compris).
    s_in: f32,
    s_out: f32,
    speed: f32,
    /// 2 : axe prioritaire ou feu vert ; 1 : stop, cédez-le-passage, rouge.
    rank: u8,
    left: bool,
    from: Option<Leg>,
    serial: u32,
    /// Sa trajectoire bute sur le corps de l'autre : l'autre est en travers.
    blocked: bool,
    /// Déjà engagé dans le carrefour : il doit le dégager.
    entered: bool,
}

impl Side {
    /// Ne peut plus s'arrêter avant la zone, même en freinant fort (un
    /// véhicule arrêté peut toujours attendre).
    fn committed(&self) -> bool {
        self.speed > 0.5 && self.s_in < self.speed * self.speed / (2.0 * HARD_BRAKE)
    }

    /// Déjà dans la zone : l'autre ne passera pas avant qu'il en sorte.
    fn inside(&self) -> bool {
        self.s_in <= 0.0
    }

    fn eta(&self) -> f32 {
        arrival_s(self.s_in.max(0.0), self.speed)
    }

    /// Temps pour avoir entièrement dégagé la zone.
    fn clear_s(&self) -> f32 {
        arrival_s(self.s_out.max(0.0), self.speed)
    }
}

/// `a` passe-t-il avant `b` ?
fn goes_first(a: &Side, b: &Side) -> bool {
    // Celui qui est déjà en travers du chemin de l'autre doit dégager.
    match (a.blocked, b.blocked) {
        (true, false) => return false,
        (false, true) => return true,
        _ => {}
    }
    match (a.inside(), b.inside()) {
        (true, false) => return true,
        (false, true) => return false,
        _ => {}
    }
    // Qui est dans le carrefour le vide avant qu'un autre y entre (ceux qui
    // arrivent attendent à la ligne, `drive`).
    match (a.entered, b.entered) {
        (true, false) => return true,
        (false, true) => return false,
        _ => {}
    }
    match (a.committed(), b.committed()) {
        (true, false) => return true,
        (false, true) => return false,
        (true, true) => return (a.eta(), a.serial) < (b.eta(), b.serial),
        (false, false) => {}
    }
    // Règle, puis créneau : celui qui doit céder passe quand même s'il a
    // dégagé avant que l'autre n'arrive.
    let by_rule = if a.rank != b.rank {
        Some(a.rank > b.rank)
    } else if a.left != b.left && a.from != b.from {
        Some(!a.left)
    } else {
        None
    };
    match by_rule {
        Some(true) => b.clear_s() + CROSS_GAP_S >= a.eta(),
        Some(false) => a.clear_s() + CROSS_GAP_S < b.eta(),
        None => (a.eta(), a.serial) < (b.eta(), b.serial),
    }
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
    /// Tournées des bennes : installation (indice de service), bâtiments
    /// desservis, bennes en route au plus.
    rounds: Vec<ServiceRound>,
    rounds_key: (usize, u64),
    /// Lignes de bus qui roulent, et pour quel calcul des transports et
    /// quelle voirie.
    lines: Vec<LinePlan>,
    lines_key: (u32, u32),
    /// Taxis et cars (règles 16 et plus) : courses comptées dans les
    /// trajets, cars des gares (départ, route, sortie, cars visibles).
    taxis_on: bool,
    coaches: Vec<CoachPlan>,
    coaches_key: (u32, u32),
    coach_credit: f32,
    /// Taxis qui attendent une place au bord de leur station.
    hails: Vec<Hail>,
    network_serial: u32,
    /// Passages piétons de chaque ruban (abscisses) : on n'y naît ni ne s'y gare.
    zebras: HashMap<u32, Vec<[f32; 2]>>,
    /// Horloge des feux (s de jeu), partagée avec leur dessin.
    clock: f32,
    serials: u32,
    /// Compteurs : pas refusés par le garde-fou, véhicules retirés après un
    /// long blocage.
    pub(crate) guard_stops: u32,
    pub(crate) stuck_removed: u32,
}

impl Vehicle {
    /// Vitesse (m/s).
    #[must_use]
    pub fn speed(&self) -> f32 {
        self.speed
    }

    /// Bus de ligne : identifiant de la ligne.
    #[must_use]
    pub fn line(&self) -> Option<u32> {
        self.run.as_ref().map(|r| r.line)
    }

    /// Bus de ligne à l'arrêt, portes ouvertes.
    #[must_use]
    pub fn dwelling(&self) -> bool {
        self.run.as_ref().is_some_and(|r| r.dwell > 0.0)
    }

    /// Avant du véhicule, au sol (x, z).
    #[must_use]
    pub fn nose(&self) -> [f32; 2] {
        [self.front[0], self.front[2]]
    }

    /// Essieu arrière, au sol (x, z).
    #[must_use]
    pub fn tail(&self) -> [f32; 2] {
        [self.back[0], self.back[2]]
    }

    /// Numéro unique du véhicule.
    #[must_use]
    pub fn serial(&self) -> u32 {
        self.serial
    }

    /// Arrivé, il s'efface.
    #[must_use]
    pub fn leaving(&self) -> bool {
        self.leaving
    }

    /// Bus de ligne aux portes ouvertes (ou taxi à sa station), pour la
    /// foule.
    #[must_use]
    pub fn open_door(&self) -> Option<crate::pedestrians::OpenDoor> {
        if self.hail > 0.0 {
            return Some(crate::pedestrians::OpenDoor { at: self.nose(), line: TAXI_DOOR | self.stand, seats: 1 });
        }
        let run = self.run.as_ref().filter(|r| r.dwell > 0.0)?;
        Some(crate::pedestrians::OpenDoor { at: self.nose(), line: run.line, seats: u8::MAX })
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
            rounds: Vec::new(),
            rounds_key: (0, 0),
            lines: Vec::new(),
            lines_key: (u32::MAX, 0),
            taxis_on: false,
            coaches: Vec::new(),
            coaches_key: (u32::MAX, 0),
            coach_credit: 0.0,
            hails: Vec::new(),
            network_serial: 0,
            zebras: HashMap::new(),
            clock: 0.0,
            serials: 0,
            guard_stops: 0,
            stuck_removed: 0,
        }
    }
}

impl TrafficView {
    #[must_use]
    /// Une voiture de `a` à `b` (au sol, sur les routes les plus proches),
    /// partie du début de son trajet : son numéro.
    pub fn launch_between(&mut self, world: &World, a: [f32; 2], b: [f32; 2]) -> Option<u32> {
        let fx = |x: f32| sim_core::Fixed::from_raw((f64::from(x) * 65_536.0) as i64);
        let point = |p: [f32; 2]| sim_core::Point::new(fx(p[0]), fx(p[1]));
        let near = |p: [f32; 2]| world.roads().nearest_on_road(point(p), sim_core::Fixed::from_int(6)).map(|(s, _, _)| s);
        let route = sim_core::traffic::route_between(world.roads(), near(a)?, (near(b)?, point(b)), world.current_tick())?;
        let before = self.vehicles.len();
        if !self.launch(route, a, b, Launch { duty: None, freight: false, hail: None }, false) || self.vehicles.len() == before {
            return None;
        }
        self.vehicles.last().map(|v| v.serial)
    }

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
        // Les arrêts des bus de ligne se recalent (`refresh_lines`).
        self.network_serial = self.network_serial.wrapping_add(1);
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
                let (e0, e1) = network.range(v.legs[last]);
                v.end = v.end.max(end).min((e1 - PARK_MARGIN_M).max(e0));
            }
            true
        });
    }

    /// Trajets et destinations, d'après le dernier balayage de la simulation.
    fn refresh_trips(&mut self, world: &World) {
        self.refresh_rounds(world);
        let traffic = world.traffic();
        if traffic.generation() == self.generation {
            return;
        }
        self.generation = traffic.generation();
        self.cumulative.clear();
        // Règles 16 et plus : les taxis du trajet roulent aussi.
        self.taxis_on = world.taxis_on();
        let mut sum = 0;
        for trip in traffic.trips() {
            sum += u64::from(trip.vehicles) + u64::from(trip.taxis);
            self.cumulative.push(sum);
        }
        let of = |kind| world.buildings().iter().filter(|(_, b)| b.kind == kind && b.complete).map(|(id, _)| id).collect();
        self.shops = of(BuildingKind::Shop);
        self.factories = of(BuildingKind::Factory);
    }

    /// Tournées des bennes, ambulances et corbillards, d'après la dernière
    /// tournée de la simulation.
    fn refresh_rounds(&mut self, world: &World) {
        let (garbage, health) = (world.garbage(), world.health());
        let n = world.services().len();
        let police = world.police();
        let education = world.education();
        let rate = |i: usize| {
            garbage.map_or(0, |g| g.rate_kg_day(i))
                + health.map_or(0, |h| h.rate_per_day(i))
                + police.map_or(0, |p| p.rate_per_day(i))
                + education.map_or(0, |e| u64::from(e.students(i)))
        };
        // Feux : la moindre intervention doit se voir tout de suite.
        let fire = world.fire();
        let blazes = fire.map_or(0, |f| f.blazes().map(|(slot, b)| (slot as u64 + 1) * (1 + u64::from(b.truck.is_some()))).sum::<u64>());
        let key = (n, (0..n).map(rate).sum::<u64>() ^ (blazes << 32));
        if key == self.rounds_key {
            return;
        }
        self.rounds_key = key;
        self.rounds.clear();
        for (i, service) in world.services().iter().enumerate() {
            let kind = service.kind;
            let ids = |slots: &[u32], keep: &dyn Fn(usize) -> bool| -> Vec<BuildingId> {
                let wanted: Vec<BuildingId> = slots.iter().filter(|s| keep(**s as usize)).take(400).map(|s| BuildingId::new(*s)).collect();
                if wanted.is_empty() { slots.iter().take(400).map(|s| BuildingId::new(*s)).collect() } else { wanted }
            };
            // Véhicules en route : selon ce qui est fait, un au moins.
            let busy = |done: u64, per_vehicle: u64, fleet: u32| (done.div_ceil(per_vehicle.max(1)) as usize).clamp(1, fleet.max(1) as usize);
            if let Some(g) = garbage.filter(|g| g.rate_kg_day(i) > 0) {
                let served = ids(g.round_of(i), &|_| true);
                self.rounds.push(ServiceRound {
                    service: i,
                    duty: Duty::Garbage,
                    served,
                    busy: busy(g.rate_kg_day(i), sim_core::garbage::TRUCK_KG_DAY, service.garbage_trucks()),
                });
            }
            if let Some(h) = health.filter(|h| h.rate_per_day(i) > 0) {
                let (duty, fleet, per_day) = if service.ambulances() > 0 {
                    (Duty::Ambulance, service.ambulances(), service.patients_per_day())
                } else {
                    (Duty::Hearse, kind.hearses(), service.bodies_per_day())
                };
                let served = ids(h.round_of(i), &|slot| if duty == Duty::Ambulance { h.sick_at(slot) > 0 } else { h.bodies_at(slot) > 0 });
                let per_vehicle = per_day / u64::from(fleet.max(1));
                self.rounds.push(ServiceRound { service: i, duty, served, busy: busy(h.rate_per_day(i), per_vehicle, fleet) });
            }
            // Patrouilles : vers les bâtiments qui ont des affaires ouvertes,
            // au moins deux voitures dehors (elles patrouillent aussi sans
            // affaire).
            if let Some(p) = police.filter(|_| service.patrol_cars() > 0) {
                let served = ids(p.round_of(i), &|slot| p.cases_at(slot) > 0);
                let fleet = service.patrol_cars();
                let per_vehicle = service.cases_per_day() / u64::from(fleet.max(1));
                let busy = busy(p.rate_per_day(i), per_vehicle, fleet).max(2.min(fleet as usize));
                self.rounds.push(ServiceRound { service: i, duty: Duty::Police, served, busy });
            }
            // Bus scolaires : vers les logements dont les enfants vont à
            // cette école, un bus pour 50 élèves.
            if let (Some(e), Some(level)) = (education.filter(|_| kind.school_buses() > 0 && education.is_some_and(|e| e.students(i) > 0)), kind.school_level())
            {
                let served: Vec<BuildingId> =
                    e.round_of(i).iter().filter(|s| e.school_of(**s as usize, level) == Some(i)).take(400).map(|s| BuildingId::new(*s)).collect();
                if !served.is_empty() {
                    let busy = busy(u64::from(e.students(i)), PUPILS_PER_BUS, kind.school_buses());
                    self.rounds.push(ServiceRound { service: i, duty: Duty::SchoolBus, served, busy });
                }
            }
            // Pompiers : vers les feux où cette caserne a envoyé un camion,
            // autant que de camions dehors.
            if let Some(f) = fire.filter(|_| service.fire_trucks() > 0) {
                let served: Vec<BuildingId> =
                    f.blazes().filter(|(_, b)| b.truck.is_some_and(|(station, _)| station == i)).map(|(slot, _)| BuildingId::new(slot as u32)).collect();
                if !served.is_empty() {
                    let busy = served.len().min(service.fire_trucks() as usize);
                    self.rounds.push(ServiceRound { service: i, duty: Duty::Fire, served, busy });
                }
            }
        }
    }

    /// Bus des lignes : un par bus en service dans la simulation, sur le
    /// tracé de sa ligne. Un tracé changé (ou une ligne supprimée) renvoie
    /// ses bus au dépôt ; une voirie refaite recale leurs arrêts.
    fn refresh_lines(&mut self, world: &World) {
        let key = world.transit().map_or((u32::MAX, self.network_serial), |t| (t.revision(), self.network_serial));
        if key != self.lines_key {
            self.lines_key = key;
            self.lines = world.transit().map_or_else(Vec::new, |t| (0..t.lines().len()).filter_map(|i| self.line_plan(t, i)).collect());
            for v in &mut self.vehicles {
                let Some(run) = v.run.as_mut() else { continue };
                match self.lines.iter().find(|p| p.line == run.line && p.route == v.route && p.legs == v.legs) {
                    Some(plan) => {
                        run.stops.clone_from(&plan.stops);
                        run.next %= run.stops.len().max(1);
                        v.paint = plan.paint;
                    }
                    None => v.leaving = true,
                }
            }
        }
        // Trop de bus (moins demandés) : les derniers rentrent.
        for k in 0..self.lines.len() {
            let (line, running) = (self.lines[k].line, self.lines[k].running);
            let mut seen = 0;
            for v in self.vehicles.iter_mut().filter(|v| !v.leaving && v.line() == Some(line)) {
                seen += 1;
                if seen > running {
                    v.leaving = true;
                }
            }
        }
        // Il en manque : un de plus, à l'arrêt qui partage la ligne.
        for k in 0..self.lines.len() {
            let plan = &self.lines[k];
            let rolling = self.vehicles.iter().filter(|v| !v.leaving && v.line() == Some(plan.line)).count();
            if rolling < plan.running {
                let stop = rolling * plan.stops.len() / plan.running.max(1);
                self.spawn_line_bus(k, stop % plan.stops.len());
            }
        }
    }

    /// Cars des gares routières : un plan par gare dont les cars roulent.
    fn refresh_coaches(&mut self, world: &World) {
        let key = world.transit().map_or((u32::MAX, self.network_serial), |t| (t.revision(), self.network_serial));
        if key == self.coaches_key {
            return;
        }
        self.coaches_key = key;
        self.coaches.clear();
        let Some(transit) = world.transit().filter(|t| t.taxis_on()) else { return };
        let flat = |p: sim_core::Point| [p.x.to_f32(), p.y.to_f32()];
        for status in transit.coaches().status().iter().filter(|s| s.state == sim_core::coach::CoachState::Running) {
            let Some(index) = world.services().iter().position(|s| s.id == status.station) else { continue };
            let Some((segment, face)) = world.service_road(index) else { continue };
            let Some(exit) = status.exit.and_then(|n| sim_core::coach::exit_point(world.roads(), n)) else { continue };
            let Some(&(last, _)) = status.route.last() else { continue };
            let back = sim_core::traffic::route_between(world.roads(), last, (segment, face), world.current_tick());
            // Sur la carte, un car passe 2 × l'aller par rotation.
            let shown = (u64::from(status.departures) * 2 * status.one_way_ms).div_ceil(3_600_000) as usize;
            self.coaches.push(CoachPlan {
                out: status.route.clone(),
                back,
                station: flat(face),
                exit: flat(exit),
                visible: shown.clamp(1, status.coaches.max(1) as usize),
            });
        }
    }

    /// Un car au hasard : de la gare vers la sortie, ou retour.
    fn spawn_coach(&mut self, anywhere: bool) {
        if self.coaches.is_empty() {
            return;
        }
        let k = (self.random() % self.coaches.len() as u64) as usize;
        let outbound = self.unit() < 0.5;
        let plan = &self.coaches[k];
        let (route, a, b) = match (&plan.back, outbound) {
            (Some(back), false) => (back.clone(), plan.exit, plan.station),
            _ => (plan.out.clone(), plan.station, plan.exit),
        };
        self.launch(route, a, b, Launch { duty: Some(Duty::Coach), freight: false, hail: None }, anywhere);
    }

    /// Tracé et arrêts d'une ligne qui roule, sur la voirie dessinée.
    fn line_plan(&self, transit: &sim_core::Transit, index: usize) -> Option<LinePlan> {
        let status = transit.status(index)?;
        let route = status.route.as_ref().filter(|_| status.running > 0)?;
        let line = &transit.lines()[index];
        let network = &self.network;
        let legs = network.legs(&route.route)?;
        if legs.len() < 2 || legs.first() != legs.last() {
            return None;
        }
        // Élément du tracé → tronçon (comme `legs`, qui fusionne les suites).
        let mut map = Vec::with_capacity(route.route.len());
        let mut previous = None;
        let mut li = 0usize;
        for (segment, along) in &route.route {
            let &(strip, same, _, _) = network.pieces.get(&segment.raw())?;
            let leg = Leg { strip, forward: *along == same };
            if previous.is_some_and(|p| p != leg) {
                li += 1;
            }
            previous = Some(leg);
            map.push(li);
        }
        let length = fleet()[if line.tram { TRAM } else { CITY_BUS }].length().min(fleet()[CITY_BUS].length());
        let mut stops = Vec::with_capacity(line.stops.len());
        for (k, &(ri, _)) in route.stops.iter().take(line.stops.len()).enumerate() {
            let place = transit.place(transit.stop_index(line.stops[k])?)?;
            let li = if map[ri] + 1 == legs.len() { 0 } else { map[ri] };
            let d = network.project(route.route[ri].0, legs[li], [place.point.x.to_f32(), place.point.y.to_f32()]);
            let (r0, r1) = network.range(legs[li]);
            // L'avant un peu après le poteau : la porte avant au droit de l'arrêt.
            stops.push((li, (d + 4.0).min(r1 - 1.0).max((r0 + length).min(r1 - 1.0))));
        }
        let rgb = line.rgb();
        Some(LinePlan {
            line: line.id,
            route: route.route.clone(),
            legs,
            stops,
            running: status.running as usize,
            paint: rgb.map(|c| f32::from(c) / 255.0),
            tram: line.tram,
        })
    }

    /// Un bus de la ligne `k` qui part de l'arrêt `stop` (portes ouvertes).
    fn spawn_line_bus(&mut self, k: usize, stop: usize) {
        let plan = &self.lines[k];
        let Some(&(leg_index, d)) = plan.stops.get(stop) else { return };
        let leg = plan.legs[leg_index];
        let Some(&lat) = self.network.lanes(leg).first() else { return };
        let kind = if plan.tram { TRAM } else { CITY_BUS };
        let model = &fleet()[kind];
        let (front, t) = self.network.pose(leg, d, lat);
        let back = [front[0] - t[0] * model.wheelbase, front[1], front[2] - t[1] * model.wheelbase];
        let shape = Shape::of(model, front, back, 1.0);
        if self.vehicles.iter().any(|o| shape.touches(&Shape::vehicle(o))) {
            return;
        }
        // Personne juste derrière (il ne pourrait plus freiner) ni devant,
        // sur ce tronçon ou en train d'y entrer : le bus attendra.
        let crowded = self.vehicles.iter().any(|o| {
            let gap = d - o.d;
            let here = o.connector.is_none() && o.legs.get(o.leg) == Some(&leg) && (-model.length() - 4.0..40.0).contains(&gap);
            let near = (o.front[0] - front[0]).powi(2) + (o.front[2] - front[2]).powi(2) < 20.0 * 20.0;
            // Qui va entrer dans ce tronçon par un raccord, si l'arrêt est
            // près de son entrée (il n'aurait pas la place de freiner).
            let entering = o.connector.is_some()
                && o.legs.get(o.leg + 1) == Some(&leg)
                && d - self.network.range(leg).0 < model.length() + o.speed * o.speed / (2.0 * BRAKE) + fleet()[o.model].front + 8.0;
            here || (o.connector.is_some() && near) || entering
        });
        if crowded {
            return;
        }
        let run = LineRun { line: plan.line, stops: plan.stops.clone(), next: stop, dwell: DWELL_S };
        let (route, legs, paint) = (plan.route.clone(), plan.legs.clone(), plan.paint);
        let habit = (self.random() % 8) as u8;
        self.serials = self.serials.wrapping_add(1);
        self.vehicles.push(Vehicle {
            model: kind,
            paint,
            duty: Some(Duty::Line),
            route,
            legs,
            leg: leg_index,
            connector: None,
            d,
            end: f32::MAX,
            lane: 0,
            next_lane: 0,
            lat,
            habit,
            pace: 1.0,
            speed: 0.0,
            braking: false,
            front,
            back,
            roll: 0.0,
            scale: 0.0,
            leaving: false,
            stuck: 0.0,
            halted: false,
            held: 0.0,
            run: Some(Box::new(run)),
            hail: 0.0,
            stand: 0,
            trail: [[0.0; 3]; 2],
            serial: self.serials,
        });
        if let Some(v) = self.vehicles.last_mut().filter(|v| v.model == TRAM) {
            v.drag_trail(true);
        }
    }

    /// Une tournée de service au hasard : installation, bâtiment, aller ?,
    /// rôle. Bennes et corbillards roulent de jour ; ambulances, police et
    /// pompiers toujours. Un feu qui attend son camion passe d'abord, et
    /// le camion va vers le feu.
    fn service_trip(&mut self, hour: f32) -> Option<(usize, BuildingId, bool, Duty)> {
        let fire_rolling = self.vehicles.iter().filter(|v| v.duty == Some(Duty::Fire)).count();
        let fire_wanted: usize = self.rounds.iter().filter(|r| r.duty == Duty::Fire).map(|r| r.busy).sum();
        if fire_rolling < fire_wanted {
            let rounds: Vec<usize> = (0..self.rounds.len()).filter(|k| self.rounds[*k].duty == Duty::Fire).collect();
            let k = rounds[(self.random() % rounds.len() as u64) as usize];
            let pick = (self.random() % self.rounds[k].served.len() as u64) as usize;
            let round = &self.rounds[k];
            return Some((round.service, round.served[pick], true, Duty::Fire));
        }
        if self.rounds.is_empty() || self.unit() > 0.2 {
            return None;
        }
        let k = (self.random() % self.rounds.len() as u64) as usize;
        let duty = self.rounds[k].duty;
        if !matches!(duty, Duty::Ambulance | Duty::Police | Duty::Fire | Duty::SchoolBus) && !(6.0..19.0).contains(&hour) {
            return None;
        }
        if duty == Duty::SchoolBus && !school_run(hour) {
            return None;
        }
        let wanted: usize = self.rounds.iter().filter(|r| r.duty == duty).map(|r| r.busy).sum();
        let rolling = self.vehicles.iter().filter(|v| v.duty == Some(duty)).count();
        let count = self.rounds[k].served.len() as u64;
        if rolling >= wanted || count == 0 {
            return None;
        }
        let pick = (self.random() % count) as usize;
        let round = &self.rounds[k];
        let (service, building) = (round.service, round.served[pick]);
        // Bus scolaire : le matin surtout vers l'école, l'après-midi surtout
        // vers les logements.
        let outbound = if duty == Duty::SchoolBus { self.unit() < if hour < 12.0 { 0.25 } else { 0.75 } } else { self.unit() < 0.5 };
        Some((service, building, outbound, duty))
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
        self.refresh_lines(world);
        self.refresh_coaches(world);
        let target = self.target(hour);
        if !self.populated && target > 0 {
            self.populated = true;
            for _ in 0..target {
                self.spawn(world, hour, true);
            }
            for _ in 0..self.coaches.iter().map(|c| c.visible).sum::<usize>() {
                self.spawn_coach(true);
            }
        }
        if dt <= 0.0 {
            return;
        }
        self.retry_hails(dt);
        // Cars : autant que de cars sur la carte, d'heure en heure.
        let coaches = self.vehicles.iter().filter(|v| v.duty == Some(Duty::Coach) && !v.leaving).count();
        if coaches < self.coaches.iter().map(|c| c.visible).sum::<usize>() {
            self.coach_credit += dt / 20.0;
            if self.coach_credit >= 1.0 {
                self.coach_credit = 0.0;
                self.spawn_coach(false);
            }
        }
        // Les bus de ligne et les cars ne comptent pas : ils suivent la
        // simulation.
        let cars = self.vehicles.iter().filter(|v| v.run.is_none() && v.duty != Some(Duty::Coach)).count();
        if cars < target {
            // La circulation rejoint sa cible en une dizaine de secondes.
            self.spawn_credit = (self.spawn_credit + dt * ((target - cars) as f32 * 0.12).max(0.5)).min(8.0);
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
                    (true, true) => {
                        if d - before < after - d {
                            before
                        } else {
                            after
                        }
                    }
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
        let lot = |id: BuildingId| world.buildings().get(id).and_then(|b| world.lots().at(b.tile)).map(|l| (l.segment, l.center));
        let flat = |p: sim_core::Point| [p.x.to_f32(), p.y.to_f32()];
        // Véhicule de service : de l'installation à un bâtiment qu'elle
        // dessert, ou retour.
        let duty = self.service_trip(hour);
        let (mut taxi, mut stand) = (false, None);
        let errand = duty.and_then(|(service, building, outbound, _)| {
            let (seg, face) = world.service_road(service)?;
            let (lot_seg, lot_point) = lot(building)?;
            let (from, to, a, b) = if outbound { (seg, (lot_seg, lot_point), face, lot_point) } else { (lot_seg, (seg, face), lot_point, face) };
            let (a, b) = (flat(a), flat(b));
            sim_core::traffic::route_between(world.roads(), from, to, world.current_tick()).map(|route| (a, b, route))
        });
        let freight = errand.is_none() && !self.shops.is_empty() && !self.factories.is_empty() && self.unit() < 0.06;
        let (from, to, route) = if errand.is_some() {
            (BuildingId::new(0), BuildingId::new(0), errand.as_ref().map(|g| g.2.clone()))
        } else if freight {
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
            // Au-delà des voitures du trajet : un de ses taxis.
            let before = index.checked_sub(1).map_or(0, |i| self.cumulative[i]);
            taxi = roll - before >= u64::from(trip.vehicles);
            stand = trip.taxi.flatten();
            // Matin : surtout vers le travail ; soir : surtout le retour.
            let home_bound = if hour < 11.0 {
                0.15
            } else if hour < 15.0 {
                0.5
            } else {
                0.85
            };
            if self.unit() < home_bound {
                stand = None;
                (trip.work, trip.home, None)
            } else {
                (trip.home, trip.work, Some(trip.route.clone()))
            }
        };
        // Taxi pris à sa station (à l'aller, en apparaissant) : de la
        // station au travail.
        if let Some(id) = stand.filter(|_| taxi && !anywhere) {
            let place = world.transit().and_then(|t| t.place(t.stop_index(id)?));
            let hailed = place.and_then(|place| {
                let (lot_seg, lot_point) = lot(to)?;
                // Du côté de la station : on part dans son sens de marche.
                let mut route = sim_core::traffic::route_between(world.roads(), place.segment, (lot_seg, lot_point), world.current_tick())?;
                if route.len() == 1 {
                    route[0].1 = place.forward;
                }
                let route = Some(route).filter(|r| r[0].1 == place.forward)?;
                Some((route, flat(place.point), flat(lot_point)))
            });
            if let Some((route, a, b)) = hailed {
                // Pas la place au bord de la station : il réessaie un moment.
                let how = Launch { duty: Some(Duty::Taxi), freight: false, hail: Some(id) };
                if !self.launch(route.clone(), a, b, how, anywhere) && self.hails.len() < 8 {
                    self.hails.push(Hail { route, a, b, stand: id, wait: HAIL_RETRY_S });
                }
                return;
            }
        }
        let route = route.or_else(|| sim_core::traffic::route(world.roads(), world.lots(), world.buildings(), from, to, world.current_tick()));
        let Some(route) = route else { return };
        let ends = errand.as_ref().map(|g| (g.0, g.1)).or_else(|| Some((flat(lot(from)?.1), flat(lot(to)?.1))));
        let Some((a, b)) = ends else { return };
        let duty = if taxi { Some(Duty::Taxi) } else { duty.map(|d| d.3).filter(|_| errand.is_some()) };
        self.launch(route, a, b, Launch { duty, freight, hail: None }, anywhere);
    }

    /// Taxis en attente d'une place à leur station : un nouvel essai.
    fn retry_hails(&mut self, dt: f32) {
        let hails = std::mem::take(&mut self.hails);
        for mut h in hails {
            h.wait -= dt;
            let how = Launch { duty: Some(Duty::Taxi), freight: false, hail: Some(h.stand) };
            if !self.launch(h.route.clone(), h.a, h.b, how, false) && h.wait > 0.0 {
                self.hails.push(h);
            }
        }
    }

    /// Met en route un véhicule de `a` à `b` par `route`, s'il y a la place.
    fn launch(&mut self, mut route: Vec<(SegmentId, bool)>, a: [f32; 2], b: [f32; 2], how: Launch, anywhere: bool) -> bool {
        let Launch { duty, freight, hail } = how;
        if let [(segment, along)] = route.as_mut_slice() {
            // Même rue : le sens dépend des positions (un taxi pris à sa
            // station garde le sien, ou ne part pas).
            let Some(&(strip, same, _, _)) = self.network.pieces.get(&segment.raw()) else { return false };
            let leg = Leg { strip, forward: *along == same };
            if self.network.project(*segment, leg, a) > self.network.project(*segment, leg, b) {
                if hail.is_some() {
                    return false;
                }
                *along = !*along;
            }
        }
        let Some(legs) = self.network.legs(&route) else { return false };
        let (Some(first), Some(last)) = (legs.first().copied(), legs.last().copied()) else { return false };
        let start = self.network.project(route[0].0, first, a);
        let end = self.network.project(route[route.len() - 1].0, last, b);
        let (r0, r1) = self.network.range(first);
        let (e0, e1) = self.network.range(last);
        let duty_model = duty.map(|d| match d {
            Duty::Garbage => GARBAGE_TRUCK,
            Duty::Ambulance => AMBULANCE,
            Duty::Hearse => VAN,
            Duty::Police => POLICE_CAR,
            Duty::Fire => FIRE_TRUCK,
            Duty::SchoolBus => SCHOOL_BUS,
            Duty::Line => CITY_BUS,
            Duty::Taxi => TAXI,
            Duty::Coach => COACH,
        });
        let length = if let Some(m) = duty_model { fleet()[m].length() } else { fleet()[..=TRUCK].iter().map(VehicleModel::length).fold(4.5, f32::max) };
        // On se gare avant le bout de la rue : l'avant ne déborde jamais
        // dans le carrefour (ni sur la rue d'après).
        let (e0, e1) = (e0.min(e1), (e1.max(e0) - PARK_MARGIN_M).max(e0.min(e1)));
        let Some(end) = self.off_zebra(last, end.clamp(e0, e1), length, e0, e1) else { return false };
        // Un bus arrêté tient tout entier dans sa dernière rue : son arrière
        // ne déborde pas dans le carrefour.
        if length >= LONG_M && end - e0 < length + 2.0 {
            return false;
        }
        let r1 = (r1 - 1.0).max(r0);
        let Some(mut d) = self.off_zebra(first, start.clamp(r0, r1), length, r0, r1) else { return false };
        if legs.len() == 1 && end - d < 12.0 {
            return false;
        }
        let mut leg = 0;
        if anywhere {
            // Répartit les véhicules le long de leur trajet.
            leg = (self.random() % legs.len() as u64) as usize;
            let (a, b) = self.network.range(legs[leg]);
            let lo = if leg == 0 { d } else { a };
            let hi = if leg + 1 == legs.len() { end } else { b };
            if hi - lo < 6.0 {
                return false;
            }
            let at = lo + (hi - lo) * self.unit() * 0.9;
            let Some(at) = self.off_zebra(legs[leg], at, length, lo, hi) else { return false };
            d = at;
        }
        let model = if let Some(m) = duty_model {
            m
        } else if freight {
            if self.unit() < 0.6 { TRUCK } else { VAN }
        } else {
            // Règles 16 et plus : les taxis sont ceux des courses.
            let weights: Vec<u32> = fleet().iter().enumerate().map(|(i, m)| if i == TRUCK || (i == TAXI && self.taxis_on) { 0 } else { m.weight }).collect();
            self.weighted(&weights)
        };
        let paint = if duty == Some(Duty::Hearse) {
            HEARSE_PAINT
        } else if duty == Some(Duty::Coach) {
            COACH_PAINT
        } else if model == TRUCK || (model == VAN && self.unit() < 0.7) {
            PAINTS[0].0
        } else {
            PAINTS[self.weighted(&PAINTS.map(|p| p.1))].0
        };
        let lanes = self.network.lanes(legs[leg]).len() as u8;
        let habit = (self.random() % 8) as u8;
        let lane = if anywhere { habit % lanes.max(1) } else { 0 };
        // Place libre ?
        let length = fleet()[model].length();
        // devant : la longueur et une marge ; derrière : de quoi freiner pour
        // qui arrive dans cette voie, raccords compris.
        let key = Track::Lane(legs[leg], lane);
        let models = fleet();
        if self.vehicles.iter().any(|v| {
            let behind = v.speed * v.speed / (2.0 * BRAKE) + models[v.model].front + 4.0;
            if v.track() == key {
                // Devant : sa longueur à lui (un bus est long) et, lancé,
                // de quoi freiner.
                let ahead = length.max(models[v.model].length()) + 6.0 + if anywhere { 8.0 } else { 0.0 };
                v.d - d < ahead && d - v.d < length + behind
            } else {
                v.connector.is_some()
                    && v.legs.get(v.leg + 1) == Some(&legs[leg])
                    && v.next_lane == lane
                    && d - self.network.range(legs[leg]).0 < length + behind
            }
        }) {
            return false;
        }
        let strip = &self.network.strips[legs[leg].strip as usize];
        let side = if legs[leg].forward { 1.0 } else { -1.0 };
        // Au départ, le véhicule quitte le bord de la chaussée.
        let lat = if anywhere || length >= LONG_M { self.network.lanes(legs[leg])[lane as usize] } else { side * (strip.half - 0.9) };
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
        // Personne à cet endroit, à un mètre près.
        let shape = Shape::of(&fleet()[model], front, back, 1.0);
        if self.vehicles.iter().any(|o| shape.touches(&Shape::vehicle(o))) {
            return false;
        }
        let pace = 0.88 + 0.2 * self.unit();
        self.serials = self.serials.wrapping_add(1);
        self.vehicles.push(Vehicle {
            model,
            paint,
            duty,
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
            held: 0.0,
            run: None,
            hail: if hail.is_some() { HAIL_S } else { 0.0 },
            stand: hail.unwrap_or(0),
            trail: [[0.0; 3]; 2],
            serial: self.serials,
        });
        true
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
                out.entry(junction).or_default().push(Approach { vehicle: k, from, control: entry.control, inside, eta, speed: v.speed });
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

    /// Conflits entre trajectoires autour des carrefours : pour chaque
    /// véhicule qui doit céder, (distance d'arrêt pour l'IDM, vitesse de
    /// l'obstacle).
    ///
    /// Prennent part : ceux qui sont dans un carrefour (sur un raccord, ou
    /// dont l'arrière n'en est pas encore sorti), et la tête de chaque file
    /// qui en approche. Deux d'entre eux sont comparés dès que leurs
    /// trajectoires prévues se rapprochent, quel que soit le carrefour.
    fn conflict_leaders(&self) -> Vec<Option<(f32, f32)>> {
        let network = &self.network;
        let models = fleet();
        let mut out: Vec<Option<(f32, f32)>> = vec![None; self.vehicles.len()];
        // (véhicule, tronçon dont il franchit le bout, distance à sa ligne)
        let mut members: Vec<(usize, Option<Leg>, f32)> = Vec::new();
        let mut heads: FastMap<Track, usize> = FastMap::default();
        for (k, v) in self.vehicles.iter().enumerate() {
            let m = &models[v.model];
            let leg = v.legs[v.leg];
            if v.connector.is_some() {
                members.push((k, Some(leg), 0.0));
                continue;
            }
            let to_exit = network.range(leg).1 - v.d - m.front;
            if v.leg + 1 < v.legs.len() && to_exit < 45.0 {
                match heads.get(&v.track()) {
                    Some(&i) if members[i].2 <= to_exit => {}
                    Some(&i) => members[i] = (k, Some(leg), to_exit),
                    None => {
                        heads.insert(v.track(), members.len());
                        members.push((k, Some(leg), to_exit));
                    }
                }
            } else if v.leg > 0 && v.d - m.wheelbase - m.rear < network.range(leg).0 + if m.length() >= LONG_M { 6.0 } else { 1.0 } {
                members.push((k, None, 0.0));
            }
        }
        if members.len() < 2 {
            return out;
        }
        let plans: Vec<Plan> = members
            .iter()
            .map(|&(k, from, to_exit)| {
                let v = &self.vehicles[k];
                let mut reach = (v.speed * v.speed / (2.0 * BRAKE) + 30.0).min(PLAN_REACH_M);
                // Retenu à sa ligne (feu rouge, orange où l'on peut s'arrêter,
                // stop pas encore marqué) : sa trajectoire s'arrête là.
                if let (Some(from), false) = (from, v.connector.is_some()) {
                    let entry = network.entry(from);
                    let to_line = to_exit - entry.line;
                    let held = match entry.control {
                        Control::Lights => match light(self.clock, entry.light) {
                            Light::Red => true,
                            Light::Amber => to_line >= v.speed * v.speed / (2.0 * 3.0) - 0.5,
                            Light::Green => false,
                        },
                        Control::Stop => !v.halted,
                        Control::Priority | Control::GiveWay => false,
                    };
                    if held && to_line > -0.3 {
                        reach = reach.min(to_line.max(0.0));
                    }
                }
                network.plan(v, reach)
            })
            .collect();
        let boxes: Vec<[f32; 4]> = plans.iter().map(|p| p.bounds).collect();
        // Décisions : (qui cède, à qui, distance d'arrêt, vitesse de
        // l'obstacle, simple règle de priorité plutôt qu'obstacle physique).
        let mut edges: Vec<(usize, usize, f32, f32, bool)> = Vec::new();
        let side = |x: usize, c: &Contact| {
            let (k, from, _) = members[x];
            let v = &self.vehicles[k];
            let (rank, left) = match from {
                Some(from) => {
                    let entry = network.entry(from);
                    let rank = match entry.control {
                        Control::Priority => 2,
                        Control::Lights => {
                            if light(self.clock, entry.light) == Light::Red {
                                1
                            } else {
                                2
                            }
                        }
                        Control::Stop | Control::GiveWay => 1,
                    };
                    let turn = v.legs.get(v.leg + 1).map_or(0.0, |n| network.turn(from, *n));
                    (rank, turn < -0.5)
                }
                None => (2, false),
            };
            // Impatience : après une longue attente, on force le passage (les
            // autres, pas encore engagés, peuvent s'arrêter).
            let (rank, left) = if v.stuck > IMPATIENT_S { (3, false) } else { (rank, left) };
            Side {
                s_in: c.s_in,
                s_out: c.s_out + models[v.model].length(),
                speed: v.speed,
                rank,
                left,
                from,
                serial: v.serial,
                blocked: c.body,
                entered: v.connector.is_some() || from.is_none(),
            }
        };
        let margin = 3.0;
        for x in 0..members.len() {
            for y in x + 1..members.len() {
                let (ba, bb) = (boxes[x], boxes[y]);
                if ba[0] - margin > bb[2] || bb[0] - margin > ba[2] || ba[1] - margin > bb[3] || bb[1] - margin > ba[3] {
                    continue;
                }
                let (ka, kb) = (members[x].0, members[y].0);
                let (va, vb) = (&self.vehicles[ka], &self.vehicles[kb]);
                // Même file : la distance de sécurité s'en occupe.
                if va.track() == vb.track() {
                    continue;
                }
                let (pa, pb) = (&plans[x], &plans[y]);
                let gap = |c: &Contact| c.s_in - 0.3 + MIN_GAP_M;
                match (contact(pa, pb), contact(pb, pa)) {
                    (None, None) => {}
                    (Some(c), None) => edges.push((x, y, gap(&c), if c.along { vb.speed } else { 0.0 }, false)),
                    (None, Some(c)) => edges.push((y, x, gap(&c), if c.along { va.speed } else { 0.0 }, false)),
                    (Some(ca), Some(cb)) => {
                        let (sa, sb) = (side(x, &ca), side(y, &cb));
                        // Règle seule : ni l'un ni l'autre n'est déjà en travers.
                        let soft = !(sa.blocked || sb.blocked || sa.inside() || sb.inside());
                        if goes_first(&sa, &sb) {
                            edges.push((y, x, gap(&cb), 0.0, soft));
                        } else {
                            edges.push((x, y, gap(&ca), 0.0, soft));
                        }
                    }
                }
            }
        }
        // Des décisions prises deux à deux peuvent tourner en rond (A cède à
        // B, B à C, C à A) : on libère, dans chaque cycle, celui qui a le plus
        // de droits parmi ceux qui ne cèdent que par règle.
        let rights = |x: usize| {
            let (k, from, _) = members[x];
            let v = &self.vehicles[k];
            let rank = from.map_or(3, |f| match network.entry(f).control {
                Control::Priority => 2,
                Control::Lights => {
                    if light(self.clock, network.entry(f).light) == Light::Red {
                        1
                    } else {
                        2
                    }
                }
                Control::Stop | Control::GiveWay => 1,
            });
            let left = from.zip(v.legs.get(v.leg + 1)).is_some_and(|(f, n)| network.turn(f, *n) < -0.5);
            let rank = if v.stuck > IMPATIENT_S { 4 } else { rank };
            (std::cmp::Reverse(rank), left, v.serial)
        };
        for _ in 0..32 {
            let Some(cycle) = find_cycle(members.len(), &edges) else { break };
            let Some(&free) = cycle.iter().filter(|&&e| edges[e].4).min_by_key(|&&e| rights(edges[e].0)) else { break };
            edges.swap_remove(free);
        }
        for &(x, _, gap, speed, _) in &edges {
            let k = members[x].0;
            if out[k].is_none_or(|(g, _)| gap < g) {
                out[k] = Some((gap, speed));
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
        let conflicts = self.conflict_leaders();
        // Contours : personne ne fait un pas qui le ferait chevaucher un autre.
        let mut shapes: Vec<Shape> = self.vehicles.iter().map(Shape::vehicle).collect();
        let mut grid: FastMap<(i32, i32), Vec<usize>> = FastMap::default();
        for (i, shape) in shapes.iter().enumerate() {
            grid.entry(cell(shape.center)).or_default().push(i);
        }
        let clock = self.clock;
        let (mut guard_stops, mut stuck_removed) = (0, 0);
        let network = &self.network;
        // Files : véhicules de chaque voie, triés par position.
        let mut queues: FastMap<Track, Vec<(f32, f32, f32)>> = FastMap::with_capacity_and_hasher(self.vehicles.len(), Default::default());
        for v in &self.vehicles {
            // (avant, arrière, vitesse) le long de la file.
            let m = &models[v.model];
            queues.entry(v.track()).or_default().push((v.d + m.front, v.d - m.wheelbase - m.rear, v.speed));
            // En plein changement de voie : présent dans les deux.
            if v.connector.is_none() {
                let leg = v.legs[v.leg];
                let lanes = network.lanes(leg);
                if lanes.get(v.lane as usize).is_some_and(|l| (v.lat - l).abs() > 0.3) {
                    let other =
                        (0..lanes.len()).filter(|i| *i != v.lane as usize).min_by(|a, b| (v.lat - lanes[*a]).abs().total_cmp(&(v.lat - lanes[*b]).abs()));
                    if let Some(other) = other {
                        queues.entry(Track::Lane(leg, other as u8)).or_default().push((v.d + m.front, v.d - m.wheelbase - m.rear, v.speed));
                    }
                }
            }
        }
        // Bus : trop long pour rouler à côté d'un autre dans les virages
        // serrés (rond-point). Il compte dans toutes les voies de son sens, et
        // suit qui roule devant dans l'une d'elles.
        let mut shared: Vec<(Track, Vec<QueueEntry>)> = Vec::new();
        for v in self.vehicles.iter().filter(|v| v.connector.is_none() && models[v.model].length() >= LONG_M) {
            let m = &models[v.model];
            let leg = v.legs[v.leg];
            let mut seen = Vec::new();
            for other in (0..network.lanes(leg).len() as u8).filter(|o| *o != v.lane) {
                let track = Track::Lane(leg, other);
                seen.extend(queues.get(&track).into_iter().flatten().copied());
                shared.push((track, vec![(v.d + m.front, v.d - m.wheelbase - m.rear, v.speed)]));
            }
            shared.push((v.track(), seen));
            // Et dans la rue suivante (virages enchaînés du rond-point).
            if let Some(&next) = v.legs.get(v.leg + 1) {
                let mut ahead = Vec::new();
                for other in (0..network.lanes(next).len() as u8).filter(|o| *o != v.next_lane) {
                    ahead.extend(queues.get(&Track::Lane(next, other)).into_iter().flatten().copied());
                }
                shared.push((Track::Lane(next, v.next_lane), ahead));
            }
        }
        for (track, entries) in shared {
            queues.entry(track).or_default().extend(entries);
        }
        for q in queues.values_mut() {
            q.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        // Dernier véhicule engagé dans un raccord depuis chaque voie : son
        // arrière (abscisse du raccord, négative s'il dépasse encore dans la
        // voie), sa vitesse.
        let mut departed: FastMap<(Leg, u8), (f32, f32)> = FastMap::default();
        for v in &self.vehicles {
            if v.connector.is_some() {
                let m = &models[v.model];
                let rear = v.d - m.wheelbase - m.rear;
                let slot = departed.entry((v.legs[v.leg], v.lane)).or_insert((f32::MAX, 0.0));
                if rear < slot.0 {
                    *slot = (rear, v.speed);
                }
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
            // Bus de ligne : l'arrêt suivant sur ce tronçon (abscisse).
            let line_stop = match (&v.run, &v.connector) {
                (Some(run), None) => run.stops.get(run.next).filter(|(li, _)| *li == v.leg).map(|(_, d)| *d),
                _ => None,
            };
            let mut leader = ahead(&v.track(), nose).map(|(rear, s)| (rear - nose, s));
            // En plein changement de voie : la voie qu'on quitte compte aussi.
            if v.connector.is_none() {
                let lanes = network.lanes(leg);
                if lanes.get(v.lane as usize).is_some_and(|l| (v.lat - l).abs() > 0.3) {
                    let other =
                        (0..lanes.len()).filter(|i| *i != v.lane as usize).min_by(|a, b| (v.lat - lanes[*a]).abs().total_cmp(&(v.lat - lanes[*b]).abs()));
                    if let Some((rear, s)) = other.and_then(|o| ahead(&Track::Lane(leg, o as u8), nose)) {
                        if leader.is_none_or(|(g, _)| rear - nose < g) {
                            leader = Some((rear - nose, s));
                        }
                    }
                }
            }
            if let Some(c) = &v.connector {
                limit = c.speed.min(network.strips[leg.strip as usize].speed) * v.pace;
                stop_at = f32::MAX;
                if let Some(n) = next {
                    // Les insertions venant d'autres raccords : couche des
                    // conflits (`conflict_leaders`).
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
                                    // Engagé depuis notre voie vers une autre destination
                                    // (il attend peut-être de tourner).
                                    let (rear, s) = *departed.get(&(leg, v.lane))?;
                                    Some((exit - nose + rear, s))
                                })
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
            // Arrêt de bus devant : comme un véhicule arrêté, l'essieu avant
            // vient à l'arrêt.
            // Taxi à sa station : portière ouverte, il attend son client.
            if v.hail > 0.0 {
                limit = 0.0;
            }
            if let Some(at) = line_stop.filter(|at| *at - v.d > -1.5 && *at - v.d < LOOK_AHEAD_M + 20.0) {
                let stop = at - v.d + MIN_GAP_M;
                if leader.is_none_or(|(g, _)| stop < g) {
                    leader = Some((stop, 0.0));
                }
                limit = limit.min((2.0 * BRAKE * 0.6 * (at - v.d).max(0.0)).sqrt() + 0.3);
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
            // Place pour tout le véhicule à la sortie du carrefour ? (Une rame
            // de tram qui attend depuis un moment se contente de la place de
            // sa tête : sinon les voitures prennent chaque trou avant elle.)
            let room = if v.model == TRAM && v.stuck > TRAM_PATIENCE_S { m.length() - TRAM_TRAIL_M } else { m.length() };
            let jammed = match (&v.connector, next) {
                (None, Some(n)) => {
                    let start = network.range(n).0;
                    let target = v.next_lane.min(network.lanes(n).len().saturating_sub(1) as u8);
                    ahead(&Track::Lane(n, target), start - 1.0).is_some_and(|(rear, s)| s < 2.0 && rear - start < room + 2.0 * MIN_GAP_M)
                }
                _ => false,
            };
            for &(at, to_line, current) in &lines {
                let entry = network.entry(at);
                if entry.junction != 0 && to_line > -0.3 && to_line < LOOK_AHEAD_M {
                    // Les trajectoires qui se coupent dans le carrefour : couche
                    // des conflits. Ici : signalisation, et sortie encombrée.
                    let hold = if current && jammed {
                        true
                    } else {
                        match entry.control {
                            Control::Priority => false,
                            Control::Lights => match light(clock, entry.light) {
                                Light::Green => false,
                                // À l'orange, on passe si l'on ne peut plus s'arrêter.
                                Light::Amber => to_line >= v.speed * v.speed / (2.0 * 3.0) - 0.5,
                                Light::Red => true,
                            },
                            Control::Stop | Control::GiveWay => {
                                if current && entry.control == Control::Stop && !v.halted && v.speed < 0.15 && to_line < 2.0 {
                                    v.halted = true;
                                }
                                if entry.control == Control::Stop && !(current && v.halted) {
                                    true
                                } else {
                                    // Un créneau devant les prioritaires qui arrivent ; longue
                                    // attente : on finit par s'engager.
                                    let wait = current && v.held < GIVE_UP_YIELD_S && conflict(&junctions, entry.junction, k, at);
                                    if wait && to_line < 4.0 {
                                        v.held += dt;
                                    }
                                    wait
                                }
                            }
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
            // Trajectoire coupée par un véhicule qui passe avant. On ne
            // s'engage pas dans un carrefour pour s'y arrêter : l'attente se
            // fait à la ligne.
            if let Some((mut g, s)) = conflicts[k] {
                if v.connector.is_none() && next.is_some() && network.entry(leg).junction != 0 {
                    let to_line = network.range(leg).1 - nose - network.entry(leg).line;
                    if to_line > -0.3 && g - MIN_GAP_M > to_line {
                        g = to_line - 0.5 + MIN_GAP_M;
                    }
                }
                if leader.is_none_or(|(lg, _)| g < lg) {
                    leader = Some((g, s));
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
                // On s'arrête 80 cm avant les bandes ; en virage, 1,4 m : le coin
                // avant de la caisse déborde de la trajectoire de l'essieu.
                let margin = if v.connector.is_some() { 1.4 } else { 0.8 };
                let stop = (gap - margin).max(0.0) + MIN_GAP_M;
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
                // Lent mais trop près pour s'arrêter avant les bandes : on
                // passe aussi, si le piéton est encore loin.
                let committed = v.speed > 0.5 && gap > 0.0 && gap - margin < v.speed * v.speed / (2.0 * 6.0);
                let clear_s = if (v.speed > 3.0 || committed) && free { room / v.speed } else { f32::INFINITY };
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
            let saved = (v.d, v.leg, v.lane, v.next_lane, v.lat, v.halted, v.front, v.back, v.roll, v.connector.is_some());
            let mut dropped: Option<Connector> = None;
            let advance = v.speed * dt;
            v.d += advance;
            v.roll = (v.roll + advance / m.wheel_radius) % std::f32::consts::TAU;
            v.stuck = if v.speed < 0.1 { v.stuck + dt } else { 0.0 };

            // --- voie : celle du prochain virage, si la place est libre
            if v.connector.is_none() {
                let lanes = network.lanes(leg);
                let count = lanes.len().max(1) as u8;
                let (entry, exit) = network.range(leg);
                let wanted = if final_leg {
                    if v.end - v.d < 90.0 { 0 } else { v.habit % count }
                } else if v.model == TRAM || v.run.as_ref().is_some_and(|r| r.stops.get(r.next).is_some_and(|(li, _)| *li == v.leg || *li == v.leg + 1)) {
                    // Tram : sur ses rails, la voie du bord ; bus de ligne :
                    // la voie du bord avant son arrêt.
                    0
                } else {
                    match next.map(|n| (n, network.turn(leg, n))) {
                        Some((_, a)) if a > 0.5 => 0,
                        Some((_, a)) if a < -0.5 => count - 1,
                        // Sortie en biais vers une route plus étroite (une
                        // bretelle qui quitte l'autoroute) : la voie de son côté.
                        Some((n, _)) if network.lanes(n).len() < lanes.len() => match network.branch_side(leg, n) {
                            side if side > 0.0 => 0,
                            side if side < 0.0 => count - 1,
                            _ => v.habit % count,
                        },
                        _ => v.habit % count,
                    }
                };
                if wanted != v.lane && v.lane < count && exit - v.d > 14.0 && v.d - entry > NO_LANE_CHANGE_AFTER_JUNCTION_M && v.speed > 2.0 {
                    let step = if wanted > v.lane { v.lane + 1 } else { v.lane - 1 };
                    let target = Track::Lane(leg, step);
                    // Devant : de quoi garder ses distances, freinage compris ;
                    // derrière : de même pour celui qui arrive.
                    let clear = queues.get(&target).is_none_or(|q| {
                        q.iter().all(|e| {
                            let ahead = 4.0 + v.speed * HEADWAY_S + (v.speed - e.2).max(0.0).powi(2) / (2.0 * BRAKE);
                            let behind = 4.0 + e.2 * HEADWAY_S + (e.2 - v.speed).max(0.0).powi(2) / (2.0 * BRAKE);
                            e.1 > v.d + m.front + ahead || e.0 < v.d - m.wheelbase - m.rear - behind
                        })
                    });
                    let centered = (v.lat - lanes[v.lane as usize]).abs() < 0.3;
                    if clear && centered {
                        v.lane = step;
                    }
                }
                v.lane = v.lane.min(count - 1);
                // Arrivée : le véhicule se range au bord.
                // (depuis la voie de droite seulement : sinon on couperait
                // celle-ci ; on s'arrête alors dans sa voie). Un bus s'arrête
                // dans sa voie : rangé, son arrière balaierait la voisine.
                let parking = final_leg && v.end - v.d < 14.0 && v.lane == 0 && m.length() < LONG_M;
                let strip = &network.strips[leg.strip as usize];
                let outward = if leg.forward { 1.0 } else { -1.0 };
                // Un bus serre sa droite dans la voie du bord : en virage, sa
                // caisse déborde vers l'intérieur.
                let hug = if m.length() >= LONG_M && v.lane == 0 { outward * LONG_HUG_M } else { 0.0 };
                let aim = if parking { outward * (strip.half - 0.9) } else { lanes[v.lane as usize] + hug };
                let slide = (v.speed * 0.16).min(1.5) * dt;
                v.lat += (aim - v.lat).clamp(-slide, slide);
                if let Some(n) = next {
                    v.next_lane = network.next_lane(leg, n, v.lane);
                }
            }

            // --- passage d'un élément au suivant
            if let Some(length) = v.connector.as_ref().map(|c| c.length) {
                if v.d >= length {
                    v.d = network.range(v.legs[v.leg + 1]).0 + (v.d - length);
                    v.leg += 1;
                    // Bus de ligne : le dernier tronçon est le premier, on boucle.
                    if v.run.is_some() && v.leg + 1 == v.legs.len() {
                        v.leg = 0;
                    }
                    v.lane = v.next_lane;
                    v.lat = network.lanes(v.legs[v.leg])[v.lane as usize];
                    dropped = v.connector.take();
                    v.halted = false;
                    v.held = 0.0;
                }
            } else if let Some(n) = next {
                let exit = network.range(leg).1;
                if v.d >= exit {
                    let excess = v.d - exit;
                    match network.connector(leg, n, v.lat, v.next_lane) {
                        None => {
                            // Continuité : on garde sa position latérale.
                            let start = network.range(n).0;
                            let (p0, _) = network.pose(leg, exit, v.lat);
                            let (c, _) = network.pose(n, start, 0.0);
                            let (q, _) = network.pose(n, start, 1.0);
                            v.lat = (p0[0] - c[0]) * (q[0] - c[0]) + (p0[2] - c[2]) * (q[2] - c[2]);
                            v.leg += 1;
                            if v.run.is_some() && v.leg + 1 == v.legs.len() {
                                v.leg = 0;
                            }
                            v.lane = v.next_lane;
                            v.d = start + excess;
                            v.halted = false;
                            v.held = 0.0;
                        }
                        Some(c) => {
                            v.connector = Some(c);
                            v.d = excess;
                        }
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
            // Garde-fou : un pas qui ferait toucher un autre véhicule n'a pas
            // lieu (un contact déjà là n'empêche pas de s'en éloigner).
            let shape = Shape::vehicle(v);
            let before = shapes[k];
            if near(&grid, shape.center).any(|j| j != k && shape.touches(&shapes[j]) && !before.touches(&shapes[j])) {
                let had_connector;
                (v.d, v.leg, v.lane, v.next_lane, v.lat, v.halted, v.front, v.back, v.roll, had_connector) = saved;
                if had_connector && v.connector.is_none() {
                    v.connector = dropped;
                } else if !had_connector {
                    v.connector = None;
                }
                v.speed = 0.0;
                v.braking = true;
                guard_stops += 1;
                // Bloqué en changeant de voie : on renonce, retour dans la voie
                // où se trouve le véhicule.
                if v.connector.is_none() {
                    let lanes = network.lanes(v.legs[v.leg]);
                    if let Some(nearest) = (0..lanes.len()).min_by(|a, b| (v.lat - lanes[*a]).abs().total_cmp(&(v.lat - lanes[*b]).abs())) {
                        v.lane = nearest as u8;
                    }
                }
            } else {
                shapes[k] = shape;
            }

            if v.hail > 0.0 {
                v.hail = (v.hail - dt).max(0.0);
                v.stuck = 0.0;
            }

            // --- bus de ligne : attente à l'arrêt, puis le suivant
            if let Some(run) = v.run.as_mut() {
                let here = run.stops.get(run.next).copied();
                if run.dwell > 0.0 {
                    run.dwell -= dt;
                    v.stuck = 0.0;
                    if run.dwell <= 0.0 {
                        run.dwell = 0.0;
                        run.next = (run.next + 1) % run.stops.len().max(1);
                    }
                } else if let Some((li, at)) = here.filter(|(li, _)| *li == v.leg && v.connector.is_none()) {
                    let _ = li;
                    if (at - v.d).abs() < 1.5 && v.speed < 0.4 {
                        run.dwell = DWELL_S;
                    } else if v.d > at + 3.0 {
                        // Passé sans s'arrêter (voirie recalée) : le suivant.
                        run.next = (run.next + 1) % run.stops.len().max(1);
                    }
                }
            }

            // --- apparition, départ
            let arrived = v.leg + 1 == v.legs.len() && v.connector.is_none() && v.end - v.d < 0.6;
            if !v.leaving && !arrived && v.stuck > 45.0 {
                stuck_removed += 1;
            }
            if arrived || v.stuck > 45.0 {
                v.leaving = true;
            }
            v.scale = (v.scale + if v.leaving { -dt } else { dt } * 2.5).clamp(0.0, 1.0);
            if v.model == TRAM {
                v.drag_trail(false);
            }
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
                // Céder ne compte que si la voiture peut encore s'arrêter
                // avant les bandes (freinage fort, 6 m/s²).
                let can_stop = v.speed * v.speed / (2.0 * 6.0) <= gap - 0.4;
                let rushing = v.speed > 0.3 && gap < stopping_m(v.speed) && !(can_stop && yielding.contains(&(k, i)));
                let turn = gap < 4.0 && v.stuck > TURN_S;
                if on_it || (gap >= 0.0 && (rushing || turn)) {
                    crossings[i].danger = true;
                }
            }
        }
        // Une rame de tram est plus longue que ce que sa tête surveille : ses
        // caisses barrent aussi le passage, même arrêtée dans un virage.
        let trams: Vec<_> = self.vehicles.iter().filter(|v| v.model == TRAM).flat_map(|v| v.boxes(&self.network)).collect();
        for c in crossings.iter_mut().filter(|c| !c.danger && !trams.is_empty()) {
            let Some(strip) = self.network.strips.get(c.strip as usize) else { continue };
            let (a, b) = (strip.path.at(c.s[0]).0, strip.path.at(c.s[1]).0);
            let (q, t) = ([(a[0] + b[0]) * 0.5, (a[2] + b[2]) * 0.5], [b[0] - a[0], b[2] - a[2]]);
            let span = (t[0] * t[0] + t[1] * t[1]).sqrt().max(1e-3);
            c.danger = trams.iter().any(|(pose, ahead, behind)| {
                let d = [pose.position[0] - q[0], pose.position[2] - q[1]];
                d[0].abs() + d[1].abs() < 40.0
                    && (0..=8).any(|k| {
                        let along = -behind + (ahead + behind) * k as f32 / 8.0;
                        let p = [d[0] + pose.direction[0] * along, d[1] + pose.direction[2] * along];
                        let (s, o) = ((p[0] * t[0] + p[1] * t[1]) / span, (p[0] * t[1] - p[1] * t[0]) / span);
                        s.abs() < span * 0.5 + 1.2 && o.abs() < TRAM_STREET_HALF_M
                    })
            });
        }
        self.vehicles.retain(|v| !(v.leaving && v.scale <= 0.0));
        self.guard_stops += guard_stops;
        self.stuck_removed += stuck_removed;
    }
}

/// Étiquette d'instance (`MeshTag`) lue par `shaders/vehicle.wesl` : teinte
/// RVB 5 bits, modèle 5 bits, roues 6 bits, braquage 5 bits, freinage 1 bit.
#[must_use]
pub fn instance_tag(model: usize, paint: [f32; 3], pose: &VehiclePose) -> u32 {
    let five = |c: f32| (c.clamp(0.0, 1.0) * 31.0).round() as u32;
    let roll = ((pose.roll / std::f32::consts::TAU).rem_euclid(1.0) * 64.0) as u32 & 63;
    let steer = ((pose.steer / 0.6 * 15.0).round() as i32 + 16).clamp(0, 31) as u32;
    five(paint[0]) | five(paint[1]) << 5 | five(paint[2]) << 10 | (model as u32 & 31) << 15 | roll << 20 | steer << 26 | u32::from(pose.braking) << 31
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
            // Véhicules de service (après le camion) : bus et poids lourds.
            let heavy = VEHICLE_NAMES.iter().position(|n| *n == name).is_some_and(|i| i > TRUCK);
            let (wheelbase, radius, length, half) = if heavy { (2.5..8.0, 0.3..0.7, 4.5..13.0, 0.9..1.8) } else { (2.0..4.5, 0.25..0.5, 3.5..7.6, 0.8..1.3) };
            // Rame de tram : la tête compte toute la rame (25 à 27 m) ;
            // caisses de train : 21 à 23 m, plus larges ; de métro : 18 à 20 m.
            let train = name.starts_with("train") || name == "intercite";
            let metro = name.starts_with("metro");
            // Train de fret : locomotive de 20 m à bogies courts, wagon de
            // 20 m.
            let freight = name == "fret_loco" || name == "wagon_conteneurs";
            let length = if freight {
                19.0..21.5
            } else if name == "tram" {
                25.0..27.0
            } else if train {
                21.0..23.0
            } else if metro {
                18.0..20.0
            } else {
                length
            };
            let (wheelbase, half) = if freight {
                (12.0..17.0, 1.3..1.6)
            } else if train {
                (15.0..19.0, 1.3..1.6)
            } else if metro {
                (12.0..15.5, 1.3..1.5)
            } else {
                (wheelbase, half)
            };
            let radius = if metro { 0.3..0.5 } else { radius };
            assert!(wheelbase.contains(&m.wheelbase) && radius.contains(&m.wheel_radius), "{name} : {} {}", m.wheelbase, m.wheel_radius);
            assert!(length.contains(&m.length()) && half.contains(&m.half_width), "{name} : {} {}", m.length(), m.half_width);
            assert_eq!(m.weight == 0, heavy, "{name} : seuls les véhicules de service restent hors de la circulation");
            for (level, lod) in m.lods.iter().enumerate() {
                assert_eq!(lod.positions.len(), lod.uvs.len());
                assert!(lod.hubs.iter().any(|h| h[3] == 2.0) && lod.hubs.iter().any(|h| h[3] == 1.0));
                assert!(lod.positions.iter().all(|p| p[1] > if level < 2 { -0.02 } else { -0.1 }), "{name} niveau {level} sous le sol");
            }
        }
    }

    #[test]
    fn lights_cycle_like_the_shader() {
        use crate::roads::{Light, light};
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
            let now: HashMap<u32, (usize, f32, bool, usize, bool)> =
                view.vehicles.iter().map(|v| (v.serial, (v.leg, v.d + fleet()[v.model].front, v.connector.is_some(), v.legs.len(), v.halted))).collect();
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
                        // Un prioritaire lancé à moins d'une seconde du carrefour
                        // (arrêté avant, il attend : comme `conflict`).
                        let late = waited.get(&(v.serial, leg)).is_some_and(|w| *w >= GIVE_UP_YIELD_S - 0.1);
                        let close = junctions
                            .get(&entry.junction)
                            .into_iter()
                            .flatten()
                            .any(|a| a.vehicle != k && a.from != l && a.control == Control::Priority && !a.inside && a.speed > 1.0 && a.eta < 1.0);
                        cut_in += usize::from(close && !late);
                    }
                    Control::Priority => {}
                }
            }
            was = now;
        });
        eprintln!(
            "{reds} passages au rouge franc, {red_stops} images à l'arrêt au rouge ; {entered} entrées secondaires dont {stops} au stop ({unhalted} sans arrêt), {cut_in} sans créneau ; {moved:.0} m parcourus, {} véhicules",
            view.vehicles.len()
        );
        assert_eq!(reds, 0, "{reds} passages au rouge");
        assert!(red_stops > 1_000, "personne ne s'arrête au rouge ({red_stops})");
        // (À 8 h, bus scolaires, de ligne, taxis et cars ralentissent la
        // ville : peu de stops franchis ; on vérifie surtout qu'il y en a.)
        assert!(entered > 30 && stops >= 2, "{entered} entrées, {stops} stops");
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
            // Les bus de ligne bouclent : pas de fin de trajet.
            for v in view.vehicles.iter().filter(|v| v.run.is_none()) {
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
    /// Une voiture par mouvement d'un échangeur posé sur l'autoroute de la
    /// carte de test : arrive-t-elle, sans quitter la chaussée ni donner
    /// de coup de volant ? Renvoie les défauts relevés.
    pub(crate) fn interchange_drives(kind: sim_core::interchange::InterchangeKind) -> Vec<String> {
        use sim_core::interchange::{CARRIAGEWAY_OFFSET_M, Frame, pieces};
        let mut world = crate::scene::interchange_test();
        world.tick();
        let z = f64::from(crate::scene::INTERCHANGE_TEST_AXIS_M);
        let plan = pieces(kind, Frame::east(800.0, z));
        let avenue: Vec<[f32; 2]> =
            plan.iter().filter(|p| p.spec == sim_core::RoadSpec::AVENUE).flat_map(|p| [p.from, p.to]).map(|p| [p.x.to_f32(), p.y.to_f32()]).collect();
        let north = avenue.iter().copied().min_by(|a, b| a[1].total_cmp(&b[1])).unwrap();
        let south = avenue.iter().copied().max_by(|a, b| a[1].total_cmp(&b[1])).unwrap();
        world.queue(sim_core::Command::BuildRoads { pieces: plan });
        world.tick();
        let (zf, d) = (z as f32, CARRIAGEWAY_OFFSET_M as f32);
        // Chaussée est (vers +x) au sud de l'axe, ouest au nord.
        let (east_in, east_out) = ([150.0, zf + d], [1450.0, zf + d]);
        let (west_in, west_out) = ([1450.0, zf - d], [150.0, zf - d]);
        let moves = [
            ("traversée est", east_in, east_out),
            ("traversée ouest", west_in, west_out),
            ("est → nord", east_in, north),
            ("est → sud", east_in, south),
            ("ouest → nord", west_in, north),
            ("ouest → sud", west_in, south),
            ("nord → est", north, east_out),
            ("nord → ouest", north, west_out),
            ("sud → est", south, east_out),
            ("sud → ouest", south, west_out),
        ];
        let strips = crate::scene::roads(&world);
        let (_, network, _) = LaneNetwork::with_mesh(&world, &strips);
        let fx = |x: f32| sim_core::Fixed::from_raw((f64::from(x) * 65_536.0) as i64);
        let point = |p: [f32; 2]| sim_core::Point::new(fx(p[0]), fx(p[1]));
        let mut faults = Vec::new();
        for (name, a, b) in moves {
            let near = |p: [f32; 2]| world.roads().nearest_on_road(point(p), sim_core::Fixed::from_int(4)).map(|(s, _, _)| s);
            let (Some(from), Some(to)) = (near(a), near(b)) else {
                faults.push(format!("{kind:?} {name} : pas de route au départ ou à l'arrivée"));
                continue;
            };
            let Some(route) = sim_core::traffic::route_between(world.roads(), from, (to, point(b)), world.current_tick()) else {
                faults.push(format!("{kind:?} {name} : aucun itinéraire"));
                continue;
            };
            let mut view = TrafficView::default();
            view.set_network(network.clone());
            if !view.launch(route.clone(), a, b, Launch { duty: None, freight: false, hail: None }, false) {
                faults.push(format!("{kind:?} {name} : départ refusé"));
                continue;
            }
            let dt = MAX_STEP_S.min(0.05);
            let (mut t, mut off_road, mut jerk, mut stopped, mut arrived) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, false);
            let mut heading: Option<f32> = None;
            let mut worst_at = [0.0f32; 2];
            while t < 240.0 {
                view.drive(dt, &mut [], &HashMap::new());
                t += dt;
                let Some(v) = view.vehicles.first() else {
                    arrived = true;
                    break;
                };
                if v.leaving {
                    arrived = true;
                    break;
                }
                // Sur la chaussée : à moins d'une demi-largeur (et 1 m) d'un axe.
                let p = [v.front[0], v.front[2]];
                let inside = world.roads().segments().any(|(id, seg)| {
                    let half = Profile::of(seg.spec).half_width() + 1.0;
                    world.roads().nearest_on_road_where(point(p), fx(half), |s| std::ptr::eq(s, seg)).is_some_and(|(found, _, _)| found == id)
                });
                if !inside {
                    off_road += dt;
                    worst_at = p;
                }
                let h = (v.front[2] - v.back[2]).atan2(v.front[0] - v.back[0]);
                if let Some(prev) = heading {
                    let turn = ((h - prev + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI).abs();
                    // Plus de 25° par seconde à pleine vitesse : coup de volant.
                    let rate = turn / dt;
                    if v.speed > 8.0 && rate > 25f32.to_radians() * (30.0 / v.speed).max(1.0) {
                        jerk = jerk.max(rate.to_degrees());
                        worst_at = p;
                    }
                }
                heading = Some(h);
                stopped = if v.speed < 0.5 { stopped + dt } else { 0.0 };
                if stopped > 60.0 {
                    break;
                }
            }
            let mut what = Vec::new();
            if !arrived {
                what.push(format!("n'arrive pas ({t:.0} s, arrêtée {stopped:.0} s)"));
            }
            if off_road > 0.2 {
                what.push(format!("hors chaussée {off_road:.1} s"));
            }
            if jerk > 0.0 {
                what.push(format!("coup de volant {jerk:.0}°/s"));
            }
            if !what.is_empty() {
                faults.push(format!("{kind:?} {name} : {} (vers {:.0}, {:.0}) ; {} tronçons", what.join(", "), worst_at[0], worst_at[1], route.len()));
            }
        }
        faults
    }

    #[test]
    fn cars_drive_every_interchange_movement() {
        let mut all = Vec::new();
        for kind in sim_core::interchange::InterchangeKind::ALL {
            all.extend(interchange_drives(kind));
        }
        for f in &all {
            eprintln!("{f}");
        }
        assert!(all.is_empty(), "{} défauts", all.len());
    }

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
    fn line_buses_loop_on_their_route_and_stop_at_every_stop() {
        // Arrêts marqués par bus : (bus, ligne) → arrêts déjà servis.
        let mut served: HashMap<u32, (u32, std::collections::BTreeSet<usize>)> = HashMap::new();
        let mut most = 0;
        let view = drive_demo(420.0, |view, _| {
            // Les bus remplacés (ligne retracée) finissent leur sortie : à part.
            most = most.max(view.vehicles().iter().filter(|v| v.duty == Some(Duty::Line) && !v.leaving).count());
            for v in view.vehicles().iter().filter(|v| v.dwelling()) {
                let run = v.run.as_ref().unwrap();
                served.entry(v.serial).or_insert((run.line, Default::default())).1.insert(run.next);
            }
        });
        let wanted: usize = view.lines.iter().map(|p| p.running).sum();
        eprintln!("{most} bus de ligne au plus ({wanted} en service) ; arrêts servis : {served:?}");
        assert_eq!(view.lines.iter().filter(|p| !p.tram).count(), 2, "deux lignes de bus qui roulent");
        assert_eq!(view.lines.iter().filter(|p| p.tram).count(), 1, "une ligne de tram");
        assert!(most > 0 && most <= wanted);
        // Un bus sur les lignes de bus, une rame sur la ligne de tram.
        for v in view.vehicles().iter().filter(|v| v.duty == Some(Duty::Line)) {
            let plan = view.lines.iter().find(|p| Some(p.line) == v.line()).expect("ligne du véhicule");
            assert_eq!(v.model, if plan.tram { TRAM } else { CITY_BUS });
        }
        // Chaque ligne a un véhicule qui a fait au moins deux arrêts : il
        // roule d'arrêt en arrêt sans se perdre.
        for plan in &view.lines {
            assert!(served.values().any(|(line, stops)| *line == plan.line && stops.len() >= 2), "ligne {}", plan.line);
        }
        // La couleur de la ligne sur le bus.
        for v in view.vehicles().iter().filter(|v| v.duty == Some(Duty::Line)) {
            let plan = view.lines.iter().find(|p| Some(p.line) == v.line()).unwrap();
            assert_eq!(v.paint, plan.paint);
        }
    }

    #[test]
    fn taxis_come_from_the_trips_and_coaches_head_out_of_town() {
        let (mut taxis, mut hailed, mut coaches) = (0, 0, 0);
        let view = drive_demo(300.0, |view, _| {
            let of = |d| view.vehicles().iter().filter(|v| v.duty == Some(d)).count();
            taxis = taxis.max(of(Duty::Taxi));
            coaches = coaches.max(of(Duty::Coach));
            hailed += view.vehicles().iter().filter(|v| v.open_door().is_some_and(|d| d.line & TAXI_DOOR != 0)).count();
        });
        eprintln!("{taxis} taxis au plus, {hailed} pas de portière ouverte à une station, {coaches} cars au plus");
        // Règles 16 : un taxi est une course de la simulation, rien d'autre.
        assert!(taxis > 0, "aucun taxi");
        assert!(view.vehicles().iter().all(|v| (v.model == TAXI) == (v.duty == Some(Duty::Taxi))));
        assert!(hailed > 0, "aucun taxi pris à sa station");
        // Les cars, à la livrée de la compagnie.
        assert!(coaches > 0 && coaches <= view.coaches.iter().map(|c| c.visible).sum::<usize>() + 1);
        assert!(view.vehicles().iter().filter(|v| v.duty == Some(Duty::Coach)).all(|v| v.model == COACH && v.paint == COACH_PAINT));
    }

    #[test]
    fn garbage_trucks_drive_out_of_the_landfill() {
        let mut most = 0;
        let view = drive_demo(60.0, |view, _| {
            most = most.max(view.vehicles().iter().filter(|v| v.model == GARBAGE_TRUCK).count());
        });
        let rounds: usize = view.rounds.iter().filter(|r| r.duty == Duty::Garbage).map(|r| r.busy).sum();
        eprintln!("{most} bennes au plus ; {} tournées, {rounds} bennes en route visées", view.rounds.len());
        assert!(rounds > 0, "aucune tournée de benne");
        assert!(most > 0 && most <= rounds, "{most} bennes pour {rounds}");
    }

    #[test]
    fn ambulances_and_hearses_leave_the_hospital_and_the_cemetery() {
        let (mut ambulances, mut hearses, mut patrols) = (0, 0, 0);
        let view = drive_demo(60.0, |view, _| {
            let count = |d| view.vehicles().iter().filter(|v| v.duty == Some(d)).count();
            ambulances = ambulances.max(count(Duty::Ambulance));
            hearses = hearses.max(count(Duty::Hearse));
            patrols = patrols.max(count(Duty::Police));
        });
        eprintln!("{patrols} voitures de police ({} visées)", view.rounds.iter().filter(|r| r.duty == Duty::Police).map(|r| r.busy).sum::<usize>());
        assert!(patrols > 0 && view.vehicles().iter().filter(|v| v.duty == Some(Duty::Police)).all(|v| v.model == POLICE_CAR));
        let wanted = |d| view.rounds.iter().filter(|r| r.duty == d).map(|r| r.busy).sum::<usize>();
        eprintln!("{ambulances} ambulances ({} visées), {hearses} corbillards ({} visés)", wanted(Duty::Ambulance), wanted(Duty::Hearse));
        assert!(ambulances > 0 && ambulances <= wanted(Duty::Ambulance));
        assert!(hearses <= wanted(Duty::Hearse));
        assert!(view.vehicles().iter().filter(|v| v.duty == Some(Duty::Hearse)).all(|v| v.model == VAN && v.paint == HEARSE_PAINT));
    }

    #[test]
    fn school_buses_run_at_school_hours_only() {
        let mut world = crate::scene::demo_city();
        for _ in 0..crate::session::NEW_GAME_TICKS {
            world.tick();
        }
        let education = world.education().expect("éducation active dans la démo");
        let school = world.services().iter().position(|s| s.kind.school_buses() > 0).expect("école");
        assert!(education.students(school) > 0, "école vide");
        let strips = crate::scene::roads(&world);
        let (_, network, _) = LaneNetwork::with_mesh(&world, &strips);
        let run = |hour: f32| {
            let mut view = TrafficView::default();
            view.set_network(network.clone());
            let mut buses = 0;
            for _ in 0..1_200 {
                view.step(&world, hour, 0.05);
                buses = buses.max(view.vehicles().iter().filter(|v| v.duty == Some(Duty::SchoolBus)).count());
            }
            assert!(view.vehicles().iter().filter(|v| v.duty == Some(Duty::SchoolBus)).all(|v| v.model == SCHOOL_BUS));
            let wanted: usize = view.rounds.iter().filter(|r| r.duty == Duty::SchoolBus).map(|r| r.busy).sum();
            (buses, wanted)
        };
        let (morning, wanted) = run(7.5);
        eprintln!("{morning} bus scolaires à 7 h 30 ({wanted} visés)");
        assert!(morning >= 1 && morning <= wanted);
        assert_eq!(run(11.0).0, 0, "pas de ramassage en pleine matinée");
        assert!(school_run(16.0) && !school_run(22.0));
    }

    #[test]
    fn a_fire_truck_drives_to_a_burning_building() {
        let mut world = crate::scene::demo_city();
        for _ in 0..crate::session::NEW_GAME_TICKS {
            world.tick();
        }
        let fire = world.fire().expect("feu actif dans la démo");
        let station = world.services().iter().position(|s| s.kind.fire_trucks() > 0).expect("caserne");
        let complete: Vec<usize> = world.buildings().iter().filter(|(_, b)| b.complete).map(|(id, _)| id.index()).collect();
        let covered = complete.iter().filter(|slot| fire.response_ms(**slot).is_some()).count();
        eprintln!("{covered} bâtiments couverts sur {}", complete.len());
        assert!(covered * 2 > complete.len(), "la caserne couvre moins de la moitié de la démo");
        // Un feu à portée : un camion part, et roule vers lui.
        let slot = *fire.round_of(station).get(fire.round_of(station).len() / 2).expect("rien à portée") as usize;
        let tile = world.buildings().get(BuildingId::new(slot as u32)).unwrap().tile;
        world.ignite_for_tour(tile);
        for _ in 0..(sim_core::fire::ROUND_TICKS + 1) {
            world.tick();
        }
        assert!(world.fire().unwrap().blaze(slot).is_some_and(|b| b.truck.is_some()));
        let strips = crate::scene::roads(&world);
        let (_, network, _) = LaneNetwork::with_mesh(&world, &strips);
        let mut view = TrafficView::default();
        view.set_network(network);
        let mut trucks = 0;
        for _ in 0..200 {
            view.step(&world, 12.0, 0.05);
            trucks = trucks.max(view.vehicles().iter().filter(|v| v.duty == Some(Duty::Fire)).count());
        }
        assert!(trucks >= 1, "aucun camion de pompiers");
        assert!(view.vehicles().iter().filter(|v| v.duty == Some(Duty::Fire)).all(|v| v.model == FIRE_TRUCK));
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
        assert_eq!(overlaps, 0, "{overlaps} chevauchements sur {pairs}");
    }

    /// Contour au sol d'un véhicule (4 coins xz, sens horaire) et hauteur.
    fn footprint(v: &Vehicle, margin: f32) -> ([[f32; 2]; 4], f32) {
        let m = &fleet()[v.model];
        let d = normalize([v.front[0] - v.back[0], 0.0, v.front[2] - v.back[2]]);
        let (t, n) = ([d[0], d[2]], [-d[2], d[0]]);
        let (a, b) = (m.front - margin, -(m.wheelbase + m.rear - margin));
        let w = m.half_width - margin;
        let p = [v.front[0], v.front[2]];
        let c = |l: f32, s: f32| [p[0] + t[0] * l + n[0] * s, p[1] + t[1] * l + n[1] * s];
        ([c(a, w), c(a, -w), c(b, -w), c(b, w)], (v.front[1] + v.back[1]) * 0.5)
    }

    /// Les deux contours se coupent-ils (axes séparateurs) ?
    fn touch(a: &[[f32; 2]; 4], b: &[[f32; 2]; 4]) -> bool {
        for poly in [a, b] {
            for i in 0..4 {
                let (p, q) = (poly[i], poly[(i + 1) % 4]);
                let axis = [q[1] - p[1], p[0] - q[0]];
                let proj =
                    |x: &[[f32; 2]; 4]| x.iter().map(|c| c[0] * axis[0] + c[1] * axis[1]).fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
                let (ra, rb) = (proj(a), proj(b));
                if ra.1 < rb.0 || rb.1 < ra.0 {
                    return false;
                }
            }
        }
        true
    }

    /// Situation d'un véhicule, pour classer les chevauchements.
    fn situation(view: &TrafficView, v: &Vehicle) -> &'static str {
        if v.scale < 1.0 {
            return if v.leaving { "départ" } else { "apparition" };
        }
        if v.connector.is_some() {
            return "carrefour";
        }
        let lanes = view.network.lanes(v.legs[v.leg]);
        let centred = lanes.get(v.lane as usize).is_some_and(|l| (v.lat - l).abs() < 0.3);
        if v.leg + 1 == v.legs.len() && v.end - v.d < 14.0 {
            "stationnement"
        } else if !centred {
            "changement de voie"
        } else {
            "voie"
        }
    }

    /// Chevauchements de contours pendant `seconds` : (paires distinctes par
    /// situation, contacts, images observées, pas refusés par le garde-fou).
    fn overlap_audit(seconds: f32, margin: f32) -> (HashMap<String, usize>, usize, usize, u32) {
        let mut kinds: HashMap<String, usize> = HashMap::new();
        let mut seen: std::collections::HashSet<(u32, u32)> = std::collections::HashSet::new();
        let (mut hits, mut frames) = (0, 0);
        let view = drive_demo(seconds, |view, _| {
            frames += 1;
            let shapes: Vec<_> = view.vehicles.iter().map(|v| footprint(v, margin)).collect();
            for i in 0..shapes.len() {
                for j in i + 1..shapes.len() {
                    let (a, b) = (&shapes[i], &shapes[j]);
                    if (a.1 - b.1).abs() > 2.5 || (a.0[0][0] - b.0[0][0]).abs() > 16.0 || (a.0[0][1] - b.0[0][1]).abs() > 16.0 || !touch(&a.0, &b.0) {
                        continue;
                    }
                    hits += 1;
                    let (u, w) = (&view.vehicles[i], &view.vehicles[j]);
                    let key = (u.serial.min(w.serial), u.serial.max(w.serial));
                    if seen.insert(key) {
                        let mut s = [situation(view, u), situation(view, w)];
                        s.sort_unstable();
                        *kinds.entry(format!("{} / {}", s[0], s[1])).or_default() += 1;
                    }
                }
            }
        });
        (kinds, hits, frames, view.guard_stops)
    }

    /// Aucun véhicule n'en traverse un autre, et c'est la conduite qui les
    /// sépare, pas le garde-fou (qui reste un filet).
    #[test]
    fn vehicles_never_overlap() {
        let (kinds, hits, frames, guard_stops) = overlap_audit(60.0, 0.05);
        assert!(frames >= 1_000);
        assert_eq!(hits, 0, "contacts : {kinds:?}");
        assert!(guard_stops < 20, "{guard_stops} pas refusés par le garde-fou");
    }

    #[test]
    #[ignore = "diagnostic : cargo test -p city-render --release -- --ignored flow_report --nocapture"]
    fn flow_report() {
        let mut moved = 0.0;
        let mut count = 0usize;
        let mut busy = std::time::Duration::ZERO;
        let mut world = crate::scene::demo_city();
        for _ in 0..crate::session::NEW_GAME_TICKS {
            world.tick();
        }
        let strips = crate::scene::roads(&world);
        let (_, network, _) = LaneNetwork::with_mesh(&world, &strips);
        let mut view = TrafficView::default();
        view.set_network(network);
        let frames: u32 = 6_000;
        let mut stuck = [0usize; 5];
        for f in 0..frames {
            let t = std::time::Instant::now();
            view.step(&world, 8.0, 1.0 / 60.0);
            busy += t.elapsed();
            moved += view.vehicles.iter().map(|v| v.speed / 60.0).sum::<f32>();
            count += view.vehicles.len();
            if f % 1200 == 1199 {
                stuck[(f / 1200) as usize] = view.vehicles.iter().filter(|v| v.stuck >= 15.0).count();
            }
        }
        eprintln!("arrêtés depuis 15 s à t = 20, 40, 60, 80, 100 s : {stuck:?}");
        eprintln!(
            "{:.2} ms/image, {:.0} véhicules en moyenne, {:.0} m parcourus, {} pas refusés, {} retirés bloqués",
            busy.as_secs_f64() * 1e3 / f64::from(frames),
            count as f32 / frames as f32,
            moved,
            view.guard_stops,
            view.stuck_removed
        );
    }

    #[test]
    #[ignore = "diagnostic : cargo test -p city-render --release -- --ignored overlap_report --nocapture"]
    fn overlap_report() {
        let (kinds, hits, frames, guard_stops) = overlap_audit(300.0, 0.05);
        eprintln!("{guard_stops} pas refusés par le garde-fou");
        let mut kinds: Vec<_> = kinds.into_iter().collect();
        kinds.sort_by_key(|k| std::cmp::Reverse(k.1));
        eprintln!("{hits} contacts sur {frames} images");
        for (k, n) in kinds {
            eprintln!("{n:5}  {k}");
        }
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

//! Graphe routier : nœuds en coordonnées continues + segments orientés.
//!
//! # Pourquoi un graphe continu et pas une grille de routes ?
//! Les city-builders "modernes" (CS:Skylines, Transport Fever) ont besoin de
//! courbes, de diagonales et d'intersections à angle libre. Une grille de routes
//! rend l'outil de construction rigide et rend les embouteillages illisibles.
//! On garde donc :
//! - **positions continues** (`Fixed`, mètres) pour les nœuds ;
//! - **segments courbes** ([`BezierCubic`]) paramétrés par `t ∈ [0, 1]` : le
//!   trafic et le pathfinding raisonnent toujours en `SegmentId + t`, jamais en
//!   coordonnées ; changer la géométrie d'une route n'invalide donc ni un
//!   chemin ni un agent en transit ;
//! - une **adjacence CSR** (`offsets` + `edges`) reconstruite à la demande :
//!   c'est la structure qui rend le pathfinding cache-friendly (voisins
//!   contigus en mémoire) et qui évite les `Vec<Vec<>>` dans les hot loops.
//!
//! # Invariants
//! - Un segment est unique pour une paire de nœuds non ordonnée
//!   (pas de doublon A→B / B→A) : sinon le trafic aurait deux arêtes parallèles.
//! - Les segments sont supprimés par tombstone (`Option`), les ids ne sont
//!   **jamais** réutilisés : un id périmé reste inoffensif.
//! - `neighbors()` exige une adjacence à jour (`ensure_topology`). Toute
//!   mutation de topologie s'accumule et ne coûte qu'un rebuild par tick.
//! - **Une poignée par nœud** (tangente sortante) : deux segments voisins
//!   partagent la même tangente, donc le réseau est G1 par construction. Une
//!   poignée nulle donne une droite exacte (cf. [`crate::spline`]).
//! - Toucher une poignée ne recalcule que les segments incidents
//!   ([`RoadNetwork::set_node_handle`]), jamais tout le graphe.

use std::collections::HashMap;

use crate::fixed::Fixed;
use crate::ids::{NodeId, SegmentId};
use crate::spline::BezierCubic;
use crate::time::Tick;

/// Point du plan en mètres (point fixe).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Point {
    pub x: Fixed,
    pub y: Fixed,
}

impl Point {
    #[must_use]
    pub const fn new(x: Fixed, y: Fixed) -> Self {
        Self { x, y }
    }

    #[must_use]
    pub fn distance_squared(self, other: Self) -> Fixed {
        let dx = self.x - other.x;
        let dy = self.y - other.y;
        dx.mul(dx) + dy.mul(dy)
    }

    #[must_use]
    pub fn distance(self, other: Self) -> Fixed {
        self.distance_squared(other).sqrt()
    }

    #[must_use]
    pub fn lerp(self, other: Self, t: Fixed) -> Self {
        Self { x: Fixed::lerp(self.x, other.x, t), y: Fixed::lerp(self.y, other.y, t) }
    }
}

/// Famille de route : revêtement, profil en travers, desserte des parcelles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RoadClass {
    /// Chemin gravillonné, sans trottoir.
    Gravel,
    /// Rue urbaine avec trottoirs.
    Street,
    /// Grande artère à 4 voies, trottoirs.
    Avenue,
    /// Artère à terre-plein central planté, trottoirs.
    Boulevard,
    /// Voie rapide : bandes d'arrêt d'urgence, glissières, **ne dessert pas**
    /// les parcelles riveraines.
    Highway,
}

impl RoadClass {
    pub const ALL: [Self; 5] = [Self::Gravel, Self::Street, Self::Avenue, Self::Boulevard, Self::Highway];

    /// Une parcelle riveraine est-elle desservie par cette route ?
    #[must_use]
    pub const fn serves_lots(self) -> bool {
        !matches!(self, Self::Highway)
    }

    /// Durée du chantier : `(ticks fixes, ticks par mètre)`.
    #[must_use]
    pub const fn construction_ticks(self) -> (u64, u64) {
        match self {
            Self::Gravel => (120, 1),
            Self::Street => (240, 3),
            Self::Avenue => (360, 4),
            Self::Boulevard => (420, 5),
            Self::Highway => (600, 6),
        }
    }
}

/// Éléments du profil en travers d'une route (règles 32) : un jeu de
/// drapeaux.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct RoadFeatures(pub u16);

impl RoadFeatures {
    pub const NONE: Self = Self(0);
    /// Bande de stationnement le long des trottoirs (2,2 m par côté).
    pub const PARKING: Self = Self(1);
    /// Alignement d'arbres dans le trottoir.
    pub const TREES: Self = Self(1 << 1);
    /// Trottoirs larges (+2 m).
    pub const WIDE_WALK: Self = Self(1 << 2);
    /// Piste cyclable le long de la bordure (1,8 m par côté).
    pub const BIKE: Self = Self(1 << 3);
    /// Voie de bus : la voie de droite de chaque sens.
    pub const BUS: Self = Self(1 << 4);
    /// Murs antibruit au bord des bandes d'arrêt (autoroutes).
    pub const NOISE_WALL: Self = Self(1 << 5);
    /// Ruelle : voies de 2,5 m, trottoir de 1 m.
    pub const ALLEY: Self = Self(1 << 6);
    /// Drapeaux connus.
    pub const ALL: Self = Self((1 << 7) - 1);

    #[must_use]
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[must_use]
    pub const fn has(self, flag: Self) -> bool {
        self.0 & flag.0 == flag.0 && flag.0 != 0
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// Caractéristiques d'une voie.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoadSpec {
    /// Voies autorisées de `a` vers `b`.
    pub forward_lanes: u8,
    /// Voies autorisées de `b` vers `a` (0 = sens unique).
    pub backward_lanes: u8,
    pub speed_kph: u16,
    pub class: RoadClass,
    /// Profil en travers : stationnement, arbres, piste cyclable…
    pub features: RoadFeatures,
}

/// Famille d'un type de route, pour le menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RoadFamily {
    Streets,
    Avenues,
    Boulevards,
    Highways,
}

impl RoadFamily {
    pub const ALL: [Self; 4] = [Self::Streets, Self::Avenues, Self::Boulevards, Self::Highways];

    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::Streets => "road-family-streets",
            Self::Avenues => "road-family-avenues",
            Self::Boulevards => "road-family-boulevards",
            Self::Highways => "road-family-highways",
        }
    }
}

impl RoadSpec {
    const fn new(forward_lanes: u8, backward_lanes: u8, speed_kph: u16, class: RoadClass) -> Self {
        Self { forward_lanes, backward_lanes, speed_kph, class, features: RoadFeatures::NONE }
    }

    /// Le même type avec ces éléments de profil en plus.
    #[must_use]
    pub const fn with(self, features: RoadFeatures) -> Self {
        Self { features: self.features.with(features), ..self }
    }

    /// Le même type à cette vitesse.
    #[must_use]
    pub const fn at_speed(self, speed_kph: u16) -> Self {
        Self { speed_kph, ..self }
    }

    /// Famille du type (menu des routes).
    #[must_use]
    pub const fn family(self) -> RoadFamily {
        match self.class {
            RoadClass::Gravel | RoadClass::Street => RoadFamily::Streets,
            RoadClass::Avenue => RoadFamily::Avenues,
            RoadClass::Boulevard => RoadFamily::Boulevards,
            RoadClass::Highway => RoadFamily::Highways,
        }
    }

    /// Chemin gravillonné à double sens.
    pub const GRAVEL: Self = Self::new(1, 1, 30, RoadClass::Gravel);
    /// Rue à double sens, une voie par sens.
    pub const TWO_WAY: Self = Self::new(1, 1, 50, RoadClass::Street);
    /// Rue à sens unique, une voie.
    pub const ONE_WAY_SINGLE: Self = Self::new(1, 0, 50, RoadClass::Street);
    /// Rue à sens unique, deux voies.
    pub const ONE_WAY: Self = Self::new(2, 0, 50, RoadClass::Street);
    /// Avenue, deux voies par sens.
    pub const AVENUE: Self = Self::new(2, 2, 70, RoadClass::Avenue);
    /// Boulevard à terre-plein, deux voies par sens.
    pub const BOULEVARD: Self = Self::new(2, 2, 70, RoadClass::Boulevard);
    /// Grand boulevard à terre-plein, trois voies par sens.
    pub const BOULEVARD_WIDE: Self = Self::new(3, 3, 80, RoadClass::Boulevard);
    /// Autoroute à chaussées séparées, deux voies par sens.
    pub const HIGHWAY: Self = Self::new(2, 2, 120, RoadClass::Highway);
    /// Chaussée d'autoroute à sens unique, trois voies.
    pub const HIGHWAY_ONE_WAY: Self = Self::new(3, 0, 120, RoadClass::Highway);
    /// Bretelle d'autoroute, une voie.
    pub const HIGHWAY_RAMP: Self = Self::new(1, 0, 70, RoadClass::Highway);

    /// Ruelle à double sens : voies étroites, petit trottoir, 30 km/h.
    pub const ALLEY: Self = Self::TWO_WAY.with(RoadFeatures::ALLEY).at_speed(30);
    /// Rue plantée d'arbres.
    pub const STREET_TREES: Self = Self::TWO_WAY.with(RoadFeatures::TREES);
    /// Rue avec stationnement des deux côtés.
    pub const STREET_PARKING: Self = Self::TWO_WAY.with(RoadFeatures::PARKING);
    /// Rue avec pistes cyclables.
    pub const STREET_BIKE: Self = Self::TWO_WAY.with(RoadFeatures::BIKE);
    /// Rue à trottoirs larges et arbres (rue commerçante).
    pub const STREET_WIDE_WALK: Self = Self::TWO_WAY.with(RoadFeatures::WIDE_WALK.with(RoadFeatures::TREES));
    /// Avenue asymétrique : deux voies dans un sens, une dans l'autre.
    pub const AVENUE_2_1: Self = Self::new(2, 1, 60, RoadClass::Avenue);
    /// Avenue plantée, avec stationnement.
    pub const AVENUE_TREES: Self = Self::AVENUE.with(RoadFeatures::TREES.with(RoadFeatures::PARKING));
    /// Avenue avec voies de bus.
    pub const AVENUE_BUS: Self = Self::AVENUE.with(RoadFeatures::BUS);
    /// Avenue avec pistes cyclables et arbres.
    pub const AVENUE_BIKE: Self = Self::AVENUE.with(RoadFeatures::BIKE.with(RoadFeatures::TREES));
    /// Boulevard avec voies de bus et pistes cyclables.
    pub const BOULEVARD_BUS: Self = Self::BOULEVARD.with(RoadFeatures::BUS.with(RoadFeatures::BIKE));
    /// Autoroute bordée de murs antibruit.
    pub const HIGHWAY_NOISE: Self = Self::HIGHWAY.with(RoadFeatures::NOISE_WALL);
    /// Chaussée d'autoroute bordée de murs antibruit.
    pub const HIGHWAY_ONE_WAY_NOISE: Self = Self::HIGHWAY_ONE_WAY.with(RoadFeatures::NOISE_WALL);

    /// Types proposés au joueur, avec la clé de leur nom (`locales/*/roads.ftl`),
    /// rangés par famille.
    pub const CATALOGUE: [(&'static str, Self); 22] = [
        ("road-gravel", Self::GRAVEL),
        ("road-alley", Self::ALLEY),
        ("road-street", Self::TWO_WAY),
        ("road-street-trees", Self::STREET_TREES),
        ("road-street-parking", Self::STREET_PARKING),
        ("road-street-bike", Self::STREET_BIKE),
        ("road-street-wide-walk", Self::STREET_WIDE_WALK),
        ("road-one-way-single", Self::ONE_WAY_SINGLE),
        ("road-one-way", Self::ONE_WAY),
        ("road-avenue", Self::AVENUE),
        ("road-avenue-2-1", Self::AVENUE_2_1),
        ("road-avenue-trees", Self::AVENUE_TREES),
        ("road-avenue-bus", Self::AVENUE_BUS),
        ("road-avenue-bike", Self::AVENUE_BIKE),
        ("road-boulevard", Self::BOULEVARD),
        ("road-boulevard-bus", Self::BOULEVARD_BUS),
        ("road-boulevard-wide", Self::BOULEVARD_WIDE),
        ("road-highway", Self::HIGHWAY),
        ("road-highway-noise", Self::HIGHWAY_NOISE),
        ("road-highway-one-way", Self::HIGHWAY_ONE_WAY),
        ("road-highway-one-way-noise", Self::HIGHWAY_ONE_WAY_NOISE),
        ("road-highway-ramp", Self::HIGHWAY_RAMP),
    ];

    /// Clé du nom de ce type de route (`road-custom` hors catalogue).
    #[must_use]
    pub fn message_key(self) -> &'static str {
        Self::CATALOGUE.iter().find(|(_, spec)| *spec == self).map_or("road-custom", |(key, _)| key)
    }

    #[must_use]
    pub const fn is_one_way(self) -> bool {
        self.forward_lanes == 0 || self.backward_lanes == 0
    }

    /// Durée du chantier d'un segment de `length_m` mètres, en ticks.
    #[must_use]
    pub fn construction_ticks(self, length_m: Fixed) -> u64 {
        let (base, per_m) = self.class.construction_ticks();
        let lanes = u64::from(self.total_lanes().max(1));
        base + per_m * lanes.div_ceil(2) * length_m.ceil_to_int().max(0) as u64
    }

    /// Demi-largeur de l'emprise (chaussée, terre-plein, bandes, trottoir),
    /// en mètres : là où commencent les parcelles. Même profil que le rendu
    /// (`roads::Profile`).
    #[must_use]
    pub fn reach_m(self) -> Fixed {
        // (voie, terre-plein, bande intérieure, bande extérieure, trottoir) en mm.
        let two_way = self.forward_lanes > 0 && self.backward_lanes > 0;
        let (mut lane, median, inner, outer, mut walk) = match self.class {
            RoadClass::Gravel => (2_750, 0, 0, 400, 0),
            RoadClass::Street => (3_250, 0, 0, 0, 2_000),
            RoadClass::Avenue => (3_500, 0, 0, 0, 2_500),
            RoadClass::Boulevard => (3_500, 4_000, 300, 0, 3_000),
            RoadClass::Highway => (3_750, if two_way { 1_200 } else { 0 }, if two_way { 750 } else { 1_000 }, 2_500, 0),
        };
        let f = self.features;
        if f.has(RoadFeatures::ALLEY) {
            (lane, walk) = (2_500, 1_000);
        }
        if f.has(RoadFeatures::WIDE_WALK) {
            walk += 2_000;
        }
        // Stationnement et piste cyclable entre les voies et la bordure.
        let verge = if f.has(RoadFeatures::PARKING) { 2_200 } else { 0 } + if f.has(RoadFeatures::BIKE) { 1_800 } else { 0 };
        // Double sens asymétrique : le côté le plus chargé fixe la largeur
        // (zone hachurée au centre de l'autre côté).
        let half_mm = if two_way {
            let side = i64::from(self.forward_lanes.max(self.backward_lanes));
            median / 2 + inner + side * lane + outer
        } else {
            i64::from(self.total_lanes()) * lane / 2 + inner.max(outer)
        };
        Fixed::from_raw((half_mm + verge + walk) * crate::fixed::ONE_RAW / 1_000)
    }

    #[must_use]
    pub const fn total_lanes(self) -> u8 {
        self.forward_lanes + self.backward_lanes
    }

    /// Prix d'un mètre posé au sol (centimes, règles 36) : selon la classe,
    /// les voies et le profil en travers.
    #[must_use]
    pub fn cents_per_m(self) -> i64 {
        let base = match self.class {
            RoadClass::Gravel => 300,
            RoadClass::Street => 600,
            RoadClass::Avenue => 1_000,
            RoadClass::Boulevard => 1_400,
            RoadClass::Highway => 2_400,
        };
        let f = self.features;
        let extra = |flag: RoadFeatures, cents: i64| if f.has(flag) { cents } else { 0 };
        let total = base
            + 200 * self.total_lanes() as i64
            + extra(RoadFeatures::TREES, 200)
            + extra(RoadFeatures::PARKING, 100)
            + extra(RoadFeatures::BIKE, 150)
            + extra(RoadFeatures::BUS, 100)
            + extra(RoadFeatures::WIDE_WALK, 150)
            + extra(RoadFeatures::NOISE_WALL, 800)
            - extra(RoadFeatures::ALLEY, 200);
        total.max(200)
    }

    /// # Errors
    /// Aucune voie, ou vitesse nulle.
    pub fn validate(self) -> Result<(), RoadError> {
        if self.total_lanes() == 0 {
            return Err(RoadError::NoLanes);
        }
        if self.speed_kph == 0 {
            return Err(RoadError::ZeroSpeed);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoadNode {
    pub pos: Point,
    /// Poignée de tangente **sortante**, en mètres (vecteur depuis `pos`).
    ///
    /// `Point::default()` = nœud anguleux. Non nulle = virage lissé, et la
    /// continuité G1 est automatique avec les segments voisins.
    pub handle: Point,
    /// Hauteur voulue de la chaussée au-dessus du sol (m, négative sous le
    /// sol), règles 29. Zéro : au sol, le rendu choisit pont ou tunnel.
    pub elevation: Fixed,
}

/// Hauteur voulue la plus forte (m), au-dessus ou au-dessous du sol.
pub const MAX_ELEVATION_M: i32 = 20;

/// Écart de hauteur (m) au-delà duquel deux routes se croisent sans
/// carrefour (l'une passe au-dessus de l'autre).
pub const GRADE_SEPARATION_M: i32 = 5;

/// Au-delà de cette hauteur (m), au-dessus ou au-dessous du sol, une route
/// ne dessert plus les parcelles (viaduc, tranchée profonde, tunnel).
pub const AT_GRADE_M: i32 = 4;

/// Sous cette profondeur (m), une route est en tunnel : elle ne prend pas
/// de place en surface.
pub const TUNNEL_DEPTH_M: i32 = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoadSegment {
    pub a: NodeId,
    pub b: NodeId,
    pub spec: RoadSpec,
    /// Géométrie réelle, orientée `a → b`.
    pub curve: BezierCubic,
    /// Longueur d'arc précalculée (mètres) : budget, trafic, coût de
    /// construction. Recalculée quand une poignée incidente change.
    pub length_m: Fixed,
    /// Tick d'ouverture : avant, la route est un chantier (ni desserte ni
    /// circulation). `Tick::ZERO` = ouverte dès sa création.
    pub opens_at: Tick,
    /// Géométrie imposée (anneau de rond-point) : les poignées des nœuds ne
    /// la recalculent pas.
    pub fixed_curve: bool,
    /// Rails de tram dans la chaussée (règles 17 et plus).
    pub tram: bool,
}

impl RoadSegment {
    /// Route ouverte à `now` (chantier terminé).
    #[must_use]
    pub fn is_open(&self, now: Tick) -> bool {
        now >= self.opens_at
    }

    /// Avancement du chantier dans `[0, 1]` à `now`, d'après sa durée totale.
    #[must_use]
    pub fn construction_progress(&self, now: Tick) -> Fixed {
        if self.is_open(now) {
            return Fixed::ONE;
        }
        let total = self.spec.construction_ticks(self.length_m).max(1);
        let remaining = self.opens_at.raw() - now.raw();
        let done = total.saturating_sub(remaining);
        Fixed::from_ratio(done.min(i32::MAX as u64) as i32, total.min(i32::MAX as u64) as i32).clamp01()
    }
}

/// Relevé du réseau avant un geste (voir [`RoadNetwork::mark`]).
#[derive(Clone, Debug)]
pub struct RoadMark {
    nodes: Vec<RoadNode>,
    segments: Vec<Option<RoadSegment>>,
    roundabouts: Vec<Roundabout>,
}

/// Un segment avant et après un geste (`None` : absent).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SegmentChange {
    pub index: u32,
    pub before: Option<RoadSegment>,
    pub after: Option<RoadSegment>,
}

/// Un nœud avant (`None` : créé par le geste) et après.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NodeChange {
    pub index: u32,
    pub before: Option<RoadNode>,
    pub after: RoadNode,
}

/// Ce qu'un geste a changé au réseau routier (annulation, règles 28).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoadChange {
    pub segments: Vec<SegmentChange>,
    pub nodes: Vec<NodeChange>,
    /// Ronds-points avant et après, s'ils ont changé.
    pub roundabouts: Option<(Vec<Roundabout>, Vec<Roundabout>)>,
}

impl RoadChange {
    /// Segments que le geste a créés (ils disparaissent à l'annulation).
    pub fn created(&self) -> impl Iterator<Item = SegmentId> + '_ {
        self.segments.iter().filter(|c| c.before.is_none() && c.after.is_some()).map(|c| SegmentId::new(c.index))
    }
}

/// Rond-point : anneau de segments à sens unique autour d'un îlot central.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Roundabout {
    pub center: Point,
    /// Rayon de l'axe de l'anneau (m).
    pub radius_m: Fixed,
    /// Nœuds de l'anneau, dans le sens de circulation.
    pub nodes: Vec<NodeId>,
    pub spec: RoadSpec,
    /// Aménagement de l'îlot central (dessin seulement).
    pub island: RoundaboutIsland,
}

/// Écart minimal entre deux branches d'un rond-point, et entre deux
/// ronds-points (m), règles 42.
pub const ROUNDABOUT_ARM_GAP_M: i32 = 6;

/// Pseudo-angle d'un vecteur unitaire, croissant avec l'angle
/// trigonométrique sur [0, 4) (« angle losange ») : sert à ordonner sans
/// trigonométrie.
fn pseudo_angle((x, y): (Fixed, Fixed)) -> Fixed {
    let one = Fixed::ONE;
    let s = x.abs() + y.abs();
    if s.is_zero() {
        return Fixed::ZERO;
    }
    if y >= Fixed::ZERO {
        if x >= Fixed::ZERO { y.div(s) } else { one + (-x).div(s) }
    } else if x < Fixed::ZERO {
        Fixed::from_int(2) + (-y).div(s)
    } else {
        Fixed::from_int(3) + x.div(s)
    }
}

/// Rayon d'anneau le plus petit et le plus grand admis (m), règles 42.
pub const ROUNDABOUT_MIN_RADIUS_M: i32 = 8;
pub const ROUNDABOUT_MAX_RADIUS_M: i32 = 48;

/// Aménagement de l'îlot central d'un rond-point (règles 42) : un choix de
/// dessin, sans effet sur la circulation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RoundaboutIsland {
    /// Pelouse bordée d'un massif (l'îlot d'avant les règles 42).
    #[default]
    Lawn,
    /// Massifs de fleurs en couronnes.
    Flowers,
    /// Bosquet d'arbres.
    Trees,
    /// Bassin et jet d'eau.
    Fountain,
    /// Statue sur socle, au milieu d'un parterre.
    Monument,
    /// Îlot franchissable : dôme pavé peint, sans bordure haute (petits
    /// ronds-points, les camions roulent dessus).
    Mountable,
}

impl RoundaboutIsland {
    pub const ALL: [Self; 6] = [Self::Lawn, Self::Flowers, Self::Trees, Self::Fountain, Self::Monument, Self::Mountable];

    /// Code du journal.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Lawn => 0,
            Self::Flowers => 1,
            Self::Trees => 2,
            Self::Fountain => 3,
            Self::Monument => 4,
            Self::Mountable => 5,
        }
    }

    #[must_use]
    pub fn from_code(code: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|i| i.code() == code)
    }

    /// Clé du nom affiché (fichiers de langue).
    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::Lawn => "roundabout-island-lawn",
            Self::Flowers => "roundabout-island-flowers",
            Self::Trees => "roundabout-island-trees",
            Self::Fountain => "roundabout-island-fountain",
            Self::Monument => "roundabout-island-monument",
            Self::Mountable => "roundabout-island-mountable",
        }
    }
}

/// Spécification de l'anneau : `lanes` voies à sens unique (1 à 3), rue à
/// 40 km/h, avec le profil en travers voulu.
#[must_use]
pub const fn roundabout_spec(lanes: u8, features: RoadFeatures) -> RoadSpec {
    let lanes = if lanes < 1 {
        1
    } else if lanes > 3 {
        3
    } else {
        lanes
    };
    RoadSpec { forward_lanes: lanes, backward_lanes: 0, speed_kph: 40, class: RoadClass::Street, features }
}

/// Arête orientée d'adjacence CSR.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EdgeRef {
    pub segment: SegmentId,
    pub from: NodeId,
    pub to: NodeId,
}

/// Projection de `p` sur la corde `[a, b]` : `(fraction dans [0, 1], point)`.
pub(crate) fn project(p: Point, a: Point, b: Point) -> (Fixed, Point) {
    let (abx, aby) = (i128::from((b.x - a.x).raw()), i128::from((b.y - a.y).raw()));
    let (apx, apy) = (i128::from((p.x - a.x).raw()), i128::from((p.y - a.y).raw()));
    let len2 = abx * abx + aby * aby;
    if len2 == 0 {
        return (Fixed::ZERO, a);
    }
    let t = crate::fixed::div_i128((apx * abx + apy * aby) * i128::from(crate::fixed::ONE_RAW), len2).clamp(0, i128::from(crate::fixed::ONE_RAW));
    let t = Fixed::from_raw(t as i64);
    (t, a.lerp(b, t))
}

/// Intersection stricte de deux cordes `[a, b]` et `[c, d]` : fractions le
/// long de chacune (arithmétique entière exacte).
pub(crate) fn chord_intersection(a: Point, b: Point, c: Point, d: Point) -> Option<(Fixed, Fixed)> {
    let r = (i128::from((b.x - a.x).raw()), i128::from((b.y - a.y).raw()));
    let s = (i128::from((d.x - c.x).raw()), i128::from((d.y - c.y).raw()));
    let qp = (i128::from((c.x - a.x).raw()), i128::from((c.y - a.y).raw()));
    let denom = r.0 * s.1 - r.1 * s.0;
    if denom == 0 {
        return None;
    }
    let t_num = qp.0 * s.1 - qp.1 * s.0;
    let u_num = qp.0 * r.1 - qp.1 * r.0;
    let one = i128::from(crate::fixed::ONE_RAW);
    let (t, u) = (crate::fixed::div_i128(t_num * one, denom), crate::fixed::div_i128(u_num * one, denom));
    if !(0..one).contains(&t) || !(0..one).contains(&u) {
        return None;
    }
    Some((Fixed::from_raw(t as i64), Fixed::from_raw(u as i64)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoadError {
    UnknownNode(NodeId),
    UnknownSegment(SegmentId),
    SelfLoop,
    DuplicateSegment,
    NoLanes,
    ZeroSpeed,
    DegenerateLength,
    /// Remplacement par le même type.
    SameType,
    /// Remplacement impossible (autoroute, anneau de rond-point).
    NotReplaceable,
    /// Pas de carrefour réglable à cet endroit (règles 34).
    NoJunction,
    /// Pas assez d'argent pour la pose (règles 36).
    InsufficientFunds,
    /// Rond-point impossible ici (règles 42) : un autre rond-point, une
    /// voie rapide au sol, ou deux routes qui arrivent trop près l'une de
    /// l'autre sur l'anneau.
    RoundaboutBlocked,
}

impl RoadError {
    /// Clé du message affiché au joueur (fichiers de langue).
    #[must_use]
    pub const fn message_key(&self) -> &'static str {
        match self {
            RoadError::UnknownNode(_) => "error-road-unknown-node",
            RoadError::UnknownSegment(_) => "error-road-unknown-segment",
            RoadError::SelfLoop => "error-road-self-loop",
            RoadError::DuplicateSegment => "error-road-duplicate",
            RoadError::NoLanes => "error-road-no-lanes",
            RoadError::ZeroSpeed => "error-road-zero-speed",
            RoadError::DegenerateLength => "error-road-too-short",
            RoadError::SameType => "error-road-same-type",
            RoadError::NotReplaceable => "error-road-not-replaceable",
            RoadError::NoJunction => "error-road-no-junction",
            RoadError::InsufficientFunds => "error-insufficient-funds",
            RoadError::RoundaboutBlocked => "error-road-roundabout-blocked",
        }
    }

    /// Toutes les variantes (valeurs d'exemple pour les identifiants) : sert
    /// aux tests de complétude des fichiers de langue.
    pub const ALL: [RoadError; 12] = [
        RoadError::UnknownNode(NodeId::new(0)),
        RoadError::UnknownSegment(SegmentId::new(0)),
        RoadError::SelfLoop,
        RoadError::DuplicateSegment,
        RoadError::NoLanes,
        RoadError::ZeroSpeed,
        RoadError::DegenerateLength,
        RoadError::SameType,
        RoadError::NotReplaceable,
        RoadError::NoJunction,
        RoadError::InsufficientFunds,
        RoadError::RoundaboutBlocked,
    ];
}

impl core::fmt::Display for RoadError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            RoadError::UnknownNode(n) => write!(f, "nœud inconnu {n}"),
            RoadError::UnknownSegment(s) => write!(f, "segment inconnu {s}"),
            RoadError::SelfLoop => write!(f, "un segment ne peut pas boucler sur son nœud"),
            RoadError::DuplicateSegment => write!(f, "ces deux nœuds sont déjà reliés"),
            RoadError::NoLanes => write!(f, "segment sans voie"),
            RoadError::ZeroSpeed => write!(f, "vitesse nulle"),
            RoadError::DegenerateLength => write!(f, "segment de longueur nulle"),
            RoadError::SameType => write!(f, "la route est déjà de ce type"),
            RoadError::NotReplaceable => write!(f, "cette route ne peut pas changer de type"),
            RoadError::NoJunction => write!(f, "pas de carrefour réglable ici"),
            RoadError::InsufficientFunds => write!(f, "pas assez d’argent pour cette route"),
            RoadError::RoundaboutBlocked => write!(f, "pas de place pour ce rond-point"),
        }
    }
}

impl std::error::Error for RoadError {}

/// Réseau routier (nœuds + segments + adjacence CSR).
#[derive(Clone, Debug, Default)]
pub struct RoadNetwork {
    nodes: Vec<RoadNode>,
    segments: Vec<Option<RoadSegment>>,
    live_segments: u32,
    /// Index paire -> segment. `HashMap` uniquement pour les *lookups*
    /// (jamais itéré : l'ordre d'itération d'un HashMap n'est pas déterministe).
    pair_index: HashMap<(u32, u32), SegmentId>,
    offsets: Vec<u32>,
    edges: Vec<EdgeRef>,
    adjacency_stale: bool,
    roundabouts: Vec<Roundabout>,
    /// Voies d'accélération et de décélération (règles 31) : on entre sur
    /// une route de la classe autoroute sans s'arrêter.
    free_merges: bool,
    /// Effets du profil en travers (règles 33) : stationnement, voies de
    /// bus, pistes cyclables.
    profile_effects: bool,
    /// Carrefours réglables (règles 34) : régime voulu, et attente à
    /// chaque entrée selon la charge.
    junction_controls: bool,
    /// Réglages qui diffèrent du réglage par défaut, par nœud.
    junctions: std::collections::BTreeMap<u32, JunctionSetting>,
    /// Attente (ms) en arrivant au bout `a` (`[0]`) ou `b` (`[1]`) de
    /// chaque segment, refaite après chaque balayage du trafic.
    waits: Vec<[u32; 2]>,
    /// Voies de tourne et interdictions de tourner (règles 35).
    turn_rules: bool,
    /// Ce que l'itinéraire doit savoir de chaque bout de segment, refait
    /// avec les attentes : voir [`EndInfo`].
    ends: Vec<[EndInfo; 2]>,
    /// Usure des routes (règles 37).
    wear_rules: bool,
    /// Usure de chaque segment, en millionièmes (`wear::FULL_PPM` : hors
    /// d'usage), par indice de segment.
    wear: Vec<u32>,
}

/// Un bout de segment, vu de son nœud (règles 35).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EndInfo {
    /// Direction du segment au nœud, unitaire, en s'éloignant du nœud.
    pub dir: Point,
    /// Bras du nœud.
    pub degree: u16,
    /// Attente de plus pour tourner à gauche en arrivant par ce bout (ms).
    pub left_ms: u32,
    /// Tourner à gauche est interdit en arrivant par ce bout.
    pub no_left: bool,
}

/// Mouvement d'un tronçon au suivant, à un nœud.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    Straight,
    Right,
    Left,
    /// Demi-tour (sur le même tronçon, ou presque à rebours).
    UTurn,
}

/// Régime voulu d'un carrefour (règles 34).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum JunctionMode {
    /// Comme avant : feux dès qu'une avenue ou un boulevard s'y croise,
    /// sinon priorité à l'axe le plus droit (stops ou cédez ailleurs).
    #[default]
    Auto,
    /// Feux sur toutes les entrées.
    Lights,
    /// Stop sur toutes les entrées.
    AllStop,
    /// Priorité à l'axe le plus droit, même entre avenues : pas de feux.
    Priority,
}

impl JunctionMode {
    pub const ALL: [JunctionMode; 4] = [JunctionMode::Auto, JunctionMode::Lights, JunctionMode::AllStop, JunctionMode::Priority];

    /// Indice (journal).
    #[must_use]
    pub const fn index(self) -> u8 {
        match self {
            JunctionMode::Auto => 0,
            JunctionMode::Lights => 1,
            JunctionMode::AllStop => 2,
            JunctionMode::Priority => 3,
        }
    }

    #[must_use]
    pub fn from_index(i: u8) -> Option<Self> {
        Self::ALL.get(usize::from(i)).copied()
    }

    /// Clé du nom affiché (fichiers de langue).
    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            JunctionMode::Auto => "junction-auto",
            JunctionMode::Lights => "junction-lights",
            JunctionMode::AllStop => "junction-all-stop",
            JunctionMode::Priority => "junction-priority",
        }
    }
}

/// Réglage d'un carrefour : régime, passages piétons, et (règles 35)
/// voies de tourne et interdiction de tourner à gauche.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct JunctionSetting {
    pub mode: JunctionMode,
    pub crossings: bool,
    /// Voie de tourne à gauche aux entrées qui ont la place : deux voies
    /// entrantes au moins, ou la zone hachurée d'une avenue 2+1.
    pub turn_lanes: bool,
    pub no_left: bool,
}

impl Default for JunctionSetting {
    fn default() -> Self {
        Self { mode: JunctionMode::Auto, crossings: true, turn_lanes: false, no_left: false }
    }
}

impl JunctionSetting {
    /// Drapeaux du journal : passages piétons, voies de tourne, gauche
    /// interdite.
    #[must_use]
    pub const fn flags(self) -> u8 {
        self.crossings as u8 | (self.turn_lanes as u8) << 1 | (self.no_left as u8) << 2
    }

    #[must_use]
    pub const fn with_flags(mode: JunctionMode, flags: u8) -> Self {
        Self { mode, crossings: flags & 1 != 0, turn_lanes: flags & 2 != 0, no_left: flags & 4 != 0 }
    }
}

/// Régime d'une entrée de carrefour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum EntryControl {
    /// Axe prioritaire (ou pas de carrefour).
    #[default]
    Priority,
    Stop,
    GiveWay,
    Lights,
}

/// Attente à une entrée (ms) : fixe, puis par unité de charge croisée
/// (prioritaires pour un stop ou un cédez ; tous les autres bras pour un
/// stop partout), ou de charge propre pour des feux.
const WAIT_PRIORITY_MS: u32 = 1_000;
const WAIT_GIVE_WAY_MS: (u32, u32) = (3_000, 8_000);
const WAIT_STOP_MS: (u32, u32) = (6_000, 10_000);
const WAIT_LIGHTS_MS: (u32, u32) = (9_000, 3_000);
/// Tourner à gauche (règles 35) : attendre un trou dans le trafic d'en
/// face, plus court depuis une voie de tourne.
const LEFT_MS: (u32, u32) = (2_000, 6_000);
const LEFT_LANE_MS: (u32, u32) = (1_000, 4_000);
/// Sans voie de tourne, ceux qui tournent à gauche bloquent ceux qui vont
/// tout droit : attente de plus selon la charge de l'entrée.
const BLOCKING_MS: (u32, u32) = (0, 3_000);
/// Attente au carrefour tant qu'elle n'est pas calculée (segment neuf).
pub const DEFAULT_WAIT_MS: u32 = 4_000;

/// Marques par tuile des éléments de profil (règles 33) : voir
/// [`RoadNetwork::feature_tiles`].
pub mod marks {
    /// Tuile d'une route plantée d'arbres, ou voisine.
    pub const TREES: u8 = 1;
    /// Tuile d'une autoroute bordée de murs antibruit.
    pub const NOISE_WALL: u8 = 1 << 1;
    /// Tuile d'une route à stationnement, ou voisine.
    pub const PARKING: u8 = 1 << 2;
}

impl RoadNetwork {
    /// Carrefours réglables (règles 34) ?
    #[must_use]
    pub const fn junction_controls(&self) -> bool {
        self.junction_controls
    }

    /// Active les carrefours réglables (le monde, selon ses règles).
    pub fn set_junction_controls(&mut self, on: bool) {
        self.junction_controls = on;
    }

    /// Réglage du carrefour `node`.
    #[must_use]
    pub fn junction(&self, node: NodeId) -> JunctionSetting {
        self.junctions.get(&node.raw()).copied().unwrap_or_default()
    }

    /// Empreinte des réglages de carrefour (le rendu se refait quand elle
    /// change).
    #[must_use]
    pub fn junctions_key(&self) -> u32 {
        self.junctions.iter().fold(0u32, |h, (node, s)| {
            let v = node.wrapping_mul(0x9E37_79B9) ^ (u32::from(s.mode.index()) << 3 | u32::from(s.flags()));
            h.rotate_left(5) ^ v
        })
    }

    /// Règle le carrefour `node`.
    pub fn set_junction(&mut self, node: NodeId, setting: JunctionSetting) {
        if setting == JunctionSetting::default() {
            self.junctions.remove(&node.raw());
        } else {
            self.junctions.insert(node.raw(), setting);
        }
    }

    /// Bras de chaque nœud : `(segment, le nœud est-il son bout a ?)`, dans
    /// l'ordre des segments.
    fn arms(&self) -> Vec<Vec<(SegmentId, bool)>> {
        let mut arms = vec![Vec::new(); self.nodes.len()];
        for (id, seg) in self.segments() {
            if let Some(list) = arms.get_mut(seg.a.index()) {
                list.push((id, true));
            }
            if seg.a != seg.b {
                if let Some(list) = arms.get_mut(seg.b.index()) {
                    list.push((id, false));
                }
            }
        }
        arms
    }

    /// Nœud d'un anneau de rond-point ?
    fn on_ring(&self, node: NodeId) -> bool {
        self.roundabouts.iter().any(|r| r.nodes.contains(&node))
    }

    /// Carrefour réglable le plus proche de `p`, à moins de `within` : trois
    /// bras au moins, hors anneau de rond-point.
    #[must_use]
    pub fn junction_near(&self, p: Point, within: Fixed) -> Option<NodeId> {
        let arms = self.arms();
        let limit = within.mul(within);
        self.nodes()
            .filter(|(id, _)| arms[id.index()].len() >= 3 && !self.on_ring(*id))
            .map(|(id, n)| (id, n.pos.distance_squared(p)))
            .filter(|(_, d)| *d <= limit)
            .min_by_key(|(id, d)| (*d, id.raw()))
            .map(|(id, _)| id)
    }

    /// Direction d'un bras au nœud, unitaire, en s'éloignant du nœud.
    fn arm_dir(seg: &RoadSegment, at_a: bool) -> Point {
        let c = &seg.curve;
        let (from, toward) = if at_a { (c.p0, if c.c0 == c.p0 { c.p1 } else { c.c0 }) } else { (c.p1, if c.c1 == c.p1 { c.p0 } else { c.c1 }) };
        let (dx, dy) = (toward.x - from.x, toward.y - from.y);
        let l = from.distance(toward);
        if l.is_zero() { Point::default() } else { Point::new(dx.div(l), dy.div(l)) }
    }

    /// Régime de chaque entrée du nœud (même règle que le rendu) : bras
    /// dans l'ordre de `arms`.
    fn entry_controls(&self, node: NodeId, arms: &[(SegmentId, bool)], now: Tick) -> Vec<EntryControl> {
        let n = arms.len();
        let mut out = vec![EntryControl::Priority; n];
        let segs: Vec<&RoadSegment> = arms.iter().filter_map(|(id, _)| self.segment(*id)).collect();
        if segs.len() != n || n < 3 {
            return out;
        }
        let ring = |s: &RoadSegment| self.roundabouts.iter().any(|r| r.nodes.contains(&s.a) && r.nodes.contains(&s.b));
        let usable = |s: &RoadSegment| s.is_open(now) && s.spec.class != RoadClass::Highway && !ring(s);
        if self.on_ring(node) {
            for (k, s) in segs.iter().enumerate() {
                if usable(s) {
                    out[k] = EntryControl::GiveWay;
                }
            }
            return out;
        }
        let mode = self.junction(node).mode;
        let wide = segs.iter().any(|s| matches!(s.spec.class, RoadClass::Avenue | RoadClass::Boulevard));
        let all = match mode {
            JunctionMode::Lights => Some(EntryControl::Lights),
            JunctionMode::AllStop => Some(EntryControl::Stop),
            JunctionMode::Auto if wide => Some(EntryControl::Lights),
            JunctionMode::Auto | JunctionMode::Priority => None,
        };
        if let Some(control) = all {
            for (k, s) in segs.iter().enumerate() {
                if usable(s) {
                    out[k] = control;
                }
            }
            return out;
        }
        // Axe prioritaire : la paire de bras la plus alignée.
        let dirs: Vec<Point> = arms.iter().zip(&segs).map(|((_, at_a), s)| Self::arm_dir(s, *at_a)).collect();
        let mut best = (0, 1, Fixed::from_int(2));
        for i in 0..n {
            for j in i + 1..n {
                let d = dirs[i].x.mul(dirs[j].x) + dirs[i].y.mul(dirs[j].y);
                if d < best.2 {
                    best = (i, j, d);
                }
            }
        }
        for (k, s) in segs.iter().enumerate() {
            if k != best.0 && k != best.1 && usable(s) {
                out[k] = if n >= 4 { EntryControl::Stop } else { EntryControl::GiveWay };
            }
        }
        out
    }

    /// Régime d'une entrée : en arrivant par `segment` au nœud `node`.
    #[must_use]
    pub fn entry_control(&self, node: NodeId, segment: SegmentId, now: Tick) -> EntryControl {
        let arms: Vec<(SegmentId, bool)> = self.segments().filter(|(_, s)| s.a == node || s.b == node).map(|(id, s)| (id, s.a == node)).collect();
        arms.iter().position(|(id, _)| *id == segment).map_or(EntryControl::Priority, |k| self.entry_controls(node, &arms, now)[k])
    }

    /// Voies de tourne et interdictions (règles 35) ?
    #[must_use]
    pub const fn turn_rules(&self) -> bool {
        self.turn_rules
    }

    /// Active les voies de tourne et les interdictions (le monde, selon ses
    /// règles).
    pub fn set_turn_rules(&mut self, on: bool) {
        self.turn_rules = on;
    }

    /// Les routes s'usent-elles (règles 37) ?
    #[must_use]
    pub const fn wear_rules(&self) -> bool {
        self.wear_rules
    }

    pub fn set_wear_rules(&mut self, on: bool) {
        self.wear_rules = on;
    }

    /// Usure d'un segment (millionièmes ; 0 avant les règles 37).
    #[must_use]
    pub fn wear_ppm(&self, segment: SegmentId) -> u32 {
        if self.wear_rules { self.wear.get(segment.index()).copied().unwrap_or(0) } else { 0 }
    }

    pub fn set_wear_ppm(&mut self, segment: SegmentId, ppm: u32) {
        let i = segment.index();
        if self.wear.len() <= i {
            self.wear.resize(i + 1, 0);
        }
        self.wear[i] = ppm.min(crate::wear::FULL_PPM);
    }

    /// Ralentissement (%) d'une chaussée usée : nul jusqu'à mi-usure, puis
    /// jusqu'à [`crate::wear::MAX_SLOWDOWN_PERCENT`] hors d'usage.
    #[must_use]
    pub fn wear_slowdown_percent(&self, segment: SegmentId) -> u32 {
        let half = crate::wear::FULL_PPM / 2;
        let over = self.wear_ppm(segment).saturating_sub(half);
        (u64::from(over) * u64::from(crate::wear::MAX_SLOWDOWN_PERCENT) / u64::from(half)) as u32
    }

    /// Stade d'usure visible : 0 (bon), 1 (fissuré), 2 (abîmé).
    #[must_use]
    pub fn wear_stage(&self, segment: SegmentId) -> u8 {
        match self.wear_ppm(segment) {
            p if p >= crate::wear::DAMAGED_PPM => 2,
            p if p >= crate::wear::CRACKED_PPM => 1,
            _ => 0,
        }
    }

    /// Empreinte des stades d'usure (le rendu se refait quand elle change).
    #[must_use]
    pub fn wear_key(&self) -> u64 {
        self.segments().fold(0u64, |h, (id, _)| {
            let stage = self.wear_stage(id);
            if stage == 0 { h } else { h ^ (u64::from(id.raw()).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ u64::from(stage)).rotate_left(u32::from(stage) * 7) }
        })
    }

    /// Voies qui arrivent au nœud par ce bout du segment.
    fn incoming_lanes(seg: &RoadSegment, at_a: bool) -> u8 {
        if at_a { seg.spec.backward_lanes } else { seg.spec.forward_lanes }
    }

    /// Une voie de tourne tient-elle à cette entrée ? Deux voies entrantes
    /// au moins, ou la zone hachurée d'une avenue 2+1 (vers son sens léger).
    #[must_use]
    pub fn turn_lane_fits(seg: &RoadSegment, at_a: bool) -> bool {
        let spec = seg.spec;
        let incoming = Self::incoming_lanes(seg, at_a);
        let outgoing = if at_a { spec.forward_lanes } else { spec.backward_lanes };
        incoming >= 2 || (incoming >= 1 && outgoing > incoming)
    }

    /// Bout d'un segment vu de son nœud (règles 35).
    #[must_use]
    pub fn end_info(&self, segment: SegmentId, at_b: bool) -> Option<EndInfo> {
        self.ends.get(segment.index()).map(|e| e[usize::from(at_b)])
    }

    /// Mouvement en arrivant par `from` (segment, parcouru de `a` vers `b`
    /// ?) puis en repartant par `to`.
    #[must_use]
    pub fn turn(&self, from: (SegmentId, bool), to: (SegmentId, bool)) -> Turn {
        if from.0 == to.0 {
            return Turn::UTurn;
        }
        let (Some(a), Some(b)) = (self.end_info(from.0, from.1), self.end_info(to.0, !to.1)) else { return Turn::Straight };
        // En arrivant : à rebours de la direction du bout.
        let (ix, iy) = (Fixed::ZERO - a.dir.x, Fixed::ZERO - a.dir.y);
        let (ox, oy) = (b.dir.x, b.dir.y);
        let cross = ix.mul(oy) - iy.mul(ox);
        let dot = ix.mul(ox) + iy.mul(oy);
        if dot < Fixed::ZERO - Fixed::from_permille(900) {
            Turn::UTurn
        } else if cross < Fixed::ZERO - Fixed::from_permille(350) {
            // Circulation à droite : la droite du sens de marche est (-y, x).
            Turn::Left
        } else if cross > Fixed::from_permille(350) {
            Turn::Right
        } else {
            Turn::Straight
        }
    }

    /// Coût du mouvement d'un tronçon au suivant (ms) ; `None` s'il est
    /// interdit (règles 35 : tourner à gauche là où c'est interdit, demi-
    /// tour ailleurs qu'au bout d'une impasse).
    #[must_use]
    pub fn movement_ms(&self, from: (SegmentId, bool), to: (SegmentId, bool)) -> Option<u64> {
        if !self.turn_rules {
            return Some(0);
        }
        let Some(end) = self.end_info(from.0, from.1) else { return Some(0) };
        match self.turn(from, to) {
            Turn::UTurn if from.0 == to.0 => (end.degree <= 1).then_some(0),
            Turn::Left | Turn::UTurn if end.degree >= 3 => (!end.no_left).then_some(u64::from(end.left_ms)),
            _ => Some(0),
        }
    }

    /// Recalcule l'attente à chaque entrée de carrefour, selon le régime et
    /// la saturation des segments (`load`, 0 à 1 et plus).
    pub fn refresh_waits(&mut self, now: Tick, load: impl Fn(SegmentId) -> Fixed) {
        let mut waits = vec![[0u32; 2]; self.segments.len()];
        let mut ends = vec![[EndInfo::default(); 2]; self.segments.len()];
        let all_arms = self.arms();
        let scaled = |(base, per): (u32, u32), x: Fixed| base + (Fixed::from_int(per as i32).mul(x.clamp01())).floor_to_int().max(0) as u32;
        for (index, arms) in all_arms.iter().enumerate() {
            let node = NodeId::new(index as u32);
            let dirs: Vec<Point> = arms.iter().map(|(id, at_a)| self.segment(*id).map_or(Point::default(), |s| Self::arm_dir(s, *at_a))).collect();
            for ((id, at_a), dir) in arms.iter().zip(&dirs) {
                if let Some(slot) = ends.get_mut(id.index()) {
                    slot[usize::from(!*at_a)] = EndInfo { dir: *dir, degree: arms.len() as u16, left_ms: 0, no_left: false };
                }
            }
            if arms.len() < 3 {
                continue;
            }
            let setting = self.junction(node);
            let controls = self.entry_controls(NodeId::new(index as u32), arms, now);
            let loads: Vec<Fixed> = arms.iter().map(|(id, _)| load(*id).clamp01()).collect();
            let priority: Fixed = controls.iter().zip(&loads).filter(|(c, _)| **c == EntryControl::Priority).fold(Fixed::ZERO, |a, (_, l)| a + *l);
            let total: Fixed = loads.iter().fold(Fixed::ZERO, |a, l| a + *l);
            let all_stop = controls.iter().all(|c| *c == EntryControl::Stop);
            for (k, ((id, at_a), control)) in arms.iter().zip(&controls).enumerate() {
                let highway = self.free_merges && self.segment(*id).is_some_and(|s| s.spec.class == RoadClass::Highway);
                // Règles 35 : tourner à gauche, selon le trafic d'en face (le
                // bras le plus opposé) ; sans voie de tourne, on bloque.
                let mut blocking = 0;
                if self.turn_rules && !highway {
                    let lane = setting.turn_lanes && self.segment(*id).is_some_and(|s| Self::turn_lane_fits(s, *at_a));
                    let facing = (0..arms.len())
                        .filter(|j| *j != k)
                        .min_by_key(|j| (dirs[k].x.mul(dirs[*j].x) + dirs[k].y.mul(dirs[*j].y), *j))
                        .map_or(Fixed::ZERO, |j| loads[j]);
                    if let Some(slot) = ends.get_mut(id.index()) {
                        let end = &mut slot[usize::from(!*at_a)];
                        end.left_ms = scaled(if lane { LEFT_LANE_MS } else { LEFT_MS }, facing);
                        end.no_left = setting.no_left;
                    }
                    if !lane && !setting.no_left {
                        blocking = scaled(BLOCKING_MS, loads[k]);
                    }
                }
                let wait = blocking
                    + match control {
                        // Bretelles et autoroutes : insertion sans arrêt (règles 31).
                        _ if highway => 0,
                        EntryControl::Priority => WAIT_PRIORITY_MS,
                        EntryControl::GiveWay => scaled(WAIT_GIVE_WAY_MS, priority),
                        EntryControl::Stop if all_stop => scaled(WAIT_STOP_MS, total - loads[k]),
                        EntryControl::Stop => scaled(WAIT_STOP_MS, priority),
                        EntryControl::Lights => scaled(WAIT_LIGHTS_MS, loads[k]),
                    };
                if let Some(slot) = waits.get_mut(id.index()) {
                    slot[usize::from(!*at_a)] = wait;
                }
            }
        }
        self.waits = waits;
        self.ends = ends;
    }

    /// Attente en arrivant au bout du segment (`forward` : au bout `b`),
    /// en ms ; [`DEFAULT_WAIT_MS`] tant qu'elle n'est pas calculée.
    #[must_use]
    pub fn wait_ms(&self, segment: SegmentId, forward: bool) -> u32 {
        self.waits.get(segment.index()).map_or(DEFAULT_WAIT_MS, |w| w[usize::from(forward)])
    }

    /// Effets du profil en travers (règles 33) ?
    #[must_use]
    pub const fn profile_effects(&self) -> bool {
        self.profile_effects
    }

    /// Active les effets du profil en travers (le monde, selon ses règles).
    pub fn set_profile_effects(&mut self, on: bool) {
        self.profile_effects = on;
    }

    /// Marques par tuile ([`marks`]) des routes plantées, à murs
    /// antibruit ou à stationnement. Vide sans les effets du profil.
    #[must_use]
    pub fn feature_tiles(&self, width: u32, height: u32, tile_size_m: i32) -> crate::grid::Grid<u8> {
        let mut grid = crate::grid::Grid::new_filled(width, height, 0u8);
        if !self.profile_effects {
            return grid;
        }
        let mut samples = Vec::new();
        for (_, seg) in self.segments() {
            let f = seg.spec.features;
            let (own, around) = (
                if f.has(RoadFeatures::NOISE_WALL) { marks::NOISE_WALL } else { 0 },
                if f.has(RoadFeatures::TREES) { marks::TREES } else { 0 } | if f.has(RoadFeatures::PARKING) { marks::PARKING } else { 0 },
            );
            if own | around == 0 {
                continue;
            }
            seg.curve.sample_into((seg.length_m.ceil_to_int().max(1) as u32 / 4).max(2), &mut samples);
            for p in &samples {
                let (x, y) = (p.x.floor_to_int().div_euclid(tile_size_m), p.y.floor_to_int().div_euclid(tile_size_m));
                for (dx, dy) in (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (dx, dy))) {
                    let bits = if dx == 0 && dy == 0 { own | around } else { around };
                    let (Ok(tx), Ok(ty)) = (u32::try_from(x + dx), u32::try_from(y + dy)) else { continue };
                    if let Some(cell) = grid.tile_at(tx, ty).and_then(|t| grid.get_mut(t)) {
                        *cell |= bits;
                    }
                }
            }
        }
        grid
    }

    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Insertions sans arrêt sur les autoroutes (règles 31) ?
    #[must_use]
    pub const fn free_merges(&self) -> bool {
        self.free_merges
    }

    /// Active les insertions sans arrêt (le monde, selon ses règles).
    pub fn set_free_merges(&mut self, on: bool) {
        self.free_merges = on;
    }

    #[must_use]
    pub fn node_count(&self) -> u32 {
        self.nodes.len() as u32
    }

    /// Nombre d'emplacements de segments (indices possibles, démolis compris).
    #[must_use]
    pub fn segment_slots(&self) -> usize {
        self.segments.len()
    }

    #[must_use]
    pub fn live_segments(&self) -> u32 {
        self.live_segments
    }

    #[must_use]
    pub fn node(&self, id: NodeId) -> Option<&RoadNode> {
        self.nodes.get(id.index())
    }

    #[must_use]
    pub fn segment(&self, id: SegmentId) -> Option<&RoadSegment> {
        self.segments.get(id.index()).and_then(Option::as_ref)
    }

    pub fn segments(&self) -> impl Iterator<Item = (SegmentId, &RoadSegment)> + '_ {
        self.segments.iter().enumerate().filter_map(|(i, s)| s.as_ref().map(|s| (SegmentId::new(i as u32), s)))
    }

    /// Ronds-points construits.
    #[must_use]
    pub fn roundabouts(&self) -> &[Roundabout] {
        &self.roundabouts
    }

    /// Fixe le tick d'ouverture d'un segment (chantier).
    pub fn set_opens_at(&mut self, id: SegmentId, opens_at: Tick) {
        if let Some(Some(seg)) = self.segments.get_mut(id.index()) {
            seg.opens_at = opens_at;
        }
    }

    /// Pose ou retire les rails de tram d'un segment.
    pub fn set_tram(&mut self, id: SegmentId, tram: bool) {
        if let Some(Some(seg)) = self.segments.get_mut(id.index()) {
            seg.tram = tram;
        }
    }

    /// Change le type d'un segment sans toucher à son tracé ni à ses nœuds
    /// (règles 28). Les rails de tram ne restent que sur une rue, une avenue
    /// ou un boulevard.
    ///
    /// # Errors
    /// Segment inconnu, anneau de rond-point, autoroute (avant ou après),
    /// même type, spécification invalide.
    pub fn replace_spec(&mut self, id: SegmentId, spec: RoadSpec) -> Result<(), RoadError> {
        spec.validate()?;
        let ring = self.is_ring_segment(id);
        let Some(Some(seg)) = self.segments.get_mut(id.index()) else {
            return Err(RoadError::UnknownSegment(id));
        };
        if ring || seg.spec.class == RoadClass::Highway || spec.class == RoadClass::Highway {
            return Err(RoadError::NotReplaceable);
        }
        if seg.spec == spec {
            return Err(RoadError::SameType);
        }
        seg.spec = spec;
        if matches!(spec.class, RoadClass::Gravel) {
            seg.tram = false;
        }
        self.adjacency_stale = true;
        Ok(())
    }

    /// Relevé du réseau avant un geste, pour en tirer [`RoadChange`].
    #[must_use]
    pub fn mark(&self) -> RoadMark {
        RoadMark { nodes: self.nodes.clone(), segments: self.segments.clone(), roundabouts: self.roundabouts.clone() }
    }

    /// Ce qui a changé depuis `mark` ; `None` si rien.
    #[must_use]
    pub fn changes_since(&self, mark: &RoadMark) -> Option<RoadChange> {
        let segments: Vec<SegmentChange> = (0..self.segments.len().max(mark.segments.len()))
            .filter_map(|i| {
                let before = mark.segments.get(i).copied().flatten();
                let after = self.segments.get(i).copied().flatten();
                (before != after).then_some(SegmentChange { index: i as u32, before, after })
            })
            .collect();
        let nodes: Vec<NodeChange> = self
            .nodes
            .iter()
            .enumerate()
            .filter_map(|(i, after)| {
                let before = mark.nodes.get(i).copied();
                (before != Some(*after)).then_some(NodeChange { index: i as u32, before, after: *after })
            })
            .collect();
        let roundabouts = (mark.roundabouts != self.roundabouts).then(|| (mark.roundabouts.clone(), self.roundabouts.clone()));
        (!segments.is_empty() || !nodes.is_empty() || roundabouts.is_some()).then_some(RoadChange { segments, nodes, roundabouts })
    }

    /// Le réseau est-il encore tel que `change` l'a laissé (sur ce que le
    /// geste a touché) ?
    #[must_use]
    pub fn can_restore(&self, change: &RoadChange) -> bool {
        change.segments.iter().all(|c| self.segments.get(c.index as usize).copied().flatten() == c.after)
            && change.nodes.iter().all(|c| self.nodes.get(c.index as usize) == Some(&c.after))
            && change.roundabouts.as_ref().is_none_or(|(_, after)| *after == self.roundabouts)
    }

    /// Défait `change`. Les segments neufs redeviennent des tombes (leurs
    /// ids ne resservent pas) ; les nœuds neufs restent, isolés.
    pub fn restore(&mut self, change: &RoadChange) {
        for c in &change.segments {
            if let Some(seg) = c.after {
                self.pair_index.remove(&pair_key(seg.a, seg.b));
                self.live_segments -= 1;
            }
        }
        for c in &change.segments {
            let index = c.index as usize;
            if self.segments.len() <= index {
                self.segments.resize(index + 1, None);
            }
            self.segments[index] = c.before;
            if let Some(seg) = c.before {
                self.pair_index.insert(pair_key(seg.a, seg.b), SegmentId::new(c.index));
                self.live_segments += 1;
            }
        }
        for c in &change.nodes {
            if let Some(node) = c.before {
                self.nodes[c.index as usize] = node;
            }
        }
        if let Some((before, _)) = &change.roundabouts {
            self.roundabouts.clone_from(before);
        }
        self.adjacency_stale = true;
    }

    /// Longueur totale des rails de tram (m).
    #[must_use]
    pub fn tram_track_m(&self) -> Fixed {
        self.segments().filter(|(_, s)| s.tram).fold(Fixed::ZERO, |sum, (_, s)| sum + s.length_m)
    }

    /// Plus proche ouverture à venir après `now` (chantiers en cours).
    #[must_use]
    pub fn next_opening(&self, now: Tick) -> Option<Tick> {
        self.segments().map(|(_, s)| s.opens_at).filter(|t| *t > now).min()
    }

    /// Démolit un segment ; si c'est un arc de rond-point, tout l'anneau.
    /// Renvoie le nombre de segments supprimés.
    ///
    /// # Errors
    /// Segment inconnu.
    pub fn bulldoze(&mut self, id: SegmentId) -> Result<u32, RoadError> {
        let seg = *self.segment(id).ok_or(RoadError::UnknownSegment(id))?;
        let ring = self.roundabouts.iter().position(|r| r.nodes.contains(&seg.a) && r.nodes.contains(&seg.b));
        let Some(index) = ring else {
            self.disconnect(id)?;
            return Ok(1);
        };
        let roundabout = self.roundabouts.remove(index);
        let mut removed = 0;
        for i in 0..roundabout.nodes.len() {
            let (a, b) = (roundabout.nodes[i], roundabout.nodes[(i + 1) % roundabout.nodes.len()]);
            if let Some(s) = self.find_segment(a, b) {
                self.disconnect(s)?;
                removed += 1;
            }
        }
        Ok(removed)
    }

    /// Construit un rond-point de 8 nœuds autour de `center`.
    ///
    /// La géométrie est exacte en arithmétique entière : les nœuds sont aux
    /// multiples de 45° (cos/sin ∈ {0, ±1, ±√2/2}) et chaque arc de 45° est
    /// une cubique de Bézier de poignée `4/3·tan(π/16)·r`, l'approximation
    /// standard du cercle (écart < 0,01 % du rayon). Le sens de circulation
    /// est anti-horaire vu du ciel (circulation à droite). Les poignées sont
    /// portées par les segments (`fixed_curve`), pas par les nœuds : une rue
    /// qui aboutit sur l'anneau y arrive droite.
    ///
    /// # Errors
    /// Spécification invalide, rayon trop petit.
    pub fn add_roundabout(&mut self, center: Point, radius_m: Fixed, spec: RoadSpec) -> Result<Vec<SegmentId>, RoadError> {
        spec.validate()?;
        if radius_m < Fixed::from_int(6) {
            return Err(RoadError::DegenerateLength);
        }
        // √2/2 et 4/3·tan(π/16) en Q16.16 (constantes, pas de flottant).
        let half_sqrt2 = Fixed::from_raw(46_341);
        let arc_handle = Fixed::from_raw(17_381);
        // Directions unitaires aux 8 positions, sens anti-horaire vu du ciel
        // (Y de la carte vers le sud) : angle décroissant.
        let units: [(Fixed, Fixed); 8] = [
            (Fixed::ONE, Fixed::ZERO),
            (half_sqrt2, -half_sqrt2),
            (Fixed::ZERO, -Fixed::ONE),
            (-half_sqrt2, -half_sqrt2),
            (-Fixed::ONE, Fixed::ZERO),
            (-half_sqrt2, half_sqrt2),
            (Fixed::ZERO, Fixed::ONE),
            (half_sqrt2, half_sqrt2),
        ];
        let nodes: Vec<NodeId> = units.iter().map(|(ux, uy)| self.add_node(Point::new(center.x + ux.mul(radius_m), center.y + uy.mul(radius_m)))).collect();
        let handle_len = arc_handle.mul(radius_m);
        // Tangente dans le sens de marche au point d'angle θ décroissant : (uy, -ux).
        let tangent = |i: usize| {
            let (ux, uy) = units[i];
            Point::new(uy.mul(handle_len), (-ux).mul(handle_len))
        };
        let mut segments = Vec::with_capacity(8);
        for i in 0..8 {
            let j = (i + 1) % 8;
            let (a, b) = (nodes[i], nodes[j]);
            let (pa, pb) = (self.nodes[a.index()].pos, self.nodes[b.index()].pos);
            let curve = BezierCubic::from_handles(pa, tangent(i), pb, tangent(j));
            segments.push(self.connect_curve(a, b, spec, curve)?);
        }
        self.roundabouts.push(Roundabout { center, radius_m, nodes, spec, island: RoundaboutIsland::Lawn });
        Ok(segments)
    }

    /// Pose un rond-point raccordé au réseau (règles 42).
    ///
    /// Chaque route au sol qui croise le cercle de l'axe y est coupée : sa
    /// partie intérieure disparaît (avec le carrefour qu'elle remplace) et
    /// son bout extérieur devient un nœud de l'anneau. Des nœuds de
    /// remplissage aux multiples de 45° complètent l'anneau loin des
    /// branches, pour qu'aucun arc ne dépasse 90° ; chaque arc est une
    /// cubique de poignée `4/3·tan(Δθ/4)·r` (calcul entier, racines
    /// carrées de [`Fixed`]). Les ponts et les tunnels passent par-dessus
    /// ou par-dessous sans être touchés.
    ///
    /// Renvoie les segments de l'anneau.
    ///
    /// # Errors
    /// Spécification invalide, rayon hors bornes, autre rond-point trop
    /// proche, voie rapide au sol dans le cercle, deux branches à moins de
    /// [`ROUNDABOUT_ARM_GAP_M`] l'une de l'autre.
    pub fn place_roundabout(&mut self, center: Point, radius_m: Fixed, spec: RoadSpec, island: RoundaboutIsland) -> Result<Vec<SegmentId>, RoadError> {
        // Un refus ne laisse aucune route coupée.
        let mark = self.mark();
        let placed = self.lay_roundabout(center, radius_m, spec, island);
        if placed.is_err() {
            if let Some(change) = self.changes_since(&mark) {
                self.restore(&change);
            }
            self.ensure_topology();
        }
        placed
    }

    fn lay_roundabout(&mut self, center: Point, radius_m: Fixed, spec: RoadSpec, island: RoundaboutIsland) -> Result<Vec<SegmentId>, RoadError> {
        spec.validate()?;
        if radius_m < Fixed::from_int(ROUNDABOUT_MIN_RADIUS_M) || radius_m > Fixed::from_int(ROUNDABOUT_MAX_RADIUS_M) {
            return Err(RoadError::DegenerateLength);
        }
        let gap = Fixed::from_int(ROUNDABOUT_ARM_GAP_M);
        if self.roundabouts.iter().any(|r| r.center.distance(center) < r.radius_m + radius_m + gap) {
            return Err(RoadError::RoundaboutBlocked);
        }
        // Routes touchées : paramètres où elles croisent le cercle, ou
        // entièrement dedans.
        let inside = |p: Point| p.distance_squared(center) < radius_m.mul(radius_m);
        let mut touched: Vec<(SegmentId, Vec<Fixed>)> = Vec::new();
        let mut samples = Vec::new();
        let reach = radius_m + Fixed::from_int(2);
        for (id, seg) in self.segments() {
            let (x0, y0, x1, y1) = seg.curve.control_bounds();
            if x0 > center.x + reach || x1 < center.x - reach || y0 > center.y + reach || y1 < center.y - reach {
                continue;
            }
            let steps = seg.curve.suggested_steps().max(32);
            seg.curve.sample_into(steps, &mut samples);
            let ins: Vec<bool> = samples.iter().map(|p| inside(*p)).collect();
            if !ins.iter().any(|b| *b) {
                continue;
            }
            if !self.at_grade(seg) {
                continue; // pont ou tunnel : il passe
            }
            if seg.spec.class == RoadClass::Highway {
                return Err(RoadError::RoundaboutBlocked);
            }
            let at = |k: usize| Fixed::from_raw(((k as i64) << 16) / i64::from(steps));
            let mut cuts = Vec::new();
            for k in 0..samples.len() - 1 {
                if ins[k] != ins[k + 1] {
                    // Dichotomie sur la courbe, entre les deux échantillons.
                    let (mut lo, mut hi) = (at(k), at(k + 1));
                    for _ in 0..24 {
                        let mid = Fixed::from_raw((lo.raw() + hi.raw()) / 2);
                        if inside(seg.curve.eval(mid)) == ins[k] {
                            lo = mid;
                        } else {
                            hi = mid;
                        }
                    }
                    cuts.push(Fixed::from_raw((lo.raw() + hi.raw()) / 2));
                }
            }
            touched.push((id, cuts));
        }
        // Coupe : chaque route garde ses morceaux extérieurs ; leurs bouts
        // sur le cercle sont les branches.
        let mut arms: Vec<NodeId> = Vec::new();
        for (id, cuts) in touched {
            // Coupes de la fin vers le début : le morceau de gauche garde
            // son paramétrage, ramené à `t / t_coupe`.
            let mut pieces: Vec<SegmentId> = Vec::new();
            let mut current = id;
            let mut scale = Fixed::ONE;
            for t in cuts.iter().rev() {
                let local = t.div(scale);
                let length = self.segment(current).map_or(Fixed::ZERO, |s| s.length_m);
                let node = if local.mul(length) < Fixed::ONE || (Fixed::ONE - local).mul(length) < Fixed::ONE {
                    // Coupe au ras d'un bout : ce bout est la branche.
                    let s = self.segment(current).copied().ok_or(RoadError::UnknownSegment(current))?;
                    if local < Fixed::from_ratio(1, 2) { s.a } else { s.b }
                } else {
                    let s = self.segment(current).copied().ok_or(RoadError::UnknownSegment(current))?;
                    let node = self.split_segment(current, local)?;
                    let right = self.find_segment(node, s.b).ok_or(RoadError::UnknownSegment(current))?;
                    pieces.push(right);
                    current = self.find_segment(s.a, node).ok_or(RoadError::UnknownSegment(current))?;
                    scale = *t;
                    node
                };
                if !arms.contains(&node) {
                    arms.push(node);
                }
            }
            pieces.push(current);
            for piece in pieces {
                let Some(p) = self.segment(piece).copied() else { continue };
                if inside(p.curve.eval(Fixed::from_ratio(1, 2))) {
                    self.disconnect(piece)?;
                }
            }
        }
        // Une branche qui n'a plus de route (morceau extérieur trop court)
        // ne compte pas.
        arms.retain(|n| self.segments().any(|(_, s)| s.a == *n || s.b == *n));
        // Directions unitaires depuis le centre.
        let unit = |p: Point| {
            let (dx, dy) = (p.x - center.x, p.y - center.y);
            let l = p.distance(center);
            if l.is_zero() { (Fixed::ONE, Fixed::ZERO) } else { (dx.div(l), dy.div(l)) }
        };
        let positions: Vec<Point> = arms.iter().filter_map(|n| self.node(*n).map(|n| n.pos)).collect();
        for (i, p) in positions.iter().enumerate() {
            if positions[i + 1..].iter().any(|q| q.distance(*p) < gap) {
                return Err(RoadError::RoundaboutBlocked);
            }
        }
        let half_sqrt2 = Fixed::from_raw(46_341);
        let fillers: [(Fixed, Fixed); 8] = [
            (Fixed::ONE, Fixed::ZERO),
            (half_sqrt2, -half_sqrt2),
            (Fixed::ZERO, -Fixed::ONE),
            (-half_sqrt2, -half_sqrt2),
            (-Fixed::ONE, Fixed::ZERO),
            (-half_sqrt2, half_sqrt2),
            (Fixed::ZERO, Fixed::ONE),
            (half_sqrt2, half_sqrt2),
        ];
        // cos 25° : un remplissage plus proche d'une branche est inutile.
        let close = Fixed::from_raw(59_396);
        let mut ring: Vec<NodeId> = arms.clone();
        for (ux, uy) in fillers {
            let crowded = positions.iter().any(|p| {
                let (vx, vy) = unit(*p);
                ux.mul(vx) + uy.mul(vy) > close
            });
            if !crowded {
                ring.push(self.add_node(Point::new(center.x + ux.mul(radius_m), center.y + uy.mul(radius_m))));
            }
        }
        // Sens de circulation : angle décroissant (anti-horaire vu du ciel).
        // L'est (angle 0) compté comme un tour complet : l'anneau commence
        // à l'est, comme avant les règles 42.
        let angle_of = |n: &NodeId| {
            let a = self.node(*n).map_or(Fixed::ZERO, |n| pseudo_angle(unit(n.pos)));
            if a.is_zero() { Fixed::from_int(4) } else { a }
        };
        ring.sort_by_key(|n| (core::cmp::Reverse(angle_of(n).raw()), n.raw()));
        // Arcs.
        let four_thirds = Fixed::from_ratio(4, 3);
        let half = Fixed::from_ratio(1, 2);
        let mut segments = Vec::with_capacity(ring.len());
        for i in 0..ring.len() {
            let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
            let (pa, pb) = (self.nodes[a.index()].pos, self.nodes[b.index()].pos);
            let (ua, ub) = (unit(pa), unit(pb));
            let cos = (ua.0.mul(ub.0) + ua.1.mul(ub.1)).clamp(-Fixed::ONE, Fixed::ONE);
            let cos_half = ((Fixed::ONE + cos).mul(half)).sqrt();
            let sin_half = ((Fixed::ONE - cos).mul(half)).sqrt();
            let handle = four_thirds.mul(sin_half.div(Fixed::ONE + cos_half)).mul(radius_m);
            let tangent = |u: (Fixed, Fixed)| Point::new(u.1.mul(handle), (-u.0).mul(handle));
            let curve = BezierCubic::from_handles(pa, tangent(ua), pb, tangent(ub));
            segments.push(self.connect_curve(a, b, spec, curve)?);
        }
        self.roundabouts.push(Roundabout { center, radius_m, nodes: ring, spec, island });
        Ok(segments)
    }

    /// Le segment fait-il partie d'un anneau de rond-point ?
    #[must_use]
    pub fn is_ring_segment(&self, id: SegmentId) -> bool {
        self.segment(id).is_some_and(|s| self.roundabouts.iter().any(|r| r.nodes.contains(&s.a) && r.nodes.contains(&s.b)))
    }

    /// Coupe un segment au paramètre `t` : un nœud au point de coupe, deux
    /// segments de même type et de même chantier qui retracent la courbe.
    ///
    /// # Errors
    /// Segment inconnu, anneau de rond-point (sa géométrie est imposée),
    /// coupe trop près d'un bout.
    pub fn split_segment(&mut self, id: SegmentId, t: Fixed) -> Result<NodeId, RoadError> {
        let seg = *self.segment(id).ok_or(RoadError::UnknownSegment(id))?;
        if self.is_ring_segment(id) {
            return Err(RoadError::UnknownSegment(id));
        }
        let (left, right) = seg.curve.split(t);
        if left.is_degenerate() || right.is_degenerate() {
            return Err(RoadError::DegenerateLength);
        }
        let elevation = self.elevation_at(id, t);
        self.disconnect(id)?;
        let node = self.add_node(left.p1);
        self.nodes[node.index()].elevation = elevation;
        for (a, b, curve) in [(seg.a, node, left), (node, seg.b, right)] {
            let piece = self.connect_curve(a, b, seg.spec, curve)?;
            self.set_opens_at(piece, seg.opens_at);
            self.set_tram(piece, seg.tram);
        }
        Ok(node)
    }

    /// Fixe la hauteur voulue d'un nœud (bornée à [`MAX_ELEVATION_M`]).
    pub fn set_node_elevation(&mut self, node: NodeId, elevation: Fixed) {
        let max = Fixed::from_int(MAX_ELEVATION_M);
        if let Some(n) = self.nodes.get_mut(node.index()) {
            n.elevation = elevation.clamp(-max, max);
            self.adjacency_stale = true;
        }
    }

    /// Hauteur voulue le long d'un segment, au paramètre `t` (interpolée
    /// entre ses deux nœuds).
    #[must_use]
    pub fn elevation_at(&self, id: SegmentId, t: Fixed) -> Fixed {
        let Some(seg) = self.segment(id) else { return Fixed::ZERO };
        let at = |n: NodeId| self.node(n).map_or(Fixed::ZERO, |n| n.elevation);
        let (a, b) = (at(seg.a), at(seg.b));
        a + (b - a).mul(t.clamp(Fixed::ZERO, Fixed::ONE))
    }

    /// La route est-elle au niveau du sol à ses deux bouts (à
    /// [`AT_GRADE_M`] près) ?
    #[must_use]
    pub fn at_grade(&self, seg: &RoadSegment) -> bool {
        let limit = Fixed::from_int(AT_GRADE_M);
        [seg.a, seg.b].iter().all(|n| self.node(*n).is_none_or(|n| n.elevation.abs() < limit))
    }

    /// La route est-elle en tunnel d'un bout à l'autre ?
    #[must_use]
    pub fn underground(&self, seg: &RoadSegment) -> bool {
        let depth = Fixed::from_int(-TUNNEL_DEPTH_M);
        [seg.a, seg.b].iter().all(|n| self.node(*n).is_some_and(|n| n.elevation <= depth))
    }

    /// La route dessert-elle ses riverains ? Pas une voie rapide, pas un
    /// viaduc ni un tunnel.
    #[must_use]
    pub fn serves_lots(&self, seg: &RoadSegment) -> bool {
        seg.spec.class.serves_lots() && self.at_grade(seg)
    }

    /// Point de route le plus proche de `p` à moins de `max` mètres, hors
    /// anneaux de rond-point : `(segment, paramètre, distance)`.
    #[must_use]
    pub fn nearest_on_road(&self, p: Point, max: Fixed) -> Option<(SegmentId, Fixed, Fixed)> {
        self.nearest_on_road_where(p, max, |_| true)
    }

    /// Comme [`Self::nearest_on_road`], parmi les routes retenues par `keep`.
    #[must_use]
    pub fn nearest_on_road_where(&self, p: Point, max: Fixed, keep: impl Fn(&RoadSegment) -> bool) -> Option<(SegmentId, Fixed, Fixed)> {
        let mut best: Option<(SegmentId, Fixed, Fixed)> = None;
        let mut samples = Vec::new();
        for (id, seg) in self.segments() {
            if self.is_ring_segment(id) || !keep(seg) {
                continue;
            }
            // Rejet rapide : la courbe reste dans la boîte de ses points de
            // contrôle ; trop loin d'elle (marge pour les arrondis), aucun de
            // ses points ne peut être retenu.
            let (x0, y0, x1, y1) = seg.curve.control_bounds();
            let gap = (x0 - p.x).max(p.x - x1).max(y0 - p.y).max(p.y - y1);
            if gap > max + Fixed::from_ratio(1, 16) {
                continue;
            }
            let steps = seg.curve.suggested_steps();
            seg.curve.sample_into(steps, &mut samples);
            for (k, w) in samples.windows(2).enumerate() {
                let (along, q) = project(p, w[0], w[1]);
                let d = q.distance(p);
                if d <= max && best.is_none_or(|(_, _, bd)| d < bd) {
                    let t = Fixed::from_raw((i64::from(k as u32) * crate::fixed::ONE_RAW + along.raw()) / i64::from(steps.max(1)));
                    best = Some((id, t, d));
                }
            }
        }
        best
    }

    /// Croisements de `curve` avec les routes existantes (hors anneaux et
    /// hors segments touchant `ignore`) : `(segment, paramètre sur le
    /// segment, paramètre sur la courbe)`, dans l'ordre des segments.
    #[must_use]
    pub fn crossings(&self, curve: BezierCubic, ignore: &[NodeId]) -> Vec<(SegmentId, Fixed, Fixed)> {
        let steps_new = curve.suggested_steps().max(1);
        let mut new_pts = Vec::new();
        curve.sample_into(steps_new, &mut new_pts);
        // Rejet rapide : seules les cordes dont le rectangle touche celui de la
        // route (avec une marge pour les arrondis) peuvent la croiser.
        let margin = Fixed::ONE;
        let boxes: Vec<_> = new_pts.windows(2).map(|v| (v[0].x.min(v[1].x), v[0].y.min(v[1].y), v[0].x.max(v[1].x), v[0].y.max(v[1].y))).collect();
        let mut close = Vec::new();
        let mut out = Vec::new();
        let mut samples = Vec::new();
        for (id, seg) in self.segments() {
            if ignore.contains(&seg.a) || ignore.contains(&seg.b) || self.is_ring_segment(id) {
                continue;
            }
            let (x0, y0, x1, y1) = seg.curve.control_bounds();
            let (x0, y0, x1, y1) = (x0 - margin, y0 - margin, x1 + margin, y1 + margin);
            close.clear();
            close.extend((0..boxes.len()).filter(|j| {
                let b = boxes[*j];
                b.0 <= x1 && b.2 >= x0 && b.1 <= y1 && b.3 >= y0
            }));
            if close.is_empty() {
                continue;
            }
            let steps = seg.curve.suggested_steps().max(1);
            seg.curve.sample_into(steps, &mut samples);
            'chords: for (k, w) in samples.windows(2).enumerate() {
                for &j in &close {
                    let v = &new_pts[j..=j + 1];
                    if let Some((ts, tn)) = chord_intersection(w[0], w[1], v[0], v[1]) {
                        let t_seg = Fixed::from_raw((i64::from(k as u32) * crate::fixed::ONE_RAW + ts.raw()) / i64::from(steps));
                        let t_new = Fixed::from_raw((i64::from(j as u32) * crate::fixed::ONE_RAW + tn.raw()) / i64::from(steps_new));
                        out.push((id, t_seg, t_new));
                        break 'chords;
                    }
                }
            }
        }
        out
    }

    /// Segment à géométrie imposée (indépendante des poignées de nœuds).
    ///
    /// # Errors
    /// Comme [`RoadNetwork::connect`].
    pub fn connect_curve(&mut self, a: NodeId, b: NodeId, spec: RoadSpec, curve: BezierCubic) -> Result<SegmentId, RoadError> {
        let id = self.connect(a, b, spec)?;
        if let Some(Some(seg)) = self.segments.get_mut(id.index()) {
            seg.curve = curve;
            seg.length_m = curve.length();
            seg.fixed_curve = true;
        }
        Ok(id)
    }

    pub fn nodes(&self) -> impl Iterator<Item = (NodeId, &RoadNode)> + '_ {
        self.nodes.iter().enumerate().map(|(i, n)| (NodeId::new(i as u32), n))
    }

    pub fn add_node(&mut self, pos: Point) -> NodeId {
        let id = NodeId::new(self.nodes.len() as u32);
        self.nodes.push(RoadNode { pos, handle: Point::default(), elevation: Fixed::ZERO });
        self.adjacency_stale = true;
        id
    }

    /// Déplace la poignée d'un nœud et recalcule la géométrie **des seuls**
    /// segments incidents.
    ///
    /// Coût `O(segments)` (balayage des segments pour trouver les incidents) :
    /// acceptable car appelé par l'outil de construction au relâchement de la
    /// souris, jamais dans une boucle de tick. Un index nœud → segments
    /// remplacera ce balayage quand l'édition deviendra continue.
    ///
    /// # Errors
    /// Nœud inconnu.
    pub fn set_node_handle(&mut self, node: NodeId, handle: Point) -> Result<(), RoadError> {
        let Some(slot) = self.nodes.get_mut(node.index()) else {
            return Err(RoadError::UnknownNode(node));
        };
        slot.handle = handle;
        self.refresh_geometry_at(node);
        Ok(())
    }

    /// Recalcule courbe + longueur de tous les segments touchant `node`.
    fn refresh_geometry_at(&mut self, node: NodeId) {
        for index in 0..self.segments.len() {
            let Some(seg) = self.segments[index].as_ref() else {
                continue;
            };
            if (seg.a != node && seg.b != node) || seg.fixed_curve {
                continue;
            }
            let (a, b) = (seg.a, seg.b);
            let Some(curve) = self.curve_between(a, b) else {
                continue;
            };
            if let Some(slot) = self.segments[index].as_mut() {
                slot.curve = curve;
                slot.length_m = curve.length();
            }
        }
    }

    /// Courbe orientée `a → b` construite depuis les poignées des deux nœuds.
    #[must_use]
    pub fn curve_between(&self, a: NodeId, b: NodeId) -> Option<BezierCubic> {
        let na = self.node(a)?;
        let nb = self.node(b)?;
        Some(BezierCubic::from_handles(na.pos, na.handle, nb.pos, nb.handle))
    }

    /// Polyligne pour le mesh et les agents : `steps + 1` points.
    #[must_use]
    pub fn segment_polyline(&self, id: SegmentId, steps: u32) -> Option<Vec<Point>> {
        let seg = self.segment(id)?;
        let mut points = Vec::new();
        seg.curve.sample_into(steps, &mut points);
        Some(points)
    }

    /// Crée un segment. Sens : `forward_lanes` = `a -> b`.
    ///
    /// # Errors
    /// Nœud inconnu, boucle, doublon, spec invalide, longueur nulle.
    pub fn connect(&mut self, a: NodeId, b: NodeId, spec: RoadSpec) -> Result<SegmentId, RoadError> {
        spec.validate()?;
        if a == b {
            return Err(RoadError::SelfLoop);
        }
        let curve = self.curve_between(a, b).ok_or(RoadError::UnknownNode(a))?;
        if self.pair_index.contains_key(&pair_key(a, b)) {
            return Err(RoadError::DuplicateSegment);
        }
        if curve.is_degenerate() {
            // < 1 cm : artefact d'outil de construction, jamais une route.
            return Err(RoadError::DegenerateLength);
        }
        let length_m = curve.length();
        let id = SegmentId::new(self.segments.len() as u32);
        self.segments.push(Some(RoadSegment { a, b, spec, curve, length_m, opens_at: Tick::ZERO, fixed_curve: false, tram: false }));
        self.live_segments += 1;
        self.pair_index.insert(pair_key(a, b), id);
        self.adjacency_stale = true;
        Ok(id)
    }

    /// Supprime un segment (tombstone : l'id reste réservé).
    ///
    /// # Errors
    /// Segment inconnu ou déjà supprimé.
    pub fn disconnect(&mut self, id: SegmentId) -> Result<(), RoadError> {
        let Some(slot) = self.segments.get_mut(id.index()) else {
            return Err(RoadError::UnknownSegment(id));
        };
        let Some(seg) = slot.take() else {
            return Err(RoadError::UnknownSegment(id));
        };
        self.pair_index.remove(&pair_key(seg.a, seg.b));
        self.live_segments -= 1;
        self.adjacency_stale = true;
        Ok(())
    }

    /// Vrai si un segment relie directement ces deux nœuds (peu importe le sens).
    #[must_use]
    pub fn find_segment(&self, a: NodeId, b: NodeId) -> Option<SegmentId> {
        self.pair_index.get(&pair_key(a, b)).copied()
    }

    #[must_use]
    pub fn topology_is_stale(&self) -> bool {
        self.adjacency_stale
    }

    /// Reconstruit l'adjacence seulement si nécessaire.
    pub fn ensure_topology(&mut self) {
        if self.adjacency_stale {
            self.rebuild_adjacency();
        }
    }

    /// Reconstruit l'adjacence CSR. Coût `O(E log E)` (tri par nœud source).
    ///
    /// On trie plutôt que de compter : le tri rend le résultat indépendant de
    /// l'ordre d'insertion, donc stable après sérialisation/désérialisation.
    pub fn rebuild_adjacency(&mut self) {
        let node_count = self.nodes.len();
        let mut raw: Vec<(u32, SegmentId, EdgeRef)> = Vec::with_capacity(self.live_segments as usize * 2);
        for (i, slot) in self.segments.iter().enumerate() {
            let Some(seg) = slot else { continue };
            let sid = SegmentId::new(i as u32);
            if seg.spec.forward_lanes > 0 {
                raw.push((seg.a.raw(), sid, EdgeRef { segment: sid, from: seg.a, to: seg.b }));
            }
            if seg.spec.backward_lanes > 0 {
                raw.push((seg.b.raw(), sid, EdgeRef { segment: sid, from: seg.b, to: seg.a }));
            }
        }
        raw.sort_unstable_by_key(|(from, sid, _)| (*from, sid.raw()));
        self.offsets.clear();
        self.offsets.resize(node_count + 1, 0);
        for (from, _, _) in &raw {
            self.offsets[*from as usize + 1] += 1;
        }
        for i in 1..=node_count {
            self.offsets[i] += self.offsets[i - 1];
        }
        self.edges = raw.into_iter().map(|(_, _, e)| e).collect();
        self.adjacency_stale = false;
    }

    /// Voisinage sortant d'un nœud (slice contiguë, zéro allocation).
    ///
    /// # Invariants
    /// Renvoie un slice vide si l'adjacence est périmée : appeler
    /// [`RoadNetwork::ensure_topology`] avant (le `World` le fait une fois par
    /// tick, pas par requête).
    #[must_use]
    pub fn neighbors(&self, node: NodeId) -> &[EdgeRef] {
        debug_assert!(!self.adjacency_stale, "adjacence routiere perimee");
        if self.adjacency_stale {
            return &[];
        }
        let i = node.index();
        if i + 1 >= self.offsets.len() {
            return &[];
        }
        let start = self.offsets[i] as usize;
        let end = self.offsets[i + 1] as usize;
        &self.edges[start..end]
    }

    /// Rasterise le réseau sur la grille : une tuile est « desservie » si elle
    /// est à moins de `radius_tiles` (distance euclidienne) de la **courbe**
    /// d'un segment.
    ///
    /// La courbe est échantillonnée (pas ~2 m) puis parcourue tuile par tuile
    /// (DDA) : la desserte suit donc réellement la route, ce qui compte dès
    /// qu'une avenue courbe borde une parcelle. Coût
    /// `O(échantillons × longueur_du_parcours × (2r+1)²)` ; à remplacer par un
    /// index spatial quand le réseau dépassera quelques milliers de segments.
    #[must_use]
    pub fn rasterize_access(&self, width: u32, height: u32, radius_tiles: i32, tile_size_m: i32, now: Tick) -> Vec<bool> {
        let mut access = vec![false; (width as usize) * (height as usize)];
        if radius_tiles < 0 || tile_size_m <= 0 {
            return access;
        }
        let radius = radius_tiles;
        let radius_sq = radius * radius;
        let mut scratch: Vec<Point> = Vec::new();

        // Chantiers et voies rapides ne desservent pas les parcelles.
        for (_, seg) in self.segments().filter(|(_, s)| s.is_open(now) && self.serves_lots(s)) {
            seg.curve.sample_into(seg.curve.suggested_steps(), &mut scratch);
            let mut prev = scratch.first().map(|p| to_tile(*p, tile_size_m));
            for point in &scratch {
                let current = to_tile(*point, tile_size_m);
                let start = prev.unwrap_or(current);
                walk_tiles(start, current, |x, y| {
                    for oy in -radius..=radius {
                        for ox in -radius..=radius {
                            if ox * ox + oy * oy > radius_sq {
                                continue;
                            }
                            let tx = x + ox;
                            let ty = y + oy;
                            if tx < 0 || ty < 0 || tx >= width as i32 || ty >= height as i32 {
                                continue;
                            }
                            access[ty as usize * width as usize + tx as usize] = true;
                        }
                    }
                });
                prev = Some(current);
            }
        }
        access
    }
}

fn pair_key(a: NodeId, b: NodeId) -> (u32, u32) {
    if a.raw() <= b.raw() { (a.raw(), b.raw()) } else { (b.raw(), a.raw()) }
}

/// Parcourt les tuiles entre deux points entiers (Bresenham) et appelle
/// `visit` sur chacune, extrémités comprises.
fn walk_tiles((x0, y0): (i32, i32), (x1, y1): (i32, i32), mut visit: impl FnMut(i32, i32)) {
    let dx = (x1 - x0).abs();
    let dy = -(y1 - y0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let sy = if y0 < y1 { 1 } else { -1 };
    let (mut x, mut y) = (x0, y0);
    let mut err = dx + dy;
    loop {
        visit(x, y);
        if x == x1 && y == y1 {
            break;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x += sx;
        }
        if e2 <= dx {
            err += dx;
            y += sy;
        }
    }
}

/// Projection mètres -> coordonnée de tuile (plancher, correct en négatif).
fn to_tile(p: Point, tile_size_m: i32) -> (i32, i32) {
    let tsm = (tile_size_m as i64) << 16;
    ((p.x.raw() / tsm) as i32, (p.y.raw() / tsm) as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn net() -> (RoadNetwork, NodeId, NodeId, NodeId) {
        let mut n = RoadNetwork::new();
        let a = n.add_node(Point::new(Fixed::from_int(0), Fixed::from_int(0)));
        let b = n.add_node(Point::new(Fixed::from_int(10), Fixed::from_int(0)));
        let c = n.add_node(Point::new(Fixed::from_int(10), Fixed::from_int(10)));
        n.connect(a, b, RoadSpec::TWO_WAY).unwrap();
        n.connect(b, c, RoadSpec::TWO_WAY).unwrap();
        (n, a, b, c)
    }

    #[test]
    fn a_split_keeps_the_tram_tracks() {
        let mut n = RoadNetwork::default();
        let a = n.add_node(Point::new(Fixed::ZERO, Fixed::ZERO));
        let b = n.add_node(Point::new(Fixed::from_int(100), Fixed::ZERO));
        let seg = n.connect(a, b, RoadSpec::TWO_WAY).unwrap();
        assert!(!n.segment(seg).unwrap().tram);
        n.set_tram(seg, true);
        assert!((n.tram_track_m() - Fixed::from_int(100)).abs() < Fixed::from_ratio(1, 100));
        n.split_segment(seg, Fixed::from_ratio(1, 2)).unwrap();
        assert_eq!(n.segments().filter(|(_, s)| s.tram).count(), 2);
        assert!((n.tram_track_m() - Fixed::from_int(100)).abs() < Fixed::from_ratio(1, 100));
    }

    #[test]
    fn length_is_euclidean() {
        let (n, a, b, _) = net();
        let seg = n.find_segment(a, b).unwrap();
        assert_eq!(n.segment(seg).unwrap().length_m, Fixed::from_int(10));
    }

    #[test]
    fn duplicate_and_self_loop_are_rejected() {
        let (mut n, a, b, _) = net();
        assert_eq!(n.connect(a, b, RoadSpec::TWO_WAY).unwrap_err(), RoadError::DuplicateSegment);
        assert_eq!(n.connect(b, a, RoadSpec::TWO_WAY).unwrap_err(), RoadError::DuplicateSegment);
        assert_eq!(n.connect(a, a, RoadSpec::TWO_WAY).unwrap_err(), RoadError::SelfLoop);
    }

    #[test]
    fn csr_adjacency_is_bidirectional_for_two_way() {
        let (mut n, a, b, c) = net();
        n.ensure_topology();
        assert_eq!(n.neighbors(a).len(), 1);
        assert_eq!(n.neighbors(a)[0].to, b);
        assert_eq!(n.neighbors(b).len(), 2);
        assert_eq!(n.neighbors(c).len(), 1);
        assert_eq!(n.neighbors(c)[0].to, b);
    }

    #[test]
    fn one_way_has_single_direction() {
        let mut n = RoadNetwork::new();
        let a = n.add_node(Point::new(Fixed::ZERO, Fixed::ZERO));
        let b = n.add_node(Point::new(Fixed::from_int(5), Fixed::ZERO));
        n.connect(a, b, RoadSpec::ONE_WAY).unwrap();
        n.ensure_topology();
        assert_eq!(n.neighbors(a).len(), 1);
        assert!(n.neighbors(b).is_empty());
    }

    #[test]
    fn disconnect_keeps_topology_consistent() {
        let (mut n, a, b, _) = net();
        let seg = n.find_segment(a, b).unwrap();
        n.disconnect(seg).unwrap();
        n.ensure_topology();
        assert_eq!(n.live_segments(), 1);
        assert!(n.neighbors(a).is_empty());
        assert_eq!(n.neighbors(b).len(), 1);
        assert_eq!(n.disconnect(seg).unwrap_err(), RoadError::UnknownSegment(seg));
    }

    #[test]
    fn junction_handles_give_g1_continuity() {
        let mut n = RoadNetwork::new();
        let a = n.add_node(Point::new(Fixed::ZERO, Fixed::ZERO));
        let b = n.add_node(Point::new(Fixed::from_int(100), Fixed::ZERO));
        let c = n.add_node(Point::new(Fixed::from_int(200), Fixed::from_int(100)));
        n.set_node_handle(b, Point::new(Fixed::from_int(30), Fixed::from_int(30))).unwrap();

        let s1 = n.connect(a, b, RoadSpec::TWO_WAY).unwrap();
        let s2 = n.connect(b, c, RoadSpec::TWO_WAY).unwrap();

        let incoming = n.segment(s1).unwrap().curve.derivative(Fixed::ONE);
        let outgoing = n.segment(s2).unwrap().curve.derivative(Fixed::ZERO);
        assert_eq!(incoming, outgoing, "la tangente partagée doit être identique de part et d'autre du nœud");
        assert!(!incoming.x.is_zero() && !incoming.y.is_zero());
    }

    #[test]
    fn handles_curve_the_segment_and_update_its_length() {
        let mut n = RoadNetwork::new();
        let a = n.add_node(Point::new(Fixed::from_int(4), Fixed::from_int(4)));
        let b = n.add_node(Point::new(Fixed::from_int(76), Fixed::from_int(4)));
        let straight_id = n.connect(a, b, RoadSpec::TWO_WAY).unwrap();
        let straight_len = n.segment(straight_id).unwrap().length_m;
        // Longueur d'arc = somme de cordes : 72 m à ~1 mm près (erreur O(1/n²)).
        let tolerance = Fixed::from_raw(1 << 10); // 1/64 m
        assert!((straight_len - Fixed::from_int(72)).abs() < tolerance, "longueur droite: {straight_len}");

        n.set_node_handle(a, Point::new(Fixed::from_int(20), Fixed::from_int(60))).unwrap();
        n.set_node_handle(b, Point::new(Fixed::from_int(-20), Fixed::from_int(-60))).unwrap();

        let curved = n.segment(straight_id).unwrap();
        assert!(!curved.curve.is_straight());
        assert!(curved.length_m > straight_len, "une courbe est plus longue que sa corde: {} vs {}", curved.length_m, straight_len);
        // La corde reste la distance entre les nœuds : la géométrie ne les déplace pas.
        assert!((curved.curve.p0.distance(curved.curve.p1) - Fixed::from_int(72)).abs() < tolerance);
    }

    #[test]
    fn rasterization_follows_the_curve_not_the_chord() {
        let mut n = RoadNetwork::new();
        let a = n.add_node(Point::new(Fixed::from_int(4), Fixed::from_int(4)));
        let b = n.add_node(Point::new(Fixed::from_int(76), Fixed::from_int(4)));
        n.connect(a, b, RoadSpec::TWO_WAY).unwrap();
        let straight = n.rasterize_access(16, 16, 0, 8, Tick::ZERO);

        // Poignées qui font bomber la route vers +y (nord).
        n.set_node_handle(a, Point::new(Fixed::from_int(20), Fixed::from_int(60))).unwrap();
        n.set_node_handle(b, Point::new(Fixed::from_int(-20), Fixed::from_int(-60))).unwrap();
        let curved = n.rasterize_access(16, 16, 0, 8, Tick::ZERO);

        let mid = n.curve_between(a, b).unwrap().eval(Fixed::HALF);
        assert!(mid.y > Fixed::from_int(20), "la route doit bomber: {mid:?}");
        let (mx, my) = ((mid.x.raw() / (8 << 16)) as usize, (mid.y.raw() / (8 << 16)) as usize);
        let bulge_tile = my * 16 + mx;
        assert!(!straight[bulge_tile], "la corde ne passe pas par le bombement");
        assert!(curved[bulge_tile], "la courbe, si");
    }

    #[test]
    fn polyline_is_ready_for_the_mesh() {
        let (n, a, b, _) = net();
        let id = n.find_segment(a, b).unwrap();
        let points = n.segment_polyline(id, 8).unwrap();
        assert_eq!(points.len(), 9);
        assert_eq!(points[0], n.node(a).unwrap().pos);
        assert_eq!(points[8], n.node(b).unwrap().pos);
    }

    #[test]
    fn unknown_node_handle_is_rejected() {
        let mut n = RoadNetwork::new();
        let id = n.add_node(Point::new(Fixed::ZERO, Fixed::ZERO));
        assert_eq!(n.set_node_handle(NodeId::new(99), Point::default()).unwrap_err(), RoadError::UnknownNode(NodeId::new(99)));
        assert!(n.set_node_handle(id, Point::default()).is_ok());
    }

    #[test]
    fn rasterization_marks_tiles_near_segment() {
        let mut n = RoadNetwork::new();
        let a = n.add_node(Point::new(Fixed::from_int(0), Fixed::from_int(40)));
        let b = n.add_node(Point::new(Fixed::from_int(80), Fixed::from_int(40)));
        n.connect(a, b, RoadSpec::TWO_WAY).unwrap();
        let access = n.rasterize_access(16, 16, 1, 8, Tick::ZERO);
        // Segment sur y=40m = tuile 5, de x=0..10.
        assert!(access[5 * 16 + 5]);
        assert!(access[6 * 16 + 5], "rayon 1 tuile vers le bas");
        assert!(!access[10 * 16 + 5], "hors rayon");
        assert!(!access[0]);
    }
}

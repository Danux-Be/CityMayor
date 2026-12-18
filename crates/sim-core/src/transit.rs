//! Transports en commun, lot T1 : arrêts de bus, lignes, flotte et
//! fréquences (étude : `docs/CS2_TRANSPORTS.md`).
//!
//! - **Arrêts** : posés au bord d'une rue (pas d'autoroute, pas d'anneau de
//!   rond-point), du côté visé ; un bus qui roule dans le sens de ce côté s'y
//!   arrête (circulation à droite). L'arrêt garde son point et son sens de
//!   marche : quand le réseau change (route coupée par un carrefour,
//!   démolie), il se replace sur la route qui passe là, ou reste orphelin.
//! - **Lignes** : une boucle d'arrêts, parcourue dans l'ordre, puis retour au
//!   premier. Le tracé est le plus court chemin entre deux arrêts sur le
//!   graphe orienté des tronçons (sens uniques respectés, pas de demi-tour).
//!   Réglages : bus demandés, prix du billet, couleur, bus articulés.
//! - **Flotte** : chaque dépôt de bus en loge [`DEPOT_BUSES`] ; les lignes
//!   prennent leurs bus dans l'ordre de création. Sans dépôt, rien ne roule.
//! - **Fréquence** : un tour de ligne dure le temps de route des bus (moins
//!   vite que les voitures) plus l'arrêt à chaque station ; l'intervalle est
//!   ce tour divisé par les bus en service.
//! - **Voyageurs** : le choix du mode se fait dans [`crate::traffic`] avec
//!   [`Transit::best_ride`] (marche jusqu'à l'arrêt, attente, trajet, marche
//!   finale, prix ramené en temps) ; une ligne pleine renvoie les suivants
//!   vers la voiture.
//!
//! Tout est recalculé quand les arrêts, les lignes, les dépôts ou le réseau
//! changent ; en entiers, dans l'ordre des identifiants.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::fixed::{FRAC_BITS, Fixed};
use crate::ids::SegmentId;
use crate::road::{Point, RoadClass, RoadNetwork};
use crate::service::{Service, ServiceKind};
use crate::time::Tick;

/// Rails de tram : pose (centimes par mètre : 400 $ les 100 m), entretien
/// mensuel (centimes par km).
pub const TRACK_CENTS_PER_M: i64 = 400;
pub const TRACK_UPKEEP_CENTS_PER_KM: i64 = 30_000;
/// Arrêt de tram : prix (800 $), entretien mensuel (20 $).
pub const TRAM_STOP_COST_CENTS: i64 = 80_000;
pub const TRAM_STOP_UPKEEP_CENTS: i64 = 2_000;
/// Rames logées par un dépôt de tram.
pub const TRAMS_PER_DEPOT: u32 = 10;
/// Places d'une rame (trois caisses).
pub const TRAM_SEATS: u32 = 200;
/// Entretien mensuel : un dépôt de tram (4 000 $), une rame en service
/// (900 $).
pub const TRAM_DEPOT_UPKEEP_CENTS: i64 = 400_000;
pub const TRAM_UPKEEP_CENTS: i64 = 90_000;
/// Vitesse d'un tram au plus (km/h) et pénalité de carrefour (ms) : il a
/// la priorité aux feux.
const TRAM_KPH: u64 = 60;
const TRAM_JUNCTION_MS: u64 = 3_000;

/// Station de taxis : prix (300 $), entretien mensuel (10 $).
pub const STAND_COST_CENTS: i64 = 30_000;
pub const STAND_UPKEEP_CENTS: i64 = 1_000;
/// Taxis logés par un dépôt de taxis.
pub const TAXIS_PER_DEPOT: u32 = 25;
/// Entretien mensuel : un dépôt de taxis (1 500 $), un taxi en service (300 $).
pub const TAXI_DEPOT_UPKEEP_CENTS: i64 = 150_000;
pub const TAXI_UPKEEP_CENTS: i64 = 30_000;
/// Course : prise en charge, prix au km par défaut, au plus, pas de réglage
/// (centimes).
pub const TAXI_BASE_CENTS: u32 = 300;
pub const DEFAULT_TAXI_KM_CENTS: u16 = 150;
pub const MAX_TAXI_KM_CENTS: u16 = 600;
pub const TAXI_KM_STEP_CENTS: u16 = 25;
/// Marche jusqu'à une station de taxis (m au plus).
pub const STAND_WALK_M: i64 = 400;
/// Attente à une station, et d'un taxi appelé à la centrale (ms).
const STAND_WAIT_MS: u64 = 60_000;
const DISPATCH_WAIT_MS: u64 = 240_000;
/// La centrale envoie des taxis jusqu'à cette distance d'un dépôt (m).
pub const DISPATCH_REACH_M: i64 = 3_000;
/// Le prix d'une course ramené en temps (ms par centime) : moins lourd que
/// pour le bus, on prend le taxi pour son confort.
const TAXI_FARE_MS_PER_CENT: u64 = 300;
/// Un taxi revient à vide et cherche son client : le temps d'une course
/// compte double, plus ceci (ms).
pub const TAXI_PICKUP_MS: u64 = 120_000;

/// Prix d'un arrêt (centimes : 500 $).
pub const STOP_COST_CENTS: i64 = 50_000;
/// Entretien mensuel d'un arrêt (centimes).
pub const STOP_UPKEEP_CENTS: i64 = 1_500;
/// Entretien mensuel d'un dépôt (centimes).
pub const DEPOT_UPKEEP_CENTS: i64 = 250_000;
/// Entretien mensuel d'un bus en service (centimes) ; un bus articulé coûte
/// [`ARTICULATED_UPKEEP_PERCENT`] % de plus.
pub const BUS_UPKEEP_CENTS: i64 = 40_000;
pub const ARTICULATED_UPKEEP_PERCENT: i64 = 40;
/// Bus logés par un dépôt.
pub const DEPOT_BUSES: u32 = 20;
/// Places d'un bus, d'un bus articulé.
pub const BUS_SEATS: u32 = 70;
pub const ARTICULATED_SEATS: u32 = 110;
/// Bus demandés au plus par ligne, et à la création.
pub const MAX_LINE_BUSES: u8 = 30;
pub const DEFAULT_LINE_BUSES: u8 = 3;
/// Arrêts au plus par ligne.
pub const MAX_LINE_STOPS: usize = 40;
/// Prix du billet : par défaut, au plus, pas de réglage (centimes).
pub const DEFAULT_FARE_CENTS: u16 = 200;
pub const MAX_FARE_CENTS: u16 = 1_000;
pub const FARE_STEP_CENTS: u16 = 50;
/// Portée du clic autour d'une rue (m).
pub const STOP_REACH_M: i32 = 24;
/// Écart minimal entre deux arrêts du même côté d'une rue (m).
pub const STOP_SPACING_M: i32 = 40;
/// Distance minimale entre un arrêt et le bout de son tronçon (m) : le bus
/// s'arrête hors du carrefour.
pub const STOP_END_CLEARANCE_M: i32 = 20;
/// Arrêt d'un bus à une station (ms).
pub const DWELL_MS: u64 = 20_000;
/// Vitesse d'un bus au plus (km/h) et pénalité de carrefour (ms).
const BUS_KPH: u64 = 50;
const BUS_JUNCTION_MS: u64 = 6_000;
/// Marche jusqu'à un arrêt au plus (m), et détour des rues sur la ligne
/// droite (%).
pub const WALK_TO_STOP_M: i64 = 600;
const WALK_DETOUR_PERCENT: i64 = 125;
/// Temps à pied (ms par mètre, 1,4 m/s), comme `traffic`.
const WALK_MS_PER_M: i64 = 714;
/// Prix ramené en temps : millisecondes par centime de billet (2 $ ≈ 4 min).
const FARE_MS_PER_CENT: i64 = 1_200;
/// Couleurs proposées pour les lignes (sRGB 8 bits).
pub const LINE_COLORS: [[u8; 3]; 12] = [
    [222, 58, 52],
    [30, 120, 214],
    [44, 160, 74],
    [244, 160, 20],
    [142, 68, 173],
    [0, 166, 166],
    [230, 90, 160],
    [120, 82, 50],
    [96, 108, 124],
    [180, 200, 30],
    [20, 52, 120],
    [250, 110, 60],
];

/// Genre d'arrêt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopKind {
    Bus,
    /// Station de taxis (règles 16 et plus).
    Taxi,
    /// Arrêt de tram, sur des rails (règles 17 et plus).
    Tram,
    /// Quai d'une gare de train, posé avec elle (règles 18 et plus).
    Train,
    /// Quai d'une station de métro, posé avec elle (règles 19 et plus).
    Metro,
    /// Quai de ferry : embarcadère, ou quai d'un port (règles 20 et plus).
    Ferry,
}

/// Réseaux de voies que voient les lignes : voies ferrées (règles 18 et
/// plus), métro (règles 19 et plus), eau navigable et sa révision (règles
/// 20 et plus).
#[derive(Clone, Copy, Debug, Default)]
pub struct Tracks<'a> {
    pub rails: Option<&'a crate::rail::RailNetwork>,
    pub metro: Option<&'a crate::rail::RailNetwork>,
    pub water: Option<(&'a crate::ferry::WaterMap, u32)>,
}

/// Un arrêt de bus ou une station de taxis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BusStop {
    pub id: u32,
    pub kind: StopKind,
    /// Point de l'axe de la rue à la pose (quai de ferry : sur l'eau).
    pub at: Point,
    /// Sens de marche des bus qui s'y arrêtent (unitaire, à la pose) ; quai
    /// de ferry : du quai à la rive (non unitaire).
    pub heading: Point,
}

/// Une ligne de bus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransitLine {
    pub id: u32,
    /// Numéro affiché (1, 2, 3…).
    pub number: u32,
    /// Arrêts, dans l'ordre du tour (le dernier revient au premier).
    pub stops: Vec<u32>,
    /// Indice dans [`LINE_COLORS`].
    pub color: u8,
    /// Bus demandés.
    pub buses: u8,
    pub fare_cents: u16,
    /// Bus articulés (arbre de développement).
    pub articulated: bool,
    /// Ligne de tram (ses arrêts sont des arrêts de tram) : rames, rails.
    pub tram: bool,
    /// Ligne de train (ses arrêts sont des gares) : sur les voies ferrées.
    pub train: bool,
    /// Ligne de métro (ses arrêts sont des stations de métro).
    pub metro: bool,
    /// Ligne de ferry (ses arrêts sont des quais de ferry), sur l'eau.
    pub ferry: bool,
}

impl TransitLine {
    /// Ligne de bus (ni tram ni train) ?
    #[must_use]
    pub const fn bus(&self) -> bool {
        !self.tram && !self.train && !self.metro && !self.ferry
    }

    /// Ligne sur des voies (train ou métro) ?
    #[must_use]
    pub const fn on_tracks(&self) -> bool {
        self.train || self.metro
    }

    /// Couleur (sRGB 8 bits).
    #[must_use]
    pub fn rgb(&self) -> [u8; 3] {
        LINE_COLORS[usize::from(self.color) % LINE_COLORS.len()]
    }

    /// Places d'un de ses bus.
    #[must_use]
    pub const fn seats(&self) -> u32 {
        if self.train {
            crate::rail::TRAIN_SEATS
        } else if self.ferry {
            crate::ferry::SEATS
        } else if self.metro {
            crate::metro::SEATS
        } else if self.tram {
            TRAM_SEATS
        } else if self.articulated {
            ARTICULATED_SEATS
        } else {
            BUS_SEATS
        }
    }

    /// Entretien mensuel de `running` de ses bus (centimes).
    #[must_use]
    pub const fn bus_upkeep_cents(&self, running: u32) -> i64 {
        if self.train {
            return running as i64 * crate::rail::TRAIN_UPKEEP_CENTS;
        }
        if self.metro {
            return running as i64 * crate::metro::UPKEEP_CENTS;
        }
        if self.ferry {
            return running as i64 * crate::ferry::UPKEEP_CENTS;
        }
        if self.tram {
            return running as i64 * TRAM_UPKEEP_CENTS;
        }
        running as i64 * BUS_UPKEEP_CENTS * if self.articulated { 100 + ARTICULATED_UPKEEP_PERCENT } else { 100 } / 100
    }
}

/// Où se trouve un arrêt sur le réseau actuel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StopPlace {
    pub segment: SegmentId,
    /// Paramètre de la courbe.
    pub t: Fixed,
    /// Les bus roulent de `a` vers `b` (sinon de `b` vers `a`).
    pub forward: bool,
    /// Distance depuis l'entrée du tronçon, dans le sens de marche (m).
    pub along_m: Fixed,
    /// Point de l'axe.
    pub point: Point,
    /// Bord du trottoir, côté arrêt (gare : son centre).
    pub curb: Point,
    /// Quai de gare : `segment` est alors un tronçon de voie ferrée.
    pub rail: bool,
    /// Quai de ferry : `point` est sur l'eau, `curb` sur la rive ;
    /// `segment` ne veut rien dire.
    pub water: bool,
}

/// Pourquoi une ligne ne roule pas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineState {
    Running,
    /// Aucun dépôt, ou tous ses bus déjà pris par les autres lignes.
    NoBuses,
    /// Un arrêt n'est plus sur une route.
    StopOffRoad,
    /// Pas de chemin d'un arrêt au suivant (indice du premier).
    Unreachable(usize),
}

impl LineState {
    pub const ALL: [Self; 4] = [Self::Running, Self::NoBuses, Self::StopOffRoad, Self::Unreachable(0)];

    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::Running => "line-state-running",
            Self::NoBuses => "line-state-no-buses",
            Self::StopOffRoad => "line-state-stop-off-road",
            Self::Unreachable(_) => "line-state-unreachable",
        }
    }
}

/// Tracé d'une ligne.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LineRoute {
    /// Tronçons parcourus (segment, de `a` vers `b` ?), du premier arrêt au
    /// retour au premier arrêt : le premier et le dernier sont le même.
    pub route: Vec<(SegmentId, bool)>,
    /// Pour chaque arrêt de la ligne, puis le retour au premier : indice
    /// dans `route` et distance depuis l'entrée du tronçon (m).
    pub stops: Vec<(usize, Fixed)>,
    /// Arrivée à chaque arrêt depuis l'arrivée au premier (ms), arrêts aux
    /// stations compris ; le dernier élément est le retour au premier :
    /// la durée du tour.
    pub arrive_ms: Vec<u64>,
    /// Longueur du tour (m).
    pub length_m: Fixed,
    /// Ligne de train : tronçons de voie parcourus (tronçon, de `a` vers
    /// `b` ?), demi-tours en gare compris ; `route` est alors vide et
    /// `stops` y renvoie.
    pub rail: Vec<(u32, bool)>,
    /// Ligne de ferry : points de passage sur l'eau, du premier quai au
    /// retour au premier ; `route` est alors vide et `stops` y renvoie.
    pub water: Vec<Point>,
}

impl LineRoute {
    /// Durée d'un tour, arrêts compris (ms).
    #[must_use]
    pub fn cycle_ms(&self) -> u64 {
        self.arrive_ms.last().copied().unwrap_or(0)
    }

    /// Durée du trajet de l'arrêt `i` à l'arrêt `j` de la ligne (ms), dans
    /// le sens du tour.
    #[must_use]
    pub fn ride_ms(&self, i: usize, j: usize) -> u64 {
        let n = self.arrive_ms.len().saturating_sub(1);
        if n == 0 || i >= n || j >= n {
            return u64::MAX / 4;
        }
        let (a, b) = (self.arrive_ms[i], self.arrive_ms[j]);
        if b > a { b - a } else { self.cycle_ms() - (a - b) }
    }
}

/// Ce que l'on sait d'une ligne sur le réseau actuel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineStatus {
    pub state: LineState,
    pub route: Option<LineRoute>,
    /// Bus en service.
    pub running: u32,
    /// Intervalle entre deux bus (ms), 0 sans bus.
    pub headway_ms: u64,
    /// Voyageurs transportables à l'heure de pointe.
    pub capacity: u32,
}

/// Un trajet en bus possible.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ride {
    /// Indice de la ligne (dans [`Transit::lines`]).
    pub line: usize,
    /// Arrêts de montée et de descente (indices dans [`Transit::stops`]).
    pub board: usize,
    pub alight: usize,
    /// Durée totale porte à porte, prix compris (ms).
    pub total_ms: u64,
}

/// Pose d'un arrêt refusée, ou réglage de ligne refusé.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransitError {
    /// Règles d'avant les transports.
    Unavailable,
    NoRoad,
    Highway,
    /// Trop près d'un carrefour.
    NearJunction,
    /// Un autre arrêt est trop près du même côté.
    TooClose,
    UnknownStop,
    UnknownLine,
    /// Moins de deux arrêts distincts.
    TooFewStops,
    TooManyStops,
    InsufficientFunds,
    /// Bus articulés : à acheter dans l'arbre.
    NotDeveloped,
    /// Hors du territoire de la ville.
    NotOwned,
    /// Une ligne de bus passe par une station de taxis.
    NotABusStop,
    /// Réglage de cars sur autre chose qu'une gare routière.
    UnknownStation,
    /// Arrêt de tram sans rails à portée.
    NoTracks,
    /// Une ligne mêle arrêts de bus et arrêts de tram.
    MixedStops,
    /// Rails sur une autoroute, un chemin ou un anneau de rond-point.
    TrackRoad,
    /// Embarcadère loin de l'eau navigable.
    NoWater,
    /// Le quai d'un port se retire avec le port.
    PortQuay,
}

impl TransitError {
    pub const ALL: [Self; 19] = [
        Self::Unavailable,
        Self::NoRoad,
        Self::Highway,
        Self::NearJunction,
        Self::TooClose,
        Self::UnknownStop,
        Self::UnknownLine,
        Self::TooFewStops,
        Self::TooManyStops,
        Self::InsufficientFunds,
        Self::NotDeveloped,
        Self::NotOwned,
        Self::NotABusStop,
        Self::UnknownStation,
        Self::NoTracks,
        Self::MixedStops,
        Self::TrackRoad,
        Self::NoWater,
        Self::PortQuay,
    ];

    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::Unavailable => "error-transit-unavailable",
            Self::NoRoad => "error-stop-no-road",
            Self::Highway => "error-stop-highway",
            Self::NearJunction => "error-stop-junction",
            Self::TooClose => "error-stop-too-close",
            Self::UnknownStop => "error-stop-unknown",
            Self::UnknownLine => "error-line-unknown",
            Self::TooFewStops => "error-line-too-few-stops",
            Self::TooManyStops => "error-line-too-many-stops",
            Self::InsufficientFunds => "error-insufficient-funds",
            Self::NotDeveloped => "error-line-articulated",
            Self::NotOwned => "error-land-not-owned",
            Self::NotABusStop => "error-line-taxi-stand",
            Self::UnknownStation => "error-coach-station",
            Self::NoTracks => "error-stop-no-tracks",
            Self::MixedStops => "error-line-mixed-stops",
            Self::TrackRoad => "error-tracks-road",
            Self::NoWater => "error-pier-no-water",
            Self::PortQuay => "error-pier-port",
        }
    }
}

/// Réglages d'une ligne.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineSettings {
    pub color: u8,
    pub buses: u8,
    pub fare_cents: u16,
    pub articulated: bool,
}

/// Ce que les taxis et les cars demandent à chaque recalcul (règles 16 et
/// plus).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaxiInputs {
    /// Centrale des taxis (amélioration) : prise en charge partout.
    pub dispatch: bool,
    /// Gares routières : identifiant, route au bord de laquelle elles sont.
    pub stations: Vec<(u32, Option<SegmentId>)>,
    /// Taille de la carte (m).
    pub map_m: (Fixed, Fixed),
    /// Les trams comptent (règles 17 et plus).
    pub trams: bool,
}

/// Un trajet en taxi possible.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaxiRide {
    /// Station de départ (indice dans [`Transit::stops`]) ; `None` : appel
    /// à la centrale.
    pub stand: Option<usize>,
    /// Durée porte à porte, prix compris (ms).
    pub total_ms: u64,
    pub fare_cents: u32,
}

/// Arrêts, lignes et ce qu'ils donnent sur le réseau actuel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Transit {
    stops: Vec<BusStop>,
    next_stop: u32,
    lines: Vec<TransitLine>,
    next_line: u32,
    /// Placement des arrêts (par indice), tracé et flotte des lignes.
    places: Vec<Option<StopPlace>>,
    status: Vec<LineStatus>,
    /// Desserte à pied par tuile (0 à 255), arrêts des lignes en service.
    coverage: Vec<u8>,
    coverage_width: u32,
    /// Empreinte du réseau et des dépôts pour laquelle le calcul vaut.
    signature: (u32, u32, u32, u32, u64, u64, u64, u64),
    dirty: bool,
    /// Change à chaque nouveau calcul (le trafic et le rendu s'y fient).
    revision: u32,
    /// Voyageurs par heure au plus par ligne (tests).
    #[cfg(test)]
    pub(crate) cap: Option<u32>,
    /// Taxis au plus (tests).
    #[cfg(test)]
    pub(crate) taxi_cap: Option<u32>,
    /// Taxis et cars (règles 16 et plus) : comptés ?, prix au km réglé,
    /// flotte, dépôts, centrale, cars des gares.
    taxis_on: bool,
    taxi_km_cents: Option<u16>,
    taxi_fleet: u32,
    taxi_depots: Vec<Point>,
    dispatch: bool,
    coaches: crate::coach::Coaches,
    /// Rames logées par les dépôts de tram (règles 17 et plus).
    tram_fleet: u32,
    /// Trains de ville logés par les gares (règles 18 et plus).
    train_fleet: u32,
    /// Rames de métro des stations.
    metro_fleet: u32,
    /// Ferries logés par les ports (règles 20 et plus).
    ferry_fleet: u32,
    /// Chemins sur l'eau d'un quai à l'autre (tuiles de départ et
    /// d'arrivée), pour la révision de l'eau `ferry_key`.
    ferry_legs: std::collections::BTreeMap<(Point, Point), Option<Vec<Point>>>,
    ferry_key: u32,
}

/// Temps de parcours d'un tronçon entier par un bus (ms).
fn bus_ms(network: &RoadNetwork, segment: SegmentId, tram: bool) -> u64 {
    let Some(seg) = network.segment(segment) else { return u64::MAX / 4 };
    // Voie de bus (règles 33) : priorité aux feux, pas d'attente.
    let lane = !tram && network.profile_effects() && seg.spec.features.has(crate::road::RoadFeatures::BUS);
    part_ms(network, segment, seg.length_m, tram)
        + if tram {
            TRAM_JUNCTION_MS
        } else if lane {
            0
        } else {
            BUS_JUNCTION_MS
        }
}

/// Temps de parcours de `meters` mètres d'un tronçon par un bus, ou un
/// tram (ms).
fn part_ms(network: &RoadNetwork, segment: SegmentId, meters: Fixed, tram: bool) -> u64 {
    let Some(seg) = network.segment(segment) else { return u64::MAX / 4 };
    // Le stationnement freine le bus, sauf sur sa voie (règles 33).
    let bus_lane = network.profile_effects() && seg.spec.features.has(crate::road::RoadFeatures::BUS);
    let road_kph = if tram || bus_lane { seg.spec.speed_kph.max(1) } else { crate::traffic::car_kph(network, segment, seg.spec) };
    let kph = u64::from(road_kph).min(if tram { TRAM_KPH } else { BUS_KPH });
    // t (ms) = 3,6 × longueur (mm) / vitesse (km/h).
    let millimeters = (meters.raw().max(0) as u64 * 1000) >> FRAC_BITS;
    millimeters * 36 / (10 * kph)
}

/// Longueur de la courbe du tronçon jusqu'au paramètre `t` (m).
fn arc_to(network: &RoadNetwork, segment: SegmentId, t: Fixed) -> Fixed {
    let Some(seg) = network.segment(segment) else { return Fixed::ZERO };
    if t <= Fixed::ZERO {
        return Fixed::ZERO;
    }
    if t >= Fixed::ONE {
        return seg.length_m;
    }
    seg.curve.split(t).0.length()
}

/// Unitaire de `v` (ou zéro).
fn unit(v: Point) -> Point {
    let l = v.distance(Point::default());
    if l.is_zero() { Point::default() } else { Point::new(v.x.div(l), v.y.div(l)) }
}

impl Transit {
    #[must_use]
    pub fn stops(&self) -> &[BusStop] {
        &self.stops
    }

    #[must_use]
    pub fn lines(&self) -> &[TransitLine] {
        &self.lines
    }

    /// Placement de l'arrêt d'indice `index` (`None` : hors route).
    #[must_use]
    pub fn place(&self, index: usize) -> Option<&StopPlace> {
        self.places.get(index).and_then(Option::as_ref)
    }

    /// État de la ligne d'indice `index`.
    #[must_use]
    pub fn status(&self, index: usize) -> Option<&LineStatus> {
        self.status.get(index)
    }

    #[must_use]
    pub fn stop_index(&self, id: u32) -> Option<usize> {
        self.stops.iter().position(|s| s.id == id)
    }

    #[must_use]
    pub fn line_index(&self, id: u32) -> Option<usize> {
        self.lines.iter().position(|l| l.id == id)
    }

    /// Numéro de calcul : change quand arrêts, lignes, flotte ou tracés
    /// changent.
    #[must_use]
    pub const fn revision(&self) -> u32 {
        self.revision
    }

    /// Bus en service, toutes lignes de bus confondues (sans les trams).
    #[must_use]
    pub fn running_buses(&self) -> u32 {
        self.lines.iter().zip(&self.status).filter(|(l, _)| l.bus()).map(|(_, s)| s.running).sum()
    }

    /// Lignes qui passent par l'arrêt `id`.
    #[must_use]
    pub fn lines_at(&self, id: u32) -> Vec<usize> {
        (0..self.lines.len()).filter(|i| self.lines[*i].stops.contains(&id)).collect()
    }

    /// Desserte à pied de la tuile `(x, y)` par une ligne en service, `[0, 1]`.
    #[must_use]
    pub fn coverage_at(&self, x: u32, y: u32) -> Fixed {
        let i = y as usize * self.coverage_width as usize + x as usize;
        Fixed::from_ratio(i32::from(self.coverage.get(i).copied().unwrap_or(0)), 255)
    }

    /// Entretien mensuel : dépôts, bus en service, arrêts (centimes).
    #[must_use]
    pub fn upkeep_cents(&self, depots: u32) -> i64 {
        let buses: i64 = self.lines.iter().zip(&self.status).filter(|(l, _)| l.bus()).map(|(l, s)| l.bus_upkeep_cents(s.running)).sum();
        let bus_stops = self.stops.iter().filter(|s| s.kind == StopKind::Bus).count() as i64;
        i64::from(depots) * DEPOT_UPKEEP_CENTS + buses + bus_stops * STOP_UPKEEP_CENTS
    }

    /// Entretien mensuel des trams : dépôts, rames en service, arrêts, et
    /// `track_m` mètres de rails (centimes).
    #[must_use]
    pub fn tram_upkeep_cents(&self, depots: u32, track_m: Fixed) -> i64 {
        let trams: i64 = self.lines.iter().zip(&self.status).filter(|(l, _)| l.tram).map(|(l, s)| l.bus_upkeep_cents(s.running)).sum();
        let stops = self.stops.iter().filter(|s| s.kind == StopKind::Tram).count() as i64;
        let tracks = i64::from(track_m.floor_to_int().max(0)) * TRACK_UPKEEP_CENTS_PER_KM / 1_000;
        i64::from(depots) * TRAM_DEPOT_UPKEEP_CENTS + trams + stops * TRAM_STOP_UPKEEP_CENTS + tracks
    }

    /// Rames en service, et logées par les dépôts.
    #[must_use]
    pub fn running_trams(&self) -> (u32, u32) {
        let running = self.lines.iter().zip(&self.status).filter(|(l, _)| l.tram).map(|(_, s)| s.running).sum();
        (running, self.tram_fleet)
    }

    /// Entretien mensuel des trains de ville en service (centimes).
    #[must_use]
    pub fn train_upkeep_cents(&self) -> i64 {
        self.lines.iter().zip(&self.status).filter(|(l, _)| l.train).map(|(l, s)| l.bus_upkeep_cents(s.running)).sum()
    }

    /// Entretien mensuel des rames de métro en service (centimes).
    #[must_use]
    pub fn metro_upkeep_cents(&self) -> i64 {
        self.lines.iter().zip(&self.status).filter(|(l, _)| l.metro).map(|(l, s)| l.bus_upkeep_cents(s.running)).sum()
    }

    /// Rames de métro en service, et logées par les stations.
    #[must_use]
    pub fn running_metros(&self) -> (u32, u32) {
        let running = self.lines.iter().zip(&self.status).filter(|(l, _)| l.metro).map(|(_, s)| s.running).sum();
        (running, self.metro_fleet)
    }

    /// Entretien mensuel des ferries en service et des embarcadères
    /// (centimes) ; `ports` des quais sont ceux des ports.
    #[must_use]
    pub fn ferry_upkeep_cents(&self, ports: u32) -> i64 {
        let ferries: i64 = self.lines.iter().zip(&self.status).filter(|(l, _)| l.ferry).map(|(l, s)| l.bus_upkeep_cents(s.running)).sum();
        ferries + i64::from(self.ferry_quays().saturating_sub(ports)) * crate::ferry::PIER_UPKEEP_CENTS
    }

    /// Quais de ferry : embarcadères et quais des ports.
    #[must_use]
    pub fn ferry_quays(&self) -> u32 {
        self.stops.iter().filter(|s| s.kind == StopKind::Ferry).count() as u32
    }

    /// Ferries en service, et logés par les ports.
    #[must_use]
    pub fn running_ferries(&self) -> (u32, u32) {
        let running = self.lines.iter().zip(&self.status).filter(|(l, _)| l.ferry).map(|(_, s)| s.running).sum();
        (running, self.ferry_fleet)
    }

    /// Trains de ville en service, et logés par les gares.
    #[must_use]
    pub fn running_trains(&self) -> (u32, u32) {
        let running = self.lines.iter().zip(&self.status).filter(|(l, _)| l.train).map(|(_, s)| s.running).sum();
        (running, self.train_fleet)
    }

    /// Entretien mensuel des taxis : dépôts, `busy` taxis en service,
    /// stations (centimes).
    #[must_use]
    pub fn taxi_upkeep_cents(&self, busy: u32) -> i64 {
        let stands = self.stops.iter().filter(|s| s.kind == StopKind::Taxi).count() as i64;
        i64::from(self.taxi_fleet / TAXIS_PER_DEPOT) * TAXI_DEPOT_UPKEEP_CENTS
            + i64::from(busy.min(self.taxi_fleet)) * TAXI_UPKEEP_CENTS
            + stands * STAND_UPKEEP_CENTS
    }

    /// Taxis et cars comptent-ils (règles 16 et plus) ?
    #[must_use]
    pub const fn taxis_on(&self) -> bool {
        self.taxis_on
    }

    /// Taxis logés par les dépôts.
    #[must_use]
    pub const fn taxi_fleet(&self) -> u32 {
        self.taxi_fleet
    }

    /// Prix d'une course au km (centimes).
    #[must_use]
    pub fn taxi_km_cents(&self) -> u16 {
        self.taxi_km_cents.unwrap_or(DEFAULT_TAXI_KM_CENTS)
    }

    /// Règle le prix au km (borné).
    pub fn set_taxi_km_cents(&mut self, cents: u16) {
        self.taxi_km_cents = Some(cents.min(MAX_TAXI_KM_CENTS));
        self.dirty = true;
    }

    /// Prise en charge partout (centrale) ?
    #[must_use]
    pub const fn dispatch(&self) -> bool {
        self.dispatch
    }

    /// Prix d'une course de `meters` mètres (centimes).
    #[must_use]
    pub fn taxi_fare_cents(&self, meters: u64) -> u32 {
        TAXI_BASE_CENTS + (u64::from(self.taxi_km_cents()) * meters / 1000) as u32
    }

    /// Cars interurbains des gares routières.
    #[must_use]
    pub const fn coaches(&self) -> &crate::coach::Coaches {
        &self.coaches
    }

    /// Change les réglages des cars d'une gare.
    pub fn set_coaches(&mut self, settings: crate::coach::CoachSettings) {
        self.coaches.set(settings);
        self.dirty = true;
    }

    /// Meilleur trajet en taxi de `from` à `to` : à pied jusqu'à une
    /// station ou en appelant la centrale, attente, course (`drive_ms`
    /// sans se garer, `meters`), prix ramené en temps. `None` sans taxis.
    #[must_use]
    pub fn best_taxi(&self, from: Point, drive_ms: u64, meters: u64) -> Option<TaxiRide> {
        if !self.taxis_on || self.taxi_fleet == 0 {
            return None;
        }
        let mut access: Option<(Option<usize>, u64)> = None;
        for (i, stop) in self.stops.iter().enumerate() {
            let Some(place) = self.place(i).filter(|_| stop.kind == StopKind::Taxi) else { continue };
            let m = i64::from(from.distance(place.curb).floor_to_int());
            if m > STAND_WALK_M {
                continue;
            }
            let ms = (m * WALK_DETOUR_PERCENT / 100 * WALK_MS_PER_M) as u64 + STAND_WAIT_MS;
            if access.is_none_or(|(_, a)| ms < a) {
                access = Some((Some(i), ms));
            }
        }
        let reach = Fixed::from_int(DISPATCH_REACH_M as i32);
        if self.dispatch && self.taxi_depots.iter().any(|d| d.distance(from) <= reach) && access.is_none_or(|(_, a)| DISPATCH_WAIT_MS < a) {
            access = Some((None, DISPATCH_WAIT_MS));
        }
        let (stand, wait) = access?;
        let fare_cents = self.taxi_fare_cents(meters);
        Some(TaxiRide { stand, total_ms: wait + drive_ms + u64::from(fare_cents) * TAXI_FARE_MS_PER_CENT, fare_cents })
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    // ------------------------------------------------------------ arrêts

    /// Où irait un arrêt posé près de `cursor` : point de l'axe, sens des
    /// bus. Ne change rien.
    ///
    /// # Errors
    /// Pas de rue à portée, autoroute, trop près d'un carrefour ou d'un
    /// autre arrêt.
    pub fn plan_stop(&self, network: &RoadNetwork, cursor: Point) -> Result<StopPlace, TransitError> {
        self.plan_stop_of(network, cursor, false)
    }

    /// Comme [`Self::plan_stop`], pour un arrêt de tram (`tram`) : sur la
    /// route à rails la plus proche.
    ///
    /// # Errors
    /// Comme [`Self::plan_stop`] ; pas de rails à portée.
    pub fn plan_stop_of(&self, network: &RoadNetwork, cursor: Point, tram: bool) -> Result<StopPlace, TransitError> {
        let reach = Fixed::from_int(STOP_REACH_M);
        let (segment, t, _) = if tram {
            network
                .nearest_on_road_where(cursor, reach, |s| s.tram)
                .ok_or_else(|| if network.nearest_on_road(cursor, reach).is_some() { TransitError::NoTracks } else { TransitError::NoRoad })?
        } else {
            network.nearest_on_road(cursor, reach).ok_or(TransitError::NoRoad)?
        };
        let seg = network.segment(segment).ok_or(TransitError::NoRoad)?;
        if seg.spec.class == RoadClass::Highway {
            return Err(TransitError::Highway);
        }
        let d = unit(seg.curve.derivative(t));
        let p = seg.curve.eval(t);
        // Normale « droite » des voies `a → b` : (−dy, dx), comme le rendu.
        let normal = Point::new(-d.y, d.x);
        let side = (cursor.x - p.x).mul(normal.x) + (cursor.y - p.y).mul(normal.y);
        let forward = match (seg.spec.forward_lanes > 0, seg.spec.backward_lanes > 0) {
            (true, true) => side >= Fixed::ZERO,
            (f, _) => f,
        };
        let heading = if forward { d } else { Point::new(-d.x, -d.y) };
        let place = self.locate(network, segment, t, heading).ok_or(TransitError::NoRoad)?;
        let clear = Fixed::from_int(STOP_END_CLEARANCE_M);
        if place.along_m < clear || seg.length_m - place.along_m < clear {
            return Err(TransitError::NearJunction);
        }
        let spacing = Fixed::from_int(STOP_SPACING_M);
        let crowded =
            self.places.iter().flatten().any(|o| !o.rail && o.segment == segment && o.forward == forward && (o.along_m - place.along_m).abs() < spacing);
        if crowded {
            return Err(TransitError::TooClose);
        }
        Ok(place)
    }

    /// Placement au paramètre `t` du tronçon, pour des bus qui roulent
    /// selon `heading`.
    fn locate(&self, network: &RoadNetwork, segment: SegmentId, t: Fixed, heading: Point) -> Option<StopPlace> {
        let seg = network.segment(segment)?;
        let d = unit(seg.curve.derivative(t));
        let mut forward = d.x.mul(heading.x) + d.y.mul(heading.y) >= Fixed::ZERO;
        // Sens unique : le seul sens possible.
        if seg.spec.forward_lanes == 0 {
            forward = false;
        } else if seg.spec.backward_lanes == 0 {
            forward = true;
        }
        let from_a = arc_to(network, segment, t);
        let along_m = if forward { from_a } else { seg.length_m - from_a };
        let point = seg.curve.eval(t);
        // Côté du trottoir : à droite du sens de marche.
        let right = if forward { Point::new(-d.y, d.x) } else { Point::new(d.y, -d.x) };
        let reach = seg.spec.reach_m();
        let curb = Point::new(point.x + right.x.mul(reach), point.y + right.y.mul(reach));
        Some(StopPlace { segment, t, forward, along_m, point, curb, rail: false, water: false })
    }

    /// Pose un arrêt (déjà vérifié par [`Self::plan_stop`]).
    pub fn add_stop(&mut self, network: &RoadNetwork, place: StopPlace, kind: StopKind) -> u32 {
        let id = self.next_stop;
        self.next_stop += 1;
        let d = network.segment(place.segment).map_or(Point::default(), |s| unit(s.curve.derivative(place.t)));
        let heading = if place.forward { d } else { Point::new(-d.x, -d.y) };
        self.stops.push(BusStop { id, kind, at: place.point, heading });
        self.places.push(Some(place));
        self.dirty = true;
        id
    }

    /// Pose le quai d'une gare de train : `at`, un point de sa voie à quai.
    pub fn add_train_stop(&mut self, at: Point) -> u32 {
        self.add_track_stop(at, StopKind::Train)
    }

    /// Pose le quai d'une gare (`Train`) ou d'une station de métro
    /// (`Metro`) : `at`, un point de sa voie à quai.
    pub fn add_track_stop(&mut self, at: Point, kind: StopKind) -> u32 {
        let id = self.next_stop;
        self.next_stop += 1;
        self.stops.push(BusStop { id, kind, at, heading: Point::default() });
        self.places.push(None);
        self.dirty = true;
        id
    }

    /// Pose un quai de ferry : `dock` sur l'eau navigable, `shore` sur la
    /// rive (où les voyageurs arrivent à pied).
    pub fn add_ferry_stop(&mut self, dock: Point, shore: Point) -> u32 {
        let id = self.next_stop;
        self.next_stop += 1;
        self.stops.push(BusStop { id, kind: StopKind::Ferry, at: dock, heading: Point::new(shore.x - dock.x, shore.y - dock.y) });
        self.places.push(None);
        self.dirty = true;
        id
    }

    /// Retire un arrêt ; les lignes qui n'ont plus deux arrêts disparaissent.
    /// Renvoie le nombre de lignes retirées, `None` si l'arrêt est inconnu.
    pub fn remove_stop(&mut self, id: u32) -> Option<u32> {
        let i = self.stop_index(id)?;
        self.stops.remove(i);
        if i < self.places.len() {
            self.places.remove(i);
        }
        let before = self.lines.len();
        for line in &mut self.lines {
            line.stops.retain(|s| *s != id);
            line.stops.dedup();
            while line.stops.len() > 1 && line.stops.first() == line.stops.last() {
                line.stops.pop();
            }
        }
        self.lines.retain(|l| l.stops.len() >= 2);
        self.dirty = true;
        Some((before - self.lines.len()) as u32)
    }

    // ------------------------------------------------------------ lignes

    /// Vérifie une liste d'arrêts pour une ligne.
    ///
    /// # Errors
    /// Arrêt inconnu, moins de deux arrêts, trop d'arrêts.
    pub fn check_stops(&self, stops: &[u32]) -> Result<(), TransitError> {
        if stops.iter().any(|s| self.stop_index(*s).is_none()) {
            return Err(TransitError::UnknownStop);
        }
        let kind = |s: &u32| self.stop_index(*s).map(|i| self.stops[i].kind);
        if stops.iter().any(|s| kind(s) == Some(StopKind::Taxi)) {
            return Err(TransitError::NotABusStop);
        }
        if stops.iter().any(|s| kind(s) != stops.first().and_then(kind)) {
            return Err(TransitError::MixedStops);
        }
        let mut distinct = stops.to_vec();
        distinct.sort_unstable();
        distinct.dedup();
        if distinct.len() < 2 || stops.windows(2).any(|w| w[0] == w[1]) {
            return Err(TransitError::TooFewStops);
        }
        if stops.len() > MAX_LINE_STOPS {
            return Err(TransitError::TooManyStops);
        }
        Ok(())
    }

    /// Crée une ligne (arrêts déjà vérifiés). Renvoie son identifiant.
    pub fn add_line(&mut self, stops: Vec<u32>) -> u32 {
        let id = self.next_line;
        self.next_line += 1;
        // Numéro et couleur : les premiers libres.
        let number = (1..).find(|n| self.lines.iter().all(|l| l.number != *n)).unwrap_or(id + 1);
        let color = (0..LINE_COLORS.len() as u8).find(|c| self.lines.iter().all(|l| l.color != *c)).unwrap_or((id % LINE_COLORS.len() as u32) as u8);
        let kind = stops.first().and_then(|s| self.stop_index(*s)).map(|i| self.stops[i].kind);
        let (tram, train, metro) = (kind == Some(StopKind::Tram), kind == Some(StopKind::Train), kind == Some(StopKind::Metro));
        let ferry = kind == Some(StopKind::Ferry);
        let (buses, fare_cents) = if train {
            (2, crate::rail::DEFAULT_TRAIN_FARE_CENTS / 10)
        } else if ferry {
            (2, crate::ferry::DEFAULT_FARE_CENTS)
        } else if metro {
            (2, DEFAULT_FARE_CENTS)
        } else {
            (DEFAULT_LINE_BUSES, DEFAULT_FARE_CENTS)
        };
        self.lines.push(TransitLine { id, number, stops, color, buses, fare_cents, articulated: false, tram, train, metro, ferry });
        self.dirty = true;
        id
    }

    /// Change les réglages d'une ligne (bornés).
    ///
    /// # Errors
    /// Ligne inconnue.
    pub fn set_line(&mut self, id: u32, settings: LineSettings) -> Result<(), TransitError> {
        let i = self.line_index(id).ok_or(TransitError::UnknownLine)?;
        let line = &mut self.lines[i];
        line.color = settings.color % LINE_COLORS.len() as u8;
        line.buses = settings.buses.clamp(1, MAX_LINE_BUSES);
        line.fare_cents = settings.fare_cents.min(MAX_FARE_CENTS);
        line.articulated = settings.articulated && line.bus();
        self.dirty = true;
        Ok(())
    }

    /// Retire une ligne.
    pub fn remove_line(&mut self, id: u32) -> bool {
        let before = self.lines.len();
        self.lines.retain(|l| l.id != id);
        self.dirty = true;
        self.lines.len() < before
    }

    // ------------------------------------------------------------ calcul

    /// Replace les arrêts, trace les lignes, répartit la flotte et calcule
    /// la desserte, si quelque chose a changé.
    pub fn refresh(&mut self, network: &RoadNetwork, services: &[Service], now: Tick, size: (u32, u32, i32), taxis: Option<&TaxiInputs>, tracks: Tracks<'_>) {
        let (rails, metro, water) = (tracks.rails, tracks.metro, tracks.water);
        let open = network.segments().filter(|(_, s)| s.is_open(now)).count() as u32;
        let depots = services.iter().filter(|s| s.kind == ServiceKind::BusDepot).count() as u32;
        // Taxis et cars : dépôts, gares, centrale (rien avant les règles 16).
        let tram_depots = taxis.filter(|t| t.trams).map_or(0, |_| services.iter().filter(|s| s.kind == ServiceKind::TramDepot).count() as u32);
        let more = taxis.map_or(0, |t| {
            let taxi_depots = services.iter().filter(|s| s.kind == ServiceKind::TaxiDepot).count() as u64;
            1 | (taxi_depots & 0xFF_FFFF) << 1
                | (t.stations.len() as u64 & 0xFF_FFFF) << 25
                | u64::from(t.dispatch) << 49
                | u64::from(tram_depots & 0x3FFF) << 50
        });
        let stations = rails.map_or(0, |_| services.iter().filter(|s| s.kind == ServiceKind::TrainStation).count() as u32);
        let rail_key = rails.map_or(0, |r| u64::from(r.revision()) << 20 | u64::from(stations & 0xF_FFFF));
        let metro_stations = metro.map_or(0, |_| services.iter().filter(|s| s.kind == ServiceKind::SubwayStation).count() as u32);
        let metro_key = metro.map_or(0, |m| u64::from(m.revision()) << 20 | u64::from(metro_stations & 0xF_FFFF));
        let ports = water.map_or(0, |_| services.iter().filter(|s| s.kind == ServiceKind::FerryPort).count() as u32);
        let ferry_key = water.map_or(0, |(_, revision)| u64::from(revision) << 20 | u64::from(ports & 0xF_FFFF));
        let signature = (network.live_segments(), network.segment_slots() as u32, open, depots, more, rail_key, metro_key, ferry_key);
        if !self.dirty && signature == self.signature {
            return;
        }
        self.taxis_on = taxis.is_some();
        if let Some(t) = taxis {
            self.taxi_depots = services.iter().filter(|s| s.kind == ServiceKind::TaxiDepot).map(|s| s.plot.center).collect();
            self.taxi_fleet = self.taxi_depots.len() as u32 * TAXIS_PER_DEPOT;
            #[cfg(test)]
            {
                self.taxi_fleet = self.taxi_cap.map_or(self.taxi_fleet, |c| c.min(self.taxi_fleet));
            }
            self.dispatch = t.dispatch;
            self.tram_fleet = tram_depots * TRAMS_PER_DEPOT;
            self.coaches.refresh(network, &t.stations, t.map_m, now);
        }
        self.train_fleet = stations * crate::rail::TRAINS_PER_STATION;
        self.metro_fleet = metro_stations * crate::metro::TRAINS_PER_STATION;
        self.ferry_fleet = ports * crate::ferry::FERRIES_PER_PORT;
        if let Some((_, revision)) = water.filter(|(_, r)| *r != self.ferry_key) {
            self.ferry_legs.clear();
            self.ferry_key = revision;
        }
        self.signature = signature;
        self.dirty = false;
        self.revision = self.revision.wrapping_add(1);
        // Arrêts : sur la route qui passe à leur point, à 2 m près.
        let snap = Fixed::from_int(2);
        let places: Vec<Option<StopPlace>> = self
            .stops
            .iter()
            .map(|s| {
                if s.kind == StopKind::Train {
                    return Self::train_place(rails?, services, s.at);
                }
                if s.kind == StopKind::Metro {
                    return Self::train_place(metro?, services, s.at);
                }
                if s.kind == StopKind::Ferry {
                    let shore = Point::new(s.at.x + s.heading.x, s.at.y + s.heading.y);
                    let deep = water?.0.deep_at(s.at);
                    return deep.then_some(StopPlace {
                        segment: SegmentId::new(0),
                        t: Fixed::ZERO,
                        forward: true,
                        along_m: Fixed::ZERO,
                        point: s.at,
                        curb: shore,
                        rail: false,
                        water: true,
                    });
                }
                let tram = s.kind == StopKind::Tram;
                let (segment, t, _) = network.nearest_on_road_where(s.at, snap, |seg| seg.spec.class != RoadClass::Highway && (seg.tram || !tram))?;
                self.locate(network, segment, t, s.heading)
            })
            .collect();
        self.places = places;
        // Tracés, puis flotte dans l'ordre des lignes.
        let (mut fleet, mut trams, mut trains, mut metros) = (depots * DEPOT_BUSES, self.tram_fleet, self.train_fleet, self.metro_fleet);
        let mut ferries = self.ferry_fleet;
        let mut status = Vec::with_capacity(self.lines.len());
        let mut legs = std::mem::take(&mut self.ferry_legs);
        for line in &self.lines {
            let route = match (line.train, line.metro) {
                (true, _) => rails.map_or(Err(LineState::StopOffRoad), |r| self.trace_train(r, line, crate::rail::TRAIN_KPH, crate::rail::TRAIN_DWELL_MS)),
                (_, true) => metro.map_or(Err(LineState::StopOffRoad), |m| self.trace_train(m, line, crate::metro::KPH, crate::metro::DWELL_MS)),
                _ if line.ferry => water.map_or(Err(LineState::StopOffRoad), |(w, _)| self.trace_ferry(w, line, &mut legs)),
                _ => self.trace(network, line, now),
            };
            let (state, route) = match route {
                Ok(r) => (LineState::Running, Some(r)),
                Err(state) => (state, None),
            };
            let pool = if line.train {
                &mut trains
            } else if line.ferry {
                &mut ferries
            } else if line.metro {
                &mut metros
            } else if line.tram {
                &mut trams
            } else {
                &mut fleet
            };
            let running = if state == LineState::Running { u32::from(line.buses).min(*pool) } else { 0 };
            *pool -= running;
            let state = if state == LineState::Running && running == 0 { LineState::NoBuses } else { state };
            let cycle = route.as_ref().map_or(0, LineRoute::cycle_ms);
            let headway_ms = if running > 0 { cycle / u64::from(running) } else { 0 };
            // Voyageurs par heure : bus × places × tours par heure.
            let capacity = (u64::from(running) * u64::from(line.seats()) * 3_600_000).checked_div(cycle).map_or(0, |c| c.min(u64::from(u32::MAX)) as u32);
            #[cfg(test)]
            let capacity = self.cap.map_or(capacity, |c| c.min(capacity));
            status.push(LineStatus { state, route, running, headway_ms, capacity });
        }
        self.ferry_legs = legs;
        self.status = status;
        self.compute_coverage(size);
    }

    /// Desserte à pied : 1 à l'arrêt, 0 à [`WALK_TO_STOP_M`].
    fn compute_coverage(&mut self, (width, height, tile_m): (u32, u32, i32)) {
        self.coverage_width = width;
        self.coverage.clear();
        let served: Vec<Point> = (0..self.stops.len())
            .filter(|i| {
                let id = self.stops[*i].id;
                self.lines.iter().zip(&self.status).any(|(l, s)| s.state == LineState::Running && l.stops.contains(&id))
            })
            .filter_map(|i| self.place(i).map(|p| p.curb))
            .collect();
        if served.is_empty() {
            return;
        }
        self.coverage = vec![0; width as usize * height as usize];
        let reach_tiles = (WALK_TO_STOP_M as i32 + tile_m.max(1) - 1) / tile_m.max(1);
        for p in served {
            let (cx, cy) = (p.x.floor_to_int().div_euclid(tile_m), p.y.floor_to_int().div_euclid(tile_m));
            for y in (cy - reach_tiles).max(0)..=(cy + reach_tiles).min(height as i32 - 1) {
                for x in (cx - reach_tiles).max(0)..=(cx + reach_tiles).min(width as i32 - 1) {
                    let center = Point::new(crate::tile_center_in(x, tile_m), crate::tile_center_in(y, tile_m));
                    let m = i64::from(center.distance(p).floor_to_int());
                    if m >= WALK_TO_STOP_M {
                        continue;
                    }
                    let value = (255 * (WALK_TO_STOP_M - m) / WALK_TO_STOP_M) as u8;
                    let cell = &mut self.coverage[y as usize * width as usize + x as usize];
                    *cell = (*cell).max(value);
                }
            }
        }
    }

    /// Quai de la gare dont la voie passe à `at` : centre de la gare pour
    /// les voyageurs.
    fn train_place(rails: &crate::rail::RailNetwork, services: &[Service], at: Point) -> Option<StopPlace> {
        let (rail, t, _) = rails.nearest(at, Fixed::from_int(2), |s| s.station.is_some())?;
        let seg = rails.segment(rail)?;
        let station = services.iter().find(|s| Some(s.id) == seg.station)?;
        let along_m = if t >= Fixed::ONE { seg.length_m } else { seg.curve.split(t.max(Fixed::from_ratio(1, 1000))).0.length() };
        Some(StopPlace {
            segment: SegmentId::new(rail),
            t,
            forward: true,
            along_m,
            point: seg.curve.eval(t),
            curb: station.plot.center,
            rail: true,
            water: false,
        })
    }

    /// Tracé d'une ligne de train (ou de métro) : d'une gare à la suivante
    /// par le plus court chemin, dans un sens ou dans l'autre (les rames
    /// font demi-tour en gare), à `kph`, avec `dwell_ms` d'arrêt.
    fn trace_train(&self, rails: &crate::rail::RailNetwork, line: &TransitLine, kph: u64, dwell_ms: u64) -> Result<LineRoute, LineState> {
        let places: Vec<StopPlace> =
            line.stops.iter().map(|id| self.stop_index(*id).and_then(|i| self.place(i)).copied().ok_or(LineState::StopOffRoad)).collect::<Result<_, _>>()?;
        let first = places[0];
        let mut out = LineRoute { rail: vec![(first.segment.raw(), true)], stops: vec![(0, first.along_m)], arrive_ms: vec![0], ..LineRoute::default() };
        let mut elapsed = 0u64;
        for k in 1..=places.len() {
            let (from, to) = (places[k - 1].segment.raw(), places[k % places.len()].segment.raw());
            let half = |s: u32| rails.ms(s, kph) / 2;
            let half_m = |s: u32| rails.segment(s).map_or(Fixed::ZERO, |g| g.length_m.mul(Fixed::HALF));
            let (path, ms) = [true, false]
                .into_iter()
                .filter_map(|f| rails.shortest((from, f), |s| s.0 == to, kph))
                .min_by_key(|(p, ms)| (*ms, p.len()))
                .ok_or(LineState::Unreachable(k - 1))?;
            // Du milieu du quai de départ au milieu du quai d'arrivée.
            elapsed += dwell_ms + (ms + half(from)).saturating_sub(half(to));
            out.length_m +=
                path.iter().skip(1).map(|(s, _)| rails.segment(*s).map_or(Fixed::ZERO, |g| g.length_m)).fold(half_m(from), |a, b| a + b) - half_m(to);
            out.rail.extend_from_slice(&path);
            out.stops.push((out.rail.len() - 1, places[k % places.len()].along_m));
            out.arrive_ms.push(elapsed);
        }
        Ok(out)
    }

    /// Tracé d'une ligne de ferry : d'un quai au suivant sur l'eau, puis
    /// retour au premier ; `legs` garde les chemins déjà cherchés.
    fn trace_ferry(
        &self,
        water: &crate::ferry::WaterMap,
        line: &TransitLine,
        legs: &mut std::collections::BTreeMap<(Point, Point), Option<Vec<Point>>>,
    ) -> Result<LineRoute, LineState> {
        let places: Vec<StopPlace> =
            line.stops.iter().map(|id| self.stop_index(*id).and_then(|i| self.place(i)).copied().ok_or(LineState::StopOffRoad)).collect::<Result<_, _>>()?;
        let mut out = LineRoute { water: vec![places[0].point], stops: vec![(0, Fixed::ZERO)], arrive_ms: vec![0], ..LineRoute::default() };
        let mut elapsed = 0u64;
        for k in 1..=places.len() {
            let (from, to) = (places[k - 1].point, places[k % places.len()].point);
            let leg = legs.entry((from, to)).or_insert_with(|| water.path(from, to)).as_ref().ok_or(LineState::Unreachable(k - 1))?;
            let length = crate::ferry::length_of(leg);
            elapsed += crate::ferry::DWELL_MS + crate::ferry::sail_ms(length, crate::ferry::KPH);
            out.length_m += length;
            out.water.extend_from_slice(leg.get(1..).unwrap_or_default());
            out.stops.push((out.water.len() - 1, Fixed::ZERO));
            out.arrive_ms.push(elapsed);
        }
        Ok(out)
    }

    /// Tracé d'une ligne sur le réseau actuel.
    fn trace(&self, network: &RoadNetwork, line: &TransitLine, now: Tick) -> Result<LineRoute, LineState> {
        let places: Vec<StopPlace> =
            line.stops.iter().map(|id| self.stop_index(*id).and_then(|i| self.place(i)).copied().ok_or(LineState::StopOffRoad)).collect::<Result<_, _>>()?;
        if places.iter().any(|p| network.segment(p.segment).is_none_or(|s| !s.is_open(now) || (line.tram && !s.tram))) {
            return Err(LineState::Unreachable(0));
        }
        let tram = line.tram;
        let first = places[0];
        let mut out = LineRoute { route: vec![(first.segment, first.forward)], stops: vec![(0, first.along_m)], arrive_ms: vec![0], ..LineRoute::default() };
        let mut elapsed = 0u64;
        let mut at = first;
        for k in 1..=places.len() {
            let next = places[k % places.len()];
            let here = (at.segment, at.forward);
            let there = (next.segment, next.forward);
            if here == there && next.along_m > at.along_m {
                // Plus loin sur le même tronçon.
                elapsed += DWELL_MS + part_ms(network, at.segment, next.along_m - at.along_m, tram);
                out.length_m += next.along_m - at.along_m;
            } else {
                let path = shortest(network, here, there, now, tram).ok_or(LineState::Unreachable(k - 1))?;
                let length = |s: SegmentId| network.segment(s).map_or(Fixed::ZERO, |seg| seg.length_m);
                // Fin du tronçon de départ, tronçons entiers, début de l'arrivée.
                elapsed +=
                    DWELL_MS + part_ms(network, at.segment, length(at.segment) - at.along_m, tram) + if tram { TRAM_JUNCTION_MS } else { BUS_JUNCTION_MS };
                out.length_m = out.length_m + length(at.segment) - at.along_m;
                for &(s, _) in &path[..path.len() - 1] {
                    elapsed += bus_ms(network, s, tram);
                    out.length_m += length(s);
                }
                elapsed += part_ms(network, next.segment, next.along_m, tram);
                out.length_m += next.along_m;
                out.route.extend_from_slice(&path);
            }
            out.stops.push((out.route.len() - 1, next.along_m));
            out.arrive_ms.push(elapsed);
            at = next;
        }
        Ok(out)
    }

    // ------------------------------------------------------------ voyageurs

    /// Meilleur trajet en bus de `from` à `to` (centres de parcelles) :
    /// marche jusqu'à l'arrêt, attente moyenne (la moitié de l'intervalle),
    /// trajet, marche finale et prix ramené en temps. Sans correspondance.
    #[must_use]
    pub fn best_ride(&self, from: Point, to: Point) -> Option<Ride> {
        let walk_ms = |a: Point, b: Point| -> Option<u64> {
            let m = i64::from(a.distance(b).floor_to_int());
            (m <= WALK_TO_STOP_M).then(|| (m * WALK_DETOUR_PERCENT / 100 * WALK_MS_PER_M) as u64)
        };
        let mut best: Option<Ride> = None;
        for (li, (line, status)) in self.lines.iter().zip(&self.status).enumerate() {
            let (LineState::Running, Some(route)) = (status.state, &status.route) else { continue };
            let n = line.stops.len();
            let curb = |k: usize| self.stop_index(line.stops[k]).and_then(|i| self.place(i).map(|p| (i, p.curb)));
            let boards: Vec<(usize, usize, u64)> = (0..n).filter_map(|k| curb(k).and_then(|(i, p)| walk_ms(from, p).map(|w| (k, i, w)))).collect();
            if boards.is_empty() {
                continue;
            }
            let alights: Vec<(usize, usize, u64)> = (0..n).filter_map(|k| curb(k).and_then(|(i, p)| walk_ms(p, to).map(|w| (k, i, w)))).collect();
            let fixed = status.headway_ms / 2 + u64::from(line.fare_cents) * FARE_MS_PER_CENT as u64;
            for &(bk, bi, bw) in &boards {
                for &(ak, ai, aw) in &alights {
                    if bi == ai {
                        continue;
                    }
                    let total_ms = bw + fixed + route.ride_ms(bk, ak) + aw;
                    if best.is_none_or(|b| total_ms < b.total_ms) {
                        best = Some(Ride { line: li, board: bi, alight: ai, total_ms });
                    }
                }
            }
        }
        best
    }
}

/// Plus court chemin d'un tronçon orienté à un autre, sans demi-tour :
/// tronçons parcourus après `from`, `to` compris. Dijkstra sur les tronçons
/// orientés (état = segment × sens), en entiers ; à coût égal, le plus petit
/// état d'abord.
fn shortest(network: &RoadNetwork, from: (SegmentId, bool), to: (SegmentId, bool), now: Tick, tram: bool) -> Option<Vec<(SegmentId, bool)>> {
    let slots = network.segment_slots();
    let state = |(s, f): (SegmentId, bool)| s.index() * 2 + usize::from(f);
    let end_node = |(s, f): (SegmentId, bool)| network.segment(s).map(|seg| if f { seg.b } else { seg.a });
    let mut dist = vec![u64::MAX; slots * 2];
    let mut came: Vec<u32> = vec![u32::MAX; slots * 2];
    let mut open: BinaryHeap<Reverse<(u64, u32)>> = BinaryHeap::new();
    let push_next = |at: (SegmentId, bool), g: u64, dist: &mut Vec<u64>, came: &mut Vec<u32>, open: &mut BinaryHeap<Reverse<(u64, u32)>>| {
        let Some(node) = end_node(at) else { return };
        for edge in network.neighbors(node) {
            if edge.segment == at.0 {
                continue; // pas de demi-tour
            }
            let Some(seg) = network.segment(edge.segment) else { continue };
            if !seg.is_open(now) || (tram && !seg.tram) {
                continue;
            }
            let next = (edge.segment, edge.from == seg.a);
            let cost = g + bus_ms(network, edge.segment, tram);
            let k = state(next);
            if cost < dist[k] {
                dist[k] = cost;
                came[k] = state(at) as u32;
                open.push(Reverse((cost, k as u32)));
            }
        }
    };
    push_next(from, 0, &mut dist, &mut came, &mut open);
    let goal = state(to);
    let mut expanded = 0u32;
    while let Some(Reverse((g, k))) = open.pop() {
        let k = k as usize;
        if g > dist[k] {
            continue;
        }
        if k == goal {
            break;
        }
        expanded += 1;
        if expanded > 200_000 {
            return None;
        }
        let at = (SegmentId::new((k / 2) as u32), k % 2 == 1);
        push_next(at, g, &mut dist, &mut came, &mut open);
    }
    if dist[goal] == u64::MAX {
        return None;
    }
    let mut path = Vec::new();
    let (start, mut k) = (state(from), goal);
    loop {
        path.push((SegmentId::new((k / 2) as u32), k % 2 == 1));
        let prev = came[k];
        if prev == u32::MAX || path.len() > slots * 2 {
            return None;
        }
        if prev as usize == start {
            break;
        }
        k = prev as usize;
    }
    path.reverse();
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::road::RoadSpec;

    fn at(x: i32, y: i32) -> Point {
        Point::new(Fixed::from_int(x), Fixed::from_int(y))
    }

    /// Un carré de 400 m de côté, à double sens, coupé en son milieu.
    fn block() -> RoadNetwork {
        let mut n = RoadNetwork::new();
        let corners = [at(0, 0), at(400, 0), at(400, 400), at(0, 400)];
        let nodes: Vec<_> = corners.iter().map(|p| n.add_node(*p)).collect();
        for k in 0..4 {
            n.connect(nodes[k], nodes[(k + 1) % 4], RoadSpec::TWO_WAY).expect("rue");
        }
        n.ensure_topology();
        n
    }

    fn transit_on(network: &RoadNetwork, stops: &[Point]) -> (Transit, Vec<u32>) {
        let mut t = Transit::default();
        let ids = stops.iter().map(|p| t.plan_stop(network, *p).map(|place| t.add_stop(network, place, StopKind::Bus)).expect("arrêt")).collect();
        (t, ids)
    }

    fn depot() -> Vec<Service> {
        vec![Service {
            id: 0,
            kind: ServiceKind::BusDepot,
            plot: crate::service::Plot { center: at(-50, -50), front: at(0, 1), half_width: Fixed::from_int(20), half_depth: Fixed::from_int(20) },
            modules: crate::module::Modules::default(),
        }]
    }

    #[test]
    fn a_stop_sits_on_the_side_clicked_and_buses_drive_on_the_right() {
        let n = block();
        let t = Transit::default();
        // Rue du bas, de (0,0) vers (400,0) : à droite du sens a → b, y > 0
        // (normale (−dy, dx) = (0, 1)).
        let inside = t.plan_stop(&n, at(200, 6)).expect("arrêt");
        let outside = t.plan_stop(&n, at(200, -6)).expect("arrêt");
        assert!(inside.forward && !outside.forward);
        assert!(inside.curb.y > Fixed::ZERO && outside.curb.y < Fixed::ZERO);
        assert_eq!((inside.along_m + Fixed::HALF).floor_to_int(), 200);
        assert_eq!(t.plan_stop(&n, at(10, 5)), Err(TransitError::NearJunction));
        assert_eq!(t.plan_stop(&n, at(200, 60)), Err(TransitError::NoRoad));
    }

    #[test]
    fn stops_keep_their_distance_on_the_same_side_only() {
        let n = block();
        let (t, _) = transit_on(&n, &[at(200, 6)]);
        assert_eq!(t.plan_stop(&n, at(225, 6)), Err(TransitError::TooClose));
        assert!(t.plan_stop(&n, at(225, -6)).is_ok(), "en face : permis");
        assert!(t.plan_stop(&n, at(260, 6)).is_ok());
    }

    #[test]
    fn a_line_loops_around_the_block_and_times_its_round() {
        let n = block();
        // Deux arrêts côté intérieur : bas (vers l'est) et haut (vers l'ouest).
        let (mut t, ids) = transit_on(&n, &[at(200, 6), at(200, 394)]);
        assert!(t.check_stops(&ids).is_ok());
        t.add_line(ids);
        t.refresh(&n, &depot(), Tick::ZERO, (60, 60, 8), None, Tracks::default());
        let status = t.status(0).expect("ligne");
        assert_eq!(status.state, LineState::Running);
        assert_eq!(status.running, u32::from(DEFAULT_LINE_BUSES));
        let route = status.route.as_ref().expect("tracé");
        // Le tour : bas, droite, haut, gauche, bas.
        assert_eq!(route.route.len(), 5);
        assert_eq!(route.route.first(), route.route.last());
        assert_eq!((route.length_m + Fixed::HALF).floor_to_int(), 1_600);
        // 1,6 km à 50 km/h, 4 carrefours, 2 arrêts.
        let cycle = route.cycle_ms();
        assert!(cycle.abs_diff(1_600 * 3_600 / 50 + 4 * BUS_JUNCTION_MS + 2 * DWELL_MS) < 50, "{cycle}");
        assert_eq!(status.headway_ms, cycle / 3);
        assert_eq!(route.ride_ms(0, 1) + route.ride_ms(1, 0), cycle);
        assert!(status.capacity > 0);
    }

    #[test]
    fn no_depot_no_buses_and_unreachable_stops_are_named() {
        let n = block();
        let (mut t, ids) = transit_on(&n, &[at(200, 6), at(200, 394)]);
        t.add_line(ids.clone());
        t.refresh(&n, &[], Tick::ZERO, (60, 60, 8), None, Tracks::default());
        assert_eq!(t.status(0).map(|s| (s.state, s.running)), Some((LineState::NoBuses, 0)));
        // Une impasse : pas de demi-tour, la ligne ne passe pas.
        let mut m = RoadNetwork::new();
        let (a, b) = (m.add_node(at(0, 0)), m.add_node(at(400, 0)));
        m.connect(a, b, RoadSpec::TWO_WAY).expect("rue");
        m.ensure_topology();
        let (mut u, ids) = transit_on(&m, &[at(200, 6), at(200, -6)]);
        u.add_line(ids);
        u.refresh(&m, &depot(), Tick::ZERO, (60, 60, 8), None, Tracks::default());
        assert_eq!(u.status(0).map(|s| s.state), Some(LineState::Unreachable(0)));
    }

    #[test]
    fn the_fleet_goes_to_the_first_lines() {
        let n = block();
        let (mut t, ids) = transit_on(&n, &[at(200, 6), at(200, 394), at(6, 200), at(394, 200)]);
        let first = t.add_line(vec![ids[0], ids[1]]);
        let second = t.add_line(vec![ids[2], ids[3]]);
        let settings = LineSettings { color: 0, buses: 15, fare_cents: 200, articulated: false };
        t.set_line(first, settings).expect("réglage");
        t.set_line(second, LineSettings { color: 1, ..settings }).expect("réglage");
        t.refresh(&n, &depot(), Tick::ZERO, (60, 60, 8), None, Tracks::default());
        assert_eq!(t.status(0).map(|s| s.running), Some(15));
        assert_eq!(t.status(1).map(|s| s.running), Some(DEPOT_BUSES - 15));
        assert_eq!(t.running_buses(), DEPOT_BUSES);
    }

    #[test]
    fn rides_walk_to_the_nearest_stops_and_pay_their_fare() {
        let n = block();
        let (mut t, ids) = transit_on(&n, &[at(200, 6), at(200, 394)]);
        let id = t.add_line(ids);
        t.refresh(&n, &depot(), Tick::ZERO, (120, 120, 8), None, Tracks::default());
        let ride = t.best_ride(at(200, 40), at(200, 360)).expect("trajet");
        assert_eq!((ride.board, ride.alight), (0, 1));
        // Trop loin de tout arrêt : rien.
        assert!(t.best_ride(at(2_000, 40), at(200, 360)).is_none());
        // Un billet plus cher : le trajet compte plus long.
        t.set_line(id, LineSettings { color: 0, buses: 3, fare_cents: 600, articulated: false }).expect("réglage");
        t.refresh(&n, &depot(), Tick::ZERO, (120, 120, 8), None, Tracks::default());
        let dear = t.best_ride(at(200, 40), at(200, 360)).expect("trajet");
        assert_eq!(dear.total_ms - ride.total_ms, 400 * FARE_MS_PER_CENT as u64);
        // Desserte : pleine à l'arrêt, nulle à 600 m.
        assert!(t.coverage_at(25, 1) > Fixed::from_permille(900));
        assert_eq!(t.coverage_at(119, 119), Fixed::ZERO);
    }

    #[test]
    fn removing_a_stop_shrinks_or_drops_its_lines() {
        let n = block();
        let (mut t, ids) = transit_on(&n, &[at(200, 6), at(200, 394), at(6, 200)]);
        t.add_line(ids.clone());
        t.add_line(vec![ids[0], ids[1]]);
        assert_eq!(t.remove_stop(ids[2]), Some(0));
        assert_eq!(t.lines()[0].stops, vec![ids[0], ids[1]]);
        assert_eq!(t.remove_stop(ids[1]), Some(2));
        assert!(t.lines().is_empty());
        assert_eq!(t.remove_stop(99), None);
    }

    #[test]
    fn stops_follow_a_road_split_by_a_new_crossing() {
        let mut n = block();
        let (mut t, ids) = transit_on(&n, &[at(200, 6), at(200, 394)]);
        t.add_line(ids);
        t.refresh(&n, &depot(), Tick::ZERO, (60, 60, 8), None, Tracks::default());
        let before = t.place(0).copied().expect("placé");
        // Le bas du carré est coupé en deux (au quart du paramètre).
        let seg = before.segment;
        let node = n.split_segment(seg, Fixed::from_ratio(1, 4)).expect("coupe");
        n.ensure_topology();
        let cut = n.node(node).expect("nœud").pos.x;
        t.refresh(&n, &depot(), Tick::ZERO, (60, 60, 8), None, Tracks::default());
        let after = t.place(0).copied().expect("replacé");
        assert_ne!(after.segment, before.segment);
        assert_eq!(after.forward, before.forward);
        assert!((after.along_m - (Fixed::from_int(200) - cut)).abs() < Fixed::ONE, "{:?}", after.along_m);
        assert_eq!(t.status(0).map(|s| s.state), Some(LineState::Running));
    }

    #[test]
    fn taxis_need_a_stand_nearby_unless_the_dispatch_calls_them() {
        let n = block();
        let taxi_depot = vec![Service {
            id: 3,
            kind: ServiceKind::TaxiDepot,
            plot: crate::service::Plot { center: at(-50, -50), front: at(0, 1), half_width: Fixed::from_int(20), half_depth: Fixed::from_int(20) },
            modules: crate::module::Modules::default(),
        }];
        let mut t = Transit::default();
        let place = t.plan_stop(&n, at(200, 6)).expect("station");
        t.add_stop(&n, place, StopKind::Taxi);
        let inputs = TaxiInputs { dispatch: false, stations: Vec::new(), map_m: (Fixed::from_int(800), Fixed::from_int(800)), trams: false };
        // Sans les règles 16 : pas de taxis.
        t.refresh(&n, &taxi_depot, Tick::ZERO, (60, 60, 8), None, Tracks::default());
        assert!(t.best_taxi(at(200, 30), 100_000, 1_000).is_none());
        t.refresh(&n, &taxi_depot, Tick::ZERO, (60, 60, 8), Some(&inputs), Tracks::default());
        assert_eq!(t.taxi_fleet(), TAXIS_PER_DEPOT);
        let near = t.best_taxi(at(200, 30), 100_000, 2_000).expect("station à deux pas");
        assert_eq!(near.stand, Some(0));
        assert_eq!(near.fare_cents, TAXI_BASE_CENTS + 2 * u32::from(DEFAULT_TAXI_KM_CENTS));
        assert!(near.total_ms > 100_000 + STAND_WAIT_MS);
        // Loin de la station : rien sans centrale ; avec, un taxi vient.
        assert!(t.best_taxi(at(200, 600), 100_000, 1_000).is_none());
        t.refresh(&n, &taxi_depot, Tick::ZERO, (60, 60, 8), Some(&TaxiInputs { dispatch: true, ..inputs.clone() }), Tracks::default());
        let called = t.best_taxi(at(200, 600), 100_000, 1_000).expect("centrale");
        assert_eq!(called.stand, None);
        // Les stations ne comptent ni dans l'entretien des bus ni dans leur desserte.
        assert_eq!(t.upkeep_cents(0), 0);
        assert_eq!(t.taxi_upkeep_cents(3), TAXI_DEPOT_UPKEEP_CENTS + 3 * TAXI_UPKEEP_CENTS + STAND_UPKEEP_CENTS);
        assert!(t.coverage_at(25, 1).is_zero());
    }
}

//! Progression : points d'expansion, paliers et déblocages.
//!
//! La ville gagne des points d'expansion (XP) en grandissant : chaque
//! habitant au-delà du record compte, des habitants heureux rapportent un
//! peu chaque seizième de jour, chaque nouvelle longueur de route au-delà du
//! record aussi, et le premier bâtiment de chaque service donne un bonus.
//! Rien ne se gagne deux fois en démolissant puis en reconstruisant.
//!
//! Vingt paliers suivent le premier (« fondation »). Chacun verse une prime,
//! accorde des permis d'achat de parcelles et débloque routes, services et
//! outils. Tout est en entiers ; une partie sans progression (démo,
//! anciennes sauvegardes, « tout débloquer ») a tout dès le départ.
//!
//! Arbre de développement (règles 14 et plus) : chaque palier rapporte aussi
//! des points de développement. Les bâtiments de base d'une famille de
//! services viennent avec leur palier ; les autres sont des nœuds de l'arbre,
//! à acheter avec ces points une fois leur palier atteint (et leur parent
//! acheté, s'ils en ont un). Les points ne suffisent pas à tout prendre tôt :
//! il faut choisir.

use crate::fixed::Fixed;
use crate::road::RoadSpec;
use crate::service::ServiceKind;

/// Une passe tous les seizièmes de jour.
pub const ROUND_TICKS: u64 = 450;

/// Nombre de paliers, fondation comprise (0 à 20).
pub const MILESTONES: usize = 21;

/// Points d'expansion à atteindre pour chaque palier.
pub const MILESTONE_XP: [u64; MILESTONES] =
    [0, 100, 300, 600, 1_000, 1_600, 2_400, 3_500, 5_000, 7_000, 9_500, 12_500, 16_500, 21_500, 28_000, 36_000, 46_000, 58_000, 73_000, 92_000, 115_000];

/// Prime versée en atteignant chaque palier (centimes).
pub const MILESTONE_REWARD_CENTS: [i64; MILESTONES] = [
    0, 500_000, 1_000_000, 1_500_000, 2_000_000, 3_000_000, 4_000_000, 5_000_000, 6_500_000, 8_000_000, 10_000_000, 12_500_000, 15_000_000, 17_500_000,
    20_000_000, 25_000_000, 30_000_000, 35_000_000, 40_000_000, 45_000_000, 50_000_000,
];

/// Points de développement gagnés en atteignant chaque palier.
pub const MILESTONE_POINTS: [u32; MILESTONES] = [0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10];

/// Permis d'achat de parcelles cumulés à chaque palier.
pub const MILESTONE_PERMITS: [u32; MILESTONES] = [0, 1, 2, 3, 4, 5, 6, 8, 10, 12, 14, 16, 19, 22, 25, 28, 32, 36, 40, 45, 50];

/// Mètres de route nouvelle pour un point.
const ROAD_M_PER_XP: i64 = 50;

/// Bonheur (millièmes) au-delà duquel les habitants rapportent des points
/// (le bonheur ne descend pas sous 300 ‰ ; une ville bien servie est vers
/// 450 à 500 ‰, une ville modèle au-delà de 700 ‰).
const HAPPY_PERMILLE: u64 = 400;

/// Diviseur du gain de bonheur : `habitants × (bonheur − 400 ‰) / 64`
/// millièmes de point par passe (5 000 habitants à 50 % : ≈ 125 points par
/// jour ; à 70 % : ≈ 375).
const HAPPY_DIVISOR: u64 = 64;

/// Bonus du premier bâtiment d'un service : 10 points, plus un par tranche
/// de 1 000 $ de son coût.
const FIRST_SERVICE_XP: u64 = 10;

/// Bonus de la première ligne de bus.
const FIRST_LINE_XP: u64 = 25;

/// Clé du nom d'un palier.
#[must_use]
pub fn milestone_key(milestone: u8) -> &'static str {
    const KEYS: [&str; MILESTONES] = [
        "milestone-0",
        "milestone-1",
        "milestone-2",
        "milestone-3",
        "milestone-4",
        "milestone-5",
        "milestone-6",
        "milestone-7",
        "milestone-8",
        "milestone-9",
        "milestone-10",
        "milestone-11",
        "milestone-12",
        "milestone-13",
        "milestone-14",
        "milestone-15",
        "milestone-16",
        "milestone-17",
        "milestone-18",
        "milestone-19",
        "milestone-20",
    ];
    KEYS[usize::from(milestone).min(MILESTONES - 1)]
}

/// Ce qu'un palier débloque, hors services et routes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Feature {
    /// Achat de parcelles voisines.
    Land,
    /// Réglage des impôts.
    Taxes,
    /// Ronds-points.
    Roundabouts,
    /// Lignes haute tension.
    PowerLines,
    /// Barrages.
    Dams,
    /// Arrêts et lignes de bus (règles 15 et plus), avec le dépôt.
    BusLines,
    /// Stations de taxis (règles 16 et plus), avec le dépôt de taxis.
    TaxiStands,
    /// Cars interurbains des gares routières (règles 16 et plus).
    CoachLines,
    /// Rails, arrêts et lignes de tram (règles 17 et plus), avec le dépôt
    /// de tram.
    TramLines,
    /// Voies ferrées et trains (règles 18 et plus), avec la gare de train.
    Railways,
    /// Voies et lignes de métro (règles 19 et plus), avec la station.
    Metro,
    /// Embarcadères, lignes de ferry et navires (règles 20 et plus), avec
    /// le port de voyageurs.
    Ferries,
    /// Vols vers l'extérieur (règles 21 et plus), avec l'aérodrome.
    Flights,
    /// Fret : réglage des terminaux (règles 22 et plus), avec le port de
    /// fret.
    Freight,
}

impl Feature {
    pub const ALL: [Self; 14] = [
        Self::Land,
        Self::Taxes,
        Self::Roundabouts,
        Self::PowerLines,
        Self::Dams,
        Self::BusLines,
        Self::TaxiStands,
        Self::CoachLines,
        Self::TramLines,
        Self::Railways,
        Self::Metro,
        Self::Ferries,
        Self::Flights,
        Self::Freight,
    ];

    /// Palier qui la débloque.
    #[must_use]
    pub const fn milestone(self) -> u8 {
        match self {
            Self::Land => 1,
            Self::Taxes | Self::Roundabouts => 2,
            Self::PowerLines => 3,
            Self::BusLines => ServiceKind::BusDepot.milestone(),
            Self::TaxiStands => ServiceKind::TaxiDepot.milestone(),
            Self::CoachLines => ServiceKind::BusStation.milestone(),
            Self::TramLines => ServiceKind::TramDepot.milestone(),
            Self::Railways => ServiceKind::TrainStation.milestone(),
            Self::Metro => ServiceKind::SubwayStation.milestone(),
            Self::Ferries => ServiceKind::FerryPort.milestone(),
            Self::Flights => ServiceKind::Airfield.milestone(),
            Self::Freight => ServiceKind::CargoPort.milestone(),
            Self::Dams => 6,
        }
    }

    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::Land => "feature-land",
            Self::Taxes => "feature-taxes",
            Self::Roundabouts => "feature-roundabouts",
            Self::PowerLines => "feature-power-lines",
            Self::Dams => "feature-dams",
            Self::BusLines => "feature-bus-lines",
            Self::TaxiStands => "feature-taxi-stands",
            Self::CoachLines => "feature-coach-lines",
            Self::TramLines => "feature-tram-lines",
            Self::Railways => "feature-railways",
            Self::Metro => "feature-metro",
            Self::Ferries => "feature-ferries",
            Self::Flights => "feature-flights",
            Self::Freight => "feature-freight",
        }
    }
}

/// Palier qui débloque un type de route du catalogue (les types hors
/// catalogue viennent des scénarios : toujours permis).
#[must_use]
pub fn road_milestone(spec: RoadSpec) -> u8 {
    let Some((key, _)) = RoadSpec::CATALOGUE.iter().find(|(_, s)| *s == spec) else { return 0 };
    match *key {
        // Chemin, ruelle, rue, sens unique à une voie.
        "road-gravel" | "road-alley" | "road-street" | "road-one-way-single" => 0,
        // Sens unique à deux voies, rues plantées ou à stationnement.
        "road-one-way" | "road-street-trees" | "road-street-parking" => 1,
        // Avenues ; rues cyclables ou commerçantes.
        "road-avenue" | "road-avenue-2-1" | "road-street-bike" | "road-street-wide-walk" => 2,
        "road-avenue-trees" | "road-avenue-bus" | "road-avenue-bike" => 3,
        // Boulevard.
        "road-boulevard" => 4,
        "road-boulevard-bus" => 5,
        // Grand boulevard.
        "road-boulevard-wide" => 9,
        // Autoroutes et bretelles.
        _ => 8,
    }
}

impl ServiceKind {
    /// Palier qui débloque ce service.
    #[must_use]
    pub const fn milestone(self) -> u8 {
        match self {
            Self::SmallCoalPlant
            | Self::WindTurbine
            | Self::TransformerStation
            | Self::WaterTower
            | Self::GroundwaterPump
            | Self::WaterPumpingStation
            | Self::SewageOutlet => 0,
            Self::Landfill | Self::MedicalClinic | Self::Cemetery => 1,
            Self::ElementarySchool | Self::HighSchool | Self::FireHouse => 2,
            Self::PoliceStation | Self::SmallPark | Self::Playground => 3,
            Self::DogPark | Self::CityPark | Self::BusDepot | Self::BusStation | Self::TaxiDepot => 4,
            Self::PostOffice | Self::RadioMast | Self::RecyclingCenter | Self::WastewaterPlant | Self::RoadMaintenance | Self::ParkMaintenance => 5,
            Self::Hospital | Self::Crematorium | Self::BatteryStorage | Self::SolarStation => 6,
            Self::FireStation | Self::FirewatchTower | Self::WelfareOffice | Self::SkatePark | Self::Marina => 7,
            Self::College | Self::GasPlant | Self::IncinerationPlant | Self::FerryPort => 8,
            Self::CityHall | Self::PostSorting | Self::ParkingHall | Self::Airfield => 9,
            Self::PoliceHeadquarters | Self::SportsPark | Self::TramDepot | Self::EmergencyShelter | Self::CargoPort => 10,
            Self::University | Self::CoalPlant | Self::GeothermalPlant | Self::AutomatedParking => 11,
            Self::Prison | Self::TelecomTower | Self::SubwayStation | Self::RegionalAirport | Self::AirCargoTerminal => 12,
            Self::FireHelicopterDepot | Self::TrainStation | Self::CargoStation => 13,
            Self::CentralBank => 14,
            Self::NuclearPlant => 15,
            Self::InternationalAirport => 16,
        }
    }
}

/// Nœud de l'arbre de développement : coût en points, et parent éventuel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Node {
    pub cost: u32,
    pub parent: Option<ServiceKind>,
}

impl ServiceKind {
    /// Nœud de l'arbre de développement (`None` : bâtiment de base de sa
    /// famille, débloqué par son palier seul).
    #[must_use]
    pub const fn node(self) -> Option<Node> {
        const fn n(cost: u32) -> Option<Node> {
            Some(Node { cost, parent: None })
        }
        const fn after(cost: u32, parent: ServiceKind) -> Option<Node> {
            Some(Node { cost, parent: Some(parent) })
        }
        match self {
            // Base : un ou deux bâtiments par famille.
            Self::ElementarySchool
            | Self::HighSchool
            | Self::MedicalClinic
            | Self::Cemetery
            | Self::FireHouse
            | Self::PoliceStation
            | Self::WelfareOffice
            | Self::PostOffice
            | Self::RadioMast
            | Self::SmallCoalPlant
            | Self::WindTurbine
            | Self::TransformerStation
            | Self::WaterTower
            | Self::GroundwaterPump
            | Self::WaterPumpingStation
            | Self::SewageOutlet
            | Self::Landfill
            | Self::BusDepot
            | Self::BusStation
            | Self::RoadMaintenance
            | Self::SmallPark
            | Self::Playground => None,
            Self::College => n(3),
            Self::University => after(6, Self::College),
            Self::Hospital => n(3),
            Self::Crematorium => n(2),
            Self::FireStation => n(2),
            Self::FirewatchTower => n(1),
            Self::EmergencyShelter => after(2, Self::FireStation),
            Self::FireHelicopterDepot => after(5, Self::FireStation),
            Self::PoliceHeadquarters => n(4),
            Self::Prison => after(5, Self::PoliceHeadquarters),
            Self::CityHall => n(3),
            Self::CentralBank => after(6, Self::CityHall),
            Self::PostSorting => n(2),
            Self::TelecomTower => n(4),
            Self::BatteryStorage => n(1),
            Self::SolarStation => n(2),
            Self::GasPlant => n(3),
            Self::CoalPlant => n(3),
            Self::GeothermalPlant => n(4),
            Self::NuclearPlant => after(8, Self::GasPlant),
            Self::WastewaterPlant => n(2),
            Self::RecyclingCenter => n(2),
            Self::IncinerationPlant => n(3),
            Self::TaxiDepot => n(1),
            Self::TramDepot => n(4),
            Self::SubwayStation => after(5, Self::TramDepot),
            Self::TrainStation => n(6),
            Self::ParkingHall => n(2),
            Self::AutomatedParking => after(3, Self::ParkingHall),
            Self::DogPark => n(1),
            Self::CityPark => n(2),
            Self::SkatePark => n(2),
            Self::ParkMaintenance => n(1),
            Self::SportsPark => after(4, Self::CityPark),
            Self::FerryPort => n(2),
            Self::Marina => n(1),
            // Aéroports : leurs paliers suffisent (l'arbre est plein).
            Self::Airfield | Self::RegionalAirport | Self::InternationalAirport => None,
            // Terminaux de fret : de même.
            Self::CargoStation | Self::CargoPort | Self::AirCargoTerminal => None,
        }
    }

    /// Indice dans [`ServiceKind::ALL`] (un bit par genre).
    fn bit(self) -> u64 {
        1u64 << ServiceKind::ALL.iter().position(|k| *k == self).unwrap_or(0)
    }
}

/// Amélioration de l'arbre de développement qui n'est pas un bâtiment
/// (règles 15 et plus) : rattachée à un service, achetée comme un nœud.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Upgrade {
    /// Bus articulés : plus de places par bus, un peu plus d'entretien.
    ArticulatedBuses,
    /// Centrale des taxis (règles 16 et plus) : prise en charge partout près
    /// d'un dépôt, sans station.
    TaxiDispatch,
}

impl Upgrade {
    pub const ALL: [Self; 2] = [Self::ArticulatedBuses, Self::TaxiDispatch];

    /// Nom stable (sauvegardes).
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::ArticulatedBuses => "articulated_buses",
            Self::TaxiDispatch => "taxi_dispatch",
        }
    }

    #[must_use]
    pub fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|u| u.slug() == slug)
    }

    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::ArticulatedBuses => "upgrade-articulated-buses",
            Self::TaxiDispatch => "upgrade-taxi-dispatch",
        }
    }

    /// Service qui la porte (son parent dans l'arbre).
    #[must_use]
    pub const fn service(self) -> ServiceKind {
        match self {
            Self::ArticulatedBuses => ServiceKind::BusDepot,
            Self::TaxiDispatch => ServiceKind::TaxiDepot,
        }
    }

    /// Palier qui la débloque.
    #[must_use]
    pub const fn milestone(self) -> u8 {
        match self {
            Self::ArticulatedBuses => 6,
            Self::TaxiDispatch => 7,
        }
    }

    /// Coût en points de développement.
    #[must_use]
    pub const fn cost(self) -> u32 {
        match self {
            Self::ArticulatedBuses | Self::TaxiDispatch => 2,
        }
    }

    fn bit(self) -> u64 {
        1u64 << Self::ALL.iter().position(|u| *u == self).unwrap_or(0)
    }
}

/// Pourquoi un nœud de l'arbre ne peut pas être acheté.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeError {
    /// Bâtiment de base : rien à acheter.
    NotANode,
    AlreadyUnlocked,
    /// Son palier n'est pas atteint.
    Milestone(u8),
    /// Son parent n'est pas acheté.
    Parent(ServiceKind),
    NotEnoughPoints,
}

impl TreeError {
    pub const ALL: [Self; 5] = [Self::NotANode, Self::AlreadyUnlocked, Self::Milestone(1), Self::Parent(ServiceKind::College), Self::NotEnoughPoints];

    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::NotANode => "error-tree-not-a-node",
            Self::AlreadyUnlocked => "error-tree-unlocked",
            Self::Milestone(_) => "error-locked",
            Self::Parent(_) => "error-tree-parent",
            Self::NotEnoughPoints => "error-tree-points",
        }
    }
}

/// Points de développement gagnés jusqu'au palier `milestone` compris.
#[must_use]
pub fn points_until(milestone: u8) -> u32 {
    MILESTONE_POINTS[..=usize::from(milestone).min(MILESTONES - 1)].iter().sum()
}

/// Ce que débloque un palier, pour l'afficher.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unlocks {
    pub roads: Vec<RoadSpec>,
    pub services: Vec<ServiceKind>,
    pub features: Vec<Feature>,
    pub upgrades: Vec<Upgrade>,
}

impl Unlocks {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.roads.is_empty() && self.services.is_empty() && self.features.is_empty() && self.upgrades.is_empty()
    }
}

/// Déblocages du palier `milestone` dans une partie aux règles `rules` :
/// sans les transports avant [`crate::TRANSIT_RULES`].
#[must_use]
pub fn unlocks_under(milestone: u8, rules: u32) -> Unlocks {
    let mut u = unlocks(milestone);
    if rules < crate::TRANSIT_RULES {
        u.features.retain(|f| *f != Feature::BusLines);
        u.upgrades.clear();
    }
    if rules < crate::TAXI_RULES {
        u.features.retain(|f| !matches!(f, Feature::TaxiStands | Feature::CoachLines));
        u.upgrades.retain(|g| *g != Upgrade::TaxiDispatch);
    }
    if rules < crate::TRAM_RULES {
        u.features.retain(|f| *f != Feature::TramLines);
    }
    if rules < crate::RAIL_RULES {
        u.features.retain(|f| *f != Feature::Railways);
    }
    if rules < crate::METRO_RULES {
        u.features.retain(|f| *f != Feature::Metro);
    }
    if rules < crate::FERRY_RULES {
        u.features.retain(|f| *f != Feature::Ferries);
        u.services.retain(|k| !k.on_water());
    }
    if rules < crate::AIR_RULES {
        u.features.retain(|f| *f != Feature::Flights);
        u.services.retain(|k| !k.is_airport());
    }
    if rules < crate::FREIGHT_RULES {
        u.features.retain(|f| *f != Feature::Freight);
        u.services.retain(|k| !k.is_freight());
    }
    u
}

/// Déblocages du palier `milestone` (dans l'ordre des catalogues).
#[must_use]
pub fn unlocks(milestone: u8) -> Unlocks {
    Unlocks {
        roads: RoadSpec::CATALOGUE.iter().map(|(_, s)| *s).filter(|s| road_milestone(*s) == milestone).collect(),
        services: ServiceKind::ALL.iter().copied().filter(|k| k.milestone() == milestone).collect(),
        features: Feature::ALL.into_iter().filter(|f| f.milestone() == milestone).collect(),
        upgrades: Upgrade::ALL.into_iter().filter(|u| u.milestone() == milestone).collect(),
    }
}

/// État de la progression d'une partie.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Progression {
    /// Points d'expansion gagnés.
    xp: u64,
    /// Millièmes de point en attente (bonheur).
    xp_milli: u64,
    /// Palier atteint.
    milestone: u8,
    /// Record d'habitants.
    peak_population: u32,
    /// Record de longueur du réseau routier (m).
    peak_road_m: i64,
    /// Services déjà construits une fois (un bit par genre).
    built: u64,
    /// Nœuds de l'arbre achetés (un bit par genre).
    developed: u64,
    /// Points de développement dépensés.
    spent: u32,
    /// Améliorations achetées (un bit par [`Upgrade`]).
    upgrades: u64,
    /// Première ligne de bus ouverte (bonus versé).
    first_line: bool,
}

impl Progression {
    /// Départ : la ville telle qu'elle est ne rapporte rien.
    #[must_use]
    pub fn starting(population: u32, road_m: i64) -> Self {
        Self { peak_population: population, peak_road_m: road_m, ..Self::default() }
    }

    #[must_use]
    pub const fn xp(&self) -> u64 {
        self.xp
    }

    #[must_use]
    pub const fn milestone(&self) -> u8 {
        self.milestone
    }

    /// Points du palier atteint et du suivant (`None` : le dernier).
    #[must_use]
    pub fn span(&self) -> (u64, Option<u64>) {
        let m = usize::from(self.milestone);
        (MILESTONE_XP[m], MILESTONE_XP.get(m + 1).copied())
    }

    /// Permis d'achat de parcelles accordés.
    #[must_use]
    pub fn permits(&self) -> u32 {
        MILESTONE_PERMITS[usize::from(self.milestone)]
    }

    /// Passe régulière : habitants au-delà du record, bonheur, routes.
    pub fn round(&mut self, population: u32, happiness: Fixed, road_m: i64) {
        if population > self.peak_population {
            self.xp += u64::from(population - self.peak_population);
            self.peak_population = population;
        }
        let permille = (u64::try_from(happiness.raw().max(0)).unwrap_or(0) * 1_000) >> 16;
        if permille > HAPPY_PERMILLE {
            self.xp_milli += u64::from(population) * (permille - HAPPY_PERMILLE) / HAPPY_DIVISOR;
            self.xp += self.xp_milli / 1_000;
            self.xp_milli %= 1_000;
        }
        let gained = (road_m - self.peak_road_m) / ROAD_M_PER_XP;
        if gained > 0 {
            self.xp += gained as u64;
            self.peak_road_m += gained * ROAD_M_PER_XP;
        }
    }

    /// Premier bâtiment d'un service : un bonus, une seule fois par genre.
    pub fn service_built(&mut self, kind: ServiceKind) {
        let bit = kind.bit();
        if self.built & bit == 0 {
            self.built |= bit;
            self.xp += FIRST_SERVICE_XP + u64::try_from(kind.cost_cents() / 100_000).unwrap_or(0);
        }
    }

    /// Première ligne de bus : un bonus, une seule fois.
    pub fn line_created(&mut self) {
        if !self.first_line {
            self.first_line = true;
            self.xp += FIRST_LINE_XP;
        }
    }

    /// Paliers franchis depuis le dernier appel, dans l'ordre.
    pub fn advance(&mut self) -> Vec<u8> {
        let mut reached = Vec::new();
        while usize::from(self.milestone) + 1 < MILESTONES && self.xp >= MILESTONE_XP[usize::from(self.milestone) + 1] {
            self.milestone += 1;
            reached.push(self.milestone);
        }
        reached
    }

    /// Le palier `milestone` est-il atteint ?
    #[must_use]
    pub const fn reached(&self, milestone: u8) -> bool {
        self.milestone >= milestone
    }

    /// Points de développement gagnés, et encore disponibles.
    #[must_use]
    pub fn points(&self) -> (u32, u32) {
        let earned = points_until(self.milestone);
        (earned, earned.saturating_sub(self.spent))
    }

    /// Le service est-il permis par l'arbre (bâtiment de base, ou nœud
    /// acheté) ?
    #[must_use]
    pub fn developed(&self, kind: ServiceKind) -> bool {
        kind.node().is_none() || self.developed & kind.bit() != 0
    }

    /// Le nœud peut-il être acheté ? Renvoie son coût.
    ///
    /// # Errors
    /// Voir [`TreeError`].
    pub fn check_node(&self, kind: ServiceKind) -> Result<u32, TreeError> {
        let node = kind.node().ok_or(TreeError::NotANode)?;
        if self.developed(kind) {
            return Err(TreeError::AlreadyUnlocked);
        }
        if !self.reached(kind.milestone()) {
            return Err(TreeError::Milestone(kind.milestone()));
        }
        if let Some(parent) = node.parent.filter(|p| !self.developed(*p)) {
            return Err(TreeError::Parent(parent));
        }
        if self.points().1 < node.cost {
            return Err(TreeError::NotEnoughPoints);
        }
        Ok(node.cost)
    }

    /// Achète un nœud.
    ///
    /// # Errors
    /// Voir [`TreeError`].
    pub fn develop(&mut self, kind: ServiceKind) -> Result<u32, TreeError> {
        let cost = self.check_node(kind)?;
        self.developed |= kind.bit();
        self.spent += cost;
        Ok(cost)
    }

    /// L'amélioration est-elle achetée ?
    #[must_use]
    pub fn upgraded(&self, upgrade: Upgrade) -> bool {
        self.upgrades & upgrade.bit() != 0
    }

    /// L'amélioration peut-elle être achetée ? Renvoie son coût.
    ///
    /// # Errors
    /// Voir [`TreeError`].
    pub fn check_upgrade(&self, upgrade: Upgrade) -> Result<u32, TreeError> {
        if self.upgraded(upgrade) {
            return Err(TreeError::AlreadyUnlocked);
        }
        if !self.reached(upgrade.milestone()) {
            return Err(TreeError::Milestone(upgrade.milestone()));
        }
        if !self.developed(upgrade.service()) {
            return Err(TreeError::Parent(upgrade.service()));
        }
        if self.points().1 < upgrade.cost() {
            return Err(TreeError::NotEnoughPoints);
        }
        Ok(upgrade.cost())
    }

    /// Achète une amélioration.
    ///
    /// # Errors
    /// Voir [`TreeError`].
    pub fn develop_upgrade(&mut self, upgrade: Upgrade) -> Result<u32, TreeError> {
        let cost = self.check_upgrade(upgrade)?;
        self.upgrades |= upgrade.bit();
        self.spent += cost;
        Ok(cost)
    }

    /// Visites guidées : ajoute des points d'expansion (hors journal).
    #[doc(hidden)]
    pub fn grant_xp_for_tour(&mut self, xp: u64) {
        self.xp += xp;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_grow_and_every_service_unlocks_once() {
        assert!(MILESTONE_XP.windows(2).all(|w| w[0] < w[1]));
        assert!(MILESTONE_REWARD_CENTS.windows(2).all(|w| w[0] < w[1]));
        assert!(MILESTONE_PERMITS.windows(2).all(|w| w[0] < w[1]));
        assert!(ServiceKind::ALL.len() <= 64, "un bit par genre de service");
        let total: usize = (0..MILESTONES as u8).map(|m| unlocks(m).services.len()).sum();
        assert_eq!(total, ServiceKind::ALL.len());
        let roads: usize = (0..MILESTONES as u8).map(|m| unlocks(m).roads.len()).sum();
        assert_eq!(roads, RoadSpec::CATALOGUE.len());
        // La fondation suffit à démarrer : rue, courant, eau, égouts.
        let start = unlocks(0);
        assert!(start.roads.contains(&RoadSpec::TWO_WAY));
        assert!(start.services.contains(&ServiceKind::SmallCoalPlant));
        assert!(start.services.contains(&ServiceKind::WaterPumpingStation));
        assert!(start.services.contains(&ServiceKind::SewageOutlet));
        // Chaque palier jusqu'au 15e débloque quelque chose.
        assert!((1..=15).all(|m| !unlocks(m).is_empty()));
    }

    #[test]
    fn the_tree_fits_the_milestones() {
        let nodes: Vec<_> = ServiceKind::ALL.iter().copied().filter(|k| k.node().is_some()).collect();
        assert_eq!(nodes.len(), 36);
        let total: u32 = nodes.iter().map(|k| k.node().unwrap().cost).sum();
        // Presque tout à la fin, mais pas tôt.
        assert!(total <= points_until(20) && total + 10 >= points_until(20), "{total} pour {}", points_until(20));
        for kind in &nodes {
            let node = kind.node().unwrap();
            assert!(node.cost >= 1);
            if let Some(parent) = node.parent {
                assert!(parent.node().is_some() && parent.group() == kind.group(), "{kind:?}");
                assert!(parent.milestone() <= kind.milestone(), "{kind:?}");
            }
        }
        // Chaque famille a un bâtiment de base, débloqué au plus tôt.
        for group in crate::service::ServiceGroup::ALL {
            let kinds: Vec<_> = ServiceKind::ALL.iter().filter(|k| k.group() == group).collect();
            let basic = kinds.iter().filter(|k| k.node().is_none()).map(|k| k.milestone()).min();
            assert!(basic.is_some_and(|m| kinds.iter().all(|k| k.milestone() >= m)), "{group:?}");
        }
    }

    #[test]
    fn nodes_cost_points_and_follow_their_parents() {
        let mut p = Progression::starting(0, 0);
        assert_eq!(p.check_node(ServiceKind::ElementarySchool), Err(TreeError::NotANode));
        assert_eq!(p.check_node(ServiceKind::College), Err(TreeError::Milestone(8)));
        p.round(5_000, Fixed::ZERO, 0);
        p.advance();
        assert_eq!(p.milestone(), 8);
        assert_eq!(p.points(), (20, 20));
        assert_eq!(p.check_node(ServiceKind::University), Err(TreeError::Milestone(11)));
        assert!(!p.developed(ServiceKind::College) && p.developed(ServiceKind::HighSchool));
        assert_eq!(p.develop(ServiceKind::College), Ok(3));
        assert_eq!(p.develop(ServiceKind::College), Err(TreeError::AlreadyUnlocked));
        assert!(p.developed(ServiceKind::College));
        assert_eq!(p.check_node(ServiceKind::FireHelicopterDepot), Err(TreeError::Milestone(13)));
        assert_eq!(p.check_node(ServiceKind::EmergencyShelter), Err(TreeError::Milestone(10)));
        p.round(10_000, Fixed::ZERO, 0);
        p.advance();
        assert_eq!(p.check_node(ServiceKind::EmergencyShelter), Err(TreeError::Parent(ServiceKind::FireStation)));
        // Dépenser tout ce qui reste.
        for kind in [ServiceKind::FireStation, ServiceKind::Hospital, ServiceKind::GasPlant, ServiceKind::CityHall, ServiceKind::PoliceHeadquarters] {
            assert!(p.develop(kind).is_ok(), "{kind:?}");
        }
        assert_eq!(p.milestone(), 10);
        assert_eq!(p.points(), (30, 30 - 3 - 2 - 3 - 3 - 3 - 4));
        assert_eq!(p.develop(ServiceKind::Prison), Err(TreeError::Milestone(12)));
        assert_eq!(p.develop(ServiceKind::TramDepot), Ok(4));
        assert_eq!(p.points().1, 8);
        assert_eq!(p.develop(ServiceKind::TelecomTower), Err(TreeError::Milestone(12)));
        assert_eq!(p.develop(ServiceKind::SportsPark), Err(TreeError::Parent(ServiceKind::CityPark)));
        for kind in [ServiceKind::CityPark, ServiceKind::SportsPark] {
            assert!(p.develop(kind).is_ok());
        }
        assert_eq!(p.points().1, 2);
        assert_eq!(p.develop(ServiceKind::IncinerationPlant), Err(TreeError::NotEnoughPoints));
    }

    #[test]
    fn only_new_records_earn_points() {
        let mut p = Progression::starting(100, 1_000);
        let unhappy = Fixed::from_permille(400);
        p.round(90, unhappy, 900);
        assert_eq!(p.xp(), 0, "rien sous les records, ni à 40 % de bonheur");
        p.round(150, unhappy, 1_120);
        assert_eq!(p.xp(), 50 + 2, "50 habitants et 100 m de route sur 120");
        p.round(150, unhappy, 1_140);
        assert_eq!(p.xp(), 52, "40 m de plus que le record compté : pas encore 50");
        p.round(150, unhappy, 1_150);
        assert_eq!(p.xp(), 52 + 1, "les 20 m restants comptent avec les suivants");
        p.service_built(ServiceKind::ElementarySchool);
        p.service_built(ServiceKind::ElementarySchool);
        assert_eq!(p.xp(), 53 + 10 + 8, "une seule fois par genre");
    }

    #[test]
    fn happy_residents_earn_a_little_each_round() {
        let mut p = Progression::starting(5_000, 0);
        let seventy = Fixed::from_raw((70 << 16) / 100);
        for _ in 0..16 {
            p.round(5_000, seventy, 0);
        }
        // 5 000 × 299 ‰ / 64 ≈ 23,4 points par passe.
        assert!((368..=376).contains(&p.xp()), "{}", p.xp());
    }

    #[test]
    fn milestones_follow_points_in_order() {
        let mut p = Progression::starting(0, 0);
        p.round(320, Fixed::ZERO, 0);
        assert_eq!(p.advance(), vec![1, 2]);
        assert_eq!(p.milestone(), 2);
        assert_eq!(p.permits(), 2);
        assert_eq!(p.span(), (300, Some(600)));
        assert!(p.advance().is_empty());
        p.round(200_000, Fixed::ZERO, 0);
        assert_eq!(p.advance().len(), 18);
        assert_eq!(p.span(), (115_000, None));
    }
}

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
}

impl Feature {
    pub const ALL: [Self; 5] = [Self::Land, Self::Taxes, Self::Roundabouts, Self::PowerLines, Self::Dams];

    /// Palier qui la débloque.
    #[must_use]
    pub const fn milestone(self) -> u8 {
        match self {
            Self::Land => 1,
            Self::Taxes | Self::Roundabouts => 2,
            Self::PowerLines => 3,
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
        }
    }
}

/// Palier qui débloque un type de route du catalogue (les types hors
/// catalogue viennent des scénarios : toujours permis).
#[must_use]
pub fn road_milestone(spec: RoadSpec) -> u8 {
    match RoadSpec::CATALOGUE.iter().position(|(_, s)| *s == spec) {
        // Chemin, rue, sens unique à une voie.
        Some(0..=2) | None => 0,
        // Sens unique à deux voies.
        Some(3) => 1,
        // Avenue.
        Some(4) => 2,
        // Boulevard.
        Some(5) => 4,
        // Grand boulevard.
        Some(6) => 9,
        // Autoroutes et bretelles.
        Some(_) => 8,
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
            Self::FireStation | Self::FirewatchTower | Self::WelfareOffice | Self::SkatePark => 7,
            Self::College | Self::GasPlant | Self::IncinerationPlant => 8,
            Self::CityHall | Self::PostSorting | Self::ParkingHall => 9,
            Self::PoliceHeadquarters | Self::SportsPark | Self::TramDepot | Self::EmergencyShelter => 10,
            Self::University | Self::CoalPlant | Self::GeothermalPlant | Self::AutomatedParking => 11,
            Self::Prison | Self::TelecomTower | Self::SubwayStation => 12,
            Self::FireHelicopterDepot | Self::TrainStation => 13,
            Self::CentralBank => 14,
            Self::NuclearPlant => 15,
        }
    }
}

/// Ce que débloque un palier, pour l'afficher.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unlocks {
    pub roads: Vec<RoadSpec>,
    pub services: Vec<ServiceKind>,
    pub features: Vec<Feature>,
}

impl Unlocks {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.roads.is_empty() && self.services.is_empty() && self.features.is_empty()
    }
}

/// Déblocages du palier `milestone` (dans l'ordre des catalogues).
#[must_use]
pub fn unlocks(milestone: u8) -> Unlocks {
    Unlocks {
        roads: RoadSpec::CATALOGUE.iter().map(|(_, s)| *s).filter(|s| road_milestone(*s) == milestone).collect(),
        services: ServiceKind::ALL.iter().copied().filter(|k| k.milestone() == milestone).collect(),
        features: Feature::ALL.into_iter().filter(|f| f.milestone() == milestone).collect(),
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
        let index = ServiceKind::ALL.iter().position(|k| *k == kind).unwrap_or(0);
        let bit = 1u64 << index;
        if self.built & bit == 0 {
            self.built |= bit;
            self.xp += FIRST_SERVICE_XP + u64::try_from(kind.cost_cents() / 100_000).unwrap_or(0);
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

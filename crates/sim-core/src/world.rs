//! `World` : l'état complet et sérialisable de la ville, plus le pipeline de tick.
//!
//! # Ordre du pipeline (voir aussi `lib.rs`)
//! ```text
//! apply_commands → refresh_road_access → land_value → move_population
//!               → grow → census → demand → budget (frontière de mois)
//! ```
//! Chaque étape est *bornée* (budget de tuiles, budget de bâtiments, quota de
//! constructions) : le coût d'un tick ne dépend pas de la taille de la carte,
//! seulement des budgets configurés. C'est ce qui permet de tenir le tick rate
//! quand la ville grandit — et de le prouver avec des benchmarks plus tard.
//!
//! # Déterminisme
//! Toutes les boucles itèrent sur des `Vec`/`Grid` dans l'ordre des indices
//! (jamais sur un `HashMap`). Le RNG n'est pas encore consommé par un système ;
//! il est présent pour la génération de terrain et le bruit de croissance à
//! venir, avec la règle : **un flux par système**, pour que l'ajout d'un tirage
//! dans un système ne décale pas les autres.

use std::collections::{HashSet, VecDeque};

use crate::building::{Building, BuildingKind, Buildings};
use crate::climate::{Climate, Season};
use crate::command::{Command, CommandError, Rect};
use crate::dam::{Dam, flood_cut_percent};
use crate::demand::{self, Demand, DemandParams};
use crate::economy::{BudgetParams, BudgetReport, NatureBudget, Treasury};
use crate::fixed::Fixed;
use crate::grid::Grid;
use crate::history::{Change, Edit, HeightChange, History, RoadEdit};
use crate::ids::{BuildingId, NodeId, SegmentId, TileId};
use crate::land_value::{LandValueLayer, LandValueParams};
use crate::metrics::{Overlay, Snapshot};
use crate::paint::Surface;
use crate::population::Census;
use crate::resources::{ROYALTY_PER_JOB_CENTS, Resource, Resources};
use crate::rng::Pcg32;
use crate::road::{Point, RoadClass, RoadError, RoadNetwork, RoadSpec};
use crate::service::{Service, ServiceError, ServiceKind};
use crate::spline::BezierCubic;
use crate::terraform::{TerraformError, TerrainPlan};
use crate::terrain::Terrain;
use crate::territory::Territory;
use crate::time::{Calendar, Tick};
use crate::transmission::PowerLine;
use crate::water;
use crate::worldgen::{WorldGen, WorldGenParams};
use crate::zoning::{ZoneType, Zoning};

/// Toute la configuration du cœur de simulation, en un seul objet.
///
/// Les valeurs par défaut sont celles du vertical slice (`20 Hz`, `1 jour =
/// 1200 ticks`, `1 mois = 30 jours`, tuiles de 8 m). Une carte 512×512 avec un
/// budget de 4096 tuiles/tick rafraîchit entièrement la valeur foncière en
/// ~3 secondes — assez rapide pour paraître instantané, assez lent pour rester
/// gratuit en CPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SimConfig {
    pub tick_hz: u32,
    pub ticks_per_day: u64,
    pub days_per_month: u64,
    /// Taille d'une tuile, en mètres (doit correspondre à `crate::TILE_SIZE_M`).
    pub tile_size_m: i32,
    /// Pente maximale constructible (cm entre deux tuiles voisines).
    pub max_slope_cm: i32,
    pub road_access_radius_tiles: i32,
    pub road_snap_radius_m: Fixed,
    /// Les routes passent par un chantier avant d'ouvrir (durée selon
    /// `RoadClass::construction_ticks`). `false` : ouverture immédiate
    /// (scénarios de test, démo pré-construite).
    pub road_construction: bool,
    /// Les routes se paient à la pose (règles [`ROAD_PRICE_RULES`] et
    /// plus). `false` : routes posées avec la carte (décor, démo, tests).
    pub road_prices: bool,
    /// Les bâtiments passent par un chantier (stades, `ConstructionStage`)
    /// avant d'accueillir habitants et emplois. `false` : livraison immédiate.
    pub building_construction: bool,
    /// Les bâtiments ont besoin d'électricité (règles [`POWER_RULES`] et
    /// plus). `false` : tout est alimenté (scénarios de test qui ne portent
    /// pas sur l'électricité).
    pub power_required: bool,
    /// Les bâtiments ont besoin d'eau et d'égouts (règles [`WATER_RULES`]
    /// et plus). `false` : tout est desservi.
    pub water_required: bool,
    /// Pollution de l'air, du sol et bruit (règles [`POLLUTION_RULES`] et
    /// plus). `false` : air pur, sol sain, silence.
    pub pollution: bool,
    /// Les déchets s'entassent s'ils ne sont pas ramassés (règles
    /// [`GARBAGE_RULES`] et plus). `false` : rien ne s'entasse.
    pub garbage_required: bool,
    /// Les habitants tombent malades et meurent ; soins et services
    /// funéraires (règles [`HEALTH_RULES`] et plus). `false` : personne.
    pub health_required: bool,
    /// Délits, patrouilles et prisons (règles [`POLICE_RULES`] et plus).
    /// `false` : aucun délit.
    pub police_required: bool,
    /// Incendies et pompiers (règles [`FIRE_RULES`] et plus). `false` :
    /// aucun feu.
    pub fire_required: bool,
    /// Écoles et niveau d'études (règles [`EDUCATION_RULES`] et plus).
    /// `false` : personne ne va à l'école, et personne ne s'en plaint.
    pub education_required: bool,
    /// Paliers et déblocages (règles [`PROGRESSION_RULES`] et plus).
    /// `false` (scénarios, démo, « tout débloquer ») : tout est permis.
    /// Une carte neuve l'active par [`Command::SetProgression`], après ses
    /// routes de départ.
    pub progression: bool,
    pub land_value_budget_per_tick: usize,
    pub population_budget_per_tick: usize,
    /// Plancher du flux migratoire entrant, en résidents par tick.
    ///
    /// Le flux effectif suit `migration_fill_rate × logements vides` : plus la
    /// ville a de logements vacants, plus elle attire vite, et la demande
    /// baisse dès que la vacance se résorbe. Un plafond fixe produirait une
    /// vacance permanente à grande échelle (demande R effondrée, croissance
    /// arrêtée) : c'est ce qu'on a mesuré sur 256².
    pub max_inflow_per_tick: u32,
    /// Taux de remplissage des logements vides par tick (5 % par défaut).
    /// Combiné à la demande (`flux = taux × vides × demande`), il fixe la
    /// vitesse de peuplement : une ville de 1 M se remplit en quelques centaines
    /// de ticks, et la croissance urbaine suit ce rythme (c'est elle qui limite).
    pub migration_fill_rate: Fixed,
    /// Départs par tick au maximum, quand la ville attire à l'envers.
    pub max_outflow_per_tick: u32,
    /// Taux de départ minimal (fraction de `max_outflow_per_tick`) tant que la
    /// trésorerie est négative, même si le bonheur reste au-dessus de
    /// `vacate_happiness`. Sans lui, la faillite n'avait aucun effet.
    pub bankruptcy_outflow_rate: Fixed,
    /// Seuil de demande au-delà duquel la ville construit.
    pub growth_threshold: Fixed,
    /// Taux de croissance **composé** : part du stock existant (par zone) qui
    /// peut apparaître par tick, à demande saturée.
    ///
    /// Pourquoi composé : à quota fixe, remplir une métropole de 60 000
    /// bâtiments prendrait des heures de tick. Ici la construction suit
    /// `stock × 1 %`, donc la ville croît exponentiellement puis se stabilise
    /// quand les stocks saturent le zonage. C'est aussi ce qui rend les débuts
    /// de partie lents (1 bâtiment/tick) et les villes mûres réactives.
    pub growth_rate_of_stock: Fixed,
    /// Plancher : une tuile zonée prête peut toujours apparaître (amorçage).
    pub growth_min_per_tick_per_zone: u32,
    /// Plafond de sécurité par zone et par tick (borne le coût d'un tick).
    pub growth_max_per_tick_per_zone: u32,
    /// Bonheur en dessous duquel les habitants commencent à partir. Doit rester
    /// **au-dessus** du plancher de bonheur (`0.30`) mais assez bas pour ne pas
    /// concurrencer l'immigration de base : sinon vague de départ auto-entretenue.
    pub vacate_happiness: Fixed,
    pub labor_participation: Fixed,
    pub happiness_smoothing: Fixed,
    pub demand: DemandParams,
    pub land_value: LandValueParams,
    pub budget: BudgetParams,
}

impl Default for SimConfig {
    fn default() -> Self {
        Self {
            tick_hz: 20,
            // Une journée = 6 min à vitesse 1× (cycle jour/nuit lisible) ;
            // mois de 5 jours = 30 min : le budget garde son rythme.
            ticks_per_day: 7_200,
            days_per_month: 5,
            tile_size_m: crate::TILE_SIZE_M,
            max_slope_cm: 400,
            road_access_radius_tiles: 2,
            road_snap_radius_m: Fixed::from_int(1),
            road_construction: true,
            road_prices: true,
            building_construction: true,
            power_required: true,
            water_required: true,
            pollution: true,
            garbage_required: true,
            health_required: true,
            police_required: true,
            fire_required: true,
            education_required: true,
            progression: false,
            land_value_budget_per_tick: 4096,
            population_budget_per_tick: 4096,
            max_inflow_per_tick: 6,
            migration_fill_rate: Fixed::from_permille(50),
            max_outflow_per_tick: 4,
            bankruptcy_outflow_rate: Fixed::from_permille(500),
            growth_threshold: Fixed::from_permille(550),
            growth_rate_of_stock: Fixed::from_permille(10),
            growth_min_per_tick_per_zone: 1,
            growth_max_per_tick_per_zone: 64,
            vacate_happiness: Fixed::from_permille(450),
            labor_participation: Fixed::from_permille(600),
            happiness_smoothing: Fixed::from_permille(20),
            demand: DemandParams::default(),
            land_value: LandValueParams::default(),
            budget: BudgetParams::default(),
        }
    }
}

/// Événements produits par un tick. L'UI/audio les consomme pour le feedback
/// (flash d'un bâtiment, son de construction, refus d'outil).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SimEvent {
    ZoneRectApplied {
        rect: Rect,
        zone: ZoneType,
        changed: u32,
    },
    /// Forme libre zonée : surface qui a changé (m²).
    ZoneShapeApplied {
        zone: ZoneType,
        area_m2: u32,
    },
    BuildingsBulldozed {
        rect: Rect,
        removed: u32,
    },
    RoadBuilt {
        segment: SegmentId,
        length_m: Fixed,
    },
    BuildingBuilt {
        id: BuildingId,
        tile: TileId,
        kind: BuildingKind,
        capacity: u32,
    },
    HouseholdEmptied {
        id: BuildingId,
    },
    BudgetSettled {
        report: BudgetReport,
    },
    CommandRejected {
        error: CommandError,
    },
    /// Un rond-point a été posé (ses 8 segments d'anneau).
    /// Nœud de l'arbre de développement acheté.
    ServiceDeveloped {
        kind: ServiceKind,
        points: u32,
    },
    /// Palier atteint : sa prime est versée.
    MilestoneReached {
        milestone: u8,
        reward_cents: i64,
    },
    RoundaboutBuilt {
        center: Point,
        segments: u32,
    },
    /// Un bâtiment a pris feu.
    FireStarted {
        id: BuildingId,
    },
    /// Un bâtiment a entièrement brûlé : il est retiré.
    BuildingBurnedDown {
        id: BuildingId,
        kind: BuildingKind,
        residents: u32,
    },
    /// Un chantier de bâtiment est livré : logements ou emplois disponibles.
    BuildingCompleted {
        id: BuildingId,
        kind: BuildingKind,
    },
    /// Un bâtiment est monté de niveau (règles 27) : travaux de surélévation.
    BuildingLeveled {
        id: BuildingId,
        tile: TileId,
        kind: BuildingKind,
        level: u8,
        capacity: u32,
    },
    /// Des segments de route ont été démolis.
    RoadsRemoved {
        count: u32,
    },
    /// Une route a changé de type (règles 28).
    RoadReplaced {
        segment: SegmentId,
        spec: RoadSpec,
    },
    /// Relief modifié par le joueur.
    TerrainChanged {
        tiles: u32,
        cost_cents: i64,
    },
    /// Dernier geste annulé et remboursé.
    Undone {
        refund_cents: i64,
    },
    /// Une parcelle a été achetée.
    LandBought {
        cost_cents: i64,
    },
    SeasonChanged {
        season: Season,
    },
    /// Une crue est prévue : hauteur attendue.
    FloodAnnounced {
        rise_cm: i32,
    },
    FloodStarted,
    FloodEnded,
    /// Au plus haut de la crue : bâtiments inondés, habitants évacués.
    FloodDamage {
        buildings: u32,
        evacuated: u32,
        cost_cents: i64,
    },
    DamBuilt {
        cost_cents: i64,
    },
    DamRemoved,
    PowerLineBuilt {
        cost_cents: i64,
    },
    PowerLineRemoved,
    ServiceBuilt {
        kind: ServiceKind,
        cost_cents: i64,
    },
    ServiceRemoved {
        kind: ServiceKind,
    },
    /// Module construit sur un service.
    ModuleBuilt {
        kind: ServiceKind,
        module: crate::module::ServiceModule,
        cost_cents: i64,
    },
    /// Module démoli : `refund_cents` rendus.
    ModuleRemoved {
        kind: ServiceKind,
        module: crate::module::ServiceModule,
        refund_cents: i64,
    },
    /// Des chantiers de route se sont achevés : les routes sont ouvertes.
    RoadsOpened {
        count: u32,
    },
    /// Amélioration de l'arbre achetée.
    UpgradeDeveloped {
        upgrade: crate::progression::Upgrade,
        points: u32,
    },
    BusStopBuilt {
        id: u32,
        cost_cents: i64,
    },
    /// Arrêt retiré, et les lignes qui n'avaient plus deux arrêts.
    BusStopRemoved {
        lines_removed: u32,
    },
    LineCreated {
        id: u32,
    },
    LineChanged {
        id: u32,
    },
    LineRemoved,
    TaxiStandBuilt {
        id: u32,
        cost_cents: i64,
    },
    TaxiFareChanged {
        km_cents: u16,
    },
    CoachesChanged {
        station: u32,
    },
    TramTracksChanged {
        segment: SegmentId,
        on: bool,
        cost_cents: i64,
    },
    TramStopBuilt {
        id: u32,
        cost_cents: i64,
    },
    RailBuilt {
        length_m: Fixed,
        elevated: bool,
        cost_cents: i64,
        /// Bâtiments démolis sous la voie.
        demolished: u32,
    },
    RailRemoved {
        length_m: Fixed,
    },
    TrainsChanged {
        station: u32,
    },
    MetroBuilt {
        length_m: Fixed,
        level: crate::rail::TrackLevel,
        cost_cents: i64,
        /// Bâtiments démolis sous la voie (au sol ou en viaduc).
        demolished: u32,
    },
    MetroRemoved {
        length_m: Fixed,
    },
    FerryPierBuilt {
        id: u32,
        cost_cents: i64,
    },
    ShipsChanged {
        port: u32,
    },
    FlightsChanged {
        airport: u32,
    },
    FreightChanged {
        terminal: u32,
    },
}

/// Réseau de voies visé : trains ou métro.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Net {
    Train,
    Metro,
}

/// Bout d'une pose de voie.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RailEnd {
    Node(u32),
    /// Sur un tronçon, coupé au paramètre donné.
    Split(u32, Fixed, Point),
    New(Point),
}

/// Ce que donnerait une pose de voie.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RailPlan {
    pub curve: BezierCubic,
    pub length_m: Fixed,
    pub cost_cents: i64,
    /// Passages à niveau créés.
    pub crossings: u32,
    pub elevated: bool,
    pub level: crate::rail::TrackLevel,
}

/// Ce qu'un tick a produit. `tick` est le tick **exécuté** (pas le suivant).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TickReport {
    pub tick: Tick,
    pub events: Vec<SimEvent>,
}

impl TickReport {
    pub fn rejects(&self) -> impl Iterator<Item = &CommandError> {
        self.events.iter().filter_map(|e| match e {
            SimEvent::CommandRejected { error } => Some(error),
            _ => None,
        })
    }

    #[must_use]
    pub fn built(&self) -> u32 {
        self.events.iter().filter(|e| matches!(e, SimEvent::BuildingBuilt { .. })).count() as u32
    }
}

/// État complet de la ville.
#[derive(Clone, Debug)]
pub struct World {
    tick: Tick,
    config: SimConfig,
    calendar: Calendar,
    rng: Pcg32,

    terrain: Terrain,
    /// Surface naturelle des rivières en pente, par tuile ; vide sans elles.
    natural_water: Vec<i32>,
    /// Surface au repos sans relief modifié : rivières et retenues.
    resting_water: Vec<i32>,
    /// Surface au repos sur le relief actuel.
    calm_water: Vec<i32>,
    /// Surface à la pire crue, calculée à la première demande.
    flood_risk: std::sync::OnceLock<Vec<i32>>,
    /// Sol, crête des barrages comprise (cm).
    water_ground: Vec<i32>,
    /// Tuiles que les crues élèvent (tuile, part Q16).
    flood_sources: Vec<(u32, i32)>,
    /// Hauteur actuelle de la crue (cm).
    flood_rise_cm: i32,
    dams: Vec<Dam>,
    next_dam: u32,
    services: Vec<Service>,
    next_service: u32,
    power_lines: Vec<PowerLine>,
    next_power_line: u32,
    /// Tuiles couvertes par un service.
    service_tiles: HashSet<u32>,
    /// Change quand la surface de l'eau change.
    water_revision: u32,
    /// Change à chaque modification du relief (le rendu sait quoi refaire).
    terrain_revision: u32,
    /// Gestes annulables.
    history: History,
    /// Revêtement peint par tuile.
    paint: Grid<Option<Surface>>,
    paint_revision: u32,
    /// Générateur du relief, si la carte en vient : il prolonge le terrain
    /// au-delà de la zone jouable (décor jusqu'à l'horizon). `None` pour un
    /// terrain fourni à la main (tests, scénarios plats).
    worldgen: Option<WorldGen>,
    /// Parcelles possédées ; `None` : toute la carte.
    territory: Option<Territory>,
    climate: Option<Climate>,
    resources: Option<Resources>,
    zoning: Zoning,
    roads: RoadNetwork,
    road_access: Vec<bool>,
    road_access_dirty: bool,
    /// Parcelles à redécouper (règles 26), et révision du zonage découpé.
    parcels_dirty: bool,
    parcels_zoning: u32,
    /// Prochaine fin de chantier routier (évite un balayage par tick).
    next_road_opening: Option<Tick>,
    /// Journal des commandes `(tick, commande)` : sauvegarde par rejeu.
    journal: Vec<(u64, Command)>,
    /// Version des règles (`RULES`) : une partie ancienne se rejoue avec
    /// les siennes.
    rules: u32,

    buildings: Buildings,
    land_value: LandValueLayer,

    census: Census,
    demand: Demand,
    treasury: Treasury,

    commands: VecDeque<Command>,
    /// Tuiles candidates à la construction, par zone développable, dans l'ordre
    /// des indices : zonées, libres, desservies et constructibles au moment de
    /// la reconstruction. `grow` les consomme via `growth_cursor` et revalide
    /// chaque entrée (une entrée périmée est sautée une seule fois).
    ///
    /// Pourquoi : l'ancien curseur balayait la grille jusqu'à `tile_count`
    /// tuiles par zone et par tick dès qu'une zone était saturée, soit un coût
    /// de tick proportionnel à la carte. La reconstruction reste O(carte), mais
    /// seulement quand le zonage, une démolition ou la desserte changent.
    growth_candidates: [Vec<u32>; 3],
    growth_candidates_dirty: bool,
    /// Parcelles alignées sur les routes (reconstruites avec la desserte).
    lots: crate::lots::LotLayer,
    /// Trajets domicile → travail et charge des routes.
    traffic: crate::traffic::Traffic,
    /// Saturation des routes par tuile (vue « Trafic »).
    traffic_tiles: Grid<Fixed>,
    /// Marques du profil en travers par tuile (règles 33), refaites avec la
    /// charge du trafic.
    road_marks: Grid<u8>,
    walk_tiles: Grid<Fixed>,
    growth_cursor: [usize; 3],
    /// Prochain emplacement examiné pour la montée de niveau (règles 27).
    level_cursor: usize,
    population_cursor: usize,
    events: Vec<SimEvent>,
    /// Bilan électrique (règles [`POWER_RULES`] et plus).
    power: crate::power::PowerGrid,
    /// Bilan de l'eau et des égouts (règles [`WATER_RULES`] et plus).
    water: crate::waterworks::WaterGrid,
    garbage: crate::garbage::Garbage,
    health: crate::health::Health,
    police: crate::police::Police,
    /// Usure des routes et dépôts d'entretien (règles 37).
    road_wear: crate::wear::RoadWear,
    fire: crate::fire::Fire,
    /// Sorties d'hélicoptère récentes (règles 41).
    sorties: crate::heli::Sorties,
    education: crate::education::Education,
    /// Paliers (règles [`PROGRESSION_RULES`] et plus, si activés).
    progression: crate::progression::Progression,
    /// Pollution (règles [`POLLUTION_RULES`] et plus).
    pollution: crate::pollution::Pollution,
    /// Arrêts et lignes de bus (règles [`TRANSIT_RULES`] et plus).
    transit: crate::transit::Transit,
    /// Voies ferrées et trains de l'extérieur (règles 18 et plus).
    rails: crate::rail::RailNetwork,
    intercity: crate::rail::Intercity,
    /// Bateaux (règles 20 et plus) : eau navigable (calculée à la première
    /// demande), sa révision, quais des ports, navires vers l'extérieur.
    water_map: std::sync::OnceLock<crate::ferry::WaterMap>,
    water_key: u32,
    /// Révision des voies ferrées vue par l'eau navigable (règles 23 et
    /// plus : les ponts ferroviaires la coupent).
    water_rails: u32,
    ports: Vec<crate::ferry::Dock>,
    seaways: crate::ferry::Seaways,
    /// Vols des aéroports vers l'extérieur (règles 21 et plus).
    airways: crate::air::Airways,
    /// Terminaux de fret (règles 22 et plus).
    freight: crate::freight::Freight,
    /// Voies de métro (règles 19 et plus).
    metro: crate::rail::RailNetwork,
}

/// Version des règles de la simulation. À augmenter quand une commande
/// donne un autre résultat qu'avant, en gardant l'ancien comportement pour
/// les versions passées.
///
/// 1. Version d'origine.
/// 2. Services : une autoroute plus proche ne masque plus la rue ; les
///    routes et ronds-points ne mordent plus que de 25 cm (et non 1 m) sur
///    une parcelle de service.
/// 3. Trafic : une part des actifs va travailler à pied (choix du mode).
/// 4. Électricité : les centrales alimentent les bâtiments par les routes ;
///    sans courant, un logement n'accueille plus personne et le bonheur
///    baisse ; les centrales ont un entretien mensuel.
/// 5. Eau et égouts : captages et évacuation par les routes ; sans eau, un
///    logement n'accueille plus personne ; sans eau, sans égouts ou avec une
///    eau polluée, le bonheur baisse ; station de pompage et sortie d'égout
///    au bord de l'eau ; entretien mensuel.
/// 6. Pollution : air (sous le vent, lavé par la pluie), sol (cumulé chaque
///    mois) et bruit ; le bonheur et la valeur foncière baissent avec
///    l'exposition ; un sol pollué gâte les terres fertiles et la nappe.
/// 7. Haute tension : lignes posées à la main entre quartiers, centrales et
///    bord de la carte ; postes de transformation bornés ; batteries ; achat
///    et vente d'électricité à l'extérieur.
/// 8. Déchets : chaque bâtiment en produit ; décharges, incinération et
///    recyclage les ramassent par la route dans la limite de leurs bennes ;
///    un logement qui déborde rend ses habitants moins heureux.
/// 9. Santé : maladies (pollution, eau polluée, déchets), soins par les
///    cliniques et hôpitaux ; décès, cimetières et crématoriums.
/// 10. Police : délits (malheur, chômage), patrouilles par la route,
///     cellules et prisons ; un quartier peu sûr rend moins heureux.
/// 11. Incendies : départs de feu (genre, taille, météo), propagation,
///     casernes et camions par la route ; un bâtiment brûlé est détruit.
/// 12. Éducation : élèves par logement, écoles à places, inscription par la
///     route ; un enfant sans école rend moins heureux ; le niveau d'études
///     donne des emplois qualifiés (plus d'impôts).
/// 13. Paliers : points d'expansion, primes, permis de parcelles, routes,
///     services et outils débloqués palier après palier.
/// 14. Arbre de développement : points par palier, nœuds à acheter.
/// 15. Bus : arrêts, lignes, dépôts ; une part des actifs prend le bus ;
///     billets et entretien au budget ; amélioration « bus articulés ».
/// 16. Taxis et cars : stations et dépôts de taxis, centrale ; cars des
///     gares routières vers l'extérieur ; visiteurs pour le commerce.
/// 17. Tram : rails posés sur les rues, avenues et boulevards, arrêts et
///     lignes de tram, rames des dépôts de tram.
/// 18. Train : voies ferrées au sol ou en viaduc, aiguillages, passages à
///     niveau ; gares, lignes de train de ville, trains de l'extérieur.
/// 19. Métro : voies en tunnel, au sol ou en viaduc, rampes ; quais sous
///     les stations de métro, lignes de métro, rames des stations.
/// 20. Bateaux : ports de voyageurs, embarcadères, lignes de ferry sur
///     l'eau navigable, navires vers l'extérieur ; marinas (loyers,
///     visiteurs, valeur foncière).
/// 21. Avions : aérodromes et aéroports (pistes le long de la rue), zones
///     d'approche qui limitent la hauteur des bâtiments neufs, bruit des
///     pistes, vols vers l'extérieur (voyageurs, visiteurs).
/// 22. Fret : marchandises produites par l'industrie, vendues par le
///     commerce ; gare de fret, port de fret et terminal de fret aérien,
///     camions par la route ; effets sur la demande, frais de manutention.
/// 23. Ponts et bateaux : un pont ferroviaire au-dessus de l'eau barre le
///     passage des bateaux (ferries, navires, porte-conteneurs) ; sous un
///     pont routier, une travée levante s'ouvre devant eux.
/// 24. Autoroute de bord à bord : les grandes cartes neuves reçoivent une
///     autoroute à chaussées séparées qui traverse toute la carte, avec un
///     échangeur en trèfle à l'entrée de la ville et des losanges plus loin.
/// 25. Routes ouvertes dès la pose, sans chantier (comme dans les autres
///     city-builders) ; les bâtiments gardent le leur.
/// 26. Parcelles découpées d'après le zonage : une à quatre cases de façade,
///     un fond qui va jusqu'à la voisine ; une parcelle bâtie ne bouge plus.
///     Une zone en forme libre touche toujours une rue, et s'y colle.
/// 27. Montée de niveau : un bâtiment livré depuis deux jours, demandé par
///     la ville, alimenté en courant et en eau, plein s'il loge, sur un
///     terrain qui a pris de la valeur, monte d'un niveau (trois au plus) ;
///     il se surélève sans changer de nature, ses occupants restent pendant
///     les travaux.
/// 28. Routes annulables : poser, démolir ou remplacer une route est un geste
///     que Ctrl+Z défait, sauf si un bâtiment s'est construit depuis au bord
///     d'une route neuve. Une route peut changer de type sans être démolie ;
///     un quadrillage est un seul geste.
/// 29. Hauteur voulue : une route se pose en viaduc, en tranchée ou en
///     tunnel ; elle croise sans carrefour une route d'une autre hauteur
///     (5 m d'écart) et, hors du sol, ne dessert pas les parcelles.
/// 30. Échangeurs posables : un trèfle, un losange ou un demi-trèfle se
///     pose sur une autoroute en un seul geste (`BuildRoads`) ; une
///     bretelle se branche au milieu d'une chaussée d'autoroute ou d'une
///     rue en la coupant.
/// 31. Voies d'accélération et de décélération : on entre sur une route de
///     la classe autoroute (chaussée ou bretelle) sans pénalité de
///     carrefour.
/// 32. Profil en travers : une route peut porter stationnement, arbres,
///     trottoirs larges, piste cyclable, voie de bus, murs antibruit, ou
///     être une ruelle ; son emprise s'élargit d'autant. Avant, ces
///     éléments sont ignorés.
/// 33. Effets du profil en travers : le stationnement freine la rue
///     (−10 km/h) et monte la valeur du sol des commerces voisins ; une voie
///     de bus ôte une voie par sens aux voitures et épargne aux bus l'attente
///     aux carrefours ; une piste cyclable fait passer à vélo jusqu'à 30 %
///     des trajets courts (4 km) ; les arbres ôtent un quart du bruit et
///     montent la valeur du sol ; un mur antibruit ne laisse passer qu'un
///     quart du bruit de l'autoroute.
/// 34. Carrefours réglables : régime voulu par carrefour (feux, stop
///     partout, priorité à l'axe, ou comme avant) et passages piétons ;
///     l'itinéraire compte l'attente à chaque entrée selon son régime et la
///     charge (et plus de pénalité aux nœuds de simple continuité).
/// 35. Voies de tourne et interdictions : tourner à gauche attend un trou
///     dans le trafic d'en face (moins depuis une voie de tourne) ; sans
///     voie de tourne, ceux qui tournent bloquent l'entrée ; un carrefour
///     peut interdire de tourner à gauche ; plus de demi-tour ailleurs qu'au
///     bout d'une impasse. L'itinéraire suit les tronçons, plus les nœuds.
/// 36. Économie des routes : la pose se paie au mètre selon le type
///     (triplé en pont, quadruplé en tunnel), l'annulation la rend, et
///     l'entretien du mois se compte au mètre (1 % du prix) au lieu d'un
///     forfait par segment.
/// 37. Usure des routes : chaque segment s'use avec l'âge et le trafic,
///     ralentit à partir de mi-usure ; les dépôts d'entretien des routes
///     réparent les plus usés à leur portée.
/// 38. Modules des services : ailes, garages, cellules, fours à acheter sur
///     un service posé ; ils augmentent places, débits et flottes et
///     ajoutent de l'entretien ; démolis, ils rendent une part de leur prix
///     selon leur âge.
/// 39. Modules des réseaux et des transports : pompes, bassins, cuves,
///     conteneurs de batteries, filtres des centrales, remises des dépôts,
///     garages d'engins.
/// 40. Extensions de parcelle : nouveau carré du cimetière, nouvelle alvéole
///     de la décharge, champ solaire supplémentaire, aile de détention de la
///     prison ; emprise accolée au fond ou sur un côté, mise à plat.
/// 41. Hélicoptères : hélistation achetable (police, caserne) ; largages
///     sur les feux, évacuations sanitaires et affaires hors de portée de
///     la route, à vol d'oiseau.
/// 42. Ronds-points raccordés : posé sur un carrefour ou sur une route, le
///     rond-point coupe les routes qui croisent son anneau, retire leurs
///     bouts intérieurs et s'y raccorde ; rayon libre (8 à 48 m), une à
///     trois voies, îlot au choix.
pub const RULES: u32 = 42;

/// Premières règles où les routes s'annulent et se remplacent.
pub const ROAD_UNDO_RULES: u32 = 28;

/// Premières règles où une route se pose à la hauteur voulue.
pub const ELEVATION_RULES: u32 = 29;

/// Premières règles où une bretelle coupe une chaussée d'autoroute pour
/// s'y brancher (échangeurs posables).
pub const INTERCHANGE_RULES: u32 = 30;

/// Premières règles où l'on s'insère sur une autoroute sans s'arrêter.
pub const FREE_MERGE_RULES: u32 = 31;

/// Premières règles où une route porte des éléments de profil en travers
/// (`RoadFeatures`).
pub const PROFILE_RULES: u32 = 32;

/// Premières règles où les routes s'usent.
pub const WEAR_RULES: u32 = 37;

/// Premières règles des modules de services.
pub const MODULE_RULES: u32 = 38;

/// Premières règles des modules des réseaux et des transports.
pub const NETWORK_MODULE_RULES: u32 = 39;

/// Premières règles des extensions de parcelle.
pub const EXTENSION_RULES: u32 = 40;

/// Premières règles des hélicoptères des services.
pub const HELICOPTER_RULES: u32 = 41;

/// Premières règles des ronds-points raccordés au réseau.
pub const ROUNDABOUT_RULES: u32 = 42;

/// Premières règles où les routes se paient au mètre.
pub const ROAD_PRICE_RULES: u32 = 36;

/// Pont, tunnel : multiplicateur du prix au mètre (règles 36).
pub const BRIDGE_PRICE_FACTOR: i64 = 3;
pub const TUNNEL_PRICE_FACTOR: i64 = 4;
/// Entretien du mois : le prix de la route divisé par ce nombre.
pub const ROAD_UPKEEP_DIVISOR: i64 = 100;
/// Hauteur voulue (m) à partir de laquelle une route est un pont ou un
/// tunnel pour le prix.
const STRUCTURE_PRICE_M: i32 = 4;

/// Premières règles des voies de tourne et des interdictions de tourner.
pub const TURN_RULES: u32 = 35;

/// Premières règles où les carrefours se règlent.
pub const JUNCTION_RULES: u32 = 34;

/// Premières règles où le profil en travers agit sur la ville.
pub const PROFILE_EFFECT_RULES: u32 = 33;

/// Premières règles où les bâtiments montent de niveau.
pub const LEVEL_RULES: u32 = 27;

/// Niveau le plus haut.
pub const MAX_LEVEL: u8 = 3;

/// Bâtiments examinés par tick pour la montée de niveau.
const LEVEL_SCAN: usize = 8;

/// Âge minimal d'un bâtiment (ou de sa dernière surélévation) avant de monter.
const LEVEL_AGE_DAYS: u64 = 2;

/// Valeur foncière minimale (‰) pour atteindre le niveau 2, puis 3.
const LEVEL_LAND_PERMILLE: [u16; 2] = [450, 600];

/// Densité visée (dixièmes) au niveau 2, puis 3, par rapport à un bâtiment
/// neuf sur le même terrain.
const LEVEL_DENSITY_TENTHS: [u32; 2] = [13, 16];

/// Premières règles avec des parcelles de tailles variées.
pub const PARCEL_RULES: u32 = 26;

/// Première version des règles où l'électricité compte.
pub const POWER_RULES: u32 = 4;

/// Première version des règles où l'eau et les égouts comptent.
pub const WATER_RULES: u32 = 5;

/// Première version des règles où la pollution compte.
pub const POLLUTION_RULES: u32 = 6;

/// Première version des règles où la haute tension, les batteries et les
/// échanges avec l'extérieur comptent.
pub const TRANSMISSION_RULES: u32 = 7;

/// Première version des règles où les déchets comptent.
pub const GARBAGE_RULES: u32 = 8;

/// Première version des règles où la santé et les décès comptent.
pub const HEALTH_RULES: u32 = 9;

/// Première version des règles où la criminalité et la police comptent.
pub const POLICE_RULES: u32 = 10;

/// Première version des règles où les incendies comptent.
pub const FIRE_RULES: u32 = 11;

/// Première version des règles où l'éducation compte.
pub const EDUCATION_RULES: u32 = 12;

/// Première version des règles où les paliers débloquent le jeu.
pub const PROGRESSION_RULES: u32 = 13;

/// Première version des règles où l'arbre de développement compte.
pub const DEVELOPMENT_RULES: u32 = 14;

/// Première version des règles où les bus (arrêts, lignes) comptent.
pub const TRANSIT_RULES: u32 = 15;

/// Première version des règles où les taxis et les cars comptent.
pub const TAXI_RULES: u32 = 16;

/// Première version des règles où les trams comptent.
pub const TRAM_RULES: u32 = 17;

/// Première version des règles où les trains comptent.
pub const RAIL_RULES: u32 = 18;

/// Première version des règles où le métro compte.
pub const METRO_RULES: u32 = 19;

/// Première version des règles où les bateaux (ports, ferries, marinas)
/// comptent.
pub const FERRY_RULES: u32 = 20;

/// Première version des règles où les avions (aéroports, vols) comptent.
pub const AIR_RULES: u32 = 21;

/// Première version des règles où le fret (marchandises, terminaux)
/// compte.
pub const FREIGHT_RULES: u32 = 22;

/// Première version des règles où les ponts ferroviaires barrent l'eau
/// navigable (les ponts routiers ont une travée levante).
pub const BRIDGE_RULES: u32 = 23;

/// Règles 24 : l'autoroute des grandes cartes traverse toute la carte, à
/// chaussées séparées, avec un échangeur en trèfle et des losanges.
pub const HIGHWAY_RULES: u32 = 24;

/// Règles 25 : une route posée est ouverte tout de suite (plus de chantier).
pub const INSTANT_ROADS_RULES: u32 = 25;

impl World {
    /// Construit une ville vide sur un terrain donné.
    ///
    /// Le census et la demande sont amorcés ici : le `demand` du premier tick
    /// est déjà significatif, sinon la ville perdrait un tick à ne rien faire.
    #[must_use]
    pub fn new(config: SimConfig, seed: u64, terrain: Terrain) -> Self {
        let (width, height) = (terrain.width(), terrain.height());
        // Budgets dérivés de l'échelle : sur une carte 2048² (4,2 M de tuiles),
        // 4 096 tuiles/tick mettraient 51 s à rafraîchir la valeur foncière.
        // On vise un balayage complet en ~40 s à 20 Hz, sans jamais bloquer un
        // tick (plafond dur de 65 536 tuiles).
        let tiles = (width as usize) * (height as usize);
        let config = SimConfig {
            land_value_budget_per_tick: config.land_value_budget_per_tick.max(tiles / 400).min(65_536),
            population_budget_per_tick: config.population_budget_per_tick.max(tiles / 400).min(32_768),
            ..config
        };
        let zoning = Zoning::new(width, height);
        let land_value = LandValueLayer::new(width, height, config.land_value);
        let buildings = Buildings::new(terrain.tile_count());
        let census = Census::recompute(&buildings, config.labor_participation, Fixed::HALF, config.happiness_smoothing);
        let demand = demand::compute(&census, &config.demand);
        let treasury = Treasury::new(&config.budget);
        let road_access = vec![false; terrain.tile_count()];
        let calendar = Calendar::new(config.ticks_per_day, config.days_per_month);

        Self {
            tick: Tick::ZERO,
            config,
            calendar,
            rng: Pcg32::new(seed, 0),
            terrain,
            natural_water: Vec::new(),
            resting_water: Vec::new(),
            calm_water: Vec::new(),
            flood_risk: std::sync::OnceLock::new(),
            water_ground: Vec::new(),
            flood_sources: Vec::new(),
            flood_rise_cm: 0,
            dams: Vec::new(),
            services: Vec::new(),
            next_service: 0,
            power_lines: Vec::new(),
            next_power_line: 0,
            service_tiles: HashSet::new(),
            next_dam: 0,
            water_revision: 0,
            terrain_revision: 0,
            history: History::default(),
            paint: crate::paint::blank(width, height),
            paint_revision: 0,
            worldgen: None,
            territory: None,
            climate: None,
            resources: None,
            zoning,
            roads: {
                let mut roads = RoadNetwork::new();
                roads.set_free_merges(RULES >= FREE_MERGE_RULES);
                roads.set_profile_effects(RULES >= PROFILE_EFFECT_RULES);
                roads.set_junction_controls(RULES >= JUNCTION_RULES);
                roads.set_turn_rules(RULES >= TURN_RULES);
                roads.set_wear_rules(RULES >= WEAR_RULES);
                roads
            },
            road_access,
            road_access_dirty: false,
            parcels_dirty: false,
            parcels_zoning: 0,
            next_road_opening: None,
            journal: Vec::new(),
            rules: RULES,
            buildings,
            land_value,
            census,
            demand,
            treasury,
            commands: VecDeque::new(),
            growth_candidates: [Vec::new(), Vec::new(), Vec::new()],
            growth_candidates_dirty: false,
            lots: crate::lots::LotLayer::default(),
            traffic: crate::traffic::Traffic::default(),
            traffic_tiles: Grid::new_filled(width, height, Fixed::ZERO),
            road_marks: Grid::new_filled(width, height, 0),
            walk_tiles: Grid::new_filled(width, height, Fixed::ZERO),
            growth_cursor: [0; 3],
            level_cursor: 0,
            population_cursor: 0,
            events: Vec::new(),
            power: crate::power::PowerGrid::default(),
            water: crate::waterworks::WaterGrid::default(),
            garbage: crate::garbage::Garbage::default(),
            health: crate::health::Health::default(),
            police: crate::police::Police::default(),
            road_wear: crate::wear::RoadWear::default(),
            fire: crate::fire::Fire::default(),
            sorties: crate::heli::Sorties::default(),
            education: crate::education::Education::default(),
            progression: crate::progression::Progression::default(),
            pollution: crate::pollution::Pollution::default(),
            transit: crate::transit::Transit::default(),
            rails: crate::rail::RailNetwork::default(),
            intercity: crate::rail::Intercity::default(),
            water_map: std::sync::OnceLock::new(),
            water_key: 0,
            water_rails: 0,
            ports: Vec::new(),
            seaways: crate::ferry::Seaways::default(),
            airways: crate::air::Airways::default(),
            freight: crate::freight::Freight::default(),
            metro: crate::rail::RailNetwork::default(),
        }
    }

    // ----------------------------------------------------------------- accès

    /// Monde dont le relief est généré : la zone jouable `width × height`
    /// tuiles est un échantillonnage de `WorldGen`, qui reste disponible pour
    /// prolonger le paysage au-delà (`World::worldgen`).
    #[must_use]
    pub fn generated(config: SimConfig, seed: u64, params: WorldGenParams, width: u32, height: u32) -> Self {
        let tile = config.tile_size_m;
        let generator = WorldGen::new(params, i64::from(width) * i64::from(tile), i64::from(height) * i64::from(tile));
        let terrain = generator.terrain(width.max(1), height.max(1), tile).unwrap_or_else(|_| Terrain::flat(width.max(1), height.max(1)));
        let mut world = Self::new(config, seed, terrain);
        world.worldgen = Some(generator);
        world.natural_water = world.natural_levels().unwrap_or_default();
        world.flood_sources = world.flood_sources(&world.natural_water);
        world.settle_water();
        world.climate = params.climate.map(|p| Climate::new(p, params.seed));
        world.resources = params.resources.map(|p| {
            let terrain = &world.terrain;
            Resources::generate(p, params.seed, terrain.heights(), tile, |t| terrain.water_level_cm(t).is_some())
        });
        world
    }

    #[must_use]
    pub const fn worldgen(&self) -> Option<&WorldGen> {
        self.worldgen.as_ref()
    }

    /// Territoire de la ville, s'il y en a un.
    #[must_use]
    pub const fn territory(&self) -> Option<&Territory> {
        self.territory.as_ref()
    }

    /// Territoire de départ (scénarios).
    pub fn set_territory(&mut self, territory: Territory) {
        self.territory = Some(territory);
    }

    /// Active ou coupe les chantiers routiers pour les routes tracées ensuite
    /// (scénarios : réseau initial livré ouvert, puis chantiers en jeu).
    pub fn set_road_construction(&mut self, enabled: bool) {
        self.config.road_construction = enabled;
    }

    #[must_use]
    pub const fn current_tick(&self) -> Tick {
        self.tick
    }

    #[must_use]
    pub const fn config(&self) -> &SimConfig {
        &self.config
    }

    #[must_use]
    pub const fn calendar(&self) -> &Calendar {
        &self.calendar
    }

    #[must_use]
    pub const fn terrain(&self) -> &Terrain {
        &self.terrain
    }

    /// Numéro de version du relief.
    #[must_use]
    pub const fn terrain_revision(&self) -> u32 {
        self.terrain_revision
    }

    /// Barrages de la ville.
    #[must_use]
    pub fn dams(&self) -> &[Dam] {
        &self.dams
    }

    /// Services de la ville.
    #[must_use]
    pub fn services(&self) -> &[Service] {
        &self.services
    }

    /// La tuile est-elle sous un service ?
    #[must_use]
    pub fn service_tile(&self, tile: TileId) -> bool {
        self.service_tiles.contains(&tile.raw())
    }

    /// Hauteur de la crue en cours (cm), 0 en temps normal.
    #[must_use]
    pub const fn flood_rise_cm(&self) -> i32 {
        self.flood_rise_cm
    }

    /// Cette carte a-t-elle des rivières en pente, donc des crues ?
    #[must_use]
    pub fn has_rivers(&self) -> bool {
        !self.natural_water.is_empty()
    }

    fn worst_water(&self) -> &[i32] {
        self.flood_risk.get_or_init(|| {
            let worst = water::WORST_RISE_CM * (100 - flood_cut_percent(&self.dams)) / 100;
            water::spread(&self.water_ground, self.terrain.width() as usize, &self.flood_sources, &self.calm_water, worst)
        })
    }

    pub(crate) fn resting_water(&self) -> &[i32] {
        &self.resting_water
    }

    /// Numéro de version de la surface de l'eau.
    #[must_use]
    pub const fn water_revision(&self) -> u32 {
        self.water_revision
    }

    /// Gestes annulables.
    #[must_use]
    pub const fn history(&self) -> &History {
        &self.history
    }

    #[must_use]
    pub const fn zoning(&self) -> &Zoning {
        &self.zoning
    }

    #[must_use]
    pub const fn roads(&self) -> &RoadNetwork {
        &self.roads
    }

    #[must_use]
    pub const fn buildings(&self) -> &Buildings {
        &self.buildings
    }

    /// Trajets et charge des routes.
    #[must_use]
    pub const fn traffic(&self) -> &crate::traffic::Traffic {
        &self.traffic
    }

    /// Parcelles alignées sur les routes.
    #[must_use]
    pub const fn lots(&self) -> &crate::lots::LotLayer {
        &self.lots
    }

    #[must_use]
    pub const fn land_value(&self) -> &LandValueLayer {
        &self.land_value
    }

    #[must_use]
    pub const fn census(&self) -> &Census {
        &self.census
    }

    #[must_use]
    pub const fn demand(&self) -> &Demand {
        &self.demand
    }

    /// Budget du mois en cours si la ville restait telle qu'elle est.
    #[must_use]
    pub fn budget_estimate(&self) -> crate::economy::BudgetBreakdown {
        self.treasury.estimate(&self.census, self.flat_rate_segments(), self.buildings.live_count(), self.nature_budget(), &self.config.budget)
    }

    /// Segments à l'entretien forfaitaire (avant les règles 36).
    fn flat_rate_segments(&self) -> u32 {
        if self.road_prices_on() { 0 } else { self.roads.live_segments() }
    }

    /// Les routes se paient-elles au mètre (règles 36) ?
    #[must_use]
    pub const fn road_prices_on(&self) -> bool {
        self.rules >= ROAD_PRICE_RULES
    }

    /// Prix d'une route (centimes, règles 36) : le prix au mètre du type,
    /// multiplié là où elle passe en pont (hauteur voulue, ou au-dessus de
    /// l'eau) ou en tunnel. Huit points le long de la courbe en décident.
    #[must_use]
    pub fn road_price_cents(&self, curve: BezierCubic, length_m: Fixed, spec: RoadSpec, elevation: [Fixed; 2]) -> i64 {
        const SAMPLES: i64 = 8;
        let tile = i64::from(self.config.tile_size_m.max(1));
        let high = Fixed::from_int(STRUCTURE_PRICE_M);
        let factors: i64 = (0..SAMPLES)
            .map(|k| {
                let t = Fixed::from_raw((2 * k + 1) * crate::fixed::ONE_RAW / (2 * SAMPLES));
                let e = elevation[0] + (elevation[1] - elevation[0]).mul(t);
                let p = curve.eval(t);
                let on_water = || self.water_at_tile(p.x.floor_to_int() as i64 / tile, p.y.floor_to_int() as i64 / tile).is_some();
                if e <= Fixed::ZERO - high {
                    TUNNEL_PRICE_FACTOR
                } else if e >= high || on_water() {
                    BRIDGE_PRICE_FACTOR
                } else {
                    1
                }
            })
            .sum();
        spec.cents_per_m().saturating_mul(i64::from(length_m.ceil_to_int().max(1))).saturating_mul(factors) / SAMPLES
    }

    /// Prix d'un segment du réseau (hauteur voulue lue sur ses nœuds).
    fn segment_price_cents(&self, seg: &crate::road::RoadSegment) -> i64 {
        let elevation = |n: NodeId| self.roads.node(n).map_or(Fixed::ZERO, |n| n.elevation);
        self.road_price_cents(seg.curve, seg.length_m, seg.spec, [elevation(seg.a), elevation(seg.b)])
    }

    /// Ce que coûte un geste sur les routes : la valeur des segments après,
    /// moins celle d'avant ; démolir ou déclasser ne rembourse rien.
    fn road_change_cents(&self, change: &crate::road::RoadChange) -> i64 {
        let value = |seg: &Option<crate::road::RoadSegment>| seg.as_ref().map_or(0, |s| self.segment_price_cents(s));
        change.segments.iter().map(|c| value(&c.after) - value(&c.before)).sum::<i64>().max(0)
    }

    /// Usure des segments qu'un geste a créés ou refaits (règles 37) : une
    /// route neuve ou d'un autre type est à neuf ; un morceau d'une route
    /// coupée garde l'usure de la route d'où il vient (même type, un bout
    /// commun).
    fn carry_wear(&mut self, change: &crate::road::RoadChange) {
        if !self.roads.wear_rules() {
            return;
        }
        let removed: Vec<(crate::road::RoadSegment, u32)> =
            change.segments.iter().filter(|c| c.after.is_none()).filter_map(|c| c.before.map(|s| (s, self.roads.wear_ppm(SegmentId::new(c.index))))).collect();
        for c in &change.segments {
            let Some(after) = &c.after else { continue };
            let wear = match &c.before {
                Some(before) if before.spec == after.spec => continue,
                Some(_) => 0,
                None => removed
                    .iter()
                    .filter(|(s, _)| s.spec == after.spec && [s.a, s.b].iter().any(|n| *n == after.a || *n == after.b))
                    .map(|(_, w)| *w)
                    .max()
                    .unwrap_or(0),
            };
            self.roads.set_wear_ppm(SegmentId::new(c.index), wear);
        }
    }

    /// Entretien des routes du mois au mètre (règles 36).
    fn road_upkeep_cents(&self) -> i64 {
        if !self.road_prices_on() {
            return 0;
        }
        self.roads.segments().map(|(_, s)| self.segment_price_cents(s)).sum::<i64>() / ROAD_UPKEEP_DIVISOR
    }

    /// Redevances des usines sur gisement et déneigement, pour un mois.
    fn nature_budget(&self) -> NatureBudget {
        let snow_clearing_cents = self.climate.map_or(0, |c| c.plow_cents(self.roads.live_segments(), self.config.days_per_month));
        let resource_income_cents = self.resources.as_ref().map_or(0, |_| self.buildings.iter().map(|(_, b)| self.royalty_cents(b)).sum());
        let power_upkeep: i64 = if self.rules >= POWER_RULES { self.services.iter().map(Service::power_upkeep_cents).sum() } else { 0 };
        let water_upkeep: i64 = if self.rules >= WATER_RULES { self.services.iter().map(Service::water_upkeep_cents).sum() } else { 0 };
        let line_upkeep: i64 = if self.rules >= TRANSMISSION_RULES { self.power_lines.iter().map(PowerLine::upkeep_cents).sum() } else { 0 };
        let garbage_upkeep: i64 = if self.rules >= GARBAGE_RULES { self.services.iter().map(|s| s.garbage_upkeep_cents()).sum() } else { 0 };
        let health_upkeep: i64 = if self.rules >= HEALTH_RULES { self.services.iter().map(|s| s.health_upkeep_cents()).sum() } else { 0 };
        let police_upkeep: i64 = if self.rules >= POLICE_RULES { self.services.iter().map(|s| s.police_upkeep_cents()).sum() } else { 0 };
        let fire_upkeep: i64 = if self.rules >= FIRE_RULES { self.services.iter().map(|s| s.fire_upkeep_cents()).sum() } else { 0 };
        let education_upkeep: i64 = if self.rules >= EDUCATION_RULES { self.services.iter().map(|s| s.education_upkeep_cents()).sum() } else { 0 };
        let depot_upkeep: i64 = if self.wear_on() {
            self.services
                .iter()
                .filter(|s| s.kind == crate::service::ServiceKind::RoadMaintenance)
                .map(|s| s.module_upkeep_cents(crate::wear::DEPOT_UPKEEP_CENTS) + crate::wear::DEPOT_UPKEEP_CENTS)
                .sum::<i64>()
        } else {
            0
        };
        let service_upkeep_cents =
            power_upkeep + water_upkeep + line_upkeep + garbage_upkeep + health_upkeep + police_upkeep + fire_upkeep + education_upkeep + depot_upkeep;
        let (transit_fares_cents, transit_upkeep_cents) = if self.transit_on() { self.transit_month_cents() } else { (0, 0) };
        let (taxi_fares_cents, coach_fares_cents, taxi_upkeep_cents) = if self.taxis_on() { self.taxi_month_cents() } else { (0, 0, 0) };
        let (train_fares_cents, rail_upkeep_cents) = if self.rails_on() { self.rail_month_cents() } else { (0, 0) };
        let (ferry_fares_cents, marina_income_cents, ferry_upkeep_cents) = if self.ferries_on() { self.ferry_month_cents() } else { (0, 0, 0) };
        let (air_fares_cents, air_upkeep_cents) = if self.air_on() { self.air_month_cents() } else { (0, 0) };
        let (freight_fees_cents, freight_upkeep_cents) = if self.freight_on() { self.freight_month_cents() } else { (0, 0) };
        // Échanges : puissance moyenne du mois, au prix d'un mois entier.
        let (bought_kw, sold_kw) = if self.transmission_on() { self.power.month_trade_kw() } else { (0, 0) };
        let price = |kw: u64, cents: i64| (kw as i64).saturating_mul(cents) / 1_000;
        NatureBudget {
            resource_income_cents,
            snow_clearing_cents,
            service_upkeep_cents,
            power_sales_cents: price(sold_kw, crate::transmission::EXPORT_CENTS_PER_MW_MONTH),
            power_purchases_cents: price(bought_kw, crate::transmission::IMPORT_CENTS_PER_MW_MONTH),
            skilled_bonus_permille: if self.education_on() { self.education.skilled_bonus_permille() } else { 0 },
            transit_fares_cents,
            transit_upkeep_cents: transit_upkeep_cents
                + taxi_upkeep_cents
                + rail_upkeep_cents
                + if self.trams_on() { self.tram_upkeep_cents() } else { 0 }
                + if self.metro_on() { crate::metro::track_upkeep_cents(&self.metro) + self.transit.metro_upkeep_cents() } else { 0 }
                + ferry_upkeep_cents
                + air_upkeep_cents
                + freight_upkeep_cents
                + self.depot_module_upkeep_cents(),
            taxi_fares_cents,
            coach_fares_cents,
            train_fares_cents,
            ferry_fares_cents,
            marina_income_cents,
            air_fares_cents,
            freight_fees_cents,
            road_upkeep_cents: self.road_upkeep_cents(),
        }
    }

    /// Entretien des remises supplémentaires des dépôts de transport
    /// (centimes par mois), compté avec les transports.
    fn depot_module_upkeep_cents(&self) -> i64 {
        use crate::transit as t;
        let on = |kind: ServiceKind| match kind {
            ServiceKind::BusDepot if self.transit_on() => Some(t::DEPOT_UPKEEP_CENTS),
            ServiceKind::TaxiDepot if self.taxis_on() => Some(t::TAXI_DEPOT_UPKEEP_CENTS),
            ServiceKind::TramDepot if self.trams_on() => Some(t::TRAM_DEPOT_UPKEEP_CENTS),
            _ => None,
        };
        self.services.iter().filter_map(|s| on(s.kind).map(|base| s.module_upkeep_cents(base))).sum()
    }

    /// Entretien mensuel des trams : dépôts, rames, arrêts, rails (centimes).
    fn tram_upkeep_cents(&self) -> i64 {
        let depots = self.services.iter().filter(|s| s.kind == ServiceKind::TramDepot).count() as u32;
        self.transit.tram_upkeep_cents(depots, self.roads.tram_track_m())
    }

    /// Taxis et cars pour un mois (centimes) : courses (aller et retour de
    /// l'heure de pointe, chaque jour), billets de car, entretien des
    /// taxis, des stations et des cars.
    fn taxi_month_cents(&self) -> (i64, i64, i64) {
        let days = self.config.days_per_month as i64;
        let taxis = self.traffic.taxi_fares_cents() as i64 * 2 * days;
        let coaches: i64 = self
            .coach_flows()
            .iter()
            .map(|f| i64::from(f.outbound + f.visitors) * days * i64::from(self.transit.coaches().settings(f.station).fare_cents))
            .sum();
        let upkeep = self.transit.taxi_upkeep_cents(self.traffic.busy_taxis()) + self.transit.coaches().upkeep_cents();
        (taxis, coaches, upkeep)
    }

    /// Voyageurs par jour des gares routières (règles 16 et plus).
    #[must_use]
    pub fn coach_flows(&self) -> Vec<crate::coach::CoachFlow> {
        if !self.taxis_on() {
            return Vec::new();
        }
        self.transit.coaches().flows(self.census.population, self.census.commercial_jobs)
    }

    /// Ce que les taxis et les cars demandent au recalcul des transports.
    fn taxi_inputs(&self) -> Option<crate::transit::TaxiInputs> {
        if !self.taxis_on() {
            return None;
        }
        let stations = self
            .services
            .iter()
            .filter(|s| s.kind == ServiceKind::BusStation)
            .map(|s| (s.id, crate::garbage::service_road(&self.roads, s).map(|(segment, _)| segment)))
            .collect();
        let tile = Fixed::from_int(self.config.tile_size_m);
        let map_m = (tile * Fixed::from_int(self.zoning.width() as i32), tile * Fixed::from_int(self.zoning.height() as i32));
        Some(crate::transit::TaxiInputs { dispatch: self.upgraded(crate::progression::Upgrade::TaxiDispatch), stations, map_m, trams: self.trams_on() })
    }

    /// Billets et entretien des bus pour un mois (centimes) : chaque
    /// voyageur de l'heure de pointe fait l'aller et le retour chaque jour.
    fn transit_month_cents(&self) -> (i64, i64) {
        let depots = self.services.iter().filter(|s| s.kind == ServiceKind::BusDepot).count() as u32;
        let days = self.config.days_per_month as i64;
        let fares = self.transit.lines().iter().enumerate().map(|(i, l)| i64::from(self.traffic.line_riders(i).0) * 2 * days * i64::from(l.fare_cents)).sum();
        (fares, self.transit.upkeep_cents(depots))
    }

    /// Voyageurs par mois de la ligne d'indice `index` (aller et retour).
    #[must_use]
    pub fn line_passengers_per_month(&self, index: usize) -> u64 {
        u64::from(self.traffic.line_riders(index).0) * 2 * self.config.days_per_month
    }

    /// Redevance mensuelle d'un bâtiment : une usine livrée, sur un gisement.
    #[must_use]
    pub fn royalty_cents(&self, building: &Building) -> i64 {
        if building.kind != BuildingKind::Factory || !building.complete {
            return 0;
        }
        self.industrial_resource(building.tile)
            .map_or(0, |(_, rich)| rich.mul(Fixed::from_int(building.capacity as i32)).raw() * ROYALTY_PER_JOB_CENTS / Fixed::ONE.raw())
    }

    /// Meilleure ressource exploitable par l'industrie sur une tuile.
    #[must_use]
    pub fn industrial_resource(&self, tile: TileId) -> Option<(Resource, Fixed)> {
        let (x, y) = self.zoning.grid().xy(tile)?;
        let resources = self.resources.as_ref()?;
        if !self.pollution_on() {
            return resources.best_industrial(x, y);
        }
        // Un sol pollué gâte les terres fertiles.
        let spoil = Fixed::ONE - self.pollution.ground_at(x, y);
        Resource::INDUSTRIAL
            .into_iter()
            .map(|r| (r, if r == Resource::Fertile { resources.richness(r, x, y).mul(spoil) } else { resources.richness(r, x, y) }))
            .filter(|(_, v)| *v > Fixed::ZERO)
            .max_by_key(|(_, v)| *v)
    }

    #[must_use]
    pub const fn resources(&self) -> Option<&Resources> {
        self.resources.as_ref()
    }

    /// Climat de la carte ; `None` : été perpétuel.
    #[must_use]
    pub const fn climate(&self) -> Option<&Climate> {
        self.climate.as_ref()
    }

    /// La vue a-t-elle quelque chose à montrer sur cette carte ?
    #[must_use]
    pub fn has_overlay(&self, overlay: Overlay) -> bool {
        match overlay {
            Overlay::FloodRisk => self.has_rivers(),
            Overlay::Electricity => self.power_on(),
            Overlay::Water | Overlay::Sewage => self.water_on(),
            Overlay::Garbage => self.garbage_on(),
            Overlay::Health => self.health_on(),
            Overlay::Crime => self.police_on(),
            Overlay::Fire => self.fire_on(),
            Overlay::Education => self.education_on(),
            Overlay::Transit => self.transit_on(),
            Overlay::Pollution | Overlay::GroundPollution | Overlay::Noise => self.pollution_on(),
            o if o.resource().is_some() => self.resources.is_some(),
            o => o.is_implemented(),
        }
    }

    #[must_use]
    pub const fn treasury(&self) -> &Treasury {
        &self.treasury
    }

    #[must_use]
    pub fn pending_commands(&self) -> usize {
        self.commands.len()
    }

    /// Flux RNG des systèmes (un seul flux tant qu'il n'y a qu'un consommateur).
    pub fn rng_mut(&mut self) -> &mut Pcg32 {
        &mut self.rng
    }

    // ------------------------------------------------------------ commandes

    /// Met une commande en file. Elle sera appliquée au **prochain** tick.
    ///
    /// Chaque commande est aussi inscrite au journal (avec le tick courant) :
    /// c'est ce qui permet de sauvegarder la partie et de la rejouer.
    pub fn queue(&mut self, command: Command) {
        self.journal.push((self.tick.raw(), command.clone()));
        self.commands.push_back(command);
    }

    /// Version des règles appliquées aux commandes.
    #[must_use]
    pub fn rules(&self) -> u32 {
        self.rules
    }

    /// Applique les règles d'une version passée (rejeu d'une sauvegarde).
    pub fn set_rules(&mut self, rules: u32) {
        self.rules = rules.clamp(1, RULES);
        self.roads.set_free_merges(self.rules >= FREE_MERGE_RULES);
        self.roads.set_profile_effects(self.rules >= PROFILE_EFFECT_RULES);
        self.roads.set_junction_controls(self.rules >= JUNCTION_RULES);
        self.roads.set_turn_rules(self.rules >= TURN_RULES);
        self.roads.set_wear_rules(self.rules >= WEAR_RULES);
    }

    /// Commandes reçues depuis la création du monde, avec leur tick.
    #[must_use]
    pub fn journal(&self) -> &[(u64, Command)] {
        &self.journal
    }

    // ------------------------------------------------------------ pipeline

    /// Exécute un tick complet et renvoie ses événements.
    pub fn tick(&mut self) -> TickReport {
        let executed = self.tick;
        self.events.clear();

        self.step_climate();
        if !self.commands.is_empty() {
            // Routes, services ou démolitions : le réseau électrique a pu changer.
            self.power.mark_dirty();
            self.water.mark_dirty();
            self.pollution.mark_dirty();
            self.garbage.mark_dirty();
            self.health.mark_dirty();
            self.police.mark_dirty();
            self.fire.mark_dirty();
            self.education.mark_dirty();
        }
        self.apply_commands();
        self.open_finished_roads();
        for id in self.buildings.complete_due(self.tick) {
            if let Some(building) = self.buildings.get(id) {
                self.events.push(SimEvent::BuildingCompleted { id, kind: building.kind });
                self.power.mark_dirty();
                self.water.mark_dirty();
            }
        }
        self.refresh_road_access();
        if self.transit_on() {
            self.roads.ensure_topology();
            let size = (self.zoning.width(), self.zoning.height(), self.config.tile_size_m);
            let taxis = self.taxi_inputs();
            self.refresh_transit(size, taxis.as_ref());
        }
        if self.rails_on() {
            let stations: Vec<u32> = self.services.iter().filter(|s| s.kind == ServiceKind::TrainStation).map(|s| s.id).collect();
            let map_m = self.map_m();
            self.intercity.refresh(&self.rails, &stations, map_m);
        }
        if self.bridges_on() && self.rails.revision() != self.water_rails {
            // Voies posées ou retirées : les ponts ferroviaires changent l'eau
            // navigable (avant les lignes de ferry et les navires).
            self.water_rails = self.rails.revision();
            self.water_changed();
        }
        if self.ferries_on() {
            let ports: Vec<(u32, Point)> = self.ports.iter().map(|p| (p.service, p.dock)).collect();
            let key = u64::from(self.water_key);
            let water = self.water_map.get_or_init(|| self.build_water_map());
            self.seaways.refresh(water, key, &ports);
        }
        if self.air_on() {
            let airports = self.airports();
            self.airways.refresh(&airports);
        }
        if self.freight_on() {
            self.refresh_freight();
        }

        let land_value_budget = self.config.land_value_budget_per_tick;
        // Marinas (règles 20 et plus) : plus de valeur autour d'elles.
        let marinas: Vec<Point> =
            if self.ferries_on() { self.services.iter().filter(|s| s.kind == ServiceKind::Marina).map(|s| s.plot.center).collect() } else { Vec::new() };
        let tile_m = self.config.tile_size_m;
        let grid = self.zoning.grid();
        // Rues plantées, stationnement devant les commerces (règles 33).
        let (marks, zoning) = (&self.road_marks, &self.zoning);
        let marked = marks.iter().any(|(_, m)| *m != 0);
        let street_bonus = |tile: TileId| {
            let m = marks.get(tile).copied().unwrap_or(0);
            let mut b = Fixed::ZERO;
            if m & crate::road::marks::TREES != 0 {
                b += Fixed::from_permille(60);
            }
            if m & crate::road::marks::PARKING != 0 && zoning.get(tile) == Some(ZoneType::Commercial) {
                b += Fixed::from_permille(50);
            }
            b
        };
        let bonus = |tile: TileId| {
            let street = if marked { street_bonus(tile) } else { Fixed::ZERO };
            if marinas.is_empty() {
                return street;
            }
            street
                + grid.xy(tile).map_or(Fixed::ZERO, |(x, y)| {
                    crate::ferry::marina_bonus(&marinas, Point::new(crate::tile_center_in(x as i32, tile_m), crate::tile_center_in(y as i32, tile_m)))
                })
        };
        if self.pollution_on() {
            // Décote : jusqu'à −0,4 pour l'air, la moitié du sol et du bruit.
            let (pollution, traffic, buildings, paint) = (&self.pollution, &self.traffic_tiles, &self.buildings, &self.paint);
            let penalty = |tile: TileId| {
                grid.xy(tile).map_or(Fixed::ZERO, |(x, y)| {
                    let noise = pollution.noise_at(x, y, traffic, buildings, paint, Some(marks));
                    (pollution.air_at(x, y) + (pollution.ground_at(x, y) + noise).mul(Fixed::HALF)).clamp01().mul(Fixed::from_permille(400))
                }) - bonus(tile)
            };
            self.land_value.update_with(&self.zoning, &self.road_access, land_value_budget, penalty);
        } else if !marinas.is_empty() || marked {
            self.land_value.update_with(&self.zoning, &self.road_access, land_value_budget, |tile| Fixed::ZERO - bonus(tile));
        } else {
            self.land_value.update(&self.zoning, &self.road_access, land_value_budget);
        }

        self.step_flood();
        self.move_population();
        self.grow();
        self.step_levels();
        let generation = self.traffic.generation();
        let transit = self.transit_on().then_some(&self.transit);
        self.traffic.step(&self.roads, &self.buildings, &self.lots, self.tick, self.rules, transit);
        if self.traffic.generation() != generation {
            self.traffic_tiles = self.traffic.tile_saturation(&self.roads, self.zoning.width(), self.zoning.height(), self.config.tile_size_m);
            self.walk_tiles = self.traffic.tile_walking(&self.roads, self.zoning.width(), self.zoning.height(), self.config.tile_size_m);
            self.road_marks = self.roads.feature_tiles(self.zoning.width(), self.zoning.height(), self.config.tile_size_m);
            self.refresh_waits();
        }
        self.step_road_wear();

        // Incendies d'abord : un bâtiment détruit ne compte plus nulle part.
        self.step_fire();
        let unpowered = self.step_power();
        let (dry, undrained, polluted) = self.step_water();
        let exposure = self.step_pollution();
        let garbage = self.step_garbage();
        let (sick, mourning) = self.step_health();
        let crime = self.step_police();
        let unschooled = self.step_education();
        self.step_progression();
        let shortfalls = crate::population::Shortfalls { unpowered, dry, undrained, polluted, exposure, garbage, sick, mourning, crime, unschooled };
        self.census =
            Census::recompute_with(&self.buildings, self.config.labor_participation, self.census.happiness, self.config.happiness_smoothing, shortfalls);
        let mut demand = demand::compute(&self.census, &self.config.demand);
        if self.taxis_on() {
            // Les visiteurs venus en car achètent dans les commerces.
            let visitors: u32 = self.coach_flows().iter().map(|f| f.visitors).sum::<u32>()
                + self.train_flows().iter().map(|f| f.visitors).sum::<u32>()
                + self.ship_flows().iter().map(|f| f.visitors).sum::<u32>()
                + self.marina_visitors()
                + self.flight_flows().iter().map(|f| f.visitors).sum::<u32>();
            let bonus = crate::coach::Coaches::visitor_bonus_permille(visitors, self.census.population);
            demand.commercial = (demand.commercial + Fixed::from_permille(bonus as u16)).clamp01();
        }
        if self.freight_on() {
            // Marchandises : terminaux qui exportent, échanges bloqués.
            let (industry, commerce) = self.goods().demand_permille();
            let shift = |d: Fixed, permille: i64| (d + Fixed::from_ratio(permille as i32, 1000)).clamp01();
            demand.industrial = shift(demand.industrial, industry);
            demand.commercial = shift(demand.commercial, commerce);
        }
        self.demand = demand::apply_taxes(demand, self.treasury.tax_percent);

        self.tick = executed.next();

        // Frontière de mois : budget. On utilise le tick *après* incrément pour
        // que le premier règlement tombe après un mois complet de jeu.
        if self.calendar.is_month_start(self.tick) {
            let nature = self.nature_budget();
            let report = self.treasury.settle_month(&self.census, self.flat_rate_segments(), self.buildings.live_count(), nature, &self.config.budget);
            self.power.reset_ledger();
            self.events.push(SimEvent::BudgetSettled { report });
        }

        TickReport { tick: executed, events: std::mem::take(&mut self.events) }
    }

    // ---------------------------------------------------------- sous-systèmes

    fn apply_commands(&mut self) {
        let (width, height) = (self.zoning.width(), self.zoning.height());
        while let Some(command) = self.commands.pop_front() {
            if let Some(milestone) = self.locked(&command) {
                self.events.push(SimEvent::CommandRejected { error: CommandError::Locked { milestone } });
                continue;
            }
            if let Some(kind) = self.undeveloped(&command) {
                self.events.push(SimEvent::CommandRejected { error: CommandError::Undeveloped { kind } });
                continue;
            }
            match command {
                Command::ZoneRect { rect, zone } => {
                    let mut changed = 0u32;
                    for tile in rect.tiles(width, height) {
                        if !self.owns_tile(tile.raw() % width, tile.raw() / width) {
                            continue;
                        }
                        // Un bâtiment existant fige sa tuile : changer la zone
                        // sous un bâtiment créerait un état incohérent.
                        if self.buildings.at(tile).is_some() || self.service_tile(tile) {
                            continue;
                        }
                        if self.zoning.get(tile) == Some(zone) {
                            continue;
                        }
                        if self.zoning.set(tile, zone).is_some() {
                            changed += 1;
                        }
                    }
                    if changed > 0 {
                        self.growth_candidates_dirty = true;
                    }
                    self.events.push(SimEvent::ZoneRectApplied { rect, zone, changed });
                }
                Command::ZoneShape { shape, zone } => match self.plan_zone(&shape, zone) {
                    Ok(changes) => {
                        let side = self.config.tile_size_m as u32 / crate::zoning::ZONE_CELLS_PER_SIDE;
                        let area_m2 = changes.iter().map(|c| c.changed()).sum::<u32>() * side * side;
                        for c in &changes {
                            self.zoning.set_cells(c.tile, c.after);
                        }
                        self.growth_candidates_dirty = true;
                        self.history.push(Edit { changes: vec![Change::Zones(changes)], cost_cents: 0 });
                        self.events.push(SimEvent::ZoneShapeApplied { zone, area_m2 });
                    }
                    Err(error) => self.events.push(SimEvent::CommandRejected { error: CommandError::Zone(error) }),
                },
                Command::BulldozeRect { rect } => {
                    let mut removed = if self.parcels_on() { self.bulldoze_parcels(rect) } else { 0 };
                    for tile in rect.tiles(width, height) {
                        if let Some(id) = self.buildings.at(tile) {
                            if self.buildings.remove(id).is_some() {
                                removed += 1;
                            }
                        }
                        self.zoning.set(tile, ZoneType::Unzoned);
                    }
                    self.growth_candidates_dirty = true;
                    self.events.push(SimEvent::BuildingsBulldozed { rect, removed });
                }
                Command::BuildRoad { from, to, spec } => {
                    self.road_gesture(|w| w.build_road(from, to, Point::default(), Point::default(), spec, [Fixed::ZERO; 2]));
                }
                Command::BuildCurve { from, to, from_handle, to_handle, spec } => {
                    self.road_gesture(|w| w.build_road(from, to, from_handle, to_handle, spec, [Fixed::ZERO; 2]));
                }
                Command::BuildRoadAt { from, to, from_handle, to_handle, spec, elevation } => {
                    // Avant les règles 29, pas de hauteur voulue.
                    let elevation = if self.rules >= ELEVATION_RULES { elevation } else { [Fixed::ZERO; 2] };
                    self.road_gesture(|w| w.build_road(from, to, from_handle, to_handle, spec, elevation));
                }
                Command::BuildRoundabout { center, radius_m, spec, island } => {
                    self.road_gesture(|w| w.build_roundabout(center, radius_m, spec, island));
                }
                Command::BuildRoadGrid { lines, spec } => self.road_gesture(|w| {
                    for (from, to) in lines {
                        w.build_road(from, to, Point::default(), Point::default(), spec, [Fixed::ZERO; 2]);
                    }
                }),
                Command::BuildRoads { pieces } => self.road_gesture(|w| {
                    for p in pieces {
                        w.build_road(p.from, p.to, p.from_handle, p.to_handle, p.spec, [Fixed::ZERO; 2]);
                    }
                }),
                Command::ReplaceRoad { segment, spec } => self.replace_road(segment, spec),
                Command::SetRoadConstruction { enabled } => self.config.road_construction = enabled,
                Command::SetRoadPrices { enabled } => self.config.road_prices = enabled,
                Command::DevelopService { kind } => {
                    // Sans arbre (démo, règles 13 et avant), tout est permis :
                    // rien à acheter.
                    if (kind.on_water() && !self.ferries_on()) || (kind.is_airport() && !self.air_on()) || (kind.is_freight() && !self.freight_on()) {
                        self.events.push(SimEvent::CommandRejected { error: CommandError::Service(crate::service::ServiceError::Unavailable) });
                    } else if self.development_on() {
                        match self.progression.develop(kind) {
                            Ok(points) => self.events.push(SimEvent::ServiceDeveloped { kind, points }),
                            Err(error) => self.events.push(SimEvent::CommandRejected { error: CommandError::Tree(error) }),
                        }
                    }
                }
                Command::DevelopUpgrade { upgrade } => {
                    let taxi_only = upgrade == crate::progression::Upgrade::TaxiDispatch;
                    if !self.transit_on() || (taxi_only && !self.taxis_on()) {
                        self.events.push(SimEvent::CommandRejected { error: CommandError::Transit(crate::transit::TransitError::Unavailable) });
                    } else if self.development_on() {
                        match self.progression.develop_upgrade(upgrade) {
                            Ok(points) => self.events.push(SimEvent::UpgradeDeveloped { upgrade, points }),
                            Err(error) => self.events.push(SimEvent::CommandRejected { error: CommandError::Tree(error) }),
                        }
                    }
                }
                Command::BuildBusStop { at } => self.build_bus_stop(at),
                Command::RemoveBusStop { id } if self.ports.iter().any(|p| p.stop == id) => {
                    self.reject_transit(crate::transit::TransitError::PortQuay);
                }
                Command::RemoveBusStop { id } => match self.transit.remove_stop(id).filter(|_| self.transit_on()) {
                    Some(lines_removed) => self.events.push(SimEvent::BusStopRemoved { lines_removed }),
                    None => self.reject_transit(crate::transit::TransitError::UnknownStop),
                },
                Command::CreateLine { stops } => self.create_line(stops),
                Command::SetLine { id, color, buses, fare_cents, articulated } => {
                    let settings = crate::transit::LineSettings { color, buses, fare_cents, articulated };
                    if !self.transit_on() {
                        self.reject_transit(crate::transit::TransitError::Unavailable);
                    } else if articulated && !self.upgraded(crate::progression::Upgrade::ArticulatedBuses) {
                        self.reject_transit(crate::transit::TransitError::NotDeveloped);
                    } else {
                        match self.transit.set_line(id, settings) {
                            Ok(()) => self.events.push(SimEvent::LineChanged { id }),
                            Err(error) => self.reject_transit(error),
                        }
                    }
                }
                Command::RemoveLine { id } => {
                    if self.transit_on() && self.transit.remove_line(id) {
                        self.events.push(SimEvent::LineRemoved);
                    } else {
                        self.reject_transit(crate::transit::TransitError::UnknownLine);
                    }
                }
                Command::BuildTaxiStand { at } => self.build_taxi_stand(at),
                Command::LayTramTracks { at, on } => self.lay_tram_tracks(at, on),
                Command::BuildTramStop { at } => self.build_tram_stop(at),
                Command::BuildRail { from, via, to, elevated } => self.build_track(Net::Train, from, via, to, crate::rail::TrackLevel::of(elevated)),
                Command::RemoveRail { at } => self.remove_track(Net::Train, at),
                Command::SetTrains { station, departures, fare_cents } => self.set_trains(station, departures, fare_cents),
                Command::BuildMetro { from, via, to, level } => self.build_track(Net::Metro, from, via, to, level),
                Command::RemoveMetro { at } => self.remove_track(Net::Metro, at),
                Command::BuildFerryPier { at } => self.build_ferry_pier(at),
                Command::SetShips { port, departures, fare_cents } => self.set_ships(port, departures, fare_cents),
                Command::SetFlights { airport, departures, fare_cents } => self.set_flights(airport, departures, fare_cents),
                Command::SetFreight { terminal, trips } => self.set_freight(terminal, trips),
                Command::SetJunction { at, setting } => self.set_junction(at, setting),
                Command::SetTaxiFare { km_cents } => {
                    if self.taxis_on() {
                        self.transit.set_taxi_km_cents(km_cents);
                        self.events.push(SimEvent::TaxiFareChanged { km_cents: self.transit.taxi_km_cents() });
                    } else {
                        self.reject_transit(crate::transit::TransitError::Unavailable);
                    }
                }
                Command::SetCoaches { station, departures, fare_cents } => {
                    if !self.taxis_on() {
                        self.reject_transit(crate::transit::TransitError::Unavailable);
                    } else if !self.services.iter().any(|s| s.id == station && s.kind == ServiceKind::BusStation) {
                        self.reject_transit(crate::transit::TransitError::UnknownStation);
                    } else {
                        self.transit.set_coaches(crate::coach::CoachSettings { station, departures, fare_cents });
                        self.events.push(SimEvent::CoachesChanged { station });
                    }
                }
                Command::SetProgression { enabled } => {
                    if enabled && !self.config.progression {
                        self.progression = crate::progression::Progression::starting(self.census.population, self.road_length_m());
                    }
                    self.config.progression = enabled;
                }
                Command::Terraform { stroke } => {
                    let plan = self.plan_terrain(&stroke);
                    match self.check_terrain(&plan) {
                        Ok(()) => self.terraform(plan),
                        Err(error) => self.events.push(SimEvent::CommandRejected { error: CommandError::Terraform(error) }),
                    }
                }
                Command::Paint { stroke } => match self.plan_paint(&stroke) {
                    Ok(changes) => {
                        for c in &changes {
                            self.set_paint(c.tile, c.after);
                        }
                        self.paint_revision = self.paint_revision.wrapping_add(1);
                        self.history.push(Edit { changes: vec![Change::Paint(changes)], cost_cents: 0 });
                    }
                    Err(error) => self.events.push(SimEvent::CommandRejected { error: CommandError::Terraform(error) }),
                },
                Command::BuyLand { column, row } => match self.check_parcel(column, row) {
                    Ok(cost_cents) => {
                        if let Some(territory) = &mut self.territory {
                            territory.add(column, row);
                        }
                        self.treasury.pay_works(cost_cents);
                        self.events.push(SimEvent::LandBought { cost_cents });
                    }
                    Err(error) => self.events.push(SimEvent::CommandRejected { error: CommandError::Land(error) }),
                },
                Command::BuildDam { from, to } => self.build_dam(from, to),
                Command::RemoveDam { id } => self.remove_dam(id),
                Command::BuildService { kind, at } => self.build_service(kind, at),
                Command::RemoveService { id } => self.remove_service(id),
                Command::BuildModule { service, module } => self.build_module(service, module),
                Command::RemoveModule { service, module } => self.remove_module(service, module),
                Command::BuildPowerLine { from, to } => match self.plan_power_line(from, to) {
                    Ok(line) => {
                        self.treasury.pay_works(line.cost_cents);
                        self.power_lines.push(PowerLine { id: self.next_power_line, ..line });
                        self.next_power_line += 1;
                        self.events.push(SimEvent::PowerLineBuilt { cost_cents: line.cost_cents });
                    }
                    Err(error) => self.events.push(SimEvent::CommandRejected { error: CommandError::PowerLine(error) }),
                },
                Command::RemovePowerLine { id } => {
                    let count = self.power_lines.len();
                    self.power_lines.retain(|l| l.id != id);
                    if self.power_lines.len() < count {
                        self.events.push(SimEvent::PowerLineRemoved);
                    }
                }
                Command::Undo => self.undo(),
                Command::SetTaxes { residential_percent, business_percent } => {
                    self.treasury.set_tax_percent(residential_percent, business_percent);
                }
                Command::BulldozeRoad { segment } => self.road_gesture(|w| match w.roads.bulldoze(segment) {
                    Ok(count) => {
                        w.roads.ensure_topology();
                        w.road_access_dirty = true;
                        w.next_road_opening = w.roads.next_opening(w.tick);
                        w.events.push(SimEvent::RoadsRemoved { count });
                    }
                    Err(error) => w.events.push(SimEvent::CommandRejected { error: CommandError::Road(error) }),
                }),
            }
        }
    }

    fn terraform(&mut self, plan: TerrainPlan) {
        for change in &plan.changes {
            self.terrain.set_altitude_cm(change.tile, change.after);
        }
        self.relief_changed(&plan.changes);
        self.treasury.pay_works(plan.cost_cents);
        self.events.push(SimEvent::TerrainChanged { tiles: plan.changes.len() as u32, cost_cents: plan.cost_cents });
        self.history.push(Edit { changes: vec![Change::Heights(plan.changes)], cost_cents: plan.cost_cents });
    }

    fn set_paint(&mut self, tile: TileId, surface: Option<Surface>) {
        if let Some(cell) = self.paint.get_mut(tile) {
            *cell = surface;
        }
    }

    /// Revêtement peint par tuile.
    #[must_use]
    pub const fn paint(&self) -> &Grid<Option<Surface>> {
        &self.paint
    }

    /// Change à chaque coup de pinceau (le rendu sait quoi refaire).
    #[must_use]
    pub const fn paint_revision(&self) -> u32 {
        self.paint_revision
    }

    /// Remet l'eau à son équilibre sur le relief actuel.
    fn settle_water(&mut self) {
        if self.natural_water.is_empty() {
            return;
        }
        self.resting_water.clone_from(&self.natural_water);
        self.water_ground.clear();
        self.water_ground.extend_from_slice(self.terrain.heights().as_slice());
        for dam in &self.dams {
            for i in &dam.reservoir {
                self.resting_water[*i as usize] = dam.level_cm;
            }
        }
        for dam in &self.dams {
            for i in &dam.wall {
                let i = *i as usize;
                self.resting_water[i] = crate::relief::DRY;
                self.water_ground[i] = self.water_ground[i].max(dam.crest_cm);
            }
        }
        let w = self.terrain.width() as usize;
        self.calm_water = water::settle(&self.water_ground, w, &self.resting_water);
        self.water_changed();
        self.flood_risk = std::sync::OnceLock::new();
        self.growth_candidates_dirty = true;
        self.show_water();
    }

    /// Surface visible : au repos, ou en crue.
    fn show_water(&mut self) {
        let surface = if self.flood_rise_cm > 0 {
            water::spread(&self.water_ground, self.terrain.width() as usize, &self.flood_sources, &self.calm_water, self.flood_rise_cm)
        } else {
            self.calm_water.clone()
        };
        if let Ok(grid) = Grid::from_vec(self.terrain.width(), self.terrain.height(), surface) {
            if self.terrain.water() != Some(&grid) {
                self.terrain.set_water(grid);
                self.water_revision = self.water_revision.wrapping_add(1);
            }
        }
    }

    /// Temps du jour, et changement de saison.
    /// L'électricité compte-t-elle ?
    fn power_on(&self) -> bool {
        self.rules >= POWER_RULES && self.config.power_required
    }

    /// Haute tension, batteries et échanges comptent-ils ?
    fn transmission_on(&self) -> bool {
        self.power_on() && self.rules >= TRANSMISSION_RULES
    }

    /// Taille de la carte (m).
    fn map_size(&self) -> (Fixed, Fixed) {
        let size = self.config.tile_size_m;
        (Fixed::from_int(self.zoning.width() as i32 * size), Fixed::from_int(self.zoning.height() as i32 * size))
    }

    /// Production d'une centrale à l'heure actuelle (kW) ; 0 pour les autres
    /// services.
    #[must_use]
    pub fn service_output_kw(&self, service: &Service) -> u32 {
        let ticks_per_hour = (self.config.ticks_per_day / 24).max(1);
        crate::power::output_kw(service, self.calendar.hour_of_day(self.tick), crate::power::wind_permille(self.tick.raw() / ticks_per_hour))
    }

    /// Lignes haute tension posées.
    #[must_use]
    pub fn power_lines(&self) -> &[PowerLine] {
        &self.power_lines
    }

    /// Ligne que donnerait un tracé : extrémités soudées au bout d'une ligne
    /// proche ou ramenées au bord de la carte, longueur et prix vérifiés.
    ///
    /// # Errors
    /// Hors de la carte, trop courte ou trop longue, fonds insuffisants.
    pub fn plan_power_line(&self, from: Point, to: Point) -> Result<PowerLine, crate::transmission::LineError> {
        use crate::transmission::{LINE_COST_CENTS_PER_M, LINE_SNAP_M, LineError, MAX_LINE_M, MIN_LINE_M, to_edge};
        if !self.point_in_bounds(from) || !self.point_in_bounds(to) {
            return Err(LineError::OutOfBounds);
        }
        let snap = Fixed::from_int(LINE_SNAP_M);
        let size = self.map_size();
        let settle = |p: Point| {
            self.power_lines
                .iter()
                .flat_map(|l| [l.from, l.to])
                .map(|q| (q.distance_squared(p), q))
                .filter(|(d, _)| *d <= snap.mul(snap))
                .min_by_key(|(d, _)| *d)
                .map_or_else(|| to_edge(p, size), |(_, q)| q)
        };
        let (from, to) = (settle(from), settle(to));
        let line = PowerLine { id: 0, from, to, cost_cents: 0 };
        let length = line.length_m();
        if !(MIN_LINE_M..=MAX_LINE_M).contains(&length) {
            return Err(LineError::Length);
        }
        let cost_cents = i64::from(length) * LINE_COST_CENTS_PER_M;
        if cost_cents > self.treasury.funds_cents {
            return Err(LineError::InsufficientFunds);
        }
        Ok(PowerLine { cost_cents, ..line })
    }

    /// À quoi s'accroche une extrémité de ligne.
    #[must_use]
    pub fn line_end(&self, p: Point) -> crate::transmission::LineEnd {
        use crate::transmission::{LineEnd, on_edge, service_under};
        if on_edge(p, self.map_size()) { LineEnd::Outside } else { service_under(&self.services, p).map_or(LineEnd::Free, LineEnd::Service) }
    }

    /// Bilan électrique, quand il est dû. Renvoie la part des habitants sans
    /// courant (nulle avant les règles [`POWER_RULES`]).
    fn step_power(&mut self) -> Fixed {
        if !self.power_on() {
            return Fixed::ZERO;
        }
        if self.power.due(self.tick) {
            let ticks_per_hour = (self.config.ticks_per_day / 24).max(1);
            let networks = self.transmission_on().then(|| crate::transmission::networks(&self.power_lines, &self.services, self.map_size()));
            let input = crate::power::PowerInputs {
                roads: &self.roads,
                lots: &self.lots,
                buildings: &self.buildings,
                services: &self.services,
                now: self.tick,
                hour: self.calendar.hour_of_day(self.tick),
                hour_index: self.tick.raw() / ticks_per_hour,
                transmission: networks.as_deref(),
                ticks_per_hour,
            };
            self.power.update(&input);
        }
        self.power.unpowered_share(self.buildings.totals().population)
    }

    /// La pollution compte-t-elle ?
    fn pollution_on(&self) -> bool {
        self.rules >= POLLUTION_RULES && self.config.pollution
    }

    /// Bilan de pollution, quand il est dû. Renvoie l'exposition moyenne des
    /// habitants (nulle avant les règles [`POLLUTION_RULES`]).
    fn step_pollution(&mut self) -> Fixed {
        if !self.pollution_on() {
            return Fixed::ZERO;
        }
        if self.pollution.due(self.tick) {
            let input = crate::pollution::PollutionInputs {
                buildings: &self.buildings,
                services: &self.services,
                tiles: (self.zoning.width(), self.zoning.height()),
                tile_size_m: self.config.tile_size_m,
                now: self.tick,
                day: self.calendar.day(self.tick),
                month: self.calendar.month(self.tick),
                raining: self.climate.is_some_and(|c| c.precipitation_mm() > 0),
                traffic: &self.traffic_tiles,
                paint: &self.paint,
                marks: &self.road_marks,
            };
            self.pollution.update(&input);
        }
        self.pollution.exposure
    }

    /// Pollution de la ville (règles [`POLLUTION_RULES`] et plus, si elle est
    /// active).
    #[must_use]
    pub fn pollution(&self) -> Option<&crate::pollution::Pollution> {
        self.pollution_on().then_some(&self.pollution)
    }

    /// L'eau et les égouts comptent-ils ?
    fn water_on(&self) -> bool {
        self.rules >= WATER_RULES && self.config.water_required
    }

    /// Bilan de l'eau, quand il est dû. Renvoie les parts des habitants sans
    /// eau, sans égouts, et servis en eau polluée (nulles avant les règles
    /// [`WATER_RULES`]).
    fn garbage_on(&self) -> bool {
        self.rules >= GARBAGE_RULES && self.config.garbage_required
    }

    /// Tournée des bennes ; part des habitants dont le logement déborde.
    fn step_garbage(&mut self) -> Fixed {
        if !self.garbage_on() {
            return Fixed::ZERO;
        }
        if self.garbage.due(self.tick) {
            let powered: Vec<bool> = (0..self.services.len()).map(|i| !self.power_on() || self.power.service_powered(i)).collect();
            let input = crate::garbage::GarbageInputs {
                roads: &self.roads,
                lots: &self.lots,
                buildings: &self.buildings,
                services: &self.services,
                powered: &powered,
                ticks_per_day: self.config.ticks_per_day,
                now: self.tick,
            };
            self.garbage.update(&input);
        }
        self.garbage.piled_share(self.buildings.totals().population)
    }

    fn health_on(&self) -> bool {
        self.rules >= HEALTH_RULES && self.config.health_required
    }

    /// Risque de maladie en plus du risque de base, par case du slab
    /// (dix-millièmes par jour) : pollution, eau polluée, déchets.
    fn sickness_risk(&self) -> Vec<u32> {
        use crate::health::{EXPOSURE_SICK_BP, GARBAGE_SICK_BP, POLLUTED_WATER_SICK_BP};
        let mut risk = vec![0; self.buildings.slot_len()];
        for (id, b) in self.buildings.iter().filter(|(_, b)| b.is_household() && b.complete) {
            let mut bp = (i64::from(EXPOSURE_SICK_BP) * self.exposure_at(b.tile).raw() / Fixed::ONE.raw()) as u32;
            if self.water_on() && self.water.tap(id.index()) == crate::waterworks::Tap::Polluted {
                bp += POLLUTED_WATER_SICK_BP;
            }
            if self.garbage_on() && self.garbage.is_piled(id.index(), b) {
                bp += GARBAGE_SICK_BP;
            }
            risk[id.index()] = bp;
        }
        risk
    }

    /// Maladies, soins, décès ; parts des habitants des logements signalés
    /// (malades, deuil).
    fn step_health(&mut self) -> (Fixed, Fixed) {
        if !self.health_on() {
            return (Fixed::ZERO, Fixed::ZERO);
        }
        if self.health.due(self.tick) {
            let powered: Vec<bool> = (0..self.services.len()).map(|i| !self.power_on() || self.power.service_powered(i)).collect();
            let risk = self.sickness_risk();
            let input = crate::health::HealthInputs {
                roads: &self.roads,
                lots: &self.lots,
                buildings: &self.buildings,
                services: &self.services,
                powered: &powered,
                risk_bp: &risk,
                ticks_per_day: self.config.ticks_per_day,
                now: self.tick,
                air: self.rules >= HELICOPTER_RULES,
            };
            for (id, left) in self.health.update(&input) {
                self.buildings.set_occupants(id, left);
            }
            let sorties = self.health.sorties().to_vec();
            self.note_sorties(crate::heli::SortieKind::Medical, &sorties);
        }
        self.health.shares(self.buildings.totals().population)
    }

    fn police_on(&self) -> bool {
        self.rules >= POLICE_RULES && self.config.police_required
    }

    /// Délits, patrouilles, détenus ; part des habitants des logements peu
    /// sûrs.
    fn step_police(&mut self) -> Fixed {
        if !self.police_on() {
            return Fixed::ZERO;
        }
        if self.police.due(self.tick) {
            let powered: Vec<bool> = (0..self.services.len()).map(|i| !self.power_on() || self.power.service_powered(i)).collect();
            let input = crate::police::PoliceInputs {
                roads: &self.roads,
                lots: &self.lots,
                buildings: &self.buildings,
                services: &self.services,
                powered: &powered,
                happiness: self.census.happiness,
                unemployment: self.census.unemployment_ratio(),
                ticks_per_day: self.config.ticks_per_day,
                now: self.tick,
                air: self.rules >= HELICOPTER_RULES,
            };
            self.police.update(&input);
            let sorties = self.police.sorties().to_vec();
            self.note_sorties(crate::heli::SortieKind::Police, &sorties);
        }
        self.police.unsafe_share(self.buildings.totals().population)
    }

    /// Les paliers comptent-ils ?
    #[must_use]
    pub fn progression_on(&self) -> bool {
        self.rules >= PROGRESSION_RULES && self.config.progression
    }

    /// Progression de la ville (règles [`PROGRESSION_RULES`] et plus, si
    /// activée).
    #[must_use]
    pub fn progression(&self) -> Option<&crate::progression::Progression> {
        self.progression_on().then_some(&self.progression)
    }

    /// Palier à atteindre pour une commande encore verrouillée.
    #[must_use]
    pub fn locked(&self, command: &Command) -> Option<u8> {
        use crate::progression::{Feature, road_milestone};
        if !self.progression_on() {
            return None;
        }
        let needed = match command {
            Command::BuildRoad { spec, .. } | Command::BuildCurve { spec, .. } | Command::ReplaceRoad { spec, .. } | Command::BuildRoadGrid { spec, .. } => {
                road_milestone(*spec)
            }
            Command::BuildRoads { pieces } => pieces.iter().map(|p| road_milestone(p.spec)).max().unwrap_or(0),
            Command::BuildRoundabout { spec, .. } => Feature::Roundabouts.milestone().max(road_milestone(*spec)),
            Command::BuildService { kind, .. } => kind.milestone(),
            Command::BuildModule { service, module } => self.services.iter().find(|s| s.id == *service).map_or(0, |s| module.milestone(s.kind)),
            Command::BuyLand { .. } => Feature::Land.milestone(),
            Command::BuildDam { .. } => Feature::Dams.milestone(),
            Command::BuildPowerLine { .. } => Feature::PowerLines.milestone(),
            Command::SetTaxes { .. } => Feature::Taxes.milestone(),
            Command::BuildBusStop { .. } | Command::CreateLine { .. } => Feature::BusLines.milestone(),
            Command::BuildTaxiStand { .. } | Command::SetTaxiFare { .. } => Feature::TaxiStands.milestone(),
            Command::SetCoaches { .. } => Feature::CoachLines.milestone(),
            Command::LayTramTracks { .. } | Command::BuildTramStop { .. } => Feature::TramLines.milestone(),
            Command::BuildRail { .. } | Command::RemoveRail { .. } | Command::SetTrains { .. } => Feature::Railways.milestone(),
            Command::BuildMetro { .. } | Command::RemoveMetro { .. } => Feature::Metro.milestone(),
            Command::BuildFerryPier { .. } | Command::SetShips { .. } => Feature::Ferries.milestone(),
            Command::SetFlights { .. } => Feature::Flights.milestone(),
            Command::SetFreight { .. } => Feature::Freight.milestone(),
            _ => 0,
        };
        (!self.progression.reached(needed)).then_some(needed)
    }

    /// L'arbre de développement compte-t-il ?
    #[must_use]
    pub fn development_on(&self) -> bool {
        self.progression_on() && self.rules >= DEVELOPMENT_RULES
    }

    /// Service d'une commande encore à acheter dans l'arbre.
    #[must_use]
    pub fn undeveloped(&self, command: &Command) -> Option<ServiceKind> {
        match command {
            Command::BuildService { kind, .. } if self.development_on() && !self.progression.developed(*kind) => Some(*kind),
            _ => None,
        }
    }

    /// L'amélioration est-elle permise (achetée, ou pas d'arbre) ?
    #[must_use]
    pub fn upgraded(&self, upgrade: crate::progression::Upgrade) -> bool {
        !self.development_on() || self.progression.upgraded(upgrade)
    }

    /// Les bus comptent-ils (règles [`TRANSIT_RULES`] et plus) ?
    #[must_use]
    pub fn transit_on(&self) -> bool {
        self.rules >= TRANSIT_RULES
    }

    /// Les taxis et les cars comptent-ils (règles [`TAXI_RULES`] et plus) ?
    #[must_use]
    pub fn taxis_on(&self) -> bool {
        self.rules >= TAXI_RULES
    }

    /// Les trams comptent-ils (règles [`TRAM_RULES`] et plus) ?
    #[must_use]
    pub fn trams_on(&self) -> bool {
        self.rules >= TRAM_RULES
    }

    /// Route visée par l'outil des rails près de `at` (à portée d'un clic).
    #[must_use]
    pub fn tram_segment_at(&self, at: Point) -> Option<SegmentId> {
        self.roads.nearest_on_road(at, Fixed::from_int(crate::transit::STOP_REACH_M)).map(|(segment, _, _)| segment)
    }

    /// Route et coût de la pose des rails près de `at` (0 : déjà posés), ou
    /// pourquoi c'est refusé.
    ///
    /// # Errors
    /// Règles d'avant le tram, pas de route à portée, autoroute, chemin ou
    /// anneau de rond-point, fonds insuffisants.
    pub fn plan_tram_tracks(&self, at: Point) -> Result<(SegmentId, i64), crate::transit::TransitError> {
        use crate::transit::TransitError;
        if !self.trams_on() {
            return Err(TransitError::Unavailable);
        }
        let segment = self.tram_segment_at(at).ok_or(TransitError::NoRoad)?;
        let seg = self.roads.segment(segment).ok_or(TransitError::NoRoad)?;
        if !matches!(seg.spec.class, RoadClass::Street | RoadClass::Avenue | RoadClass::Boulevard) || self.roads.is_ring_segment(segment) {
            return Err(TransitError::TrackRoad);
        }
        if seg.tram {
            return Ok((segment, 0));
        }
        let cost = i64::from(seg.length_m.ceil_to_int().max(1)) * crate::transit::TRACK_CENTS_PER_M;
        if cost > self.treasury.funds_cents {
            return Err(TransitError::InsufficientFunds);
        }
        Ok((segment, cost))
    }

    /// Attente aux carrefours selon leur régime et la charge (règles 34).
    fn refresh_waits(&mut self) {
        if !self.roads.junction_controls() {
            return;
        }
        let (traffic, roads) = (&self.traffic, &self.roads);
        let loads: Vec<(SegmentId, Fixed)> = roads.segments().map(|(id, _)| (id, traffic.saturation(roads, id))).collect();
        let mut by_index = vec![Fixed::ZERO; loads.last().map_or(0, |(id, _)| id.index() + 1)];
        for (id, l) in loads {
            by_index[id.index()] = l;
        }
        self.roads.refresh_waits(self.tick, |id| by_index.get(id.index()).copied().unwrap_or(Fixed::ZERO));
    }

    /// Usure des routes et réparations des dépôts (règles 37).
    fn step_road_wear(&mut self) {
        if !self.roads.wear_rules() || !crate::wear::RoadWear::due(self.tick) {
            return;
        }
        let depots: Vec<crate::wear::Depot> = self
            .services
            .iter()
            .enumerate()
            .filter(|(i, s)| s.kind == crate::service::ServiceKind::RoadMaintenance && (!self.power_on() || self.power.service_powered(*i)))
            .map(|(_, s)| crate::wear::Depot { id: s.id, front: s.plot.front, m_per_day: s.repair_m_per_day() })
            .collect();
        let (traffic, roads) = (&self.traffic, &self.roads);
        let mut by_index = Vec::new();
        for (id, _) in roads.segments() {
            if by_index.len() <= id.index() {
                by_index.resize(id.index() + 1, Fixed::ZERO);
            }
            by_index[id.index()] = traffic.saturation(roads, id);
        }
        self.road_wear.update(&mut self.roads, |id| by_index.get(id.index()).copied().unwrap_or(Fixed::ZERO), &depots, self.config.ticks_per_day);
    }

    /// Fixe l'usure d'un segment : cartes de test et de démonstration
    /// seulement (une partie l'obtient par le trafic).
    #[doc(hidden)]
    pub fn set_road_wear(&mut self, segment: SegmentId, ppm: u32) {
        self.roads.set_wear_ppm(segment, ppm);
    }

    /// Usure des routes et réparations (règles 37).
    #[must_use]
    pub const fn road_wear(&self) -> &crate::wear::RoadWear {
        &self.road_wear
    }

    /// Les routes s'usent-elles (règles 37) ?
    #[must_use]
    pub const fn wear_on(&self) -> bool {
        self.rules >= WEAR_RULES
    }

    /// Règle le carrefour le plus proche (règles 34).
    fn set_junction(&mut self, at: Point, setting: crate::road::JunctionSetting) {
        let node = if self.roads.junction_controls() { self.roads.junction_near(at, Fixed::from_int(16)) } else { None };
        let Some(node) = node else {
            self.events.push(SimEvent::CommandRejected { error: CommandError::Road(RoadError::NoJunction) });
            return;
        };
        // Voies de tourne et gauche interdite : à partir des règles 35.
        let turns = self.rules >= TURN_RULES;
        let setting = crate::road::JunctionSetting { turn_lanes: setting.turn_lanes && turns, no_left: setting.no_left && turns, ..setting };
        self.roads.set_junction(node, setting);
        self.refresh_waits();
    }

    fn lay_tram_tracks(&mut self, at: Point, on: bool) {
        self.roads.ensure_topology();
        let (segment, cost) = if on {
            match self.plan_tram_tracks(at) {
                Ok(plan) => plan,
                Err(error) => return self.reject_transit(error),
            }
        } else {
            let found = if self.trams_on() { self.tram_segment_at(at).filter(|s| self.roads.segment(*s).is_some_and(|seg| seg.tram)) } else { None };
            match found {
                Some(segment) => (segment, 0),
                None => {
                    return self.reject_transit(if self.trams_on() {
                        crate::transit::TransitError::NoTracks
                    } else {
                        crate::transit::TransitError::Unavailable
                    });
                }
            }
        };
        self.roads.set_tram(segment, on);
        self.transit.mark_dirty();
        self.treasury.pay_works(cost);
        self.events.push(SimEvent::TramTracksChanged { segment, on, cost_cents: cost });
    }

    /// Où irait un arrêt de tram posé près de `at`, sans le poser.
    ///
    /// # Errors
    /// Voir [`crate::transit::TransitError`].
    pub fn plan_tram_stop(&self, at: Point) -> Result<crate::transit::StopPlace, crate::transit::TransitError> {
        use crate::transit::TransitError;
        if !self.trams_on() {
            return Err(TransitError::Unavailable);
        }
        let place = self.transit.plan_stop_of(&self.roads, at, true)?;
        if !self.owns_point(place.curb) {
            return Err(TransitError::NotOwned);
        }
        if crate::transit::TRAM_STOP_COST_CENTS > self.treasury.funds_cents {
            return Err(TransitError::InsufficientFunds);
        }
        Ok(place)
    }

    fn build_tram_stop(&mut self, at: Point) {
        self.roads.ensure_topology();
        if self.trams_on() {
            let size = (self.zoning.width(), self.zoning.height(), self.config.tile_size_m);
            let taxis = self.taxi_inputs();
            self.refresh_transit(size, taxis.as_ref());
        }
        match self.plan_tram_stop(at) {
            Ok(place) => {
                let id = self.transit.add_stop(&self.roads, place, crate::transit::StopKind::Tram);
                self.treasury.pay_works(crate::transit::TRAM_STOP_COST_CENTS);
                self.events.push(SimEvent::TramStopBuilt { id, cost_cents: crate::transit::TRAM_STOP_COST_CENTS });
            }
            Err(error) => self.reject_transit(error),
        }
    }

    /// Où irait une station de taxis posée près de `at`, sans la poser.
    ///
    /// # Errors
    /// Voir [`crate::transit::TransitError`].
    pub fn plan_taxi_stand(&self, at: Point) -> Result<crate::transit::StopPlace, crate::transit::TransitError> {
        use crate::transit::TransitError;
        if !self.taxis_on() {
            return Err(TransitError::Unavailable);
        }
        let place = self.transit.plan_stop(&self.roads, at)?;
        if !self.owns_point(place.curb) {
            return Err(TransitError::NotOwned);
        }
        if crate::transit::STAND_COST_CENTS > self.treasury.funds_cents {
            return Err(TransitError::InsufficientFunds);
        }
        Ok(place)
    }

    fn build_taxi_stand(&mut self, at: Point) {
        self.roads.ensure_topology();
        if self.taxis_on() {
            let size = (self.zoning.width(), self.zoning.height(), self.config.tile_size_m);
            let taxis = self.taxi_inputs();
            self.refresh_transit(size, taxis.as_ref());
        }
        match self.plan_taxi_stand(at) {
            Ok(place) => {
                let id = self.transit.add_stop(&self.roads, place, crate::transit::StopKind::Taxi);
                self.treasury.pay_works(crate::transit::STAND_COST_CENTS);
                self.events.push(SimEvent::TaxiStandBuilt { id, cost_cents: crate::transit::STAND_COST_CENTS });
            }
            Err(error) => self.reject_transit(error),
        }
    }

    /// Arrêts et lignes de bus (règles [`TRANSIT_RULES`] et plus).
    #[must_use]
    pub fn transit(&self) -> Option<&crate::transit::Transit> {
        self.transit_on().then_some(&self.transit)
    }

    /// Où irait un arrêt de bus posé près de `at`, sans le poser.
    ///
    /// # Errors
    /// Voir [`crate::transit::TransitError`].
    pub fn plan_bus_stop(&self, at: Point) -> Result<crate::transit::StopPlace, crate::transit::TransitError> {
        use crate::transit::TransitError;
        if !self.transit_on() {
            return Err(TransitError::Unavailable);
        }
        let place = self.transit.plan_stop(&self.roads, at)?;
        if !self.owns_point(place.curb) {
            return Err(TransitError::NotOwned);
        }
        if crate::transit::STOP_COST_CENTS > self.treasury.funds_cents {
            return Err(TransitError::InsufficientFunds);
        }
        Ok(place)
    }

    fn reject_transit(&mut self, error: crate::transit::TransitError) {
        self.events.push(SimEvent::CommandRejected { error: CommandError::Transit(error) });
    }

    /// Recalcule arrêts et lignes sur les réseaux d'aujourd'hui.
    fn refresh_transit(&mut self, size: (u32, u32, i32), taxis: Option<&crate::transit::TaxiInputs>) {
        let water = if self.ferries_on() { Some((self.water_map.get_or_init(|| self.build_water_map()), self.water_key)) } else { None };
        let tracks = crate::transit::Tracks {
            rails: (self.rules >= RAIL_RULES).then_some(&self.rails),
            metro: (self.rules >= METRO_RULES).then_some(&self.metro),
            water,
        };
        self.transit.refresh(&self.roads, &self.services, self.tick, size, taxis, tracks);
    }

    // ------------------------------------------------------------ bateaux

    /// Les ponts ferroviaires barrent-ils l'eau navigable (règles
    /// [`BRIDGE_RULES`] et plus) ?
    #[must_use]
    pub fn bridges_on(&self) -> bool {
        self.rules >= BRIDGE_RULES
    }

    /// Tuiles d'eau sous une voie ferrée (hors tunnel) : un bateau n'y passe
    /// pas (règles 23 et plus).
    fn rail_barriers(&self) -> Vec<bool> {
        let (w, h) = (self.terrain.width() as i32, self.terrain.height() as i32);
        let tile = self.config.tile_size_m;
        let mut out = vec![false; (w * h) as usize];
        if !self.bridges_on() {
            return out;
        }
        let mut points = Vec::new();
        for (_, segment) in self.rails.segments().filter(|(_, s)| !s.underground) {
            // Un point tous les 2 m : la voie marque chaque tuile traversée.
            let steps = (segment.length_m.floor_to_int() / 2 + 2).max(2) as u32;
            points.clear();
            segment.curve.sample_into(steps, &mut points);
            for p in &points {
                let (x, y) = (p.x.floor_to_int().div_euclid(tile), p.y.floor_to_int().div_euclid(tile));
                if (0..w).contains(&x) && (0..h).contains(&y) {
                    out[(y * w + x) as usize] = true;
                }
            }
        }
        out
    }

    /// Les bateaux comptent-ils (règles [`FERRY_RULES`] et plus) ?
    #[must_use]
    pub fn ferries_on(&self) -> bool {
        self.rules >= FERRY_RULES
    }

    /// L'eau a pu changer : carte de navigation à refaire.
    fn water_changed(&mut self) {
        self.water_map = std::sync::OnceLock::new();
        self.water_key = self.water_key.wrapping_add(1);
    }

    fn build_water_map(&self) -> crate::ferry::WaterMap {
        let (w, h) = (self.terrain.width(), self.terrain.height());
        let heights = self.terrain.heights().as_slice();
        let ground = |i: usize| self.water_ground.get(i).copied().unwrap_or(heights[i]);
        let barriers = self.rail_barriers();
        crate::ferry::WaterMap::new(w, h, self.config.tile_size_m, |i| {
            if barriers[i] {
                return None;
            }
            let level = if self.calm_water.is_empty() {
                (heights[i] <= crate::terrain::WATER_LEVEL_CM).then_some(crate::terrain::WATER_LEVEL_CM)
            } else {
                Some(self.calm_water[i]).filter(|l| *l != crate::relief::DRY)
            };
            level.map(|l| l - ground(i)).filter(|d| *d > 0)
        })
    }

    /// Eau navigable (eau au repos, sans les crues).
    #[must_use]
    pub fn water_map(&self) -> &crate::ferry::WaterMap {
        self.water_map.get_or_init(|| self.build_water_map())
    }

    /// Révision de l'eau navigable (change quand l'eau ou le relief change).
    #[must_use]
    pub const fn water_key(&self) -> u32 {
        self.water_key
    }

    /// Eau navigable derrière une emprise de port ou de marina (centre de
    /// tuile), à [`crate::ferry::DOCK_REACH_M`] au plus du milieu de
    /// l'arrière.
    #[must_use]
    pub fn dock_of(&self, plot: &crate::service::Plot) -> Option<Point> {
        self.water_map().nearest_deep(plot.at(Fixed::ZERO, -plot.half_depth), crate::ferry::DOCK_REACH_M)
    }

    /// Quais des ports de voyageurs (règles 20 et plus).
    #[must_use]
    pub fn ports(&self) -> &[crate::ferry::Dock] {
        if self.ferries_on() { &self.ports } else { &[] }
    }

    /// Navires vers l'extérieur (règles 20 et plus).
    #[must_use]
    pub fn seaways(&self) -> Option<&crate::ferry::Seaways> {
        self.ferries_on().then_some(&self.seaways)
    }

    /// Voyageurs par jour des navires des ports.
    #[must_use]
    pub fn ship_flows(&self) -> Vec<crate::ferry::ShipFlow> {
        if !self.ferries_on() {
            return Vec::new();
        }
        self.seaways.flows(self.census.population, self.census.commercial_jobs)
    }

    /// Visiteurs par jour des marinas.
    #[must_use]
    pub fn marina_visitors(&self) -> u32 {
        if !self.ferries_on() {
            return 0;
        }
        self.services.iter().filter(|s| s.kind == ServiceKind::Marina).count() as u32 * crate::ferry::marina_visitors(self.census.population)
    }

    /// Où irait un embarcadère posé près de `at` : quai sur l'eau, rive.
    ///
    /// # Errors
    /// Voir [`crate::transit::TransitError`].
    pub fn plan_ferry_pier(&self, at: Point) -> Result<(Point, Point), crate::transit::TransitError> {
        use crate::transit::TransitError;
        if !self.ferries_on() {
            return Err(TransitError::Unavailable);
        }
        let water = self.water_map();
        let dock = water.nearest_deep(at, crate::ferry::PIER_REACH_M).ok_or(TransitError::NoWater)?;
        let shore = water.nearest_shallow(dock, crate::ferry::PIER_REACH_M).ok_or(TransitError::NoWater)?;
        if !self.owns_point(shore) {
            return Err(TransitError::NotOwned);
        }
        let spacing = Fixed::from_int(crate::ferry::PIER_SPACING_M);
        if self.transit.stops().iter().any(|s| s.kind == crate::transit::StopKind::Ferry && s.at.distance(dock) < spacing) {
            return Err(TransitError::TooClose);
        }
        if crate::ferry::PIER_COST_CENTS > self.treasury.funds_cents {
            return Err(TransitError::InsufficientFunds);
        }
        Ok((dock, shore))
    }

    fn build_ferry_pier(&mut self, at: Point) {
        match self.plan_ferry_pier(at) {
            Ok((dock, shore)) => {
                let id = self.transit.add_ferry_stop(dock, shore);
                self.treasury.pay_works(crate::ferry::PIER_COST_CENTS);
                self.events.push(SimEvent::FerryPierBuilt { id, cost_cents: crate::ferry::PIER_COST_CENTS });
            }
            Err(error) => self.reject_transit(error),
        }
    }

    fn set_ships(&mut self, port: u32, departures: u8, fare_cents: u16) {
        if !self.ferries_on() {
            return self.reject_transit(crate::transit::TransitError::Unavailable);
        }
        if !self.ports.iter().any(|p| p.service == port) {
            return self.reject_transit(crate::transit::TransitError::UnknownStation);
        }
        self.seaways.set(crate::ferry::ShipSettings { port, departures, fare_cents });
        self.events.push(SimEvent::ShipsChanged { port });
    }

    /// Bateaux pour un mois (centimes) : billets des navires, loyers des
    /// marinas ; entretien des ports, embarcadères, ferries, navires et
    /// marinas.
    fn ferry_month_cents(&self) -> (i64, i64, i64) {
        let days = self.config.days_per_month as i64;
        let fares = self.ship_flows().iter().map(|f| i64::from(f.outbound + f.visitors) * days * i64::from(self.seaways.settings(f.port).fare_cents)).sum();
        let marinas = self.services.iter().filter(|s| s.kind == ServiceKind::Marina).count() as i64;
        let ports = self.ports.len() as u32;
        let upkeep = i64::from(ports) * crate::ferry::PORT_UPKEEP_CENTS
            + self.transit.ferry_upkeep_cents(ports)
            + self.seaways.upkeep_cents()
            + marinas * crate::ferry::MARINA_UPKEEP_CENTS;
        (fares, marinas * i64::from(crate::ferry::MARINA_BERTHS) * crate::ferry::BERTH_FEE_CENTS, upkeep)
    }

    // ------------------------------------------------------------ avions

    /// Les avions comptent-ils (règles [`AIR_RULES`] et plus) ?
    #[must_use]
    pub fn air_on(&self) -> bool {
        self.rules >= AIR_RULES
    }

    /// Aéroports (identifiant, taille), dans l'ordre des services.
    #[must_use]
    pub fn airports(&self) -> Vec<(u32, crate::air::AirportClass)> {
        if !self.air_on() {
            return Vec::new();
        }
        self.services.iter().filter_map(|s| crate::air::AirportClass::of(s.kind).map(|c| (s.id, c))).collect()
    }

    /// Vols vers l'extérieur (règles 21 et plus).
    #[must_use]
    pub fn airways(&self) -> Option<&crate::air::Airways> {
        self.air_on().then_some(&self.airways)
    }

    /// Voyageurs par jour des vols des aéroports.
    #[must_use]
    pub fn flight_flows(&self) -> Vec<crate::air::FlightFlow> {
        if !self.air_on() {
            return Vec::new();
        }
        self.airways.flows(self.census.population, self.census.commercial_jobs)
    }

    /// Zones d'approche de tous les aéroports.
    #[must_use]
    pub fn approach_zones(&self) -> Vec<crate::air::ApproachZone> {
        if !self.air_on() {
            return Vec::new();
        }
        self.services.iter().filter_map(|s| crate::air::AirportClass::of(s.kind).map(|c| crate::air::approach_zones(c, &s.plot))).flatten().collect()
    }

    /// Limite de hauteur des bâtiments neufs sur une tuile.
    #[must_use]
    pub fn height_cap(&self, tile: TileId) -> Option<crate::air::HeightCap> {
        let zones = self.approach_zones();
        let (x, y) = self.zoning.grid().xy(tile)?;
        let size = self.config.tile_size_m;
        crate::air::height_cap(&zones, Point::new(crate::tile_center_in(x as i32, size), crate::tile_center_in(y as i32, size)))
    }

    fn set_flights(&mut self, airport: u32, departures: u8, fare_cents: u16) {
        if !self.air_on() {
            return self.reject_transit(crate::transit::TransitError::Unavailable);
        }
        let Some(class) = self.services.iter().find(|s| s.id == airport).and_then(|s| crate::air::AirportClass::of(s.kind)) else {
            return self.reject_transit(crate::transit::TransitError::UnknownStation);
        };
        self.airways.set(class, crate::air::FlightSettings { airport, departures, fare_cents });
        self.events.push(SimEvent::FlightsChanged { airport });
    }

    /// Avions pour un mois (centimes) : billets ; entretien des aéroports et
    /// des avions en service.
    fn air_month_cents(&self) -> (i64, i64) {
        let days = self.config.days_per_month as i64;
        let airports = self.airports();
        let fare = |id: u32| airports.iter().find(|a| a.0 == id).map_or(0, |&(id, class)| i64::from(self.airways.settings(id, class).fare_cents));
        let fares = self.flight_flows().iter().map(|f| i64::from(f.outbound + f.visitors) * days * fare(f.airport)).sum();
        let upkeep = airports.iter().map(|(_, c)| c.spec().upkeep_cents).sum::<i64>() + self.airways.upkeep_cents();
        (fares, upkeep)
    }

    // ------------------------------------------------------------ fret

    /// Le fret compte-t-il (règles [`FREIGHT_RULES`] et plus) ?
    #[must_use]
    pub fn freight_on(&self) -> bool {
        self.rules >= FREIGHT_RULES
    }

    /// Terminaux de fret (règles 22 et plus).
    #[must_use]
    pub fn freight(&self) -> Option<&crate::freight::Freight> {
        self.freight_on().then_some(&self.freight)
    }

    /// Bilan des marchandises du jour (vide sous les règles 22).
    #[must_use]
    pub fn goods(&self) -> crate::freight::Goods {
        if !self.freight_on() {
            return crate::freight::Goods::default();
        }
        let road_exit = !crate::coach::exits(&self.roads, self.map_m()).is_empty();
        self.freight.goods(self.census.industrial_jobs, self.census.commercial_jobs, self.census.population, road_exit)
    }

    /// Aéroport régional ou international, pour le fret aérien.
    fn cargo_airport(&self) -> bool {
        self.air_on() && self.services.iter().any(|s| matches!(s.kind, ServiceKind::RegionalAirport | ServiceKind::InternationalAirport))
    }

    /// Chemins des terminaux vers l'extérieur, refaits quand les voies,
    /// l'eau, les terminaux, les aéroports ou les réglages changent.
    fn refresh_freight(&mut self) {
        let terminals: Vec<(u32, crate::freight::TerminalKind)> =
            self.services.iter().filter_map(|s| crate::freight::TerminalKind::of(s.kind).map(|k| (s.id, k))).collect();
        let airport = self.cargo_airport();
        let key = terminals.iter().fold(u64::from(self.rails.revision()) | u64::from(self.water_key) << 32 ^ u64::from(airport) << 63, |h, (id, k)| {
            h.wrapping_mul(1_000_003).wrapping_add(u64::from(*id) << 2 | *k as u64)
        });
        if !self.freight.stale(key) {
            return;
        }
        let map_m = self.map_m();
        let exits = self.rails.exits(map_m);
        let inputs: Vec<crate::freight::TerminalInput> = terminals
            .iter()
            .map(|&(terminal, kind)| {
                let route = match kind {
                    crate::freight::TerminalKind::Rail => self.rails.station_track(terminal).and_then(|track| {
                        [false, true]
                            .into_iter()
                            .filter_map(|f| {
                                self.rails.shortest(
                                    (track, f),
                                    |(s, d)| self.rails.end_node(s, d).is_some_and(|n| exits.contains(&n)),
                                    u64::from(crate::freight::TerminalKind::Rail.spec().kph),
                                )
                            })
                            .min_by_key(|(p, ms)| (*ms, p.len()))
                            .map(|(route, _)| {
                                let length =
                                    route.iter().map(|(s, _)| self.rails.segment(*s).map_or(Fixed::ZERO, |g| g.length_m)).fold(Fixed::ZERO, |a, b| a + b);
                                (crate::freight::FreightRoute::Rail(route), length)
                            })
                    }),
                    crate::freight::TerminalKind::Port => {
                        let plot = self.services.iter().find(|s| s.id == terminal).map(|s| s.plot);
                        plot.and_then(|plot| self.dock_of(&plot)).and_then(|dock| self.water_map().to_edge(dock)).map(|route| {
                            let length = crate::ferry::length_of(&route);
                            (crate::freight::FreightRoute::Water(route), length)
                        })
                    }
                    crate::freight::TerminalKind::Air => None,
                };
                crate::freight::TerminalInput { terminal, kind, route }
            })
            .collect();
        self.freight.refresh(key, &inputs, airport);
    }

    fn set_freight(&mut self, terminal: u32, trips: u8) {
        if !self.freight_on() {
            return self.reject_transit(crate::transit::TransitError::Unavailable);
        }
        let Some(kind) = self.services.iter().find(|s| s.id == terminal).and_then(|s| crate::freight::TerminalKind::of(s.kind)) else {
            return self.reject_transit(crate::transit::TransitError::UnknownStation);
        };
        self.freight.set(kind, crate::freight::FreightSettings { terminal, trips });
        self.events.push(SimEvent::FreightChanged { terminal });
    }

    /// Fret pour un mois (centimes) : frais de manutention ; entretien des
    /// terminaux et de leurs voyages.
    fn freight_month_cents(&self) -> (i64, i64) {
        let days = self.config.days_per_month as i64;
        (self.freight.fees_cents(&self.goods()) * days, self.freight.upkeep_cents())
    }

    // ------------------------------------------------------------ train

    /// Les trains comptent-ils (règles [`RAIL_RULES`] et plus) ?
    #[must_use]
    pub fn rails_on(&self) -> bool {
        self.rules >= RAIL_RULES
    }

    /// Voies ferrées (règles [`RAIL_RULES`] et plus).
    #[must_use]
    pub fn rails(&self) -> Option<&crate::rail::RailNetwork> {
        self.rails_on().then_some(&self.rails)
    }

    /// Le métro compte-t-il (règles [`METRO_RULES`] et plus) ?
    #[must_use]
    pub fn metro_on(&self) -> bool {
        self.rules >= METRO_RULES
    }

    /// Voies de métro (règles [`METRO_RULES`] et plus).
    #[must_use]
    pub fn metro(&self) -> Option<&crate::rail::RailNetwork> {
        self.metro_on().then_some(&self.metro)
    }

    /// Trains de l'extérieur des gares (règles [`RAIL_RULES`] et plus).
    #[must_use]
    pub fn intercity(&self) -> Option<&crate::rail::Intercity> {
        self.rails_on().then_some(&self.intercity)
    }

    /// Passages à niveau entre voies au sol et routes.
    #[must_use]
    pub fn level_crossings(&self) -> Vec<crate::rail::LevelCrossing> {
        if !self.rails_on() {
            return Vec::new();
        }
        self.rails.level_crossings(&self.roads)
    }

    /// Voyageurs par jour des gares de train.
    #[must_use]
    pub fn train_flows(&self) -> Vec<crate::rail::TrainFlow> {
        if !self.rails_on() {
            return Vec::new();
        }
        self.intercity.flows(self.census.population, self.census.commercial_jobs)
    }

    fn map_m(&self) -> (Fixed, Fixed) {
        let tile = self.config.tile_size_m;
        (Fixed::from_int(self.zoning.width() as i32 * tile), Fixed::from_int(self.zoning.height() as i32 * tile))
    }

    /// Courbe d'une pose de `from` à `to` tirée vers `via` (droite si `via`
    /// est au milieu).
    #[must_use]
    pub fn rail_curve(from: Point, via: Point, to: Point) -> BezierCubic {
        let mid = Point::new((from.x + to.x).mul(Fixed::HALF), (from.y + to.y).mul(Fixed::HALF));
        if via.distance(mid) < Fixed::ONE {
            return BezierCubic::straight(from, to);
        }
        let k = Fixed::from_ratio(2, 3);
        let pull = |p: Point| Point::new(p.x + (via.x - p.x).mul(k), p.y + (via.y - p.y).mul(k));
        BezierCubic { p0: from, c0: pull(from), c1: pull(to), p1: to }
    }

    fn net(&self, net: Net) -> &crate::rail::RailNetwork {
        match net {
            Net::Train => &self.rails,
            Net::Metro => &self.metro,
        }
    }

    fn net_mut(&mut self, net: Net) -> &mut crate::rail::RailNetwork {
        match net {
            Net::Train => &mut self.rails,
            Net::Metro => &mut self.metro,
        }
    }

    /// Où accroche un bout de voie : un nœud existant (quel que soit son
    /// niveau : une rampe pour le métro), une voie du même niveau (coupée),
    /// sinon un point neuf (ramené sur le bord de la carte s'il en est
    /// proche, pour les trains).
    fn rail_end(&self, net: Net, p: Point, level: crate::rail::TrackLevel) -> RailEnd {
        let snap = Fixed::from_int(crate::rail::SNAP_M);
        let tracks = self.net(net);
        if let Some(n) = tracks.nearest_node(p, snap, |_| true) {
            return RailEnd::Node(n);
        }
        if let Some((seg, t, _)) = tracks.nearest(p, snap, |s| s.level() == level) {
            if let Some(s) = tracks.segment(seg) {
                return RailEnd::Split(seg, t, s.curve.eval(t));
            }
        }
        RailEnd::New(if net == Net::Train { crate::transmission::to_edge(p, self.map_m()) } else { p })
    }

    fn rail_end_pos(&self, net: Net, end: RailEnd) -> Point {
        match end {
            RailEnd::Node(n) => self.net(net).node(n).map_or(Point::default(), |n| n.pos),
            RailEnd::Split(_, _, p) | RailEnd::New(p) => p,
        }
    }

    /// Ce que donnerait une pose de voie ferrée, sans la faire.
    ///
    /// # Errors
    /// Voir [`crate::rail::RailError`].
    pub fn plan_rail(&self, from: Point, via: Point, to: Point, elevated: bool) -> Result<RailPlan, crate::rail::RailError> {
        self.plan_track(Net::Train, from, via, to, crate::rail::TrackLevel::of(elevated))
    }

    /// Ce que donnerait une pose de voie de métro, sans la faire.
    ///
    /// # Errors
    /// Voir [`crate::rail::RailError`].
    pub fn plan_metro(&self, from: Point, via: Point, to: Point, level: crate::rail::TrackLevel) -> Result<RailPlan, crate::rail::RailError> {
        self.plan_track(Net::Metro, from, via, to, level)
    }

    fn plan_track(&self, net: Net, from: Point, via: Point, to: Point, level: crate::rail::TrackLevel) -> Result<RailPlan, crate::rail::RailError> {
        use crate::rail::{RailError, TrackLevel};
        let on = match net {
            Net::Train => self.rails_on() && level != TrackLevel::Underground,
            Net::Metro => self.metro_on(),
        };
        if !on {
            return Err(RailError::Unavailable);
        }
        if !self.point_in_bounds(from) || !self.point_in_bounds(to) {
            return Err(RailError::NotOwned);
        }
        let (a, b) = (self.rail_end(net, from, level), self.rail_end(net, to, level));
        let (pa, pb) = (self.rail_end_pos(net, a), self.rail_end_pos(net, b));
        if pa.distance(pb) < Fixed::from_int(crate::rail::MIN_TRACK_M) || matches!((a, b), (RailEnd::Node(x), RailEnd::Node(y)) if x == y) {
            return Err(RailError::TooShort);
        }
        let shifted = Point::new(via.x + (pa.x + pb.x - from.x - to.x).mul(Fixed::HALF), via.y + (pa.y + pb.y - from.y - to.y).mul(Fixed::HALF));
        let curve = Self::rail_curve(pa, shifted, pb);
        let mut samples = Vec::new();
        curve.sample_into(curve.suggested_steps().max(64), &mut samples);
        if !samples.iter().all(|p| self.point_in_bounds(*p) && self.owns_point(*p)) {
            return Err(RailError::NotOwned);
        }
        // Un tunnel passe sous tout ; en surface, les services barrent la voie.
        if level != TrackLevel::Underground && self.service_in_the_way(&samples, Fixed::from_int(crate::rail::TRACK_REACH_M)) {
            return Err(RailError::ServiceInTheWay);
        }
        let crossings = match (net, level) {
            (Net::Train, TrackLevel::Ground) => {
                let found = self.roads.crossings(curve, &[]);
                if found.iter().any(|(s, _, _)| self.roads.segment(*s).is_some_and(|g| g.spec.class == RoadClass::Highway)) {
                    return Err(RailError::Highway);
                }
                found.len() as u32
            }
            // Le métro au sol ne croise aucune route : tunnel ou viaduc.
            (Net::Metro, TrackLevel::Ground) => {
                if !self.roads.crossings(curve, &[]).is_empty() {
                    return Err(RailError::Road);
                }
                0
            }
            _ => 0,
        };
        let length_m = curve.length();
        let per_m = match (net, level) {
            (Net::Train, TrackLevel::Elevated) => crate::rail::VIADUCT_CENTS_PER_M,
            (Net::Train, _) => crate::rail::TRACK_CENTS_PER_M,
            (Net::Metro, TrackLevel::Underground) => crate::metro::TUNNEL_CENTS_PER_M,
            (Net::Metro, TrackLevel::Elevated) => crate::metro::VIADUCT_CENTS_PER_M,
            (Net::Metro, TrackLevel::Ground) => crate::metro::GROUND_CENTS_PER_M,
        };
        let cost_cents = i64::from(length_m.ceil_to_int().max(1)) * per_m;
        if cost_cents > self.treasury.funds_cents {
            return Err(RailError::InsufficientFunds);
        }
        Ok(RailPlan { curve, length_m, cost_cents, crossings, elevated: level == TrackLevel::Elevated, level })
    }

    fn reject_rail(&mut self, error: crate::rail::RailError) {
        self.events.push(SimEvent::CommandRejected { error: CommandError::Rail(error) });
    }

    fn reject_track(&mut self, net: Net, error: crate::rail::RailError) {
        let error = match net {
            Net::Train => CommandError::Rail(error),
            Net::Metro => CommandError::Metro(error),
        };
        self.events.push(SimEvent::CommandRejected { error });
    }

    fn build_track(&mut self, net: Net, from: Point, via: Point, to: Point, level: crate::rail::TrackLevel) {
        let plan = match self.plan_track(net, from, via, to, level) {
            Ok(plan) => plan,
            Err(error) => return self.reject_track(net, error),
        };
        let node = |world: &mut Self, end: RailEnd| match end {
            RailEnd::Node(n) => n,
            RailEnd::Split(seg, t, p) => world.net_mut(net).split(seg, t).unwrap_or_else(|| world.net_mut(net).add_node(p)),
            RailEnd::New(p) => world.net_mut(net).add_node(p),
        };
        let (ea, eb) = (self.rail_end(net, from, level), self.rail_end(net, to, level));
        let a = node(self, ea);
        // Le premier bout a pu couper le tronçon visé par le second.
        let eb = match eb {
            RailEnd::Split(..) => self.rail_end(net, self.rail_end_pos(net, eb), level),
            other => other,
        };
        let b = node(self, eb);
        let curve = plan.curve;
        // Croisements au même niveau : la voie croisée est coupée, les deux
        // partagent un nœud (aiguillage ou croisement).
        let mut cuts: Vec<(Fixed, u32)> = Vec::new();
        let attach = Fixed::from_int(crate::rail::SNAP_M);
        for _ in 0..64 {
            let mut ignore = vec![a, b];
            ignore.extend(cuts.iter().map(|(_, n)| *n));
            let tracks = self.net(net);
            let next = tracks.crossings(curve, level, &ignore).into_iter().find(|(_, _, t)| {
                let p = curve.eval(*t);
                ignore.iter().all(|n| tracks.node(*n).is_none_or(|q| q.pos.distance(p) > attach))
            });
            let Some((seg, t_seg, t_new)) = next else { break };
            let Some(n) = self.net_mut(net).split(seg, t_seg) else { break };
            cuts.push((t_new, n));
        }
        cuts.sort_by_key(|(t, n)| (*t, *n));
        let mut chain = vec![(Fixed::ZERO, a)];
        chain.extend(cuts.iter().copied());
        chain.push((Fixed::ONE, b));
        let (mut rest, mut done) = (curve, Fixed::ZERO);
        let straight = curve.is_straight();
        for w in chain.windows(2) {
            let ((_, n0), (t1, n1)) = (w[0], w[1]);
            let piece = if t1 >= Fixed::ONE {
                rest
            } else {
                let (head, tail) = rest.split((t1 - done).div(Fixed::ONE - done));
                (rest, done) = (tail, t1);
                head
            };
            if n0 != n1 {
                let piece = if straight { BezierCubic::straight(piece.p0, piece.p1) } else { piece };
                self.net_mut(net).connect_at(n0, n1, piece, level, None);
            }
        }
        let demolished = if level == crate::rail::TrackLevel::Underground { 0 } else { self.clear_under_rail(curve) };
        self.treasury.pay_works(plan.cost_cents);
        self.rails_changed();
        let (length_m, cost_cents) = (plan.length_m, plan.cost_cents);
        self.events.push(match net {
            Net::Train => SimEvent::RailBuilt { length_m, elevated: plan.elevated, cost_cents, demolished },
            Net::Metro => SimEvent::MetroBuilt { length_m, level, cost_cents, demolished },
        });
    }

    /// Bâtiments que démolirait ce rectangle, avec leur parcelle : ceux dont
    /// la parcelle couvre le centre d'une de ses tuiles (règles 26 ; aucun
    /// avant, où un bâtiment tient sur sa tuile).
    #[must_use]
    pub fn parcels_under(&self, rect: Rect) -> Vec<(BuildingId, crate::service::Plot)> {
        let width = self.zoning.width();
        let inside = |t: &TileId| {
            let (x, y) = (t.raw() % width, t.raw() / width);
            (rect.min_x..=rect.max_x).contains(&x) && (rect.min_y..=rect.max_y).contains(&y)
        };
        let hit = |lot: &crate::lots::Lot| {
            let id = self.buildings.at(lot.tile)?;
            let plot = lot.plot();
            (inside(&lot.tile) || self.tiles_near(&plot, Fixed::ZERO).iter().any(inside)).then_some((id, plot))
        };
        self.lots.iter().filter(|l| l.is_parcel()).filter_map(hit).collect()
    }

    /// Tuile du bâtiment dont la parcelle contient `p`.
    #[must_use]
    pub fn building_tile_at(&self, p: Point) -> Option<TileId> {
        let size = self.config.tile_size_m;
        let (x, y) = (p.x.floor_to_int().div_euclid(size), p.y.floor_to_int().div_euclid(size));
        let tile = self.zoning.grid().tile_at(u32::try_from(x).ok()?, u32::try_from(y).ok()?)?;
        let built = |t: TileId| self.buildings.at(t).is_some();
        let parcel = || self.lots.iter().find(|l| l.is_parcel() && built(l.tile) && l.plot().contains(p, Fixed::ZERO)).map(|l| l.tile);
        // Une tuile porteuse peut dépasser sous la parcelle d'à côté.
        parcel().or_else(|| built(tile).then_some(tile))
    }

    /// Capacité d'un bâtiment par case de façade : sa densité, qui décide de
    /// son allure.
    #[must_use]
    pub fn building_density(&self, building: &Building) -> u32 {
        building.capacity / self.lots.at(building.tile).map_or(1, |l| u32::from(l.cells))
    }

    /// Démolit les bâtiments sous le rectangle et dézone leurs parcelles en
    /// entier (règles 26).
    fn bulldoze_parcels(&mut self, rect: Rect) -> u32 {
        let hit = self.parcels_under(rect);
        for (id, _) in &hit {
            self.buildings.remove(*id);
        }
        for (_, plot) in &hit {
            for tile in self.tiles_near(plot, Fixed::ZERO) {
                if !self.zone_locked(tile) {
                    self.zoning.set(tile, ZoneType::Unzoned);
                }
            }
        }
        hit.len() as u32
    }

    /// Démolit les bâtiments sous une voie et dézone leurs tuiles.
    fn clear_under_rail(&mut self, curve: BezierCubic) -> u32 {
        let tile = self.config.tile_size_m;
        let mut line = Vec::new();
        curve.sample_into(curve.suggested_steps().max(16), &mut line);
        let reach = Fixed::from_int(crate::rail::TRACK_REACH_M) + Fixed::from_ratio(tile, 2);
        let (width, height) = (self.zoning.width() as i32, self.zoning.height() as i32);
        let (mut lo, mut hi) = ((i32::MAX, i32::MAX), (i32::MIN, i32::MIN));
        for p in &line {
            let (x, y) = (p.x.floor_to_int().div_euclid(tile), p.y.floor_to_int().div_euclid(tile));
            lo = (lo.0.min(x - 2), lo.1.min(y - 2));
            hi = (hi.0.max(x + 2), hi.1.max(y + 2));
        }
        let mut removed = 0;
        for y in lo.1.max(0)..=hi.1.min(height - 1) {
            for x in lo.0.max(0)..=hi.0.min(width - 1) {
                let center = Point::new(crate::tile_center_in(x, tile), crate::tile_center_in(y, tile));
                if !line.windows(2).any(|w| crate::lots::distance_to_chord(center, w[0], w[1]) < reach) {
                    continue;
                }
                let Some(id) = self.zoning.grid().tile_at(x as u32, y as u32) else { continue };
                if let Some(b) = self.buildings.at(id) {
                    if self.buildings.remove(b).is_some() {
                        removed += 1;
                    }
                }
                self.zoning.set(id, ZoneType::Unzoned);
            }
        }
        removed
    }

    /// Les voies ont changé : parcelles, transports, trains à revoir.
    fn rails_changed(&mut self) {
        self.road_access_dirty = true;
        self.growth_candidates_dirty = true;
        self.transit.mark_dirty();
    }

    fn remove_track(&mut self, net: Net, at: Point) {
        use crate::rail::RailError;
        let on = match net {
            Net::Train => self.rails_on(),
            Net::Metro => self.metro_on(),
        };
        if !on {
            return self.reject_track(net, RailError::Unavailable);
        }
        let Some((seg, _, _)) = self.net(net).nearest(at, Fixed::from_int(crate::rail::SNAP_M), |_| true) else {
            return self.reject_track(net, RailError::NoTrack);
        };
        if self.net(net).segment(seg).is_some_and(|s| s.station.is_some()) {
            return self.reject_track(net, RailError::StationTrack);
        }
        let length_m = self.net_mut(net).remove(seg).map_or(Fixed::ZERO, |s| s.length_m);
        self.rails_changed();
        self.events.push(match net {
            Net::Train => SimEvent::RailRemoved { length_m },
            Net::Metro => SimEvent::MetroRemoved { length_m },
        });
    }

    /// Voie à quai d'une gare neuve : elle traverse l'emprise derrière le
    /// bâtiment et dépasse de chaque côté. Station de métro : son quai, en
    /// tunnel sous elle, dans l'axe de la rue.
    fn lay_station_track(&mut self, net: Net, station: u32) {
        let Some(plot) = self.services.iter().find(|s| s.id == station).map(|s| s.plot) else { return };
        let (depth, side, level, kind) = match net {
            Net::Train => (
                plot.half_depth - Fixed::from_int(crate::rail::STATION_TRACK_DEPTH_M),
                plot.half_width + Fixed::from_int(crate::rail::STATION_STUB_M),
                crate::rail::TrackLevel::Ground,
                crate::transit::StopKind::Train,
            ),
            Net::Metro => (Fixed::ZERO, Fixed::from_int(crate::metro::PLATFORM_HALF_M), crate::rail::TrackLevel::Underground, crate::transit::StopKind::Metro),
        };
        let (p, q) = (plot.at(-side, depth), plot.at(side, depth));
        let snap = Fixed::from_int(crate::rail::SNAP_M);
        let tracks = self.net_mut(net);
        let a = tracks.nearest_node(p, snap, |_| true).unwrap_or_else(|| tracks.add_node(p));
        let b = tracks.nearest_node(q, snap, |n| n != a).unwrap_or_else(|| tracks.add_node(q));
        let (pa, pb) = (tracks.node(a).map_or(p, |n| n.pos), tracks.node(b).map_or(q, |n| n.pos));
        tracks.connect_at(a, b, BezierCubic::straight(pa, pb), level, Some(station));
        if net == Net::Train {
            self.clear_under_rail(BezierCubic::straight(pa, pb));
        }
        // Gare de fret : une voie sans quai de voyageurs.
        if self.services.iter().any(|s| s.id == station && s.kind != ServiceKind::CargoStation) {
            self.transit.add_track_stop(plot.at(Fixed::ZERO, depth), kind);
        }
        self.rails_changed();
    }

    /// Gare (ou station de métro) démolie : sa voie à quai et son quai
    /// disparaissent.
    fn drop_station_track(&mut self, net: Net, station: u32, plot: crate::service::Plot) {
        let tracks: Vec<u32> = self.net(net).segments().filter(|(_, s)| s.station == Some(station)).map(|(id, _)| id).collect();
        for id in tracks {
            self.net_mut(net).remove(id);
        }
        let kind = if net == Net::Train { crate::transit::StopKind::Train } else { crate::transit::StopKind::Metro };
        let stop = self.transit.stops().iter().find(|s| s.kind == kind && plot.contains(s.at, Fixed::ONE)).map(|s| s.id);
        if let Some(id) = stop {
            self.transit.remove_stop(id);
        }
        self.rails_changed();
    }

    fn set_trains(&mut self, station: u32, departures: u8, fare_cents: u16) {
        if !self.rails_on() {
            return self.reject_rail(crate::rail::RailError::Unavailable);
        }
        if !self.services.iter().any(|s| s.id == station && s.kind == ServiceKind::TrainStation) {
            return self.reject_transit(crate::transit::TransitError::UnknownStation);
        }
        self.intercity.set(crate::rail::TrainSettings { station, departures, fare_cents });
        self.events.push(SimEvent::TrainsChanged { station });
    }

    /// Billets et entretien des trains pour un mois (centimes) : trains de
    /// l'extérieur ; voies, trains de ville et rames de l'extérieur.
    fn rail_month_cents(&self) -> (i64, i64) {
        let days = self.config.days_per_month as i64;
        let fares =
            self.train_flows().iter().map(|f| i64::from(f.outbound + f.visitors) * days * i64::from(self.intercity.settings(f.station).fare_cents)).sum();
        (fares, self.rails.upkeep_cents() + self.transit.train_upkeep_cents() + self.intercity.upkeep_cents())
    }

    fn build_bus_stop(&mut self, at: Point) {
        // Placement sur le réseau d'aujourd'hui (routes coupées ce tick).
        self.roads.ensure_topology();
        let size = (self.zoning.width(), self.zoning.height(), self.config.tile_size_m);
        if self.transit_on() {
            let taxis = self.taxi_inputs();
            self.refresh_transit(size, taxis.as_ref());
        }
        match self.plan_bus_stop(at) {
            Ok(place) => {
                let id = self.transit.add_stop(&self.roads, place, crate::transit::StopKind::Bus);
                self.treasury.pay_works(crate::transit::STOP_COST_CENTS);
                self.events.push(SimEvent::BusStopBuilt { id, cost_cents: crate::transit::STOP_COST_CENTS });
            }
            Err(error) => self.reject_transit(error),
        }
    }

    fn create_line(&mut self, mut stops: Vec<u32>) {
        if !self.transit_on() {
            return self.reject_transit(crate::transit::TransitError::Unavailable);
        }
        // Le dernier clic sur le premier arrêt ferme la boucle : il n'est
        // pas un arrêt de plus.
        if stops.len() > 2 && stops.first() == stops.last() {
            stops.pop();
        }
        match self.transit.check_stops(&stops) {
            Ok(()) => {
                let id = self.transit.add_line(stops);
                self.events.push(SimEvent::LineCreated { id });
                if self.progression_on() {
                    self.progression.line_created();
                    self.reach_milestones();
                }
            }
            Err(error) => self.reject_transit(error),
        }
    }

    /// Visites guidées : ajoute des points d'expansion ; les paliers tombent
    /// à la passe suivante (hors journal, ne pas utiliser en partie).
    #[doc(hidden)]
    pub fn grant_xp_for_tour(&mut self, xp: u64) {
        if self.progression_on() {
            self.progression.grant_xp_for_tour(xp);
        }
    }

    /// Longueur du réseau routier (m).
    fn road_length_m(&self) -> i64 {
        self.roads.segments().map(|(_, s)| s.length_m.raw() >> 16).sum()
    }

    /// Points d'expansion et paliers.
    fn step_progression(&mut self) {
        if !self.progression_on() || self.tick.raw() % crate::progression::ROUND_TICKS != 0 {
            return;
        }
        let road_m = self.road_length_m();
        self.progression.round(self.census.population, self.census.happiness, road_m);
        self.reach_milestones();
    }

    /// Verse les primes des paliers franchis.
    fn reach_milestones(&mut self) {
        for milestone in self.progression.advance() {
            let reward_cents = crate::progression::MILESTONE_REWARD_CENTS[usize::from(milestone)];
            self.treasury.funds_cents = self.treasury.funds_cents.saturating_add(reward_cents);
            self.events.push(SimEvent::MilestoneReached { milestone, reward_cents });
        }
    }

    fn education_on(&self) -> bool {
        self.rules >= EDUCATION_RULES && self.config.education_required
    }

    /// Élèves, inscriptions, niveau d'études ; part des habitants dont un
    /// enfant n'a pas d'école.
    fn step_education(&mut self) -> Fixed {
        if !self.education_on() {
            return Fixed::ZERO;
        }
        if self.education.due(self.tick) {
            let powered: Vec<bool> = (0..self.services.len()).map(|i| !self.power_on() || self.power.service_powered(i)).collect();
            let input = crate::education::EducationInputs {
                roads: &self.roads,
                lots: &self.lots,
                buildings: &self.buildings,
                services: &self.services,
                powered: &powered,
                ticks_per_day: self.config.ticks_per_day,
                now: self.tick,
            };
            self.education.update(&input);
        }
        self.education.unschooled_share(self.buildings.totals().population)
    }

    /// Écoles et niveau d'études (règles [`EDUCATION_RULES`] et plus).
    #[must_use]
    pub fn education(&self) -> Option<&crate::education::Education> {
        self.education_on().then_some(&self.education)
    }

    fn fire_on(&self) -> bool {
        self.rules >= FIRE_RULES && self.config.fire_required
    }

    /// Risque d'incendie selon la météo du moment (millièmes) : moitié moins
    /// sous la pluie ou la neige, moitié plus au-dessus de 25 °C.
    fn fire_weather_permille(&self) -> u64 {
        let Some(climate) = &self.climate else { return 1_000 };
        if climate.precipitation_mm() > 0 {
            500
        } else if climate.temperature_dc(self.calendar.hour_of_day(self.tick)) >= 250 {
            1_500
        } else {
            1_000
        }
    }

    /// Départs de feu, camions, dégâts ; retire les bâtiments détruits.
    fn step_fire(&mut self) {
        if !self.fire_on() || !self.fire.due(self.tick) {
            return;
        }
        let input = crate::fire::FireInputs {
            roads: &self.roads,
            lots: &self.lots,
            buildings: &self.buildings,
            services: &self.services,
            width: self.zoning.width(),
            height: self.zoning.height(),
            tile_size_m: self.config.tile_size_m,
            weather_permille: self.fire_weather_permille(),
            ticks_per_day: self.config.ticks_per_day,
            now: self.tick,
            air: self.rules >= HELICOPTER_RULES,
        };
        let report = self.fire.update(&input);
        for (index, id, arrive) in &report.sorties {
            if let (Some(service), Some(target)) = (self.services.get(*index), self.buildings.get(*id).and_then(|b| self.lots.at(b.tile)).map(|l| l.center)) {
                self.sorties.push(service.id, crate::heli::SortieKind::Fire, target, self.tick, *arrive);
            }
        }
        for id in report.ignited {
            self.events.push(SimEvent::FireStarted { id });
        }
        for id in report.destroyed {
            if let Some(b) = self.buildings.remove(id) {
                self.growth_candidates_dirty = true;
                self.events.push(SimEvent::BuildingBurnedDown { id, kind: b.kind, residents: b.occupants });
            }
        }
    }

    /// Note les sorties d'hélicoptère d'une tournée (service, case).
    fn note_sorties(&mut self, kind: crate::heli::SortieKind, sorties: &[(usize, u32)]) {
        let ms_per_tick = (86_400_000 / self.config.ticks_per_day.max(1)).max(1);
        for (index, slot) in sorties {
            let Some(service) = self.services.get(*index) else { continue };
            let Some(target) = self.buildings.get(BuildingId::new(*slot)).and_then(|b| self.lots.at(b.tile)).map(|l| l.center) else { continue };
            let flight = crate::heli::flight_ms(crate::heli::base_point(service), target).div_ceil(ms_per_tick);
            self.sorties.push(service.id, kind, target, self.tick, Tick::new(self.tick.raw() + flight));
        }
    }

    /// Sorties d'hélicoptère récentes (règles 41).
    #[must_use]
    pub fn sorties(&self) -> &crate::heli::Sorties {
        &self.sorties
    }

    /// Incendies et casernes (règles [`FIRE_RULES`] et plus).
    #[must_use]
    pub fn fire(&self) -> Option<&crate::fire::Fire> {
        self.fire_on().then_some(&self.fire)
    }

    /// Met le feu au bâtiment de la tuile `tile` (visites guidées : hors
    /// journal, ne pas utiliser en partie).
    #[doc(hidden)]
    pub fn ignite_for_tour(&mut self, tile: TileId) {
        if self.fire_on() && self.buildings.at(tile).is_some() {
            self.fire.ignite(tile.index(), self.tick);
        }
    }

    /// Police et criminalité (règles [`POLICE_RULES`] et plus).
    #[must_use]
    pub fn police(&self) -> Option<&crate::police::Police> {
        self.police_on().then_some(&self.police)
    }

    /// Santé de la ville (règles [`HEALTH_RULES`] et plus).
    #[must_use]
    pub fn health(&self) -> Option<&crate::health::Health> {
        self.health_on().then_some(&self.health)
    }

    /// Collecte des déchets (règles [`GARBAGE_RULES`] et plus).
    #[must_use]
    pub fn garbage(&self) -> Option<&crate::garbage::Garbage> {
        self.garbage_on().then_some(&self.garbage)
    }

    /// Route devant la façade du service d'indice `index` : segment et point.
    #[must_use]
    pub fn service_road(&self, index: usize) -> Option<(crate::ids::SegmentId, crate::road::Point)> {
        crate::garbage::service_road(&self.roads, self.services.get(index)?)
    }

    fn step_water(&mut self) -> (Fixed, Fixed, Fixed) {
        if !self.water_on() {
            return (Fixed::ZERO, Fixed::ZERO, Fixed::ZERO);
        }
        if self.water.due(self.tick) {
            let sites: Vec<crate::waterworks::WaterSite> = (0..self.services.len()).map(|i| self.water_site(i)).collect();
            let input = crate::waterworks::WaterInputs {
                roads: &self.roads,
                lots: &self.lots,
                buildings: &self.buildings,
                services: &self.services,
                sites: &sites,
                now: self.tick,
            };
            self.water.update(&input);
        }
        self.water.shares(self.buildings.totals().population)
    }

    /// Ce que l'eau doit savoir du service d'indice `index`.
    fn water_site(&self, index: usize) -> crate::waterworks::WaterSite {
        let service = &self.services[index];
        let kind = service.kind;
        let powered = !self.power_on() || self.power.service_powered(index);
        let shore_cm = if kind.needs_shore() { self.shore_level_cm(&service.plot) } else { None };
        let aquifer = if kind.draws_groundwater() { self.aquifer_under(&service.plot) } else { Fixed::ZERO };
        // Nappe sous un sol pollué (règles de la pollution).
        let fouled = kind.draws_groundwater() && self.pollution_on() && {
            let size = self.config.tile_size_m;
            let (x, y) = (service.plot.center.x.floor_to_int().div_euclid(size), service.plot.center.y.floor_to_int().div_euclid(size));
            self.pollution.ground_permille(x.max(0) as u32, y.max(0) as u32) > crate::pollution::GROUND_FOULS_WATER
        };
        crate::waterworks::WaterSite { shore_cm, aquifer, powered, fouled }
    }

    /// Niveau de l'eau de surface la plus haute à portée d'une emprise (cm).
    pub(crate) fn shore_level_cm(&self, plot: &crate::service::Plot) -> Option<i32> {
        self.tiles_near(plot, Fixed::from_int(crate::waterworks::SHORE_REACH_M)).into_iter().filter_map(|t| self.terrain().water_level_cm(t)).max()
    }

    /// Richesse de la nappe au centre d'une emprise ; pleine sur une carte
    /// sans ressources (nappe uniforme).
    fn aquifer_under(&self, plot: &crate::service::Plot) -> Fixed {
        let Some(resources) = &self.resources else { return Fixed::ONE };
        let size = self.config.tile_size_m;
        let (x, y) = (plot.center.x.floor_to_int().div_euclid(size), plot.center.y.floor_to_int().div_euclid(size));
        match (u32::try_from(x), u32::try_from(y)) {
            (Ok(x), Ok(y)) => resources.richness(Resource::Groundwater, x, y),
            _ => Fixed::ZERO,
        }
    }

    /// Eau et égouts de la ville (règles [`WATER_RULES`] et plus, s'ils sont
    /// exigés).
    #[must_use]
    pub fn water(&self) -> Option<&crate::waterworks::WaterGrid> {
        self.water_on().then_some(&self.water)
    }

    /// Eau reçue par le bâtiment de cette tuile ; propre quand l'eau ne
    /// compte pas.
    #[must_use]
    pub fn tap(&self, tile: TileId) -> crate::waterworks::Tap {
        if self.water_on() { self.water.tap(tile.index()) } else { crate::waterworks::Tap::Clean }
    }

    /// Électricité de la ville (règles [`POWER_RULES`] et plus, si elle est
    /// exigée).
    #[must_use]
    pub fn power(&self) -> Option<&crate::power::PowerGrid> {
        self.power_on().then_some(&self.power)
    }

    /// Le bâtiment de cette tuile a-t-il du courant ? Toujours vrai quand
    /// l'électricité ne compte pas.
    #[must_use]
    pub fn has_power(&self, tile: TileId) -> bool {
        !self.power_on() || self.power.is_powered(tile.index())
    }

    fn step_climate(&mut self) {
        let Some(climate) = &mut self.climate else { return };
        climate.step(&self.calendar, self.tick);
        let month = self.calendar.month(self.tick);
        if month > 0 && self.calendar.is_month_start(self.tick) && Climate::season(month) != Climate::season(month - 1) {
            self.events.push(SimEvent::SeasonChanged { season: Climate::season(month) });
        }
    }

    /// Crue du mois : annonce, montée, dégâts au plus haut, décrue.
    fn step_flood(&mut self) {
        if self.natural_water.is_empty() {
            return;
        }
        let Some(seed) = self.worldgen.as_ref().map(WorldGen::seed) else { return };
        let month_ticks = self.calendar.ticks_per_month();
        let (month, t) = (self.tick.raw() / month_ticks, self.tick.raw() % month_ticks);
        let peak = water::flood_of_month(seed, month).map(|cm| cm * (100 - flood_cut_percent(&self.dams)) / 100);
        if peak.is_none() && self.flood_rise_cm == 0 {
            return;
        }
        let peak = peak.unwrap_or(0);
        if t == month_ticks * 2 / 10 {
            self.events.push(SimEvent::FloodAnnounced { rise_cm: peak });
        }
        let rise = water::rise_at(peak, t, month_ticks);
        if rise != self.flood_rise_cm {
            match (self.flood_rise_cm, rise) {
                (0, _) => self.events.push(SimEvent::FloodStarted),
                (_, 0) => {
                    self.growth_candidates_dirty = true;
                    self.events.push(SimEvent::FloodEnded);
                }
                _ => {}
            }
            self.flood_rise_cm = rise;
            self.show_water();
        }
        if t == month_ticks * 55 / 100 && rise > 0 {
            self.flood_damage();
        }
    }

    /// Au plus haut de la crue : logements évacués, nettoyage à payer.
    fn flood_damage(&mut self) {
        let hit: Vec<BuildingId> = self.buildings.iter().filter(|(_, b)| self.is_flooded(b.tile)).map(|(id, _)| id).collect();
        if hit.is_empty() {
            return;
        }
        let mut evacuated = 0;
        for id in &hit {
            if self.buildings.get(*id).is_some_and(|b| b.is_household()) {
                evacuated += self.buildings.set_occupants(*id, 0).unwrap_or(0);
            }
        }
        let cost_cents = hit.len() as i64 * water::CLEANUP_CENTS;
        self.treasury.pay_works(cost_cents);
        self.events.push(SimEvent::FloodDamage { buildings: hit.len() as u32, evacuated, cost_cents });
    }

    fn build_dam(&mut self, from: Point, to: Point) {
        match self.plan_dam(from, to) {
            Ok(dam) => {
                let cost_cents = dam.cost_cents;
                self.dams.push(Dam { id: self.next_dam, ..dam });
                self.next_dam += 1;
                self.treasury.pay_works(cost_cents);
                self.settle_water();
                self.events.push(SimEvent::DamBuilt { cost_cents });
            }
            Err(error) => self.events.push(SimEvent::CommandRejected { error: CommandError::Dam(error) }),
        }
    }

    fn remove_dam(&mut self, id: u32) {
        let count = self.dams.len();
        self.dams.retain(|d| d.id != id);
        if self.dams.len() < count {
            self.settle_water();
            self.events.push(SimEvent::DamRemoved);
        }
    }

    fn build_service(&mut self, kind: ServiceKind, at: Point) {
        // Les parcelles des bâtiments voisins doivent suivre les routes.
        self.refresh_road_access();
        match self.plan_service(kind, at) {
            Ok(plan) => {
                for change in &plan.changes {
                    self.terrain.set_altitude_cm(change.tile, change.after);
                }
                if !plan.changes.is_empty() {
                    self.relief_changed(&plan.changes);
                }
                let id = self.next_service;
                self.services.push(Service { id, kind, plot: plan.plot, modules: crate::module::Modules::default() });
                self.next_service += 1;
                if kind == ServiceKind::TrainStation && self.rails_on() {
                    self.lay_station_track(Net::Train, id);
                }
                if kind == ServiceKind::CargoStation && self.freight_on() {
                    self.lay_station_track(Net::Train, id);
                }
                if kind == ServiceKind::SubwayStation && self.metro_on() {
                    self.lay_station_track(Net::Metro, id);
                }
                if kind == ServiceKind::FerryPort && self.ferries_on() {
                    if let Some(dock) = self.dock_of(&plan.plot) {
                        let shore = plan.plot.at(Fixed::ZERO, -plan.plot.half_depth);
                        let stop = self.transit.add_ferry_stop(dock, shore);
                        self.ports.push(crate::ferry::Dock { service: id, stop, dock, shore });
                    }
                }
                self.refresh_service_tiles();
                // Rien ne pousse plus ici.
                let covered: Vec<TileId> = self.service_tiles.iter().map(|t| TileId::new(*t)).collect();
                for tile in covered {
                    self.zoning.set(tile, ZoneType::Unzoned);
                }
                self.treasury.pay_works(plan.cost_cents);
                self.events.push(SimEvent::ServiceBuilt { kind, cost_cents: plan.cost_cents });
                if self.progression_on() {
                    self.progression.service_built(kind);
                    self.reach_milestones();
                }
            }
            Err((error, _)) => self.events.push(SimEvent::CommandRejected { error: CommandError::Service(error) }),
        }
    }

    /// Les modules de services s'achètent-ils (règles 38) ?
    #[must_use]
    pub const fn modules_on(&self) -> bool {
        self.rules >= MODULE_RULES
    }

    /// Prix d'un module sur un service, ou pourquoi il est refusé.
    ///
    /// # Errors
    /// Règles trop anciennes, service absent, module étranger à ce genre,
    /// déjà construit, ou pas assez d'argent.
    pub fn plan_module(&self, service: u32, module: crate::module::ServiceModule) -> Result<i64, crate::module::ModuleError> {
        use crate::module::ModuleError as E;
        if !self.modules_on() || self.rules < module.rules() {
            return Err(E::Unavailable);
        }
        let s = self.services.iter().find(|s| s.id == service).ok_or(E::NoService)?;
        if !module.fits(s.kind) {
            return Err(E::NotForService);
        }
        if s.modules.has(module) {
            return Err(E::AlreadyBuilt);
        }
        let cost = module.cost_cents(s.kind);
        if cost > self.treasury.funds_cents {
            return Err(E::InsufficientFunds);
        }
        if module.is_extension() {
            self.plan_extension(s, module).map_err(E::of_ground)?;
        }
        Ok(cost)
    }

    /// Somme rendue si l'on démolissait ce module maintenant.
    #[must_use]
    pub fn module_refund_cents(&self, service: u32, module: crate::module::ServiceModule) -> Option<i64> {
        let built = self.services.iter().find(|s| s.id == service)?.modules.get(module)?;
        let age = self.tick.elapsed_since(built.built);
        let permille = crate::module::refund_permille(age, self.calendar.ticks_per_month());
        Some(built.paid_cents.saturating_mul(permille as i64) / 1_000)
    }

    fn build_module(&mut self, service: u32, module: crate::module::ServiceModule) {
        match self.plan_module(service, module) {
            Ok(cost_cents) => {
                let tick = self.tick;
                // Extension : emprise accolée, mise à plat.
                let ground = match self.services.iter().find(|s| s.id == service) {
                    Some(s) if module.is_extension() => self.plan_extension(s, module).ok(),
                    _ => None,
                };
                let Some(s) = self.services.iter_mut().find(|s| s.id == service) else { return };
                if !s.modules.insert(crate::module::BuiltModule { module, built: tick, paid_cents: cost_cents, plot: ground.as_ref().map(|g| g.0) }) {
                    return;
                }
                let kind = s.kind;
                if let Some((_, changes)) = ground {
                    for change in &changes {
                        self.terrain.set_altitude_cm(change.tile, change.after);
                    }
                    if !changes.is_empty() {
                        self.relief_changed(&changes);
                    }
                    self.refresh_service_tiles();
                }
                self.treasury.pay_works(cost_cents);
                self.events.push(SimEvent::ModuleBuilt { kind, module, cost_cents });
            }
            Err(error) => self.events.push(SimEvent::CommandRejected { error: CommandError::Module(error) }),
        }
    }

    fn remove_module(&mut self, service: u32, module: crate::module::ServiceModule) {
        use crate::module::ModuleError as E;
        let error = if !self.modules_on() {
            Some(E::Unavailable)
        } else {
            match self.services.iter().find(|s| s.id == service) {
                None => Some(E::NoService),
                Some(s) if !s.modules.has(module) => Some(E::NotBuilt),
                Some(_) => None,
            }
        };
        if let Some(error) = error {
            self.events.push(SimEvent::CommandRejected { error: CommandError::Module(error) });
            return;
        }
        let refund_cents = self.module_refund_cents(service, module).unwrap_or(0);
        let Some(s) = self.services.iter_mut().find(|s| s.id == service) else { return };
        let removed = s.modules.remove(module);
        let kind = s.kind;
        if removed.is_some_and(|b| b.plot.is_some()) {
            self.refresh_service_tiles();
        }
        self.treasury.pay_works(-refund_cents);
        self.events.push(SimEvent::ModuleRemoved { kind, module, refund_cents });
    }

    fn remove_service(&mut self, id: u32) {
        if let Some(i) = self.services.iter().position(|s| s.id == id) {
            let service = self.services.remove(i);
            let kind = service.kind;
            if kind == ServiceKind::TrainStation && self.rails_on() {
                self.drop_station_track(Net::Train, service.id, service.plot);
            }
            if kind == ServiceKind::SubwayStation && self.metro_on() {
                self.drop_station_track(Net::Metro, service.id, service.plot);
            }
            if let Some(k) = self.ports.iter().position(|p| p.service == service.id) {
                let port = self.ports.remove(k);
                self.transit.remove_stop(port.stop);
            }
            if kind.is_airport() {
                self.airways.forget(service.id);
            }
            if kind.is_freight() {
                self.freight.forget(service.id);
                if kind == ServiceKind::CargoStation && self.rails_on() {
                    self.drop_station_track(Net::Train, service.id, service.plot);
                }
            }
            self.refresh_service_tiles();
            self.events.push(SimEvent::ServiceRemoved { kind });
        }
    }

    fn refresh_service_tiles(&mut self) {
        self.parcels_dirty = true;
        self.service_tiles = self.services.iter().flat_map(Service::plots).flat_map(|p| self.tiles_near(&p, Fixed::ZERO)).map(TileId::raw).collect();
        self.growth_candidates_dirty = true;
    }

    /// Le relief a changé : constructibilité et rendu à revoir.
    fn relief_changed(&mut self, changes: &[HeightChange]) {
        // L'eau ne bouge que si l'on creuse ou comble à son contact ; une
        // grande partie des gestes s'en passe.
        if !self.natural_water.is_empty() {
            let w = self.terrain.width() as usize;
            let h = self.terrain.height() as usize;
            let wet = |i: usize| self.calm_water[i] != crate::relief::DRY || self.resting_water[i] != crate::relief::DRY;
            let touches = changes.iter().any(|c| {
                let i = c.tile.index();
                wet(i) || c.after <= 0 || water::around(i, w, h).any(wet)
            });
            if touches {
                self.settle_water();
            } else {
                for c in changes {
                    let i = c.tile.index();
                    self.water_ground[i] = self.terrain.altitude_cm(c.tile).unwrap_or(0);
                }
                self.flood_risk = std::sync::OnceLock::new();
                // En crue, l'eau visible va plus loin que l'eau au repos.
                let flooded = |i: usize| self.terrain.water().is_some_and(|g| g.as_slice()[i] != crate::relief::DRY);
                if self.flood_rise_cm > 0 && changes.iter().any(|c| flooded(c.tile.index()) || water::around(c.tile.index(), w, h).any(flooded)) {
                    self.show_water();
                }
            }
        }
        self.terrain_revision = self.terrain_revision.wrapping_add(1);
        self.growth_candidates_dirty = true;
        self.water_changed();
    }

    /// Annule le dernier geste, s'il est encore réversible en entier.
    fn undo(&mut self) {
        let error = match self.history.last() {
            None => Some(TerraformError::NothingToUndo),
            Some(edit) => (!edit.changes.iter().all(|c| self.can_revert(c))).then_some(TerraformError::UndoBlocked),
        };
        if let Some(error) = error {
            self.events.push(SimEvent::CommandRejected { error: CommandError::Terraform(error) });
            return;
        }
        let Some(edit) = self.history.pop() else { return };
        for change in edit.changes.iter().rev() {
            self.revert(change);
        }
        self.treasury.pay_works(-edit.cost_cents);
        self.events.push(SimEvent::Undone { refund_cents: edit.cost_cents });
    }

    fn can_revert(&self, change: &Change) -> bool {
        match change {
            Change::Heights(list) => self.heights_unlocked(list),
            Change::Paint(_) | Change::Zones(_) => true,
            Change::Roads(edit) => self.roads.can_restore(&edit.change) && !self.built_along(&edit.change, edit.tick),
        }
    }

    /// Un bâtiment commencé depuis `since` est-il servi par une route que
    /// `change` a créée ?
    fn built_along(&self, change: &crate::road::RoadChange, since: Tick) -> bool {
        let created: Vec<SegmentId> = change.created().collect();
        self.lots.iter().any(|lot| {
            created.contains(&lot.segment) && self.buildings.at(lot.tile).and_then(|id| self.buildings.get(id)).is_some_and(|b| b.started_at >= since)
        })
    }

    /// Les routes s'annulent-elles (règles 28) ?
    #[must_use]
    pub const fn road_undo_on(&self) -> bool {
        self.rules >= ROAD_UNDO_RULES
    }

    /// Les carrefours se règlent-ils (règles 34) ?
    #[must_use]
    pub const fn junction_on(&self) -> bool {
        self.rules >= JUNCTION_RULES
    }

    /// Les échangeurs se posent-ils (règles 30) ?
    #[must_use]
    pub const fn interchange_on(&self) -> bool {
        self.rules >= INTERCHANGE_RULES
    }

    /// Exécute un geste sur les routes ; à partir des règles 28, ce qu'il a
    /// changé entre dans l'historique.
    fn road_gesture(&mut self, gesture: impl FnOnce(&mut Self)) {
        if !self.road_undo_on() {
            gesture(self);
            return;
        }
        let mark = self.roads.mark();
        let events = self.events.len();
        gesture(self);
        if let Some(change) = self.roads.changes_since(&mark) {
            // Règles 36 : le geste se paie ; sans l'argent, il est défait.
            let cost_cents = if self.road_prices_on() && self.config.road_prices { self.road_change_cents(&change) } else { 0 };
            let edit = Change::Roads(Box::new(RoadEdit { change, tick: self.tick }));
            if cost_cents > self.treasury.funds_cents {
                self.revert(&edit);
                self.events.truncate(events);
                self.events.push(SimEvent::CommandRejected { error: CommandError::Road(RoadError::InsufficientFunds) });
                return;
            }
            self.treasury.pay_works(cost_cents);
            if let Change::Roads(road_edit) = &edit {
                self.carry_wear(&road_edit.change);
            }
            self.history.push(Edit { changes: vec![edit], cost_cents });
        }
    }

    /// Change le type d'une route sans la démolir (règles 28).
    /// Le type tel que ces règles l'admettent : sans profil en travers
    /// avant les règles 32.
    fn ruled_spec(&self, spec: RoadSpec) -> RoadSpec {
        if self.rules >= PROFILE_RULES { spec } else { RoadSpec { features: crate::road::RoadFeatures::NONE, ..spec } }
    }

    fn replace_road(&mut self, segment: SegmentId, spec: RoadSpec) {
        let spec = self.ruled_spec(spec);
        if !self.road_undo_on() {
            self.events.push(SimEvent::CommandRejected { error: CommandError::Road(RoadError::NotReplaceable) });
            return;
        }
        // Une route plus large ne doit pas mordre sur un service.
        let mut samples = Vec::new();
        if let Some(seg) = self.roads.segment(segment) {
            if spec.reach_m() > seg.spec.reach_m() && !self.services.is_empty() {
                seg.curve.sample_into(seg.curve.suggested_steps().max(64), &mut samples);
            }
        }
        if self.service_in_the_way(&samples, spec.reach_m()) {
            self.events.push(SimEvent::CommandRejected { error: CommandError::Service(ServiceError::UnderRoad) });
            return;
        }
        self.road_gesture(|w| match w.roads.replace_spec(segment, spec) {
            Ok(()) => {
                w.roads.ensure_topology();
                w.road_access_dirty = true;
                w.transit.mark_dirty();
                w.events.push(SimEvent::RoadReplaced { segment, spec });
            }
            Err(error) => w.events.push(SimEvent::CommandRejected { error: CommandError::Road(error) }),
        });
    }

    fn revert(&mut self, change: &Change) {
        match change {
            // Les tuiles bâties ou rezonées depuis gardent leur zone.
            Change::Zones(list) => {
                for c in list {
                    if !self.zone_locked(c.tile) && self.zoning.cells(c.tile) == Some(c.after) {
                        self.zoning.set_cells(c.tile, c.before);
                    }
                }
                self.growth_candidates_dirty = true;
            }
            Change::Paint(list) => {
                for c in list {
                    self.set_paint(c.tile, c.before);
                }
                self.paint_revision = self.paint_revision.wrapping_add(1);
            }
            Change::Heights(list) => {
                for c in list {
                    self.terrain.set_altitude_cm(c.tile, c.before);
                }
                self.relief_changed(list);
            }
            Change::Roads(edit) => {
                self.roads.restore(&edit.change);
                self.roads.ensure_topology();
                self.road_access_dirty = true;
                self.next_road_opening = self.roads.next_opening(self.tick);
                self.transit.mark_dirty();
            }
        }
    }

    fn build_roundabout(&mut self, center: Point, radius_m: Fixed, spec: RoadSpec, island: crate::road::RoundaboutIsland) {
        let spec = self.ruled_spec(spec);
        let reach = Point::new(radius_m, radius_m);
        let corners = [Point::new(center.x - reach.x, center.y - reach.y), Point::new(center.x + reach.x, center.y + reach.y)];
        if !corners.iter().all(|p| self.point_in_bounds(*p)) {
            self.events.push(SimEvent::CommandRejected { error: CommandError::OutOfBounds });
            return;
        }
        let sides = [Point::new(reach.x, -reach.y), Point::new(-reach.x, reach.y)].map(|d| Point::new(center.x + d.x, center.y + d.y));
        if !corners.iter().chain(&sides).all(|p| self.owns_point(*p)) {
            self.events.push(SimEvent::CommandRejected { error: CommandError::NotOwned });
            return;
        }
        if self.service_in_the_way(&[center], radius_m + spec.reach_m()) {
            self.events.push(SimEvent::CommandRejected { error: CommandError::Service(ServiceError::UnderRoad) });
            return;
        }
        // Règles 42 : raccordé aux routes qu'il croise.
        let placed = if self.rules >= ROUNDABOUT_RULES {
            self.roads.place_roundabout(center, radius_m, spec, island)
        } else {
            self.roads.add_roundabout(center, radius_m, spec)
        };
        match placed {
            Ok(segments) => {
                self.next_road_opening = self.roads.next_opening(self.tick);
                self.transit.mark_dirty();
                for segment in &segments {
                    self.schedule_road_works(*segment);
                }
                self.roads.ensure_topology();
                self.road_access_dirty = true;
                self.events.push(SimEvent::RoundaboutBuilt { center, segments: segments.len() as u32 });
            }
            Err(error) => self.events.push(SimEvent::CommandRejected { error: CommandError::Road(error) }),
        }
    }

    /// Met un segment neuf en chantier (si la configuration le demande).
    fn schedule_road_works(&mut self, segment: SegmentId) {
        if !self.config.road_construction || self.rules >= INSTANT_ROADS_RULES {
            return;
        }
        let Some(seg) = self.roads.segment(segment) else { return };
        let opens_at = Tick::new(self.tick.raw() + seg.spec.construction_ticks(seg.length_m));
        self.roads.set_opens_at(segment, opens_at);
        self.next_road_opening = Some(self.next_road_opening.map_or(opens_at, |t| t.min(opens_at)));
    }

    /// Fin de chantier : la desserte est recalculée quand une route ouvre.
    fn open_finished_roads(&mut self) {
        let Some(at) = self.next_road_opening else { return };
        if self.tick < at {
            return;
        }
        let count = self.roads.segments().filter(|(_, s)| s.opens_at == at).count() as u32;
        self.road_access_dirty = true;
        self.next_road_opening = self.roads.next_opening(self.tick);
        self.events.push(SimEvent::RoadsOpened { count });
    }

    fn build_road(&mut self, from: Point, to: Point, from_handle: Point, to_handle: Point, spec: RoadSpec, elevation: [Fixed; 2]) {
        let spec = self.ruled_spec(spec);
        if !self.point_in_bounds(from) || !self.point_in_bounds(to) {
            self.events.push(SimEvent::CommandRejected { error: CommandError::OutOfBounds });
            return;
        }
        let mut samples = Vec::new();
        if self.territory.is_some() || !self.services.is_empty() {
            let curve = BezierCubic::from_handles(from, from_handle, to, to_handle);
            curve.sample_into(curve.suggested_steps().max(64), &mut samples);
        }
        // Un tunnel passe sous les services.
        let depth = Fixed::from_int(-crate::road::TUNNEL_DEPTH_M);
        let tunnel = elevation.iter().all(|e| *e <= depth);
        if !tunnel && self.service_in_the_way(&samples, spec.reach_m()) {
            self.events.push(SimEvent::CommandRejected { error: CommandError::Service(ServiceError::UnderRoad) });
            return;
        }
        if self.territory.is_some() && !samples.iter().all(|p| self.owns_point(*p)) {
            self.events.push(SimEvent::CommandRejected { error: CommandError::NotOwned });
            return;
        }
        let snap = self.config.road_snap_radius_m;
        let (a, a_is_new) = self.node_on_network(from, snap, spec, elevation[0]);
        let (b, b_is_new) = self.node_on_network(to, snap, spec, elevation[1]);
        // Une poignée n'est appliquée qu'à un nœud **créé** par cette commande :
        // toucher la poignée d'un carrefour existant déformerait les routes
        // voisines, ce qui est un geste d'édition distinct (itération 2, outil
        // de poignées).
        if a_is_new {
            let _ = self.roads.set_node_handle(a, from_handle);
        }
        if b_is_new {
            let _ = self.roads.set_node_handle(b, to_handle);
        }
        if a == b {
            self.events.push(SimEvent::CommandRejected { error: CommandError::Road(RoadError::SelfLoop) });
            return;
        }
        // La route suit les tangentes de *la commande* : un nœud existant
        // garde sa poignée pour ses routes, mais une branche qui s'y raccorde
        // n'en hérite pas (sinon elle arriverait le long de la route courbe
        // au lieu de la croiser).
        let (Some(na), Some(nb)) = (self.roads.node(a).copied(), self.roads.node(b).copied()) else { return };
        let curve = BezierCubic::from_handles(na.pos, from_handle, nb.pos, to_handle);
        // Hauteur de la nouvelle route le long de son tracé : celle des
        // nœuds (un nœud existant garde la sienne).
        let level_at = |t: Fixed| na.elevation + (nb.elevation - na.elevation).mul(t);
        let separation = Fixed::from_int(crate::road::GRADE_SEPARATION_M);
        // Croisements : chaque route croisée est coupée et la nouvelle route
        // passe par le nœud commun (vrai carrefour). Les autoroutes ne
        // croisent rien à niveau (ponts à venir).
        let attach = Self::ATTACH_RADIUS_M.max(snap);
        let mut cuts: Vec<(Fixed, NodeId)> = Vec::new();
        if spec.class != RoadClass::Highway {
            for _ in 0..64 {
                let mut ignore = vec![a, b];
                ignore.extend(cuts.iter().map(|(_, n)| *n));
                let pos = |n: NodeId, roads: &RoadNetwork| roads.node(n).map(|n| n.pos);
                let next = self.roads.crossings(curve, &ignore).into_iter().find(|(seg, t_seg, t_new)| {
                    let p = curve.eval(*t_new);
                    let highway = self.roads.segment(*seg).is_some_and(|s| s.spec.class == RoadClass::Highway);
                    // Assez d'écart de hauteur : l'une passe au-dessus de l'autre.
                    let apart = (self.roads.elevation_at(*seg, *t_seg) - level_at(*t_new)).abs() >= separation;
                    !highway && !apart && ignore.iter().all(|n| pos(*n, &self.roads).is_none_or(|q| q.distance(p) > attach))
                });
                let Some((seg, t_seg, t_new)) = next else { break };
                let p = curve.eval(t_new);
                let Some(s) = self.roads.segment(seg).copied() else { break };
                // Un carrefour existant tout proche sur la route croisée : on
                // s'y rattache (deux carrefours à quelques mètres l'un de
                // l'autre n'ont pas la place de leurs arrondis).
                let merge = Self::JUNCTION_MERGE_M;
                let near = [s.a, s.b]
                    .into_iter()
                    .filter(|n| pos(*n, &self.roads).is_some_and(|q| q.distance(p) <= merge))
                    .min_by_key(|n| pos(*n, &self.roads).map_or(Fixed::from_int(i32::MAX / 2), |q| q.distance(p)).raw());
                let node = match near {
                    Some(n) => n,
                    None => match self.roads.split_segment(seg, t_seg) {
                        Ok(n) => n,
                        Err(_) => break,
                    },
                };
                cuts.push((t_new, node));
            }
        }
        cuts.sort_by_key(|(t, n)| (*t, n.raw()));
        // Morceaux de la nouvelle route entre carrefours successifs.
        let mut chain = vec![(Fixed::ZERO, a)];
        chain.extend(cuts.iter().copied());
        chain.push((Fixed::ONE, b));
        let straight = curve.is_straight();
        let mut rest = curve;
        let mut done = Fixed::ZERO;
        let mut built = Vec::new();
        for w in chain.windows(2) {
            let ((_, n0), (t1, n1)) = (w[0], w[1]);
            let piece = if t1 >= Fixed::ONE {
                rest
            } else {
                let local = (t1 - done).div(Fixed::ONE - done);
                let (head, tail) = rest.split(local);
                rest = tail;
                done = t1;
                head
            };
            // Le morceau commence et finit exactement sur ses nœuds (un
            // carrefour rattaché peut être à quelques mètres du croisement).
            let piece = match (self.roads.node(n0).map(|n| n.pos), self.roads.node(n1).map(|n| n.pos)) {
                (Some(q0), Some(q1)) => {
                    let (d0, d1) = (Point::new(q0.x - piece.p0.x, q0.y - piece.p0.y), Point::new(q1.x - piece.p1.x, q1.y - piece.p1.y));
                    BezierCubic { p0: q0, c0: Point::new(piece.c0.x + d0.x, piece.c0.y + d0.y), c1: Point::new(piece.c1.x + d1.x, piece.c1.y + d1.y), p1: q1 }
                }
                _ => piece,
            };
            // Géométrie imposée (celle de la commande), même droite : le
            // nœud d'arrivée peut porter la poignée d'une autre route.
            let result = self.roads.connect_curve(n0, n1, spec, if straight { BezierCubic::straight(piece.p0, piece.p1) } else { piece });
            match result {
                Ok(segment) => built.push(segment),
                Err(error) => self.events.push(SimEvent::CommandRejected { error: CommandError::Road(error) }),
            }
        }
        if built.is_empty() {
            self.roads.ensure_topology();
            return;
        }
        for segment in built {
            self.schedule_road_works(segment);
            let length_m = self.roads.segment(segment).map_or(Fixed::ZERO, |s| s.length_m);
            self.events.push(SimEvent::RoadBuilt { segment, length_m });
        }
        self.roads.ensure_topology();
        self.road_access_dirty = true;
    }

    /// Un croisement à moins de cette distance d'un carrefour existant de la
    /// route croisée s'y rattache (m).
    const JUNCTION_MERGE_M: Fixed = Fixed::from_int(12);

    /// Distance d'accroche d'un bout de route sur une route existante (m).
    const ATTACH_RADIUS_M: Fixed = Fixed::from_int(2);

    /// Nœud pour un bout de route : un nœud existant à portée, sinon un
    /// point sur une route existante (qui est coupée : carrefour en T),
    /// sinon un nouveau nœud. Renvoie aussi `true` si le nœud est neuf.
    fn node_on_network(&mut self, point: Point, snap: Fixed, spec: RoadSpec, elevation: Fixed) -> (NodeId, bool) {
        let (node, is_new) = self.node_at_or_create_near(point, Self::ATTACH_RADIUS_M.max(snap));
        if !is_new {
            return (node, false);
        }
        // Une bretelle (règles 30) coupe une rue ou une chaussée d'autoroute.
        let ramp = spec == RoadSpec::HIGHWAY_RAMP && self.rules >= INTERCHANGE_RULES;
        if spec.class != RoadClass::Highway || ramp {
            if let Some((seg, t, _)) = self.roads.nearest_on_road(point, Self::ATTACH_RADIUS_M.max(snap)) {
                let highway = self.roads.segment(seg).is_some_and(|s| s.spec.class == RoadClass::Highway);
                let apart = (self.roads.elevation_at(seg, t) - elevation).abs() >= Fixed::from_int(crate::road::GRADE_SEPARATION_M);
                if (ramp || !highway) && !apart {
                    if let Ok(n) = self.roads.split_segment(seg, t) {
                        return (n, false);
                    }
                }
            }
        }
        let node = self.roads.add_node(point);
        if elevation != Fixed::ZERO {
            self.roads.set_node_elevation(node, elevation);
        }
        (node, true)
    }

    /// Nœud existant (relié à une route) à portée de `radius`, sinon
    /// `(_, true)` sans rien créer.
    fn node_at_or_create_near(&self, point: Point, radius: Fixed) -> (NodeId, bool) {
        let r2 = radius.mul(radius);
        let mut best: Option<(NodeId, Fixed)> = None;
        for (_, seg) in self.roads.segments() {
            for id in [seg.a, seg.b] {
                let Some(node) = self.roads.node(id) else { continue };
                let d = node.pos.distance_squared(point);
                if d <= r2 && best.is_none_or(|(b, bd)| d < bd || (d == bd && id.raw() < b.raw())) {
                    best = Some((id, d));
                }
            }
        }
        best.map_or((NodeId::new(u32::MAX), true), |(id, _)| (id, false))
    }

    fn point_in_bounds(&self, point: Point) -> bool {
        let max = Fixed::from_int(self.zoning.width() as i32 * self.config.tile_size_m);
        let max_y = Fixed::from_int(self.zoning.height() as i32 * self.config.tile_size_m);
        point.x >= Fixed::ZERO && point.y >= Fixed::ZERO && point.x <= max && point.y <= max_y
    }

    fn refresh_road_access(&mut self) {
        if !self.road_access_dirty {
            if self.parcels_on() && (self.parcels_dirty || self.parcels_zoning != self.zoning.revision()) {
                self.cut_lots();
            }
            return;
        }
        let (width, height) = (self.zoning.width(), self.zoning.height());
        self.road_access = self.roads.rasterize_access(width, height, self.config.road_access_radius_tiles, self.config.tile_size_m, self.tick);
        self.road_access_dirty = false;
        self.cut_lots();
    }

    /// Les parcelles sont-elles découpées d'après le zonage ?
    #[must_use]
    pub const fn parcels_on(&self) -> bool {
        self.rules >= PARCEL_RULES
    }

    /// Découpe les parcelles le long des routes.
    fn cut_lots(&mut self) {
        let mut rails = Vec::new();
        if self.rails_on() {
            let (reach, mut line) = (Fixed::from_int(crate::rail::TRACK_REACH_M), Vec::new());
            // Voies en surface (le métro en tunnel ne gêne pas les parcelles).
            let metro = self.metro_on().then_some(&self.metro);
            for (_, seg) in self.rails.segments().chain(metro.into_iter().flat_map(crate::rail::RailNetwork::segments)).filter(|(_, s)| !s.underground) {
                seg.curve.sample_into(seg.curve.suggested_steps().max(2), &mut line);
                rails.extend(line.windows(2).map(|w| (w[0], w[1], reach)));
            }
        }
        let tile_m = self.config.tile_size_m;
        if self.parcels_on() {
            let plots: Vec<_> = self.services.iter().flat_map(Service::plots).collect();
            let built = self.lots.iter().filter(|l| self.buildings.at(l.tile).is_some()).copied();
            let (lots, crossed) = crate::lots::LotLayer::subdivide(&self.roads, &rails, &plots, built, &self.zoning, tile_m);
            self.lots = lots;
            for tile in crossed {
                if let Some(id) = self.buildings.at(tile) {
                    self.buildings.remove(id);
                    let (x, y) = (tile.raw() % self.zoning.width(), tile.raw() / self.zoning.width());
                    self.events.push(SimEvent::BuildingsBulldozed { rect: Rect::new(x, y, x, y), removed: 1 });
                }
            }
        } else {
            self.lots = crate::lots::LotLayer::build_with(&self.roads, &rails, self.zoning.width(), self.zoning.height(), tile_m);
        }
        self.parcels_dirty = false;
        self.parcels_zoning = self.zoning.revision();
        self.growth_candidates_dirty = true;
    }

    /// Flux migratoires, borné par `population_budget_per_tick`.
    ///
    /// Le flux est **global** (pas un déplacement par bâtiment) : il remplit les
    /// logements vacants tant que la demande est positive et qu'il reste des
    /// places. C'est ce qui évite le blocage "bâtiments vides + demande nulle"
    /// (voir `population.rs`).
    fn move_population(&mut self) {
        // Itération sur le slab compact des logements, pas sur la grille : le
        // coût est proportionnel au nombre de logements visités, indépendant de
        // la taille de la carte. Un logement plein est sauté en O(1).
        let household_count = self.buildings.household_count();
        if household_count == 0 {
            return;
        }
        let unhappiness = (self.config.vacate_happiness - self.census.happiness).clamp01();
        let bankrupt = self.treasury.is_bankrupt();
        let vacating = unhappiness > Fixed::ZERO || bankrupt;

        // Invariant anti "death wave" : le flux sortant maximal
        // (`unhappiness × max_outflow`) reste sous le flux entrant minimal
        // (`demand_floor × max_inflow`) avec les valeurs par défaut.
        // En faillite, un départ minimal s'applique même si le bonheur est bon.
        let rate = if bankrupt {
            unhappiness.max(self.config.bankruptcy_outflow_rate)
        } else if vacating {
            unhappiness
        } else {
            self.demand.residential
        };
        // Flux piloté par la vacance : `fill_rate × logements vides`, borné
        // inférieurement par le plancher configuré (amorçage d'un hameau).
        // Agrégats courants (O(1)) : ils tiennent compte d'une démolition faite
        // par une commande de ce tick, contrairement au census précédent.
        let totals = self.buildings.totals();
        let vacant_people = totals.housing_capacity.saturating_sub(totals.population);
        // Rien à faire : ne pas balayer tous les logements pour rien (c'était le
        // cas de toute ville pleine, à chaque tick).
        if (vacating && totals.population == 0) || (!vacating && vacant_people == 0) {
            return;
        }
        let fill = self.config.migration_fill_rate.mul(Fixed::from_int(vacant_people as i32)).ceil_to_int().max(0) as u32;
        let inflow_cap = fill.max(self.config.max_inflow_per_tick);
        let per_tick = if vacating { self.config.max_outflow_per_tick } else { inflow_cap };

        let requested = rate.mul(Fixed::from_int(per_tick as i32)).ceil_to_int();
        let mut remaining = requested.clamp(0, self.config.population_budget_per_tick as i32).min(household_count as i32) as u32;
        if remaining == 0 {
            return;
        }

        // Inspection bornée par le budget : le curseur persiste, les logements
        // non vus seront visités aux ticks suivants.
        let inspect_limit = household_count.min(self.config.population_budget_per_tick);
        let mut cursor = self.population_cursor % household_count;
        let mut inspected = 0usize;
        while remaining > 0 && inspected < inspect_limit {
            let Some(id) = self.buildings.household_at(cursor) else {
                break;
            };
            cursor = (cursor + 1) % household_count;
            inspected += 1;

            let Some(building) = self.buildings.get(id) else {
                continue;
            };
            let (occupied, capacity) = (building.occupants, building.capacity);
            let new_occupants = if vacating {
                if occupied == 0 {
                    continue;
                }
                occupied.saturating_sub(1)
            } else {
                if occupied >= capacity || (self.flood_rise_cm > 0 && self.is_flooded(building.tile)) {
                    continue;
                }
                // Personne n'emménage dans un logement sans courant.
                if self.power_on() && !self.power.is_powered(id.index()) {
                    continue;
                }
                // Ni sans eau.
                if self.water_on() && self.water.tap(id.index()) == crate::waterworks::Tap::Dry {
                    continue;
                }
                (occupied + 1).min(capacity)
            };

            let _ = self.buildings.set_occupants(id, new_occupants);
            remaining -= 1;
            if new_occupants == 0 {
                self.events.push(SimEvent::HouseholdEmptied { id });
            }
        }
        self.population_cursor = cursor;
    }

    /// Croissance : construit sur les tuiles zonées, desservies, constructibles
    /// et inoccupées. `quota` proportionnel à la demande, plafonné par zone.
    /// Reconstruit les listes de candidats. O(carte), appelé seulement quand
    /// `growth_candidates_dirty` (zonage, démolition, desserte).
    fn rebuild_growth_candidates(&mut self) {
        for list in &mut self.growth_candidates {
            list.clear();
        }
        for (index, &zone) in self.zoning.grid().as_slice().iter().enumerate() {
            let Some(zone_index) = zone.developable_index() else {
                continue;
            };
            let tile = TileId::new(index as u32);
            // On ne bâtit que sur une tuile qui porte une parcelle (alignée
            // sur sa route).
            // Desservie par sa propre route, une fois celle-ci ouverte.
            let served =
                self.lots.at(tile).is_some_and(|lot| !self.lot_under_service(lot) && self.roads.segment(lot.segment).is_some_and(|s| s.is_open(self.tick)));
            if self.buildings.at(tile).is_none() && served && self.terrain.is_buildable(tile, self.config.max_slope_cm) && self.dam_at(tile).is_none() {
                self.growth_candidates[zone_index].push(index as u32);
            }
        }
        self.growth_cursor = [0; 3];
        self.growth_candidates_dirty = false;
    }

    fn grow(&mut self) {
        if self.growth_candidates_dirty {
            self.rebuild_growth_candidates();
        }
        let threshold = self.config.growth_threshold;
        let span = Fixed::ONE - threshold;
        // Zones d'approche (règles 21 et plus) : des bâtiments plus bas.
        let zones = self.approach_zones();
        let tile_m = self.config.tile_size_m;

        for zone in ZoneType::DEVELOPABLE {
            let Some(zone_index) = zone.developable_index() else {
                continue;
            };
            let demand = self.demand.get(zone);
            if demand <= threshold {
                continue;
            }
            let excess = if span.is_zero() { Fixed::ONE } else { (demand - threshold).div(span).clamp01() };
            let Some(kind) = BuildingKind::from_zone(zone) else {
                continue;
            };
            let quota = growth_quota(excess, self.buildings.count(kind), &self.config);
            if quota == 0 {
                continue;
            }

            // Coût : O(quota + entrées périmées), chaque entrée n'étant lue
            // qu'une fois par reconstruction. Liste épuisée = arrêt immédiat.
            let mut spawned = 0u32;
            while spawned < quota {
                let position = self.growth_cursor[zone_index];
                let Some(&raw) = self.growth_candidates[zone_index].get(position) else {
                    break;
                };
                self.growth_cursor[zone_index] = position + 1;
                let tile = TileId::new(raw);
                if self.zoning.get(tile) != Some(zone) {
                    continue;
                }
                if self.buildings.at(tile).is_some() {
                    continue;
                }
                if !self.lots.at(tile).is_some_and(|lot| self.roads.segment(lot.segment).is_some_and(|s| s.is_open(self.tick))) {
                    continue;
                }
                if !self.terrain.is_buildable(tile, self.config.max_slope_cm) {
                    continue;
                }

                let land_value = self.land_value.get(tile);
                // Une parcelle de plusieurs cases loge autant que plusieurs
                // parcelles d'une case.
                let cells = self.lots.at(tile).map_or(1, |lot| u32::from(lot.cells));
                let mut capacity = capacity_for(kind, land_value) * cells;
                if !zones.is_empty() {
                    let cap = self.zoning.grid().xy(tile).and_then(|(x, y)| {
                        crate::air::height_cap(&zones, Point::new(crate::tile_center_in(x as i32, tile_m), crate::tile_center_in(y as i32, tile_m)))
                    });
                    if let Some(cap) = cap {
                        capacity = capacity.min(cap.max_capacity(kind).saturating_mul(cells));
                    }
                }
                let spawned_id = if self.config.building_construction {
                    self.buildings.spawn_construction(tile, kind, capacity, self.tick)
                } else {
                    self.buildings.spawn_now(tile, kind, capacity, self.tick)
                };
                if let Some(id) = spawned_id {
                    self.buildings.set_wealth(id, wealth_for(land_value));
                    self.events.push(SimEvent::BuildingBuilt { id, tile, kind, capacity });
                    spawned += 1;
                }
            }
        }
    }

    /// Montée de niveau (règles 27) : `LEVEL_SCAN` emplacements par tick, à
    /// tour de rôle ; coût constant quelle que soit la taille de la ville.
    fn step_levels(&mut self) {
        if self.rules < LEVEL_RULES {
            return;
        }
        let count = self.buildings.slot_count();
        let mut leveled = false;
        for _ in 0..LEVEL_SCAN.min(count) {
            let slot = self.level_cursor % count;
            self.level_cursor = slot + 1;
            let id = BuildingId::new(slot as u32);
            let Some(building) = self.buildings.get(id).copied() else { continue };
            let Some((capacity, wealth)) = self.level_target(id, &building) else { continue };
            // Travaux : la moitié d'un chantier neuf pour les places ajoutées.
            let works = building.kind.construction_ticks(capacity - building.capacity) / 2;
            if self.buildings.level_up(id, capacity, wealth, self.tick, works) {
                let level = building.level + 1;
                self.events.push(SimEvent::BuildingLeveled { id, tile: building.tile, kind: building.kind, level, capacity });
                leveled = true;
            }
        }
        if leveled {
            self.power.mark_dirty();
            self.water.mark_dirty();
        }
    }

    /// Capacité et richesse du niveau suivant, si le bâtiment y a droit.
    fn level_target(&self, id: BuildingId, building: &Building) -> Option<(u32, u8)> {
        let level = building.level;
        if !building.complete || level >= MAX_LEVEL {
            return None;
        }
        // Livré (ou surélevé) depuis assez longtemps.
        if self.tick.raw() < building.ready_at.raw() + LEVEL_AGE_DAYS * self.config.ticks_per_day {
            return None;
        }
        let zone = match building.kind {
            BuildingKind::Household => ZoneType::Residential,
            BuildingKind::Shop => ZoneType::Commercial,
            BuildingKind::Factory => ZoneType::Industrial,
        };
        if self.demand.get(zone) <= self.config.growth_threshold {
            return None;
        }
        let step = usize::from(level - 1);
        let land_value = self.land_value.get(building.tile);
        if land_value < Fixed::from_permille(LEVEL_LAND_PERMILLE[step]) {
            return None;
        }
        if self.power_on() && !self.power.is_powered(id.index()) {
            return None;
        }
        if self.water_on() && self.water.tap(id.index()) == crate::waterworks::Tap::Dry {
            return None;
        }
        // Un logement monte quand il est plein (neuf sur dix au moins).
        if building.is_household() && building.occupants * 10 < building.capacity * 9 {
            return None;
        }
        let cells = self.lots.at(building.tile).map_or(1, |lot| u32::from(lot.cells));
        let current = building.capacity / cells;
        let wanted = capacity_for(building.kind, land_value) * LEVEL_DENSITY_TENTHS[step] / 10;
        let mut density = wanted.min(density_ceiling(building.kind, current));
        let zones = self.approach_zones();
        if !zones.is_empty() {
            let tile_m = self.config.tile_size_m;
            let cap = self.zoning.grid().xy(building.tile).and_then(|(x, y)| {
                crate::air::height_cap(&zones, Point::new(crate::tile_center_in(x as i32, tile_m), crate::tile_center_in(y as i32, tile_m)))
            });
            if let Some(cap) = cap {
                density = density.min(cap.max_capacity(building.kind));
            }
        }
        // Au moins deux places de plus par case, sinon les travaux n'en valent pas la peine.
        (density >= current + 2).then(|| (density * cells, wealth_for(land_value)))
    }

    // -------------------------------------------------------------- vues

    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            tick: self.tick,
            day: self.calendar.day(self.tick),
            month: self.calendar.month(self.tick),
            hour: self.calendar.hour_of_day(self.tick),
            population: self.census.population,
            housing_capacity: self.census.housing_capacity,
            jobs: self.census.jobs,
            labor_force: self.census.labor_force,
            employed: self.census.employed,
            unemployed: self.census.unemployed,
            unemployment: self.census.unemployment_ratio(),
            vacancy: self.census.vacancy_ratio(),
            happiness: self.census.happiness,
            demand: self.demand,
            buildings: self.buildings.live_count(),
            road_segments: self.roads.live_segments(),
            funds_cents: self.treasury.funds_cents,
            average_land_value: self.land_value.average(),
        }
    }

    #[must_use]
    pub fn zoning_view(&self) -> &Grid<ZoneType> {
        self.zoning.grid()
    }

    #[must_use]
    pub fn land_value_view(&self) -> &Grid<Fixed> {
        self.land_value.values()
    }

    #[must_use]
    pub fn road_access_view(&self) -> &[bool] {
        &self.road_access
    }

    /// Valeur normalisée `[0, 1]` d'un overlay pour une tuile, ou `None` si
    /// l'overlay n'a pas (encore) de donnée dans cette itération.
    #[must_use]
    pub fn overlay_cell(&self, overlay: Overlay, tile: TileId) -> Option<Fixed> {
        match overlay {
            Overlay::Zone => self.zoning.get(tile).map(|zone| match zone {
                ZoneType::Unzoned => Fixed::ZERO,
                ZoneType::Residential => Fixed::from_ratio(1, 3),
                ZoneType::Commercial => Fixed::from_ratio(2, 3),
                ZoneType::Industrial => Fixed::ONE,
            }),
            Overlay::LandValue => Some(self.land_value.get(tile)),
            Overlay::Traffic => self.traffic_tiles.get(tile).copied(),
            Overlay::Pedestrians => self.walk_tiles.get(tile).copied(),
            Overlay::RoadAccess => Some(if self.road_access.get(tile.index()).copied().unwrap_or(false) { Fixed::ONE } else { Fixed::ZERO }),
            // Bâtiments livrés : alimentés (1) ou coupés (0) ; rien ailleurs.
            Overlay::Electricity => {
                let id = self.buildings.at(tile)?;
                self.buildings.get(id).filter(|b| b.complete && self.power_on())?;
                Some(if self.power.is_powered(id.index()) { Fixed::ONE } else { Fixed::ZERO })
            }
            // Eau : propre (1), polluée (1/2), aucune (0) ; égouts : évacués
            // (1) ou non (0). Bâtiments livrés seulement.
            Overlay::Water | Overlay::Sewage => {
                let id = self.buildings.at(tile)?;
                self.buildings.get(id).filter(|b| b.complete && self.water_on())?;
                Some(if overlay == Overlay::Sewage {
                    if self.water.is_drained(id.index()) { Fixed::ONE } else { Fixed::ZERO }
                } else {
                    match self.water.tap(id.index()) {
                        crate::waterworks::Tap::Clean => Fixed::ONE,
                        crate::waterworks::Tap::Polluted => Fixed::from_ratio(1, 2),
                        crate::waterworks::Tap::Dry => Fixed::ZERO,
                    }
                })
            }
            // Déchets : part du seuil de débordement (1 : déborde).
            Overlay::Garbage => {
                let id = self.buildings.at(tile)?;
                let b = self.buildings.get(id).filter(|b| b.complete && self.garbage_on())?;
                Some(self.garbage.fill(id.index(), b))
            }
            // Santé : part des habitants malades (pleine échelle à 2 fois le
            // seuil de signalement) ; 1 aussi quand un défunt attend.
            Overlay::Health => {
                let id = self.buildings.at(tile)?;
                let b = self.buildings.get(id).filter(|b| b.complete && b.is_household() && self.health_on())?;
                let slot = id.index();
                if self.health.is_mourning(slot, self.config.ticks_per_day) {
                    return Some(Fixed::ONE);
                }
                let sick = i64::from(self.health.sick_at(slot)) * 1_000 / i64::from(b.occupants.max(1));
                Some(Fixed::from_ratio(sick.min(2 * crate::health::SICK_FLAG_PERMILLE as i64) as i32, 2 * crate::health::SICK_FLAG_PERMILLE as i32))
            }
            // Criminalité : affaires ouvertes (pleine échelle à 2 fois le
            // seuil de signalement).
            Overlay::Crime => {
                let id = self.buildings.at(tile)?;
                self.buildings.get(id).filter(|b| b.complete && self.police_on())?;
                Some(self.police.level(id.index()))
            }
            // Éducation : part des élèves (primaire, secondaire) sans école.
            Overlay::Education => {
                let id = self.buildings.at(tile)?;
                self.buildings.get(id).filter(|b| b.complete && b.is_household() && self.education_on())?;
                let (p, e) = (self.education.pupils_at(id.index()), self.education.enrolled_at(id.index()));
                let (pupils, missing) = (p[0] + p[1], (p[0] - e[0]) + (p[1] - e[1]));
                Some(if pupils == 0 { Fixed::ZERO } else { Fixed::from_ratio(missing as i32, pupils as i32) })
            }
            // Incendies : en feu, ou loin des casernes.
            Overlay::Fire => {
                let id = self.buildings.at(tile)?;
                self.buildings.get(id).filter(|b| b.complete && self.fire_on())?;
                Some(self.fire.level(id.index()))
            }
            // Pollution : air, sol, bruit (règles de la pollution).
            Overlay::Pollution | Overlay::GroundPollution | Overlay::Noise => {
                if !self.pollution_on() {
                    return None;
                }
                let (x, y) = self.zoning.grid().xy(tile)?;
                Some(match overlay {
                    Overlay::Pollution => self.pollution.air_at(x, y),
                    Overlay::GroundPollution => self.pollution.ground_at(x, y),
                    _ => self.pollution.noise_at(x, y, &self.traffic_tiles, &self.buildings, &self.paint, Some(&self.road_marks)),
                })
            }
            // Profondeur à la pire crue : pleine échelle à 1,5 m.
            Overlay::FloodRisk => {
                let ground = *self.water_ground.get(tile.index())?;
                let (calm, worst) = (self.calm_water[tile.index()], self.worst_water()[tile.index()]);
                let depth = if calm == crate::relief::DRY { worst.saturating_sub(ground).clamp(0, 150) } else { 0 };
                Some(Fixed::from_ratio(depth, 150))
            }
            Overlay::FertileLand | Overlay::Ore | Overlay::Oil | Overlay::Groundwater => {
                let (x, y) = self.zoning.grid().xy(tile)?;
                Some(self.resources.as_ref()?.richness(overlay.resource()?, x, y))
            }
            // Transports : desserte à pied par une ligne de bus en service.
            Overlay::Transit => {
                let (x, y) = self.zoning.grid().xy(tile)?;
                self.transit_on().then(|| self.transit.coverage_at(x, y))
            }
            _ => None,
        }
    }
}

/// Quota de constructions par tick pour une zone, à excès de demande donné.
///
/// ```text
/// base  = max(min_per_tick, ceil(stock × growth_rate_of_stock))
/// quota = min(max_per_tick, ceil(excess × base))
/// ```
///
/// Le terme `stock × taux` rend la croissance **composée** : à taux 1 %/tick,
/// une ville de 60 000 bâtiments peut produire 600 logements par tick (plafonné
/// à `growth_max_per_tick_per_zone`), alors qu'une ville naissante en produit 1.
/// C'est le comportement attendu d'une simulation de 1 M d'habitants : lente à
/// démarrer, réactive une fois dense, bornée en coût de tick.
#[must_use]
pub fn growth_quota(excess: Fixed, stock: u32, config: &SimConfig) -> u32 {
    let base = config.growth_rate_of_stock.mul(Fixed::from_int(stock as i32)).ceil_to_int().max(config.growth_min_per_tick_per_zone as i32);
    let quota = excess.mul(Fixed::from_int(base)).ceil_to_int().max(0);
    (quota as u32).min(config.growth_max_per_tick_per_zone)
}

/// Richesse d'un bâtiment neuf (0 modeste, 1 moyen, 2 aisé), d'après la
/// valeur foncière de sa tuile.
#[must_use]
pub fn wealth_for(land_value: Fixed) -> u8 {
    let v = land_value.clamp01();
    if v < Fixed::from_permille(560) {
        0
    } else if v < Fixed::from_permille(660) {
        1
    } else {
        2
    }
}

/// Densité (par case) la plus haute qu'un bâtiment atteint en se
/// surélevant sans changer de nature : une maison reste une maison (deux
/// niveaux au plus), une maison de ville reste mitoyenne, un immeuble monte
/// jusqu'à dix étages, un commerce devient au plus un grand commerce, des
/// bureaux montent jusqu'à douze étages. Mêmes seuils que les silhouettes
/// du rendu (`city_render::urban::archetype`).
#[must_use]
pub const fn density_ceiling(kind: BuildingKind, density: u32) -> u32 {
    match kind {
        BuildingKind::Household if density <= 26 => 26,
        BuildingKind::Household if density <= 36 => 36,
        BuildingKind::Household => 64,
        BuildingKind::Shop if density <= 22 => 22,
        BuildingKind::Shop => 40,
        BuildingKind::Factory => 40,
    }
}

/// Capacité d'un bâtiment neuf, dérivée de la valeur foncière de sa tuile.
///
/// La valeur foncière est donc *déjà* un multiplicateur de densité : les
/// meilleures parcelles produisent plus de logements/emplois, ce qui enclenche
/// la boucle densité ↔ valeur (renforcée à l'itération 4 avec les niveaux 2/3).
fn capacity_for(kind: BuildingKind, land_value: Fixed) -> u32 {
    let lv = land_value.clamp01();
    let capacity = match kind {
        BuildingKind::Household => 6 + lv.mul(Fixed::from_int(42)).ceil_to_int(),
        BuildingKind::Shop => 4 + lv.mul(Fixed::from_int(24)).ceil_to_int(),
        BuildingKind::Factory => 8 + lv.mul(Fixed::from_int(22)).ceil_to_int(),
    };
    capacity.max(1) as u32
}

impl Default for World {
    fn default() -> Self {
        Self::new(SimConfig::default(), 0, Terrain::flat(32, 32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dam::DamError;

    /// Scénarios instantanés : les chantiers ont leurs propres tests.
    /// L'eau et la pollution ont leurs propres essais (plus bas).
    fn config() -> SimConfig {
        // Routes gratuites : les tests posent des réseaux entiers (le prix a
        // son propre test, `roads_are_paid_by_the_metre_from_rules_36`).
        SimConfig {
            road_construction: false,
            road_prices: false,
            building_construction: false,
            water_required: false,
            pollution: false,
            ..SimConfig::default()
        }
    }

    /// Vallée en V de 64 × 64 tuiles : une rivière descend vers l'est, 20 cm
    /// par tuile, entre des versants de 60 cm par tuile.
    fn river_world() -> World {
        const N: i32 = 64;
        let level = |x: i32| 1_000 + (N - x) * 20;
        let (mut heights, mut natural) = (Vec::new(), Vec::new());
        for y in 0..N {
            for x in 0..N {
                let side = (y - N / 2).abs();
                heights.push(if side <= 1 { level(x) - 200 } else { level(x) + 60 + (side - 2) * 60 });
                natural.push(if side <= 1 { level(x) } else { crate::relief::DRY });
            }
        }
        let mut world = World::new(SimConfig::default(), 1, Terrain::from_heights(N as u32, N as u32, heights).unwrap());
        world.flood_sources = natural.iter().enumerate().filter(|(_, l)| **l != crate::relief::DRY).map(|(i, _)| (i as u32, 65_536)).collect();
        world.natural_water = natural;
        world.settle_water();
        world
    }

    fn tile_point(x: i32, y: i32) -> Point {
        Point::new(Fixed::from_int(x * 8 + 4), Fixed::from_int(y * 8 + 4))
    }

    #[test]
    fn a_dam_holds_a_lake_and_its_removal_frees_the_river() {
        let mut world = river_world();
        let calm = world.calm_water.clone();
        let (a, b) = (tile_point(40, 16), tile_point(40, 48));
        let plan = world.plan_dam(a, b).unwrap();
        assert!(plan.level_cm > 1_000 + 24 * 20 + 150 && plan.level_cm < plan.crest_cm);
        assert!(plan.reservoir.len() > 100 && plan.storage_m3 > 0);
        // L'eau reste à l'amont.
        assert!(plan.reservoir.iter().all(|i| i % 64 < 40));
        let funds = world.treasury().funds_cents;
        world.queue(Command::BuildDam { from: a, to: b });
        world.tick();
        assert_eq!(world.treasury().funds_cents, funds - plan.cost_cents);
        let upstream = TileId::new(32 * 64 + 36);
        assert_eq!(world.terrain().water_level_cm(upstream), Some(plan.level_cm));
        let downstream = TileId::new(32 * 64 + 50);
        assert_eq!(world.terrain().water_level_cm(downstream), Some(calm[downstream.index()]));
        // Ni second barrage dessus, ni terrassement du mur.
        assert_eq!(world.plan_dam(a, b).unwrap_err(), DamError::NoRiver);
        assert!(world.terrain_locked(TileId::new(32 * 64 + 40)));
        assert_eq!(i64::from(flood_cut_percent(world.dams())), plan.storage_m3 / 300_000);
        world.queue(Command::RemoveDam { id: 0 });
        world.tick();
        assert_eq!(world.calm_water, calm);
    }

    #[test]
    fn impossible_dams_say_why() {
        let world = river_world();
        let plan = |a: (i32, i32), b: (i32, i32)| world.plan_dam(tile_point(a.0, a.1), tile_point(b.0, b.1)).unwrap_err();
        assert_eq!(plan((40, 5), (40, 20)), DamError::NoRiver);
        assert_eq!(plan((40, 31), (40, 33)), DamError::Length);
        assert_eq!(plan((40, 29), (40, 35)), DamError::ValleyTooOpen);
        assert_eq!(World::new(SimConfig::default(), 1, Terrain::flat(64, 64)).plan_dam(tile_point(4, 4), tile_point(20, 20)), Err(DamError::NoRiver));
    }

    #[test]
    fn floods_evacuate_and_cost_then_leave() {
        let mut world = river_world();
        let tile = TileId::new(35 * 64 + 30);
        world.buildings.spawn(tile, BuildingKind::Household, 6);
        let id = world.buildings.at(tile).unwrap();
        world.buildings.set_occupants(id, 6);
        assert!(!world.is_flooded(tile));
        world.flood_rise_cm = 300;
        world.show_water();
        assert!(world.is_flooded(tile));
        let funds = world.treasury().funds_cents;
        world.flood_damage();
        assert_eq!(world.buildings.get(id).unwrap().occupants, 0);
        assert_eq!(world.treasury().funds_cents, funds - water::CLEANUP_CENTS);
        assert!(world.overlay_cell(Overlay::FloodRisk, tile).unwrap() > Fixed::ZERO);
        world.flood_rise_cm = 0;
        world.show_water();
        assert!(!world.is_flooded(tile));
        assert_eq!(world.terrain().water().unwrap().as_slice(), world.calm_water.as_slice());
    }

    #[test]
    fn original_maps_have_no_climate_nor_resources() {
        let w = World::generated(config(), 3, WorldGenParams::map(crate::MapType::Valley, 3), 64, 64);
        assert!(w.climate().is_none() && w.resources().is_none());
        assert!(!w.has_overlay(Overlay::Ore) && !w.has_overlay(Overlay::FloodRisk));
        assert_eq!(w.nature_budget(), NatureBudget::default());
    }

    #[test]
    fn factories_on_a_deposit_pay_royalties() {
        let mut w = populated_world();
        let mut find = |percent| {
            let params = crate::ResourceParams { percent };
            w.resources = Some(Resources::generate(params, 5, w.terrain.heights(), 8, |_| false));
            w.nature_budget().resource_income_cents
        };
        assert_eq!(find([0; 4]), 0);
        assert_eq!(find([0, 0, 0, 100]), 0, "les nappes ne s'exploitent pas");
        assert!(find([100, 0, 0, 0]) > 0);
    }

    #[test]
    fn snowy_months_cost_clearing() {
        let mut w = populated_world();
        w.climate = Some(Climate::new(crate::ClimateParams { mean_dc: -150, amplitude_dc: 10, wet_percent: 100 }, 1));
        let funds = |w: &World| w.budget_estimate().snow_clearing_cents;
        assert_eq!(funds(&w), 0);
        let month = w.calendar.ticks_per_month();
        while w.tick.raw() % month != month - 1 {
            w.tick();
        }
        assert!(funds(&w) > 0);
        w.tick();
        assert!(w.treasury.last_breakdown.snow_clearing_cents > 0);
    }

    #[test]
    fn reshaping_a_flooded_bank_moves_the_flood_at_once() {
        let mut world = river_world();
        world.flood_rise_cm = 300;
        world.show_water();
        let tile = TileId::new(35 * 64 + 30);
        assert!(world.is_flooded(tile));
        let before = world.terrain.altitude_cm(tile).unwrap();
        let mut raise = |after: i32, from: i32| {
            world.terrain.set_altitude_cm(tile, after);
            world.relief_changed(&[HeightChange { tile, before: from, after }]);
            // La surface elle-même, pas seulement sa hauteur sur le sol.
            world.terrain.water().unwrap().get(tile).copied().unwrap()
        };
        assert_eq!(raise(before + 1_000, before), crate::relief::DRY, "remblai hors d'eau pendant le pic");
        assert!(raise(before, before + 1_000) > before, "déblai repris par la crue");
    }

    #[test]
    fn growth_quota_is_compound_and_capped() {
        let c = config();
        // Ville naissante : plancher de 1.
        assert_eq!(growth_quota(Fixed::ONE, 0, &c), 1);
        // Composé sous le plafond : 1 % du stock.
        assert_eq!(growth_quota(Fixed::ONE, 1_000, &c), 10);
        assert_eq!(growth_quota(Fixed::ONE, 3_000, &c), 30);
        // Le plafond mord dès ~6 400 bâtiments par zone (1 % = 64).
        assert_eq!(growth_quota(Fixed::ONE, 10_000, &c), 64);
        assert_eq!(growth_quota(Fixed::ONE, 1_000_000, &c), c.growth_max_per_tick_per_zone);
        // Sans excès de demande, rien ne se construit.
        assert_eq!(growth_quota(Fixed::ZERO, 10_000, &c), 0);
    }

    #[test]
    fn growth_quota_is_monotone() {
        let c = config();
        let mut previous = 0;
        for stock in [0, 100, 1_000, 5_000, 20_000, 100_000] {
            let quota = growth_quota(Fixed::from_permille(800), stock, &c);
            assert!(quota >= previous, "stock {stock}: {quota} < {previous}");
            previous = quota;
        }
    }

    /// Petite ville mixte, desservie, peuplée.
    fn populated_world() -> World {
        let mut world = World::new(config(), 1, Terrain::flat(40, 24));
        let m = |t: i32| Fixed::from_int(t * crate::TILE_SIZE_M + crate::TILE_SIZE_M / 2);
        world.queue(Command::BuildRoad { from: Point::new(m(1), m(10)), to: Point::new(m(38), m(10)), spec: crate::road::RoadSpec::TWO_WAY });
        // Une petite centrale au bout de la rue, hors des zones.
        world.queue(Command::BuildService { kind: ServiceKind::SmallCoalPlant, at: Point::new(m(30), m(10) - Fixed::from_int(30)) });
        // Un seul rang de parcelles de chaque côté : logements au nord,
        // commerces et industrie côte à côte au sud.
        for (x0, x1, rows, zone) in [(2, 21, (11, 12), ZoneType::Residential), (2, 11, (9, 9), ZoneType::Commercial), (12, 21, (9, 9), ZoneType::Industrial)] {
            world.queue(Command::ZoneRect { rect: Rect::new(x0, rows.0, x1, rows.1), zone });
        }
        let built = (0..1_500).flat_map(|_| world.tick().events).filter(|e| matches!(e, SimEvent::ServiceBuilt { .. })).count();
        assert_eq!(built, 1, "centrale non posée");
        assert!(world.census().population > 0);
        world
    }

    #[test]
    fn bankruptcy_drives_residents_out_even_when_happy() {
        let mut world = populated_world();
        assert!(world.census().happiness > world.config().vacate_happiness);
        let before = world.census().population;

        world.treasury.funds_cents = -1;
        for _ in 0..20 {
            world.tick();
        }
        assert!(world.census().population < before, "faillite sans effet : {before} -> {}", world.census().population);
    }

    #[test]
    fn saturated_zones_exhaust_their_candidate_lists() {
        let mut world = populated_world();
        // Le résidentiel est saturé (la demande R reste haute) : le curseur est
        // en bout de liste et `grow` s'arrête en O(1) au lieu de balayer la carte.
        let residential = ZoneType::Residential.developable_index().unwrap();
        assert!(world.demand.residential > world.config.growth_threshold);
        assert_eq!(world.growth_cursor[residential], world.growth_candidates[residential].len());
        assert!(!world.growth_candidates_dirty);
        for _ in 0..50 {
            world.tick();
        }
        assert_eq!(world.growth_cursor[residential], world.growth_candidates[residential].len());
    }

    #[test]
    fn large_maps_get_scaled_budgets() {
        let small = World::new(config(), 0, Terrain::flat(64, 64));
        assert_eq!(small.config().land_value_budget_per_tick, 4_096);

        // 2048² = 4,2 M de tuiles : budget ≈ tuiles/400 = 10 485 par tick,
        // soit un balayage complet en ~20 s, pas 51 s.
        let big = World::new(config(), 0, Terrain::flat(2048, 2048));
        assert_eq!(big.config().land_value_budget_per_tick, 2048 * 2048 / 400);
        let seconds = (2048 * 2048) as f64 / (big.config().land_value_budget_per_tick as f64 * 20.0);
        assert!(seconds <= 45.0, "balayage complet en {seconds} s");
    }

    /// Rue au bord de deux lacs, 48 × 40 tuiles : le lac ouest (eau à
    /// 9,50 m) est en amont du lac est (9,00 m). La rue longe les lacs à la
    /// rangée 28 ; logements au nord.
    fn lake_world(water_rules: bool) -> World {
        const W: i32 = 48;
        const H: i32 = 40;
        let (mut heights, mut natural) = (Vec::new(), Vec::new());
        for y in 0..H {
            for x in 0..W {
                let (bed, level) = match (y >= 33, x) {
                    (true, 0..=21) => (940, 950),
                    (true, 26..) => (890, 900),
                    _ => (1_000, crate::relief::DRY),
                };
                heights.push(bed);
                natural.push(level);
            }
        }
        let config = SimConfig { road_construction: false, building_construction: false, power_required: false, ..SimConfig::default() };
        let mut world = World::new(config, 5, Terrain::from_heights(W as u32, H as u32, heights).unwrap());
        world.flood_sources = natural.iter().enumerate().filter(|(_, l)| **l != crate::relief::DRY).map(|(i, _)| (i as u32, 65_536)).collect();
        world.natural_water = natural;
        world.settle_water();
        if !water_rules {
            world.set_rules(WATER_RULES - 1);
        }
        world.queue(Command::BuildRoad { from: tile_point(1, 28), to: tile_point(46, 28), spec: crate::road::RoadSpec::TWO_WAY });
        world.queue(Command::BuildRoad { from: tile_point(10, 28), to: tile_point(10, 4), spec: crate::road::RoadSpec::TWO_WAY });
        world.queue(Command::ZoneRect { rect: Rect::new(11, 6, 14, 25), zone: ZoneType::Residential });
        world.queue(Command::ZoneRect { rect: Rect::new(6, 6, 9, 25), zone: ZoneType::Commercial });
        world.tick();
        world
    }

    /// Pose un service au sud de la rue du lac, à la colonne `x` (au nord
    /// pour une station d'épuration, trop profonde) ; renvoie son erreur s'il
    /// est refusé.
    fn build_by_the_lake(world: &mut World, kind: ServiceKind, x: i32) -> Result<(), ServiceError> {
        let before = world.services().len();
        let at = tile_point(x, if kind == ServiceKind::WastewaterPlant { 24 } else { 30 });
        let refusal = world.plan_service(kind, at).err().map(|(e, _)| e);
        world.queue(Command::BuildService { kind, at });
        world.tick();
        match refusal {
            Some(e) => Err(e),
            None => {
                assert_eq!(world.services().len(), before + 1, "{kind:?} non posé");
                Ok(())
            }
        }
    }

    fn live(world: &mut World, ticks: u32) {
        for _ in 0..ticks {
            world.tick();
        }
    }

    #[test]
    fn nobody_moves_in_without_water_or_drains_and_both_bring_people() {
        let mut dry = lake_world(true);
        live(&mut dry, 2_000);
        assert!(dry.buildings().live_count() > 0);
        assert_eq!(dry.census().population, 0, "pas d'eau : personne");
        assert!(dry.has_overlay(Overlay::Water) && dry.has_overlay(Overlay::Sewage));

        let mut town = lake_world(true);
        build_by_the_lake(&mut town, ServiceKind::GroundwaterPump, 4).unwrap();
        build_by_the_lake(&mut town, ServiceKind::SewageOutlet, 40).unwrap();
        live(&mut town, 2_000);
        let water = town.water().unwrap();
        assert!(town.census().population > 0);
        assert!(water.supply_l > 0 && water.sewage_capacity_l > 0, "{water:?}");
        assert_eq!((water.dry_residents, water.undrained_residents, water.polluted_residents), (0, 0, 0));
        assert!(water.untreated_l > 0, "la sortie rejette");
        let homes: Vec<_> = town.buildings().iter().filter(|(_, b)| b.complete && b.is_household()).map(|(_, b)| b.tile).collect();
        assert!(homes.iter().all(|t| town.tap(*t) == crate::waterworks::Tap::Clean));
        assert!(homes.iter().all(|t| town.overlay_cell(Overlay::Sewage, *t) == Some(Fixed::ONE)));
        let upkeep = ServiceKind::GroundwaterPump.water_upkeep_cents() + ServiceKind::SewageOutlet.water_upkeep_cents();
        assert_eq!(town.budget_estimate().service_upkeep_cents, upkeep);
    }

    #[test]
    fn an_outlet_pollutes_intakes_at_its_level_or_below_but_not_upstream() {
        // Sortie d'égout et station de pompage sur le même lac : eau polluée.
        let mut same = lake_world(true);
        build_by_the_lake(&mut same, ServiceKind::WaterPumpingStation, 30).unwrap();
        build_by_the_lake(&mut same, ServiceKind::SewageOutlet, 40).unwrap();
        live(&mut same, 2_000);
        let water = same.water().unwrap();
        assert!(same.census().population > 0);
        assert!(water.intake_polluted(0) && water.polluted_residents > 0, "{water:?}");
        assert!(same.census().polluted_share > Fixed::ZERO);

        // Station sur le lac amont : l'eau reste propre.
        let mut upstream = lake_world(true);
        build_by_the_lake(&mut upstream, ServiceKind::WaterPumpingStation, 16).unwrap();
        build_by_the_lake(&mut upstream, ServiceKind::SewageOutlet, 40).unwrap();
        live(&mut upstream, 2_000);
        let water = upstream.water().unwrap();
        assert!(!water.intake_polluted(0) && water.polluted_residents == 0, "{water:?}");

        // Une station d'épuration à la place de la sortie : rien n'est rejeté.
        let mut treated = lake_world(true);
        build_by_the_lake(&mut treated, ServiceKind::WaterPumpingStation, 30).unwrap();
        build_by_the_lake(&mut treated, ServiceKind::WastewaterPlant, 40).unwrap();
        live(&mut treated, 2_000);
        let water = treated.water().unwrap();
        assert_eq!((water.untreated_l, water.polluted_residents), (0, 0), "{water:?}");
        assert!(treated.census().population > 0);
    }

    #[test]
    fn pumps_and_outlets_need_the_shore_and_pumps_need_power() {
        let mut w = lake_world(true);
        // Au nord de la rue, loin des lacs.
        let inland = tile_point(30, 26);
        assert_eq!(w.plan_service(ServiceKind::WaterPumpingStation, inland).err().map(|(e, _)| e), Some(ServiceError::NoShore));
        assert_eq!(w.plan_service(ServiceKind::SewageOutlet, inland).err().map(|(e, _)| e), Some(ServiceError::NoShore));
        assert!(w.plan_service(ServiceKind::GroundwaterPump, inland).is_ok());
        // Avant les règles 5 : posée n'importe où.
        let old = lake_world(false);
        assert!(old.plan_service(ServiceKind::WaterPumpingStation, inland).is_ok());
        assert!(old.water().is_none() && !old.has_overlay(Overlay::Water));

        // Sans centrale, une pompe ne pompe rien.
        w.config.power_required = true;
        build_by_the_lake(&mut w, ServiceKind::GroundwaterPump, 4).unwrap();
        live(&mut w, 200);
        assert_eq!(w.water().unwrap().supply_l, 0);
    }

    #[test]
    fn old_saves_ignore_water() {
        let mut old = lake_world(false);
        live(&mut old, 2_000);
        assert!(old.census().population > 0, "avant l'eau, on emménage sans pompe");
        assert_eq!(old.budget_estimate().service_upkeep_cents, 0);
    }

    #[test]
    fn the_water_balance_is_deterministic() {
        let run = || {
            let mut w = lake_world(true);
            build_by_the_lake(&mut w, ServiceKind::WaterTower, 4).unwrap();
            build_by_the_lake(&mut w, ServiceKind::SewageOutlet, 40).unwrap();
            live(&mut w, 3_000);
            (w.water().unwrap().clone(), w.snapshot())
        };
        let (water, snapshot) = run();
        assert!(snapshot.population > 0 && water.supply_l > 0, "{water:?}");
        assert_eq!(run(), (water, snapshot));
    }

    /// Rue de 64 × 48 tuiles, logements au sud ; pollution seule (courant et
    /// eau offerts). `kinds` : services posés au nord de la rue, à leur
    /// colonne.
    /// Deux quartiers que les routes ne relient pas : à l'ouest, une rue
    /// (et ce qu'on y pose) ; à l'est, une rue bordée de logements.
    fn two_quarters(rules: u32, west: &[(ServiceKind, i32)], east: &[(ServiceKind, i32)]) -> World {
        let mut config = config();
        config.budget.start_funds_cents = 1_000_000_000;
        // Ces quartiers testent l'électricité : ni école ni plainte.
        config.education_required = false;
        let mut world = World::new(config, 11, Terrain::flat(96, 48));
        world.set_rules(rules);
        world.queue(Command::BuildRoad { from: tile_point(2, 20), to: tile_point(34, 20), spec: crate::road::RoadSpec::TWO_WAY });
        world.queue(Command::BuildRoad { from: tile_point(50, 20), to: tile_point(92, 20), spec: crate::road::RoadSpec::TWO_WAY });
        world.queue(Command::ZoneRect { rect: Rect::new(54, 21, 88, 24), zone: ZoneType::Residential });
        world.tick();
        for (kind, x) in west.iter().chain(east) {
            world.queue(Command::BuildService { kind: *kind, at: tile_point(*x, 16) });
            world.tick();
        }
        assert_eq!(world.services().len(), west.len() + east.len(), "services non posés");
        world
    }

    fn line(world: &mut World, from: Point, to: Point) {
        let before = world.power_lines().len();
        world.queue(Command::BuildPowerLine { from, to });
        world.tick();
        assert_eq!(world.power_lines().len(), before + 1, "ligne refusée : {:?}", world.plan_power_line(from, to));
    }

    fn center(world: &World, i: usize) -> Point {
        world.services()[i].plot.center
    }

    #[test]
    fn a_line_carries_a_far_plant_to_a_quarter_through_its_transformer() {
        let gas = [(ServiceKind::GasPlant, 12)];
        let transformer = [(ServiceKind::TransformerStation, 70)];
        let mut cut = two_quarters(RULES, &gas, &transformer);
        let mut linked = two_quarters(RULES, &gas, &transformer);
        let (a, b) = (center(&linked, 0), center(&linked, 1));
        line(&mut linked, a, b);
        live(&mut cut, 3_000);
        live(&mut linked, 3_000);
        // Sans ligne, l'est reste dans le noir (les premiers arrivés y
        // restent, personne ne les rejoint).
        assert_eq!(cut.census().population, 0, "sans ligne, personne ne s'installe à l'est");
        assert!(linked.census().population > 0 && linked.power().unwrap().served_kw > 0);
        let grid = linked.power().unwrap();
        assert_eq!(grid.unpowered_residents, 0);
        assert!(grid.import_kw == 0 && grid.export_kw == 0);
        // La ligne se paie et s'entretient.
        assert!(linked.nature_budget().service_upkeep_cents > cut.nature_budget().service_upkeep_cents);
    }

    #[test]
    fn a_transformer_caps_what_reaches_the_streets() {
        // Une centrale nucléaire à l'ouest, mais un seul transformateur.
        let mut world = two_quarters(RULES, &[(ServiceKind::NuclearPlant, 14)], &[(ServiceKind::TransformerStation, 70)]);
        let (a, b) = (center(&world, 0), center(&world, 1));
        line(&mut world, a, b);
        // Un quartier de 100 MW de besoins, artificiellement.
        let need = u64::from(crate::transmission::TRANSFORMER_KW) + 40_000;
        let mut net = std::collections::BTreeMap::from([(0u32, -(need as i64)), (1u32, 400_000i64)]);
        let mut flow = std::collections::BTreeMap::new();
        let networks = vec![crate::transmission::HvNetwork { services: vec![0, 1], outside: 0 }];
        let input = crate::power::PowerInputs {
            roads: &world.roads,
            lots: &world.lots,
            buildings: &world.buildings,
            services: &world.services,
            now: world.tick,
            hour: 12,
            hour_index: 0,
            transmission: Some(&networks),
            ticks_per_hour: 100,
        };
        let mut grid = world.power.clone();
        // Parties : transformateur (indice 1) en 0, centrale (indice 0) en 1.
        grid.balance(&input, &networks, &[Some(1), Some(0)], &[400_000, 0], &mut net, &mut flow);
        assert_eq!(flow[&0], i64::from(crate::transmission::TRANSFORMER_KW));
        assert_eq!(net[&0], -40_000, "le reste manque : le transformateur est plein");
    }

    #[test]
    fn a_line_off_the_map_buys_what_is_missing_and_sells_what_is_left() {
        // L'est n'a pas de centrale : il achète.
        let mut buyer = two_quarters(RULES, &[], &[(ServiceKind::TransformerStation, 70)]);
        let b = center(&buyer, 0);
        line(&mut buyer, b, tile_point(95, 16));
        assert_eq!(buyer.power_lines()[0].to.x, Fixed::from_int(96 * 8), "extrémité ramenée au bord");
        let month = buyer.config.ticks_per_day * buyer.config.days_per_month;
        live(&mut buyer, month as u32 / 2);
        let grid = buyer.power().unwrap();
        assert!(buyer.census().population > 0 && grid.unpowered_residents == 0);
        assert!(grid.import_kw > 0 && grid.export_kw == 0);
        assert!(buyer.nature_budget().power_purchases_cents > 0);
        // L'ouest n'a qu'une centrale : il vend tout.
        let mut seller = two_quarters(RULES, &[(ServiceKind::GasPlant, 12)], &[]);
        let a = center(&seller, 0);
        line(&mut seller, a, tile_point(0, 16));
        live(&mut seller, 400);
        let grid = seller.power().unwrap();
        assert_eq!(grid.export_kw, ServiceKind::GasPlant.power_peak_kw());
        let sales = seller.nature_budget().power_sales_cents;
        // Moyenne du mois : la ligne n'a pas vendu dès le premier jour.
        let full = i64::from(ServiceKind::GasPlant.power_peak_kw()) * crate::transmission::EXPORT_CENTS_PER_MW_MONTH / 1_000;
        assert!(sales > full / 2 && sales <= full, "{sales} / {full}");
        // Au règlement du mois, la vente entre dans les recettes.
        live(&mut seller, month as u32);
        assert!(seller.treasury().last_breakdown.power_sales_cents > 0);
    }

    #[test]
    fn a_battery_keeps_the_lights_on_after_sunset() {
        let solar = [(ServiceKind::SolarStation, 60), (ServiceKind::BatteryStorage, 80)];
        let mut world = two_quarters(RULES, &[], &solar);
        let day = world.config.ticks_per_day;
        let (mut charged, mut night_served) = (false, false);
        for _ in 0..3 * day {
            world.tick();
            let hour = world.calendar.hour_of_day(world.tick);
            let grid = world.power().unwrap();
            let (stored, capacity) = grid.stored_kwh();
            assert!(stored <= capacity);
            charged |= stored > 0;
            if !(6..20).contains(&hour) && stored > 0 && world.census().population > 0 && grid.unpowered_residents == 0 {
                night_served = true;
            }
        }
        assert!(charged, "la batterie ne s'est jamais chargée");
        assert!(night_served, "personne n'a eu de courant la nuit");
    }

    #[test]
    fn a_dark_quarter_raises_alerts_that_a_line_clears() {
        use crate::alerts::{AlertKind, Problem};
        let gas = [(ServiceKind::GasPlant, 12)];
        let east = [(ServiceKind::TransformerStation, 70), (ServiceKind::FireHouse, 80)];
        let mut world = two_quarters(RULES, &gas, &east);
        live(&mut world, 3_000);
        let alerts = world.alerts();
        let dark = alerts.iter().find(|a| a.kind == AlertKind::Problem(Problem::NoPower)).expect("pas d'alerte de courant");
        // Logements vides et sans courant : personne ne s'y installe.
        assert!(dark.buildings > 0 && world.census().population == 0);
        let at = dark.at.unwrap();
        assert!(world.building_problems(at).contains(Problem::NoPower));
        assert_eq!(world.building_problems(at).worst(), Some(Problem::NoPower));
        // La caserne (consomme) est dans le noir, le transformateur non.
        assert!(world.service_problems(2).contains(Problem::NoPower));
        assert!(world.service_problems(1).is_empty());
        // Assez de production en tout : pas de pénurie, juste un quartier isolé.
        assert!(!alerts.iter().any(|a| matches!(a.kind, AlertKind::PowerShortage { .. })));
        let (a, b) = (center(&world, 0), center(&world, 1));
        line(&mut world, a, b);
        live(&mut world, 300);
        assert!(!world.alerts().iter().any(|a| a.kind == AlertKind::Problem(Problem::NoPower)), "{:?}", world.alerts());
        assert!(world.troubled_buildings().is_empty());
        assert!(world.service_problems(2).is_empty());
        assert!(world.services().iter().any(|s| s.kind == ServiceKind::GasPlant && world.service_output_kw(s) > 0));
    }

    #[test]
    fn a_coal_plant_next_door_flags_the_smoked_homes() {
        use crate::alerts::Problem;
        let coal = [(ServiceKind::CoalPlant, 8), (ServiceKind::CoalPlant, 22), (ServiceKind::CoalPlant, 36)];
        let mut world = smog_town(RULES, &coal);
        live(&mut world, 1_000);
        // Le vent tourne d'un jour à l'autre : en douze jours, il rabat la
        // fumée sur les maisons.
        let mut flagged = false;
        for _ in 0..48 {
            // Un quart de jour.
            live(&mut world, 1_800);
            for (tile, p) in world.troubled_buildings() {
                let heavy = world.exposure_at(tile) >= Fixed::from_permille(crate::alerts::HEAVY_EXPOSURE_PERMILLE);
                assert_eq!(p.contains(Problem::Pollution), heavy);
                flagged |= heavy;
            }
        }
        assert!(flagged, "personne d'enfumé");
        assert!(world.alerts().iter().all(|a| a.at.is_none() || a.buildings > 0));
    }

    #[test]
    fn garbage_piles_up_without_trucks_and_a_landfill_clears_it() {
        use crate::alerts::{AlertKind, Problem};
        let mut dirty = smog_town(RULES, &[]);
        let mut served = smog_town(RULES, &[(ServiceKind::Landfill, 45)]);
        let three_days = 3 * dirty.config().ticks_per_day as u32;
        live(&mut dirty, three_days);
        live(&mut served, three_days);
        assert!(dirty.census().population > 0 && served.census().population > 0);

        // Sans benne : tout déborde, alerte et bonheur en baisse.
        let g = dirty.garbage().unwrap();
        assert!(g.produced_kg_day > 0 && g.capacity_kg_day == 0);
        assert!(g.piled_residents > 0 && dirty.census().garbage_share > Fixed::ZERO);
        let piled = dirty.troubled_buildings().into_iter().filter(|(_, p)| p.contains(Problem::Garbage)).count();
        assert!(piled > 0);
        assert!(dirty.alerts().iter().any(|a| a.kind == AlertKind::Problem(Problem::Garbage) && a.residents > 0 && a.at.is_some()));
        let clean = Census { garbage_share: Fixed::ZERO, ..*dirty.census() };
        assert!(dirty.census().happiness_target() < clean.happiness_target());
        let (tile, _) = dirty.troubled_buildings().into_iter().find(|(_, p)| p.contains(Problem::Garbage)).unwrap();
        assert_eq!(dirty.overlay_cell(Overlay::Garbage, tile), Some(Fixed::ONE));

        // Une décharge au bout de la rue : tout est ramassé.
        let g = served.garbage().unwrap();
        assert_eq!(g.piled_residents, 0);
        assert!(g.capacity_kg_day >= g.produced_kg_day);
        assert!(g.rate_kg_day(0) > 0 && g.stored_kg(served.services()[0].id) > 0);
        let home = served.buildings().iter().find(|(_, b)| b.is_household() && b.complete).map(|(id, _)| id.index()).unwrap();
        assert_eq!(g.served_by(home), Some(0));
        assert!(served.alerts().iter().all(|a| a.kind != AlertKind::Problem(Problem::Garbage)));
        assert!(served.nature_budget().service_upkeep_cents >= ServiceKind::Landfill.garbage_upkeep_cents());

        // Pleine, la décharge ne reçoit plus rien.
        let id = served.services()[0].id;
        served.garbage.fill_landfill(id, ServiceKind::Landfill.landfill_capacity_kg());
        live(&mut served, three_days);
        let g = served.garbage().unwrap();
        assert_eq!((g.full_landfills, g.rate_kg_day(0)), (1, 0));
        assert!(g.piled_residents > 0);
        assert!(served.alerts().iter().any(|a| a.kind == AlertKind::LandfillFull { count: 1 }));
    }

    #[test]
    fn an_incinerator_without_power_collects_nothing() {
        let mut config = SimConfig { road_construction: false, building_construction: false, water_required: false, ..SimConfig::default() };
        config.budget.start_funds_cents = 100_000_000;
        let mut world = World::new(config, 9, Terrain::flat(64, 48));
        world.queue(Command::BuildRoad { from: tile_point(1, 20), to: tile_point(62, 20), spec: crate::road::RoadSpec::TWO_WAY });
        world.queue(Command::BuildService { kind: ServiceKind::IncinerationPlant, at: tile_point(45, 16) });
        live(&mut world, 2 * crate::garbage::ROUND_TICKS as u32);
        assert_eq!(world.services().len(), 1);
        assert!(world.service_problems(0).contains(crate::alerts::Problem::NoPower));
        assert_eq!(world.garbage().unwrap().capacity_kg_day, 0);
    }

    /// Deux rues de logements (quelques centaines d'habitants), services au
    /// bout de la première.
    fn health_town(kinds: &[(ServiceKind, i32)]) -> World {
        let mut world = smog_town(RULES, kinds);
        world.config.police_required = true;
        world.queue(Command::BuildRoad { from: tile_point(1, 28), to: tile_point(40, 28), spec: crate::road::RoadSpec::TWO_WAY });
        world.queue(Command::BuildRoad { from: tile_point(2, 20), to: tile_point(2, 28), spec: crate::road::RoadSpec::TWO_WAY });
        world.queue(Command::ZoneRect { rect: Rect::new(4, 25, 38, 31), zone: ZoneType::Residential });
        world.tick();
        world
    }

    #[test]
    fn the_sick_wait_without_a_clinic_and_one_nearby_treats_them() {
        use crate::alerts::{AlertKind, Problem};
        let mut alone = health_town(&[]);
        let mut cared = health_town(&[(ServiceKind::MedicalClinic, 45), (ServiceKind::Cemetery, 54)]);
        let six_days = 6 * alone.config().ticks_per_day as u32;
        let (mut sick_alone, mut sick_cared) = (0, 0);
        for _ in 0..24 {
            live(&mut alone, six_days / 24);
            live(&mut cared, six_days / 24);
            sick_alone += alone.health().unwrap().sick_residents;
            sick_cared += cared.health().unwrap().sick_residents;
        }
        assert!(alone.census().population > 0 && cared.census().population > 0);

        // Sans soins ni cimetière : malades, défunts qui attendent, deuil.
        let h = alone.health().unwrap();
        assert!(sick_alone > 0 && h.care_capacity == 0);
        assert!(h.bodies_waiting > 0 && h.mourning_residents > 0, "{} défunts", h.bodies_waiting);
        let troubled = alone.troubled_buildings();
        assert!(troubled.iter().any(|(_, p)| p.contains(Problem::Mourning)));
        assert!(alone.alerts().iter().any(|a| a.kind == AlertKind::Problem(Problem::Mourning) && a.residents > 0));
        let calm = Census { mourning_share: Fixed::ZERO, sick_share: Fixed::ZERO, ..*alone.census() };
        assert!(alone.census().happiness_target() < calm.happiness_target());
        let (tile, _) = troubled.iter().find(|(_, p)| p.contains(Problem::Mourning)).unwrap();
        assert_eq!(alone.overlay_cell(Overlay::Health, *tile), Some(Fixed::ONE));

        // Clinique et cimetière au bout de la rue : soignés et enterrés.
        let h = cared.health().unwrap();
        assert!(sick_cared < sick_alone, "{sick_cared} malades soignés contre {sick_alone}");
        assert_eq!((h.sick_flagged_residents, h.mourning_residents), (0, 0));
        assert!(cared.services().iter().any(|s| s.kind == ServiceKind::Cemetery && h.graves_used(s.id) > 0));
        let home = cared.buildings().iter().find(|(_, b)| b.is_household() && b.complete).map(|(id, _)| id.index()).unwrap();
        assert_eq!(h.care_of(home), Some(0));
        assert!(cared.troubled_buildings().iter().all(|(_, p)| !p.contains(Problem::Sick) && !p.contains(Problem::Mourning)));
        assert!(cared.nature_budget().service_upkeep_cents >= ServiceKind::Hospital.health_upkeep_cents() / 10);

        // Cimetière plein : plus personne n'est reçu.
        let id = cared.services()[1].id;
        cared.health.fill_cemetery(id, ServiceKind::Cemetery.graves());
        live(&mut cared, six_days / 6);
        let h = cared.health().unwrap();
        assert_eq!((h.full_cemeteries, h.rate_per_day(1), h.funeral_capacity), (1, 0, 0));
        assert!(cared.alerts().iter().any(|a| a.kind == AlertKind::CemeteryFull { count: 1 }));
    }

    #[test]
    fn crime_grows_without_police_and_a_station_nearby_patrols() {
        use crate::alerts::{AlertKind, Problem};
        let mut alone = health_town(&[]);
        let mut patrolled = health_town(&[(ServiceKind::PoliceStation, 45)]);
        let ten_days = 10 * alone.config().ticks_per_day as u32;
        let station = patrolled.services()[0].id;
        let (mut held, mut solved) = (0, 0);
        for _ in 0..20 {
            live(&mut alone, ten_days / 20);
            live(&mut patrolled, ten_days / 20);
            let q = patrolled.police().unwrap();
            held += q.held(station);
            solved += q.rate_per_day(0);
        }
        assert!(alone.census().population > 0 && patrolled.census().population > 0);

        // Sans police : délits impunis, quartier peu sûr, moins de bonheur.
        let p = alone.police().unwrap();
        assert!(p.open_cases > 0 && p.capacity_per_day == 0);
        assert!(p.unsafe_residents > 0, "{} affaires ouvertes", p.open_cases);
        let troubled = alone.troubled_buildings();
        let (tile, _) = troubled.iter().find(|(_, q)| q.contains(Problem::Crime)).expect("aucun bâtiment peu sûr");
        assert!(alone.overlay_cell(Overlay::Crime, *tile).unwrap() >= Fixed::from_permille(500));
        assert!(alone.alerts().iter().any(|a| a.kind == AlertKind::Problem(Problem::Crime)));
        let calm = Census { crime_share: Fixed::ZERO, ..*alone.census() };
        assert!(alone.census().happiness_target() < calm.happiness_target());

        // Un poste au bout de la rue : affaires résolues, détenus.
        let q = patrolled.police().unwrap();
        assert!(q.open_cases * 3 < p.open_cases, "{} affaires contre {}", q.open_cases, p.open_cases);
        assert!(q.unsafe_residents < p.unsafe_residents);
        assert!(held > 0 && solved > 0);
        let home = patrolled.buildings().iter().find(|(_, b)| b.is_household() && b.complete).map(|(id, _)| id.index()).unwrap();
        assert_eq!(q.patrolled_by(home), Some(0));
        assert!(patrolled.nature_budget().service_upkeep_cents >= ServiceKind::PoliceStation.police_upkeep_cents());

        // Cellules pleines : le poste n'arrête plus, alerte.
        patrolled.police.fill(station, ServiceKind::PoliceStation.jail_places() * 4);
        live(&mut patrolled, ten_days / 200);
        let q = patrolled.police().unwrap();
        assert_eq!((q.full_stations, q.capacity_per_day), (1, 0));
        assert!(patrolled.alerts().iter().any(|a| a.kind == AlertKind::JailsFull { count: 1 }));
    }

    #[test]
    fn a_prison_takes_the_stations_detainees() {
        let mut town = health_town(&[(ServiceKind::PoliceStation, 45)]);
        town.queue(Command::BuildService { kind: ServiceKind::Prison, at: tile_point(20, 16) });
        let six_days = 6 * town.config().ticks_per_day as u32;
        live(&mut town, six_days);
        assert_eq!(town.services().len(), 2, "prison non posée");
        let p = town.police().unwrap();
        let (station, prison) = (town.services()[0].id, town.services()[1].id);
        assert!(p.held(prison) > p.held(station), "{} en prison, {} au poste", p.held(prison), p.held(station));
    }

    /// Les logements livrés, de l'ouest à l'est.
    fn homes(world: &World) -> Vec<TileId> {
        let width = world.zoning().width() as usize;
        let mut homes: Vec<TileId> = world.buildings().iter().filter(|(_, b)| b.is_household() && b.complete).map(|(_, b)| b.tile).collect();
        homes.sort_by_key(|t| t.index() % width);
        homes
    }

    /// Un logement livré, le plus à l'ouest (loin des services).
    fn far_home(world: &World) -> TileId {
        homes(world).first().copied().expect("aucune maison")
    }

    /// Ville de test qui a eu le temps de pousser (le feu éteint jusque-là).
    fn grown_town(kinds: &[(ServiceKind, i32)]) -> World {
        let mut town = health_town(kinds);
        let four_days = 4 * town.config().ticks_per_day as u32;
        live(&mut town, four_days);
        town.config.fire_required = true;
        // Une tournée : la portée des casernes est calculée.
        live(&mut town, crate::fire::ROUND_TICKS as u32);
        town
    }

    /// Joue `ticks` ticks ; vrai si un bâtiment a brûlé entièrement.
    fn live_burning(world: &mut World, ticks: u32) -> bool {
        let mut burned = false;
        for _ in 0..ticks {
            burned |= world.tick().events.iter().any(|e| matches!(e, SimEvent::BuildingBurnedDown { .. }));
        }
        burned
    }

    #[test]
    fn a_home_burns_down_without_firemen_and_a_station_saves_it() {
        use crate::alerts::{AlertKind, Problem};
        let mut alone = grown_town(&[]);
        let mut covered = grown_town(&[(ServiceKind::FireStation, 45)]);

        // Sans pompiers : le feu se voit, puis la maison disparaît.
        let tile = far_home(&alone);
        let room = alone.census().housing_capacity;
        alone.ignite_for_tour(tile);
        live(&mut alone, 3 * crate::fire::ROUND_TICKS as u32);
        let f = alone.fire().unwrap();
        assert!(f.burning >= 1 && f.blaze(tile.index()).is_some_and(|b| b.truck.is_none() && b.damage > 0));
        assert!(alone.troubled_buildings().iter().any(|(t, p)| *t == tile && p.worst() == Some(Problem::Burning)));
        assert!(alone.alerts().iter().any(|a| a.kind == AlertKind::Problem(Problem::Burning) && a.at.is_some()));
        assert_eq!(alone.overlay_cell(Overlay::Fire, tile), Some(Fixed::ONE));
        assert!(live_burning(&mut alone, crate::fire::BURN_TICKS as u32), "rien n'a brûlé");
        assert!(alone.buildings().at(tile).and_then(|id| alone.buildings().get(id)).is_none_or(|b| !b.complete));
        assert!(alone.fire().unwrap().destroyed_today >= 1);
        assert!(alone.census().housing_capacity < room);
        assert_eq!(alone.zoning().get(tile), Some(ZoneType::Residential), "la parcelle reste zonée");

        // Une caserne au bout de la rue : le camion part, arrive, éteint.
        let tile = far_home(&covered);
        let slot = tile.index();
        let f = covered.fire().unwrap();
        assert_eq!(f.station_of(slot), Some(0));
        assert!(f.response_ms(slot).is_some_and(|ms| ms <= crate::fire::RESPONSE_RANGE_MS));
        assert!(covered.overlay_cell(Overlay::Fire, tile).unwrap() < Fixed::ONE);
        covered.ignite_for_tour(tile);
        live(&mut covered, crate::fire::ROUND_TICKS as u32 + 1);
        let f = covered.fire().unwrap();
        assert!(f.blaze(slot).is_some_and(|b| b.truck.is_some_and(|(station, _)| station == 0)));
        assert_eq!(f.out_of(0, covered.current_tick()), 1);
        assert!(!live_burning(&mut covered, crate::fire::BURN_TICKS as u32), "brûlé malgré la caserne");
        let f = covered.fire().unwrap();
        assert!(f.blaze(slot).is_none() && f.put_out_today(0) >= 1);
        assert!(covered.buildings().at(tile).and_then(|id| covered.buildings().get(id)).is_some_and(|b| b.complete));
        assert!(covered.nature_budget().service_upkeep_cents >= ServiceKind::FireStation.fire_upkeep_cents());
        // Le camion est rentré.
        live(&mut covered, 2 * crate::fire::EXTINGUISH_TICKS as u32);
        assert_eq!(covered.fire().unwrap().out_of(0, covered.current_tick()), 0);
    }

    #[test]
    fn water_bombers_save_a_home_out_of_reach_of_trucks() {
        let mut town = grown_town(&[(ServiceKind::FireHelicopterDepot, 45)]);
        let tile = far_home(&town);
        let slot = tile.index();
        town.ignite_for_tour(tile);
        live(&mut town, crate::fire::ROUND_TICKS as u32 + 1);
        let f = town.fire().unwrap();
        assert!(f.blaze(slot).is_some_and(|b| b.truck.is_none() && b.air.is_some_and(|(base, _)| base == 0)));
        assert_eq!((f.helicopters, f.helicopters_out), (2, 1));
        let sortie = town.sorties().iter().last().copied().expect("aucune sortie");
        assert_eq!((sortie.service, sortie.kind), (town.services()[0].id, crate::heli::SortieKind::Fire));
        assert!(!live_burning(&mut town, crate::fire::BURN_TICKS as u32), "brûlé malgré les hélicoptères");
        let f = town.fire().unwrap();
        assert!(f.blaze(slot).is_none() && f.put_out_today(0) >= 1);

        // Avant les règles 41 : la base ne fait rien, la maison brûle.
        let mut old = grown_town(&[(ServiceKind::FireHelicopterDepot, 45)]);
        old.set_rules(HELICOPTER_RULES - 1);
        let tile = far_home(&old);
        old.ignite_for_tour(tile);
        assert!(live_burning(&mut old, crate::fire::BURN_TICKS as u32 + crate::fire::ROUND_TICKS as u32));
        assert_eq!(old.sorties().total(), 0);
    }

    /// Ville de test, plus un service sur une rue à part (aucun chemin par
    /// la route vers les logements).
    fn island_town(kind: ServiceKind, module: Option<crate::module::ServiceModule>) -> World {
        let mut world = health_town(&[]);
        world.queue(Command::BuildRoad { from: tile_point(30, 44), to: tile_point(62, 44), spec: crate::road::RoadSpec::TWO_WAY });
        world.tick();
        world.queue(Command::BuildService { kind, at: tile_point(45, 40) });
        world.tick();
        assert_eq!(world.services().len(), 1, "service non posé");
        if let Some(module) = module {
            world.queue(Command::BuildModule { service: world.services()[0].id, module });
            world.tick();
            assert!(world.services()[0].modules.has(module), "module non posé");
        }
        world
    }

    #[test]
    fn a_hospital_evacuates_by_air_the_sick_its_ambulances_cannot_reach() {
        let mut town = island_town(ServiceKind::Hospital, None);
        let six_days = 6 * town.config().ticks_per_day as u32;
        live(&mut town, six_days);
        let h = town.health().unwrap();
        assert!(town.census().population > 0);
        assert_eq!(h.air_capacity, crate::heli::AIR_PATIENTS_PER_DAY);
        let home = town.buildings().iter().find(|(_, b)| b.is_household() && b.complete).map(|(id, _)| id.index()).unwrap();
        assert_eq!(h.care_of(home), None, "une ambulance passe par la route");
        assert!(town.sorties().iter().any(|s| s.kind == crate::heli::SortieKind::Medical && s.service == town.services()[0].id));

        let mut old = island_town(ServiceKind::Hospital, None);
        old.set_rules(HELICOPTER_RULES - 1);
        let six_days = 6 * old.config().ticks_per_day as u32;
        live(&mut old, six_days);
        assert_eq!((old.health().unwrap().air_capacity, old.sorties().total()), (0, 0));
        assert!(old.health().unwrap().sick_residents > town.health().unwrap().sick_residents);
    }

    #[test]
    fn a_police_helipad_handles_cases_out_of_reach_of_patrols() {
        use crate::module::ServiceModule;
        let mut bare = island_town(ServiceKind::PoliceStation, None);
        let mut flying = island_town(ServiceKind::PoliceStation, Some(ServiceModule::Helipad));
        assert_eq!((bare.services()[0].helicopters(), flying.services()[0].helicopters()), (0, 1));
        let ten_days = 10 * bare.config().ticks_per_day as u32;
        live(&mut bare, ten_days);
        live(&mut flying, ten_days);
        let station = flying.services()[0].id;
        assert_eq!(flying.police().unwrap().air_capacity, crate::heli::AIR_CASES_PER_DAY);
        assert!(flying.sorties().iter().any(|s| s.kind == crate::heli::SortieKind::Police && s.service == station));
        assert!(flying.police().unwrap().open_cases < bare.police().unwrap().open_cases);
        assert_eq!(bare.sorties().total(), 0);
    }

    #[test]
    fn a_fire_house_sends_its_two_trucks_and_the_next_fires_wait() {
        let mut town = grown_town(&[(ServiceKind::FireHouse, 45)]);
        let homes: Vec<TileId> = homes(&town).into_iter().take(4).collect();
        assert_eq!(homes.len(), 4);
        for tile in &homes {
            town.ignite_for_tour(*tile);
        }
        live(&mut town, crate::fire::ROUND_TICKS as u32 + 1);
        let f = town.fire().unwrap();
        let sent = homes.iter().filter(|t| f.blaze(t.index()).is_some_and(|b| b.truck.is_some())).count();
        let waiting = homes.iter().filter(|t| f.blaze(t.index()).is_some_and(|b| b.truck.is_none())).count();
        assert_eq!((sent, waiting), (2, 2));
        assert_eq!((f.trucks, f.trucks_out), (2, 2));
    }

    #[test]
    fn an_advanced_fire_spreads_to_the_neighbours() {
        let mut town = grown_town(&[]);
        // Une maison sur deux en feu : la propagation est un tirage.
        let homes: Vec<TileId> = homes(&town).into_iter().step_by(2).collect();
        for tile in &homes {
            town.ignite_for_tour(*tile);
        }
        let mut caught = 0;
        for _ in 0..crate::fire::BURN_TICKS {
            caught += town.tick().events.iter().filter(|e| matches!(e, SimEvent::FireStarted { id } if !homes.iter().any(|t| t.index() == id.index()))).count();
        }
        assert!(caught > 0, "aucun voisin n'a pris feu");
    }

    #[test]
    fn rain_halves_the_fire_risk_and_dry_heat_raises_it() {
        let mut world = smog_town(RULES, &[]);
        assert_eq!(world.fire_weather_permille(), 1_000, "sans climat : risque normal");
        // Pluie tous les jours.
        world.climate = Some(Climate::new(crate::ClimateParams { mean_dc: 120, amplitude_dc: 0, wet_percent: 100 }, 1));
        live(&mut world, 2);
        assert_eq!(world.fire_weather_permille(), 500);
        // Jamais de pluie, 35 °C.
        world.climate = Some(Climate::new(crate::ClimateParams { mean_dc: 350, amplitude_dc: 0, wet_percent: 0 }, 1));
        live(&mut world, 2);
        assert_eq!(world.fire_weather_permille(), 1_500);
    }

    #[test]
    fn old_saves_ignore_fire() {
        let mut world = smog_town(FIRE_RULES - 1, &[]);
        world.config.fire_required = true;
        let four_days = 4 * world.config().ticks_per_day as u32;
        live(&mut world, four_days);
        assert!(world.fire().is_none() && !world.has_overlay(Overlay::Fire));
        world.ignite_for_tour(far_home_any(&world));
        assert!(world.fire.blazes().next().is_none());
    }

    fn far_home_any(world: &World) -> TileId {
        world.buildings().iter().find(|(_, b)| b.complete).map(|(_, b)| b.tile).expect("aucun bâtiment")
    }

    /// Ville de test où l'on va à l'école.
    fn school_town(kinds: &[(ServiceKind, i32)]) -> World {
        let mut town = health_town(kinds);
        town.config.police_required = false;
        town.config.education_required = true;
        town
    }

    #[test]
    fn children_without_a_school_are_flagged_and_schools_enroll_them() {
        use crate::alerts::{AlertKind, Problem};
        let mut alone = school_town(&[]);
        let mut schooled = school_town(&[(ServiceKind::ElementarySchool, 45), (ServiceKind::HighSchool, 54)]);
        let six_days = 6 * alone.config().ticks_per_day as u32;
        live(&mut alone, six_days);
        live(&mut schooled, six_days);
        assert!(alone.census().population > 0 && schooled.census().population > 0);

        // Sans école : des élèves, aucun inscrit, logements signalés.
        let e = alone.education().unwrap();
        assert!(e.eligible[0] > 0 && e.eligible[1] > 0, "{:?} élèves", e.eligible);
        assert_eq!((e.enrolled_total, e.places), ([0; 3], [0; 3]));
        assert!(e.unschooled_residents > 0 && e.level() == Fixed::ZERO);
        let (tile, _) = alone.troubled_buildings().into_iter().find(|(_, p)| p.contains(Problem::NoSchool)).expect("aucun logement signalé");
        assert_eq!(alone.overlay_cell(Overlay::Education, tile), Some(Fixed::ONE));
        assert!(alone.alerts().iter().any(|a| a.kind == AlertKind::Problem(Problem::NoSchool) && a.residents > 0));
        let calm = Census { unschooled_share: Fixed::ZERO, ..*alone.census() };
        assert!(alone.census().happiness_target() < calm.happiness_target());
        assert_eq!(alone.budget_estimate().education_income_cents, 0);

        // École et lycée au bout de la rue : tout le monde est inscrit, et
        // le niveau d'études monte, avec les impôts.
        let e = schooled.education().unwrap();
        assert_eq!(e.enrolled_total[0], e.eligible[0]);
        assert_eq!(e.enrolled_total[1], e.eligible[1]);
        assert_eq!(e.enrolled_total[2], 0, "pas de haute école");
        assert_eq!(e.unschooled_residents, 0);
        assert_eq!(e.students(0) + e.students(1), e.eligible[0] + e.eligible[1]);
        let home =
            schooled.buildings().iter().find(|(id, b)| b.is_household() && b.complete && e.pupils_at(id.index())[0] > 0).map(|(id, _)| id.index()).unwrap();
        assert_eq!((e.school_of(home, 0), e.school_of(home, 1)), (Some(0), Some(1)));
        assert!(e.learned()[0] > Fixed::from_permille(400) && e.learned()[2] == Fixed::ZERO, "{:?}", e.learned());
        assert!(schooled.troubled_buildings().iter().all(|(_, p)| !p.contains(Problem::NoSchool)));
        let budget = schooled.budget_estimate();
        assert!(budget.education_income_cents > 0);
        assert!(budget.education_income_cents * 1_000 <= (budget.residential_tax_cents + budget.business_tax_cents) * crate::education::SKILLED_BONUS_PERMILLE);
        assert!(
            schooled.nature_budget().service_upkeep_cents
                >= ServiceKind::ElementarySchool.education_upkeep_cents() + ServiceKind::HighSchool.education_upkeep_cents()
        );
    }

    #[test]
    fn a_classroom_wing_adds_places_and_upkeep_and_refunds_by_age() {
        use crate::module::{ModuleError, ServiceModule};
        let mut town = school_town(&[(ServiceKind::ElementarySchool, 45)]);
        live(&mut town, 2);
        let id = town.services()[0].id;
        let upkeep = town.nature_budget().service_upkeep_cents;
        let wing = Command::BuildModule { service: id, module: ServiceModule::ClassroomWing };
        town.queue(wing.clone());
        let built = SimEvent::ModuleBuilt { kind: ServiceKind::ElementarySchool, module: ServiceModule::ClassroomWing, cost_cents: 320_000 };
        assert!(town.tick().events.contains(&built));
        assert_eq!(town.services()[0].school_places(), 1_800);
        assert_eq!(town.nature_budget().service_upkeep_cents, upkeep + 60_000);
        let day = town.config().ticks_per_day as u32;
        live(&mut town, day);
        assert_eq!(town.education().unwrap().places[0], 1_800);
        // Refus : déjà là, étranger à l'école, service inconnu.
        assert_eq!(rejects(&mut town, wing), [CommandError::Module(ModuleError::AlreadyBuilt)]);
        assert_eq!(
            rejects(&mut town, Command::BuildModule { service: id, module: ServiceModule::FireBay }),
            [CommandError::Module(ModuleError::NotForService)]
        );
        assert_eq!(
            rejects(&mut town, Command::RemoveModule { service: 99, module: ServiceModule::ClassroomWing }),
            [CommandError::Module(ModuleError::NoService)]
        );
        // Démoli dans le mois : 90 % rendus.
        town.queue(Command::RemoveModule { service: id, module: ServiceModule::ClassroomWing });
        let removed = SimEvent::ModuleRemoved { kind: ServiceKind::ElementarySchool, module: ServiceModule::ClassroomWing, refund_cents: 288_000 };
        assert!(town.tick().events.contains(&removed));
        assert_eq!(town.services()[0].school_places(), 1_200);
        assert_eq!(
            rejects(&mut town, Command::RemoveModule { service: id, module: ServiceModule::ClassroomWing }),
            [CommandError::Module(ModuleError::NotBuilt)]
        );
        // Modules des réseaux : seulement à partir des règles 39.
        let mut early = smog_town(NETWORK_MODULE_RULES - 1, &[(ServiceKind::GroundwaterPump, 45)]);
        early.tick();
        let id = early.services()[0].id;
        assert_eq!(
            rejects(&mut early, Command::BuildModule { service: id, module: ServiceModule::ExtraPump }),
            [CommandError::Module(ModuleError::Unavailable)]
        );
        let mut now = smog_town(RULES, &[(ServiceKind::GroundwaterPump, 45)]);
        now.tick();
        let id = now.services()[0].id;
        now.queue(Command::BuildModule { service: id, module: ServiceModule::ExtraPump });
        now.tick();
        assert_eq!(now.services()[0].water_peak_l(), ServiceKind::GroundwaterPump.water_peak_l() * 3 / 2);
        // Avant les règles 38 : refusé.
        let mut old = smog_town(MODULE_RULES - 1, &[(ServiceKind::ElementarySchool, 45)]);
        old.tick();
        let id = old.services()[0].id;
        assert_eq!(
            rejects(&mut old, Command::BuildModule { service: id, module: ServiceModule::ClassroomWing }),
            [CommandError::Module(ModuleError::Unavailable)]
        );
    }

    #[test]
    fn a_full_school_leaves_the_farthest_children_out() {
        let mut town = school_town(&[(ServiceKind::ElementarySchool, 45)]);
        town.education.cap = Some(1);
        let four_days = 4 * town.config().ticks_per_day as u32;
        live(&mut town, four_days);
        let e = town.education().unwrap();
        assert!(e.eligible[0] > 1, "{} élèves", e.eligible[0]);
        assert_eq!((e.enrolled_total[0], e.students(0)), (1, 1));
        assert!(e.unschooled_residents > 0);
        // Les inscrits habitent plus près de l'école que les autres.
        let width = town.zoning().width() as usize;
        let east = |slot: usize| slot % width;
        let homes: Vec<usize> =
            town.buildings().iter().filter(|(id, b)| b.is_household() && b.complete && e.pupils_at(id.index())[0] > 0).map(|(id, _)| id.index()).collect();
        let nearest_out = homes.iter().filter(|s| e.enrolled_at(**s)[0] < e.pupils_at(**s)[0]).map(|s| east(*s)).max().unwrap();
        let farthest_in = homes.iter().filter(|s| e.enrolled_at(**s)[0] > 0).map(|s| east(*s)).min().unwrap();
        assert!(farthest_in >= nearest_out, "inscrit en {farthest_in}, refusé en {nearest_out}");
    }

    #[test]
    fn a_school_without_power_teaches_nobody() {
        let mut config = SimConfig { road_construction: false, building_construction: false, water_required: false, ..SimConfig::default() };
        config.budget.start_funds_cents = 100_000_000;
        let mut world = World::new(config, 9, Terrain::flat(64, 48));
        world.queue(Command::BuildRoad { from: tile_point(1, 20), to: tile_point(62, 20), spec: crate::road::RoadSpec::TWO_WAY });
        world.queue(Command::BuildService { kind: ServiceKind::ElementarySchool, at: tile_point(45, 16) });
        live(&mut world, 2 * crate::education::ROUND_TICKS as u32);
        assert_eq!(world.services().len(), 1);
        assert!(world.service_problems(0).contains(crate::alerts::Problem::NoPower));
        assert_eq!(world.education().unwrap().places, [0; 3]);
    }

    /// Ville de [`health_town`] dont les paliers démarrent maintenant.
    fn progressing_town() -> World {
        let mut town = health_town(&[]);
        town.queue(Command::SetProgression { enabled: true });
        town.tick();
        town
    }

    fn rejects(world: &mut World, command: Command) -> Vec<CommandError> {
        world.queue(command);
        world.tick().rejects().cloned().collect()
    }

    #[test]
    fn locked_tools_wait_for_their_milestone() {
        use crate::progression::Feature;
        let mut town = progressing_town();
        let p = town.progression().unwrap();
        assert_eq!((p.milestone(), p.xp()), (0, 0), "la ville de départ ne rapporte rien");
        let highway = Command::BuildRoad { from: tile_point(2, 40), to: tile_point(40, 40), spec: crate::road::RoadSpec::HIGHWAY };
        assert_eq!(rejects(&mut town, highway.clone()), [CommandError::Locked { milestone: 8 }]);
        let school = Command::BuildService { kind: ServiceKind::ElementarySchool, at: tile_point(45, 16) };
        assert_eq!(rejects(&mut town, school.clone()), [CommandError::Locked { milestone: 2 }]);
        let taxes = Command::SetTaxes { residential_percent: 12, business_percent: 12 };
        assert_eq!(rejects(&mut town, taxes.clone()), [CommandError::Locked { milestone: Feature::Taxes.milestone() }]);
        let roundabout = Command::BuildRoundabout {
            center: tile_point(60, 40),
            radius_m: Fixed::from_int(20),
            spec: crate::road::RoadSpec::TWO_WAY,
            island: crate::road::RoundaboutIsland::Lawn,
        };
        assert_eq!(rejects(&mut town, roundabout), [CommandError::Locked { milestone: Feature::Roundabouts.milestone() }]);
        let line = Command::BuildPowerLine { from: tile_point(5, 40), to: tile_point(40, 40) };
        assert_eq!(rejects(&mut town, line), [CommandError::Locked { milestone: Feature::PowerLines.milestone() }]);
        let street = Command::BuildRoad { from: tile_point(2, 40), to: tile_point(40, 40), spec: crate::road::RoadSpec::TWO_WAY };
        assert!(rejects(&mut town, street).is_empty(), "la rue est permise dès la fondation");
        assert!(town.locked(&Command::BuildService { kind: ServiceKind::SmallCoalPlant, at: tile_point(45, 16) }).is_none());

        // Sans paliers (démo, « tout débloquer ») ou sous les règles 12 : tout est permis.
        let mut free = health_town(&[]);
        assert!(free.progression().is_none());
        assert!([&highway, &school, &taxes].iter().all(|c| free.locked(c).is_none()));
        let mut old = smog_town(PROGRESSION_RULES - 1, &[]);
        old.queue(Command::SetProgression { enabled: true });
        old.tick();
        assert!(old.progression().is_none() && old.locked(&school).is_none());
        assert!(rejects(&mut free, taxes).is_empty());
    }

    #[test]
    fn a_growing_town_reaches_milestones_and_their_rewards() {
        let mut town = progressing_town();
        let start = town.census().population;
        let (mut reached, mut paid) = (Vec::new(), 0);
        let mut funds = town.treasury().funds_cents;
        for _ in 0..4 * town.config().ticks_per_day {
            let report = town.tick();
            for event in &report.events {
                if let SimEvent::MilestoneReached { milestone, reward_cents } = event {
                    reached.push(*milestone);
                    paid += reward_cents;
                    assert!(town.treasury().funds_cents >= funds + reward_cents - town.treasury().works_cents.max(0), "prime versée");
                }
            }
            funds = town.treasury().funds_cents;
        }
        let p = town.progression().unwrap();
        let grown = town.census().population - start;
        assert!(grown > 0 && p.xp() >= u64::from(grown), "{} points pour {grown} habitants de plus", p.xp());
        assert!(!reached.is_empty() && reached.windows(2).all(|w| w[1] == w[0] + 1) && reached[0] == 1, "{reached:?}");
        assert_eq!(*reached.last().unwrap(), p.milestone());
        assert_eq!(paid, (1..=usize::from(p.milestone())).map(|m| crate::progression::MILESTONE_REWARD_CENTS[m]).sum::<i64>());

        // Le palier 2 débloque l'école ; son premier bâtiment rapporte un bonus.
        if p.milestone() >= 2 {
            let xp = p.xp();
            assert!(rejects(&mut town, Command::BuildService { kind: ServiceKind::ElementarySchool, at: tile_point(45, 16) }).is_empty());
            assert!(town.progression().unwrap().xp() >= xp + 18);
        }
    }

    #[test]
    fn advanced_services_wait_for_the_development_tree() {
        use crate::progression::TreeError;
        let mut town = progressing_town();
        town.grant_xp_for_tour(3_500);
        let mut reached = 0;
        for _ in 0..crate::progression::ROUND_TICKS {
            reached += town.tick().events.iter().filter(|e| matches!(e, SimEvent::MilestoneReached { .. })).count();
        }
        assert_eq!(town.progression().unwrap().milestone(), 7, "{} points", town.progression().unwrap().xp());
        assert_eq!(reached, 7, "paliers 1 à 7");
        assert_eq!(town.progression().unwrap().points(), (16, 16));
        let tower = Command::BuildService { kind: ServiceKind::FirewatchTower, at: tile_point(45, 16) };
        assert_eq!(rejects(&mut town, tower.clone()), [CommandError::Undeveloped { kind: ServiceKind::FirewatchTower }]);
        // Un bâtiment de base n'a rien à acheter ; un nœud trop haut attend son palier.
        let develop = |kind| Command::DevelopService { kind };
        assert_eq!(rejects(&mut town, develop(ServiceKind::FireHouse)), [CommandError::Tree(TreeError::NotANode)]);
        assert_eq!(rejects(&mut town, develop(ServiceKind::College)), [CommandError::Tree(TreeError::Milestone(8))]);
        town.queue(develop(ServiceKind::FirewatchTower));
        let report = town.tick();
        assert!(report.events.iter().any(|e| matches!(e, SimEvent::ServiceDeveloped { kind: ServiceKind::FirewatchTower, points: 1 })));
        assert_eq!(town.progression().unwrap().points(), (16, 15));
        assert!(rejects(&mut town, tower.clone()).is_empty(), "acheté : la tour se pose");
        assert_eq!(town.services().len(), 1);
        assert_eq!(rejects(&mut town, develop(ServiceKind::FirewatchTower)), [CommandError::Tree(TreeError::AlreadyUnlocked)]);

        // Règles 13 : paliers sans arbre ; acheter ne fait rien.
        let mut old = health_town(&[]);
        old.set_rules(PROGRESSION_RULES);
        old.queue(Command::SetProgression { enabled: true });
        old.tick();
        old.grant_xp_for_tour(3_500);
        live(&mut old, crate::progression::ROUND_TICKS as u32);
        assert_eq!(old.progression().unwrap().milestone(), 7);
        assert!(!old.development_on() && old.undeveloped(&tower).is_none());
        old.queue(develop(ServiceKind::FirewatchTower));
        assert!(!old.tick().events.iter().any(|e| matches!(e, SimEvent::ServiceDeveloped { .. } | SimEvent::CommandRejected { .. })));
        assert!(rejects(&mut old, tower).is_empty());
    }

    #[test]
    fn old_saves_ignore_education() {
        let mut world = smog_town(EDUCATION_RULES - 1, &[]);
        world.config.education_required = true;
        let four_days = 4 * world.config().ticks_per_day as u32;
        live(&mut world, four_days);
        assert!(world.education().is_none() && !world.has_overlay(Overlay::Education));
        assert_eq!(world.census().unschooled_share, Fixed::ZERO);
        assert_eq!(world.budget_estimate().education_income_cents, 0);
    }

    #[test]
    fn old_saves_ignore_police() {
        let mut world = smog_town(POLICE_RULES - 1, &[]);
        let four_days = 4 * world.config().ticks_per_day as u32;
        live(&mut world, four_days);
        assert!(world.police().is_none() && !world.has_overlay(Overlay::Crime));
        assert_eq!(world.census().crime_share, Fixed::ZERO);
    }

    #[test]
    fn old_saves_ignore_health() {
        let mut world = smog_town(HEALTH_RULES - 1, &[]);
        let four_days = 4 * world.config().ticks_per_day as u32;
        live(&mut world, four_days);
        assert!(world.health().is_none() && !world.has_overlay(Overlay::Health));
        assert_eq!(world.census().mourning_share, Fixed::ZERO);
    }

    #[test]
    fn old_saves_ignore_garbage() {
        let mut world = smog_town(GARBAGE_RULES - 1, &[]);
        let three_days = 3 * world.config().ticks_per_day as u32;
        live(&mut world, three_days);
        assert!(world.garbage().is_none() && !world.has_overlay(Overlay::Garbage));
        assert_eq!(world.census().garbage_share, Fixed::ZERO);
        assert!(world.troubled_buildings().iter().all(|(_, p)| !p.contains(crate::alerts::Problem::Garbage)));
    }

    #[test]
    fn old_saves_ignore_power_lines() {
        let mut world = two_quarters(TRANSMISSION_RULES - 1, &[], &[(ServiceKind::TransformerStation, 70)]);
        let b = center(&world, 0);
        line(&mut world, b, tile_point(95, 16));
        live(&mut world, 2_000);
        assert!(world.power().unwrap().unpowered_residents > 0);
        assert_eq!(world.power().unwrap().import_kw, 0);
        assert_eq!(world.nature_budget().power_purchases_cents, 0);
    }

    #[test]
    fn short_or_off_map_lines_are_refused_and_ends_weld_together() {
        let mut world = two_quarters(RULES, &[], &[]);
        assert_eq!(world.plan_power_line(tile_point(10, 10), tile_point(11, 10)).unwrap_err(), crate::transmission::LineError::Length);
        let outside = Point::new(Fixed::from_int(-5), Fixed::from_int(40));
        assert_eq!(world.plan_power_line(outside, tile_point(11, 10)).unwrap_err(), crate::transmission::LineError::OutOfBounds);
        line(&mut world, tile_point(10, 10), tile_point(30, 10));
        // Le départ, à 5 m du bout de la première, s'y soude.
        let near = Point::new(tile_point(30, 10).x + Fixed::from_int(5), tile_point(30, 10).y);
        assert_eq!(world.plan_power_line(near, tile_point(40, 12)).unwrap().from, tile_point(30, 10));
        world.queue(Command::RemovePowerLine { id: 0 });
        world.tick();
        assert!(world.power_lines().is_empty());
    }

    /// Une ville en longueur : logements à l'ouest, emplois à l'est, deux
    /// rues parallèles reliées aux bouts (une boucle de 3,4 km), un dépôt.
    fn bus_town(rules: u32) -> World {
        let mut config = SimConfig {
            road_construction: false,
            building_construction: false,
            power_required: false,
            water_required: false,
            police_required: false,
            fire_required: false,
            education_required: false,
            health_required: false,
            garbage_required: false,
            pollution: false,
            ..SimConfig::default()
        };
        config.budget.start_funds_cents = 100_000_000;
        let mut world = World::new(config, 5, Terrain::flat(204, 44));
        world.set_rules(rules);
        let street = crate::road::RoadSpec::TWO_WAY;
        for (a, b) in [((1, 10), (198, 10)), ((198, 10), (198, 34)), ((198, 34), (1, 34)), ((1, 34), (1, 10))] {
            world.queue(Command::BuildRoad { from: tile_point(a.0, a.1), to: tile_point(b.0, b.1), spec: street });
        }
        world.queue(Command::ZoneRect { rect: Rect::new(4, 11, 44, 14), zone: ZoneType::Residential });
        world.queue(Command::ZoneRect { rect: Rect::new(150, 11, 172, 14), zone: ZoneType::Commercial });
        world.queue(Command::ZoneRect { rect: Rect::new(173, 11, 195, 14), zone: ZoneType::Industrial });
        world.tick();
        if rules >= TRANSIT_RULES {
            world.queue(Command::BuildService { kind: ServiceKind::BusDepot, at: tile_point(100, 40) });
            world.tick();
            assert_eq!(world.services().len(), 1, "dépôt non posé");
        }
        live(&mut world, 3_000);
        world
    }

    /// Ouvre la ligne de l'ouest à l'est, côté intérieur de la boucle.
    fn open_line(world: &mut World) -> u32 {
        for x in [24, 172] {
            let errors = rejects(world, Command::BuildBusStop { at: tile_point(x, 11) });
            assert!(errors.is_empty(), "{errors:?}");
        }
        let ids: Vec<u32> = world.transit().unwrap().stops().iter().map(|s| s.id).collect();
        assert!(rejects(world, Command::CreateLine { stops: vec![ids[0], ids[1], ids[0]] }).is_empty());
        world.transit().unwrap().lines()[0].id
    }

    fn rush(world: &World) -> (u64, u64, u64) {
        let traffic = world.traffic();
        let (walkers, vehicles) = traffic.modes();
        (walkers, vehicles, traffic.riders())
    }

    #[test]
    fn a_bus_line_takes_drivers_off_the_road_and_sells_tickets() {
        let mut car_town = bus_town(RULES);
        let mut bus = bus_town(RULES);
        let id = open_line(&mut bus);
        let status = bus.transit().unwrap().status(0).cloned().unwrap();
        assert_eq!((status.state, status.running), (crate::transit::LineState::Running, 3));
        // Deux balayages complets du trafic.
        live(&mut bus, 1_500);
        live(&mut car_town, 1_500);
        let (walk, drive, ride) = rush(&bus);
        let (walk0, drive0, ride0) = rush(&car_town);
        eprintln!("sans bus : {walk0} à pied, {drive0} en voiture ; avec : {walk} à pied, {drive} en voiture, {ride} en bus");
        assert_eq!(ride0, 0);
        assert!(ride > 0 && drive < drive0, "le bus prend des automobilistes");
        assert_eq!(walk, walk0, "les piétons ne changent pas");
        assert!(bus.traffic().trips().iter().filter(|t| t.riders > 0).all(|t| t.ride.is_some_and(|r| r.0 == id)));
        let (boarded, alighted) = (0..2).map(|i| bus.traffic().stop_use(i)).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
        assert_eq!((u64::from(boarded), u64::from(alighted)), (ride, ride));
        // Billets et entretien au budget.
        let budget = bus.budget_estimate();
        let days = bus.config().days_per_month as i64;
        assert_eq!(budget.transit_fares_cents, ride as i64 * 2 * days * i64::from(crate::transit::DEFAULT_FARE_CENTS));
        let upkeep = crate::transit::DEPOT_UPKEEP_CENTS + 3 * crate::transit::BUS_UPKEEP_CENTS + 2 * crate::transit::STOP_UPKEEP_CENTS;
        assert_eq!(budget.transit_upkeep_cents, upkeep);
        assert_eq!(car_town.budget_estimate().transit_upkeep_cents, crate::transit::DEPOT_UPKEEP_CENTS);
        // Les bus chargent la rue : leurs passages comptent.
        assert!(bus.transit().unwrap().status(0).unwrap().route.as_ref().unwrap().route.iter().all(|(s, _)| bus.traffic().load(*s) > 0));
    }

    #[test]
    fn a_full_line_sends_the_rest_back_to_their_cars() {
        let mut bus = bus_town(RULES);
        open_line(&mut bus);
        live(&mut bus, 1_500);
        let free = bus.traffic().line_riders(0);
        assert!(free.0 > 10 && free.1 == 0, "{free:?}");
        bus.transit.cap = Some(free.0 / 2);
        bus.transit.mark_dirty();
        live(&mut bus, 1_500);
        let (riders, refused) = bus.traffic().line_riders(0);
        assert_eq!(riders, free.0 / 2);
        assert!(refused > 0);
        assert_eq!(u64::from(riders), bus.traffic().riders());
    }

    #[test]
    fn a_dearer_ticket_or_fewer_buses_carry_fewer_riders() {
        let riders = |fare: u16, buses: u8| {
            let mut town = bus_town(RULES);
            let id = open_line(&mut town);
            assert!(rejects(&mut town, Command::SetLine { id, color: 2, buses, fare_cents: fare, articulated: false }).is_empty());
            live(&mut town, 1_500);
            town.traffic().riders()
        };
        let base = riders(200, 3);
        assert!(riders(800, 3) < base, "billet plus cher");
        assert!(riders(0, 3) > base, "gratuit");
        assert!(riders(200, 1) < base, "moins de bus, plus d'attente");
    }

    #[test]
    fn stops_lines_and_depots_say_why_they_fail() {
        use crate::transit::{LineState, TransitError};
        let mut town = bus_town(RULES);
        let transit = |e| vec![CommandError::Transit(e)];
        assert_eq!(rejects(&mut town, Command::BuildBusStop { at: tile_point(100, 22) }), transit(TransitError::NoRoad));
        assert_eq!(rejects(&mut town, Command::BuildBusStop { at: tile_point(2, 11) }), transit(TransitError::NearJunction));
        open_line(&mut town);
        assert_eq!(rejects(&mut town, Command::BuildBusStop { at: tile_point(26, 11) }), transit(TransitError::TooClose));
        assert_eq!(rejects(&mut town, Command::CreateLine { stops: vec![0] }), transit(TransitError::TooFewStops));
        assert_eq!(rejects(&mut town, Command::CreateLine { stops: vec![0, 9] }), transit(TransitError::UnknownStop));
        assert_eq!(rejects(&mut town, Command::RemoveLine { id: 7 }), transit(TransitError::UnknownLine));
        // Sans arbre (pas de paliers), les bus articulés sont permis.
        assert!(rejects(&mut town, Command::SetLine { id: 0, color: 1, buses: 2, fare_cents: 300, articulated: true }).is_empty());
        assert_eq!(town.transit().unwrap().status(0).map(|s| s.running), Some(2));
        // Le dépôt démoli : plus de bus.
        town.queue(Command::RemoveService { id: town.services()[0].id });
        town.tick();
        assert_eq!(town.transit().unwrap().status(0).map(|s| (s.state, s.running)), Some((LineState::NoBuses, 0)));
        // La rue de l'arrêt démolie : l'arrêt est hors route, la ligne aussi.
        let segment = town.transit().unwrap().place(0).unwrap().segment;
        town.queue(Command::BulldozeRoad { segment });
        town.tick();
        assert!(town.transit().unwrap().place(0).is_none());
        assert_eq!(town.transit().unwrap().status(0).map(|s| s.state), Some(LineState::StopOffRoad));
        // Retirer un arrêt d'une ligne de deux arrêts la supprime.
        town.queue(Command::RemoveBusStop { id: 0 });
        assert!(town.tick().events.contains(&SimEvent::BusStopRemoved { lines_removed: 1 }));
        assert!(town.transit().unwrap().lines().is_empty());
    }

    #[test]
    fn bus_lines_wait_for_the_depot_milestone_and_articulated_buses_for_the_tree() {
        use crate::progression::{Feature, MILESTONE_XP, Upgrade};
        let mut town = bus_town(RULES);
        town.queue(Command::SetProgression { enabled: true });
        town.tick();
        let stop = Command::BuildBusStop { at: tile_point(24, 11) };
        assert_eq!(Feature::BusLines.milestone(), ServiceKind::BusDepot.milestone());
        assert_eq!(rejects(&mut town, stop.clone()), [CommandError::Locked { milestone: Feature::BusLines.milestone() }]);
        town.grant_xp_for_tour(MILESTONE_XP[usize::from(Upgrade::ArticulatedBuses.milestone())]);
        live(&mut town, crate::progression::ROUND_TICKS as u32);
        let xp = town.progression().unwrap().xp();
        open_line(&mut town);
        assert_eq!(town.progression().unwrap().xp(), xp + 25, "bonus de la première ligne");
        let articulated = Command::SetLine { id: 0, color: 0, buses: 3, fare_cents: 200, articulated: true };
        assert_eq!(rejects(&mut town, articulated.clone()), [CommandError::Transit(crate::transit::TransitError::NotDeveloped)]);
        town.queue(Command::DevelopUpgrade { upgrade: Upgrade::ArticulatedBuses });
        assert!(town.tick().events.contains(&SimEvent::UpgradeDeveloped { upgrade: Upgrade::ArticulatedBuses, points: Upgrade::ArticulatedBuses.cost() }));
        assert!(rejects(&mut town, articulated).is_empty());
        let status = town.transit().unwrap().status(0).cloned().unwrap();
        let cycle = status.route.as_ref().unwrap().cycle_ms();
        assert_eq!(status.capacity, (3 * u64::from(crate::transit::ARTICULATED_SEATS) * 3_600_000 / cycle) as u32);
    }

    #[test]
    fn old_saves_ignore_buses() {
        let mut old = bus_town(TRANSIT_RULES - 1);
        let mut twin = bus_town(TRANSIT_RULES - 1);
        assert!(old.transit().is_none() && !old.has_overlay(Overlay::Transit));
        assert_eq!(rejects(&mut old, Command::BuildBusStop { at: tile_point(24, 11) }), [CommandError::Transit(crate::transit::TransitError::Unavailable)]);
        live(&mut old, 500);
        live(&mut twin, 501);
        assert_eq!(old.snapshot(), twin.snapshot());
        assert_eq!(old.traffic().riders(), 0);
        assert_eq!(old.budget_estimate().transit_upkeep_cents, 0);
    }

    #[test]
    fn buses_are_deterministic() {
        let run = || {
            let mut town = bus_town(RULES);
            open_line(&mut town);
            live(&mut town, 1_500);
            (town.snapshot(), town.traffic().riders(), town.traffic().line_riders(0), town.budget_estimate())
        };
        assert_eq!(run(), run());
    }

    /// Ville de bus avec un dépôt de taxis au sud (règles 16 et plus).
    fn taxi_town(rules: u32) -> World {
        let mut town = bus_town(rules);
        town.queue(Command::BuildService { kind: ServiceKind::TaxiDepot, at: tile_point(60, 40) });
        town.tick();
        if rules >= TAXI_RULES {
            assert!(town.services().iter().any(|s| s.kind == ServiceKind::TaxiDepot), "dépôt de taxis non posé");
        }
        town
    }

    #[test]
    fn taxis_take_commuters_from_their_stand_and_earn_fares() {
        use crate::transit::{STAND_COST_CENTS, STAND_UPKEEP_CENTS, TAXI_DEPOT_UPKEEP_CENTS, TAXI_UPKEEP_CENTS, TAXIS_PER_DEPOT};
        let mut cars = bus_town(RULES);
        let mut taxis = taxi_town(RULES);
        let funds = taxis.treasury().funds_cents;
        let errors = rejects(&mut taxis, Command::BuildTaxiStand { at: tile_point(24, 11) });
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(taxis.treasury().funds_cents, funds - STAND_COST_CENTS);
        let transit = taxis.transit().unwrap();
        assert_eq!(transit.stops()[0].kind, crate::transit::StopKind::Taxi);
        assert_eq!(transit.taxi_fleet(), TAXIS_PER_DEPOT);
        // Une station de taxis n'est pas un arrêt de bus.
        let stand = transit.stops()[0].id;
        assert!(rejects(&mut taxis, Command::BuildBusStop { at: tile_point(172, 11) }).is_empty());
        let stop = taxis.transit().unwrap().stops()[1].id;
        assert_eq!(rejects(&mut taxis, Command::CreateLine { stops: vec![stand, stop] }), [CommandError::Transit(crate::transit::TransitError::NotABusStop)]);
        assert!(rejects(&mut taxis, Command::RemoveBusStop { id: stop }).is_empty());
        live(&mut cars, 1_500);
        live(&mut taxis, 1_500);
        let (trips, refused) = taxis.traffic().taxi_trips();
        let (_, drive0, _) = rush(&cars);
        let (_, drive, _) = rush(&taxis);
        eprintln!("{trips} courses ({refused} refusées), {drive} voitures contre {drive0}");
        assert!(trips > 0 && refused == 0);
        assert_eq!(drive + u64::from(trips), drive0, "chaque course remplace une voiture");
        assert_eq!(cars.traffic().taxi_trips(), (0, 0));
        // Les taxis roulent : la charge des routes ne baisse pas.
        assert!(taxis.traffic().trips().iter().filter(|t| t.taxis > 0).all(|t| t.taxi.is_some()));
        // Courses et entretien au budget.
        let budget = taxis.budget_estimate();
        let days = taxis.config().days_per_month as i64;
        assert_eq!(budget.taxi_fares_cents, taxis.traffic().taxi_fares_cents() as i64 * 2 * days);
        assert!(budget.taxi_fares_cents > 0);
        let busy = i64::from(taxis.traffic().busy_taxis());
        assert!(busy > 0 && busy <= i64::from(TAXIS_PER_DEPOT));
        assert_eq!(
            budget.transit_upkeep_cents - cars.budget_estimate().transit_upkeep_cents,
            TAXI_DEPOT_UPKEEP_CENTS + busy * TAXI_UPKEEP_CENTS + STAND_UPKEEP_CENTS
        );
    }

    #[test]
    fn a_dearer_taxi_or_a_small_fleet_carries_fewer_people() {
        let run = |km_cents: u16, cap: Option<u32>| {
            let mut town = taxi_town(RULES);
            assert!(rejects(&mut town, Command::BuildTaxiStand { at: tile_point(24, 11) }).is_empty());
            assert!(rejects(&mut town, Command::SetTaxiFare { km_cents }).is_empty());
            town.transit.taxi_cap = cap;
            town.transit.mark_dirty();
            live(&mut town, 1_500);
            town.traffic().taxi_trips()
        };
        let (cheap, _) = run(50, None);
        let (dear, _) = run(600, None);
        let (small, refused) = run(150, Some(1));
        eprintln!("{cheap} courses à 0,50 $/km, {dear} à 6 $/km, {small} avec un taxi ({refused} refusées)");
        assert!(cheap > dear, "{cheap} ≤ {dear}");
        assert!(refused > 0 && small < cheap);
    }

    #[test]
    fn coaches_bring_visitors_who_help_trade() {
        let town = |departures: u8| {
            let mut town = bus_town(RULES);
            // Une route vers le bord est de la carte : la sortie.
            let edge = Point::new(Fixed::from_int(204 * 8) - Fixed::from_ratio(1, 2), Fixed::from_int(22 * 8 + 4));
            town.queue(Command::BuildRoad { from: tile_point(198, 22), to: edge, spec: crate::road::RoadSpec::TWO_WAY });
            town.queue(Command::BuildService { kind: ServiceKind::BusStation, at: tile_point(150, 40) });
            town.tick();
            let station = town.services().iter().find(|s| s.kind == ServiceKind::BusStation).expect("gare routière").id;
            assert!(rejects(&mut town, Command::SetCoaches { station, departures, fare_cents: crate::coach::DEFAULT_COACH_FARE_CENTS }).is_empty());
            live(&mut town, 300);
            (town, station)
        };
        let (open, station) = town(4);
        let (shut, _) = town(0);
        let status = open.transit().unwrap().coaches().status_of(station).cloned().unwrap();
        assert_eq!(status.state, crate::coach::CoachState::Running);
        assert_eq!(status.departures, 4);
        assert!(status.coaches >= 1 && status.one_way_ms > 0);
        let flow = open.coach_flows()[0];
        eprintln!("{} habitants partent, {} visiteurs arrivent par jour", flow.outbound, flow.visitors);
        assert!(flow.outbound > 0 && flow.visitors > 0);
        assert!(shut.coach_flows().is_empty());
        // Les visiteurs soutiennent le commerce ; les billets entrent au budget.
        assert!(open.demand().commercial >= shut.demand().commercial);
        let days = open.config().days_per_month as i64;
        let fare = i64::from(crate::coach::DEFAULT_COACH_FARE_CENTS);
        assert_eq!(open.budget_estimate().coach_fares_cents, i64::from(flow.outbound + flow.visitors) * days * fare);
        assert!(open.budget_estimate().transit_upkeep_cents > shut.budget_estimate().transit_upkeep_cents);
        // Les cars chargent la route de la gare à la sortie.
        assert!(status.route.iter().all(|(s, _)| open.traffic().load(*s) >= 2 * status.departures));
    }

    #[test]
    fn taxi_and_coach_commands_say_why_they_fail() {
        use crate::transit::TransitError;
        let mut town = taxi_town(RULES);
        let transit = |e| vec![CommandError::Transit(e)];
        assert_eq!(rejects(&mut town, Command::BuildTaxiStand { at: tile_point(100, 22) }), transit(TransitError::NoRoad));
        assert!(rejects(&mut town, Command::BuildTaxiStand { at: tile_point(24, 11) }).is_empty());
        // Même espacement que les arrêts de bus, toutes sortes confondues.
        assert_eq!(rejects(&mut town, Command::BuildBusStop { at: tile_point(26, 11) }), transit(TransitError::TooClose));
        let depot = town.services()[0].id;
        assert_eq!(rejects(&mut town, Command::SetCoaches { station: depot, departures: 2, fare_cents: 100 }), transit(TransitError::UnknownStation));
        // Une station de taxis se retire comme un arrêt.
        let stand = town.transit().unwrap().stops()[0].id;
        assert!(rejects(&mut town, Command::RemoveBusStop { id: stand }).is_empty());
        assert!(town.transit().unwrap().stops().is_empty());
        // Prix borné.
        assert!(rejects(&mut town, Command::SetTaxiFare { km_cents: 9_999 }).is_empty());
        assert_eq!(town.transit().unwrap().taxi_km_cents(), crate::transit::MAX_TAXI_KM_CENTS);
    }

    #[test]
    fn bus_games_ignore_taxis_and_coaches() {
        use crate::transit::TransitError;
        let mut old = taxi_town(TAXI_RULES - 1);
        let mut twin = taxi_town(TAXI_RULES - 1);
        for command in [
            Command::BuildTaxiStand { at: tile_point(24, 11) },
            Command::SetTaxiFare { km_cents: 200 },
            Command::SetCoaches { station: 0, departures: 2, fare_cents: 100 },
            Command::DevelopUpgrade { upgrade: crate::progression::Upgrade::TaxiDispatch },
        ] {
            assert_eq!(rejects(&mut old, command), [CommandError::Transit(TransitError::Unavailable)]);
        }
        live(&mut old, 1_000);
        live(&mut twin, 1_004);
        assert_eq!(old.snapshot(), twin.snapshot());
        assert_eq!(old.traffic().taxi_trips(), (0, 0));
        assert!(!old.transit().unwrap().taxis_on() && old.coach_flows().is_empty());
        let budget = old.budget_estimate();
        assert_eq!((budget.taxi_fares_cents, budget.coach_fares_cents), (0, 0));
        assert_eq!(budget.transit_upkeep_cents, crate::transit::DEPOT_UPKEEP_CENTS);
    }

    #[test]
    fn taxis_are_deterministic() {
        let run = || {
            let mut town = taxi_town(RULES);
            town.queue(Command::BuildTaxiStand { at: tile_point(24, 11) });
            live(&mut town, 1_500);
            (town.snapshot(), town.traffic().taxi_trips(), town.traffic().taxi_fares_cents(), town.budget_estimate())
        };
        assert_eq!(run(), run());
    }

    /// Ville des bus avec un dépôt de tram, et un point au milieu de chacune
    /// de ses quatre rues.
    /// Une rue est-ouest, deux gares au sud, une rue nord-sud entre elles,
    /// une autoroute à l'est.
    fn rail_town_roads(rules: u32) -> World {
        let mut config = SimConfig {
            road_construction: false,
            building_construction: false,
            power_required: false,
            water_required: false,
            police_required: false,
            fire_required: false,
            education_required: false,
            health_required: false,
            garbage_required: false,
            pollution: false,
            ..SimConfig::default()
        };
        config.budget.start_funds_cents = 500_000_000;
        let mut world = World::new(config, 7, Terrain::flat(160, 100));
        world.set_rules(rules);
        let street = crate::road::RoadSpec::TWO_WAY;
        world.queue(Command::BuildRoad { from: tile_point(1, 20), to: tile_point(140, 20), spec: street });
        world.queue(Command::BuildRoad { from: tile_point(80, 1), to: tile_point(80, 98), spec: street });
        world.queue(Command::BuildRoad { from: tile_point(150, 1), to: tile_point(150, 98), spec: crate::road::RoadSpec::HIGHWAY });
        world.tick();
        world
    }

    fn rail_town(rules: u32) -> World {
        let mut world = rail_town_roads(rules);
        for x in [40, 120] {
            world.queue(Command::BuildService { kind: ServiceKind::TrainStation, at: tile_point(x, 26) });
            world.tick();
        }
        assert_eq!(world.services().len(), 2, "gares non posées");
        world
    }

    /// Bouts libres d'une voie à quai (ouest, est).
    fn station_ends(world: &World, station: u32) -> (Point, Point) {
        let rails = world.rails().unwrap();
        let seg = rails.segment(rails.station_track(station).unwrap()).unwrap();
        let (a, b) = (rails.node(seg.a).unwrap().pos, rails.node(seg.b).unwrap().pos);
        if a.x < b.x { (a, b) } else { (b, a) }
    }

    fn mid(a: Point, b: Point) -> Point {
        Point::new((a.x + b.x).mul(Fixed::HALF), (a.y + b.y).mul(Fixed::HALF))
    }

    #[test]
    fn stations_lay_their_tracks_and_city_trains_run_between_them() {
        use crate::rail::{RailError, TRAIN_SEATS, TRAINS_PER_STATION};
        use crate::transit::{LineState, StopKind};
        let mut town = rail_town(RULES);
        let ids: Vec<u32> = town.services().iter().map(|s| s.id).collect();
        let rails = town.rails().unwrap();
        assert_eq!(rails.segments().count(), 2, "une voie à quai par gare");
        let stops: Vec<u32> = town.transit().unwrap().stops().iter().filter(|s| s.kind == StopKind::Train).map(|s| s.id).collect();
        assert_eq!(stops.len(), 2);
        let ((_, east0), (west1, east1)) = (station_ends(&town, ids[0]), station_ends(&town, ids[1]));
        // Les deux voies à quai sont alignées : on les relie.
        let funds = town.treasury().funds_cents;
        let plan = town.plan_rail(east0, mid(east0, west1), west1, false).expect("pose");
        assert_eq!(plan.crossings, 1, "la rue nord-sud : un passage à niveau");
        assert!(rejects(&mut town, Command::BuildRail { from: east0, via: mid(east0, west1), to: west1, elevated: false }).is_empty());
        assert_eq!(town.treasury().funds_cents, funds - plan.cost_cents);
        assert_eq!(town.level_crossings().len(), 1);
        // Pas d'autoroute à niveau : un viaduc vers le bord est.
        let edge = Point::new(Fixed::from_int(160 * 8 - 10), east1.y);
        let ground = Command::BuildRail { from: east1, via: mid(east1, edge), to: edge, elevated: false };
        assert_eq!(rejects(&mut town, ground), [CommandError::Rail(RailError::Highway)]);
        assert!(rejects(&mut town, Command::BuildRail { from: east1, via: mid(east1, edge), to: edge, elevated: true }).is_empty());
        let size = town.map_m();
        assert_eq!(town.rails().unwrap().exits(size).len(), 1, "le bout ramené sur le bord");
        // Ligne de ville entre les deux gares.
        assert!(rejects(&mut town, Command::CreateLine { stops: stops.clone() }).is_empty());
        town.tick();
        let transit = town.transit().unwrap();
        let line = &transit.lines()[0];
        assert!(line.train && !line.tram);
        let status = transit.status(0).unwrap();
        assert_eq!(status.state, LineState::Running, "{status:?}");
        let route = status.route.as_ref().unwrap();
        assert!(route.route.is_empty() && route.rail.len() >= 4, "{:?}", route.rail);
        assert_eq!(transit.running_trains(), (2, 2 * TRAINS_PER_STATION));
        assert_eq!(status.capacity as u64, 2 * u64::from(TRAIN_SEATS) * 3_600_000 / route.cycle_ms());
        assert_eq!(transit.running_buses(), 0, "les trains ne sont pas des bus");
        // Trains de l'extérieur : la gare est par le viaduc, l'ouest aussi
        // par la voie.
        let intercity = town.intercity().unwrap();
        assert!(ids.iter().all(|id| intercity.status_of(*id).is_some_and(|s| s.state == crate::rail::IntercityState::Running)));
        // La voie à quai ne se retire qu'avec la gare ; le lien, oui.
        assert_eq!(rejects(&mut town, Command::RemoveRail { at: mid(west1, east1) }), [CommandError::Rail(RailError::StationTrack)]);
        assert!(rejects(&mut town, Command::RemoveRail { at: Point::new(Fixed::from_int(500), east0.y) }).is_empty());
        town.tick();
        assert!(matches!(town.transit().unwrap().status(0).unwrap().state, LineState::Unreachable(_)));
        // Gare démolie : sa voie et son quai partent, la ligne aussi.
        town.queue(Command::RemoveService { id: ids[0] });
        town.tick();
        assert!(town.rails().unwrap().station_track(ids[0]).is_none());
        assert_eq!(town.transit().unwrap().stops().len(), 1);
        assert!(town.transit().unwrap().lines().is_empty());
    }

    #[test]
    fn parcels_keep_off_the_tracks_and_rails_clear_what_they_cross() {
        let mut town = rail_town(RULES);
        town.queue(Command::ZoneRect { rect: Rect::new(2, 10, 70, 19), zone: ZoneType::Residential });
        live(&mut town, 3_000);
        let before = town.buildings().iter().count();
        assert!(before >= 4, "{before}");
        // Une voie le long de la rue, sur les maisons.
        let (from, to) = (tile_point(1, 18), tile_point(68, 18));
        let mut grown = town.clone();
        grown.queue(Command::BuildRail { from, via: mid(from, to), to, elevated: false });
        let report = grown.tick();
        let demolished = report
            .events
            .iter()
            .find_map(|e| match e {
                SimEvent::RailBuilt { demolished, .. } => Some(*demolished),
                _ => None,
            })
            .expect("voie posée");
        assert!(demolished > 0);
        assert_eq!(grown.buildings().iter().count(), before - demolished as usize);
        live(&mut grown, 600);
        let reach = Fixed::from_int(crate::rail::TRACK_REACH_M);
        for lot in grown.lots().iter() {
            assert!(crate::lots::distance_to_chord(lot.center, from, to) > reach, "parcelle sur la voie : {lot:?}");
        }
    }

    #[test]
    fn old_rules_ignore_rails_and_replay_the_same() {
        let mut old = rail_town(RAIL_RULES - 1);
        assert!(old.rails().is_none() && old.transit().unwrap().stops().is_empty());
        let (a, b) = (tile_point(3, 60), tile_point(60, 60));
        let errors = rejects(&mut old, Command::BuildRail { from: a, via: mid(a, b), to: b, elevated: false });
        assert_eq!(errors, [CommandError::Rail(crate::rail::RailError::Unavailable)]);
        assert_eq!(
            rejects(&mut old, Command::SetTrains { station: 0, departures: 2, fare_cents: 100 }),
            [CommandError::Rail(crate::rail::RailError::Unavailable)]
        );
        assert!(
            !crate::progression::unlocks_under(ServiceKind::TrainStation.milestone(), RAIL_RULES - 1).features.contains(&crate::progression::Feature::Railways)
        );
        let mut twin = rail_town(RAIL_RULES - 1);
        live(&mut old, 200);
        live(&mut twin, 202);
        assert_eq!(old.treasury(), twin.treasury());
    }

    /// Rue est-ouest (rangée 20), rue nord-sud (colonne 80), trois stations
    /// de métro au sud de la rue est-ouest.
    fn metro_town(rules: u32) -> World {
        let mut world = rail_town_roads(rules);
        for x in [30, 60, 110] {
            world.queue(Command::BuildService { kind: ServiceKind::SubwayStation, at: tile_point(x, 23) });
            world.tick();
        }
        assert_eq!(world.services().len(), 3, "stations non posées");
        world
    }

    /// Bouts libres d'un quai de métro (ouest, est).
    fn platform_ends(world: &World, station: u32) -> (Point, Point) {
        let metro = world.metro().unwrap();
        let seg = metro.segment(metro.station_track(station).unwrap()).unwrap();
        let (a, b) = (metro.node(seg.a).unwrap().pos, metro.node(seg.b).unwrap().pos);
        if a.x < b.x { (a, b) } else { (b, a) }
    }

    #[test]
    fn subway_stations_lay_platforms_and_metro_lines_run_in_tunnels() {
        use crate::rail::{RailError, TrackLevel};
        use crate::transit::{LineState, StopKind};
        let mut town = metro_town(RULES);
        let ids: Vec<u32> = town.services().iter().map(|s| s.id).collect();
        let metro = town.metro().unwrap();
        assert_eq!(metro.segments().count(), 3, "un quai par station");
        assert!(metro.segments().all(|(_, s)| s.underground && s.station.is_some()));
        assert!(town.rails().unwrap().is_empty(), "le métro a son propre réseau");
        let stops: Vec<u32> = town.transit().unwrap().stops().iter().filter(|s| s.kind == StopKind::Metro).map(|s| s.id).collect();
        assert_eq!(stops.len(), 3);
        let ends: Vec<(Point, Point)> = ids.iter().map(|id| platform_ends(&town, *id)).collect();
        // Tunnel de la première à la deuxième station : sous les rues, sans
        // rien démolir ni gêner.
        let funds = town.treasury().funds_cents;
        let (from, to) = (ends[0].1, ends[1].0);
        let plan = town.plan_metro(from, mid(from, to), to, TrackLevel::Underground).expect("tunnel");
        assert_eq!(plan.level, TrackLevel::Underground);
        assert_eq!(plan.cost_cents, i64::from(plan.length_m.ceil_to_int()) * crate::metro::TUNNEL_CENTS_PER_M);
        assert!(rejects(&mut town, Command::BuildMetro { from, via: mid(from, to), to, level: TrackLevel::Underground }).is_empty());
        assert_eq!(town.treasury().funds_cents, funds - plan.cost_cents);
        // Au sol, la rue nord-sud barre le passage ; en tunnel, non.
        let (from, to) = (ends[1].1, ends[2].0);
        let ground = Command::BuildMetro { from, via: mid(from, to), to, level: TrackLevel::Ground };
        assert_eq!(rejects(&mut town, ground), [CommandError::Metro(RailError::Road)]);
        assert!(rejects(&mut town, Command::BuildMetro { from, via: mid(from, to), to, level: TrackLevel::Underground }).is_empty());
        // Rampe : depuis le bout est, la voie remonte au sol puis en viaduc.
        let east = ends[2].1;
        let out = Point::new(east.x + Fixed::from_int(120), east.y);
        assert!(rejects(&mut town, Command::BuildMetro { from: east, via: mid(east, out), to: out, level: TrackLevel::Ground }).is_empty());
        let far = Point::new(out.x + Fixed::from_int(80), out.y);
        assert!(rejects(&mut town, Command::BuildMetro { from: out, via: mid(out, far), to: far, level: TrackLevel::Elevated }).is_empty());
        let metro = town.metro().unwrap();
        let levels_at = |n: u32| metro.neighbors(n).iter().filter_map(|(s, _)| metro.segment(*s)).map(|s| s.level()).collect::<Vec<_>>();
        let ramp = metro.nearest_node(east, Fixed::ONE, |_| true).expect("nœud de la rampe");
        assert!(levels_at(ramp).contains(&TrackLevel::Underground) && levels_at(ramp).contains(&TrackLevel::Ground));
        assert!(metro.tunnel_m() > Fixed::from_int(300));
        // Une ligne par les trois stations.
        assert!(rejects(&mut town, Command::CreateLine { stops: stops.clone() }).is_empty());
        town.tick();
        let transit = town.transit().unwrap();
        let line = &transit.lines()[0];
        assert!(line.metro && !line.train && !line.bus());
        let status = transit.status(0).unwrap();
        assert_eq!(status.state, LineState::Running, "{status:?}");
        assert_eq!(transit.running_metros(), (2, 3 * crate::metro::TRAINS_PER_STATION));
        assert_eq!(transit.running_trains(), (0, 0));
        assert_eq!(status.capacity as u64, 2 * u64::from(crate::metro::SEATS) * 3_600_000 / status.route.as_ref().unwrap().cycle_ms());
        // Le quai ne se retire qu'avec la station ; un tunnel, oui.
        let (w1, e1) = ends[1];
        assert_eq!(rejects(&mut town, Command::RemoveMetro { at: mid(w1, e1) }), [CommandError::Metro(RailError::StationTrack)]);
        assert!(rejects(&mut town, Command::RemoveMetro { at: mid(ends[0].1, ends[1].0) }).is_empty());
        town.tick();
        assert!(matches!(town.transit().unwrap().status(0).unwrap().state, LineState::Unreachable(_)));
        town.queue(Command::RemoveService { id: ids[2] });
        town.tick();
        assert!(town.metro().unwrap().station_track(ids[2]).is_none());
        assert_eq!(town.transit().unwrap().stops().len(), 2);
    }

    #[test]
    fn tunnels_leave_the_surface_alone() {
        use crate::rail::TrackLevel;
        let mut town = metro_town(RULES);
        town.queue(Command::ZoneRect { rect: Rect::new(2, 2, 70, 19), zone: ZoneType::Residential });
        live(&mut town, 1_500);
        let built = town.buildings().live_count();
        assert!(built >= 3, "{built} bâtiments");
        // Un tunnel sous les maisons de la rue : rien n'est démoli, rien ne
        // change de zone.
        let (a, b) = (tile_point(2, 18), tile_point(69, 18));
        let zoned = (0..town.zoning().grid().len()).filter(|i| town.zoning().grid().get(TileId::new(*i as u32)) == Some(&ZoneType::Residential)).count();
        assert!(rejects(&mut town, Command::BuildMetro { from: a, via: mid(a, b), to: b, level: TrackLevel::Underground }).is_empty());
        assert!(town.buildings().live_count() >= built);
        let after = (0..town.zoning().grid().len()).filter(|i| town.zoning().grid().get(TileId::new(*i as u32)) == Some(&ZoneType::Residential)).count();
        assert_eq!(after, zoned);
        // Le même tracé en viaduc dégage ce qu'il survole.
        let (c, d) = (tile_point(2, 8), tile_point(69, 8));
        town.queue(Command::BuildMetro { from: c, via: mid(c, d), to: d, level: TrackLevel::Elevated });
        let report = town.tick();
        assert!(report.events.iter().any(|e| matches!(e, SimEvent::MetroBuilt { level: TrackLevel::Elevated, .. })));
    }

    #[test]
    fn old_rules_ignore_the_metro_and_replay_the_same() {
        use crate::rail::{RailError, TrackLevel};
        let mut old = metro_town(METRO_RULES - 1);
        assert!(old.metro().is_none());
        assert!(old.transit().unwrap().stops().is_empty(), "pas de quai sous les règles 18");
        let (a, b) = (tile_point(3, 60), tile_point(60, 60));
        let errors = rejects(&mut old, Command::BuildMetro { from: a, via: mid(a, b), to: b, level: TrackLevel::Underground });
        assert_eq!(errors, [CommandError::Metro(RailError::Unavailable)]);
        assert_eq!(CommandError::Metro(RailError::Unavailable).message_key(), "error-metro-unavailable");
        // Les trains ne posent pas de tunnel.
        assert_eq!(old.plan_rail(a, mid(a, b), b, false).map(|p| p.level), Ok(TrackLevel::Ground));
        assert!(
            !crate::progression::unlocks_under(ServiceKind::SubwayStation.milestone(), METRO_RULES - 1).features.contains(&crate::progression::Feature::Metro)
        );
        let mut twin = metro_town(METRO_RULES - 1);
        live(&mut old, 200);
        live(&mut twin, 202);
        assert_eq!(old.treasury(), twin.treasury());
    }

    #[test]
    fn intercity_trains_bring_fares_and_visitors() {
        let mut town = rail_town(RULES);
        let ids: Vec<u32> = town.services().iter().map(|s| s.id).collect();
        let (west0, _) = station_ends(&town, ids[0]);
        let edge = Point::new(Fixed::from_int(4), west0.y);
        assert!(rejects(&mut town, Command::BuildRail { from: west0, via: mid(west0, edge), to: edge, elevated: false }).is_empty());
        town.queue(Command::ZoneRect { rect: Rect::new(2, 2, 70, 19), zone: ZoneType::Residential });
        live(&mut town, 2_000);
        let flows = town.train_flows();
        assert_eq!(flows.len(), 1, "seule la gare ouest a une sortie : {flows:?}");
        assert_eq!(flows[0].station, ids[0]);
        let status = town.intercity().unwrap().status_of(ids[1]).unwrap().state;
        assert_eq!(status, crate::rail::IntercityState::NoExit);
        let (fares, upkeep) = town.rail_month_cents();
        assert!(upkeep > 0);
        assert_eq!(fares > 0, flows[0].outbound + flows[0].visitors > 0);
        assert!(rejects(&mut town, Command::SetTrains { station: ids[0], departures: 0, fare_cents: 100 }).is_empty());
        town.tick();
        assert!(town.train_flows().is_empty());
        let unknown = rejects(&mut town, Command::SetTrains { station: 99, departures: 2, fare_cents: 100 });
        assert_eq!(unknown, [CommandError::Transit(crate::transit::TransitError::UnknownStation)]);
    }

    fn tram_town(rules: u32) -> (World, Vec<Point>) {
        let mut town = bus_town(rules);
        town.queue(Command::BuildService { kind: ServiceKind::TramDepot, at: tile_point(140, 40) });
        town.tick();
        if rules >= TRAM_RULES {
            assert!(town.services().iter().any(|s| s.kind == ServiceKind::TramDepot), "dépôt de tram non posé");
        }
        assert_eq!(town.roads().segments().count(), 4);
        (town, vec![tile_point(100, 10), tile_point(198, 22), tile_point(100, 34), tile_point(1, 22)])
    }

    #[test]
    fn trams_run_on_their_tracks_and_carry_more_than_buses() {
        use crate::transit::{
            LineState, StopKind, TRACK_CENTS_PER_M, TRACK_UPKEEP_CENTS_PER_KM, TRAM_DEPOT_UPKEEP_CENTS, TRAM_SEATS, TRAM_STOP_COST_CENTS,
            TRAM_STOP_UPKEEP_CENTS, TRAM_UPKEEP_CENTS, TRAMS_PER_DEPOT, TransitError,
        };
        let (mut cars, _) = tram_town(RULES);
        let (mut town, streets) = tram_town(RULES);
        assert_eq!(streets.len(), 4);
        // Pas de rails, pas d'arrêt de tram.
        assert_eq!(rejects(&mut town, Command::BuildTramStop { at: tile_point(24, 11) }), [CommandError::Transit(TransitError::NoTracks)]);
        let funds = town.treasury().funds_cents;
        let mut cost = 0;
        for at in &streets {
            let segment = town.tram_segment_at(*at).unwrap();
            let price = i64::from(town.roads().segment(segment).unwrap().length_m.ceil_to_int()) * TRACK_CENTS_PER_M;
            assert_eq!(town.plan_tram_tracks(*at), Ok((segment, price)));
            cost += price;
            assert!(rejects(&mut town, Command::LayTramTracks { at: *at, on: true }).is_empty());
        }
        assert_eq!(town.treasury().funds_cents, funds - cost, "les rails se paient au mètre");
        for x in [24, 172] {
            let errors = rejects(&mut town, Command::BuildTramStop { at: tile_point(x, 11) });
            assert!(errors.is_empty(), "{errors:?}");
        }
        assert_eq!(town.treasury().funds_cents, funds - cost - 2 * TRAM_STOP_COST_CENTS);
        let ids: Vec<u32> = town.transit().unwrap().stops().iter().map(|s| s.id).collect();
        assert!(town.transit().unwrap().stops().iter().all(|s| s.kind == StopKind::Tram));
        assert!(rejects(&mut town, Command::CreateLine { stops: vec![ids[0], ids[1], ids[0]] }).is_empty());
        let transit = town.transit().unwrap();
        let (line, status) = (&transit.lines()[0], transit.status(0).unwrap());
        assert!(line.tram);
        assert_eq!((status.state, status.running), (LineState::Running, 3));
        assert_eq!(transit.running_trams(), (3, TRAMS_PER_DEPOT));
        let cycle = status.route.as_ref().unwrap().cycle_ms();
        assert_eq!(u64::from(status.capacity), 3 * u64::from(TRAM_SEATS) * 3_600_000 / cycle);
        // Des actifs prennent le tram.
        live(&mut town, 1_500);
        live(&mut cars, 1_500);
        let (_, drive, ride) = rush(&town);
        let (_, drive0, ride0) = rush(&cars);
        eprintln!("tram : {ride} voyageurs, {drive} voitures contre {drive0}");
        assert!(ride0 == 0 && ride > 0 && drive < drive0);
        // Entretien : dépôt de bus (sans ligne), dépôt de tram, rames, arrêts, rails.
        let budget = town.budget_estimate();
        let track_m = i64::from(town.roads().tram_track_m().floor_to_int());
        let trams = TRAM_DEPOT_UPKEEP_CENTS + 3 * TRAM_UPKEEP_CENTS + 2 * TRAM_STOP_UPKEEP_CENTS + track_m * TRACK_UPKEEP_CENTS_PER_KM / 1_000;
        assert_eq!(budget.transit_upkeep_cents, crate::transit::DEPOT_UPKEEP_CENTS + trams);
        assert_eq!(cars.budget_estimate().transit_upkeep_cents, crate::transit::DEPOT_UPKEEP_CENTS + TRAM_DEPOT_UPKEEP_CENTS);
        assert!(budget.transit_fares_cents > 0);
        // Sans rails sur une rue du tour, la ligne ne passe plus.
        assert!(rejects(&mut town, Command::LayTramTracks { at: streets[1], on: false }).is_empty());
        town.tick();
        assert!(matches!(town.transit().unwrap().status(0).unwrap().state, LineState::Unreachable(_)));
    }

    #[test]
    fn tram_commands_say_why_they_fail() {
        use crate::transit::TransitError;
        let (mut town, streets) = tram_town(RULES);
        let transit = |e| [CommandError::Transit(e)];
        assert_eq!(rejects(&mut town, Command::LayTramTracks { at: tile_point(100, 22), on: true }), transit(TransitError::NoRoad));
        assert_eq!(rejects(&mut town, Command::LayTramTracks { at: streets[0], on: false }), transit(TransitError::NoTracks));
        assert!(rejects(&mut town, Command::LayTramTracks { at: streets[0], on: true }).is_empty());
        // Poser deux fois ne coûte rien de plus.
        let funds = town.treasury().funds_cents;
        assert!(rejects(&mut town, Command::LayTramTracks { at: streets[0], on: true }).is_empty());
        assert_eq!(town.treasury().funds_cents, funds);
        assert!(rejects(&mut town, Command::BuildTramStop { at: tile_point(24, 11) }).is_empty());
        assert!(rejects(&mut town, Command::BuildBusStop { at: tile_point(172, 11) }).is_empty());
        let ids: Vec<u32> = town.transit().unwrap().stops().iter().map(|s| s.id).collect();
        assert_eq!(rejects(&mut town, Command::CreateLine { stops: ids }), transit(TransitError::MixedStops));
        // Sans dépôt de tram, pas de rame.
        let (mut bare, streets) = tram_town(RULES);
        let depot = bare.services().iter().find(|s| s.kind == ServiceKind::TramDepot).unwrap().id;
        bare.queue(Command::RemoveService { id: depot });
        for at in streets {
            bare.queue(Command::LayTramTracks { at, on: true });
        }
        bare.tick();
        for x in [24, 172] {
            assert!(rejects(&mut bare, Command::BuildTramStop { at: tile_point(x, 11) }).is_empty());
        }
        let ids: Vec<u32> = bare.transit().unwrap().stops().iter().map(|s| s.id).collect();
        assert!(rejects(&mut bare, Command::CreateLine { stops: ids }).is_empty());
        assert_eq!(bare.transit().unwrap().status(0).unwrap().state, crate::transit::LineState::NoBuses);
        // Le tram vient avec le palier du dépôt de tram.
        let town = progressing_town();
        let stop = Command::BuildTramStop { at: tile_point(4, 4) };
        assert_eq!(town.locked(&stop), Some(crate::progression::Feature::TramLines.milestone()));
        assert_eq!(crate::progression::Feature::TramLines.milestone(), ServiceKind::TramDepot.milestone());
    }

    #[test]
    fn taxi_games_ignore_trams() {
        use crate::transit::TransitError;
        let (mut old, streets) = tram_town(TRAM_RULES - 1);
        let (mut twin, _) = tram_town(TRAM_RULES - 1);
        for command in [Command::LayTramTracks { at: streets[0], on: true }, Command::BuildTramStop { at: tile_point(24, 11) }] {
            assert_eq!(rejects(&mut old, command), [CommandError::Transit(TransitError::Unavailable)]);
        }
        live(&mut old, 1_000);
        live(&mut twin, 1_002);
        assert_eq!(old.snapshot(), twin.snapshot());
        assert!(old.roads().segments().all(|(_, s)| !s.tram));
        assert_eq!(old.transit().unwrap().running_trams(), (0, 0));
        assert_eq!(old.budget_estimate().transit_upkeep_cents, crate::transit::DEPOT_UPKEEP_CENTS);
        assert!(
            !crate::progression::unlocks_under(ServiceKind::TramDepot.milestone(), TRAM_RULES - 1).features.contains(&crate::progression::Feature::TramLines)
        );
    }

    #[test]
    fn trams_are_deterministic() {
        let run = || {
            let (mut town, streets) = tram_town(RULES);
            for at in streets {
                town.queue(Command::LayTramTracks { at, on: true });
            }
            town.tick();
            for x in [24, 172] {
                town.queue(Command::BuildTramStop { at: tile_point(x, 11) });
            }
            town.tick();
            town.queue(Command::CreateLine { stops: vec![0, 1] });
            live(&mut town, 1_500);
            (town.snapshot(), rush(&town), town.budget_estimate())
        };
        assert_eq!(run(), run());
    }

    fn smog_town(rules: u32, kinds: &[(ServiceKind, i32)]) -> World {
        let mut config =
            SimConfig { road_construction: false, building_construction: false, power_required: false, water_required: false, ..SimConfig::default() };
        config.budget.start_funds_cents = 100_000_000;
        // La police a ses propres tests (`health_town` la rallume) ; le feu
        // aussi (il détruirait des bâtiments au hasard des tirages).
        config.police_required = false;
        config.fire_required = false;
        // L'éducation aussi : sans école, tout logement à enfants serait
        // signalé.
        config.education_required = false;
        let mut world = World::new(config, 9, Terrain::flat(64, 48));
        world.set_rules(rules);
        world.queue(Command::BuildRoad { from: tile_point(1, 20), to: tile_point(62, 20), spec: crate::road::RoadSpec::TWO_WAY });
        world.queue(Command::ZoneRect { rect: Rect::new(4, 21, 34, 24), zone: ZoneType::Residential });
        world.tick();
        for (kind, x) in kinds {
            world.queue(Command::BuildService { kind: *kind, at: tile_point(*x, 16) });
            world.tick();
        }
        assert_eq!(world.services().len(), kinds.len(), "services non posés");
        world
    }

    fn tile_of(world: &World, p: Point) -> (u32, u32) {
        let size = world.config().tile_size_m;
        (p.x.floor_to_int().div_euclid(size) as u32, p.y.floor_to_int().div_euclid(size) as u32)
    }

    #[test]
    fn smoke_drifts_over_homes_and_makes_them_unhappier_and_cheaper() {
        let mut clean = smog_town(RULES, &[]);
        let mut smoky = smog_town(RULES, &[(ServiceKind::SmallCoalPlant, 20)]);
        live(&mut clean, 4_000);
        live(&mut smoky, 4_000);
        assert!(clean.census().population > 0 && smoky.census().population > 0);
        let p = smoky.pollution().unwrap();
        let (x, y) = tile_of(&smoky, smoky.services()[0].plot.center);
        assert!(p.air_at(x, y) > Fixed::ZERO || p.air_at(x + 16, y) > Fixed::ZERO, "pas de fumée");
        assert!(smoky.census().pollution_exposure > clean.census().pollution_exposure);
        // Même ville sans son exposition : plus heureuse.
        let breathing = Census { pollution_exposure: Fixed::ZERO, ..*smoky.census() };
        assert!(smoky.census().happiness_target() < breathing.happiness_target());
        assert!(smoky.land_value.average() < clean.land_value.average());
        assert!(smoky.has_overlay(Overlay::Pollution) && smoky.overlay_cell(Overlay::Noise, TileId::new(20 * 64 + 10)).is_some());
    }

    #[test]
    fn a_landfill_soils_the_ground_month_after_month_and_it_slowly_heals() {
        let mut w = smog_town(RULES, &[(ServiceKind::Landfill, 45)]);
        let (x, y) = tile_of(&w, w.services()[0].plot.center);
        let month = w.config().ticks_per_day * w.config().days_per_month;
        let mut seen = Vec::new();
        for _ in 0..3 {
            live(&mut w, month as u32);
            seen.push(w.pollution().unwrap().ground_permille(x, y));
        }
        assert!(seen[0] < seen[1] && seen[1] < seen[2], "{seen:?}");
        let id = w.services()[0].id;
        w.queue(Command::RemoveService { id });
        live(&mut w, month as u32 + 200);
        let healed = w.pollution().unwrap().ground_permille(x, y);
        // Le bilan passe toutes les 100 ticks : un ou deux changements de
        // mois vus depuis le retrait, à 10 ‰ chacun.
        let recovery = crate::pollution::GROUND_RECOVERY_PER_MONTH;
        assert!(healed < seen[2] && (seen[2] - healed) % recovery == 0 && seen[2] - healed <= 2 * recovery, "{seen:?} -> {healed}");
    }

    #[test]
    fn a_pump_next_to_a_landfill_ends_up_with_foul_water() {
        let mut w = smog_town(RULES, &[(ServiceKind::Landfill, 45), (ServiceKind::GroundwaterPump, 53)]);
        w.config.water_required = true;
        let month = (w.config().ticks_per_day * w.config().days_per_month) as u32;
        live(&mut w, 200);
        assert!(!w.water().unwrap().intake_polluted(1), "propre au début");
        live(&mut w, 6 * month);
        assert!(w.water().unwrap().intake_polluted(1), "sol {}", {
            let (x, y) = tile_of(&w, w.services()[1].plot.center);
            w.pollution().unwrap().ground_permille(x, y)
        });
    }

    #[test]
    fn old_saves_breathe_clean_air() {
        let mut old = smog_town(POLLUTION_RULES - 1, &[(ServiceKind::SmallCoalPlant, 20)]);
        live(&mut old, 2_000);
        assert!(old.pollution().is_none());
        assert!(!old.has_overlay(Overlay::Pollution) && old.overlay_cell(Overlay::Pollution, TileId::new(0)).is_none());
        assert_eq!(old.census().pollution_exposure, Fixed::ZERO);
    }

    #[test]
    fn pollution_is_deterministic() {
        let run = || {
            let mut w = smog_town(RULES, &[(ServiceKind::SmallCoalPlant, 20), (ServiceKind::Landfill, 45)]);
            live(&mut w, 40_000);
            (w.pollution().unwrap().clone(), w.snapshot())
        };
        assert_eq!(run(), run());
    }

    /// Un fleuve droit du nord au sud (tuiles x 60 à 67, 4 m de fond), une
    /// rue sur chaque rive (x 50 et x 78).
    fn harbour_town(rules: u32) -> World {
        let (w, h) = (160u32, 100u32);
        let heights = (0..w * h).map(|i| if (60..=67).contains(&(i % w)) { -400 } else { 300 }).collect();
        let mut config = SimConfig {
            road_construction: false,
            building_construction: false,
            power_required: false,
            water_required: false,
            police_required: false,
            fire_required: false,
            education_required: false,
            health_required: false,
            garbage_required: false,
            pollution: false,
            ..SimConfig::default()
        };
        config.budget.start_funds_cents = 500_000_000;
        let mut world = World::new(config, 7, Terrain::from_heights(w, h, heights).unwrap());
        world.set_rules(rules);
        let street = crate::road::RoadSpec::TWO_WAY;
        world.queue(Command::BuildRoad { from: tile_point(50, 1), to: tile_point(50, 98), spec: street });
        world.queue(Command::BuildRoad { from: tile_point(78, 1), to: tile_point(78, 98), spec: street });
        world.tick();
        world
    }

    #[test]
    fn ports_and_piers_run_ferry_lines_on_the_river() {
        use crate::transit::{LineState, StopKind, TransitError};
        let mut town = harbour_town(RULES);
        let water = town.water_map();
        assert!(water.deep_at(tile_point(62, 50)) && !water.deep_at(tile_point(58, 50)));
        // Le port, sur la rive ouest, le dos au fleuve.
        assert!(rejects(&mut town, Command::BuildService { kind: ServiceKind::FerryPort, at: tile_point(55, 30) }).is_empty());
        let port = *town.ports().first().expect("quai du port");
        assert!(town.water_map().deep_at(port.dock) && !town.water_map().deep_at(port.shore));
        // Loin de l'eau : refusé.
        let far = town.plan_service(ServiceKind::FerryPort, tile_point(46, 70));
        assert_eq!(far.map(|_| ()).map_err(|e| e.0), Err(ServiceError::NoDock));
        // Deux embarcadères, un sur chaque rive ; trop près d'un autre quai :
        // refusé ; loin de l'eau : refusé.
        let funds = town.treasury().funds_cents;
        assert!(rejects(&mut town, Command::BuildFerryPier { at: tile_point(58, 60) }).is_empty());
        assert_eq!(town.treasury().funds_cents, funds - crate::ferry::PIER_COST_CENTS);
        assert!(rejects(&mut town, Command::BuildFerryPier { at: tile_point(70, 85) }).is_empty());
        assert_eq!(rejects(&mut town, Command::BuildFerryPier { at: tile_point(58, 64) }), [CommandError::Transit(TransitError::TooClose)]);
        assert_eq!(rejects(&mut town, Command::BuildFerryPier { at: tile_point(30, 60) }), [CommandError::Transit(TransitError::NoWater)]);
        let quays: Vec<u32> = town.transit().unwrap().stops().iter().filter(|s| s.kind == StopKind::Ferry).map(|s| s.id).collect();
        assert_eq!(quays.len(), 3);
        // Le quai d'un port ne se retire pas seul.
        assert_eq!(rejects(&mut town, Command::RemoveBusStop { id: port.stop }), [CommandError::Transit(TransitError::PortQuay)]);
        // Une ligne de ferry : du port aux deux embarcadères et retour.
        assert!(rejects(&mut town, Command::CreateLine { stops: quays.clone() }).is_empty());
        town.tick();
        let transit = town.transit().unwrap();
        let (line, status) = (&transit.lines()[0], transit.status(0).unwrap());
        assert!(line.ferry && !line.bus());
        assert_eq!(status.state, LineState::Running);
        assert_eq!((status.running, transit.running_ferries()), (2, (2, crate::ferry::FERRIES_PER_PORT)));
        let route = status.route.as_ref().unwrap();
        assert!(route.water.iter().all(|p| town.water_map().deep_at(*p)));
        assert_eq!(route.water.first(), route.water.last());
        assert_eq!(route.stops.len(), 4);
        // Trois arrêts d'une minute et quelque 600 m à 25 km/h.
        assert!(route.cycle_ms() > 3 * crate::ferry::DWELL_MS + crate::ferry::sail_ms(Fixed::from_int(500), crate::ferry::KPH), "{}", route.cycle_ms());
        assert_eq!(status.capacity as u64, 2 * u64::from(crate::ferry::SEATS) * 3_600_000 / route.cycle_ms());
        // Les navires du port descendent le fleuve jusqu'au bord de la carte.
        let seaway = town.seaways().unwrap().status_of(port.service).unwrap().clone();
        assert_eq!(seaway.state, crate::ferry::SeawayState::Running);
        let end = *seaway.route.last().unwrap();
        assert!(end.y < Fixed::from_int(8) || end.y > Fixed::from_int(99 * 8));
        assert!(rejects(&mut town, Command::SetShips { port: port.service, departures: 0, fare_cents: 1_000 }).is_empty());
        town.tick();
        assert_eq!(town.seaways().unwrap().status_of(port.service).unwrap().state, crate::ferry::SeawayState::Off);
        assert_eq!(rejects(&mut town, Command::SetShips { port: 99, departures: 1, fare_cents: 0 }), [CommandError::Transit(TransitError::UnknownStation)]);
        // Entretien : le port, un embarcadère de plus que le quai du port,
        // deux ferries.
        let estimate = town.budget_estimate();
        assert!(estimate.transit_upkeep_cents >= crate::ferry::PORT_UPKEEP_CENTS + 2 * crate::ferry::PIER_UPKEEP_CENTS + 2 * crate::ferry::UPKEEP_CENTS);
        // Le port démoli emporte son quai ; la ligne garde ses deux
        // embarcadères mais n'a plus de ferries.
        town.queue(Command::RemoveService { id: port.service });
        town.tick();
        assert!(town.ports().is_empty());
        let transit = town.transit().unwrap();
        assert_eq!(transit.lines()[0].stops.len(), 2);
        assert_eq!(transit.status(0).unwrap().state, LineState::NoBuses);
    }

    #[test]
    fn rail_bridges_bar_the_river_from_rules_23() {
        use crate::ferry::SeawayState;
        let rail = |town: &mut World, y: i32| {
            let (from, to) = (tile_point(40, y), tile_point(90, y));
            rejects(town, Command::BuildRail { from, via: mid(from, to), to, elevated: true })
        };
        for rules in [BRIDGE_RULES - 1, RULES] {
            let mut town = harbour_town(rules);
            assert!(rejects(&mut town, Command::BuildService { kind: ServiceKind::FerryPort, at: tile_point(55, 30) }).is_empty());
            town.tick();
            let port = town.ports()[0].service;
            let end = |town: &World| town.seaways().unwrap().status_of(port).unwrap().route.last().copied();
            // Le bord nord est le plus proche.
            assert!(end(&town).unwrap().y < Fixed::from_int(8));
            // Un pont ferroviaire au nord : les navires descendent au sud.
            assert!(rail(&mut town, 15).is_empty());
            town.tick();
            let south = end(&town).unwrap().y > Fixed::from_int(99 * 8);
            assert_eq!(south, rules >= BRIDGE_RULES, "règles {rules}");
            assert!(!town.water_map().deep_at(tile_point(62, 15)) || rules < BRIDGE_RULES);
            // Un second au sud : plus de sortie.
            assert!(rail(&mut town, 60).is_empty());
            town.tick();
            let state = town.seaways().unwrap().status_of(port).unwrap().state;
            assert_eq!(state == SeawayState::NoExit, rules >= BRIDGE_RULES, "règles {rules}");
        }
    }

    #[test]
    fn marinas_rent_berths_bring_visitors_and_lift_land_value() {
        let mut town = harbour_town(RULES);
        town.queue(Command::ZoneRect { rect: Rect::new(40, 10, 48, 90), zone: ZoneType::Residential });
        town.tick();
        for _ in 0..8 {
            town.tick();
        }
        let tile = |x: u32, y: u32| town.zoning().grid().tile_at(x, y).unwrap();
        let (near, far) = (tile(46, 22), tile(46, 85));
        assert_eq!(town.land_value().get(near), town.land_value().get(far));
        assert!(rejects(&mut town, Command::BuildService { kind: ServiceKind::Marina, at: tile_point(55, 22) }).is_empty());
        assert!(town.dock_of(&town.services()[0].plot).is_some());
        for _ in 0..8 {
            town.tick();
        }
        let tile = |x: u32, y: u32| town.zoning().grid().tile_at(x, y).unwrap();
        let (near, far) = (tile(46, 22), tile(46, 85));
        assert!(town.land_value().get(near) > town.land_value().get(far));
        assert_eq!(town.marina_visitors(), crate::ferry::marina_visitors(town.census().population));
        let estimate = town.budget_estimate();
        assert_eq!(estimate.marina_income_cents, i64::from(crate::ferry::MARINA_BERTHS) * crate::ferry::BERTH_FEE_CENTS);
        // Loin de l'eau : refusée.
        let far = town.plan_service(ServiceKind::Marina, tile_point(46, 70));
        assert_eq!(far.map(|_| ()).map_err(|e| e.0), Err(ServiceError::NoDock));
    }

    #[test]
    fn boats_wait_for_rules_20_and_old_games_replay() {
        let mut old = harbour_town(FERRY_RULES - 1);
        assert_eq!(
            rejects(&mut old, Command::BuildService { kind: ServiceKind::FerryPort, at: tile_point(55, 30) }),
            [CommandError::Service(ServiceError::Unavailable)]
        );
        assert_eq!(
            rejects(&mut old, Command::BuildService { kind: ServiceKind::Marina, at: tile_point(55, 22) }),
            [CommandError::Service(ServiceError::Unavailable)]
        );
        assert_eq!(rejects(&mut old, Command::BuildFerryPier { at: tile_point(58, 60) }), [CommandError::Transit(crate::transit::TransitError::Unavailable)]);
        assert_eq!(
            rejects(&mut old, Command::SetShips { port: 0, departures: 1, fare_cents: 0 }),
            [CommandError::Transit(crate::transit::TransitError::Unavailable)]
        );
        assert!(old.seaways().is_none() && old.ports().is_empty() && old.ship_flows().is_empty());
        assert!(
            !crate::progression::unlocks_under(ServiceKind::FerryPort.milestone(), FERRY_RULES - 1).features.contains(&crate::progression::Feature::Ferries)
        );
        assert!(!crate::progression::unlocks_under(ServiceKind::Marina.milestone(), FERRY_RULES - 1).services.contains(&ServiceKind::Marina));
    }

    /// Une plaine de 300 × 120 tuiles, une rue d'ouest en est (y = 40) et
    /// une rue dans l'axe de la future piste, à l'est (y = 56).
    fn airport_town(rules: u32) -> World {
        let mut config = SimConfig {
            road_construction: false,
            building_construction: false,
            power_required: false,
            water_required: false,
            police_required: false,
            fire_required: false,
            education_required: false,
            health_required: false,
            garbage_required: false,
            ..SimConfig::default()
        };
        config.budget.start_funds_cents = 500_000_000;
        let mut world = World::new(config, 11, Terrain::at_altitude(300, 120, 300));
        world.set_rules(rules);
        let street = crate::road::RoadSpec::TWO_WAY;
        world.queue(Command::BuildRoad { from: tile_point(1, 40), to: tile_point(298, 40), spec: street });
        world.queue(Command::BuildRoad { from: tile_point(196, 56), to: tile_point(298, 56), spec: street });
        world.tick();
        world
    }

    #[test]
    fn airports_fly_out_cap_heights_and_make_noise() {
        use crate::air::{AirportClass, AirwayState, HeightCap};
        let mut town = airport_town(RULES);
        let funds = town.treasury().funds_cents;
        assert!(rejects(&mut town, Command::BuildService { kind: ServiceKind::RegionalAirport, at: tile_point(120, 48) }).is_empty());
        assert_eq!(town.treasury().funds_cents, funds - ServiceKind::RegionalAirport.cost_cents());
        let airport = town.services()[0];
        assert_eq!(town.airports(), [(airport.id, AirportClass::Regional)]);
        // La piste suit la rue ; les zones d'approche la prolongent.
        let runway = crate::air::runways(AirportClass::Regional, &airport.plot)[0];
        assert_eq!(runway.a.y, runway.b.y);
        let ry = runway.a.y.floor_to_int() / 8;
        let width = town.zoning().width();
        let tile = |x: u32, y: i32| TileId::new(y as u32 * width + x);
        let east = (runway.b.x.floor_to_int() / 8) as u32;
        assert_eq!(town.height_cap(tile(east + 10, ry)), Some(HeightCap::Low));
        assert_eq!(town.height_cap(tile(east + 80, ry)), Some(HeightCap::Mid));
        assert_eq!(town.height_cap(tile(120, 20)), None);
        // Les vols partent et ramènent des visiteurs.
        town.tick();
        let status = *town.airways().unwrap().status_of(airport.id).unwrap();
        assert_eq!((status.state, status.departures), (AirwayState::Running, 2));
        assert!(rejects(&mut town, Command::SetFlights { airport: airport.id, departures: 0, fare_cents: 5_000 }).is_empty());
        town.tick();
        assert_eq!(town.airways().unwrap().status_of(airport.id).unwrap().state, AirwayState::Off);
        assert!(rejects(&mut town, Command::SetFlights { airport: airport.id, departures: 3, fare_cents: 9_000 }).is_empty());
        assert_eq!(
            rejects(&mut town, Command::SetFlights { airport: 999, departures: 1, fare_cents: 0 }),
            [CommandError::Transit(crate::transit::TransitError::UnknownStation)]
        );
        // Entretien : l'aéroport et ses avions.
        let estimate = town.budget_estimate();
        assert!(estimate.transit_upkeep_cents >= AirportClass::Regional.spec().upkeep_cents + 6 * AirportClass::Regional.spec().plane_upkeep_cents);
        // Des maisons poussent dans l'axe : basses près de la piste.
        town.queue(Command::ZoneRect { rect: Rect::new(196, 53, 298, 59), zone: ZoneType::Residential });
        town.queue(Command::ZoneRect { rect: Rect::new(200, 34, 290, 39), zone: ZoneType::Industrial });
        town.queue(Command::ZoneRect { rect: Rect::new(200, 41, 290, 46), zone: ZoneType::Commercial });
        for _ in 0..3_000 {
            town.tick();
        }
        let capped: Vec<_> = town
            .buildings()
            .iter()
            .filter_map(|(_, b)| town.height_cap(b.tile).map(|c| (b.capacity / town.lots().at(b.tile).map_or(1, |l| u32::from(l.cells)), c)))
            .collect();
        let all: Vec<_> = town.buildings().iter().map(|(_, b)| (b.tile.raw() % width, b.tile.raw() / width, b.capacity)).collect();
        assert!(!capped.is_empty(), "{all:?} ry {ry} east {east}");
        assert!(capped.iter().all(|(capacity, cap)| *capacity <= cap.max_capacity(BuildingKind::Household)), "{capped:?}");
        assert!(town.flight_flows().iter().map(|f| f.visitors).sum::<u32>() > 0);
        assert!(town.budget_estimate().air_fares_cents > 0);
        // Bruit : fort sur la piste, nul loin d'elle.
        let noise = |town: &World, x: u32, y: i32| town.overlay_cell(Overlay::Noise, tile(x, y)).unwrap_or(Fixed::ZERO);
        assert!(noise(&town, 120, ry) > Fixed::HALF);
        assert_eq!(noise(&town, 40, 110), Fixed::ZERO);
        // Démoli : plus de vols ni de zones.
        town.queue(Command::RemoveService { id: airport.id });
        town.tick();
        assert!(town.airports().is_empty() && town.approach_zones().is_empty() && town.flight_flows().is_empty());
    }

    #[test]
    fn airports_wait_for_rules_21_and_old_games_replay() {
        let mut old = airport_town(AIR_RULES - 1);
        for kind in [ServiceKind::Airfield, ServiceKind::RegionalAirport, ServiceKind::InternationalAirport] {
            assert_eq!(rejects(&mut old, Command::BuildService { kind, at: tile_point(120, 48) }), [CommandError::Service(ServiceError::Unavailable)]);
        }
        assert_eq!(
            rejects(&mut old, Command::SetFlights { airport: 0, departures: 1, fare_cents: 0 }),
            [CommandError::Transit(crate::transit::TransitError::Unavailable)]
        );
        assert!(old.airways().is_none() && old.airports().is_empty() && old.flight_flows().is_empty());
        let unlocks = crate::progression::unlocks_under(ServiceKind::Airfield.milestone(), AIR_RULES - 1);
        assert!(!unlocks.features.contains(&crate::progression::Feature::Flights) && !unlocks.services.contains(&ServiceKind::Airfield));
        // Une partie aux règles 20 se rejoue à l'identique.
        let run = || {
            let mut w = airport_town(AIR_RULES - 1);
            w.queue(Command::ZoneRect { rect: Rect::new(30, 41, 80, 46), zone: ZoneType::Residential });
            for _ in 0..300 {
                w.tick();
            }
            (w.buildings().live_count(), w.treasury().funds_cents, w.census().population)
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn every_airport_fits_on_a_long_street() {
        for kind in [ServiceKind::Airfield, ServiceKind::RegionalAirport, ServiceKind::InternationalAirport] {
            let town = airport_town(RULES);
            assert!(town.plan_service(kind, tile_point(80, 48)).is_ok(), "{kind:?}");
        }
    }

    #[test]
    fn freight_trains_carry_goods_and_trucks_take_the_rest() {
        use crate::freight::{FreightState, TerminalKind};
        let mut town = rail_town_roads(RULES);
        let funds = town.treasury().funds_cents;
        assert!(rejects(&mut town, Command::BuildService { kind: ServiceKind::CargoStation, at: tile_point(40, 26) }).is_empty());
        assert_eq!(town.treasury().funds_cents, funds - ServiceKind::CargoStation.cost_cents());
        let station = town.services()[0].id;
        // Une voie à quai, sans quai de voyageurs.
        assert!(town.rails().unwrap().station_track(station).is_some());
        assert!(town.transit().unwrap().stops().iter().all(|s| s.kind != crate::transit::StopKind::Train));
        town.tick();
        assert_eq!(town.freight().unwrap().status_of(station).unwrap().state, FreightState::NoExit);
        let (west, _) = station_ends(&town, station);
        let edge = Point::new(Fixed::from_int(4), west.y);
        assert!(rejects(&mut town, Command::BuildRail { from: west, via: mid(west, edge), to: edge, elevated: false }).is_empty());
        // Un terminal aérien sans aéroport attend.
        assert!(rejects(&mut town, Command::BuildService { kind: ServiceKind::AirCargoTerminal, at: tile_point(100, 14) }).is_empty());
        let air = town.services()[1].id;
        town.queue(Command::ZoneRect { rect: Rect::new(2, 2, 70, 19), zone: ZoneType::Residential });
        town.queue(Command::ZoneRect { rect: Rect::new(82, 21, 140, 40), zone: ZoneType::Industrial });
        town.queue(Command::ZoneRect { rect: Rect::new(82, 2, 140, 19), zone: ZoneType::Commercial });
        live(&mut town, 2_500);
        let freight = town.freight().unwrap();
        let status = freight.status_of(station).unwrap();
        assert_eq!((status.state, status.trips), (FreightState::Running, 2));
        assert!(matches!(status.route, Some(crate::freight::FreightRoute::Rail(_))));
        assert_eq!(freight.status_of(air).unwrap().state, FreightState::NoAirport);
        let goods = town.goods();
        assert!(goods.production_t > 0 && goods.consumption_t > 0);
        assert!(goods.export_t + goods.import_t > 0);
        // Le train prend tout (2 000 t par jour) ; la ville a une sortie
        // (l'autoroute) : rien n'est bloqué.
        assert_eq!(goods.rail_t, goods.export_t + goods.import_t);
        assert_eq!((goods.road_t, goods.stuck_export_t, goods.stuck_import_t), (0, 0, 0));
        assert_eq!(goods.demand_permille(), (crate::freight::TERMINAL_BONUS_PERMILLE, 0));
        let budget = town.budget_estimate();
        let days = town.config().days_per_month as i64;
        assert_eq!(budget.freight_fees_cents, i64::from(goods.rail_t) * TerminalKind::Rail.spec().fee_cents_per_t * days);
        let rail = TerminalKind::Rail.spec();
        assert!(budget.transit_upkeep_cents >= rail.upkeep_cents + 2 * rail.trip_upkeep_cents + TerminalKind::Air.spec().upkeep_cents);
        // Sans train, les camions prennent tout.
        assert!(rejects(&mut town, Command::SetFreight { terminal: station, trips: 0 }).is_empty());
        town.tick();
        assert_eq!(town.freight().unwrap().status_of(station).unwrap().state, FreightState::Off);
        let goods = town.goods();
        assert_eq!((goods.rail_t, goods.road_t), (0, goods.export_t + goods.import_t));
        assert!(goods.trucks() > 0);
        assert_eq!(rejects(&mut town, Command::SetFreight { terminal: 999, trips: 1 }), [CommandError::Transit(crate::transit::TransitError::UnknownStation)]);
        // Démolie : sa voie et ses réglages s'en vont.
        town.queue(Command::RemoveService { id: station });
        town.tick();
        assert!(town.rails().unwrap().station_track(station).is_none());
        assert!(town.freight().unwrap().status_of(station).is_none());
    }

    #[test]
    fn cargo_ports_ship_goods_down_the_river() {
        use crate::freight::{FreightRoute, FreightState};
        let mut town = harbour_town(RULES);
        assert!(rejects(&mut town, Command::BuildService { kind: ServiceKind::CargoPort, at: tile_point(55, 30) }).is_empty());
        let far = town.plan_service(ServiceKind::CargoPort, tile_point(46, 70));
        assert_eq!(far.map(|_| ()).map_err(|e| e.0), Err(ServiceError::NoDock));
        let port = town.services()[0].id;
        town.tick();
        let status = town.freight().unwrap().status_of(port).cloned().unwrap();
        assert_eq!(status.state, FreightState::Running);
        let Some(FreightRoute::Water(route)) = &status.route else { panic!("{status:?}") };
        assert!(route.iter().all(|p| town.water_map().deep_at(*p)));
        assert!(status.one_way_ms > 0 && status.capacity_t == crate::freight::TerminalKind::Port.spec().trip_t);
    }

    #[test]
    fn freight_waits_for_rules_22_and_old_games_replay() {
        let mut old = rail_town_roads(FREIGHT_RULES - 1);
        for kind in [ServiceKind::CargoStation, ServiceKind::AirCargoTerminal] {
            assert_eq!(rejects(&mut old, Command::BuildService { kind, at: tile_point(40, 26) }), [CommandError::Service(ServiceError::Unavailable)]);
        }
        assert_eq!(rejects(&mut old, Command::SetFreight { terminal: 0, trips: 1 }), [CommandError::Transit(crate::transit::TransitError::Unavailable)]);
        assert!(old.freight().is_none() && old.goods() == crate::freight::Goods::default());
        let unlocks = crate::progression::unlocks_under(ServiceKind::CargoPort.milestone(), FREIGHT_RULES - 1);
        assert!(!unlocks.features.contains(&crate::progression::Feature::Freight) && !unlocks.services.contains(&ServiceKind::CargoPort));
        let run = || {
            let mut w = rail_town_roads(FREIGHT_RULES - 1);
            w.queue(Command::ZoneRect { rect: Rect::new(2, 2, 70, 19), zone: ZoneType::Residential });
            w.queue(Command::ZoneRect { rect: Rect::new(82, 21, 140, 40), zone: ZoneType::Industrial });
            for _ in 0..300 {
                w.tick();
            }
            (w.buildings().live_count(), w.treasury().funds_cents, w.census().population, *w.demand())
        };
        assert_eq!(run(), run());
    }

    /// Autoroute à chaussées séparées de 1 km d'ouest en est (y = 512 m),
    /// sur 128 × 128 tuiles plates.
    fn motorway_world() -> World {
        use crate::interchange::{CARRIAGEWAY_OFFSET_M as D, point};
        let mut world = World::new(config(), 1, Terrain::flat(128, 128));
        let east = Command::BuildRoad { from: point((10.0, 512.0 + D)), to: point((1010.0, 512.0 + D)), spec: crate::road::RoadSpec::HIGHWAY_ONE_WAY };
        let west = Command::BuildRoad { from: point((1010.0, 512.0 - D)), to: point((10.0, 512.0 - D)), spec: crate::road::RoadSpec::HIGHWAY_ONE_WAY };
        world.queue(east);
        world.queue(west);
        world.tick();
        world
    }

    /// Nœuds atteignables depuis `start`, sens uniques respectés.
    fn reachable(world: &World, start: NodeId) -> std::collections::HashSet<NodeId> {
        let roads = world.roads();
        let mut seen = std::collections::HashSet::from([start]);
        let mut queue = std::collections::VecDeque::from([start]);
        while let Some(node) = queue.pop_front() {
            for edge in roads.neighbors(node) {
                let Some(segment) = roads.segment(edge.segment) else { continue };
                let allowed = if edge.from == segment.a { segment.spec.forward_lanes > 0 } else { segment.spec.backward_lanes > 0 };
                if allowed && seen.insert(edge.to) {
                    queue.push_back(edge.to);
                }
            }
        }
        seen
    }

    fn node_near(world: &World, x: f64, y: f64) -> NodeId {
        world
            .roads()
            .nodes()
            .filter(|(id, _)| world.roads().segments().any(|(_, s)| s.a == *id || s.b == *id))
            .min_by(|a, b| {
                let d = |n: &crate::road::RoadNode| (n.pos.x.to_f64() - x).powi(2) + (n.pos.y.to_f64() - y).powi(2);
                d(a.1).total_cmp(&d(b.1))
            })
            .map(|(id, _)| id)
            .expect("nœud")
    }

    #[test]
    fn every_interchange_links_the_avenue_and_both_carriageways() {
        use crate::interchange::{CARRIAGEWAY_OFFSET_M as D, Frame, InterchangeKind, pieces};
        for kind in InterchangeKind::ALL {
            let mut world = motorway_world();
            let before = world.roads().live_segments();
            world.queue(Command::BuildRoads { pieces: pieces(kind, Frame::east(510.0, 512.0)) });
            let report = world.tick();
            assert_eq!(report.rejects().count(), 0, "{kind:?}");
            assert!(world.roads().live_segments() > before + 6, "{kind:?}");
            let avenue = node_near(&world, 510.0, 512.0 + 30.0);
            assert!(world.roads().neighbors(avenue).iter().any(|e| world.roads().segment(e.segment).is_some_and(|s| s.spec == crate::road::RoadSpec::AVENUE)));
            let (east_in, east_out) = (node_near(&world, 10.0, 512.0 + D), node_near(&world, 1010.0, 512.0 + D));
            let (west_in, west_out) = (node_near(&world, 1010.0, 512.0 - D), node_near(&world, 10.0, 512.0 - D));
            for start in [east_in, west_in] {
                assert!(reachable(&world, start).contains(&avenue), "{kind:?} : sortie vers l'avenue");
            }
            let out = reachable(&world, avenue);
            assert!(out.contains(&east_out) && out.contains(&west_out), "{kind:?} : entrée dans les deux sens");
            // L'avenue passe sous l'autoroute : pas de carrefour sur l'axe.
            assert!(world.roads().nodes().all(|(_, n)| (n.pos.x.to_f64() - 510.0).abs() > 1.0 || (n.pos.y.to_f64() - 512.0).abs() > D + 1.0));
            // Un seul Ctrl+Z rend l'autoroute d'avant.
            world.queue(Command::Undo);
            world.tick();
            assert_eq!(world.roads().live_segments(), before, "{kind:?} : annulé d'un geste");
        }
    }

    #[test]
    fn motorways_merge_without_stopping_from_rules_31() {
        use crate::interchange::{Frame, InterchangeKind, pieces};
        let cost = |rules: u32| {
            let mut world = motorway_world();
            world.set_rules(rules);
            world.queue(Command::BuildRoads { pieces: pieces(InterchangeKind::Diamond, Frame::east(510.0, 512.0)) });
            world.queue(Command::BuildRoad { from: tile_point(2, 110), to: tile_point(30, 110), spec: crate::road::RoadSpec::TWO_WAY });
            world.tick();
            let roads = world.roads();
            let (highway, street): (Vec<_>, Vec<_>) = roads.segments().map(|(id, s)| (id, s.spec.class == RoadClass::Highway)).partition(|(_, h)| *h);
            (highway.iter().map(|(id, _)| crate::traffic::travel_ms(roads, *id)).sum::<u64>(), crate::traffic::travel_ms(roads, street[0].0), highway.len())
        };
        let (before, street_before, n) = cost(FREE_MERGE_RULES - 1);
        let (after, street_after, m) = cost(FREE_MERGE_RULES);
        assert_eq!(n, m);
        assert_eq!(before - after, 4_000 * n as u64, "plus de pénalité de carrefour sur l'autoroute");
        assert_eq!(street_before, street_after, "les rues gardent leurs carrefours");
    }

    #[test]
    fn ramps_cut_carriageways_only_from_rules_30() {
        use crate::interchange::{CARRIAGEWAY_OFFSET_M as D, point};
        let ramp = Command::BuildRoad { from: point((400.0, 512.0 + D)), to: point((500.0, 600.0)), spec: crate::road::RoadSpec::HIGHWAY_RAMP };
        let mut world = motorway_world();
        world.queue(ramp.clone());
        world.tick();
        assert_eq!(world.roads().live_segments(), 4, "la chaussée est coupée");
        let mut world = World::new(config(), 1, Terrain::flat(128, 128));
        world.set_rules(INTERCHANGE_RULES - 1);
        world.queue(Command::BuildRoad { from: point((10.0, 512.0 + D)), to: point((1010.0, 512.0 + D)), spec: crate::road::RoadSpec::HIGHWAY_ONE_WAY });
        world.queue(ramp);
        world.tick();
        assert_eq!(world.roads().live_segments(), 2, "avant les règles 30, la bretelle reste à côté");
    }

    #[test]
    fn street_profiles_need_rules_32_and_widen_the_road() {
        use crate::road::{RoadFeatures, RoadSpec};
        let built = |rules: u32, spec: RoadSpec| {
            let mut world = World::new(config(), 1, Terrain::flat(64, 64));
            world.set_rules(rules);
            world.queue(Command::BuildRoad { from: tile_point(2, 20), to: tile_point(40, 20), spec });
            world.tick();
            world.roads().segments().map(|(_, s)| s.spec).next().expect("une rue")
        };
        assert_eq!(built(PROFILE_RULES - 1, RoadSpec::STREET_TREES), RoadSpec::TWO_WAY, "avant les règles 32 : une rue simple");
        assert_eq!(built(PROFILE_RULES, RoadSpec::STREET_TREES), RoadSpec::STREET_TREES);
        // Stationnement et piste cyclable élargissent l'emprise ; les arbres
        // restent dans le trottoir ; la ruelle est plus étroite.
        let reach = |spec: RoadSpec| spec.reach_m();
        assert_eq!(reach(RoadSpec::STREET_TREES), reach(RoadSpec::TWO_WAY));
        assert!(reach(RoadSpec::STREET_PARKING) > reach(RoadSpec::TWO_WAY));
        assert!(reach(RoadSpec::STREET_BIKE) > reach(RoadSpec::TWO_WAY));
        assert!(reach(RoadSpec::STREET_WIDE_WALK) > reach(RoadSpec::TWO_WAY));
        assert!(reach(RoadSpec::ALLEY) < reach(RoadSpec::TWO_WAY));
        assert_eq!(reach(RoadSpec::AVENUE_2_1), reach(RoadSpec::AVENUE), "emprise symétrique");
        assert!(RoadSpec::HIGHWAY_NOISE.features.has(RoadFeatures::NOISE_WALL));
    }

    #[test]
    fn trees_and_noise_walls_quiet_the_street_from_rules_33() {
        use crate::road::RoadSpec;
        // Bruit au bord d'une route chargée, avec ou sans le profil.
        let noise = |rules: u32, spec: RoadSpec| {
            let mut world = World::new(config(), 1, Terrain::flat(64, 64));
            world.set_rules(rules);
            world.queue(Command::BuildRoad { from: tile_point(2, 20), to: tile_point(60, 20), spec });
            world.tick();
            let (w, h) = (world.zoning.width(), world.zoning.height());
            for (_, cell) in world.traffic_tiles.iter_mut() {
                *cell = Fixed::ZERO;
            }
            world.road_marks = world.roads.feature_tiles(w, h, world.config.tile_size_m);
            // La route elle-même, pleine.
            let on_road: Vec<TileId> = world
                .traffic
                .tiles(&world.roads, w, h, world.config.tile_size_m, |_| Fixed::ONE)
                .iter()
                .filter(|(_, v)| !v.is_zero())
                .map(|(t, _)| t)
                .collect();
            for t in on_road {
                *world.traffic_tiles.get_mut(t).expect("tuile") = Fixed::ONE;
            }
            // La tuile voisine de la route.
            world.pollution.noise_at(30, 21, &world.traffic_tiles, &world.buildings, &world.paint, Some(&world.road_marks))
        };
        let plain = noise(PROFILE_EFFECT_RULES, RoadSpec::TWO_WAY);
        assert!(plain > Fixed::ZERO);
        assert_eq!(noise(PROFILE_EFFECT_RULES - 1, RoadSpec::STREET_TREES), noise(PROFILE_EFFECT_RULES - 1, RoadSpec::TWO_WAY));
        assert!(noise(PROFILE_EFFECT_RULES, RoadSpec::STREET_TREES) < plain, "les arbres calment la rue");
        let highway = noise(PROFILE_EFFECT_RULES, RoadSpec::HIGHWAY);
        assert!(noise(PROFILE_EFFECT_RULES, RoadSpec::HIGHWAY_NOISE) < highway, "le mur arrête le bruit");
    }

    #[test]
    fn junctions_are_set_from_rules_34_and_change_the_wait() {
        use crate::road::{EntryControl, JunctionMode, RoadSpec};
        let crossing = |rules: u32| {
            let mut world = World::new(config(), 1, Terrain::flat(64, 64));
            world.set_rules(rules);
            world.queue(Command::BuildRoad { from: tile_point(2, 30), to: tile_point(60, 30), spec: RoadSpec::TWO_WAY });
            world.queue(Command::BuildRoad { from: tile_point(30, 2), to: tile_point(30, 60), spec: RoadSpec::TWO_WAY });
            world.tick();
            world
        };
        let center = tile_point(30, 30);
        let set = |world: &mut World, mode| {
            world.queue(Command::SetJunction { at: center, setting: crate::road::JunctionSetting { mode, ..Default::default() } });
            world.tick().events.iter().any(|e| matches!(e, SimEvent::CommandRejected { .. }))
        };
        let mut old = crossing(JUNCTION_RULES - 1);
        assert!(set(&mut old, JunctionMode::Lights), "avant les règles 34 : refusé");
        let mut world = crossing(JUNCTION_RULES);
        let node = world.roads().junction_near(center, Fixed::from_int(16)).expect("le croisement");
        let roads = world.roads();
        let arms: Vec<SegmentId> = roads.segments().filter(|(_, s)| s.a == node || s.b == node).map(|(id, _)| id).collect();
        assert_eq!(arms.len(), 4);
        // Automatique : deux bras prioritaires, deux stops.
        let controls = |w: &World| arms.iter().map(|id| w.roads().entry_control(node, *id, w.tick)).collect::<Vec<_>>();
        let auto = controls(&world);
        assert_eq!(auto.iter().filter(|c| **c == EntryControl::Priority).count(), 2);
        assert_eq!(auto.iter().filter(|c| **c == EntryControl::Stop).count(), 2);
        assert!(!set(&mut world, JunctionMode::Lights));
        assert!(controls(&world).iter().all(|c| *c == EntryControl::Lights));
        assert_eq!(world.roads().junction(node).mode, JunctionMode::Lights);
        // Attente : en arrivant au croisement par chaque bras.
        let arrive = |w: &World, id: SegmentId| {
            let s = w.roads().segment(id).expect("segment");
            w.roads().wait_ms(id, s.b == node)
        };
        assert!(arms.iter().all(|id| arrive(&world, *id) >= 9_000), "feux : on attend le vert");
        assert!(!set(&mut world, JunctionMode::AllStop));
        assert!(arms.iter().all(|id| arrive(&world, *id) >= 6_000));
        assert!(!set(&mut world, JunctionMode::Auto));
        let waits: Vec<u32> = arms.iter().map(|id| arrive(&world, *id)).collect();
        assert!(waits.contains(&1_000), "axe prioritaire : {waits:?}");
        // Loin de tout carrefour : refusé.
        world.queue(Command::SetJunction { at: tile_point(5, 30), setting: crate::road::JunctionSetting { mode: JunctionMode::Lights, ..Default::default() } });
        assert!(world.tick().events.iter().any(|e| matches!(e, SimEvent::CommandRejected { .. })));
    }

    #[test]
    fn roads_wear_from_rules_37_and_cut_pieces_keep_their_wear() {
        use crate::road::RoadSpec;
        let town = |rules: u32| {
            let mut world = World::new(config(), 1, Terrain::flat(64, 64));
            world.set_rules(rules);
            world.queue(Command::BuildRoad { from: tile_point(2, 30), to: tile_point(60, 30), spec: RoadSpec::TWO_WAY });
            for _ in 0..crate::wear::ROUND_TICKS {
                world.tick();
            }
            world
        };
        let street = |w: &World| w.roads().segments().map(|(id, _)| id).next().expect("la rue");
        let old = town(WEAR_RULES - 1);
        assert_eq!(old.roads().wear_ppm(street(&old)), 0);
        let mut world = town(WEAR_RULES);
        let id = street(&world);
        assert!(world.roads().wear_ppm(id) > 0, "l'âge use la rue");
        // Une rue usée, coupée par une autre : ses morceaux gardent l'usure ;
        // la rue neuve est à neuf.
        world.roads.set_wear_ppm(id, 700_000);
        world.queue(Command::BuildRoad { from: tile_point(30, 10), to: tile_point(30, 50), spec: RoadSpec::AVENUE });
        world.tick();
        let wear_of =
            |w: &World, spec: RoadSpec| w.roads().segments().filter(|(_, s)| s.spec == spec).map(|(id, _)| w.roads().wear_ppm(id)).collect::<Vec<_>>();
        let pieces = wear_of(&world, RoadSpec::TWO_WAY);
        assert_eq!(pieces.len(), 2);
        assert!(pieces.iter().all(|w| *w >= 700_000), "{pieces:?}");
        assert!(wear_of(&world, RoadSpec::AVENUE).iter().all(|w| *w < 1_000), "avenue neuve");
        // Remplacée par un autre type : refaite à neuf.
        let piece = world.roads().segments().find(|(_, s)| s.spec == RoadSpec::TWO_WAY).map(|(id, _)| id).expect("morceau");
        world.queue(Command::ReplaceRoad { segment: piece, spec: RoadSpec::STREET_TREES });
        world.tick();
        assert!(world.roads().wear_ppm(piece) < 1_000);
    }

    #[test]
    fn roads_are_paid_by_the_metre_from_rules_36() {
        use crate::road::RoadSpec;
        let start = 5_000_000;
        let town = |rules: u32, funds: i64, elevation: i32| {
            let budget = crate::economy::BudgetParams { start_funds_cents: funds, ..Default::default() };
            let mut world = World::new(SimConfig { budget, road_prices: true, ..config() }, 1, Terrain::flat(64, 64));
            world.set_rules(rules);
            let e = Fixed::from_int(elevation);
            world.queue(Command::BuildRoadAt {
                from: tile_point(2, 30),
                to: tile_point(52, 30),
                from_handle: Point::default(),
                to_handle: Point::default(),
                spec: RoadSpec::TWO_WAY,
                elevation: [e, e],
            });
            let events = world.tick().events;
            (world, events)
        };
        let length = |w: &World| w.roads().segments().map(|(_, s)| i64::from(s.length_m.ceil_to_int())).sum::<i64>();
        // Avant les règles 36 : la pose est gratuite, l'entretien forfaitaire.
        let (old, _) = town(ROAD_PRICE_RULES - 1, start, 0);
        assert_eq!(old.treasury().funds_cents, start);
        assert_eq!(old.budget_estimate().road_upkeep_cents, i64::from(old.roads().live_segments()) * 150);
        // Au sol : le prix au mètre ; l'entretien, 1 % par mois.
        let (mut ground, _) = town(ROAD_PRICE_RULES, start, 0);
        let price = RoadSpec::TWO_WAY.cents_per_m() * length(&ground);
        assert!(price > 0 && length(&ground) >= 399);
        assert_eq!(ground.treasury().funds_cents, start - price);
        assert_eq!(ground.budget_estimate().road_upkeep_cents, price / ROAD_UPKEEP_DIVISOR);
        // En pont, trois fois plus cher.
        let (bridge, _) = town(ROAD_PRICE_RULES, start, 8);
        assert_eq!(start - bridge.treasury().funds_cents, BRIDGE_PRICE_FACTOR * price);
        // L'annulation rend tout.
        ground.queue(Command::Undo);
        ground.tick();
        assert_eq!(ground.treasury().funds_cents, start);
        assert_eq!(ground.roads().live_segments(), 0);
        // Sans l'argent : refusée, rien de posé.
        let (poor, events) = town(ROAD_PRICE_RULES, price - 1, 0);
        assert_eq!(poor.roads().live_segments(), 0);
        assert_eq!(poor.treasury().funds_cents, price - 1);
        assert!(events.contains(&SimEvent::CommandRejected { error: CommandError::Road(RoadError::InsufficientFunds) }), "{events:?}");
    }

    #[test]
    fn turn_lanes_and_left_turn_bans_from_rules_35() {
        use crate::road::{JunctionSetting, RoadSpec, Turn};
        // Croisement de deux avenues (deux voies par sens : la voie de tourne
        // tient).
        let crossing = |rules: u32| {
            let mut world = World::new(config(), 1, Terrain::flat(64, 64));
            world.set_rules(rules);
            world.queue(Command::BuildRoad { from: tile_point(2, 30), to: tile_point(60, 30), spec: RoadSpec::AVENUE });
            world.queue(Command::BuildRoad { from: tile_point(30, 2), to: tile_point(30, 60), spec: RoadSpec::AVENUE });
            world.tick();
            world
        };
        let center = tile_point(30, 30);
        let set = |world: &mut World, setting: JunctionSetting| {
            world.queue(Command::SetJunction { at: center, setting });
            world.tick();
        };
        let mut world = crossing(TURN_RULES);
        let node = world.roads().junction_near(center, Fixed::from_int(16)).expect("le croisement");
        let arm = |w: &World, toward: Point| {
            let roads = w.roads();
            roads
                .segments()
                .filter(|(_, s)| s.a == node || s.b == node)
                .min_by_key(|(_, s)| {
                    let other = if s.a == node { s.b } else { s.a };
                    roads.node(other).map_or(Fixed::from_int(1 << 20), |n| n.pos.distance_squared(toward))
                })
                .map(|(id, s)| (id, s.b == node))
                .expect("bras")
        };
        let west = arm(&world, tile_point(2, 30));
        let north = arm(&world, tile_point(30, 2));
        let south = arm(&world, tile_point(30, 60));
        let east = arm(&world, tile_point(60, 30));
        set(&mut world, JunctionSetting::default());
        let roads = world.roads();
        // En venant de l'ouest (vers l'est) : le nord est à gauche.
        let leave = |(id, at_b): (SegmentId, bool)| (id, !at_b);
        assert_eq!(roads.turn(west, leave(north)), Turn::Left);
        assert_eq!(roads.turn(west, leave(south)), Turn::Right);
        assert_eq!(roads.turn(west, leave(east)), Turn::Straight);
        assert_eq!(roads.turn(west, leave(west)), Turn::UTurn);
        let left = |w: &World| w.roads().movement_ms(west, leave(north));
        assert!(left(&world).is_some_and(|ms| ms >= 2_000), "à gauche : on attend un trou");
        assert_eq!(world.roads().movement_ms(west, leave(west)), None, "pas de demi-tour au carrefour");
        set(&mut world, JunctionSetting { turn_lanes: true, ..JunctionSetting::default() });
        assert!(left(&world).is_some_and(|ms| ms < 2_000), "voie de tourne : moins d'attente");
        set(&mut world, JunctionSetting { no_left: true, ..JunctionSetting::default() });
        assert_eq!(left(&world), None, "gauche interdite");
        assert_eq!(world.roads().movement_ms(west, leave(south)), Some(0));
        // Itinéraire de l'ouest vers le nord : sans tourner à gauche, on va
        // faire demi-tour au bout de l'impasse est, puis on tourne à droite.
        let route = |w: &World| crate::traffic::route_between(w.roads(), west.0, (north.0, tile_point(30, 10)), w.tick);
        let detour = route(&world).expect("par l'est");
        assert!(detour.iter().any(|(id, _)| *id == east.0), "{detour:?}");
        assert!(detour.windows(2).all(|w| world.roads().turn(w[0], w[1]) != Turn::Left));
        set(&mut world, JunctionSetting::default());
        assert_eq!(route(&world).map(|p| p.len()), Some(2), "tout droit à gauche");
        // Avant les règles 35 : réglage réduit au régime et aux passages.
        let mut old = crossing(TURN_RULES - 1);
        set(&mut old, JunctionSetting { no_left: true, turn_lanes: true, ..JunctionSetting::default() });
        let node = old.roads().junction_near(center, Fixed::from_int(16)).expect("le croisement");
        assert_eq!(old.roads().junction(node), JunctionSetting::default());
        assert_eq!(old.roads().movement_ms(west, leave(north)), Some(0));
    }

    fn road_world() -> World {
        World::new(config(), 1, Terrain::flat(64, 64))
    }

    fn undo_rejected(world: &mut World) -> Option<TerraformError> {
        world.queue(Command::Undo);
        world.tick().events.iter().find_map(|e| match e {
            SimEvent::CommandRejected { error: CommandError::Terraform(error) } => Some(*error),
            _ => None,
        })
    }

    #[test]
    fn roads_are_undone_with_their_junctions() {
        let mut world = road_world();
        let street = crate::road::RoadSpec::TWO_WAY;
        world.queue(Command::BuildRoad { from: tile_point(2, 20), to: tile_point(40, 20), spec: street });
        world.tick();
        let before = world.roads.mark();
        // Une rue qui croise la première la coupe en deux : l'annuler la
        // rend entière, avec son id.
        world.queue(Command::BuildRoad { from: tile_point(20, 4), to: tile_point(20, 40), spec: street });
        world.tick();
        assert_eq!(world.roads.live_segments(), 4);
        assert_eq!(undo_rejected(&mut world), None);
        assert_eq!(world.roads.live_segments(), 1);
        // Seuls restent les nœuds neufs, isolés.
        let left = world.roads.changes_since(&before).unwrap();
        assert!(left.segments.is_empty());
        assert!(left.nodes.iter().all(|c| c.before.is_none()) && left.roundabouts.is_none());
        assert!(world.roads.segment(SegmentId::new(0)).is_some());
        assert_eq!(undo_rejected(&mut world), None);
        assert_eq!(world.roads.live_segments(), 0);
        assert_eq!(undo_rejected(&mut world), Some(TerraformError::NothingToUndo));
    }

    #[test]
    fn bulldozed_and_replaced_roads_come_back() {
        let mut world = road_world();
        world.queue(Command::BuildRoad { from: tile_point(2, 20), to: tile_point(40, 20), spec: crate::road::RoadSpec::TWO_WAY });
        world.tick();
        let id = SegmentId::new(0);
        world.queue(Command::ReplaceRoad { segment: id, spec: crate::road::RoadSpec::AVENUE });
        let events = world.tick().events;
        assert!(events.iter().any(|e| matches!(e, SimEvent::RoadReplaced { .. })));
        let seg = *world.roads.segment(id).unwrap();
        assert_eq!(seg.spec, crate::road::RoadSpec::AVENUE);
        assert_eq!((seg.a, seg.b), (NodeId::new(0), NodeId::new(1)), "mêmes nœuds");
        world.queue(Command::ReplaceRoad { segment: id, spec: crate::road::RoadSpec::AVENUE });
        assert!(world.tick().events.contains(&SimEvent::CommandRejected { error: CommandError::Road(RoadError::SameType) }));
        world.queue(Command::BulldozeRoad { segment: id });
        world.tick();
        assert_eq!(world.roads.live_segments(), 0);
        assert_eq!(undo_rejected(&mut world), None);
        assert_eq!(world.roads.segment(id).map(|s| s.spec), Some(crate::road::RoadSpec::AVENUE));
        assert_eq!(undo_rejected(&mut world), None);
        assert_eq!(world.roads.segment(id).map(|s| s.spec), Some(crate::road::RoadSpec::TWO_WAY));
        // Autoroute : pas de remplacement.
        world.queue(Command::ReplaceRoad { segment: id, spec: crate::road::RoadSpec::HIGHWAY });
        assert!(world.tick().events.contains(&SimEvent::CommandRejected { error: CommandError::Road(RoadError::NotReplaceable) }));
    }

    #[test]
    fn replacing_a_street_keeps_its_buildings() {
        let mut world = populated_world();
        let built = world.buildings.live_count();
        assert!(built > 10, "{built} bâtiments");
        let mut removed = 0;
        for spec in [crate::road::RoadSpec::ONE_WAY, crate::road::RoadSpec::AVENUE] {
            world.queue(Command::ReplaceRoad { segment: SegmentId::new(0), spec });
            for event in world.tick().events {
                if let SimEvent::BuildingsBulldozed { removed: n, .. } = event {
                    removed += n;
                }
            }
            world.queue(Command::Undo);
            world.tick();
        }
        assert_eq!(removed, 0, "aucun riverain démoli");
        assert!(world.buildings.live_count() >= built);
        assert_eq!(world.roads.segment(SegmentId::new(0)).map(|s| s.spec), Some(crate::road::RoadSpec::TWO_WAY));
    }

    #[test]
    fn a_grid_is_one_gesture() {
        let mut world = road_world();
        let street = crate::road::RoadSpec::TWO_WAY;
        let lines = vec![
            (tile_point(4, 4), tile_point(30, 4)),
            (tile_point(4, 16), tile_point(30, 16)),
            (tile_point(4, 4), tile_point(4, 16)),
            (tile_point(17, 4), tile_point(17, 16)),
            (tile_point(30, 4), tile_point(30, 16)),
        ];
        world.queue(Command::BuildRoadGrid { lines, spec: street });
        world.tick();
        assert_eq!(world.roads.live_segments(), 7);
        assert_eq!(world.history.len(), 1);
        assert_eq!(undo_rejected(&mut world), None);
        assert_eq!(world.roads.live_segments(), 0);
    }

    #[test]
    fn a_new_building_keeps_its_road() {
        let mut world = road_world();
        world.queue(Command::BuildRoad { from: tile_point(2, 20), to: tile_point(40, 20), spec: crate::road::RoadSpec::TWO_WAY });
        world.queue(Command::ZoneRect { rect: Rect::new(2, 21, 40, 24), zone: ZoneType::Residential });
        world.tick();
        world.tick();
        let lot = *world.lots.iter().find(|l| l.segment == SegmentId::new(0)).expect("parcelle au bord de la rue");
        let now = world.tick;
        world.buildings.spawn_construction(lot.tile, BuildingKind::Household, 4, now);
        assert_eq!(undo_rejected(&mut world), Some(TerraformError::UndoBlocked));
        assert_eq!(world.roads.live_segments(), 1);
    }

    #[test]
    fn roads_are_not_undone_under_older_rules() {
        let mut world = road_world();
        world.set_rules(ROAD_UNDO_RULES - 1);
        world.queue(Command::BuildRoad { from: tile_point(2, 20), to: tile_point(40, 20), spec: crate::road::RoadSpec::TWO_WAY });
        world.tick();
        assert_eq!(undo_rejected(&mut world), Some(TerraformError::NothingToUndo));
        world.queue(Command::ReplaceRoad { segment: SegmentId::new(0), spec: crate::road::RoadSpec::AVENUE });
        assert!(world.tick().events.contains(&SimEvent::CommandRejected { error: CommandError::Road(RoadError::NotReplaceable) }));
        assert_eq!(world.roads.live_segments(), 1);
    }

    fn raised(from: (i32, i32), to: (i32, i32), elevation: [i32; 2]) -> Command {
        Command::BuildRoadAt {
            from: tile_point(from.0, from.1),
            to: tile_point(to.0, to.1),
            from_handle: Point::default(),
            to_handle: Point::default(),
            spec: crate::road::RoadSpec::TWO_WAY,
            elevation: elevation.map(Fixed::from_int),
        }
    }

    #[test]
    fn a_raised_road_crosses_without_a_junction() {
        let mut world = road_world();
        world.queue(Command::BuildRoad { from: tile_point(2, 20), to: tile_point(40, 20), spec: crate::road::RoadSpec::TWO_WAY });
        world.queue(raised((20, 4), (20, 40), [8, 8]));
        world.tick();
        assert_eq!(world.roads.live_segments(), 2, "saut-de-mouton : pas de carrefour");
        // Une rue au sol qui le croise aussi passe dessous ; une autre à
        // 6 m s'y raccorde.
        world.queue(raised((30, 4), (30, 40), [6, 6]));
        world.tick();
        assert_eq!(world.roads.live_segments(), 3);
        world.queue(raised((10, 30), (40, 30), [6, 6]));
        world.tick();
        assert_eq!(world.roads.live_segments(), 3 + 2 + 2 + 1, "carrefour avec la rue à 6 m, pas avec celle à 8 m");
        // Un bout posé au milieu d'un viaduc depuis le sol : pas de T.
        world.queue(Command::BuildRoad { from: tile_point(5, 12), to: tile_point(20, 12), spec: crate::road::RoadSpec::TWO_WAY });
        world.tick();
        assert_eq!(world.roads.live_segments(), 9, "le viaduc n'est pas coupé");
    }

    #[test]
    fn viaducts_serve_no_lots() {
        let mut world = road_world();
        world.queue(raised((2, 20), (40, 20), [8, 8]));
        world.queue(Command::ZoneRect { rect: Rect::new(2, 17, 40, 23), zone: ZoneType::Residential });
        world.tick();
        world.tick();
        let id = SegmentId::new(0);
        let seg = *world.roads.segment(id).unwrap();
        assert!(!world.roads.at_grade(&seg) && !world.roads.serves_lots(&seg));
        assert!(world.lots.iter().all(|l| l.segment != id), "pas de parcelle le long du viaduc");
        // Le même au sol en a.
        let mut ground = road_world();
        ground.queue(Command::BuildRoad { from: tile_point(2, 20), to: tile_point(40, 20), spec: crate::road::RoadSpec::TWO_WAY });
        ground.queue(Command::ZoneRect { rect: Rect::new(2, 17, 40, 23), zone: ZoneType::Residential });
        ground.tick();
        ground.tick();
        assert!(ground.lots.iter().any(|l| l.segment == id));
    }

    #[test]
    fn heights_wait_for_their_rules() {
        let mut world = road_world();
        world.set_rules(ELEVATION_RULES - 1);
        world.queue(Command::BuildRoad { from: tile_point(2, 20), to: tile_point(40, 20), spec: crate::road::RoadSpec::TWO_WAY });
        world.queue(raised((20, 4), (20, 40), [8, 8]));
        world.tick();
        assert_eq!(world.roads.live_segments(), 4, "au sol : un carrefour");
        assert!(world.roads.nodes().all(|(_, n)| n.elevation == Fixed::ZERO));
    }
}

#[cfg(test)]
mod roundabout_tests {
    use super::*;
    use crate::road::{RoadSpec, RoundaboutIsland, roundabout_spec};

    fn m(v: i32) -> Fixed {
        Fixed::from_int(v)
    }

    /// Route d'un point à l'autre (m).
    type Line = ((i32, i32), (i32, i32));

    fn crossroads(rules: u32, roads: &[Line]) -> World {
        let mut w = World::new(SimConfig::default(), 1, Terrain::flat(64, 64));
        w.set_rules(rules);
        for ((x0, y0), (x1, y1)) in roads {
            w.queue(Command::BuildRoad { from: Point::new(m(*x0), m(*y0)), to: Point::new(m(*x1), m(*y1)), spec: RoadSpec::TWO_WAY });
        }
        w.tick();
        w
    }

    fn place(w: &mut World, at: (i32, i32), radius: i32, lanes: u8) -> Vec<SimEvent> {
        let spec = roundabout_spec(lanes, crate::road::RoadFeatures::NONE);
        w.queue(Command::BuildRoundabout { center: Point::new(m(at.0), m(at.1)), radius_m: m(radius), spec, island: RoundaboutIsland::Fountain });
        let events = w.tick().events;
        w.roads.ensure_topology();
        events
    }

    /// Plus aucun bout de route dans l'îlot ; chaque branche est un nœud
    /// de l'anneau qui a sa route, l'arc entrant et l'arc sortant.
    fn check_connected(w: &World, arms: usize) {
        let ring = &w.roads().roundabouts()[0];
        let (c, r) = (ring.center, ring.radius_m);
        let mut samples = Vec::new();
        for (id, seg) in w.roads().segments() {
            seg.curve.sample_into(24, &mut samples);
            if w.roads().is_ring_segment(id) {
                // L'anneau suit le cercle à 1 % près.
                for p in &samples {
                    let gap = (p.distance(c) - r).abs();
                    assert!(gap < r.div(m(100)), "anneau à {} m du cercle", gap.to_f32());
                }
            } else {
                for p in &samples[1..samples.len() - 1] {
                    assert!(p.distance(c) > r - m(1), "route dans l'îlot en {:?}", (p.x.to_f32(), p.y.to_f32()));
                }
            }
        }
        let ends = |n: NodeId| w.roads().segments().filter(|(_, s)| s.a == n || s.b == n).count();
        let with_road: Vec<_> = ring.nodes.iter().filter(|n| ends(**n) >= 3).collect();
        assert_eq!(with_road.len(), arms, "branches raccordées");
        assert_eq!(ring.island, RoundaboutIsland::Fountain);
    }

    #[test]
    fn a_roundabout_on_a_crossroads_takes_its_four_arms() {
        let mut w = crossroads(RULES, &[((100, 250), (400, 250)), ((250, 100), (250, 400))]);
        let events = place(&mut w, (250, 250), 20, 2);
        assert!(events.iter().any(|e| matches!(e, SimEvent::RoundaboutBuilt { .. })), "{events:?}");
        check_connected(&w, 4);
        // Les quatre branches aux points cardinaux, plus quatre remplissages.
        assert_eq!(w.roads().roundabouts()[0].nodes.len(), 8);
        // On passe d'une branche à l'autre en faisant le tour.
        let arm = |x: i32, y: i32| {
            w.roads()
                .segments()
                .find(|(id, s)| !w.roads().is_ring_segment(*id) && [s.a, s.b].iter().any(|n| w.roads().node(*n).unwrap().pos == Point::new(m(x), m(y))))
                .unwrap()
                .0
        };
        let west = arm(100, 250);
        let north = arm(250, 100);
        let to = w.roads().segment(north).unwrap().curve.eval(Fixed::from_ratio(1, 2));
        let path = crate::traffic::route_between(w.roads(), west, (north, to), w.tick).expect("itinéraire par l'anneau");
        assert!(path.iter().any(|(id, _)| w.roads().is_ring_segment(*id)));
    }

    #[test]
    fn a_roundabout_fits_roads_at_any_angle_and_mid_road() {
        // Une route de biais (≈ 31°) qui croise une droite, plus une rue qui
        // finit dans le cercle.
        let mut w = crossroads(RULES, &[((100, 250), (400, 250)), ((150, 190), (350, 310)), ((262, 120), (262, 255))]);
        place(&mut w, (250, 250), 24, 1);
        check_connected(&w, 5);
        // Sur une route droite, loin des carrefours : deux branches.
        let mut w = crossroads(RULES, &[((100, 250), (400, 250))]);
        place(&mut w, (200, 250), 12, 1);
        check_connected(&w, 2);
    }

    #[test]
    fn roundabouts_refuse_crowded_arms_highways_and_overlaps() {
        // Deux routes parallèles à 4 m : trop près sur l'anneau.
        let mut w = crossroads(RULES, &[((100, 250), (400, 250)), ((100, 254), (400, 254))]);
        let events = place(&mut w, (250, 252), 20, 2);
        assert!(events.iter().any(|e| matches!(e, SimEvent::CommandRejected { error: CommandError::Road(RoadError::RoundaboutBlocked) })), "{events:?}");
        assert!(w.roads().roundabouts().is_empty());
        assert_eq!(w.roads().live_segments(), 2, "refus : routes intactes");
        // Un second rond-point qui mord sur le premier.
        let mut w = crossroads(RULES, &[((100, 250), (400, 250))]);
        place(&mut w, (200, 250), 16, 1);
        let events = place(&mut w, (230, 250), 16, 1);
        assert!(events.iter().any(|e| matches!(e, SimEvent::CommandRejected { .. })), "{events:?}");
        // Une voie rapide au sol.
        let mut w = World::new(SimConfig::default(), 1, Terrain::flat(64, 64));
        w.queue(Command::BuildRoad { from: Point::new(m(100), m(250)), to: Point::new(m(400), m(250)), spec: RoadSpec::HIGHWAY });
        w.tick();
        let events = place(&mut w, (250, 250), 20, 2);
        assert!(events.iter().any(|e| matches!(e, SimEvent::CommandRejected { .. })), "{events:?}");
    }

    #[test]
    fn undo_gives_the_crossroads_back_and_old_rules_lay_a_lone_ring() {
        let mut w = crossroads(RULES, &[((100, 250), (400, 250)), ((250, 100), (250, 400))]);
        let before: Vec<_> = w.roads().segments().map(|(_, s)| (s.a, s.b)).collect();
        place(&mut w, (250, 250), 20, 3);
        assert_eq!(w.roads().roundabouts()[0].spec.forward_lanes, 3);
        w.queue(Command::Undo);
        w.tick();
        let after: Vec<_> = w.roads().segments().map(|(_, s)| (s.a, s.b)).collect();
        assert_eq!(before, after);
        assert!(w.roads().roundabouts().is_empty());
        // Règles 41 : l'anneau seul, les routes traversent l'îlot.
        let mut w = crossroads(ROUNDABOUT_RULES - 1, &[((100, 250), (400, 250)), ((250, 100), (250, 400))]);
        place(&mut w, (250, 250), 20, 2);
        assert_eq!(w.roads().live_segments(), 4 + 8);
        assert_eq!(w.roads().roundabouts()[0].island, RoundaboutIsland::Lawn);
    }
}

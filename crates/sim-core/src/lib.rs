//! `sim-core` — cœur de simulation **déterministe** et orienté données.
//!
//! # Invariants non négociables
//!
//! 1. **Aucun flottant dans l'état simulé.** Toute grandeur scalaire (valeurs
//!    foncières, demande, bonheur, positions) est un entier à point fixe
//!    [`Fixed`] (Q48.16, 16 bits fractionnaires). Les `f32`/`f64` n'existent
//!    qu'à la frontière (rendu, UI, configuration).
//! 2. **Aucun accès au temps mural.** La simulation n'avance que par
//!    [`world::World::tick`]. Le nombre de ticks exécutés dépend de l'hôte
//!    (cf. [`time::FixedStepClock`]) mais **jamais** l'état produit par un tick.
//! 3. **Aucune dépendance au rendu, à l'audio ou à l'IO.** `sim-core` ne
//!    compile qu'avec `std`, pas de `unsafe`, pas de thread non déterministe.
//! 4. **Itération stable.** Les systèmes parcourent toujours les slabs dans
//!    l'ordre des indices. Deux villes identiques (même seed, mêmes commandes,
//!    même nombre de ticks, même version du code) produisent exactement le
//!    même [`metrics::Snapshot`] — c'est testé.
//! 5. **Les mutations ne viennent que de commandes** ([`command::Command`]),
//!    appliquées en début de tick. C'est ce qui rend le replay, le multijoueur
//!    déterministe et le "ghost preview" d'un outil de construction possible
//!    sans dupliquer le monde en entier.
//!
//! # Pipeline d'un tick (ordre figé, ne pas réordonner sans test de régression)
//!
//! ```text
//! 1. apply_commands      commandes UI -> mutations validées (zonage, routes, démolition)
//! 2. refresh_road_access rasterisation du réseau routier (uniquement si topologie salie)
//! 3. land_value          recalcul borné (budget de tuiles/tick, curseur persistant)
//! 4. move_population     flux migratoire entrant/sortant (budget de bâtiments/tick)
//! 5. grow                apparition de bâtiments sur parcelles zonées desservies (quota)
//! 6. census              agrégats population / emploi / bonheur (EMA)
//! 7. demand              signaux RCI dérivés du census (déterministes, sans bruit)
//! 8. budget              règlement mensuel si frontière de mois
//! ```
//!
//! La demande est volontairement **calculée en fin de tick** et consommée au
//! tick suivant : ce décalage d'un tick est inobservable (50 ms) et évite de
//! recalculer le census deux fois par tick.
//!
//! # Ce que cette itération ne fait pas (assumé)
//! - pas d'agents individuels (citoyens/véhicules) ni de pathfinding ;
//! - pas d'évolution des bâtiments (niveau 2/3) ni démolition
//!   automatique (anti "death wave") ;
//! - pas de services publics, pollution, bruit, réseaux eau/électricité ;
//! - pas de sérialisation (l'état est déjà 100 % POD, un `serde` binaire
//!   viendra en crate dédiée pour éviter d'alourdir le cœur).

pub mod air;
pub mod alerts;
pub mod building;
pub mod climate;
pub mod coach;
pub mod command;
pub mod coverage;
pub mod dam;
pub mod demand;
pub mod economy;
pub mod education;
pub mod ferry;
pub mod fire;
pub mod fixed;
pub mod freight;
pub mod garbage;
pub mod grid;
pub mod health;
pub mod heli;
pub mod history;
pub mod ids;
pub mod interchange;
pub mod journal;
pub mod land_value;
pub mod lots;
pub mod metrics;
pub mod metro;
pub mod module;
pub mod paint;
pub mod police;
pub mod pollution;
pub mod population;
pub mod power;
pub mod progression;
pub mod rail;
pub mod relief;
pub mod resources;
pub mod rng;
pub mod road;
pub mod service;
pub mod spline;
pub mod terraform;
pub mod terrain;
pub mod territory;
pub mod time;
pub mod traffic;
pub mod transit;
pub mod transmission;
pub mod water;
pub mod waterworks;
pub mod wear;
pub mod world;
pub mod worldgen;
pub mod zone_shape;
pub mod zoning;

pub use alerts::{Alert, AlertKind, Problem, Problems};
pub use building::{Building, BuildingKind, BuildingTotals, Buildings, ConstructionStage};
pub use climate::{Climate, ClimateParams, Season};
pub use command::{Command, CommandError, Rect, RoadPiece};
pub use dam::{Dam, DamError};
pub use demand::{Demand, DemandParams};
pub use economy::{BudgetBreakdown, BudgetParams, BudgetReport, MAX_TAX_PERCENT, NEUTRAL_TAX_PERCENT, Treasury};
pub use fixed::Fixed;
pub use grid::Grid;
pub use history::{Change, Edit, HeightChange, History, RoadEdit};
pub use ids::{BuildingId, NodeId, SegmentId, TileId};
pub use journal::{SAVE_VERSION, SaveGame};
pub use land_value::{LandValueLayer, LandValueParams};
pub use lots::{Lot, LotLayer};
pub use metrics::{Overlay, Snapshot};
pub use module::{BuiltModule, ModuleError, Modules, ServiceModule};
pub use paint::{PaintChange, PaintStroke, Surface};
pub use pollution::Pollution;
pub use population::{Census, Shortfalls};
pub use power::PowerGrid;
pub use relief::{ErosionParams, Relief};
pub use resources::{Resource, ResourceParams, Resources};
pub use rng::Pcg32;
pub use road::{
    EdgeRef, EndInfo, EntryControl, JunctionMode, JunctionSetting, NodeChange, Point, RoadChange, RoadClass, RoadError, RoadFamily, RoadFeatures, RoadMark,
    RoadNetwork, RoadSegment, RoadSpec, Roundabout, RoundaboutIsland, SegmentChange, Turn,
};
pub use service::{Obstacles, Plot, Service, ServiceError, ServiceGroup, ServiceKind, ServicePlan, ServiceRefusal};
pub use spline::BezierCubic;
pub use terraform::{BrushKind, TerraformError, TerrainPlan, TerrainStroke};
pub use terrain::Terrain;
pub use territory::{LandError, Territory};
pub use time::{Calendar, FixedStepClock, Tick, TickBatch};
pub use traffic::{Traffic, Trip};
pub use transit::{BusStop, LineSettings, LineState, Transit, TransitError, TransitLine};
pub use transmission::{LineError, PowerLine};
pub use waterworks::{Tap, WaterGrid};
pub use world::{
    AIR_RULES, BRIDGE_RULES, DEVELOPMENT_RULES, EDUCATION_RULES, FERRY_RULES, FIRE_RULES, FREE_MERGE_RULES, FREIGHT_RULES, GARBAGE_RULES, HEALTH_RULES,
    HELICOPTER_RULES, HIGHWAY_RULES, INSTANT_ROADS_RULES, INTERCHANGE_RULES, JUNCTION_RULES, LEVEL_RULES, MAX_LEVEL, METRO_RULES, PARCEL_RULES, POLICE_RULES,
    POLLUTION_RULES, POWER_RULES, PROFILE_EFFECT_RULES, PROFILE_RULES, PROGRESSION_RULES, RAIL_RULES, ROAD_PRICE_RULES, ROAD_UNDO_RULES, ROUNDABOUT_RULES,
    RULES, RailPlan, SimConfig, SimEvent, TAXI_RULES, TRAM_RULES, TRANSIT_RULES, TRANSMISSION_RULES, TURN_RULES, TickReport, WATER_RULES, WEAR_RULES, World,
};
pub use worldgen::{MapType, RiverParams, SeaKind, SeaParams, WorldGen, WorldGenParams};
pub use zone_shape::{MAX_ZONE_CORNERS, ZONE_BRUSH_RADII_M, ZONE_ROAD_GAP_M, ZoneChange, ZoneError, ZoneShape};
pub use zoning::{ZONE_CELLS_PER_SIDE, ZoneCells, ZoneType, Zoning};

/// Taille d'une tuile de terrain, en mètres. La grille est la source de vérité
/// du MVP : elle simplifie le snapping, le zonage et les overlays. Le réseau
/// routier reste, lui, en coordonnées continues (voir [`road::Point`]).
pub const TILE_SIZE_M: i32 = 8;

/// Centre d'une tuile exprimée en coordonnées monde (mètres).
///
/// Utilisé par les outils de construction pour "snapper" une route sur le
/// centre des tuiles, et par les tests d'intégration.
#[must_use]
pub fn tile_center_m(tile_coord: i32) -> Fixed {
    tile_center_in(tile_coord, TILE_SIZE_M)
}

/// Comme [`tile_center_m`], pour une taille de tuile donnée.
#[must_use]
pub const fn tile_center_in(tile_coord: i32, tile_size_m: i32) -> Fixed {
    Fixed::from_ratio(tile_coord * tile_size_m * 2 + tile_size_m, 2)
}

//! Interface du viewer : barre d'informations, barre d'outils, fantômes de
//! construction, infobulle et fil d'actualité.
//!
//! # Principes
//! - **Aucun texte en dur** : tout passe par les fichiers de langue
//!   (`Texts`, `city_ui::text`).
//! - **Aucune règle de jeu** : les outils (`city_ui::tools`) produisent des
//!   commandes ; la simulation reste seule juge et ses refus s'affichent dans
//!   le fil d'actualité.
//! - **Survol maison** : chaque bouton teste le curseur contre sa boîte
//!   calculée (`ComputedNode::contains_point`), sans système de picking. Un
//!   clic sur un panneau n'atteint jamais le monde.

use std::collections::VecDeque;

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::input::keyboard::Key;
use bevy::prelude::*;
use bevy::text::{FontSize, FontSource, FontWeight};
use bevy::ui::{ComputedNode, UiGlobalTransform};

use city_ui::Arg;
use city_ui::text;
use city_ui::tools::{Ghost, ROUNDABOUT_RADII_M, RoadMode, SPACINGS_M, Tool, ToolController};
use sim_core::interchange::InterchangeKind;
use sim_core::rail::TrackLevel;
use sim_core::terraform::BRUSH_RADII_M;
use sim_core::{
    BrushKind, Command, Fixed, LandError, Overlay, Point, RoadSpec, SegmentId, ServiceGroup, ServiceKind, Surface, TerrainPlan, TerrainStroke, TileId, World,
    ZONE_BRUSH_RADII_M, ZoneChange, ZoneError, ZoneShape, ZoneType,
};

use crate::nature::ground_altitude_m;
use crate::scene::RoadStrip;
use crate::viewer::{OrbitCamera, Sim, Texts, urban_mesh_public};
use crate::{contours, roads, urban};

mod progress_page;

mod transit;

/// Police de l'interface (Inter, OFL — `assets/fonts`).
pub(crate) const FONT_TTF: &[u8] = include_bytes!("../assets/fonts/InterVariable.ttf");

// Thème : verre bleu nuit, liserés et accents bleu ciel.
const PANEL: Color = Color::srgba(0.035, 0.07, 0.13, 0.90);
const PANEL_TOP: Color = Color::srgba(0.075, 0.135, 0.235, 0.93);
const PANEL_EDGE: Color = Color::srgba(0.45, 0.70, 1.0, 0.22);
const BUTTON: Color = Color::srgba(0.10, 0.17, 0.28, 0.80);
const BUTTON_HOVER: Color = Color::srgba(0.16, 0.28, 0.44, 0.95);
const BUTTON_ACTIVE: Color = Color::srgba(0.16, 0.48, 0.92, 1.0);
const BUTTON_EDGE: Color = Color::srgba(0.50, 0.72, 1.0, 0.16);
const ACCENT: Color = Color::srgb(0.42, 0.76, 1.0);
const TEXT: Color = Color::srgb(0.93, 0.96, 1.0);
const TEXT_DIM: Color = Color::srgb(0.58, 0.68, 0.80);
const TEXT_ERROR: Color = Color::srgb(1.0, 0.45, 0.4);
/// Bouton d'un outil pas encore débloqué.
const BUTTON_LOCKED: Color = Color::srgba(0.05, 0.08, 0.13, 0.85);
/// Jauge des points d'expansion.
const XP_COLOR: Color = Color::srgb(0.96, 0.76, 0.3);

#[derive(Debug)]
pub struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Feed>().init_resource::<PointerOverHud>().init_resource::<AlertBoard>();
        // `CITYMAYOR_OVERLAY=traffic` (ou `land-value`, `zone`, `access`) :
        // vue d'information ouverte d'emblée (captures de vérification).
        let overlay = std::env::var("CITYMAYOR_OVERLAY").ok().and_then(|name| match name.as_str() {
            "traffic" => Some(Overlay::Traffic),
            "pedestrians" => Some(Overlay::Pedestrians),
            "land-value" => Some(Overlay::LandValue),
            "zone" => Some(Overlay::Zone),
            "access" => Some(Overlay::RoadAccess),
            "flood" => Some(Overlay::FloodRisk),
            "fertile" => Some(Overlay::FertileLand),
            "ore" => Some(Overlay::Ore),
            "oil" => Some(Overlay::Oil),
            "groundwater" => Some(Overlay::Groundwater),
            "electricity" => Some(Overlay::Electricity),
            "water" => Some(Overlay::Water),
            "sewage" => Some(Overlay::Sewage),
            "garbage" => Some(Overlay::Garbage),
            "health" => Some(Overlay::Health),
            "crime" => Some(Overlay::Crime),
            "fire" => Some(Overlay::Fire),
            "education" | "school" => Some(Overlay::Education),
            "noise" => Some(Overlay::Noise),
            "pollution" | "air" => Some(Overlay::Pollution),
            "ground" => Some(Overlay::GroundPollution),
            "transit" | "bus" => Some(Overlay::Transit),
            _ => None,
        });
        let mut tools = Tools { overlay, ..Tools::default() };
        // `CITYMAYOR_TOOL=land` : outil d'achat en main (captures).
        if std::env::var("CITYMAYOR_TOOL").is_ok_and(|t| t == "land") {
            tools.controller.set_tool(Tool::Land);
        }
        // `CITYMAYOR_PANEL=alerts` : panneau des alertes ouvert (captures).
        tools.alerts_open = std::env::var("CITYMAYOR_PANEL").is_ok_and(|p| p == "alerts");
        // `CITYMAYOR_BUDGET=1` : panneau du budget ouvert (avec une fiche).
        tools.budget_open = std::env::var_os("CITYMAYOR_BUDGET").is_some();
        tools.open = match std::env::var("CITYMAYOR_MENU").as_deref() {
            Ok("services") => Some(Category::Services),
            Ok("roads") => Some(Category::Roads),
            Ok("transport") => Some(Category::Transport),
            _ => None,
        };
        // `CITYMAYOR_PANEL=lines` : panneau des lignes ouvert (et la fiche
        // de la première ligne, voir `refresh_alerts`).
        tools.lines_open = std::env::var("CITYMAYOR_PANEL").is_ok_and(|p| p == "lines" || p == "train-line");
        // `CITYMAYOR_TOOL=bus-line` (ou `bus-stop`) : outil en main.
        match std::env::var("CITYMAYOR_TOOL").as_deref() {
            Ok("bus-line") => tools.controller.set_tool(Tool::BusLine),
            Ok("bus-stop") => tools.controller.set_tool(Tool::BusStop),
            Ok("taxi-stand") => tools.controller.set_tool(Tool::TaxiStand),
            Ok("tram-tracks") => tools.controller.set_tool(Tool::TramTracks),
            Ok("tram-stop") => tools.controller.set_tool(Tool::TramStop),
            Ok("ferry-pier") => tools.controller.set_tool(Tool::FerryPier),
            Ok("rail") => tools.controller.set_tool(Tool::Rail { elevated: false }),
            Ok("viaduct") => tools.controller.set_tool(Tool::Rail { elevated: true }),
            Ok("metro") => tools.controller.set_tool(Tool::Metro { level: TrackLevel::Underground }),
            Ok("metro-ground") => tools.controller.set_tool(Tool::Metro { level: TrackLevel::Ground }),
            Ok("metro-viaduct") => tools.controller.set_tool(Tool::Metro { level: TrackLevel::Elevated }),
            _ => {}
        }
        // `CITYMAYOR_PANEL=progression` : panneau des paliers ouvert.
        tools.progression_open = std::env::var("CITYMAYOR_PANEL").is_ok_and(|p| p == "progression");
        // `CITYMAYOR_PANEL=development` : arbre de développement ouvert.
        tools.development_open = std::env::var("CITYMAYOR_PANEL").is_ok_and(|p| p == "development" || p == "progression");
        app.insert_resource(tools);
        app.insert_resource(ToolTest::from_env());
        app.insert_resource(ModuleTest { active: std::env::var_os("CITYMAYOR_MODULETEST").is_some(), ..default() });
        // `CITYMAYOR_BANNER=2` : bandeau du palier 2 affiché en permanence ;
        // `CITYMAYOR_MENU=services` (ou `roads`) : sous-menu ouvert (captures).
        let banner = std::env::var("CITYMAYOR_BANNER").ok().and_then(|m| m.parse::<u8>().ok()).filter(|m| usize::from(*m) < sim_core::progression::MILESTONES);
        app.insert_resource(MilestoneBanner { shown: banner.map(|m| (m, sim_core::progression::MILESTONE_REWARD_CENTS[usize::from(m)], f32::NEG_INFINITY)) });
        // Diagnostic de performance (`CITYMAYOR_DISABLE=hud`).
        if std::env::var("CITYMAYOR_DISABLE").is_ok_and(|list| list.split(',').any(|f| f.trim() == "hud")) {
            return;
        }
        app.add_systems(PostUpdate, dress_glass);
        app.add_systems(OnEnter(crate::screens::AppState::InGame), (setup_hud, grant_tour_xp)).add_systems(
            Update,
            (
                hud_hover,
                hud_buttons,
                hud_keys,
                tool_input,
                tool_test,
                (update_ghost, update_guides),
                update_stats,
                update_feed,
                update_tooltip,
                refresh_alerts,
                (update_panels, style_panels).chain(),
                update_line_controls,
                ((module_test, update_module_controls, update_module_ghost).chain(), update_conflict),
                update_line_ribbons,
                update_progression,
                (update_development, progress_page::update_page, progress_page::scroll_page).chain(),
                update_alert_badge,
                (update_overlay, update_contours, update_land),
                problem_icons,
                crate::flames::fire_effects,
            )
                .chain()
                .run_if(in_state(crate::screens::AppState::InGame)),
        );
    }
}

impl Tools {
    /// Vue souterraine (métro) : outil du métro en main, station ou ligne
    /// de métro inspectée.
    #[must_use]
    pub fn underground_view(&self, world: &World) -> bool {
        matches!(self.controller.tool, Tool::Metro { .. })
            || match self.selected {
                Some(Selected::Service(id)) => world.services().iter().any(|s| s.id == id && s.kind == ServiceKind::SubwayStation),
                Some(Selected::BusLine(id)) => world.transit().is_some_and(|t| t.lines().iter().any(|l| l.id == id && l.metro)),
                _ => false,
            }
    }
}

/// Outil courant.
#[derive(Resource, Debug)]
pub struct Tools {
    pub controller: ToolController,
    /// Catégorie dont le sous-menu est ouvert.
    open: Option<Category>,
    /// Paramètres mémorisés de chaque outil.
    road: usize,
    road_mode: RoadMode,
    /// Taille du rond-point : indice de `ROUNDABOUT_RADII_M`, ou au-delà
    /// le rayon libre ; voies de l'anneau ; îlot (règles 42).
    roundabout: usize,
    roundabout_lanes: u8,
    roundabout_island: sim_core::RoundaboutIsland,
    /// Point au sol sous le curseur (m, plan de la carte).
    cursor: Option<[f32; 2]>,
    ghost: Option<Ghost>,
    /// Vue d'information affichée sur le sol.
    overlay: Option<Overlay>,
    /// Terrassement : outil, indices de rayon et de force, courbes de niveau.
    /// Famille de services affichée dans le sous-menu.
    service_group: ServiceGroup,
    /// Famille de routes affichée dans le menu des routes.
    road_family: sim_core::RoadFamily,
    brush: BrushKind,
    brush_size: usize,
    paint: Option<Surface>,
    paint_size: usize,
    /// Zonage : zone choisie, et rayon du pinceau (`None` : polygone).
    zone: ZoneType,
    zone_brush: Option<usize>,
    brush_strength: usize,
    contours: bool,
    budget_open: bool,
    alerts_open: bool,
    progression_open: bool,
    /// Page de progression (paliers et arbre) ouverte.
    development_open: bool,
    /// Palier montré dans la fiche de la page (`None` : le prochain).
    viewed_milestone: Option<u8>,
    /// Panneau des lignes de bus.
    lines_open: bool,
    /// Alerte montrée en dernier par « Show next ».
    alert_cursor: usize,
    /// Bâtiment ou route dont le panneau d'infos est ouvert.
    selected: Option<Selected>,
    /// Position du curseur à l'appui du bouton gauche (clic ou glisser ?).
    press_at: Option<Vec2>,
    /// Choix proposé au joueur : démolir ce qui gêne, ou annuler (lot A5c).
    conflict: Option<Conflict>,
}

/// Une route sur une extension, ou une extension sur des routes et des
/// bâtiments : ce que le panneau propose de démolir, et la suite.
#[derive(Clone, Debug, PartialEq)]
struct Conflict {
    reason: ConflictReason,
    /// Démolitions, puis la construction voulue.
    commands: Vec<Command>,
}

#[derive(Clone, Debug, PartialEq)]
enum ConflictReason {
    /// La route passe sur ces extensions (service, module).
    Road(Vec<(u32, sim_core::ServiceModule)>),
    /// L'extension veut le fond de son service : routes et bâtiments.
    Extension { kind: ServiceKind, module: sim_core::ServiceModule, roads: usize, buildings: usize },
}

impl Conflict {
    /// Démolir les extensions, puis poser la route.
    fn road(c: city_ui::tools::RoadConflict) -> Self {
        let mut commands: Vec<Command> = c.extensions.iter().map(|&(service, module)| Command::RemoveModule { service, module }).collect();
        commands.push(c.command);
        Self { reason: ConflictReason::Road(c.extensions), commands }
    }

    /// Démolir routes et bâtiments au fond, puis poser l'extension.
    fn extension(world: &World, service: &sim_core::Service, module: sim_core::ServiceModule) -> Option<Self> {
        let obstacles = world.extension_obstacles(service, module)?;
        let width = world.zoning().width();
        let mut commands: Vec<Command> = obstacles.roads.iter().map(|&segment| Command::BulldozeRoad { segment }).collect();
        commands.extend(obstacles.buildings.iter().map(|tile| {
            let (x, y) = (tile.raw() % width, tile.raw() / width);
            Command::BulldozeRect { rect: sim_core::Rect::new(x, y, x, y) }
        }));
        commands.push(Command::BuildModule { service: service.id, module });
        let reason = ConflictReason::Extension { kind: service.kind, module, roads: obstacles.roads.len(), buildings: obstacles.buildings.len() };
        Some(Self { reason, commands })
    }

    fn text(&self, world: &World, texts: &Texts) -> String {
        match &self.reason {
            ConflictReason::Road(extensions) => {
                let names: Vec<String> = extensions
                    .iter()
                    .filter_map(|&(id, module)| {
                        let kind = world.services().iter().find(|s| s.id == id)?.kind;
                        Some(format!("{} ({})", texts.text(module.message_key()), texts.text(kind.message_key())))
                    })
                    .collect();
                let refund: i64 = extensions.iter().filter_map(|&(id, module)| world.module_refund_cents(id, module)).sum();
                texts.format("conflict-road", &[("extensions", Arg::from(names.join(", "))), ("refund", Arg::from(text::money(texts, refund)))])
            }
            ConflictReason::Extension { kind, module, roads, buildings } => texts.format(
                "conflict-extension",
                &[
                    ("module", Arg::from(texts.text(module.message_key()))),
                    ("service", Arg::from(texts.text(kind.message_key()))),
                    ("roads", Arg::from(*roads as i64)),
                    ("buildings", Arg::from(*buildings as i64)),
                ],
            ),
        }
    }
}

/// Panneau de conflit (lot A5c) et son texte.
#[derive(Component)]
struct ConflictPanel;

#[derive(Component)]
struct ConflictText;

impl Default for Tools {
    fn default() -> Self {
        Self {
            controller: ToolController::default(),
            open: None,
            road: 0,
            road_mode: RoadMode::Straight,
            roundabout: 2,
            roundabout_lanes: 1,
            roundabout_island: sim_core::RoundaboutIsland::Lawn,
            cursor: None,
            ghost: None,
            overlay: None,
            service_group: ServiceGroup::Education,
            road_family: sim_core::RoadFamily::Streets,
            brush: BrushKind::Raise,
            brush_size: 1,
            paint: Some(Surface::Gravel),
            paint_size: 0,
            zone: ZoneType::Residential,
            zone_brush: None,
            brush_strength: 1,
            contours: true,
            budget_open: false,
            alerts_open: false,
            progression_open: false,
            development_open: false,
            viewed_milestone: None,
            lines_open: false,
            alert_cursor: 0,
            selected: None,
            press_at: None,
            conflict: None,
        }
    }
}

/// Objet inspecté.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Selected {
    Building(TileId),
    Road(SegmentId),
    Service(u32),
    Line(u32),
    BusStop(u32),
    BusLine(u32),
}

/// Panneaux à lignes « libellé — valeur ».
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum PanelKind {
    Budget,
    Info,
    Alerts,
    Progression,
    /// Lignes de bus (règles 15 et plus).
    Lines,
}

/// Réglages de la ligne inspectée.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LineChange {
    Buses(i8),
    Fare(i8),
    Color,
    Articulated,
    Remove,
}

/// Boutons de réglage d'une ligne, dans sa fiche.
#[derive(Component)]
struct LineControls;

/// Réglages des taxis (fiche d'un dépôt de taxis) et des cars (fiche d'une
/// gare routière).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TaxiChange {
    Fare(i8),
    Departures(i8),
    CoachFare(i8),
}

#[derive(Component)]
struct TaxiControls;

#[derive(Component)]
struct CoachControls;

/// Boutons des modules, dans la fiche d'un service.
#[derive(Component)]
struct ModuleControls;

/// Bloc des paliers dans la barre du haut (caché sans paliers).
#[derive(Component)]
struct ProgressionBlock;

/// Jauge des points vers le palier suivant.
#[derive(Component)]
struct XpFill;

/// Déblocages du palier suivant, sous les lignes du panneau.
#[derive(Component)]
struct ProgressionUnlocks;

/// Bouton de l'arbre dans la barre du haut (caché sans arbre).
#[derive(Component)]
struct DevelopmentBlock;

/// Panneau de l'arbre de développement.
#[derive(Component)]
struct DevelopmentPanel;

/// Points restants, en tête de l'arbre.
#[derive(Component)]
struct DevelopmentPoints;

/// Bandeau d'un palier atteint.
#[derive(Component)]
struct Banner;

/// Texte du bandeau : 0 titre, 1 déblocages.
#[derive(Component)]
struct BannerText(usize);

/// Dernier palier atteint, et depuis combien de temps (s).
#[derive(Resource, Default, Debug)]
pub struct MilestoneBanner {
    shown: Option<(u8, i64, f32)>,
}

impl MilestoneBanner {
    /// Montre le bandeau du palier `milestone` (prime en centimes).
    pub fn show(&mut self, milestone: u8, reward_cents: i64) {
        self.shown = Some((milestone, reward_cents, 0.0));
    }
}

/// Durée du bandeau (s).
const BANNER_SECONDS: f32 = 9.0;

/// Alertes de la ville, relevées toutes les [`ALERT_REFRESH_TICKS`].
#[derive(Resource, Default)]
pub(crate) struct AlertBoard {
    at_tick: Option<u64>,
    alerts: Vec<sim_core::Alert>,
    troubled: Vec<(TileId, sim_core::Problems)>,
    /// Services sans courant : indice, position (m).
    services: Vec<[f32; 2]>,
}

/// Intervalle entre deux relevés des alertes (ticks : 1 s de jeu).
const ALERT_REFRESH_TICKS: u64 = 20;

/// Nombre d'alertes à côté du bouton.
#[derive(Component)]
struct AlertBadge;

/// Lignes par panneau.
const PANEL_ROWS: usize = 28;

#[derive(Component)]
struct PanelRoot(PanelKind);

#[derive(Component)]
struct PanelTitle(PanelKind);

#[derive(Component)]
struct PanelRow(PanelKind, usize);

#[derive(Component)]
struct RowLabel(PanelKind, usize);

#[derive(Component)]
struct RowValue(PanelKind, usize);

#[derive(Component)]
struct TaxValue(usize);

#[derive(Component)]
struct Legend;

#[derive(Component)]
struct LegendText(usize);

#[derive(Component)]
struct LegendSwatch(usize);

#[derive(Component)]
struct OverlayMesh;

/// Rubans des lignes de bus (vue des transports).
#[derive(Component)]
struct LineRibbons;

/// Limites du territoire et parcelles à vendre.
#[derive(Component)]
struct LandMesh;

/// Courbes de niveau posées sur le relief.
#[derive(Component)]
struct ContourMesh;

/// Le curseur est-il sur un panneau (le clic n'atteint pas le monde) ?
#[derive(Resource, Default, Debug)]
pub struct PointerOverHud(pub bool);

/// Messages récents (texte, âge en secondes, erreur ?).
#[derive(Resource, Default, Debug)]
pub struct Feed {
    items: VecDeque<(String, f32, bool)>,
}

impl Feed {
    pub fn push(&mut self, text: String, error: bool) {
        self.items.push_front((text, 0.0, error));
        self.items.truncate(5);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Category {
    Roads,
    Roundabout,
    Zoning,
    Bulldoze,
    Terrain,
    Land,
    Dam,
    PowerLine,
    Services,
    Paint,
    InfoViews,
    /// Arrêts et lignes de bus.
    Transport,
}

impl Category {
    /// Outil d'un bouton sans sous-menu.
    const fn direct_tool(self) -> Option<Tool> {
        match self {
            Self::Bulldoze => Some(Tool::Bulldoze),
            Self::Land => Some(Tool::Land),
            Self::Dam => Some(Tool::Dam),
            Self::PowerLine => Some(Tool::PowerLine),
            _ => None,
        }
    }
}

/// Accroches réglables de l'outil de route.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SnapKind {
    Angle,
    Length,
    Align,
    Grid,
}

impl SnapKind {
    const ALL: [Self; 4] = [Self::Angle, Self::Length, Self::Align, Self::Grid];

    fn flag(self, snaps: &mut city_ui::tools::Snaps) -> &mut bool {
        match self {
            Self::Angle => &mut snaps.angle,
            Self::Length => &mut snaps.length,
            Self::Align => &mut snaps.align,
            Self::Grid => &mut snaps.grid,
        }
    }

    const fn message_key(self) -> &'static str {
        match self {
            Self::Angle => "tool-snap-angle",
            Self::Length => "tool-snap-length",
            Self::Align => "tool-snap-align",
            Self::Grid => "tool-snap-grid",
        }
    }

    const fn icon(self) -> &'static str {
        match self {
            Self::Angle => "snap_angle",
            Self::Length => "snap_length",
            Self::Align => "snap_align",
            Self::Grid => "snap_grid",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Speed(u8),
    Category(Category),
    Road(usize),
    /// Mode de l'outil de route.
    RoadMode(RoadMode),
    /// Écart du quadrillage et de la parallèle (indice de `SPACINGS_M`).
    Spacing(usize),
    /// Accroche du tracé de route, activée ou coupée au clic.
    Snap(SnapKind),
    /// Hauteur voulue des routes : un pas plus haut (`+1`) ou plus bas.
    Raise(i32),
    /// Échangeur d'autoroute (règles 30).
    Interchange(InterchangeKind),
    /// Réglage de carrefour (règles 34) ; `None` : passages piétons.
    Junction(city_ui::tools::JunctionEdit),
    /// Famille de routes montrée dans le menu (règles 32 : catalogue).
    RoadFamily(sim_core::RoadFamily),
    /// Taille du rond-point (au-delà des tailles proposées : rayon libre).
    Roundabout(usize),
    /// Voies de l'anneau (1 à 3).
    RoundaboutLanes(u8),
    RoundaboutIsland(sim_core::RoundaboutIsland),
    Zone(ZoneType),
    ServiceGroup(ServiceGroup),
    Service(ServiceKind),
    Brush(BrushKind),
    Paint(Option<Surface>),
    PaintSize(usize),
    /// Zonage : polygone (`None`) ou pinceau.
    ZoneShape(Option<usize>),
    BrushSize(usize),
    BrushStrength(usize),
    Contours,
    Undo,
    Overlay(Option<Overlay>),
    ToggleBudget,
    ToggleAlerts,
    /// Centre la caméra sur le bâtiment de l'alerte suivante.
    NextAlert,
    /// Taux (0 : habitants, 1 : entreprises), variation en points.
    Tax(usize, i8),
    ToggleProgression,
    ToggleDevelopment,
    /// Achète un nœud de l'arbre de développement.
    Develop(ServiceKind),
    /// Montre un palier dans la fiche de la page de progression.
    ViewMilestone(u8),
    /// Achète une amélioration de l'arbre.
    Upgrade(sim_core::progression::Upgrade),
    CloseInfo,
    BusStopTool,
    BusLineTool,
    ToggleLines,
    /// Ligne suivante (+1) ou précédente (−1) du panneau.
    LineStep(i8),
    Line(LineChange),
    /// Module du service inspecté : construire (`true`) ou démolir.
    Module(sim_core::ServiceModule, bool),
    /// Panneau de conflit d'une extension : démolir et construire (`true`)
    /// ou annuler.
    Conflict(bool),
    TaxiStandTool,
    Taxi(TaxiChange),
    TramTracksTool,
    TramStopTool,
    FerryPierTool,
    /// Voie ferrée ; `true` : en viaduc.
    RailTool(bool),
    /// Voie de métro, au niveau donné.
    MetroTool(TrackLevel),
}

/// Icône de l'en-tête d'un panneau.
#[derive(Component, Clone, Copy, Debug)]
struct PanelIcon(PanelKind);

/// Icône d'une ligne de panneau (alertes).
#[derive(Component, Clone, Copy, Debug)]
struct RowIcon(PanelKind, usize);

/// Icône d'une alerte.
const fn alert_icon(kind: sim_core::AlertKind) -> &'static str {
    use sim_core::{AlertKind as A, Problem as P};
    match kind {
        A::Problem(P::NoPower) | A::PowerShortage { .. } => "electricity",
        A::Problem(P::NoWater | P::PollutedWater) | A::WaterShortage { .. } => "water",
        A::Problem(P::NoSewage) | A::SewageOverflow { .. } => "sewage",
        A::Problem(P::Garbage) | A::LandfillFull { .. } => "garbage",
        A::Problem(P::Sick | P::Mourning) | A::CemeteryFull { .. } => "health",
        A::Problem(P::Crime) | A::JailsFull { .. } => "police",
        A::Problem(P::Burning) => "fire",
        A::Problem(P::NoSchool) => "education",
        A::Problem(P::Pollution) => "pollution",
        A::Deficit { .. } => "budget",
        A::LinesDown { .. } => "power_line",
        A::LinesFull { .. } => "bus_line",
        A::TaxisShort { .. } => "taxi",
        A::CoachesNoExit { .. } => "transport_group",
    }
}

/// Jauge d'une ligne de panneau (valeurs en pourcentage) et son remplissage.
#[derive(Component, Clone, Copy, Debug)]
struct RowGauge(PanelKind, usize);
#[derive(Component, Clone, Copy, Debug)]
struct RowGaugeFill(PanelKind, usize);

/// Budget : texte « recettes · dépenses » et part des recettes.
#[derive(Component, Debug)]
struct BudgetBalance;
#[derive(Component, Debug)]
struct BudgetIncome;

/// Allure d'une valeur de panneau.
#[derive(Clone, Copy, Debug, PartialEq)]
enum RowLook {
    /// Ligne sans valeur : intertitre.
    Header,
    Percent(f32),
    Good,
    Bad,
    Plain,
}

fn row_look(value: &str, texts: &Texts) -> RowLook {
    let value = value.trim();
    if value.is_empty() {
        return RowLook::Header;
    }
    if let Some(number) = value.strip_suffix('%').and_then(|v| v.trim().parse::<f32>().ok()) {
        return RowLook::Percent((number / 100.0).clamp(0.0, 1.0));
    }
    // « 264 of 500 patients/day » : une jauge aussi.
    let of = format!(" {} ", texts.text("info-of").trim());
    if let Some((a, b)) = value.split_once(of.as_str()) {
        let number = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>().parse::<f32>().ok();
        let left = a.split_whitespace().last().and_then(number);
        let right = b.split_whitespace().next().and_then(number);
        if let (Some(a), Some(b)) = (left, right) {
            if b > 0.0 {
                return RowLook::Percent((a / b).clamp(0.0, 1.0));
            }
        }
    }
    if value == texts.text("info-yes") || value.starts_with('+') {
        return RowLook::Good;
    }
    if value == texts.text("info-no") || value.starts_with('−') {
        return RowLook::Bad;
    }
    RowLook::Plain
}

/// Montant signé d'une ligne de budget (`+1,200` → 1200), en unités.
fn signed_amount(value: &str) -> Option<i64> {
    let sign = if value.starts_with('+') {
        1
    } else if value.starts_with('−') {
        -1
    } else {
        return None;
    };
    let digits: String = value.chars().filter(char::is_ascii_digit).collect();
    digits.parse::<i64>().ok().map(|v| v * sign)
}

/// Icône de l'en-tête d'un panneau.
fn panel_icon(kind: PanelKind, tools: &Tools, world: &World) -> &'static str {
    match kind {
        PanelKind::Budget => "budget",
        PanelKind::Alerts => "alerts",
        PanelKind::Progression => "milestone",
        PanelKind::Lines => "lines",
        PanelKind::Info => match tools.selected {
            Some(Selected::Building(tile)) => match world.zoning().get(tile) {
                Some(ZoneType::Commercial) => "zone_commercial",
                Some(ZoneType::Industrial) => "zone_industrial",
                _ => "zone_residential",
            },
            Some(Selected::Service(id)) => world.services().iter().find(|s| s.id == id).map_or("services", |s| group_icon(s.kind.group())),
            Some(Selected::Road(_)) => "roads",
            Some(Selected::Line(_)) => "power_line",
            Some(Selected::BusLine(_)) => "bus_line",
            Some(Selected::BusStop(_)) => "bus_stop",
            None => "info_views",
        },
    }
}

/// Mise en forme des panneaux d'après leur contenu : icône d'en-tête,
/// intertitres, jauges, couleurs des valeurs, bilan du budget.
#[allow(clippy::type_complexity, clippy::too_many_arguments)] // système Bevy
fn style_panels(
    tools: Res<Tools>,
    sim: Res<Sim>,
    texts: Res<Texts>,
    mut values: Query<(&RowValue, &Text, &mut TextColor), (Without<RowLabel>, Without<BudgetBalance>)>,
    mut labels: Query<
        (&RowLabel, &Text, &mut TextColor, &mut TextFont, &mut Node),
        (Without<RowValue>, Without<RowGauge>, Without<RowGaugeFill>, Without<BudgetIncome>, Without<RowIcon>),
    >,
    mut gauges: Query<(&RowGauge, &mut Node), (Without<RowLabel>, Without<RowGaugeFill>, Without<BudgetIncome>, Without<RowIcon>)>,
    mut fills: Query<(&RowGaugeFill, &mut Node), (Without<RowLabel>, Without<RowGauge>, Without<BudgetIncome>, Without<RowIcon>)>,
    mut icons: Query<(&PanelIcon, &mut ImageNode), Without<RowIcon>>,
    mut balance: Query<&mut Text, (With<BudgetBalance>, Without<RowValue>, Without<RowLabel>)>,
    mut income: Query<&mut Node, (With<BudgetIncome>, Without<RowLabel>, Without<RowGauge>, Without<RowGaugeFill>, Without<RowIcon>)>,
    mut row_icons: Query<
        (&RowIcon, &mut ImageNode, &mut Node),
        (Without<PanelIcon>, Without<RowLabel>, Without<RowGauge>, Without<RowGaugeFill>, Without<BudgetIncome>),
    >,
    board: Res<AlertBoard>,
) {
    for (icon, mut image, mut node) in &mut row_icons {
        let alert = (icon.0 == PanelKind::Alerts).then(|| board.alerts.get(icon.1)).flatten();
        let display = if alert.is_some() { Display::Flex } else { Display::None };
        if node.display != display {
            node.display = display;
        }
        if let Some(alert) = alert {
            let wanted = crate::icons::image(alert_icon(alert.kind), image.color);
            if image.rect != wanted.rect {
                image.rect = wanted.rect;
            }
        }
    }
    let world = &sim.world;
    let mut looks = std::collections::HashMap::new();
    let (mut earned, mut spent) = (0i64, 0i64);
    let summary = [texts.text("budget-net"), texts.text("budget-last-month")];
    let budget_labels: std::collections::HashMap<usize, String> =
        labels.iter().filter(|(l, ..)| l.0 == PanelKind::Budget).map(|(l, text, ..)| (l.1, text.0.clone())).collect();
    for (value, text, mut color) in &mut values {
        let look = row_look(&text.0, &texts);
        looks.insert((value.0, value.1), look);
        let wanted = match look {
            RowLook::Good => Color::srgb(0.45, 0.88, 0.55),
            RowLook::Bad => Color::srgb(1.0, 0.5, 0.45),
            _ => TEXT,
        };
        if color.0 != wanted {
            color.0 = wanted;
        }
        if value.0 == PanelKind::Budget && !budget_labels.get(&value.1).is_some_and(|l| summary.contains(l)) {
            match signed_amount(&text.0) {
                Some(v) if v > 0 => earned += v,
                Some(v) => spent -= v,
                None => {}
            }
        }
    }
    for (label, _, mut color, mut font, mut node) in &mut labels {
        let header = looks.get(&(label.0, label.1)) == Some(&RowLook::Header);
        let (wanted, size, weight, top) = if header { (ACCENT, 11.0, 800, 8.0) } else { (TEXT_DIM, 13.0, 500, 0.0) };
        if color.0 != wanted {
            color.0 = wanted;
        }
        if font.font_size != FontSize::Px(size) {
            font.font_size = FontSize::Px(size);
            font.weight = FontWeight(weight);
        }
        if node.margin.top != Val::Px(top) {
            node.margin.top = Val::Px(top);
        }
    }
    for (gauge, mut node) in &mut gauges {
        let display = if matches!(looks.get(&(gauge.0, gauge.1)), Some(RowLook::Percent(_))) { Display::Flex } else { Display::None };
        if node.display != display {
            node.display = display;
        }
    }
    for (fill, mut node) in &mut fills {
        if let Some(RowLook::Percent(share)) = looks.get(&(fill.0, fill.1)) {
            let width = Val::Percent(share * 100.0);
            if node.width != width {
                node.width = width;
            }
        }
    }
    for (icon, mut image) in &mut icons {
        let wanted = crate::icons::image(panel_icon(icon.0, &tools, world), Color::WHITE);
        if image.rect != wanted.rect {
            image.rect = wanted.rect;
        }
    }
    if tools.budget_open {
        let total = (earned + spent).max(1);
        let line = texts
            .format("budget-balance", &[("income", Arg::from(text::money(&texts, earned * 100))), ("expenses", Arg::from(text::money(&texts, spent * 100)))]);
        for mut text in &mut balance {
            if text.0 != line {
                text.0.clone_from(&line);
            }
        }
        for mut node in &mut income {
            node.width = Val::Percent(earned as f32 / total as f32 * 100.0);
        }
    }
}

/// Ligne d'aide des commandes (cachée sous la page de progression).
#[derive(Component, Debug)]
struct HelpLine;

/// Panneau en verre : dégradé, liseré et ombre posés par [`dress_glass`].
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct Glass;

/// Habille les panneaux [`Glass`] à leur création.
pub fn dress_glass(mut commands: Commands, mut added: Query<(Entity, &mut Node), Added<Glass>>) {
    for (entity, mut node) in &mut added {
        node.border = UiRect::all(Val::Px(1.0));
        commands.entity(entity).insert((
            BackgroundGradient::from(LinearGradient::to_bottom(vec![ColorStop::auto(PANEL_TOP), ColorStop::auto(PANEL)])),
            BorderColor::all(PANEL_EDGE),
            BoxShadow::new(Color::srgba(0.0, 0.02, 0.06, 0.55), Val::Px(0.0), Val::Px(6.0), Val::Px(0.0), Val::Px(18.0)),
        ));
    }
}

/// Icône d'un type de route.
fn road_icon(spec: RoadSpec) -> &'static str {
    match spec.class {
        sim_core::RoadClass::Gravel => "road_gravel",
        sim_core::RoadClass::Street if spec.is_one_way() => "road_one_way",
        sim_core::RoadClass::Street => "road_street",
        sim_core::RoadClass::Avenue => "road_avenue",
        sim_core::RoadClass::Boulevard => "road_boulevard",
        sim_core::RoadClass::Highway if spec == RoadSpec::HIGHWAY_RAMP => "road_ramp",
        sim_core::RoadClass::Highway => "road_highway",
    }
}

/// Icône d'un bouton, s'il en a une.
fn action_icon(action: Action) -> Option<&'static str> {
    use sim_core::metrics::Overlay as O;
    Some(match action {
        Action::Speed(0) => "pause",
        Action::Speed(1) => "play",
        Action::Speed(2) => "fast",
        Action::Speed(_) => "fastest",
        Action::Category(c) => category_icon(c),
        Action::Road(i) => RoadSpec::CATALOGUE.get(i).map_or("roads", |(_, spec)| road_icon(*spec)),
        Action::RoadFamily(f) => match f {
            sim_core::RoadFamily::Streets => "road_street",
            sim_core::RoadFamily::Avenues => "road_avenue",
            sim_core::RoadFamily::Boulevards => "road_boulevard",
            sim_core::RoadFamily::Highways => "road_highway",
        },
        Action::RoadMode(RoadMode::Straight) => "straight",
        Action::RoadMode(RoadMode::Curved) => "curved",
        Action::RoadMode(RoadMode::Continuous) => "continuous",
        Action::RoadMode(RoadMode::Grid) => "road_grid",
        Action::RoadMode(RoadMode::Parallel) => "parallel",
        Action::RoadMode(RoadMode::Replace) => "replace",
        Action::Spacing(_) => "snap_length",
        Action::Raise(1) => "raise",
        Action::Raise(_) => "lower",
        Action::Interchange(InterchangeKind::Cloverleaf) => "interchange_cloverleaf",
        Action::Interchange(InterchangeKind::Diamond) => "interchange_diamond",
        Action::Interchange(InterchangeKind::Parclo) => "interchange_parclo",
        Action::Junction(edit) => edit.icon(),
        Action::Snap(kind) => kind.icon(),
        Action::Roundabout(i) if i >= ROUNDABOUT_RADII_M.len() => "snap_length",
        Action::Roundabout(i) => {
            if i >= 2 {
                "roundabout_large"
            } else {
                "roundabout_small"
            }
        }
        Action::RoundaboutLanes(1) => "road_one_way",
        Action::RoundaboutLanes(2) => "road_avenue",
        Action::RoundaboutLanes(_) => "road_boulevard",
        Action::RoundaboutIsland(island) => {
            use sim_core::RoundaboutIsland as I;
            match island {
                I::Lawn => "meadow",
                I::Flowers => "parks",
                I::Trees => "forest",
                I::Fountain => "water",
                I::Monument => "administration",
                I::Mountable => "roundabout_small",
            }
        }
        Action::Zone(ZoneType::Residential) => "zone_residential",
        Action::Zone(ZoneType::Commercial) => "zone_commercial",
        Action::Zone(ZoneType::Industrial) => "zone_industrial",
        Action::Zone(_) => "zone_none",
        Action::ServiceGroup(g) => group_icon(g),
        Action::Service(k) | Action::Develop(k) => group_icon(k.group()),
        Action::Upgrade(u) => group_icon(u.service().group()),
        Action::Brush(BrushKind::Raise) => "raise",
        Action::Brush(BrushKind::Lower) => "lower",
        Action::Brush(BrushKind::Level) => "level",
        Action::Brush(BrushKind::Smooth) => "smooth",
        Action::Brush(BrushKind::Slope) => "slope",
        Action::Paint(Some(Surface::Meadow | Surface::DryGrass)) => "meadow",
        Action::Paint(Some(Surface::ForestFloor)) => "forest",
        Action::Paint(Some(Surface::Rock)) => "rock",
        Action::Paint(Some(Surface::Sand)) => "sand",
        Action::Paint(Some(Surface::Gravel)) => "road_gravel",
        Action::Paint(Some(_)) => "terrain",
        Action::Paint(None) => "paint",
        Action::BrushSize(_) | Action::PaintSize(_) | Action::ZoneShape(Some(_)) => "brush",
        Action::ZoneShape(None) => "polygon",
        Action::Contours => "contours",
        Action::Undo => "undo",
        Action::Overlay(None) => "overlay_off",
        Action::Overlay(Some(o)) => match o {
            O::Zone => "zoning",
            O::LandValue => "land_value",
            O::RoadAccess => "road_access",
            O::Population => "population",
            O::Traffic => "traffic",
            O::Pedestrians => "pedestrians",
            O::Noise => "noise",
            O::Pollution => "pollution",
            O::GroundPollution => "ground_pollution",
            O::ServiceCoverage => "coverage",
            O::Electricity => "electricity",
            O::Water => "water",
            O::Sewage => "sewage",
            O::Garbage => "garbage",
            O::Health => "health",
            O::Crime => "police",
            O::Fire => "fire",
            O::Education => "education",
            O::Transit => "transit_coverage",
            O::FloodRisk => "flood",
            O::FertileLand => "meadow",
            O::Ore => "rock",
            O::Oil => "ground_pollution",
            O::Groundwater => "water",
        },
        Action::ToggleBudget => "budget",
        Action::ToggleAlerts => "alerts",
        Action::NextAlert => "next",
        Action::Tax(_, d) => {
            if d < 0 {
                "minus"
            } else {
                "plus"
            }
        }
        Action::ToggleProgression | Action::ViewMilestone(_) => "milestone",
        Action::ToggleDevelopment => "development",
        Action::CloseInfo => "close",
        Action::BusStopTool => "bus_stop",
        Action::BusLineTool => "bus_line",
        Action::ToggleLines => "lines",
        Action::LineStep(d) => {
            if d < 0 {
                "previous"
            } else {
                "next"
            }
        }
        Action::TaxiStandTool => "taxi",
        Action::TramTracksTool => "tram",
        Action::TramStopTool => "tram_stop",
        Action::FerryPierTool => "ferry",
        Action::RailTool(false) => "rail",
        Action::RailTool(true) | Action::MetroTool(TrackLevel::Elevated) => "viaduct",
        Action::MetroTool(TrackLevel::Underground) => "metro",
        Action::MetroTool(TrackLevel::Ground) => "metro_ground",
        Action::Module(_, true) => "plus",
        Action::Module(_, false) | Action::Conflict(true) => "bulldoze",
        Action::Conflict(false) => return None,
        Action::Line(_) | Action::Taxi(_) | Action::BrushStrength(_) => return None,
    })
}

const fn category_icon(category: Category) -> &'static str {
    match category {
        Category::Roads => "roads",
        Category::Roundabout => "roundabout",
        Category::Zoning => "zoning",
        Category::Bulldoze => "bulldoze",
        Category::Terrain => "terrain",
        Category::Land => "land",
        Category::Dam => "dam",
        Category::PowerLine => "power_line",
        Category::Services => "services",
        Category::Paint => "paint",
        Category::InfoViews => "info_views",
        Category::Transport => "transport",
    }
}

const fn group_icon(group: ServiceGroup) -> &'static str {
    match group {
        ServiceGroup::Education => "education",
        ServiceGroup::Health => "health",
        ServiceGroup::Fire => "fire",
        ServiceGroup::Police => "police",
        ServiceGroup::Administration => "administration",
        ServiceGroup::Communications => "communications",
        ServiceGroup::Electricity => "electricity",
        ServiceGroup::Water => "water",
        ServiceGroup::Garbage => "garbage",
        ServiceGroup::Transport => "transport_group",
        ServiceGroup::Roads => "roads_group",
        ServiceGroup::Parks => "parks",
    }
}

#[derive(Component)]
struct HudButton {
    action: Action,
    hovered: bool,
}

/// Panneau qui intercepte la souris.
#[derive(Component)]
pub(crate) struct Blocker;

#[derive(Component)]
struct SubPanel(Category);

#[derive(Component, Clone, Copy)]
enum Stat {
    Population,
    Funds,
    Date,
    Weather,
    Milestone,
    DevelopmentPoints,
}

#[derive(Component)]
struct DemandFill(usize);

#[derive(Component)]
struct Tooltip;

#[derive(Component)]
struct FeedLine(usize);

#[derive(Component)]
struct GhostMesh;

/// Fantôme d'un module survolé dans la fiche d'un service.
#[derive(Component)]
struct ModuleGhost;

/// Guides d'accroche du tracé de route, en blanc franc au-dessus du fantôme.
#[derive(Component)]
struct GuideMesh;

/// Police de l'interface, chargée au démarrage (`screens`).
#[derive(Resource, Debug)]
pub(crate) struct HudFont(pub(crate) Handle<Font>);

#[derive(Resource)]
struct GhostMaterials {
    valid: Handle<StandardMaterial>,
    invalid: Handle<StandardMaterial>,
    bulldoze: Handle<StandardMaterial>,
    /// Couleur portée par les sommets.
    terrain: Handle<StandardMaterial>,
}

fn font(font: &HudFont, size: f32, weight: u16) -> TextFont {
    TextFont { font: FontSource::Handle(font.0.clone()), font_size: FontSize::Px(size), weight: FontWeight(weight), ..default() }
}

fn ghost_material(materials: &mut Assets<StandardMaterial>, rgb: [f32; 3]) -> Handle<StandardMaterial> {
    materials.add(StandardMaterial {
        base_color: Color::srgba(rgb[0], rgb[1], rgb[2], 0.5),
        emissive: LinearRgba::rgb(rgb[0] * 0.4, rgb[1] * 0.4, rgb[2] * 0.4),
        alpha_mode: AlphaMode::Blend,
        unlit: true,
        cull_mode: None,
        // Le fantôme passe devant les arbres et les toits : on doit voir ce
        // qu'on construit, même sous la canopée.
        depth_bias: 1.0e9,
        ..default()
    })
}

#[allow(clippy::too_many_lines)]
fn setup_hud(
    mut commands: Commands,
    hud_font: Res<HudFont>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    texts: Res<Texts>,
    sim: Res<Sim>,
) {
    let hud_font = HudFont(hud_font.0.clone());
    let t = |key: &str| texts.text(key);

    // --- fantômes de construction
    commands.insert_resource(GhostMaterials {
        valid: ghost_material(&mut materials, [0.3, 0.95, 0.5]),
        invalid: ghost_material(&mut materials, [1.0, 0.3, 0.25]),
        bulldoze: ghost_material(&mut materials, [1.0, 0.25, 0.2]),
        terrain: materials.add(StandardMaterial {
            base_color: Color::WHITE,
            alpha_mode: AlphaMode::Blend,
            unlit: true,
            cull_mode: None,
            depth_bias: 1.0e9,
            ..default()
        }),
    });
    commands.spawn((
        ModuleGhost,
        Mesh3d(meshes.add(Mesh::new(bevy::mesh::PrimitiveTopology::TriangleList, RenderAssetUsages::default()))),
        MeshMaterial3d(materials.add(StandardMaterial::default())),
        Transform::default(),
        Visibility::Hidden,
        NoFrustumCulling,
        bevy::light::NotShadowCaster,
    ));
    commands.spawn((
        GhostMesh,
        Mesh3d(meshes.add(Mesh::new(bevy::mesh::PrimitiveTopology::TriangleList, RenderAssetUsages::default()))),
        MeshMaterial3d(materials.add(StandardMaterial::default())),
        Transform::default(),
        Visibility::Hidden,
        NoFrustumCulling,
        bevy::light::NotShadowCaster,
    ));
    commands.spawn((
        GuideMesh,
        Mesh3d(meshes.add(Mesh::new(bevy::mesh::PrimitiveTopology::TriangleList, RenderAssetUsages::default()))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgba(1.0, 1.0, 1.0, 0.9),
            alpha_mode: AlphaMode::Blend,
            unlit: true,
            cull_mode: None,
            depth_bias: 2.0e9,
            ..default()
        })),
        Transform::default(),
        Visibility::Hidden,
        NoFrustumCulling,
        bevy::light::NotShadowCaster,
    ));

    // --- barre du haut : statistiques, demande, vitesse
    let stat_block = |commands: &mut ChildSpawnerCommands, label: String, stat: Stat| {
        let icon = match stat {
            Stat::Population => "population",
            Stat::Funds => "funds",
            Stat::Date => "date",
            Stat::Weather => "weather",
            _ => "demand",
        };
        commands
            .spawn(Node {
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                column_gap: Val::Px(8.0),
                padding: UiRect::horizontal(Val::Px(11.0)),
                border: UiRect::left(Val::Px(1.0)),
                flex_shrink: 0.0,
                ..default()
            })
            .insert(BorderColor::all(PANEL_EDGE))
            .with_children(|c| {
                c.spawn(crate::icons::bundle(icon, 24.0, ACCENT));
                c.spawn(Node { flex_direction: FlexDirection::Column, ..default() }).with_children(|c| {
                    c.spawn((Text::new(label.to_uppercase()), font(&hud_font, 9.5, 700), TextColor(TEXT_DIM), TextLayout::no_wrap()));
                    c.spawn((Text::new("—"), font(&hud_font, 15.5, 700), TextColor(TEXT), TextLayout::no_wrap(), stat));
                });
            });
    };
    commands
        .spawn((
            Blocker,
            Node {
                position_type: PositionType::Absolute,
                top: Val::Px(8.0),
                left: Val::Px(10.0),
                right: Val::Px(10.0),
                height: Val::Px(60.0),
                padding: UiRect::axes(Val::Px(16.0), Val::Px(6.0)),
                flex_direction: FlexDirection::Row,
                justify_content: JustifyContent::SpaceBetween,
                align_items: AlignItems::Center,
                border_radius: BorderRadius::all(Val::Px(14.0)),
                ..default()
            },
            Glass,
        ))
        .with_children(|bar| {
            // Marque : losange bleu et nom.
            bar.spawn(Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, column_gap: Val::Px(10.0), ..default() }).with_children(
                |brand| {
                    brand
                        .spawn((
                            Node {
                                width: Val::Px(34.0),
                                height: Val::Px(34.0),
                                justify_content: JustifyContent::Center,
                                align_items: AlignItems::Center,
                                border_radius: BorderRadius::all(Val::Px(9.0)),
                                ..default()
                            },
                            BackgroundGradient::from(LinearGradient::to_bottom_right(vec![
                                ColorStop::auto(Color::srgb(0.35, 0.75, 1.0)),
                                ColorStop::auto(Color::srgb(0.12, 0.38, 0.85)),
                            ])),
                        ))
                        .with_children(|logo| {
                            logo.spawn(crate::icons::bundle("services", 22.0, Color::WHITE));
                        });
                },
            );
            bar.spawn(Node {
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                margin: UiRect { left: Val::Px(12.0), right: Val::Auto, ..default() },
                ..default()
            })
            .with_children(|stats| {
                stat_block(stats, t("hud-population"), Stat::Population);
                stat_block(stats, t("hud-funds"), Stat::Funds);
                stat_block(stats, t("hud-date"), Stat::Date);
                if sim.world.climate().is_some() {
                    stat_block(stats, t("hud-weather"), Stat::Weather);
                }
                // Arbre de développement : points disponibles ; un clic l'ouvre.
                stats
                    .spawn((
                        DevelopmentBlock,
                        HudButton { action: Action::ToggleDevelopment, hovered: false },
                        Node {
                            flex_direction: FlexDirection::Row,
                            align_items: AlignItems::Center,
                            column_gap: Val::Px(8.0),
                            margin: UiRect::horizontal(Val::Px(4.0)),
                            padding: UiRect::axes(Val::Px(10.0), Val::Px(4.0)),
                            border: UiRect::all(Val::Px(1.0)),
                            border_radius: BorderRadius::all(Val::Px(10.0)),
                            display: if sim.world.development_on() { Display::Flex } else { Display::None },
                            ..default()
                        },
                        BackgroundColor(BUTTON),
                        BorderColor::all(BUTTON_EDGE),
                    ))
                    .with_children(|c| {
                        c.spawn(crate::icons::bundle("development", 22.0, XP_COLOR));
                        c.spawn(Node { flex_direction: FlexDirection::Column, ..default() }).with_children(|c| {
                            c.spawn((Text::new(t("hud-development").to_uppercase()), font(&hud_font, 9.5, 700), TextColor(TEXT_DIM), TextLayout::no_wrap()));
                            c.spawn((Text::new("—"), font(&hud_font, 14.0, 700), TextColor(XP_COLOR), TextLayout::no_wrap(), Stat::DevelopmentPoints));
                        });
                    });
                // Paliers : nom et jauge des points ; un clic ouvre le détail.
                stats
                    .spawn((
                        ProgressionBlock,
                        HudButton { action: Action::ToggleProgression, hovered: false },
                        Node {
                            flex_direction: FlexDirection::Row,
                            align_items: AlignItems::Center,
                            column_gap: Val::Px(8.0),
                            margin: UiRect::horizontal(Val::Px(8.0)),
                            padding: UiRect::axes(Val::Px(10.0), Val::Px(4.0)),
                            border: UiRect::all(Val::Px(1.0)),
                            border_radius: BorderRadius::all(Val::Px(10.0)),
                            display: if sim.world.progression().is_some() { Display::Flex } else { Display::None },
                            ..default()
                        },
                        BackgroundColor(BUTTON),
                        BorderColor::all(BUTTON_EDGE),
                    ))
                    .with_children(|c| {
                        c.spawn(crate::icons::bundle("milestone", 22.0, ACCENT));
                        c.spawn(Node { flex_direction: FlexDirection::Column, ..default() }).with_children(|c| {
                            c.spawn((Text::new(t("hud-milestone").to_uppercase()), font(&hud_font, 9.5, 700), TextColor(TEXT_DIM), TextLayout::no_wrap()));
                            c.spawn((Text::new("—"), font(&hud_font, 14.0, 700), TextColor(TEXT), TextLayout::no_wrap(), Stat::Milestone));
                            c.spawn((
                                Node {
                                    width: Val::Px(130.0),
                                    height: Val::Px(4.0),
                                    margin: UiRect::top(Val::Px(3.0)),
                                    border_radius: BorderRadius::all(Val::Px(2.0)),
                                    ..default()
                                },
                                BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.12)),
                            ))
                            .with_children(|bar| {
                                bar.spawn((
                                    XpFill,
                                    Node { width: Val::Percent(0.0), height: Val::Percent(100.0), border_radius: BorderRadius::all(Val::Px(2.0)), ..default() },
                                    BackgroundGradient::from(LinearGradient::to_right(vec![ColorStop::auto(ACCENT), ColorStop::auto(XP_COLOR)])),
                                ));
                            });
                        });
                    });
                // Demande R / C / I : trois jauges verticales.
                stats
                    .spawn(Node {
                        flex_direction: FlexDirection::Column,
                        padding: UiRect::horizontal(Val::Px(14.0)),
                        border: UiRect::left(Val::Px(1.0)),
                        ..default()
                    })
                    .insert(BorderColor::all(PANEL_EDGE))
                    .with_children(|d| {
                        d.spawn((Text::new(t("hud-demand").to_uppercase()), font(&hud_font, 9.5, 700), TextColor(TEXT_DIM), TextLayout::no_wrap()));
                        d.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(6.0), align_items: AlignItems::End, ..default() })
                            .with_children(|row| {
                                let colors = [Color::srgb(0.35, 0.85, 0.4), Color::srgb(0.35, 0.6, 1.0), Color::srgb(1.0, 0.78, 0.25)];
                                let labels = ["hud-demand-residential", "hud-demand-commercial", "hud-demand-industrial"];
                                for i in 0..3 {
                                    row.spawn(Node { flex_direction: FlexDirection::Row, align_items: AlignItems::End, column_gap: Val::Px(3.0), ..default() })
                                        .with_children(|g| {
                                            g.spawn((Text::new(t(labels[i])), font(&hud_font, 11.0, 600), TextColor(TEXT_DIM)));
                                            g.spawn((
                                                Node {
                                                    width: Val::Px(9.0),
                                                    height: Val::Px(22.0),
                                                    align_items: AlignItems::End,
                                                    border_radius: BorderRadius::all(Val::Px(2.0)),
                                                    ..default()
                                                },
                                                BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.12)),
                                            ))
                                            .with_children(|bar| {
                                                bar.spawn((
                                                    DemandFill(i),
                                                    Node {
                                                        width: Val::Percent(100.0),
                                                        height: Val::Percent(0.0),
                                                        border_radius: BorderRadius::all(Val::Px(2.0)),
                                                        ..default()
                                                    },
                                                    BackgroundColor(colors[i]),
                                                ));
                                            });
                                        });
                                }
                            });
                    });
            });
            bar.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(6.0), ..default() }).with_children(|speeds| {
                spawn_button(speeds, &hud_font, t("hud-alerts"), Action::ToggleAlerts, 0.0);
                speeds.spawn((
                    AlertBadge,
                    Text::new(""),
                    font(&hud_font, 14.0, 700),
                    TextColor(Color::srgb(1.0, 0.55, 0.45)),
                    Node { align_self: AlignSelf::Center, min_width: Val::Px(18.0), ..default() },
                ));
                spawn_button(speeds, &hud_font, t("hud-budget"), Action::ToggleBudget, 0.0);
                speeds.spawn(Node { width: Val::Px(8.0), ..default() });
                for (speed, key) in [(0u8, "hud-speed-label-pause"), (1, "hud-speed-label-normal"), (2, "hud-speed-label-fast"), (3, "hud-speed-label-fastest")]
                {
                    spawn_button(speeds, &hud_font, t(key), Action::Speed(speed), 44.0);
                }
            });
        });

    // --- sous-menus (au-dessus de la barre d'outils)
    let sub = |commands: &mut Commands, category: Category, build: &dyn Fn(&mut ChildSpawnerCommands)| {
        commands
            .spawn(Node {
                position_type: PositionType::Absolute,
                bottom: Val::Px(112.0),
                left: Val::Px(0.0),
                width: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                ..default()
            })
            .with_children(|wrap| {
                wrap.spawn((
                    Blocker,
                    SubPanel(category),
                    Node {
                        display: Display::None,
                        flex_direction: FlexDirection::Row,
                        flex_wrap: FlexWrap::Wrap,
                        justify_content: JustifyContent::Center,
                        max_width: Val::Px(1180.0),
                        padding: UiRect::all(Val::Px(8.0)),
                        column_gap: Val::Px(6.0),
                        row_gap: Val::Px(6.0),
                        border_radius: BorderRadius::all(Val::Px(12.0)),
                        ..default()
                    },
                    Glass,
                ))
                .with_children(|panel| build(panel));
            });
    };
    sub(&mut commands, Category::Roads, &|p| {
        for mode in RoadMode::ALL {
            spawn_button(p, &hud_font, t(mode.message_key()), Action::RoadMode(mode), 0.0);
        }
        for (i, spacing) in SPACINGS_M.iter().enumerate() {
            spawn_button(p, &hud_font, texts.format("unit-meters", &[("value", Arg::from(*spacing))]), Action::Spacing(i), 0.0);
        }
        for kind in SnapKind::ALL {
            spawn_button(p, &hud_font, t(kind.message_key()), Action::Snap(kind), 0.0);
        }
        spawn_button(p, &hud_font, t("tool-raise"), Action::Raise(1), 0.0);
        spawn_button(p, &hud_font, t("tool-lower"), Action::Raise(-1), 0.0);
        for family in sim_core::RoadFamily::ALL {
            spawn_button(p, &hud_font, t(family.message_key()), Action::RoadFamily(family), 0.0);
        }
        // Retour à la ligne : les types de la famille choisie.
        p.spawn(Node { width: Val::Percent(100.0), height: Val::Px(0.0), ..default() });
        for (i, (key, _)) in RoadSpec::CATALOGUE.iter().enumerate() {
            spawn_button(p, &hud_font, t(key), Action::Road(i), 0.0);
        }
        for kind in InterchangeKind::ALL {
            spawn_button(p, &hud_font, t(kind.key()), Action::Interchange(kind), 0.0);
        }
        spawn_button(p, &hud_font, t("terrain-undo"), Action::Undo, 0.0);
    });
    sub(&mut commands, Category::Roundabout, &|p| {
        // Taille : diamètre proposé, ou libre (centre, puis bord).
        for (i, radius) in ROUNDABOUT_RADII_M.iter().enumerate() {
            let label = texts.format("tool-roundabout-size", &[("meters", Arg::from(*radius as u32 * 2))]);
            spawn_button(p, &hud_font, label, Action::Roundabout(i), 0.0);
        }
        spawn_button(p, &hud_font, t("tool-roundabout-free"), Action::Roundabout(ROUNDABOUT_RADII_M.len()), 0.0);
        for lanes in 1..=3u8 {
            let label = texts.format("tool-roundabout-lanes", &[("count", Arg::from(u32::from(lanes)))]);
            spawn_button(p, &hud_font, label, Action::RoundaboutLanes(lanes), 0.0);
        }
        // Retour à la ligne : l'îlot, puis le régime des carrefours.
        p.spawn(Node { width: Val::Percent(100.0), height: Val::Px(0.0), ..default() });
        for island in sim_core::RoundaboutIsland::ALL {
            spawn_button(p, &hud_font, t(island.message_key()), Action::RoundaboutIsland(island), 0.0);
        }
        // Régime des carrefours (règles 34).
        for edit in city_ui::tools::JunctionEdit::ALL {
            spawn_button(p, &hud_font, t(edit.message_key()), Action::Junction(edit), 0.0);
        }
    });
    sub(&mut commands, Category::Services, &|p| {
        for group in ServiceGroup::ALL {
            spawn_button(p, &hud_font, t(group.message_key()), Action::ServiceGroup(group), 0.0);
        }
        // Retour à la ligne : les bâtiments de la famille choisie.
        p.spawn(Node { width: Val::Percent(100.0), height: Val::Px(0.0), ..default() });
        for kind in ServiceKind::ALL {
            spawn_service_card(p, &hud_font, t(kind.message_key()), text::money(&texts, kind.cost_cents()), *kind);
        }
    });
    sub(&mut commands, Category::Terrain, &|p| {
        for kind in BrushKind::ALL {
            spawn_button(p, &hud_font, t(kind.message_key()), Action::Brush(kind), 0.0);
        }
        for (i, radius) in BRUSH_RADII_M.iter().enumerate() {
            let label = texts.format("terrain-size", &[("meters", Arg::from(u32::from(*radius) * 2))]);
            spawn_button(p, &hud_font, label, Action::BrushSize(i), 0.0);
        }
        for (i, key) in ["terrain-strength-low", "terrain-strength-medium", "terrain-strength-high"].iter().enumerate() {
            spawn_button(p, &hud_font, t(key), Action::BrushStrength(i), 0.0);
        }
        spawn_button(p, &hud_font, t("terrain-contours"), Action::Contours, 0.0);
        spawn_button(p, &hud_font, t("terrain-undo"), Action::Undo, 0.0);
    });
    sub(&mut commands, Category::Paint, &|p| {
        for surface in Surface::ALL {
            spawn_button(p, &hud_font, t(surface.message_key()), Action::Paint(Some(surface)), 0.0);
        }
        spawn_button(p, &hud_font, t("paint-natural"), Action::Paint(None), 0.0);
        for (i, radius) in BRUSH_RADII_M.iter().enumerate() {
            let label = texts.format("terrain-size", &[("meters", Arg::from(u32::from(*radius) * 2))]);
            spawn_button(p, &hud_font, label, Action::PaintSize(i), 0.0);
        }
        spawn_button(p, &hud_font, t("terrain-undo"), Action::Undo, 0.0);
    });
    sub(&mut commands, Category::InfoViews, &|p| {
        for overlay in Overlay::ALL.into_iter().filter(|o| sim.world.has_overlay(*o)) {
            spawn_button(p, &hud_font, t(overlay.message_key()), Action::Overlay(Some(overlay)), 0.0);
        }
        spawn_button(p, &hud_font, t("overlay-off"), Action::Overlay(None), 0.0);
    });
    sub(&mut commands, Category::Transport, &|p| {
        let cost = text::money(&texts, sim_core::transit::STOP_COST_CENTS);
        spawn_button(p, &hud_font, texts.format("tool-bus-stop", &[("cost", Arg::from(cost))]), Action::BusStopTool, 0.0);
        spawn_button(p, &hud_font, t("tool-bus-line"), Action::BusLineTool, 0.0);
        if sim.world.taxis_on() {
            let cost = text::money(&texts, sim_core::transit::STAND_COST_CENTS);
            spawn_button(p, &hud_font, texts.format("tool-taxi-stand", &[("cost", Arg::from(cost))]), Action::TaxiStandTool, 0.0);
        }
        if sim.world.trams_on() {
            spawn_button(p, &hud_font, t("tool-tram-tracks"), Action::TramTracksTool, 0.0);
            let cost = text::money(&texts, sim_core::transit::TRAM_STOP_COST_CENTS);
            spawn_button(p, &hud_font, texts.format("tool-tram-stop", &[("cost", Arg::from(cost))]), Action::TramStopTool, 0.0);
        }
        if sim.world.ferries_on() {
            let cost = text::money(&texts, sim_core::ferry::PIER_COST_CENTS);
            spawn_button(p, &hud_font, texts.format("tool-ferry-pier", &[("cost", Arg::from(cost))]), Action::FerryPierTool, 0.0);
        }
        if sim.world.rails_on() {
            spawn_button(p, &hud_font, t("tool-rail"), Action::RailTool(false), 0.0);
            spawn_button(p, &hud_font, t("tool-rail-viaduct"), Action::RailTool(true), 0.0);
        }
        if sim.world.metro_on() {
            spawn_button(p, &hud_font, t("tool-metro-tunnel"), Action::MetroTool(TrackLevel::Underground), 0.0);
            spawn_button(p, &hud_font, t("tool-metro-ground"), Action::MetroTool(TrackLevel::Ground), 0.0);
            spawn_button(p, &hud_font, t("tool-metro-viaduct"), Action::MetroTool(TrackLevel::Elevated), 0.0);
        }
        spawn_button(p, &hud_font, t("tool-lines"), Action::ToggleLines, 0.0);
    });
    sub(&mut commands, Category::Zoning, &|p| {
        for zone in [ZoneType::Residential, ZoneType::Commercial, ZoneType::Industrial, ZoneType::Unzoned] {
            spawn_button(p, &hud_font, t(zone.message_key()), Action::Zone(zone), 0.0);
        }
        spawn_button(p, &hud_font, t("tool-zone-polygon"), Action::ZoneShape(None), 0.0);
        for (i, radius) in ZONE_BRUSH_RADII_M.iter().enumerate() {
            let label = texts.format("terrain-size", &[("meters", Arg::from(u32::from(*radius) * 2))]);
            spawn_button(p, &hud_font, label, Action::ZoneShape(Some(i)), 0.0);
        }
        spawn_button(p, &hud_font, t("terrain-undo"), Action::Undo, 0.0);
    });

    // --- barre d'outils
    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            bottom: Val::Px(18.0),
            left: Val::Px(0.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            ..default()
        })
        .with_children(|wrap| {
            wrap.spawn((
                Blocker,
                Node {
                    flex_direction: FlexDirection::Row,
                    padding: UiRect::all(Val::Px(8.0)),
                    column_gap: Val::Px(8.0),
                    border_radius: BorderRadius::all(Val::Px(14.0)),
                    ..default()
                },
                Glass,
            ))
            .with_children(|bar| {
                for (category, key) in [
                    (Category::Roads, "tool-roads"),
                    (Category::Roundabout, "tool-roundabout"),
                    (Category::Zoning, "tool-zoning"),
                    (Category::Services, "tool-services"),
                    (Category::Bulldoze, "tool-bulldoze"),
                    (Category::Terrain, "tool-terrain"),
                    (Category::Paint, "tool-paint"),
                    (Category::Land, "tool-land"),
                    (Category::Dam, "tool-dam"),
                    (Category::PowerLine, "tool-power-line"),
                    (Category::Transport, "tool-transport"),
                    (Category::InfoViews, "tool-info-views"),
                ] {
                    // Les transports viennent avec les règles 15.
                    if category == Category::Transport && !sim.world.transit_on() {
                        continue;
                    }
                    spawn_tile(bar, &hud_font, t(key), Action::Category(category));
                }
            });
        });

    // --- aide, infobulle, fil d'actualité
    commands.spawn((
        HelpLine,
        Text::new(t("hud-help")),
        font(&hud_font, 11.0, 500),
        TextColor(TEXT_DIM),
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(10.0),
            top: Val::Px(74.0),
            padding: UiRect::axes(Val::Px(10.0), Val::Px(5.0)),
            border_radius: BorderRadius::all(Val::Px(8.0)),
            ..default()
        },
        Glass,
    ));
    commands.spawn((
        Tooltip,
        GlobalZIndex(100),
        Text::new(""),
        font(&hud_font, 13.0, 500),
        TextColor(TEXT),
        Node {
            position_type: PositionType::Absolute,
            padding: UiRect::axes(Val::Px(8.0), Val::Px(5.0)),
            border_radius: BorderRadius::all(Val::Px(6.0)),
            display: Display::None,
            ..default()
        },
        Glass,
    ));
    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            top: Val::Px(108.0),
            right: Val::Px(14.0),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::End,
            row_gap: Val::Px(4.0),
            ..default()
        })
        .with_children(|feed| {
            for i in 0..5 {
                feed.spawn((
                    FeedLine(i),
                    Text::new(""),
                    font(&hud_font, 13.0, 500),
                    TextColor(TEXT),
                    Node {
                        padding: UiRect::axes(Val::Px(8.0), Val::Px(4.0)),
                        border_radius: BorderRadius::all(Val::Px(6.0)),
                        display: Display::None,
                        ..default()
                    },
                    Glass,
                ));
            }
        });
    // --- panneaux : budget (à gauche), infos (à droite), légende
    spawn_panel(&mut commands, &hud_font, PanelKind::Budget, |panel| {
        // Recettes et dépenses du mois : barre verte et rouge.
        panel.spawn(Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(4.0), margin: UiRect::vertical(Val::Px(8.0)), ..default() }).with_children(
            |b| {
                b.spawn((BudgetBalance, Text::new(""), font(&hud_font, 12.0, 600), TextColor(TEXT_DIM)));
                b.spawn((
                    Node { height: Val::Px(8.0), border_radius: BorderRadius::all(Val::Px(4.0)), ..default() },
                    BackgroundColor(Color::srgb(0.85, 0.32, 0.30)),
                ))
                .with_children(|bar| {
                    bar.spawn((
                        BudgetIncome,
                        Node { width: Val::Percent(50.0), height: Val::Percent(100.0), border_radius: BorderRadius::all(Val::Px(4.0)), ..default() },
                        BackgroundColor(Color::srgb(0.36, 0.82, 0.48)),
                    ));
                });
            },
        );
        for (i, key) in ["budget-tax-residential", "budget-tax-business"].iter().enumerate() {
            panel
                .spawn(Node {
                    flex_direction: FlexDirection::Row,
                    justify_content: JustifyContent::SpaceBetween,
                    align_items: AlignItems::Center,
                    margin: UiRect::top(Val::Px(6.0)),
                    ..default()
                })
                .with_children(|row| {
                    row.spawn((Text::new(t(key)), font(&hud_font, 13.0, 500), TextColor(TEXT)));
                    row.spawn(Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, column_gap: Val::Px(6.0), ..default() })
                        .with_children(|ctl| {
                            spawn_button(ctl, &hud_font, "−".into(), Action::Tax(i, -1), 30.0);
                            ctl.spawn((
                                TaxValue(i),
                                Text::new(""),
                                font(&hud_font, 14.0, 700),
                                TextColor(TEXT),
                                Node { min_width: Val::Px(38.0), justify_content: JustifyContent::Center, ..default() },
                            ));
                            spawn_button(ctl, &hud_font, "+".into(), Action::Tax(i, 1), 30.0);
                        });
                });
        }
        panel.spawn((
            Text::new(t("budget-tax-hint")),
            font(&hud_font, 11.0, 400),
            TextColor(TEXT_DIM),
            Node { margin: UiRect::top(Val::Px(8.0)), max_width: Val::Px(300.0), ..default() },
        ));
    });
    spawn_panel(&mut commands, &hud_font, PanelKind::Info, |panel| {
        // Modules : une paire de boutons par module (construire, démolir),
        // montrés selon le service inspecté.
        panel
            .spawn((
                ModuleControls,
                Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(6.0), margin: UiRect::top(Val::Px(8.0)), display: Display::None, ..default() },
            ))
            .with_children(|column| {
                for module in sim_core::ServiceModule::ALL {
                    let name = Arg::from(t(module.message_key()));
                    for (build, key) in [(true, "module-add"), (false, "module-demolish")] {
                        spawn_button(column, &hud_font, texts.format(key, &[("module", name.clone())]), Action::Module(module, build), 0.0);
                    }
                }
            });
        panel
            .spawn((
                LineControls,
                Node {
                    flex_direction: FlexDirection::Row,
                    flex_wrap: FlexWrap::Wrap,
                    column_gap: Val::Px(6.0),
                    row_gap: Val::Px(6.0),
                    margin: UiRect::top(Val::Px(8.0)),
                    display: Display::None,
                    ..default()
                },
            ))
            .with_children(|row| {
                for (key, change) in [
                    ("line-buses-less", LineChange::Buses(-1)),
                    ("line-buses-more", LineChange::Buses(1)),
                    ("line-fare-less", LineChange::Fare(-1)),
                    ("line-fare-more", LineChange::Fare(1)),
                    ("line-color", LineChange::Color),
                    ("line-articulated", LineChange::Articulated),
                    ("line-delete", LineChange::Remove),
                ] {
                    spawn_button(row, &hud_font, t(key), Action::Line(change), 0.0);
                }
            });
        for (taxi, buttons) in [
            (true, [("taxi-fare-less", TaxiChange::Fare(-1)), ("taxi-fare-more", TaxiChange::Fare(1))].as_slice()),
            (
                false,
                [
                    ("coach-departures-less", TaxiChange::Departures(-1)),
                    ("coach-departures-more", TaxiChange::Departures(1)),
                    ("coach-fare-less", TaxiChange::CoachFare(-1)),
                    ("coach-fare-more", TaxiChange::CoachFare(1)),
                ]
                .as_slice(),
            ),
        ] {
            let node = Node {
                flex_direction: FlexDirection::Row,
                flex_wrap: FlexWrap::Wrap,
                column_gap: Val::Px(6.0),
                row_gap: Val::Px(6.0),
                margin: UiRect::top(Val::Px(8.0)),
                display: Display::None,
                ..default()
            };
            let mut row = if taxi { panel.spawn((TaxiControls, node)) } else { panel.spawn((CoachControls, node)) };
            row.with_children(|row| {
                for (key, change) in buttons {
                    spawn_button(row, &hud_font, t(key), Action::Taxi(*change), 0.0);
                }
            });
        }
    });
    spawn_panel(&mut commands, &hud_font, PanelKind::Lines, |panel| {
        panel.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(6.0), margin: UiRect::top(Val::Px(8.0)), ..default() }).with_children(
            |row| {
                spawn_button(row, &hud_font, t("lines-previous"), Action::LineStep(-1), 0.0);
                spawn_button(row, &hud_font, t("lines-next"), Action::LineStep(1), 0.0);
            },
        );
    });
    spawn_panel(&mut commands, &hud_font, PanelKind::Progression, |panel| {
        panel.spawn((
            ProgressionUnlocks,
            Text::new(""),
            font(&hud_font, 12.0, 500),
            TextColor(TEXT),
            Node { margin: UiRect::top(Val::Px(8.0)), max_width: Val::Px(300.0), ..default() },
        ));
    });
    // Page de progression : frise des paliers et arbre de développement.
    progress_page::spawn_page(&mut commands, &hud_font, &texts, &sim.world);
    // Bandeau d'un palier atteint, en haut au centre.
    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            top: Val::Px(110.0),
            left: Val::Px(0.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            ..default()
        })
        .with_children(|wrap| {
            wrap.spawn((
                Banner,
                Node {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    max_width: Val::Px(560.0),
                    padding: UiRect::axes(Val::Px(22.0), Val::Px(10.0)),
                    row_gap: Val::Px(4.0),
                    border: UiRect::all(Val::Px(2.0)),
                    border_radius: BorderRadius::all(Val::Px(12.0)),
                    display: Display::None,
                    ..default()
                },
                Glass,
                BorderColor::all(XP_COLOR),
            ))
            .with_children(|b| {
                b.spawn((BannerText(0), Text::new(""), font(&hud_font, 19.0, 700), TextColor(XP_COLOR)));
                b.spawn((BannerText(1), Text::new(""), font(&hud_font, 13.0, 500), TextColor(TEXT), TextLayout::justify(Justify::Center)));
            });
        });
    // Conflit d'une extension (lot A5c) : démolir et construire, ou annuler.
    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            top: Val::Px(170.0),
            left: Val::Px(0.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            ..default()
        })
        .with_children(|wrap| {
            wrap.spawn((
                ConflictPanel,
                Blocker,
                Node {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    max_width: Val::Px(520.0),
                    padding: UiRect::all(Val::Px(16.0)),
                    row_gap: Val::Px(12.0),
                    border: UiRect::all(Val::Px(1.0)),
                    border_radius: BorderRadius::all(Val::Px(12.0)),
                    display: Display::None,
                    ..default()
                },
                Glass,
                BorderColor::all(BUTTON_EDGE),
            ))
            .with_children(|panel| {
                panel.spawn((ConflictText, Text::new(""), font(&hud_font, 14.0, 500), TextColor(TEXT), TextLayout::justify(Justify::Center)));
                panel.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(10.0), ..default() }).with_children(|row| {
                    spawn_button(row, &hud_font, t("conflict-confirm"), Action::Conflict(true), 0.0);
                    spawn_button(row, &hud_font, t("conflict-cancel"), Action::Conflict(false), 0.0);
                });
            });
        });
    spawn_panel(&mut commands, &hud_font, PanelKind::Alerts, |panel| {
        panel.spawn(Node { height: Val::Px(6.0), ..default() });
        spawn_button(panel, &hud_font, t("alerts-show"), Action::NextAlert, 0.0);
    });
    commands
        .spawn((
            Legend,
            Blocker,
            Node {
                position_type: PositionType::Absolute,
                right: Val::Px(14.0),
                bottom: Val::Px(100.0),
                flex_direction: FlexDirection::Column,
                padding: UiRect::all(Val::Px(10.0)),
                row_gap: Val::Px(6.0),
                border_radius: BorderRadius::all(Val::Px(10.0)),
                display: Display::None,
                ..default()
            },
            Glass,
        ))
        .with_children(|legend| {
            legend.spawn((LegendText(0), Text::new(""), font(&hud_font, 14.0, 700), TextColor(TEXT)));
            legend.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(2.0), ..default() }).with_children(|row| {
                for i in 0..5 {
                    row.spawn((LegendSwatch(i), Node { width: Val::Px(34.0), height: Val::Px(10.0), ..default() }, BackgroundColor(Color::NONE)));
                }
            });
            legend
                .spawn(Node { flex_direction: FlexDirection::Row, justify_content: JustifyContent::SpaceBetween, column_gap: Val::Px(30.0), ..default() })
                .with_children(|row| {
                    row.spawn((LegendText(1), Text::new(""), font(&hud_font, 11.0, 500), TextColor(TEXT_DIM)));
                    row.spawn((LegendText(2), Text::new(""), font(&hud_font, 11.0, 500), TextColor(TEXT_DIM)));
                });
        });
    commands.spawn((
        OverlayMesh,
        Mesh3d(meshes.add(Mesh::new(bevy::mesh::PrimitiveTopology::TriangleList, RenderAssetUsages::default()))),
        MeshMaterial3d(materials.add(StandardMaterial { base_color: Color::WHITE, alpha_mode: AlphaMode::Blend, unlit: true, cull_mode: None, ..default() })),
        Transform::default(),
        Visibility::Hidden,
        NoFrustumCulling,
    ));
    commands.spawn((
        LineRibbons,
        Mesh3d(meshes.add(Mesh::new(bevy::mesh::PrimitiveTopology::TriangleList, RenderAssetUsages::default()))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::WHITE,
            alpha_mode: AlphaMode::Blend,
            unlit: true,
            cull_mode: None,
            // Sur la chaussée, mais derrière les véhicules et les bâtiments.
            depth_bias: 60.0,
            ..default()
        })),
        Transform::default(),
        Visibility::Hidden,
        NoFrustumCulling,
        bevy::light::NotShadowCaster,
    ));
    commands.spawn((
        LandMesh,
        Mesh3d(meshes.add(Mesh::new(bevy::mesh::PrimitiveTopology::TriangleList, RenderAssetUsages::default()))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::WHITE,
            alpha_mode: AlphaMode::Blend,
            unlit: true,
            cull_mode: None,
            depth_bias: 1.0e9,
            ..default()
        })),
        Transform::default(),
        Visibility::Hidden,
        NoFrustumCulling,
    ));
    commands.spawn((
        ContourMesh,
        Mesh3d(meshes.add(Mesh::new(bevy::mesh::PrimitiveTopology::TriangleList, RenderAssetUsages::default()))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::WHITE,
            alpha_mode: AlphaMode::Blend,
            unlit: true,
            // Lisibles à travers les arbres.
            depth_bias: 1.0e9,
            cull_mode: None,
            ..default()
        })),
        Transform::default(),
        Visibility::Hidden,
        NoFrustumCulling,
    ));
    drop(hud_font);
}

/// Panneau à titre et lignes « libellé — valeur » (+ contenu propre).
fn spawn_panel(commands: &mut Commands, hud_font: &HudFont, kind: PanelKind, extra: impl FnOnce(&mut ChildSpawnerCommands)) {
    let (side, top) = match kind {
        PanelKind::Budget => (UiRect { left: Val::Px(14.0), right: Val::Auto, ..default() }, 108.0),
        PanelKind::Info => (UiRect { left: Val::Auto, right: Val::Px(14.0), ..default() }, 230.0),
        PanelKind::Alerts | PanelKind::Progression | PanelKind::Lines => (UiRect { left: Val::Px(14.0), right: Val::Auto, ..default() }, 108.0),
    };
    commands
        .spawn((
            PanelRoot(kind),
            Blocker,
            Node {
                position_type: PositionType::Absolute,
                left: side.left,
                right: side.right,
                top: Val::Px(top),
                width: Val::Px(330.0),
                flex_direction: FlexDirection::Column,
                padding: UiRect::all(Val::Px(14.0)),
                row_gap: Val::Px(3.0),
                border_radius: BorderRadius::all(Val::Px(12.0)),
                display: Display::None,
                ..default()
            },
            Glass,
        ))
        .with_children(|panel| {
            panel
                .spawn(Node {
                    flex_direction: FlexDirection::Row,
                    justify_content: JustifyContent::SpaceBetween,
                    align_items: AlignItems::Center,
                    margin: UiRect::bottom(Val::Px(6.0)),
                    ..default()
                })
                .with_children(|head| {
                    head.spawn(Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, column_gap: Val::Px(10.0), ..default() })
                        .with_children(|t| {
                            t.spawn((
                                Node {
                                    width: Val::Px(34.0),
                                    height: Val::Px(34.0),
                                    justify_content: JustifyContent::Center,
                                    align_items: AlignItems::Center,
                                    border_radius: BorderRadius::all(Val::Px(9.0)),
                                    ..default()
                                },
                                BackgroundGradient::from(LinearGradient::to_bottom_right(vec![
                                    ColorStop::auto(Color::srgb(0.35, 0.75, 1.0)),
                                    ColorStop::auto(Color::srgb(0.12, 0.38, 0.85)),
                                ])),
                            ))
                            .with_children(|i| {
                                i.spawn((
                                    PanelIcon(kind),
                                    crate::icons::image("services", Color::WHITE),
                                    Node { width: Val::Px(22.0), height: Val::Px(22.0), ..default() },
                                ));
                            });
                            t.spawn((
                                PanelTitle(kind),
                                Text::new(""),
                                font(hud_font, 17.0, 700),
                                TextColor(TEXT),
                                Node { max_width: Val::Px(220.0), ..default() },
                            ));
                        });
                    let close = match kind {
                        PanelKind::Budget => Action::ToggleBudget,
                        PanelKind::Alerts => Action::ToggleAlerts,
                        PanelKind::Info => Action::CloseInfo,
                        PanelKind::Progression => Action::ToggleProgression,
                        PanelKind::Lines => Action::ToggleLines,
                    };
                    spawn_button(head, hud_font, "×".into(), close, 30.0);
                });
            for i in 0..PANEL_ROWS {
                panel
                    .spawn((
                        PanelRow(kind, i),
                        Node {
                            flex_direction: FlexDirection::Column,
                            row_gap: Val::Px(3.0),
                            padding: UiRect::vertical(Val::Px(1.5)),
                            display: Display::None,
                            ..default()
                        },
                    ))
                    .with_children(|row| {
                        row.spawn(Node {
                            flex_direction: FlexDirection::Row,
                            justify_content: JustifyContent::SpaceBetween,
                            align_items: AlignItems::Center,
                            column_gap: Val::Px(10.0),
                            ..default()
                        })
                        .with_children(|line| {
                            // Icône de ligne (alertes) : cachée ailleurs.
                            line.spawn((
                                RowIcon(kind, i),
                                crate::icons::image("alerts", Color::srgb(1.0, 0.62, 0.42)),
                                Node { width: Val::Px(20.0), height: Val::Px(20.0), flex_shrink: 0.0, display: Display::None, ..default() },
                            ));
                            line.spawn((
                                RowLabel(kind, i),
                                Text::new(""),
                                font(hud_font, 13.0, 500),
                                TextColor(TEXT_DIM),
                                Node { flex_grow: 1.0, ..default() },
                            ));
                            line.spawn((RowValue(kind, i), Text::new(""), font(hud_font, 13.0, 600), TextColor(TEXT)));
                        });
                        // Jauge des valeurs en pourcentage.
                        row.spawn((
                            RowGauge(kind, i),
                            Node { height: Val::Px(4.0), border_radius: BorderRadius::all(Val::Px(2.0)), display: Display::None, ..default() },
                            BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.08)),
                        ))
                        .with_children(|track| {
                            track.spawn((
                                RowGaugeFill(kind, i),
                                Node { width: Val::Percent(0.0), height: Val::Percent(100.0), border_radius: BorderRadius::all(Val::Px(2.0)), ..default() },
                                BackgroundGradient::from(LinearGradient::to_right(vec![
                                    ColorStop::auto(Color::srgb(0.16, 0.48, 0.92)),
                                    ColorStop::auto(ACCENT),
                                ])),
                            ));
                        });
                    });
            }
            extra(panel);
        });
}

fn spawn_button(parent: &mut ChildSpawnerCommands, hud_font: &HudFont, label: String, action: Action, min_width: f32) {
    let icon = if label == "×" { Some("close") } else { action_icon(action) };
    // Bouton d'une seule icône (vitesses, ±, fermer) : carré.
    let bare = label.chars().count() <= 1 || matches!(action, Action::Speed(_));
    parent
        .spawn((
            HudButton { action, hovered: false },
            Node {
                min_width: Val::Px(if bare { 34.0 } else { min_width }),
                height: Val::Px(34.0),
                padding: UiRect::horizontal(Val::Px(if bare { 6.0 } else { 11.0 })),
                column_gap: Val::Px(7.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(8.0)),
                ..default()
            },
            BackgroundColor(BUTTON),
            BorderColor::all(BUTTON_EDGE),
        ))
        .with_children(|b| {
            if let Some(icon) = icon {
                b.spawn(crate::icons::bundle(icon, if bare { 24.0 } else { 21.0 }, TEXT));
            }
            if !(bare && icon.is_some()) {
                b.spawn((Text::new(label), font(hud_font, 13.5, 600), TextColor(TEXT)));
            }
        });
}

/// Carte d'un service dans le sous-menu : vignette, nom, prix.
fn spawn_service_card(parent: &mut ChildSpawnerCommands, hud_font: &HudFont, name: String, cost: String, kind: ServiceKind) {
    let action = Action::Service(kind);
    parent
        .spawn((
            HudButton { action, hovered: false },
            Node {
                width: Val::Px(124.0),
                flex_direction: FlexDirection::Column,
                padding: UiRect::all(Val::Px(4.0)),
                row_gap: Val::Px(3.0),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(10.0)),
                ..default()
            },
            BackgroundColor(BUTTON),
            BorderColor::all(BUTTON_EDGE),
        ))
        .with_children(|card| {
            let picture = Node { width: Val::Px(114.0), height: Val::Px(84.0), border_radius: BorderRadius::all(Val::Px(7.0)), ..default() };
            match crate::icons::thumbnail(kind.slug()) {
                // Recadrage 160 × 118 au centre de la vignette carrée.
                Some(mut image) => {
                    if let Some(rect) = image.rect.as_mut() {
                        rect.min.y += 21.0;
                        rect.max.y -= 21.0;
                    }
                    card.spawn((image, picture));
                }
                None => {
                    card.spawn((picture, BackgroundColor(Color::srgba(0.42, 0.76, 1.0, 0.12))))
                        .insert(Node {
                            width: Val::Px(114.0),
                            height: Val::Px(84.0),
                            justify_content: JustifyContent::Center,
                            align_items: AlignItems::Center,
                            border_radius: BorderRadius::all(Val::Px(7.0)),
                            ..default()
                        })
                        .with_children(|i| {
                            i.spawn(crate::icons::bundle(group_icon(kind.group()), 40.0, ACCENT));
                        });
                }
            }
            card.spawn((Text::new(name), font(hud_font, 11.5, 700), TextColor(TEXT), Node { padding: UiRect::horizontal(Val::Px(3.0)), ..default() }));
            card.spawn((
                Text::new(cost),
                font(hud_font, 11.0, 600),
                TextColor(Color::srgb(0.45, 0.88, 0.55)),
                Node { padding: UiRect::horizontal(Val::Px(3.0)), ..default() },
            ));
        });
}

/// Case de la barre d'outils : grande icône, libellé dessous.
fn spawn_tile(parent: &mut ChildSpawnerCommands, hud_font: &HudFont, label: String, action: Action) {
    parent
        .spawn((
            HudButton { action, hovered: false },
            Node {
                width: Val::Px(78.0),
                height: Val::Px(66.0),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                row_gap: Val::Px(4.0),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(10.0)),
                ..default()
            },
            BackgroundColor(BUTTON),
            BorderColor::all(BUTTON_EDGE),
        ))
        .with_children(|b| {
            if let Some(icon) = action_icon(action) {
                b.spawn(crate::icons::bundle(icon, 34.0, TEXT));
            }
            b.spawn((Text::new(label), font(hud_font, 11.0, 600), TextColor(TEXT), TextLayout::justify(Justify::Center)));
        });
}

/// Curseur en pixels physiques de la fenêtre.
fn physical_cursor(windows: &Query<&Window>) -> Option<Vec2> {
    windows.iter().next().and_then(Window::physical_cursor_position)
}

fn hud_hover(
    windows: Query<&Window>,
    blockers: Query<(&ComputedNode, &UiGlobalTransform, &Node), With<Blocker>>,
    mut buttons: Query<(&mut HudButton, &ComputedNode, &UiGlobalTransform)>,
    mut over: ResMut<PointerOverHud>,
) {
    let cursor = physical_cursor(&windows);
    over.0 = cursor.is_some_and(|c| blockers.iter().any(|(node, transform, style)| style.display != Display::None && node.contains_point(*transform, c)));
    for (mut button, node, transform) in &mut buttons {
        let hovered = cursor.is_some_and(|c| node.contains_point(*transform, c)) && node.size().x > 0.0;
        if button.hovered != hovered {
            button.hovered = hovered;
        }
    }
}

fn is_active(action: Action, tools: &Tools, sim: &Sim) -> bool {
    match action {
        Action::Speed(s) => sim.speed == s,
        Action::Category(c) => tools.open == Some(c) || c.direct_tool() == Some(tools.controller.tool),
        Action::Road(i) => matches!(tools.controller.tool, Tool::Road { .. }) && tools.road == i,
        Action::RoadMode(m) => matches!(tools.controller.tool, Tool::Road { .. }) && tools.road_mode == m,
        Action::Spacing(i) => (tools.controller.spacing_m - SPACINGS_M[i]).abs() < 0.1,
        Action::Snap(kind) => *kind.flag(&mut tools.controller.snaps.clone()),
        Action::Roundabout(i) => matches!(tools.controller.tool, Tool::Roundabout { .. }) && tools.roundabout == i,
        Action::RoundaboutLanes(n) => matches!(tools.controller.tool, Tool::Roundabout { .. }) && tools.roundabout_lanes == n,
        Action::RoundaboutIsland(island) => matches!(tools.controller.tool, Tool::Roundabout { .. }) && tools.roundabout_island == island,
        Action::Interchange(kind) => tools.controller.tool == Tool::Interchange { kind },
        Action::Junction(edit) => tools.controller.tool == Tool::Junction { edit },
        Action::Zone(z) => matches!(tools.controller.tool, Tool::Zone { .. }) && tools.zone == z,
        Action::ZoneShape(b) => matches!(tools.controller.tool, Tool::Zone { .. }) && tools.zone_brush == b,
        Action::ServiceGroup(g) => tools.service_group == g,
        Action::RoadFamily(f) => tools.road_family == f,
        Action::Service(k) => tools.controller.tool == Tool::Service(k),
        Action::Brush(k) => matches!(tools.controller.tool, Tool::Terrain { .. }) && tools.brush == k,
        Action::BrushSize(i) => tools.brush_size == i,
        Action::Paint(s) => matches!(tools.controller.tool, Tool::Paint { .. }) && tools.paint == s,
        Action::PaintSize(i) => tools.paint_size == i,
        Action::BrushStrength(i) => tools.brush_strength == i,
        Action::Contours => tools.contours,
        Action::Overlay(o) => tools.overlay == o,
        Action::ToggleBudget => tools.budget_open,
        Action::ToggleAlerts => tools.alerts_open,
        Action::ToggleProgression => tools.development_open,
        Action::ViewMilestone(m) => tools.viewed_milestone == Some(m),
        Action::ToggleDevelopment => tools.development_open,
        Action::Develop(kind) => sim.world.progression().is_some_and(|p| p.developed(kind)),
        Action::Upgrade(upgrade) => sim.world.progression().is_some_and(|p| p.upgraded(upgrade)),
        Action::BusStopTool => tools.controller.tool == Tool::BusStop,
        Action::BusLineTool => tools.controller.tool == Tool::BusLine,
        Action::TaxiStandTool => tools.controller.tool == Tool::TaxiStand,
        Action::TramTracksTool => tools.controller.tool == Tool::TramTracks,
        Action::TramStopTool => tools.controller.tool == Tool::TramStop,
        Action::FerryPierTool => tools.controller.tool == Tool::FerryPier,
        Action::RailTool(elevated) => tools.controller.tool == Tool::Rail { elevated },
        Action::MetroTool(level) => tools.controller.tool == Tool::Metro { level },
        Action::ToggleLines => tools.lines_open,
        Action::Line(LineChange::Articulated) => transit::articulated(tools, &sim.world),
        Action::Tax(..)
        | Action::CloseInfo
        | Action::Undo
        | Action::Raise(_)
        | Action::NextAlert
        | Action::LineStep(_)
        | Action::Line(_)
        | Action::Taxi(_)
        | Action::Module(..)
        | Action::Conflict(_) => false,
    }
}

fn apply(action: Action, tools: &mut Tools, sim: &mut Sim) {
    match action {
        Action::Speed(s) => sim.speed = s,
        Action::Category(c) => {
            if tools.open == Some(c) || c.direct_tool() == Some(tools.controller.tool) {
                tools.open = None;
                tools.controller.set_tool(Tool::Select);
                return;
            }
            tools.open = c.direct_tool().is_none().then_some(c);
            let tool = match c {
                Category::InfoViews => {
                    if tools.overlay.is_none() {
                        tools.overlay = Some(Overlay::LandValue);
                    }
                    Tool::Select
                }
                Category::Roads => road_tool(tools),
                Category::Roundabout => roundabout_tool(tools),
                Category::Zoning => zone_tool(tools),
                Category::Bulldoze => Tool::Bulldoze,
                Category::Land => Tool::Land,
                Category::Dam => Tool::Dam,
                Category::PowerLine => Tool::PowerLine,
                // Le bâtiment se choisit dans le sous-menu.
                Category::Services => Tool::Select,
                // L'outil se choisit dans le sous-menu.
                Category::Transport => Tool::Select,
                Category::Paint => paint_tool(tools),
                Category::Terrain => terrain_tool(tools),
            };
            tools.controller.set_tool(tool);
        }
        Action::Road(i) => {
            tools.road = i;
            let tool = road_tool(tools);
            tools.controller.set_tool(tool);
        }
        Action::Snap(kind) => {
            let flag = kind.flag(&mut tools.controller.snaps);
            *flag = !*flag;
        }
        Action::Spacing(i) => tools.controller.spacing_m = SPACINGS_M[i],
        Action::Raise(steps) => tools.controller.raise(steps),
        Action::Interchange(kind) => tools.controller.set_tool(Tool::Interchange { kind }),
        Action::Junction(edit) => tools.controller.set_tool(Tool::Junction { edit }),
        Action::RoadMode(m) => {
            tools.road_mode = m;
            let tool = road_tool(tools);
            tools.controller.set_tool(tool);
        }
        Action::Roundabout(i) => {
            tools.roundabout = i;
            let tool = roundabout_tool(tools);
            tools.controller.set_tool(tool);
        }
        Action::RoundaboutLanes(n) => {
            tools.roundabout_lanes = n;
            let tool = roundabout_tool(tools);
            tools.controller.set_tool(tool);
        }
        Action::RoundaboutIsland(island) => {
            tools.roundabout_island = island;
            let tool = roundabout_tool(tools);
            tools.controller.set_tool(tool);
        }
        Action::Zone(z) => {
            tools.zone = z;
            let tool = zone_tool(tools);
            tools.controller.set_tool(tool);
        }
        Action::ZoneShape(b) => {
            tools.zone_brush = b;
            let tool = zone_tool(tools);
            tools.controller.set_tool(tool);
        }
        Action::ServiceGroup(g) => {
            tools.service_group = g;
            tools.controller.set_tool(Tool::Select);
        }
        Action::RoadFamily(f) => {
            tools.road_family = f;
            // Le premier type de la famille, s'il est permis.
            if let Some(i) = RoadSpec::CATALOGUE.iter().position(|(_, spec)| spec.family() == f) {
                tools.road = i;
                let tool = road_tool(tools);
                tools.controller.set_tool(tool);
            }
        }
        Action::Service(k) => tools.controller.set_tool(Tool::Service(k)),
        Action::Brush(k) => {
            tools.brush = k;
            let tool = terrain_tool(tools);
            tools.controller.set_tool(tool);
        }
        Action::BrushSize(i) => {
            tools.brush_size = i;
            let tool = terrain_tool(tools);
            tools.controller.set_tool(tool);
        }
        Action::Paint(s) => {
            tools.paint = s;
            let tool = paint_tool(tools);
            tools.controller.set_tool(tool);
        }
        Action::PaintSize(i) => {
            tools.paint_size = i;
            let tool = paint_tool(tools);
            tools.controller.set_tool(tool);
        }
        Action::BrushStrength(i) => {
            tools.brush_strength = i;
            let tool = terrain_tool(tools);
            tools.controller.set_tool(tool);
        }
        Action::Contours => tools.contours = !tools.contours,
        Action::Undo => sim.world.queue(Command::Undo),
        Action::Overlay(o) => tools.overlay = o,
        Action::ToggleBudget => {
            tools.budget_open = !tools.budget_open;
            tools.alerts_open &= !tools.budget_open;
            tools.progression_open &= !tools.budget_open;
            tools.lines_open &= !tools.budget_open;
        }
        Action::ToggleAlerts => {
            tools.alerts_open = !tools.alerts_open;
            tools.budget_open &= !tools.alerts_open;
            tools.progression_open &= !tools.alerts_open;
            tools.lines_open &= !tools.alerts_open;
        }
        // Paliers et arbre : une seule page.
        Action::ToggleProgression => tools.development_open = !tools.development_open,
        Action::ViewMilestone(m) => tools.viewed_milestone = Some(m),
        Action::ToggleLines => {
            tools.lines_open = !tools.lines_open;
            tools.budget_open &= !tools.lines_open;
            tools.alerts_open &= !tools.lines_open;
            tools.progression_open &= !tools.lines_open;
        }
        Action::BusStopTool => tools.controller.set_tool(Tool::BusStop),
        Action::BusLineTool => tools.controller.set_tool(Tool::BusLine),
        Action::TaxiStandTool => tools.controller.set_tool(Tool::TaxiStand),
        Action::TramTracksTool => tools.controller.set_tool(Tool::TramTracks),
        Action::TramStopTool => tools.controller.set_tool(Tool::TramStop),
        Action::FerryPierTool => tools.controller.set_tool(Tool::FerryPier),
        Action::RailTool(elevated) => tools.controller.set_tool(Tool::Rail { elevated }),
        Action::MetroTool(level) => tools.controller.set_tool(Tool::Metro { level }),
        Action::Taxi(change) => {
            if let Some(command) = transit::taxi_command(tools, &sim.world, change) {
                sim.world.queue(command);
            }
        }
        Action::LineStep(delta) => transit::step_line(tools, &sim.world, delta),
        Action::Line(change) => {
            if let Some(command) = transit::line_command(tools, &sim.world, change) {
                sim.world.queue(command);
            }
            if change == LineChange::Remove {
                tools.selected = None;
            }
        }
        Action::Upgrade(upgrade) => {
            if sim.world.progression().is_some_and(|p| p.check_upgrade(upgrade).is_ok()) {
                sim.world.queue(Command::DevelopUpgrade { upgrade });
            }
        }
        Action::ToggleDevelopment => tools.development_open = !tools.development_open,
        Action::Develop(kind) => {
            if sim.world.progression().is_some_and(|p| p.check_node(kind).is_ok()) {
                sim.world.queue(Command::DevelopService { kind });
            }
        }
        // Traité par `hud_buttons` (il faut la caméra et les alertes).
        Action::NextAlert => {}
        Action::Tax(index, delta) => {
            let mut rates = sim.world.treasury().tax_percent;
            rates[index] = rates[index].saturating_add_signed(delta).min(sim_core::MAX_TAX_PERCENT);
            sim.world.queue(Command::SetTaxes { residential_percent: rates[0], business_percent: rates[1] });
        }
        Action::CloseInfo => tools.selected = None,
        Action::Module(module, build) => {
            if let Some(Selected::Service(service)) = tools.selected {
                sim.world.queue(if build { Command::BuildModule { service, module } } else { Command::RemoveModule { service, module } });
            }
        }
        Action::Conflict(confirm) => {
            if let Some(conflict) = tools.conflict.take().filter(|_| confirm) {
                for command in conflict.commands {
                    sim.world.queue(command);
                }
            }
        }
    }
}

fn terrain_tool(tools: &Tools) -> Tool {
    Tool::Terrain { kind: tools.brush, radius_m: BRUSH_RADII_M[tools.brush_size], strength: tools.brush_strength as u8 }
}

fn paint_tool(tools: &Tools) -> Tool {
    Tool::Paint { surface: tools.paint, radius_m: BRUSH_RADII_M[tools.paint_size] }
}

fn zone_tool(tools: &Tools) -> Tool {
    Tool::Zone { zone: tools.zone, brush_m: tools.zone_brush.map(|i| ZONE_BRUSH_RADII_M[i]) }
}

fn road_tool(tools: &Tools) -> Tool {
    Tool::Road { spec: RoadSpec::CATALOGUE[tools.road].1, mode: tools.road_mode }
}

/// Outil rond-point avec les réglages mémorisés.
fn roundabout_tool(tools: &Tools) -> Tool {
    Tool::Roundabout { radius_m: ROUNDABOUT_RADII_M.get(tools.roundabout).copied(), lanes: tools.roundabout_lanes, island: tools.roundabout_island }
}

/// Palier qui débloque l'action d'un bouton (`None` : toujours permise).
fn action_milestone(action: Action) -> Option<u8> {
    use sim_core::progression::{Feature, road_milestone};
    Some(match action {
        Action::Road(i) => road_milestone(RoadSpec::CATALOGUE[i].1),
        Action::Roundabout(_) | Action::RoundaboutLanes(_) | Action::RoundaboutIsland(_) | Action::Category(Category::Roundabout) => {
            Feature::Roundabouts.milestone()
        }
        Action::Service(kind) => kind.milestone(),
        Action::Category(Category::Land) => Feature::Land.milestone(),
        Action::Category(Category::Dam) => Feature::Dams.milestone(),
        Action::Category(Category::PowerLine) => Feature::PowerLines.milestone(),
        Action::Category(Category::Transport) | Action::BusStopTool | Action::BusLineTool => Feature::BusLines.milestone(),
        Action::TaxiStandTool | Action::Taxi(TaxiChange::Fare(_)) => Feature::TaxiStands.milestone(),
        Action::Taxi(_) => Feature::CoachLines.milestone(),
        Action::TramTracksTool | Action::TramStopTool => Feature::TramLines.milestone(),
        Action::FerryPierTool => Feature::Ferries.milestone(),
        Action::RailTool(_) => Feature::Railways.milestone(),
        Action::MetroTool(_) => Feature::Metro.milestone(),
        Action::Tax(..) => Feature::Taxes.milestone(),
        _ => return None,
    })
}

/// Pourquoi un bouton est encore verrouillé.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lock {
    /// Il faut atteindre ce palier.
    Milestone(u8),
    /// Service à acheter dans l'arbre de développement.
    Undeveloped(ServiceKind),
    /// Nœud de l'arbre pas encore achetable.
    Tree(sim_core::progression::TreeError),
    /// Réglage d'une ligne pas encore permis (bus articulés).
    Transit(sim_core::TransitError),
    /// Module refusé (argent, règles).
    Module(sim_core::ModuleError),
}

/// Le bouton dépend-il de la progression (libellé grisé s'il est verrouillé) ?
fn lockable(action: Action) -> bool {
    action_milestone(action).is_some()
        || matches!(action, Action::Develop(_) | Action::Upgrade(_) | Action::Line(LineChange::Articulated) | Action::Module(_, true))
}

/// Verrou d'un bouton de module : palier, argent, règles.
fn module_lock(action: Action, world: &World, selected: Option<Selected>) -> Option<Lock> {
    let (Action::Module(module, true), Some(Selected::Service(id))) = (action, selected) else { return None };
    let kind = world.services().iter().find(|s| s.id == id)?.kind;
    if world.progression().is_some_and(|p| !p.reached(module.milestone(kind))) {
        return Some(Lock::Milestone(module.milestone(kind)));
    }
    match world.plan_module(id, module) {
        Ok(_) | Err(sim_core::ModuleError::AlreadyBuilt) => None,
        Err(error) => Some(Lock::Module(error)),
    }
}

/// Verrou d'un bouton, s'il y en a un.
fn lock(action: Action, world: &World, selected: Option<Selected>) -> Option<Lock> {
    use sim_core::progression::TreeError;
    if matches!(action, Action::Module(..)) {
        return module_lock(action, world, selected);
    }
    let progression = world.progression()?;
    if let Some(milestone) = action_milestone(action).filter(|m| !progression.reached(*m)) {
        return Some(Lock::Milestone(milestone));
    }
    match action {
        Action::Service(kind) if world.development_on() && !progression.developed(kind) => Some(Lock::Undeveloped(kind)),
        Action::Develop(kind) => match progression.check_node(kind) {
            Ok(_) | Err(TreeError::AlreadyUnlocked) => None,
            Err(error) => Some(Lock::Tree(error)),
        },
        Action::Upgrade(upgrade) => match progression.check_upgrade(upgrade) {
            Ok(_) | Err(TreeError::AlreadyUnlocked) => None,
            Err(error) => Some(Lock::Tree(error)),
        },
        Action::Line(LineChange::Articulated) if !world.upgraded(sim_core::progression::Upgrade::ArticulatedBuses) => {
            Some(Lock::Transit(sim_core::TransitError::NotDeveloped))
        }
        _ => None,
    }
}

/// Explication d'un verrou.
fn lock_text(texts: &Texts, lock: Lock) -> String {
    match lock {
        Lock::Milestone(milestone) => text::locked(texts, milestone),
        Lock::Undeveloped(kind) => text::undeveloped(texts, kind),
        Lock::Tree(error) => text::command_error(texts, &sim_core::CommandError::Tree(error)),
        Lock::Transit(error) => text::command_error(texts, &sim_core::CommandError::Transit(error)),
        Lock::Module(error) => text::command_error(texts, &sim_core::CommandError::Module(error)),
    }
}

#[allow(clippy::too_many_arguments)]
fn hud_buttons(
    mouse: Res<ButtonInput<MouseButton>>,
    mut tools: ResMut<Tools>,
    mut sim: ResMut<Sim>,
    mut buttons: Query<(&HudButton, &mut BackgroundColor, &mut BorderColor), Without<progress_page::CustomLook>>,
    all_buttons: Query<&HudButton>,
    mut panels: Query<(&SubPanel, &mut Node)>,
    mut services: Query<(&HudButton, &mut Node), Without<SubPanel>>,
    board: Res<AlertBoard>,
    mut orbit: Query<&mut OrbitCamera>,
    texts: Res<Texts>,
    mut feed: ResMut<Feed>,
    labels: Query<&Children>,
    mut label_colors: Query<&mut TextColor>,
    mut icon_colors: Query<&mut ImageNode>,
    owners: Query<(&HudButton, Entity)>,
) {
    let clicked = mouse.just_released(MouseButton::Left);
    for button in &all_buttons {
        if clicked && button.hovered {
            if let Some(lock) = lock(button.action, &sim.world, tools.selected) {
                // Extension sans place : proposer de démolir ce qui gêne.
                if let (Lock::Module(sim_core::ModuleError::NoRoom), Action::Module(module, true), Some(Selected::Service(id))) =
                    (lock, button.action, tools.selected)
                {
                    let service = sim.world.services().iter().find(|s| s.id == id).copied();
                    if let Some(conflict) = service.and_then(|s| Conflict::extension(&sim.world, &s, module)) {
                        tools.conflict = Some(conflict);
                        break;
                    }
                }
                feed.push(lock_text(&texts, lock), true);
                // Un service à acheter : l'arbre s'ouvre.
                if matches!(lock, Lock::Undeveloped(_)) {
                    tools.development_open = true;
                }
                break;
            }
            if button.action == Action::NextAlert {
                show_next_alert(&mut tools, &sim.world, &board, &mut orbit);
            }
            apply(button.action, &mut tools, &mut sim);
            break;
        }
    }
    for (button, mut color, mut edge) in &mut buttons {
        let active = is_active(button.action, &tools, &sim);
        let wanted = if lock(button.action, &sim.world, tools.selected).is_some() {
            BUTTON_LOCKED
        } else if active {
            BUTTON_ACTIVE
        } else if button.hovered {
            BUTTON_HOVER
        } else {
            BUTTON
        };
        if color.0 != wanted {
            color.0 = wanted;
        }
        let border = if active {
            ACCENT
        } else if button.hovered {
            ACCENT.with_alpha(0.45)
        } else {
            BUTTON_EDGE
        };
        if edge.top != border {
            *edge = BorderColor::all(border);
        }
    }
    // Libellé grisé tant que le bouton est verrouillé.
    for (button, entity) in &owners {
        if !lockable(button.action) {
            continue;
        }
        let wanted = if lock(button.action, &sim.world, tools.selected).is_some() { TEXT_DIM.with_alpha(0.55) } else { TEXT };
        for child in labels.get(entity).into_iter().flatten() {
            if let Ok(mut color) = label_colors.get_mut(*child) {
                if color.0 != wanted {
                    color.0 = wanted;
                }
            }
            if let Ok(mut icon) = icon_colors.get_mut(*child) {
                if icon.color != wanted {
                    icon.color = wanted;
                }
            }
        }
    }
    for (button, mut node) in &mut services {
        let shown = match button.action {
            Action::Service(kind) => kind.group() == tools.service_group,
            // Routes : la famille choisie ; les profils en travers à partir
            // des règles 32.
            Action::Road(i) => {
                let spec = RoadSpec::CATALOGUE[i].1;
                spec.family() == tools.road_family && (spec.features.is_empty() || sim.world.rules() >= sim_core::PROFILE_RULES)
            }
            Action::Interchange(_) => tools.road_family == sim_core::RoadFamily::Highways,
            Action::Junction(edit) => sim.world.junction_on() && (!edit.needs_turn_rules() || sim.world.roads().turn_rules()),
            _ => continue,
        };
        let display = if shown { Display::Flex } else { Display::None };
        if node.display != display {
            node.display = display;
        }
    }
    for (panel, mut node) in &mut panels {
        let display = if tools.open == Some(panel.0) { Display::Flex } else { Display::None };
        if node.display != display {
            node.display = display;
        }
    }
}

fn hud_keys(
    keys: Res<ButtonInput<KeyCode>>,
    letters: Res<ButtonInput<Key>>,
    mut sim: ResMut<Sim>,
    mut tools: ResMut<Tools>,
    mut pause: ResMut<crate::screens::PauseMenu>,
) {
    // Échap : d'abord fermer l'arbre, annuler le geste, l'outil, le
    // sous-menu ; sinon pause.
    if keys.just_pressed(KeyCode::Escape) && tools.development_open && !pause.open {
        tools.development_open = false;
        return;
    }
    if keys.just_pressed(KeyCode::Escape) {
        let busy = pause.open || tools.controller.tool != Tool::Select || tools.open.is_some() || tools.selected.is_some();
        if pause.open || !busy {
            pause.toggle_requested = true;
            return;
        }
        if tools.selected.is_some() && tools.controller.tool == Tool::Select && tools.open.is_none() {
            tools.selected = None;
            return;
        }
    }
    if pause.open {
        return;
    }
    // Touche logique : le Z est ailleurs sur un clavier AZERTY.
    let ctrl = keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::ControlRight);
    if ctrl && letters.just_pressed(Key::Character("z".into())) {
        sim.world.queue(Command::Undo);
    }
    if keys.just_pressed(KeyCode::Space) {
        sim.speed = if sim.speed == 0 { sim.resume_speed.max(1) } else { 0 };
    }
    for (key, speed) in [(KeyCode::Digit1, 1u8), (KeyCode::Digit2, 2), (KeyCode::Digit3, 3)] {
        if keys.just_pressed(key) {
            sim.speed = speed;
        }
    }
    if sim.speed > 0 {
        sim.resume_speed = sim.speed;
    }
    if keys.just_pressed(KeyCode::Escape) && !tools.controller.cancel() {
        tools.open = None;
    }
    if tools.controller.tool == Tool::Select && keys.just_pressed(KeyCode::Escape) {
        tools.open = None;
    }
}

/// Point du sol sous le curseur, dans la carte jouable : on borne le rayon à
/// l'emprise de la carte (hors carte, le relief procédural est coûteux et les
/// outils n'y construisent pas), on avance par pas croissants, puis on affine
/// par dichotomie.
fn ground_under_cursor(world: &World, ray: Ray3d) -> Option<[f32; 2]> {
    let (w, h) = crate::nature::play_size_m(world);
    let (o, d) = (ray.origin, *ray.direction);
    // Intervalle du rayon au-dessus du rectangle [0, w] × [0, h].
    let mut range = (0.0f32, 20_000.0f32);
    for (origin, dir, max) in [(o.x, d.x, w), (o.z, d.z, h)] {
        if dir.abs() < 1e-6 {
            if origin < 0.0 || origin > max {
                return None;
            }
            continue;
        }
        let (a, b) = ((0.0 - origin) / dir, (max - origin) / dir);
        range = (range.0.max(a.min(b)), range.1.min(a.max(b)));
    }
    if range.0 >= range.1 {
        return None;
    }
    let height = |t: f32| {
        let p = ray.get_point(t);
        p.y - ground_altitude_m(world, p.x, p.z)
    };
    let (mut t0, mut t) = (range.0, range.0);
    while t <= range.1 {
        if height(t) <= 0.0 {
            let mut t1 = t;
            for _ in 0..20 {
                let mid = (t0 + t1) * 0.5;
                if height(mid) > 0.0 { t0 = mid } else { t1 = mid }
            }
            let p = ray.get_point(t1);
            return Some([p.x, p.z]);
        }
        t0 = t;
        t += (t * 0.01).max(1.0);
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn tool_input(
    windows: Query<&Window>,
    cameras: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    mouse: Res<ButtonInput<MouseButton>>,
    over: Res<PointerOverHud>,
    mut sim: ResMut<Sim>,
    mut tools: ResMut<Tools>,
    mut right_drag: Local<f32>,
    motion: Res<bevy::input::mouse::AccumulatedMouseMotion>,
    test: Res<ToolTest>,
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
) {
    if test.active {
        return;
    }
    // Maj : tracé libre, sans accroche (nœuds et routes exceptés).
    let free = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    if tools.controller.free != free {
        tools.controller.free = free;
    }
    // Page précédente / suivante : hauteur voulue des routes.
    for (key, steps) in [(KeyCode::PageUp, 1), (KeyCode::PageDown, -1)] {
        if keys.just_pressed(key) {
            tools.controller.raise(steps);
        }
    }
    let cursor = windows.iter().next().and_then(Window::cursor_position);
    if tools.controller.tool == Tool::Select {
        tools.cursor = None;
        tools.ghost = None;
        // Sans outil : un clic (sans glisser) inspecte un bâtiment ou une route.
        if mouse.just_pressed(MouseButton::Left) && !over.0 {
            tools.press_at = cursor;
        }
        if mouse.just_released(MouseButton::Left) {
            let pressed = tools.press_at.take();
            if let (Some(from), Some(to)) = (pressed, cursor) {
                if from.distance(to) < 5.0 && !over.0 {
                    let ground = cameras
                        .iter()
                        .next()
                        .and_then(|(camera, transform)| camera.viewport_to_world(transform, to).ok().and_then(|ray| ground_under_cursor(&sim.world, ray)));
                    tools.selected = ground.and_then(|g| pick(&sim.world, g));
                }
            }
        }
        return;
    }
    let ground = cursor.and_then(|c| {
        let (camera, transform) = cameras.iter().next()?;
        let ray = camera.viewport_to_world(transform, c).ok()?;
        ground_under_cursor(&sim.world, ray)
    });
    let tools = &mut *tools;
    tools.cursor = if over.0 { None } else { ground };
    if tools.controller.tool == Tool::Select {
        tools.ghost = None;
        return;
    }
    // Clic droit sans glisser : annuler (le glisser tourne la caméra).
    if mouse.pressed(MouseButton::Right) {
        *right_drag += motion.delta.length();
    }
    if mouse.just_released(MouseButton::Right) {
        if *right_drag < 6.0 && !tools.controller.cancel() {
            tools.open = None;
        }
        if tools.controller.tool == Tool::Select {
            tools.open = None;
        }
        *right_drag = 0.0;
    }
    if over.0 {
        tools.ghost = None;
        return;
    }
    if mouse.just_pressed(MouseButton::Left) {
        tools.controller.press(ground);
    }
    if mouse.pressed(MouseButton::Left) {
        tools.controller.drag(ground, time.delta_secs());
    }
    if mouse.just_released(MouseButton::Left) {
        let world = &sim.world;
        let commands = tools.controller.release(world, ground);
        for command in commands {
            sim.world.queue(command);
        }
        // Route sur des extensions : proposer de les démolir.
        if let Some(conflict) = tools.controller.conflict.take() {
            tools.conflict = Some(Conflict::road(conflict));
        }
    }
    tools.ghost = Some(tools.controller.ghost(&sim.world, ground));
}

/// Bâtiment sur la tuile visée, sinon route sous le point.
fn pick(world: &World, ground: [f32; 2]) -> Option<Selected> {
    if let Some(id) = city_ui::tools::stop_under(world, ground) {
        return Some(Selected::BusStop(id));
    }
    if let Some(tile) = world.building_tile_at(city_ui::tools::point(ground)) {
        return Some(Selected::Building(tile));
    }
    if let Some(service) = world.service_at(city_ui::tools::point(ground)) {
        return Some(Selected::Service(service.id));
    }
    city_ui::tools::road_under(world, ground).map(Selected::Road).or_else(|| city_ui::tools::line_under(world, ground).map(Selected::Line))
}

/// Contenu d'un panneau : titre et lignes (libellé, valeur).
fn panel_content(kind: PanelKind, tools: &Tools, world: &World, texts: &Texts) -> Option<(String, Vec<(String, String)>)> {
    let pct = |v: f32| texts.format("info-percent", &[("percent", Arg::from((v * 100.0).round()))]);
    match kind {
        PanelKind::Alerts => None,
        PanelKind::Progression => progression_content(tools, world, texts),
        PanelKind::Lines => transit::lines_content(tools, world, texts),
        PanelKind::Budget => {
            if !tools.budget_open {
                return None;
            }
            let estimate = world.budget_estimate();
            let signed = |cents: i64| {
                let sign = if cents < 0 { "−" } else { "+" };
                texts.format("money-signed", &[("sign", Arg::from(sign)), ("value", Arg::from(text::number(texts, cents.abs() / 100)))])
            };
            let last = world.treasury().last_breakdown;
            Some((
                texts.text("budget-title"),
                vec![
                    (texts.text("budget-funds"), text::money(texts, world.treasury().funds_cents)),
                    (texts.text("budget-this-month"), String::new()),
                    (texts.text("budget-residential-tax"), signed(estimate.residential_tax_cents)),
                    (texts.text("budget-business-tax"), signed(estimate.business_tax_cents)),
                    (texts.text("budget-resources"), signed(estimate.resource_income_cents)),
                    (texts.text("budget-road-upkeep"), signed(-estimate.road_upkeep_cents)),
                    (texts.text("budget-building-upkeep"), signed(-estimate.building_upkeep_cents)),
                    (texts.text("budget-snow"), signed(-estimate.snow_clearing_cents)),
                    (texts.text("budget-services"), signed(-estimate.service_upkeep_cents)),
                    (texts.text("budget-education"), signed(estimate.education_income_cents)),
                    (texts.text("budget-power-sales"), signed(estimate.power_sales_cents)),
                    (texts.text("budget-power-purchases"), signed(-estimate.power_purchases_cents)),
                ]
                .into_iter()
                .chain(
                    world
                        .transit_on()
                        .then(|| {
                            [
                                (texts.text("budget-transit-fares"), signed(estimate.transit_fares_cents)),
                                (texts.text("budget-transit-upkeep"), signed(-estimate.transit_upkeep_cents)),
                            ]
                        })
                        .into_iter()
                        .flatten(),
                )
                .chain(
                    world
                        .taxis_on()
                        .then(|| {
                            [
                                (texts.text("budget-taxi-fares"), signed(estimate.taxi_fares_cents)),
                                (texts.text("budget-coach-fares"), signed(estimate.coach_fares_cents)),
                            ]
                        })
                        .into_iter()
                        .flatten(),
                )
                .chain(world.rails_on().then(|| (texts.text("budget-train-fares"), signed(estimate.train_fares_cents))))
                .chain(
                    world
                        .ferries_on()
                        .then(|| {
                            [
                                (texts.text("budget-ferry-fares"), signed(estimate.ferry_fares_cents)),
                                (texts.text("budget-marina-income"), signed(estimate.marina_income_cents)),
                            ]
                        })
                        .into_iter()
                        .flatten(),
                )
                .chain(world.air_on().then(|| (texts.text("budget-air-fares"), signed(estimate.air_fares_cents))))
                .chain(world.freight_on().then(|| (texts.text("budget-freight-fees"), signed(estimate.freight_fees_cents))))
                .chain([
                    (texts.text("budget-works"), signed(-estimate.works_cents)),
                    (texts.text("budget-net"), signed(estimate.net_cents())),
                    (texts.text("budget-last-month"), signed(last.net_cents())),
                ])
                // Postes nuls masqués (sauf le bilan).
                .filter(|(label, value)| *value != signed(0) || *label == texts.text("budget-net") || *label == texts.text("budget-last-month"))
                .collect(),
            ))
        }
        PanelKind::Info => match tools.selected? {
            Selected::Building(tile) => {
                let id = world.buildings().at(tile)?;
                let b = world.buildings().get(id)?;
                let (stage, _) = b.stage(world.current_tick());
                let progress = b.construction_progress(world.current_tick());
                let land = world.overlay_cell(Overlay::LandValue, tile).map_or(0.0, |v| v.to_f32());
                // Surélévation (règles 27) : livré, mais en travaux.
                let status = match b.renovation(world.current_tick()) {
                    Some(done) => texts.format(
                        "construction-progress",
                        &[("stage", Arg::from(texts.text("construction-raising"))), ("percent", Arg::from((done.to_f32() * 100.0).round() as i32))],
                    ),
                    None => text::construction(texts, stage, progress),
                };
                let mut rows = vec![
                    (texts.text("info-type"), text::building_kind(texts, b.kind)),
                    (texts.text("info-status"), status),
                    (texts.text("info-level"), text::number(texts, i64::from(b.level))),
                    (texts.text("info-capacity"), text::number(texts, i64::from(b.capacity))),
                ];
                if b.is_household() {
                    rows.push((texts.text("info-residents"), text::number(texts, i64::from(b.occupants))));
                } else {
                    rows.push((texts.text("info-jobs"), text::number(texts, i64::from(if b.complete { b.capacity } else { 0 }))));
                }
                rows.push((texts.text("info-land-value"), pct(land)));
                if b.complete {
                    rows.extend(utility_rows(world, tile, texts));
                }
                let royalty = world.royalty_cents(b);
                if let Some((resource, rich)) = world.industrial_resource(tile).filter(|_| royalty > 0) {
                    let name = texts.text(resource.message_key());
                    rows.push((
                        texts.text("info-resource"),
                        texts.format("info-resource-value", &[("name", Arg::from(name)), ("percent", Arg::from((rich.to_f32() * 100.0).round()))]),
                    ));
                    rows.push((texts.text("info-royalty"), text::money(texts, royalty)));
                }
                Some((texts.text("info-building"), rows))
            }
            Selected::Service(id) => service_card(world, id, texts),
            Selected::Line(id) => line_card(world, id, texts),
            Selected::BusLine(id) => transit::line_card(world, id, texts),
            Selected::BusStop(id) => transit::stop_card(world, id, texts),
            Selected::Road(segment) => {
                let seg = world.roads().segment(segment)?;
                let now = world.current_tick();
                let status = if seg.is_open(now) {
                    texts.text("info-open")
                } else {
                    texts.format("road-under-construction", &[("percent", Arg::from((seg.construction_progress(now).to_f32() * 100.0).round()))])
                };
                let mut rows = vec![
                    (texts.text("info-status"), status),
                    (texts.text("info-length"), texts.format("unit-meters", &[("value", Arg::from(seg.length_m.to_f32().round()))])),
                    (texts.text("info-speed"), texts.format("road-speed-limit", &[("speed", Arg::from(seg.spec.speed_kph))])),
                    (
                        texts.text("info-lanes"),
                        texts.format("info-lanes-value", &[("forward", Arg::from(seg.spec.forward_lanes)), ("backward", Arg::from(seg.spec.backward_lanes))]),
                    ),
                ];
                // Règles 37 : état de la chaussée, et ce qu'il coûte en vitesse.
                if world.roads().wear_rules() {
                    let roads = world.roads();
                    let percent = (u64::from(roads.wear_ppm(segment)) * 100 / u64::from(sim_core::wear::FULL_PPM)) as u32;
                    let key = ["road-condition-good", "road-condition-cracked", "road-condition-damaged"][usize::from(roads.wear_stage(segment))];
                    let slow = roads.wear_slowdown_percent(segment);
                    let mut value = texts.format(key, &[("percent", Arg::from(percent))]);
                    if slow > 0 {
                        value.push_str(" · ");
                        value.push_str(&texts.format("road-condition-slow", &[("percent", Arg::from(slow))]));
                    }
                    rows.push((texts.text("info-condition"), value));
                }
                Some((text::road_type(texts, seg.spec), rows))
            }
        },
    }
}

/// Courant, eau, égouts et pollution d'un bâtiment (ce qui compte dans
/// cette partie).
fn utility_rows(world: &World, tile: TileId, texts: &Texts) -> Vec<(String, String)> {
    use sim_core::Problem;
    let problems = world.building_problems(tile);
    let state = |problem: Problem| texts.text(if problems.contains(problem) { "info-no" } else { "info-yes" });
    let mut rows = Vec::new();
    if world.power().is_some() {
        rows.push((texts.text("info-electricity"), state(Problem::NoPower)));
    }
    if world.water().is_some() {
        let tap = match world.tap(tile) {
            sim_core::waterworks::Tap::Clean => "info-water-clean",
            sim_core::waterworks::Tap::Polluted => "info-water-polluted",
            sim_core::waterworks::Tap::Dry => "info-water-none",
        };
        rows.push((texts.text("info-water"), texts.text(tap)));
        rows.push((texts.text("info-sewage"), state(Problem::NoSewage)));
    }
    if let Some(garbage) = world.garbage() {
        let key = if problems.contains(Problem::Garbage) {
            "info-garbage-piled"
        } else if world.buildings().at(tile).and_then(|id| garbage.served_by(id.index())).is_some() {
            "info-garbage-collected"
        } else {
            "info-garbage-waiting"
        };
        let kg = garbage.waiting_at_kg(tile.index());
        rows.push((texts.text("info-garbage"), texts.format(key, &[("kg", Arg::from(text::number(texts, kg as i64)))])));
    }
    if let Some(health) = world.health() {
        let building = world.buildings().at(tile).and_then(|id| world.buildings().get(id).map(|b| (id.index(), b.is_household())));
        if let Some((slot, true)) = building {
            let (sick, bodies) = (health.sick_at(slot), health.bodies_at(slot));
            let value = if bodies > 0 {
                texts.format("info-health-mourning", &[("count", Arg::from(bodies))])
            } else if sick > 0 {
                texts.format("info-health-sick", &[("count", Arg::from(sick))])
            } else {
                texts.text("info-health-good")
            };
            rows.push((texts.text("info-health"), value));
            let care = health.care_of(slot).and_then(|i| world.services().get(i)).map_or_else(|| texts.text("info-none"), |s| texts.text(s.kind.message_key()));
            rows.push((texts.text("info-care"), care));
        }
    }
    if let Some(fire) = world.fire() {
        if let Some(id) = world.buildings().at(tile).filter(|id| world.buildings().get(*id).is_some_and(|b| b.complete)) {
            let slot = id.index();
            let value = match fire.blaze(slot) {
                Some(blaze) if blaze.fighting(world.current_tick()) => texts.format("info-fire-fighting", &[("percent", Arg::from(blaze.damage / 10))]),
                Some(blaze) => texts.format("info-fire-burning", &[("percent", Arg::from(blaze.damage / 10))]),
                None => fire
                    .response_ms(slot)
                    .map_or_else(|| texts.text("info-fire-none"), |ms| texts.format("info-fire-response", &[("minutes", Arg::from(ms.div_ceil(60_000)))])),
            };
            rows.push((texts.text("info-fire"), value));
        }
    }
    if let Some(education) = world.education() {
        if let Some(id) = world.buildings().at(tile).filter(|id| world.buildings().get(*id).is_some_and(|b| b.complete && b.is_household())) {
            let slot = id.index();
            let (pupils, enrolled) = (education.pupils_at(slot), education.enrolled_at(slot));
            for (level, key) in ["info-pupils-elementary", "info-pupils-high", "info-pupils-higher"].into_iter().enumerate() {
                if pupils[level] == 0 {
                    continue;
                }
                let school = education.school_of(slot, level).and_then(|i| world.services().get(i)).map(|s| texts.text(s.kind.message_key()));
                let value = match school {
                    Some(name) if enrolled[level] == pupils[level] => {
                        texts.format("info-pupils-enrolled", &[("count", Arg::from(pupils[level])), ("school", Arg::from(name))])
                    }
                    _ => texts.format("info-pupils-missing", &[("missing", Arg::from(pupils[level] - enrolled[level])), ("count", Arg::from(pupils[level]))]),
                };
                rows.push((texts.text(key), value));
            }
        }
    }
    if let Some(police) = world.police() {
        if let Some(id) = world.buildings().at(tile).filter(|id| world.buildings().get(*id).is_some_and(|b| b.complete)) {
            let slot = id.index();
            let cases = police.cases_at(slot);
            let value = if police.is_unsafe(slot) {
                texts.format("info-safety-unsafe", &[("count", Arg::from(cases))])
            } else if cases > 0 {
                texts.format("info-safety-cases", &[("count", Arg::from(cases))])
            } else {
                texts.text("info-safety-safe")
            };
            rows.push((texts.text("info-safety"), value));
            let patrol =
                police.patrolled_by(slot).and_then(|i| world.services().get(i)).map_or_else(|| texts.text("info-none"), |s| texts.text(s.kind.message_key()));
            rows.push((texts.text("info-patrol"), patrol));
        }
    }
    if world.pollution().is_some() {
        let exposure = world.exposure_at(tile).to_f32();
        rows.push((texts.text("info-pollution"), texts.format("info-percent", &[("percent", Arg::from((exposure * 100.0).round()))])));
    }
    rows
}

/// Fiche d'un service : entretien, production, consommation, pollution.
fn service_card(world: &World, id: u32, texts: &Texts) -> Option<(String, Vec<(String, String)>)> {
    let index = world.services().iter().position(|s| s.id == id)?;
    let service = &world.services()[index];
    let kind = service.kind;
    let per_month = |cents: i64| texts.format("info-per-month", &[("value", Arg::from(text::money(texts, cents)))]);
    let mw = |kw: u64| (kw as f64 / 100.0).round() / 10.0;
    let mut rows = vec![(texts.text("info-type"), texts.text(kind.group().message_key()))];
    let consumes = kind.power_demand_kw() > 0
        || (kind.group() == ServiceGroup::Water && kind.water_needs_power())
        || kind.garbage_needs_power()
        || kind.health_needs_power();
    if consumes && world.power().is_some() {
        let key = if world.service_problems(index).contains(sim_core::Problem::NoPower) { "info-unpowered" } else { "info-powered" };
        rows.push((texts.text("info-status"), texts.text(key)));
    }
    let upkeep = service.total_upkeep_cents();
    if upkeep > 0 {
        rows.push((texts.text("info-upkeep"), per_month(upkeep)));
    }
    if !service.modules.is_empty() {
        let names: Vec<String> = service.modules.iter().map(|b| texts.text(b.module.message_key())).collect();
        rows.push((texts.text("info-modules"), names.join(", ")));
    }
    let peak = service.power_peak_kw();
    if peak > 0 {
        let now = world.service_output_kw(service);
        rows.push((
            texts.text("info-production"),
            texts.format("info-power-value", &[("now", Arg::from(mw(u64::from(now)))), ("peak", Arg::from(mw(u64::from(peak))))]),
        ));
    }
    if kind.power_demand_kw() > 0 {
        rows.push((texts.text("info-consumption"), texts.format("info-kw", &[("value", Arg::from(kind.power_demand_kw()))])));
    }
    if kind == ServiceKind::TransformerStation {
        rows.push((texts.text("info-throughput"), texts.format("info-mw", &[("value", Arg::from(mw(u64::from(sim_core::transmission::TRANSFORMER_KW))))])));
    }
    if kind.is_battery() {
        let stored = world.power().map_or(0, |p| p.battery_kwh(id));
        rows.push((
            texts.text("info-charge"),
            texts.format("info-mwh-value", &[("stored", Arg::from(mw(stored))), ("capacity", Arg::from(mw(service.battery_capacity_kwh())))]),
        ));
    }
    let m3 = |l: u64| text::number(texts, (l / 1_000) as i64);
    if kind.water_peak_l() > 0 {
        let flow = world.water().map_or(0, |w| w.flow_l(index));
        rows.push((
            texts.text("info-water-output"),
            texts.format("info-water-value", &[("now", Arg::from(m3(flow))), ("peak", Arg::from(m3(service.water_peak_l())))]),
        ));
        if world.water().is_some_and(|w| w.intake_polluted(index)) {
            rows.push((texts.text("info-intake"), texts.text("info-water-polluted")));
        }
    }
    if kind.sewage_capacity_l() > 0 {
        rows.push((texts.text("info-sewage-capacity"), texts.format("info-m3-day", &[("value", Arg::from(m3(service.sewage_capacity_l())))])));
    }
    let (air, reach) = service.air_emission();
    if air > 0 {
        let meters = reach * sim_core::pollution::CELL_TILES as i32 * world.config().tile_size_m;
        rows.push((
            texts.text("info-air-emission"),
            texts.format("info-air-value", &[("percent", Arg::from(f64::from(air) / 10.0)), ("meters", Arg::from(meters))]),
        ));
    }
    if service.garbage_trucks() > 0 {
        let t = |kg: u64| Arg::from((kg as f64 / 100.0).round() / 10.0);
        let rate = world.garbage().map_or(0, |g| g.rate_kg_day(index));
        rows.push((texts.text("info-trucks"), service.garbage_trucks().to_string()));
        rows.push((texts.text("info-garbage-collection"), texts.format("info-tonnes-day-value", &[("now", t(rate)), ("peak", t(service.collect_kg_day()))])));
        let room = service.landfill_capacity_kg();
        if room > 0 {
            let stored = world.garbage().map_or(0, |g| g.stored_kg(id));
            rows.push((texts.text("info-landfill"), texts.format("info-tonnes-value", &[("now", t(stored)), ("peak", t(room))])));
        }
    }
    let vehicles = service.ambulances() + kind.hearses();
    if vehicles > 0 {
        let rate = world.health().map_or(0, |h| h.rate_per_day(index));
        let (label, value, peak) = if service.ambulances() > 0 {
            ("info-ambulances", "info-patients-value", service.patients_per_day())
        } else {
            ("info-hearses", "info-bodies-value", service.bodies_per_day())
        };
        rows.push((texts.text(label), vehicles.to_string()));
        rows.push((texts.text("info-health-service"), texts.format(value, &[("now", Arg::from(rate)), ("peak", Arg::from(peak))])));
        if service.graves() > 0 {
            let used = world.health().map_or(0, |h| h.graves_used(id));
            rows.push((texts.text("info-graves"), texts.format("info-graves-value", &[("now", Arg::from(used)), ("peak", Arg::from(service.graves()))])));
        }
    }
    if service.fire_trucks() > 0 {
        let fire = world.fire();
        let out = fire.map_or(0, |f| f.out_of(index, world.current_tick()));
        rows.push((
            texts.text("info-fire-trucks"),
            texts.format("info-trucks-out-value", &[("out", Arg::from(out)), ("total", Arg::from(service.fire_trucks()))]),
        ));
        rows.push((texts.text("info-fires-put-out"), fire.map_or(0, |f| f.put_out_today(index)).to_string()));
    }
    if service.school_places() > 0 {
        let students = world.education().map_or(0, |e| e.students(index));
        rows.push((
            texts.text("info-students"),
            texts.format("info-graves-value", &[("now", Arg::from(students)), ("peak", Arg::from(service.school_places()))]),
        ));
        if kind.school_buses() > 0 {
            rows.push((texts.text("info-school-buses"), kind.school_buses().to_string()));
        }
    }
    if service.patrol_cars() > 0 {
        rows.push((texts.text("info-patrol-cars"), service.patrol_cars().to_string()));
        let rate = world.police().map_or(0, |p| p.rate_per_day(index));
        rows.push((
            texts.text("info-health-service"),
            texts.format("info-cases-value", &[("now", Arg::from(rate)), ("peak", Arg::from(service.cases_per_day()))]),
        ));
    }
    if service.jail_places() > 0 {
        let held = world.police().map_or(0, |p| p.held(id));
        let label = if kind == sim_core::ServiceKind::Prison { "info-inmates" } else { "info-cells" };
        rows.push((texts.text(label), texts.format("info-graves-value", &[("now", Arg::from(held)), ("peak", Arg::from(service.jail_places()))])));
    }
    let ground = kind.ground_emission();
    if ground > 0 {
        rows.push((texts.text("info-ground-emission"), texts.format("info-ground-value", &[("percent", Arg::from(f64::from(ground) / 10.0))])));
    }
    match kind {
        ServiceKind::TaxiDepot => rows.extend(transit::taxi_rows(world, texts)),
        ServiceKind::BusStation => rows.extend(transit::coach_rows(world, id, texts)),
        ServiceKind::TramDepot => rows.extend(transit::tram_rows(world, texts)),
        ServiceKind::TrainStation => rows.extend(transit::train_rows(world, id, texts)),
        ServiceKind::SubwayStation => rows.extend(transit::metro_rows(world, texts)),
        ServiceKind::FerryPort => rows.extend(transit::ship_rows(world, id, texts)),
        ServiceKind::Marina => rows.extend(transit::marina_rows(world, texts)),
        ServiceKind::Airfield | ServiceKind::RegionalAirport | ServiceKind::InternationalAirport => rows.extend(transit::airport_rows(world, id, texts)),
        ServiceKind::CargoStation | ServiceKind::CargoPort | ServiceKind::AirCargoTerminal => rows.extend(transit::freight_rows(world, id, texts)),
        _ => {}
    }
    Some((texts.text(kind.message_key()), rows))
}

/// Fiche d'une ligne haute tension.
fn line_card(world: &World, id: u32, texts: &Texts) -> Option<(String, Vec<(String, String)>)> {
    use sim_core::transmission::LineEnd;
    let line = world.power_lines().iter().find(|l| l.id == id)?;
    let end = |p: sim_core::Point| match world.line_end(p) {
        LineEnd::Service(i) => world.services().get(i).map_or_else(String::new, |s| texts.text(s.kind.message_key())),
        LineEnd::Outside => texts.text("line-end-outside"),
        LineEnd::Free if world.power_lines().iter().any(|l| l.id != id && (l.from == p || l.to == p)) => texts.text("line-end-line"),
        LineEnd::Free => texts.text("line-end-none"),
    };
    Some((
        texts.text("info-power-line"),
        vec![
            (texts.text("info-length"), texts.format("unit-meters", &[("value", Arg::from(line.length_m()))])),
            (texts.text("info-upkeep"), texts.format("info-per-month", &[("value", Arg::from(text::money(texts, line.upkeep_cents())))])),
            (texts.text("info-from"), end(line.from)),
            (texts.text("info-to"), end(line.to)),
        ],
    ))
}

/// Panneau des alertes.
fn alerts_content(tools: &Tools, board: &AlertBoard, world: &World, texts: &Texts) -> Option<(String, Vec<(String, String)>)> {
    use sim_core::AlertKind;
    if !tools.alerts_open {
        return None;
    }
    let m3 = |l: u64| text::number(texts, (l / 1_000) as i64);
    let mut rows: Vec<(String, String)> = board
        .alerts
        .iter()
        .take(PANEL_ROWS)
        .map(|a| {
            let value = match a.kind {
                AlertKind::Problem(_) => texts
                    .format("alert-residents", &[("residents", Arg::from(text::number(texts, i64::from(a.residents)))), ("buildings", Arg::from(a.buildings))]),
                AlertKind::PowerShortage { missing_kw } => texts.format("info-mw", &[("value", Arg::from((f64::from(missing_kw) / 100.0).round() / 10.0))]),
                AlertKind::WaterShortage { missing_l } => texts.format("info-m3-day", &[("value", Arg::from(m3(missing_l)))]),
                AlertKind::SewageOverflow { untreated_l } => texts.format("info-m3-day", &[("value", Arg::from(m3(untreated_l)))]),
                AlertKind::LandfillFull { count } | AlertKind::CemeteryFull { count } | AlertKind::JailsFull { count } => count.to_string(),
                AlertKind::Deficit { net_cents } => text::money(texts, net_cents),
                AlertKind::LinesDown { count } => count.to_string(),
                AlertKind::LinesFull { refused } => texts.format("alert-refused-value", &[("riders", Arg::from(text::number(texts, i64::from(refused))))]),
                AlertKind::TaxisShort { refused } => texts.format("alert-taxis-value", &[("riders", Arg::from(text::number(texts, i64::from(refused))))]),
                AlertKind::CoachesNoExit { count } => count.to_string(),
            };
            (texts.text(a.message_key()), value)
        })
        .collect();
    if rows.is_empty() {
        rows.push((texts.text("alerts-none"), String::new()));
    }
    let _ = world;
    Some((texts.text("alerts-title"), rows))
}

/// Centre la caméra sur le bâtiment de l'alerte suivante et ouvre sa fiche.
fn show_next_alert(tools: &mut Tools, world: &World, board: &AlertBoard, orbit: &mut Query<&mut OrbitCamera>) {
    let targets: Vec<TileId> = board.alerts.iter().filter_map(|a| a.at).collect();
    if targets.is_empty() {
        return;
    }
    let tile = targets[tools.alert_cursor % targets.len()];
    tools.alert_cursor = tools.alert_cursor.wrapping_add(1);
    tools.selected = Some(Selected::Building(tile));
    let [x, z] = tile_center(world, tile);
    for mut camera in orbit.iter_mut() {
        camera.glide_to(Vec3::new(x, ground_altitude_m(world, x, z), z));
    }
}

/// Centre d'une tuile (m, plan de la carte).
fn tile_center(world: &World, tile: TileId) -> [f32; 2] {
    let size = world.config().tile_size_m as f32;
    let w = world.zoning().width();
    [((tile.raw() % w) as f32 + 0.5) * size, ((tile.raw() / w) as f32 + 0.5) * size]
}

/// Icône flottante au-dessus d'un bâtiment à problème.
#[derive(Component)]
struct ProblemIcon;

/// Icônes affichées au plus (les plus proches de la caméra).
const MAX_ICONS: usize = 300;
/// Distance maximale d'une icône à la caméra (m).
const ICON_RANGE_M: f32 = 1_400.0;
/// Côté d'une icône (m).
const ICON_SIZE_M: f32 = 4.5;

#[derive(Default)]
struct IconState {
    /// Maillages : coupure, sans eau, eau polluée, sans égouts, pollution.
    meshes: Vec<Handle<Mesh>>,
    /// Matériaux : normal, puis teinté (eau polluée).
    materials: Vec<Handle<StandardMaterial>>,
    pool: Vec<Entity>,
    shown: Option<u64>,
}

/// Pictogramme (atlas des services, 4 × 4) et matériau de chaque problème.
const fn problem_look(problem: sim_core::Problem) -> (usize, usize) {
    use sim_core::Problem;
    match problem {
        Problem::NoPower => (5, 0),
        Problem::NoWater => (6, 0),
        Problem::PollutedWater => (6, 1),
        Problem::NoSewage => (7, 0),
        Problem::Garbage => (7, 2),
        Problem::Sick => (2, 0),
        Problem::Mourning => (11, 0),
        Problem::Crime => (0, 0),
        Problem::Burning => (1, 0),
        Problem::NoSchool => (3, 0),
        // Arbre jauni : pas le cône de chantier, qui se lit « travaux ».
        Problem::Pollution => (13, 1),
    }
}

/// Icônes au-dessus des bâtiments (et services) à problème, tournées vers la
/// caméra.
#[allow(clippy::too_many_arguments)]
fn problem_icons(
    mut commands: Commands,
    sim: Res<Sim>,
    board: Res<AlertBoard>,
    cameras: Query<&GlobalTransform, With<Camera3d>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut state: Local<IconState>,
    mut icons: Query<(&mut Transform, &mut Visibility, &mut Mesh3d, &mut MeshMaterial3d<StandardMaterial>), With<ProblemIcon>>,
) {
    let Some(eye) = cameras.iter().next().map(GlobalTransform::translation) else { return };
    if state.meshes.is_empty() {
        let atlas = Image::from_buffer(
            include_bytes!("../assets/urban/51_pictos_services.jpg"),
            bevy::image::ImageType::Extension("jpg"),
            bevy::image::CompressedImageFormats::NONE,
            true,
            bevy::image::ImageSampler::Default,
            bevy::asset::RenderAssetUsages::RENDER_WORLD,
        )
        .expect("pictogrammes illisibles");
        let atlas = images.add(atlas);
        // Blanc, brun (eau polluée), vert (déchets).
        for tint in [Color::WHITE, Color::srgb(0.72, 0.55, 0.32), Color::srgb(0.45, 0.9, 0.4)] {
            state.materials.push(materials.add(StandardMaterial {
                base_color: tint,
                base_color_texture: Some(atlas.clone()),
                unlit: true,
                cull_mode: None,
                ..default()
            }));
        }
        for problem in sim_core::Problem::ALL {
            let (icon, _) = problem_look(problem);
            let (u0, v0) = ((icon % 4) as f32 / 4.0 + 0.004, (3 - icon / 4) as f32 / 4.0 + 0.004);
            let (u1, v1) = (u0 + 0.242, v0 + 0.242);
            // Pastille ronde (le carré plein masquait trop les façades).
            let h = ICON_SIZE_M / 2.0;
            let (cu, cv, ru, rv) = ((u0 + u1) * 0.5, (v0 + v1) * 0.5, (u1 - u0) * 0.5, (v1 - v0) * 0.5);
            let n = 20;
            let mut positions = vec![[0.0, 0.0, 0.0]];
            let mut uvs = vec![[cu, cv]];
            let mut indices = Vec::new();
            for k in 0..n {
                let a = k as f32 / n as f32 * std::f32::consts::TAU;
                let (c, s) = (a.cos(), a.sin());
                positions.push([h * c, h * s, 0.0]);
                // Image : v croît vers le bas.
                uvs.push([cu + ru * c, cv - rv * s]);
                indices.extend([0, 1 + k, 1 + (k + 1) % n]);
            }
            let mut mesh = Mesh::new(bevy::mesh::PrimitiveTopology::TriangleList, bevy::asset::RenderAssetUsages::RENDER_WORLD);
            mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0.0, 0.0, 1.0]; positions.len()]);
            mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
            mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
            mesh.insert_indices(bevy::mesh::Indices::U32(indices));
            state.meshes.push(meshes.add(mesh));
        }
    }
    let world = &sim.world;
    if state.shown != board.at_tick {
        state.shown = board.at_tick;
        // Les plus proches de la caméra d'abord.
        let mut wanted: Vec<(f32, Vec3, sim_core::Problem)> = Vec::new();
        let mut push = |x: f32, z: f32, top: f32, problem| {
            let d = Vec2::new(x - eye.x, z - eye.z).length();
            if d <= ICON_RANGE_M {
                wanted.push((d, Vec3::new(x, ground_altitude_m(world, x, z) + top, z), problem));
            }
        };
        for (tile, problems) in &board.troubled {
            let Some(problem) = problems.worst() else { continue };
            let Some(b) = world.buildings().at(*tile).and_then(|id| world.buildings().get(id)) else { continue };
            let (arch, floors) = urban::archetype(b.kind, world.building_density(b));
            let [x, z] = tile_center(world, *tile);
            // Au-dessus du panache de fumée pour un feu.
            let above = if problem == sim_core::Problem::Burning { 60.0 } else { 6.0 };
            push(x, z, urban::archetype_height_m(arch, floors).max(8.0) + above, problem);
        }
        for [x, z] in &board.services {
            push(*x, *z, 26.0, sim_core::Problem::NoPower);
        }
        wanted.sort_by(|a, b| a.0.total_cmp(&b.0));
        wanted.truncate(MAX_ICONS);
        while state.pool.len() < wanted.len() {
            let entity = commands
                .spawn((
                    ProblemIcon,
                    Mesh3d(state.meshes[0].clone()),
                    MeshMaterial3d(state.materials[0].clone()),
                    Transform::default(),
                    Visibility::Hidden,
                    bevy::light::NotShadowCaster,
                ))
                .id();
            state.pool.push(entity);
        }
        for (k, entity) in state.pool.clone().into_iter().enumerate() {
            let Ok((mut transform, mut visibility, mut mesh, mut material)) = icons.get_mut(entity) else { continue };
            match wanted.get(k) {
                Some((_, at, problem)) => {
                    let index = sim_core::Problem::ALL.iter().position(|p| p == problem).unwrap_or(0);
                    mesh.0 = state.meshes[index].clone();
                    material.0 = state.materials[problem_look(*problem).1].clone();
                    transform.translation = *at;
                    *visibility = Visibility::Visible;
                }
                None => *visibility = Visibility::Hidden,
            }
        }
    }
    // Face à la caméra, debout.
    for (mut transform, visibility, ..) in &mut icons {
        if *visibility == Visibility::Hidden {
            continue;
        }
        let d = eye - transform.translation;
        transform.rotation = Quat::from_rotation_y(d.x.atan2(d.z));
        // Taille apparente à peu près constante : discrète de près, encore
        // lisible de loin.
        transform.scale = Vec3::splat((d.length() / 260.0).clamp(0.5, 2.6));
    }
}

/// Relève les alertes de temps en temps (le parcours des bâtiments coûte).
fn refresh_alerts(sim: Res<Sim>, mut board: ResMut<AlertBoard>, mut tools: ResMut<Tools>, mut inspected: Local<bool>) {
    let world = &sim.world;
    // `CITYMAYOR_PANEL=service` : fiche de la première centrale (captures) ;
    // `CITYMAYOR_PANEL=landfill` : fiche de la première décharge.
    if !*inspected && world.current_tick().raw() > 0 {
        let panel = std::env::var("CITYMAYOR_PANEL").unwrap_or_default();
        let wanted = |s: &&sim_core::Service| match panel.as_str() {
            "service" => s.kind.power_peak_kw() > 0,
            "landfill" => s.kind.garbage_trucks() > 0,
            "hospital" => s.kind.ambulances() > 0,
            "cemetery" => s.kind.hearses() > 0,
            "police" => s.kind.patrol_cars() > 0,
            "fire" => s.kind.fire_trucks() > 0,
            "school" => s.kind.school_places() > 0,
            "high-school" => s.kind == sim_core::ServiceKind::HighSchool,
            "prison" => s.kind == sim_core::ServiceKind::Prison,
            "station" => s.kind == sim_core::ServiceKind::TrainStation,
            _ => false,
        };
        *inspected = true;
        if let Some(s) = world.services().iter().find(wanted) {
            tools.selected = Some(Selected::Service(s.id));
        }
        // `CITYMAYOR_PANEL=lines` : fiche de la première ligne ;
        // `CITYMAYOR_PANEL=stop` : fiche du premier arrêt.
        if let Some(t) = world.transit() {
            match panel.as_str() {
                "lines" => tools.selected = t.lines().first().map(|l| Selected::BusLine(l.id)),
                "train-line" => tools.selected = t.lines().iter().find(|l| l.train).map(|l| Selected::BusLine(l.id)),
                "stop" => tools.selected = t.stops().first().map(|s| Selected::BusStop(s.id)),
                "stand" => {
                    tools.selected = t.stops().iter().find(|s| s.kind == sim_core::transit::StopKind::Taxi).map(|s| Selected::BusStop(s.id));
                }
                "taxis" | "coaches" => {
                    let kind = if panel == "taxis" { ServiceKind::TaxiDepot } else { ServiceKind::BusStation };
                    tools.selected = world.services().iter().find(|s| s.kind == kind).map(|s| Selected::Service(s.id));
                }
                _ => {}
            }
        }
    }
    let now = world.current_tick().raw();
    if board.at_tick.is_some_and(|t| now.saturating_sub(t) < ALERT_REFRESH_TICKS && now >= t) {
        return;
    }
    board.at_tick = Some(now);
    board.troubled = world.troubled_buildings();
    board.alerts = world.alerts_with(&board.troubled);
    board.services = (0..world.services().len())
        .filter(|i| !world.service_problems(*i).is_empty())
        .map(|i| {
            let c = world.services()[i].plot.center;
            [c.x.to_f32(), c.y.to_f32()]
        })
        .collect();
}

fn update_alert_badge(board: Res<AlertBoard>, mut badge: Query<&mut Text, With<AlertBadge>>) {
    let count = board.alerts.len();
    let value = if count == 0 { String::new() } else { count.to_string() };
    for mut text in &mut badge {
        if text.0 != value {
            text.0.clone_from(&value);
        }
    }
}

/// Couleurs de la légende et du sol pour une vue : (bas → haut).
fn overlay_ramp(overlay: Overlay) -> [[f32; 4]; 5] {
    match overlay {
        // Zonage : non zoné (transparent), R, C, I.
        Overlay::Zone => [[0.0, 0.0, 0.0, 0.0], [0.3, 0.85, 0.35, 0.5], [0.3, 0.55, 1.0, 0.5], [1.0, 0.78, 0.2, 0.5], [0.0, 0.0, 0.0, 0.0]],
        // Trafic : fluide (vert) → saturé (rouge), seulement sur les routes.
        Overlay::Traffic => [[0.2, 0.8, 0.35, 0.6], [0.6, 0.85, 0.25, 0.6], [0.98, 0.85, 0.2, 0.65], [0.98, 0.5, 0.15, 0.7], [0.9, 0.15, 0.12, 0.75]],
        // Piétons : peu (bleu pâle) → beaucoup (violet), seulement sur les rues.
        Overlay::Pedestrians => [[0.55, 0.8, 1.0, 0.45], [0.4, 0.65, 1.0, 0.55], [0.45, 0.45, 1.0, 0.62], [0.65, 0.3, 0.95, 0.7], [0.85, 0.2, 0.8, 0.78]],
        // Air : pur (transparent) → gris-brun épais.
        Overlay::Pollution => [[0.6, 0.55, 0.45, 0.0], [0.62, 0.55, 0.4, 0.35], [0.55, 0.45, 0.3, 0.5], [0.45, 0.35, 0.25, 0.62], [0.3, 0.22, 0.15, 0.75]],
        // Sol : sain (transparent) → brun-noir.
        Overlay::GroundPollution => {
            [[0.5, 0.35, 0.15, 0.0], [0.6, 0.42, 0.15, 0.4], [0.5, 0.32, 0.12, 0.55], [0.38, 0.24, 0.1, 0.65], [0.22, 0.14, 0.06, 0.78]]
        }
        // Bruit : calme (transparent) → rose vif.
        Overlay::Noise => [[0.9, 0.4, 0.8, 0.0], [0.95, 0.55, 0.85, 0.35], [0.95, 0.4, 0.75, 0.5], [0.9, 0.25, 0.6, 0.62], [0.8, 0.1, 0.45, 0.75]],
        // Déchets : ramassés (vert) → débordent (rouge).
        Overlay::Garbage => [[0.3, 0.85, 0.4, 0.45], [0.65, 0.85, 0.3, 0.5], [0.98, 0.8, 0.2, 0.55], [0.98, 0.5, 0.15, 0.6], [0.85, 0.15, 0.12, 0.65]],
        // Santé : bien portants (transparent) → malades (rouge), deuil (violet).
        Overlay::Health => [[0.95, 0.3, 0.3, 0.0], [0.98, 0.6, 0.55, 0.4], [0.95, 0.4, 0.35, 0.55], [0.85, 0.2, 0.25, 0.62], [0.45, 0.15, 0.5, 0.72]],
        // Criminalité : sûr (transparent) → peu sûr (bleu nuit).
        Overlay::Crime => [[0.3, 0.4, 0.9, 0.0], [0.45, 0.55, 0.95, 0.35], [0.35, 0.4, 0.85, 0.5], [0.25, 0.25, 0.7, 0.62], [0.2, 0.12, 0.45, 0.72]],
        // Incendies : caserne proche (transparent) → loin ou en feu (rouge).
        Overlay::Fire => [[0.95, 0.45, 0.15, 0.0], [1.0, 0.75, 0.3, 0.3], [1.0, 0.55, 0.2, 0.45], [0.95, 0.3, 0.1, 0.6], [0.8, 0.1, 0.05, 0.72]],
        // Éducation : tous inscrits (transparent) → sans école (orange).
        Overlay::Education => [[0.95, 0.7, 0.2, 0.0], [1.0, 0.85, 0.35, 0.3], [1.0, 0.7, 0.25, 0.45], [0.95, 0.55, 0.15, 0.6], [0.85, 0.35, 0.1, 0.72]],
        // Transports : loin d'un arrêt (transparent) → arrêt tout près (turquoise).
        Overlay::Transit => [[0.2, 0.8, 0.75, 0.0], [0.3, 0.85, 0.8, 0.3], [0.2, 0.8, 0.8, 0.45], [0.15, 0.7, 0.85, 0.58], [0.1, 0.55, 0.9, 0.7]],
        // Crue : sec (transparent) → profond.
        Overlay::FloodRisk => [[0.35, 0.75, 1.0, 0.0], [0.35, 0.75, 1.0, 0.45], [0.25, 0.55, 1.0, 0.55], [0.25, 0.35, 0.95, 0.62], [0.35, 0.15, 0.8, 0.7]],
        // Ressources : rien (transparent) → riche.
        o if o.resource().is_some() => {
            let (r, g, b) = match o {
                Overlay::FertileLand => (0.45, 0.9, 0.2),
                Overlay::Ore => (1.0, 0.55, 0.15),
                Overlay::Oil => (0.75, 0.3, 0.95),
                _ => (0.2, 0.75, 1.0),
            };
            [0.0, 0.35, 0.5, 0.62, 0.75].map(|a| [r * (0.55 + a * 0.6), g * (0.55 + a * 0.6), b * (0.55 + a * 0.6), a])
        }
        Overlay::RoadAccess => [[0.95, 0.3, 0.25, 0.35], [0.95, 0.3, 0.25, 0.35], [0.95, 0.3, 0.25, 0.35], [0.3, 0.9, 0.4, 0.45], [0.3, 0.9, 0.4, 0.45]],
        _ => [[0.85, 0.15, 0.12, 0.5], [0.95, 0.5, 0.15, 0.5], [0.98, 0.85, 0.2, 0.5], [0.55, 0.85, 0.25, 0.5], [0.15, 0.7, 0.3, 0.5]],
    }
}

/// Couleur d'une tuile pour une valeur de vue `[0, 1]`.
fn overlay_color(overlay: Overlay, value: f32) -> [f32; 4] {
    let ramp = overlay_ramp(overlay);
    match overlay {
        Overlay::Zone => ramp[((value * 3.0).round() as usize).min(3)],
        Overlay::RoadAccess => {
            if value > 0.5 {
                ramp[4]
            } else {
                ramp[0]
            }
        }
        // Hors des routes (charge nulle) : rien.
        Overlay::Traffic | Overlay::Pedestrians if value <= 0.0 => [0.0, 0.0, 0.0, 0.0],
        _ => {
            let t = value.clamp(0.0, 1.0) * 4.0;
            let (i, f) = ((t.floor() as usize).min(3), t - t.floor().min(3.0));
            let (a, b) = (ramp[i], ramp[i + 1]);
            [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f, a[2] + (b[2] - a[2]) * f, a[3] + (b[3] - a[3]) * f]
        }
    }
}

// Requêtes Bevy disjointes (`Without<…>`) : leur type est long par nature.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn update_panels(
    tools: Res<Tools>,
    board: Res<AlertBoard>,
    sim: Res<Sim>,
    texts: Res<Texts>,
    mut roots: Query<(&PanelRoot, &mut Node), (Without<PanelRow>, Without<Legend>)>,
    mut titles: Query<(&PanelTitle, &mut Text), (Without<RowLabel>, Without<RowValue>, Without<TaxValue>, Without<LegendText>)>,
    mut rows: Query<(&PanelRow, &mut Node), (Without<PanelRoot>, Without<Legend>)>,
    mut labels: Query<(&RowLabel, &mut Text), (Without<PanelTitle>, Without<RowValue>, Without<TaxValue>, Without<LegendText>)>,
    mut values: Query<(&RowValue, &mut Text), (Without<PanelTitle>, Without<RowLabel>, Without<TaxValue>, Without<LegendText>)>,
    mut taxes: Query<(&TaxValue, &mut Text), (Without<PanelTitle>, Without<RowLabel>, Without<RowValue>, Without<LegendText>)>,
    mut legend: Query<&mut Node, (With<Legend>, Without<PanelRoot>, Without<PanelRow>)>,
    mut legend_texts: Query<(&LegendText, &mut Text), (Without<PanelTitle>, Without<RowLabel>, Without<RowValue>, Without<TaxValue>)>,
    mut swatches: Query<(&LegendSwatch, &mut BackgroundColor)>,
) {
    let world = &sim.world;
    for kind in [PanelKind::Budget, PanelKind::Info, PanelKind::Alerts, PanelKind::Progression, PanelKind::Lines] {
        let content = if kind == PanelKind::Alerts { alerts_content(&tools, &board, world, &texts) } else { panel_content(kind, &tools, world, &texts) };
        for (root, mut node) in &mut roots {
            if root.0 == kind {
                let display = if content.is_some() { Display::Flex } else { Display::None };
                if node.display != display {
                    node.display = display;
                }
            }
        }
        let Some((title, lines)) = content else { continue };
        let set = |text: &mut Text, value: &str| {
            if text.0 != value {
                text.0 = value.to_owned();
            }
        };
        for (t, mut text) in &mut titles {
            if t.0 == kind {
                set(&mut text, &title);
            }
        }
        for (row, mut node) in &mut rows {
            if row.0 == kind {
                let display = if row.1 < lines.len() { Display::Flex } else { Display::None };
                if node.display != display {
                    node.display = display;
                }
            }
        }
        for (label, mut text) in &mut labels {
            if label.0 == kind {
                if let Some((l, _)) = lines.get(label.1) {
                    set(&mut text, l);
                }
            }
        }
        for (value, mut text) in &mut values {
            if value.0 == kind {
                if let Some((_, v)) = lines.get(value.1) {
                    set(&mut text, v);
                }
            }
        }
    }
    let rates = world.treasury().tax_percent;
    for (tax, mut text) in &mut taxes {
        let value = texts.format("budget-tax-value", &[("percent", Arg::from(rates[tax.0]))]);
        if text.0 != value {
            text.0 = value;
        }
    }
    // Légende de la vue d'information.
    let Ok(mut legend_node) = legend.single_mut() else { return };
    let Some(overlay) = tools.overlay else {
        legend_node.display = Display::None;
        return;
    };
    legend_node.display = Display::Flex;
    let (low, high) = match overlay {
        Overlay::RoadAccess => ("legend-not-served", "legend-served"),
        Overlay::Zone => ("legend-zones", "legend-empty"),
        Overlay::Traffic => ("legend-traffic-free", "legend-traffic-jammed"),
        Overlay::Pedestrians => ("legend-walk-few", "legend-walk-many"),
        Overlay::FloodRisk => ("legend-flood-none", "legend-flood-deep"),
        Overlay::Electricity => ("legend-power-off", "legend-power-on"),
        Overlay::Water => ("legend-water-dry", "legend-water-clean"),
        Overlay::Sewage => ("legend-sewage-off", "legend-sewage-on"),
        Overlay::Garbage => ("legend-garbage-collected", "legend-garbage-piled"),
        Overlay::Health => ("legend-health-good", "legend-health-bad"),
        Overlay::Crime => ("legend-crime-safe", "legend-crime-unsafe"),
        Overlay::Fire => ("legend-fire-near", "legend-fire-far"),
        Overlay::Education => ("legend-education-schooled", "legend-education-missing"),
        Overlay::Pollution | Overlay::GroundPollution => ("legend-pollution-clean", "legend-pollution-heavy"),
        Overlay::Noise => ("legend-noise-quiet", "legend-noise-loud"),
        Overlay::Transit => ("legend-transit-none", "legend-transit-served"),
        _ => ("legend-low", "legend-high"),
    };
    for (lt, mut text) in &mut legend_texts {
        let value = match lt.0 {
            // Électricité : le bilan de la ville dans le titre.
            0 if overlay == Overlay::Electricity => sim.world.power().map_or_else(
                || texts.text(overlay.message_key()),
                |p| {
                    let mw = |kw: u32| Arg::from((f64::from(kw) / 100.0).round() / 10.0);
                    texts.format("legend-power-balance", &[("demand", mw(p.demand_kw)), ("supply", mw(p.supply_kw))])
                },
            ),
            // Eau et égouts : les volumes de la ville (m³ par jour).
            0 if matches!(overlay, Overlay::Water | Overlay::Sewage) => sim.world.water().map_or_else(
                || texts.text(overlay.message_key()),
                |w| {
                    let m3 = |l: u64| Arg::from((l as f64 / 1_000.0).round());
                    if overlay == Overlay::Water {
                        texts.format("legend-water-balance", &[("demand", m3(w.demand_l)), ("supply", m3(w.supply_l)), ("polluted", m3(w.polluted_supply_l))])
                    } else {
                        texts.format("legend-sewage-balance", &[("capacity", m3(w.sewage_capacity_l)), ("untreated", m3(w.untreated_l))])
                    }
                },
            ),
            // Déchets : production, collecte possible, en attente (t).
            // Santé : malades, soins possibles, décès, défunts qui attendent.
            // Incendies : feux en cours, du jour, détruits ; camions dehors.
            0 if overlay == Overlay::Fire => sim.world.fire().map_or_else(
                || texts.text(overlay.message_key()),
                |f| {
                    texts.format(
                        "legend-fire-balance",
                        &[
                            ("burning", Arg::from(f.burning)),
                            ("fires", Arg::from(f.fires_today)),
                            ("destroyed", Arg::from(f.destroyed_today)),
                            ("out", Arg::from(f.trucks_out)),
                            ("trucks", Arg::from(f.trucks)),
                        ],
                    )
                },
            ),
            // Éducation : élèves et places du primaire et du secondaire, niveau.
            0 if overlay == Overlay::Education => sim.world.education().map_or_else(
                || texts.text(overlay.message_key()),
                |e| {
                    texts.format(
                        "legend-education-balance",
                        &[
                            ("elementary", Arg::from(e.eligible[0])),
                            ("elementary_places", Arg::from(e.places[0])),
                            ("high", Arg::from(e.eligible[1])),
                            ("high_places", Arg::from(e.places[1])),
                            ("level", Arg::from((e.level().to_f32() * 100.0).round())),
                        ],
                    )
                },
            ),
            // Criminalité : délits, affaires ouvertes, ce que la police traite.
            0 if overlay == Overlay::Crime => sim.world.police().map_or_else(
                || texts.text(overlay.message_key()),
                |p| {
                    texts.format(
                        "legend-crime-balance",
                        &[("crimes", Arg::from(p.crimes_per_day)), ("open", Arg::from(p.open_cases)), ("capacity", Arg::from(p.capacity_per_day))],
                    )
                },
            ),
            0 if overlay == Overlay::Health => sim.world.health().map_or_else(
                || texts.text(overlay.message_key()),
                |h| {
                    texts.format(
                        "legend-health-balance",
                        &[
                            ("sick", Arg::from(h.sick_residents)),
                            ("care", Arg::from(h.care_capacity)),
                            ("deaths", Arg::from(h.deaths_per_day)),
                            ("waiting", Arg::from(h.bodies_waiting)),
                        ],
                    )
                },
            ),
            // Trafic : à pied, à vélo (règles 33), en voiture.
            0 if overlay == Overlay::Traffic && sim.world.traffic().cyclists() > 0 => {
                let traffic = sim.world.traffic();
                let (walkers, vehicles) = traffic.modes();
                let n = |v: u64| Arg::from(text::number(&texts, v as i64));
                texts.format("legend-traffic-modes", &[("walkers", n(walkers)), ("cyclists", n(traffic.cyclists())), ("vehicles", n(vehicles))])
            }
            0 if overlay == Overlay::Transit => sim.world.transit().map_or_else(
                || texts.text(overlay.message_key()),
                |t| {
                    texts.format(
                        "legend-transit-balance",
                        &[
                            ("riders", Arg::from(text::number(&texts, sim.world.traffic().riders() as i64))),
                            ("lines", Arg::from(t.lines().len())),
                            ("buses", Arg::from(t.running_buses())),
                        ],
                    )
                },
            ),
            0 if overlay == Overlay::Garbage => sim.world.garbage().map_or_else(
                || texts.text(overlay.message_key()),
                |g| {
                    let t = |kg: u64| Arg::from((kg as f64 / 100.0).round() / 10.0);
                    texts.format(
                        "legend-garbage-balance",
                        &[("produced", t(g.produced_kg_day)), ("capacity", t(g.capacity_kg_day)), ("waiting", t(g.waiting_kg))],
                    )
                },
            ),
            0 => texts.text(overlay.message_key()),
            1 => texts.text(low),
            _ => texts.text(high),
        };
        if text.0 != value {
            text.0 = value;
        }
    }
    let ramp = overlay_ramp(overlay);
    for (swatch, mut color) in &mut swatches {
        let c = ramp[swatch.0];
        // Zonage : trois cases R, C, I ; les autres vues : un dégradé.
        let wanted = if overlay == Overlay::Zone && (swatch.0 == 0 || swatch.0 == 4) { Color::NONE } else { Color::srgba(c[0], c[1], c[2], 1.0) };
        if color.0 != wanted {
            color.0 = wanted;
        }
    }
}

/// Fenêtre de tuiles `[x0, y0, x1, y1]` (bornes exclues) autour du point visé
/// par la caméra : une vue posée sur le sol ne couvre jamais toute une grande
/// carte. Recalée par pas, pour ne pas la refaire à chaque mouvement.
fn view_window(world: &World, focus: Vec3, reach: u32) -> [u32; 4] {
    const SNAP: f32 = 32.0;
    let grid = world.zoning().grid();
    let size = world.config().tile_size_m as f32;
    let range = |v: f32, n: u32| {
        let center = ((v / size / SNAP).round() * SNAP) as i64;
        let clamp = |t: i64| t.clamp(0, i64::from(n)) as u32;
        (clamp(center - i64::from(reach)), clamp(center + i64::from(reach)))
    };
    let ((x0, x1), (y0, y1)) = (range(focus.x, grid.width()), range(focus.z, grid.height()));
    [x0, y0, x1, y1]
}

/// Tuiles autour du point visé (vues d'information, courbes de niveau).
const VIEW_REACH_TILES: u32 = 128;

/// Vue d'information : une tuile colorée par case, posée sur le relief, autour
/// du point visé ; de loin, plus large et par blocs. Reconstruite au changement
/// de vue ou de fenêtre, puis toutes les deux secondes.
fn update_overlay(
    time: Res<Time>,
    tools: Res<Tools>,
    sim: Res<Sim>,
    mut meshes: ResMut<Assets<Mesh>>,
    cameras: Query<&OrbitCamera>,
    mut overlay: Query<(&Mesh3d, &mut Visibility), With<OverlayMesh>>,
    mut state: Local<(Option<Overlay>, f32, [u32; 4], u32)>,
) {
    let Ok((mesh, mut visibility)) = overlay.single_mut() else { return };
    let world = &sim.world;
    let (focus, distance) = cameras.iter().next().map_or((Vec3::ZERO, 0.0), |c| (c.focus, c.distance));
    let grid = world.zoning().grid();
    // De loin sur une grande carte : des blocs de 2 ou 4 tuiles.
    let block = if grid.width() <= 2 * VIEW_REACH_TILES || distance < 900.0 {
        1
    } else if distance < 1_800.0 {
        2
    } else {
        4
    };
    let window = if grid.width() <= 2 * VIEW_REACH_TILES { [0, 0, grid.width(), grid.height()] } else { view_window(world, focus, VIEW_REACH_TILES * block) };
    state.1 += time.delta_secs();
    // L'outil de zonage montre les zones, sans ouvrir la vue.
    let shown = tools.overlay.or_else(|| matches!(tools.controller.tool, Tool::Zone { .. }).then_some(Overlay::Zone));
    let revision = world.zoning().revision();
    let rezoned = shown == Some(Overlay::Zone) && state.3 != revision;
    if state.0 == shown && !rezoned && state.1 < 2.0 && (state.2 == window || shown.is_none()) {
        return;
    }
    *state = (shown, 0.0, window, revision);
    let Some(kind) = shown else {
        *visibility = Visibility::Hidden;
        return;
    };
    let size = world.config().tile_size_m as f32;
    let (mut positions, mut colors, mut indices) = (Vec::new(), Vec::new(), Vec::new());
    for y in (window[1]..window[3]).step_by(block as usize) {
        for x in (window[0]..window[2]).step_by(block as usize) {
            if !world.owns_tile(x, y) {
                continue;
            }
            if kind == Overlay::Zone && block == 1 {
                if let Some(tile) = grid.tile_at(x, y).filter(|t| world.zoning().is_mixed(*t)) {
                    zone_tile_cells(world, tile, &mut positions, &mut colors, &mut indices);
                    continue;
                }
            }
            // Un bloc montre sa tuile la plus marquée.
            let value = (0..block * block).filter_map(|k| grid.tile_at(x + k % block, y + k / block)).filter_map(|tile| world.overlay_cell(kind, tile)).max();
            let Some(value) = value else { continue };
            let color = overlay_color(kind, value.to_f32());
            if color[3] <= 0.0 {
                continue;
            }
            let base = positions.len() as u32;
            let side = block as f32;
            for (cx, cz) in [(0.0, 0.0), (side, 0.0), (side, side), (0.0, side)] {
                let (px, pz) = ((x as f32 + cx) * size, (y as f32 + cz) * size);
                positions.push([px, ground_altitude_m(world, px, pz) + 0.7, pz]);
                colors.push(color);
            }
            indices.extend_from_slice(&[base, base + 2, base + 1, base, base + 3, base + 2]);
        }
    }
    let normals = vec![[0.0, 1.0, 0.0]; positions.len()];
    let mut data = Mesh::new(bevy::mesh::PrimitiveTopology::TriangleList, RenderAssetUsages::default());
    data.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    data.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    data.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    data.insert_indices(bevy::mesh::Indices::U32(indices));
    if let Some(mut target) = meshes.get_mut(&mesh.0) {
        *target = data;
    }
    *visibility = Visibility::Visible;
}

/// Les cellules zonées d'une tuile mixte, coins adoucis : un bord en biais se
/// lit comme une ligne, pas comme un escalier.
fn zone_tile_cells(world: &World, tile: TileId, positions: &mut Vec<[f32; 3]>, colors: &mut Vec<[f32; 4]>, indices: &mut Vec<u32>) {
    let zoning = world.zoning();
    let n = sim_core::ZONE_CELLS_PER_SIDE;
    let cell = world.config().tile_size_m as f32 / n as f32;
    let (tx, ty) = (tile.raw() % zoning.width(), tile.raw() / zoning.width());
    let at = |x: i64, y: i64| -> ZoneType {
        let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else { return ZoneType::Unzoned };
        zoning.grid().tile_at(x / n, y / n).and_then(|t| zoning.cells(t)).map_or(ZoneType::Unzoned, |c| c[(y % n * n + x % n) as usize])
    };
    let mut fan = |points: &[[f32; 2]], zone: ZoneType| {
        let base = positions.len() as u32;
        for p in points {
            positions.push([p[0], ground_altitude_m(world, p[0], p[1]) + 0.7, p[1]]);
            colors.push(overlay_color(Overlay::Zone, zone as u8 as f32 / 3.0));
        }
        for k in 2..points.len() as u32 {
            indices.extend_from_slice(&[base, base + k, base + k - 1]);
        }
    };
    for k in 0..i64::from(n * n) {
        let (x, y) = (i64::from(tx * n) + k % i64::from(n), i64::from(ty * n) + k / i64::from(n));
        let zone = at(x, y);
        let mut outline = Vec::with_capacity(8);
        // Coins dans l'ordre du contour ; `horizontal` : le côté qui arrive
        // au coin suit x.
        for (dx, dy, horizontal) in [(-1, -1, false), (1, -1, true), (1, 1, false), (-1, 1, true)] {
            let corner = [(x as f32 + 0.5 + 0.5 * dx as f32) * cell, (y as f32 + 0.5 + 0.5 * dy as f32) * cell];
            let along_x = [corner[0] - 0.5 * dx as f32 * cell, corner[1]];
            let along_y = [corner[0], corner[1] - 0.5 * dy as f32 * cell];
            let (side, facing) = (at(x + dx, y), at(x, y + dy));
            if side != zone && facing != zone {
                outline.extend(if horizontal { [along_x, along_y] } else { [along_y, along_x] });
                // Le coin coupé revient à la zone voisine, si c'est la même
                // des deux côtés.
                if side == facing && side != ZoneType::Unzoned {
                    fan(&if horizontal { [along_x, corner, along_y] } else { [along_y, corner, along_x] }, side);
                }
            } else {
                outline.push(corner);
            }
        }
        if zone != ZoneType::Unzoned {
            fan(&outline, zone);
        }
    }
}

/// Courbes de niveau autour du point visé, quand l'outil terrain est ouvert :
/// refaites quand le relief ou la fenêtre change.
fn update_contours(
    tools: Res<Tools>,
    sim: Res<Sim>,
    mut meshes: ResMut<Assets<Mesh>>,
    cameras: Query<&OrbitCamera>,
    mut target: Query<(&Mesh3d, &mut Visibility), With<ContourMesh>>,
    mut built: Local<Option<(u32, [u32; 4])>>,
) {
    let Ok((mesh, mut visibility)) = target.single_mut() else { return };
    if !(tools.contours && tools.open == Some(Category::Terrain)) {
        visibility.set_if_neq(Visibility::Hidden);
        *built = None;
        return;
    }
    visibility.set_if_neq(Visibility::Visible);
    let terrain = sim.world.terrain();
    let focus = cameras.iter().next().map_or(Vec3::ZERO, |c| c.focus);
    let window =
        if terrain.width() <= 2 * VIEW_REACH_TILES { [0, 0, terrain.width(), terrain.height()] } else { view_window(&sim.world, focus, VIEW_REACH_TILES) };
    let state = Some((sim.world.terrain_revision(), window));
    if *built == state {
        return;
    }
    *built = state;
    let height = |x: u32, y: u32| terrain.heights().get_xy(x, y).map_or(0.0, |cm| *cm as f32 / 100.0);
    let tile = sim.world.config().tile_size_m as f32;
    let (x1, y1) = (window[2].min(terrain.width() - 1), window[3].min(terrain.height() - 1));
    let lines = contours::contours(height, [window[0], x1], [window[1], y1], tile);
    let mut data = urban::UrbanMesh::default();
    contours::ribbons(&lines, 0.25, &mut data.positions, &mut data.colors, &mut data.indices);
    fill_flat(&mut data);
    if let Some(mut target) = meshes.get_mut(&mesh.0) {
        *target = urban_mesh_public(data);
    }
}

/// Territoire : sa limite dès qu'un outil est en main, et les parcelles à
/// vendre avec l'outil d'achat.
fn update_land(
    tools: Res<Tools>,
    sim: Res<Sim>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut target: Query<(&Mesh3d, &mut Visibility), With<LandMesh>>,
    mut built: Local<Option<(bool, usize, u32)>>,
) {
    let Ok((mesh, mut visibility)) = target.single_mut() else { return };
    let world = &sim.world;
    let shown = world.territory().filter(|_| tools.controller.tool != Tool::Select);
    let Some(territory) = shown else {
        visibility.set_if_neq(Visibility::Hidden);
        return;
    };
    visibility.set_if_neq(Visibility::Visible);
    let buying = tools.controller.tool == Tool::Land;
    let state = Some((buying, territory.count(), world.terrain_revision()));
    if *built == state {
        return;
    }
    *built = state;
    let mut data = urban::UrbanMesh::default();
    let side = sim_core::territory::PARCEL_TILES as f32 * world.config().tile_size_m as f32;
    for row in 0..territory.rows() {
        for column in 0..territory.columns() {
            if !territory.owns(column, row) {
                if buying && territory.touches(column, row) {
                    parcel_fill(world, column, row, [0.3, 0.6, 1.0, 0.22], &mut data);
                }
                continue;
            }
            let (x0, z0) = (column as f32 * side, row as f32 * side);
            for (dx, dy, a, b) in [
                (0, -1, [x0, z0], [x0 + side, z0]),
                (0, 1, [x0, z0 + side], [x0 + side, z0 + side]),
                (-1, 0, [x0, z0], [x0, z0 + side]),
                (1, 0, [x0 + side, z0], [x0 + side, z0 + side]),
            ] {
                let beyond = column.checked_add_signed(dx).zip(row.checked_add_signed(dy));
                if !beyond.is_some_and(|(c, r)| territory.owns(c, r)) {
                    border(world, a, b, &mut data);
                }
            }
        }
    }
    fill_flat(&mut data);
    if let Some(mut target) = meshes.get_mut(&mesh.0) {
        *target = urban_mesh_public(data);
    }
}

/// Ruban le long d'un bord de parcelle, posé sur le relief.
fn border(world: &World, a: [f32; 2], b: [f32; 2], data: &mut urban::UrbanMesh) {
    const STEP_M: f32 = 8.0;
    const HALF_M: f32 = 3.5;
    let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
    let len = dx.hypot(dz);
    let n = (len / STEP_M) as u32;
    let (nx, nz) = (-dz / len * HALF_M, dx / len * HALF_M);
    let base = data.positions.len() as u32;
    for k in 0..=n {
        let t = k as f32 / n as f32;
        let (x, z) = (a[0] + dx * t, a[1] + dz * t);
        let y = crate::nature::surface_altitude_m(world, x, z) + 1.0;
        for s in [1.0, -1.0] {
            data.positions.push([x + nx * s, y, z + nz * s]);
            data.colors.push([1.0, 0.82, 0.3, 0.9]);
        }
    }
    for k in 0..n {
        let i = base + k * 2;
        data.indices.extend_from_slice(&[i, i + 1, i + 2, i + 1, i + 3, i + 2]);
    }
}

/// Nappe d'une future retenue.
fn reservoir_fill(world: &World, dam: &sim_core::Dam, data: &mut urban::UrbanMesh) {
    let tile = world.config().tile_size_m as f32;
    let (w, y) = (world.terrain().width(), dam.level_cm as f32 / 100.0);
    for i in &dam.reservoir {
        let (x, z) = ((i % w) as f32 * tile, (i / w) as f32 * tile);
        let base = data.positions.len() as u32;
        for (dx, dz) in [(0.0, 0.0), (tile, 0.0), (tile, tile), (0.0, tile)] {
            data.positions.push([x + dx, y, z + dz]);
            data.colors.push([0.3, 0.6, 1.0, 0.4]);
        }
        data.indices.extend_from_slice(&[base, base + 2, base + 1, base, base + 3, base + 2]);
    }
}

/// Voile coloré sur une parcelle, posé sur le relief.
fn parcel_fill(world: &World, column: u32, row: u32, color: [f32; 4], data: &mut urban::UrbanMesh) {
    const CELLS: u32 = 32;
    let side = sim_core::territory::PARCEL_TILES as f32 * world.config().tile_size_m as f32;
    let base = data.positions.len() as u32;
    for j in 0..=CELLS {
        for i in 0..=CELLS {
            let x = (column as f32 + i as f32 / CELLS as f32) * side;
            let z = (row as f32 + j as f32 / CELLS as f32) * side;
            data.positions.push([x, crate::nature::surface_altitude_m(world, x, z) + 0.8, z]);
            data.colors.push(color);
        }
    }
    let line = CELLS + 1;
    for j in 0..CELLS {
        for i in 0..CELLS {
            let a = base + j * line + i;
            data.indices.extend_from_slice(&[a, a + line, a + 1, a + 1, a + line, a + line + 1]);
        }
    }
}

/// Normales et UV neutres d'un maillage coloré par sommet, sans éclairage.
fn fill_flat(data: &mut urban::UrbanMesh) {
    data.normals = vec![[0.0, 1.0, 0.0]; data.positions.len()];
    data.uvs = vec![[0.0, 0.0]; data.positions.len()];
}

/// Surface d'une cellule de zonage (m²).
fn world_cell_m2(world: &World) -> u32 {
    (world.config().tile_size_m as u32 / sim_core::ZONE_CELLS_PER_SIDE).pow(2)
}

/// Aperçu d'une zone : les cellules qui changent, le contour du polygone et
/// ses sommets (ou le cercle du pinceau) ; rouge si la forme est refusée.
fn zone_ghost(world: &World, zone: ZoneType, shape: &ZoneShape, cursor: [f32; 2], closes: bool, plan: &Result<Vec<ZoneChange>, ZoneError>) -> urban::UrbanMesh {
    let mut data = urban::UrbanMesh::default();
    let [r, g, b, _] = if zone == ZoneType::Unzoned { [0.85, 0.85, 0.85, 1.0] } else { overlay_color(Overlay::Zone, zone as u8 as f32 / 3.0) };
    let refused = matches!(plan, Err(ZoneError::SelfCrossing | ZoneError::TooManyCorners | ZoneError::NotOwned | ZoneError::NoRoad));
    let line = if refused { [1.0, 0.3, 0.25, 0.95] } else { [r * 0.5 + 0.5, g * 0.5 + 0.5, b * 0.5 + 0.5, 0.95] };
    let n = sim_core::ZONE_CELLS_PER_SIDE as usize;
    let (width, cell) = (world.zoning().width(), world.config().tile_size_m as f32 / n as f32);
    for change in plan.iter().flatten() {
        let (tx, ty) = ((change.tile.raw() % width) as usize * n, (change.tile.raw() / width) as usize * n);
        let differs = |x: usize, y: usize| change.before[y * n + x] != change.after[y * n + x];
        // Une tuile entière : un seul carré ; sinon une bande par ligne.
        let whole = change.changed() as usize == n * n;
        for y in 0..if whole { 1 } else { n } {
            let mut x = 0;
            while x < n {
                let run = (x..n).take_while(|c| differs(*c, y)).count();
                if run > 0 {
                    let (x0, z0) = ((tx + x) as f32 * cell, (ty + y) as f32 * cell);
                    let (x1, z1) = (x0 + run as f32 * cell, z0 + if whole { n as f32 } else { 1.0 } * cell);
                    let base = data.positions.len() as u32;
                    for (px, pz) in [(x0, z0), (x1, z0), (x1, z1), (x0, z1)] {
                        data.positions.push([px, ground_altitude_m(world, px, pz) + 0.8, pz]);
                        data.colors.push([r, g, b, 0.45]);
                    }
                    data.indices.extend_from_slice(&[base, base + 2, base + 1, base, base + 3, base + 2]);
                }
                x += run.max(1);
            }
        }
    }
    match shape {
        ZoneShape::Polygon { corners } => {
            let corners: Vec<[f32; 2]> = corners.iter().map(|c| [c.x.to_f32(), c.y.to_f32()]).collect();
            for (i, a) in corners.iter().enumerate() {
                let last = i + 1 == corners.len();
                // Le côté qui fermerait la zone reste discret jusqu'au clic.
                let color = if last && !closes { [line[0], line[1], line[2], 0.4] } else { line };
                if !last || corners.len() > 2 {
                    transit::dash(world, *a, corners[(i + 1) % corners.len()], 0.7, color, &mut data);
                }
                let s = if closes && i == 0 { 1.8 } else { 1.0 };
                transit::dash(world, [a[0] - s, a[1]], [a[0] + s, a[1]], 2.0 * s, line, &mut data);
            }
        }
        ZoneShape::Brush { radius_m, .. } => {
            let at = |k: u32| {
                let a = k as f32 / 32.0 * std::f32::consts::TAU;
                [cursor[0] + f32::from(*radius_m) * a.cos(), cursor[1] + f32::from(*radius_m) * a.sin()]
            };
            for k in 0..32 {
                transit::dash(world, at(k), at(k + 1), 0.5, line, &mut data);
            }
        }
    }
    fill_flat(&mut data);
    data
}

/// Aperçu d'un terrassement : le relief obtenu (remblai orange, déblai bleu,
/// verrous rouges), ses courbes de niveau et le cercle du pinceau.
fn terrain_ghost(world: &World, center: [f32; 2], stroke: &TerrainStroke, plan: &TerrainPlan, valid: bool) -> urban::UrbanMesh {
    let mut data = urban::UrbanMesh::default();
    let heights = world.terrain().heights();
    let (w, h) = (heights.width(), heights.height());
    let tile = world.config().tile_size_m as f32;
    let after: std::collections::HashMap<u32, i32> = plan.changes.iter().map(|c| (c.tile.raw(), c.after)).collect();
    let locked: std::collections::HashSet<u32> = plan.locked.iter().map(|t| t.raw()).collect();
    let height = |x: u32, y: u32| {
        let natural = heights.get_xy(x, y).copied().unwrap_or(0);
        after.get(&(y * w + x)).copied().unwrap_or(natural) as f32 / 100.0
    };
    let touched: Vec<(u32, u32)> = plan.changes.iter().map(|c| c.tile).chain(plan.locked.iter().copied()).filter_map(|t| heights.xy(t)).collect();
    if let (Some(x0), Some(x1), Some(y0), Some(y1)) =
        (touched.iter().map(|t| t.0).min(), touched.iter().map(|t| t.0).max(), touched.iter().map(|t| t.1).min(), touched.iter().map(|t| t.1).max())
    {
        let (x0, y0) = (x0.saturating_sub(1), y0.saturating_sub(1));
        let (x1, y1) = ((x1 + 1).min(w - 1), (y1 + 1).min(h - 1));
        let width = x1 - x0 + 1;
        for y in y0..=y1 {
            for x in x0..=x1 {
                let id = y * w + x;
                let natural = heights.get_xy(x, y).copied().unwrap_or(0) as f32 / 100.0;
                let delta = height(x, y) - natural;
                let strength = (delta.abs() / 2.0).min(1.0) * 0.35 + 0.2;
                let color = if locked.contains(&id) {
                    [1.0, 0.15, 0.1, 0.4]
                } else if delta == 0.0 {
                    [1.0, 1.0, 1.0, 0.0]
                } else if !valid {
                    [1.0, 0.25, 0.2, strength]
                } else if delta > 0.0 {
                    [1.0, 0.6, 0.15, strength]
                } else {
                    [0.2, 0.55, 1.0, strength]
                };
                data.positions.push([(x as f32 + 0.5) * tile, height(x, y) + 0.3, (y as f32 + 0.5) * tile]);
                data.colors.push(color);
            }
        }
        for j in 0..y1 - y0 {
            for i in 0..x1 - x0 {
                let a = j * width + i;
                let (b, c, d) = (a + 1, a + width, a + width + 1);
                data.indices.extend_from_slice(&[a, c, b, b, c, d]);
            }
        }
        // Courbes seulement là où le relief change.
        let lines: Vec<contours::Contour> = contours::contours(height, [x0, x1], [y0, y1], tile)
            .into_iter()
            .filter(|l| {
                let (x, y) = ((l.from[0] / tile - 0.5).round() as u32, (l.from[2] / tile - 0.5).round() as u32);
                after.contains_key(&(y * w + x))
            })
            .collect();
        contours::ribbons(&lines, 0.45, &mut data.positions, &mut data.colors, &mut data.indices);
    }
    // Cercle du pinceau, sur le sol actuel (pente : aussi au départ).
    let first = stroke.points.first().map(|p| [p.x.to_f32(), p.y.to_f32()]);
    let circles = [Some(center), first.filter(|_| stroke.kind == BrushKind::Slope)];
    for c in circles.into_iter().flatten() {
        let base = data.positions.len() as u32;
        const N: u32 = 64;
        for k in 0..=N {
            let a = k as f32 / N as f32 * std::f32::consts::TAU;
            for r in [f32::from(stroke.radius_m) - 0.5, f32::from(stroke.radius_m) + 0.5] {
                let (x, z) = (c[0] + r * a.cos(), c[1] + r * a.sin());
                data.positions.push([x, ground_altitude_m(world, x, z) + 0.5, z]);
                data.colors.push(if valid { [1.0, 1.0, 1.0, 0.9] } else { [1.0, 0.3, 0.25, 0.9] });
            }
        }
        for k in 0..N {
            let a = base + k * 2;
            data.indices.extend_from_slice(&[a, a + 1, a + 2, a + 1, a + 3, a + 2]);
        }
    }
    fill_flat(&mut data);
    data
}

/// Montre les guides du fantôme de route (rien pour les autres fantômes).
fn update_guides(
    tools: Res<Tools>,
    sim: Res<Sim>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut guide: Query<(&Mesh3d, &mut Visibility), With<GuideMesh>>,
    mut last: Local<Vec<city_ui::tools::Guide>>,
) {
    let Ok((mesh, mut visibility)) = guide.single_mut() else { return };
    let guides = match &tools.ghost {
        Some(Ghost::Road { guides, .. }) => guides.as_slice(),
        _ => &[],
    };
    if *last == guides {
        return;
    }
    last.clear();
    last.extend_from_slice(guides);
    let mut data = urban::UrbanMesh::default();
    guide_mesh(&sim.world, guides, &mut data);
    if data.is_empty() {
        *visibility = Visibility::Hidden;
        return;
    }
    if let Some(mut target) = meshes.get_mut(&mesh.0) {
        let normals = vec![[0.0, 1.0, 0.0]; data.positions.len()];
        *target = Mesh::new(bevy::mesh::PrimitiveTopology::TriangleList, RenderAssetUsages::default())
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, data.positions)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
            .with_inserted_indices(bevy::mesh::Indices::U32(data.indices));
    }
    *visibility = Visibility::Visible;
}

/// Guides d'accroche : alignements en pointillés, arc de l'angle, en
/// bandes fines posées au-dessus du sol.
fn guide_mesh(world: &World, guides: &[city_ui::tools::Guide], data: &mut urban::UrbanMesh) {
    use city_ui::tools::Guide;
    const HALF_M: f32 = 0.35;
    let mut dash = |a: [f32; 2], b: [f32; 2]| {
        let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
        let l = dx.hypot(dz);
        if l < 1e-3 {
            return;
        }
        let (nx, nz) = (-dz / l * HALF_M, dx / l * HALF_M);
        let lift = |x: f32, z: f32| [x, ground_altitude_m(world, x, z) + 1.0, z];
        // Même sens que les cases de démolition : face vers le haut.
        let quad = [lift(a[0] - nx, a[1] - nz), lift(b[0] - nx, b[1] - nz), lift(b[0] + nx, b[1] + nz), lift(a[0] + nx, a[1] + nz)];
        data.surface(&quad, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], urban::Layer::Marking, [1.0; 3], [0.0, 1.0, 0.0]);
    };
    for guide in guides {
        match *guide {
            Guide::Line { a, b } => {
                // Tirets de 3 m tous les 6 m, au plus 400 m.
                let l = ((b[0] - a[0]).hypot(b[1] - a[1])).min(400.0);
                let dir = [(b[0] - a[0]) / l.max(1e-3), (b[1] - a[1]) / l.max(1e-3)];
                let mut s = 0.0;
                while s < l {
                    let e = (s + 3.0).min(l);
                    dash([a[0] + dir[0] * s, a[1] + dir[1] * s], [a[0] + dir[0] * e, a[1] + dir[1] * e]);
                    s += 6.0;
                }
            }
            Guide::Angle { at, from, to } => {
                // Arc de 12 m de rayon, de la référence au tronçon.
                let (a0, a1) = (from[1].atan2(from[0]), to[1].atan2(to[0]));
                let mut sweep = a1 - a0;
                sweep = (sweep + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
                let n = ((sweep.abs() / 0.12).ceil() as usize).max(1);
                let p = |k: usize| {
                    let t = a0 + sweep * k as f32 / n as f32;
                    [at[0] + t.cos() * 12.0, at[1] + t.sin() * 12.0]
                };
                for k in 0..n {
                    dash(p(k), p(k + 1));
                }
                // Rayon de référence.
                dash(at, [at[0] + from[0] * 14.0, at[1] + from[1] * 14.0]);
            }
        }
    }
}

/// Ruban de route fantôme le long d'une courbe (m), au-dessus du sol.
fn ghost_strip(world: &World, from: [f32; 2], to: [f32; 2], fh: [f32; 2], th: [f32; 2], spec: RoadSpec, elevation: [f32; 2]) -> RoadStrip {
    let c0 = [from[0] + fh[0], from[1] + fh[1]];
    let c1 = [to[0] - th[0], to[1] - th[1]];
    let plan: Vec<[f32; 2]> = (0..=24)
        .map(|k| {
            let t = k as f32 / 24.0;
            let u = 1.0 - t;
            let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            [w[0] * from[0] + w[1] * c0[0] + w[2] * c1[0] + w[3] * to[0], w[0] * from[1] + w[1] * c0[1] + w[2] * c1[1] + w[3] * to[1]]
        })
        .collect();
    // Même profil que la route construite : le fantôme montre le pont.
    let (points, structure) = crate::profile::profile_pinned(world, &crate::profile::densify(&plan), spec, 0.9, &[], [None, None], elevation);
    RoadStrip {
        points,
        half_width_m: roads::Profile::of(spec).half_width(),
        spec,
        nodes: [u32::MAX - 1, u32::MAX],
        progress: 1.0,
        ring_center: None,
        structure,
        tram: false,
        walled: elevation != [0.0, 0.0],
    }
}

fn update_ghost(
    tools: Res<Tools>,
    sim: Res<Sim>,
    materials: Res<GhostMaterials>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut ghost: Query<(&Mesh3d, &mut MeshMaterial3d<StandardMaterial>, &mut Visibility), With<GhostMesh>>,
    mut last: Local<Option<Ghost>>,
) {
    let Ok((mesh, mut material, mut visibility)) = ghost.single_mut() else { return };
    if *last == tools.ghost {
        return;
    }
    last.clone_from(&tools.ghost);
    let world = &sim.world;
    let (data, handle) = match &tools.ghost {
        Some(Ghost::Road { from, to, from_handle, to_handle, spec, validity, elevation, .. }) => {
            let strip = ghost_strip(world, *from, *to, *from_handle, *to_handle, *spec, *elevation);
            let handle = if validity.is_ok() { &materials.valid } else { &materials.invalid };
            (roads::road_mesh(world, &[strip]), handle.clone())
        }
        Some(Ghost::RoadGrid { lines, spec, validity, .. }) => {
            // Une rue par ligne, chacune ses propres bouts (pas de faux
            // carrefour entre elles dans le fantôme).
            let strips: Vec<RoadStrip> = lines
                .iter()
                .enumerate()
                .map(|(i, (a, b))| {
                    let mut strip = ghost_strip(world, *a, *b, [0.0, 0.0], [0.0, 0.0], *spec, [0.0; 2]);
                    strip.nodes = [u32::MAX - 1 - 2 * i as u32, u32::MAX - 2 - 2 * i as u32];
                    strip
                })
                .collect();
            let handle = if validity.is_ok() { &materials.valid } else { &materials.invalid };
            (roads::road_mesh(world, &strips), handle.clone())
        }
        Some(Ghost::Interchange { pieces, validity, .. }) => {
            // Une route par pièce, chacune ses propres bouts.
            let strips: Vec<RoadStrip> = pieces
                .iter()
                .enumerate()
                .map(|(i, r)| {
                    let f = |p: Point| [p.x.to_f32(), p.y.to_f32()];
                    let mut strip = ghost_strip(world, f(r.from), f(r.to), f(r.from_handle), f(r.to_handle), r.spec, [0.0; 2]);
                    strip.nodes = [u32::MAX - 1 - 2 * i as u32, u32::MAX - 2 - 2 * i as u32];
                    strip
                })
                .collect();
            let handle = if validity.is_ok() { &materials.valid } else { &materials.invalid };
            (roads::road_mesh(world, &strips), handle.clone())
        }
        Some(Ghost::Control { from, control }) => {
            let strip = ghost_strip(world, *from, *control, [0.0, 0.0], [0.0, 0.0], RoadSpec::GRAVEL, [0.0; 2]);
            (roads::road_mesh(world, &[strip]), materials.valid.clone())
        }
        Some(Ghost::Roundabout { center, radius_m, spec, island, validity }) => {
            // Règles 42 : posé sur une copie du réseau, raccordé comme il le sera.
            let new_rules = world.rules() >= sim_core::ROUNDABOUT_RULES;
            let mut network = if new_rules { world.roads().clone() } else { sim_core::RoadNetwork::new() };
            let point = city_ui::tools::point(*center);
            let radius = Fixed::from_int(radius_m.round() as i32);
            let mut placed = if new_rules { network.place_roundabout(point, radius, *spec, *island) } else { network.add_roundabout(point, radius, *spec) };
            // Refusé : l'anneau seul, en rouge, pour voir où il mord.
            if placed.is_err() {
                network = sim_core::RoadNetwork::new();
                placed = network.add_roundabout(point, radius, *spec);
            }
            let mut strips = Vec::new();
            if let Ok(segments) = placed {
                for id in segments {
                    let Some(polyline) = network.segment_polyline(id, 8) else { continue };
                    let points: Vec<[f32; 3]> = polyline
                        .iter()
                        .map(|p| {
                            let (x, z) = (p.x.to_f32(), p.y.to_f32());
                            [x, ground_altitude_m(world, x, z) + 0.9, z]
                        })
                        .collect();
                    let n = points.len();
                    strips.push(RoadStrip {
                        points,
                        half_width_m: roads::Profile::of(*spec).half_width(),
                        spec: *spec,
                        nodes: [u32::MAX - 1 - id.raw(), u32::MAX - 2 - id.raw()],
                        progress: 1.0,
                        ring_center: None,
                        structure: vec![crate::profile::Structure::Ground; n],
                        tram: false,
                        walled: false,
                    });
                }
            }
            let handle = if validity.is_ok() { &materials.valid } else { &materials.invalid };
            (roads::road_mesh(world, &strips), handle.clone())
        }
        Some(Ghost::Junction { at, validity, .. }) => {
            // Anneau au sol autour du carrefour visé.
            let mut data = urban::UrbanMesh::default();
            let y = ground_altitude_m(world, at[0], at[1]) + 0.6;
            let n = 40;
            for k in 0..n {
                let (a0, a1) = (k as f32 / n as f32 * std::f32::consts::TAU, (k + 1) as f32 / n as f32 * std::f32::consts::TAU);
                let ring = |a: f32, r: f32| [at[0] + r * a.cos(), y, at[1] + r * a.sin()];
                let quad = [ring(a0, 14.0), ring(a1, 14.0), ring(a1, 12.5), ring(a0, 12.5)];
                data.surface(&quad, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], urban::Layer::Marking, [1.0; 3], [0.0, 1.0, 0.0]);
            }
            let handle = if validity.is_ok() { &materials.valid } else { &materials.invalid };
            (data, handle.clone())
        }
        Some(Ghost::Zone { zone, shape, cursor, closes, plan }) => (zone_ghost(world, *zone, shape, *cursor, *closes, plan), materials.terrain.clone()),
        Some(Ghost::Area { rect }) => {
            let mut data = urban::UrbanMesh::default();
            let size = world.config().tile_size_m as f32;
            let (x0, y0, x1, y1) = (rect.min_x, rect.min_y, rect.max_x.min(rect.min_x + 96), rect.max_y.min(rect.min_y + 96));
            for y in y0..=y1 {
                for x in x0..=x1 {
                    if !world.owns_tile(x, y) {
                        continue;
                    }
                    let corner = |cx: f32, cz: f32| [cx, ground_altitude_m(world, cx, cz) + 0.5, cz];
                    let (ax, az) = (x as f32 * size + 0.4, y as f32 * size + 0.4);
                    let (bx, bz) = (ax + size - 0.8, az + size - 0.8);
                    let quad = [corner(ax, az), corner(bx, az), corner(bx, bz), corner(ax, bz)];
                    data.surface(&quad, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], urban::Layer::Marking, [1.0; 3], [0.0, 1.0, 0.0]);
                }
            }
            // Les bâtiments touchés tombent avec toute leur parcelle.
            for (_, plot) in world.parcels_under(*rect) {
                let [a, b, c, d] = plot.corners().map(|p| [p.x.to_f32(), p.y.to_f32()]);
                let mix = |p: [f32; 2], q: [f32; 2], t: f32| [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t];
                let at = |i: u8, j: u8| {
                    let p = mix(mix(a, b, f32::from(i) / 4.0), mix(d, c, f32::from(i) / 4.0), f32::from(j) / 4.0);
                    [p[0], ground_altitude_m(world, p[0], p[1]) + 0.6, p[1]]
                };
                for (i, j) in (0..16).map(|k| (k % 4, k / 4)) {
                    let quad = [at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)];
                    data.surface(&quad, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], urban::Layer::Marking, [1.0; 3], [0.0, 1.0, 0.0]);
                }
            }
            (data, materials.bulldoze.clone())
        }
        Some(Ghost::Terrain { center, stroke, plan, validity }) => {
            // Pente pas encore tracée : rien à signaler en rouge.
            let waiting = stroke.kind == BrushKind::Slope && stroke.points.len() < 2;
            (terrain_ghost(world, *center, stroke, plan, waiting || validity.is_ok()), materials.terrain.clone())
        }
        Some(Ghost::Parcel { column, row, price }) => {
            let mut data = urban::UrbanMesh::default();
            if !matches!(price, Err(LandError::AlreadyOwned | LandError::Unavailable)) {
                let color = if price.is_ok() { [0.3, 0.95, 0.5, 0.35] } else { [1.0, 0.3, 0.25, 0.35] };
                parcel_fill(world, *column, *row, color, &mut data);
                fill_flat(&mut data);
            }
            (data, materials.terrain.clone())
        }
        Some(Ghost::Paint { plan, .. }) => {
            let mut data = urban::UrbanMesh::default();
            if let Ok(changes) = plan {
                let tile = world.config().tile_size_m as f32;
                let w = world.terrain().width();
                for c in changes {
                    let (x, z) = ((c.tile.raw() % w) as f32 * tile, (c.tile.raw() / w) as f32 * tile);
                    let base = data.positions.len() as u32;
                    for (dx, dz) in [(0.0, 0.0), (tile, 0.0), (tile, tile), (0.0, tile)] {
                        data.positions.push([x + dx, ground_altitude_m(world, x + dx, z + dz) + 0.3, z + dz]);
                        data.colors.push([0.95, 0.9, 0.6, 0.35]);
                    }
                    data.indices.extend_from_slice(&[base, base + 2, base + 1, base, base + 3, base + 2]);
                }
            }
            fill_flat(&mut data);
            (data, materials.terrain.clone())
        }
        Some(Ghost::Dam { from, to, plan }) => {
            let mut data = urban::UrbanMesh::default();
            let color = if plan.is_ok() { [0.3, 0.95, 0.5, 0.75] } else { [1.0, 0.3, 0.25, 0.6] };
            let crest = plan
                .as_ref()
                .map_or_else(|_| ground_altitude_m(world, from[0], from[1]).min(ground_altitude_m(world, to[0], to[1])), |d| d.crest_cm as f32 / 100.0);
            crate::nature::dam_wall(world, *from, *to, crest, color, &mut data);
            if let Ok(dam) = plan {
                reservoir_fill(world, dam, &mut data);
            }
            fill_flat(&mut data);
            (data, materials.terrain.clone())
        }
        Some(Ghost::Service { kind, plan }) => {
            let (plot, handle) = match plan {
                Ok(plan) => (Some(plan.plot), &materials.valid),
                Err((_, plot)) => (*plot, &materials.invalid),
            };
            (plot.map_or_else(urban::UrbanMesh::default, |plot| urban::service_model(world, *kind, &plot, &sim_core::Modules::default(), 0.1)), handle.clone())
        }
        Some(Ghost::ServiceTarget { id }) => {
            let data = world
                .services()
                .iter()
                .find(|s| s.id == *id)
                .map_or_else(urban::UrbanMesh::default, |s| urban::service_model(world, s.kind, &s.plot, &s.modules, 0.15));
            (data, materials.bulldoze.clone())
        }
        Some(Ghost::PowerLine { from, to, plan }) => {
            (urban::power_line_model(world, *from, *to, 0.1, false), if plan.is_ok() { materials.valid.clone() } else { materials.invalid.clone() })
        }
        Some(Ghost::LineTarget { id }) => {
            let p = |q: sim_core::Point| [q.x.to_f32(), q.y.to_f32()];
            let data = world
                .power_lines()
                .iter()
                .find(|l| l.id == *id)
                .map_or_else(urban::UrbanMesh::default, |l| urban::power_line_model(world, p(l.from), p(l.to), 0.15, false));
            (data, materials.bulldoze.clone())
        }
        Some(Ghost::Rail { from, via, to, plan }) => {
            // Ruban de l'emprise des deux voies, vert (pose) ou rouge (refus).
            let curve = plan.as_ref().map_or_else(
                |_| sim_core::World::rail_curve(city_ui::tools::point(*from), city_ui::tools::point(*via), city_ui::tools::point(*to)),
                |p| p.curve,
            );
            let color = if plan.is_ok() { [0.3, 0.95, 0.5, 0.6] } else { [1.0, 0.3, 0.25, 0.6] };
            let mut data = urban::UrbanMesh::default();
            rail_ribbon(world, &curve, color, &mut data);
            fill_flat(&mut data);
            (data, materials.terrain.clone())
        }
        Some(Ghost::RailTarget { at } | Ghost::MetroTarget { at }) => {
            let mut data = urban::UrbanMesh::default();
            let net = if matches!(tools.ghost, Some(Ghost::MetroTarget { .. })) { world.metro() } else { world.rails() };
            let target = net.and_then(|r| {
                let (seg, _, _) = r.nearest(city_ui::tools::point(*at), sim_core::Fixed::from_int(sim_core::rail::TRACK_REACH_M), |s| s.station.is_none())?;
                r.segment(seg).map(|s| s.curve)
            });
            if let Some(curve) = target {
                rail_ribbon(world, &curve, [1.0, 0.3, 0.25, 0.7], &mut data);
            }
            fill_flat(&mut data);
            (data, materials.terrain.clone())
        }
        Some(Ghost::DamTarget { id }) => {
            let mut data = urban::UrbanMesh::default();
            if let Some(dam) = world.dams().iter().find(|d| d.id == *id) {
                let p = |q: sim_core::Point| [q.x.to_f32(), q.y.to_f32()];
                crate::nature::dam_wall(world, p(dam.from), p(dam.to), dam.crest_cm as f32 / 100.0 + 0.4, [1.0, 0.3, 0.25, 0.6], &mut data);
            }
            fill_flat(&mut data);
            (data, materials.terrain.clone())
        }
        Some(Ghost::BusStop { plan } | Ghost::TaxiStand { plan } | Ghost::TramStop { plan }) => {
            let mut data = urban::UrbanMesh::default();
            transit::all_stops(world, &mut data);
            if let Ok(place) = plan {
                let (curb, axis) = ([place.curb.x.to_f32(), place.curb.y.to_f32()], [place.point.x.to_f32(), place.point.y.to_f32()]);
                transit::dash(world, axis, curb, 1.2, [0.3, 0.95, 0.5, 0.75], &mut data);
                transit::disc(world, curb, 3.2, [0.3, 0.95, 0.5, 0.8], &mut data);
            }
            fill_flat(&mut data);
            (data, materials.terrain.clone())
        }
        Some(Ghost::FerryPier { plan }) => {
            let mut data = urban::UrbanMesh::default();
            transit::all_stops(world, &mut data);
            if let Ok((dock, shore)) = plan {
                let (dock, shore) = ([dock.x.to_f32(), dock.y.to_f32()], [shore.x.to_f32(), shore.y.to_f32()]);
                transit::dash(world, shore, dock, 2.0, [0.3, 0.95, 0.5, 0.75], &mut data);
                transit::disc(world, dock, 6.0, [0.3, 0.95, 0.5, 0.8], &mut data);
            }
            fill_flat(&mut data);
            (data, materials.terrain.clone())
        }
        Some(Ghost::BusLine { stops, hover, closes }) => {
            let mut data = urban::UrbanMesh::default();
            transit::all_stops(world, &mut data);
            let spots: Vec<[f32; 2]> = stops.iter().filter_map(|id| transit::stop_spot(world, *id)).collect();
            let picked = [0.98, 0.8, 0.25, 0.85];
            for pair in spots.windows(2) {
                transit::dash(world, pair[0], pair[1], 1.6, picked, &mut data);
            }
            for (i, at) in spots.iter().enumerate() {
                transit::disc(world, *at, if i == 0 { 4.2 } else { 3.4 }, picked, &mut data);
            }
            if let Some(at) = hover.and_then(|id| transit::stop_spot(world, id)) {
                if let Some(last) = spots.last().filter(|_| !stops.contains(&hover.unwrap_or(u32::MAX)) || *closes) {
                    transit::dash(world, *last, at, 1.2, [0.3, 0.95, 0.5, 0.75], &mut data);
                }
                transit::disc(world, at, 4.6, [0.3, 0.95, 0.5, 0.8], &mut data);
            }
            fill_flat(&mut data);
            (data, materials.terrain.clone())
        }
        Some(Ghost::StopTarget { id }) => {
            let mut data = urban::UrbanMesh::default();
            if let Some(at) = transit::stop_spot(world, *id) {
                transit::disc(world, at, 4.6, [1.0, 0.3, 0.25, 0.75], &mut data);
            }
            fill_flat(&mut data);
            (data, materials.terrain.clone())
        }
        Some(Ghost::TramTracks { segment: Some(segment), remove, plan }) => {
            // La rue visée, surélevée, avec ses rails : verte (pose),
            // rouge (retrait, ou refus).
            let strips: Vec<RoadStrip> = crate::scene::roads(world)
                .into_iter()
                .filter(|s| world.roads().segment(*segment).is_some_and(|seg| s.nodes == [seg.a.raw(), seg.b.raw()]))
                .map(|mut s| {
                    for p in &mut s.points {
                        p[1] += 0.6;
                    }
                    s.nodes = [u32::MAX - 1, u32::MAX];
                    s.ring_center = None;
                    s.tram = true;
                    s
                })
                .collect();
            let handle = if *remove || plan.is_err() { materials.bulldoze.clone() } else { materials.valid.clone() };
            (roads::road_mesh(world, &strips), handle)
        }
        Some(Ghost::RoadTarget { segment }) => {
            let strips: Vec<RoadStrip> = crate::scene::roads(world)
                .into_iter()
                .filter(|s| world.roads().segment(*segment).is_some_and(|seg| s.nodes == [seg.a.raw(), seg.b.raw()]))
                .map(|mut s| {
                    for p in &mut s.points {
                        p[1] += 0.6;
                    }
                    s.nodes = [u32::MAX - 1, u32::MAX];
                    s.ring_center = None;
                    s
                })
                .collect();
            (roads::road_mesh(world, &strips), materials.bulldoze.clone())
        }
        _ => (urban::UrbanMesh::default(), materials.valid.clone()),
    };
    if data.is_empty() {
        *visibility = Visibility::Hidden;
        return;
    }
    if let Some(mut target) = meshes.get_mut(&mesh.0) {
        *target = urban_mesh_public(data);
    }
    material.0 = handle;
    *visibility = Visibility::Visible;
}

/// Ruban au sol de l'emprise d'une voie double (fantôme de l'outil).
fn rail_ribbon(world: &World, curve: &sim_core::BezierCubic, color: [f32; 4], data: &mut urban::UrbanMesh) {
    let mut samples = Vec::new();
    curve.sample_into(curve.suggested_steps().max(2), &mut samples);
    let width = 2.0 * sim_core::rail::TRACK_REACH_M as f32;
    for w in samples.windows(2) {
        transit::dash(world, [w[0].x.to_f32(), w[0].y.to_f32()], [w[1].x.to_f32(), w[1].y.to_f32()], width, color, data);
    }
}

fn update_stats(sim: Res<Sim>, texts: Res<Texts>, mut stats: Query<(&Stat, &mut Text)>, mut fills: Query<(&DemandFill, &mut Node)>) {
    let snapshot = sim.world.snapshot();
    let days_per_month = sim.world.config().days_per_month.max(1);
    for (stat, mut text) in &mut stats {
        let value = match stat {
            Stat::Population => text::inhabitants(&texts, snapshot.population),
            Stat::DevelopmentPoints => {
                let Some(p) = sim.world.progression() else { continue };
                texts.format("hud-development-value", &[("points", Arg::from(p.points().1))])
            }
            Stat::Milestone => {
                let Some(p) = sim.world.progression() else { continue };
                milestone_label(&texts, p.milestone())
            }
            Stat::Funds => text::money(&texts, snapshot.funds_cents),
            Stat::Weather => {
                let Some(climate) = sim.world.climate() else { continue };
                let key = match climate.precipitation_mm() {
                    0 => "hud-weather-value",
                    _ if climate.snows() => "hud-weather-snow",
                    _ => "hud-weather-rain",
                };
                let degrees = (climate.temperature_dc(snapshot.hour) as f32 / 10.0).round() as i64;
                let season = texts.text(sim_core::Climate::season(snapshot.month).message_key());
                texts.format(key, &[("season", Arg::from(season)), ("temperature", Arg::from(degrees))])
            }
            // Le calendrier compte depuis 0 ; on affiche mois et jour du mois depuis 1.
            Stat::Date => texts.format(
                "hud-date-value",
                &[("month", Arg::from(snapshot.month + 1)), ("day", Arg::from(snapshot.day % days_per_month + 1)), ("hour", Arg::from(snapshot.hour))],
            ),
        };
        if text.0 != value {
            text.0 = value;
        }
    }
    let demand = [snapshot.demand.residential, snapshot.demand.commercial, snapshot.demand.industrial];
    for (fill, mut node) in &mut fills {
        let height = Val::Percent(demand[fill.0].to_f32().clamp(0.0, 1.0) * 100.0);
        if node.height != height {
            node.height = height;
        }
    }
}

fn update_feed(time: Res<Time>, mut feed: ResMut<Feed>, mut lines: Query<(&FeedLine, &mut Text, &mut TextColor, &mut Node)>) {
    let dt = time.delta_secs();
    for item in &mut feed.items {
        item.1 += dt;
    }
    feed.items.retain(|item| item.1 < 9.0);
    for (line, mut text, mut color, mut node) in &mut lines {
        match feed.items.get(line.0) {
            Some((message, age, error)) => {
                if text.0 != *message {
                    text.0.clone_from(message);
                }
                let fade = (9.0 - age).clamp(0.0, 1.0);
                let base = if *error { TEXT_ERROR } else { TEXT };
                color.0 = base.with_alpha(fade);
                node.display = Display::Flex;
            }
            None => node.display = Display::None,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn update_tooltip(
    windows: Query<&Window>,
    tools: Res<Tools>,
    texts: Res<Texts>,
    sim: Res<Sim>,
    over: Res<PointerOverHud>,
    mut tooltip: Query<(&mut Text, &mut TextColor, &mut Node), With<Tooltip>>,
    buttons: Query<&HudButton>,
    module_test: Res<ModuleTest>,
) {
    let Ok((mut text, mut color, mut node)) = tooltip.single_mut() else { return };
    let mut cursor = windows.iter().next().and_then(Window::cursor_position);
    // Test des modules : survol simulé, curseur au bord du panneau.
    if module_test.hover.is_some() {
        cursor = windows.iter().next().map(|w| Vec2::new(w.width() - 560.0, 420.0));
    }
    // Bouton verrouillé sous le curseur : le palier qui le débloque.
    // Nœud de l'arbre sous le curseur : son prix, ou ce qui manque.
    let hovered = module_test.hover.or_else(|| buttons.iter().find(|b| b.hovered).map(|b| b.action));
    let explained = hovered.and_then(|action| match (action, lock(action, &sim.world, tools.selected)) {
        (Action::Module(module, build), l) => {
            let Some(Selected::Service(id)) = tools.selected else { return None };
            let hint = module_hint(&sim.world, &texts, id, module, build)?;
            Some(match l {
                Some(l) => (format!("{hint}\n{}", lock_text(&texts, l)), true),
                None => (hint, false),
            })
        }
        (_, Some(l)) => Some((lock_text(&texts, l), true)),
        (Action::Develop(kind), None) => {
            let name = Arg::from(texts.text(kind.message_key()));
            if sim.world.progression().is_some_and(|p| p.developed(kind)) {
                Some((texts.format("development-done", &[("name", name)]), false))
            } else {
                Some((texts.format("development-buy", &[("name", name), ("points", Arg::from(kind.node().map_or(0, |n| n.cost)))]), false))
            }
        }
        _ => None,
    });
    if let (Some(cursor), Some((message, error))) = (cursor, explained) {
        if text.0 != message {
            text.0 = message;
        }
        color.0 = if error { TEXT_ERROR } else { TEXT };
        let width = windows.iter().next().map_or(f32::MAX, Window::width);
        place_tooltip(&mut node, cursor.x, width, &text.0);
        node.top = Val::Px((cursor.y - 44.0).max(0.0));
        node.display = Display::Flex;
        return;
    }
    let (Some(cursor), false, false) = (cursor, over.0, tools.controller.tool == Tool::Select) else {
        node.display = Display::None;
        return;
    };
    let hint = texts.text(tools.controller.tool.hint_key(tools.controller.step()));
    let (message, error) = match &tools.ghost {
        Some(Ghost::Road { from, to, spec, length_m, validity, angle_deg, slope_pct, elevation, .. }) => {
            let mut details =
                texts.format("tool-road-details", &[("name", Arg::from(text::road_type(&texts, *spec))), ("length", Arg::from(length_m.round()))]);
            // Règles 36 : le prix de la pose (estimé en ligne droite).
            let mut broke = false;
            if sim.world.road_prices_on() {
                use city_ui::tools::point;
                let fixed = |m: f32| sim_core::Fixed::from_ratio((m * 100.0).round() as i32, 100);
                let curve = sim_core::BezierCubic::straight(point(*from), point(*to));
                let cost = sim.world.road_price_cents(curve, fixed(*length_m), *spec, [fixed(elevation[0]), fixed(elevation[1])]);
                details.push_str(" · ");
                details.push_str(&texts.format("tool-road-cost", &[("cost", Arg::from(text::money(&texts, cost)))]));
                broke = cost > sim.world.treasury().funds_cents;
            }
            if *elevation != [0.0; 2] {
                let meters = |e: f32| format!("{e:+}");
                let heights =
                    if elevation[0] == elevation[1] { meters(elevation[0]) } else { format!("{} → {}", meters(elevation[0]), meters(elevation[1])) };
                details.push_str(" · ");
                details.push_str(&texts.format("tool-road-height", &[("meters", Arg::from(heights))]));
            }
            if let Some(angle) = angle_deg {
                details.push_str(" · ");
                details.push_str(&texts.format("tool-road-angle", &[("angle", Arg::from(angle.round()))]));
            }
            details.push_str(" · ");
            details.push_str(&texts.format("tool-road-slope", &[("slope", Arg::from((f64::from(*slope_pct) * 10.0).round() / 10.0))]));
            match validity {
                Ok(()) if broke => (format!("{details}\n{}", texts.text("error-insufficient-funds")), true),
                Ok(()) => (format!("{details}\n{hint}"), false),
                Err(key) => (format!("{details}\n{}", texts.text(key)), true),
            }
        }
        Some(Ghost::RoadGrid { lines, length_m, validity, .. }) => {
            let details = texts.format("tool-grid-details", &[("streets", Arg::from(lines.len() as u32)), ("length", Arg::from(length_m.round()))]);
            match validity {
                Ok(()) => (format!("{details}\n{hint}"), false),
                Err(key) => (format!("{details}\n{}", texts.text(key)), true),
            }
        }
        Some(Ghost::Roundabout { radius_m, spec, validity, .. }) => {
            // Diamètre extérieur et longueur de l'anneau.
            let details = texts.format(
                "tool-roundabout-details",
                &[
                    ("diameter", Arg::from(((radius_m + spec.reach_m().to_f32()) * 2.0).round())),
                    ("ring", Arg::from((radius_m * std::f32::consts::TAU).round())),
                    ("lanes", Arg::from(u32::from(spec.forward_lanes))),
                ],
            );
            match validity {
                Ok(()) => (format!("{details}\n{hint}"), false),
                Err(key) => (format!("{details}\n{}", texts.text(key)), true),
            }
        }
        Some(Ghost::Junction { now, next, validity, .. }) => {
            let crossings = |on: bool| texts.text(if on { "tool-junction-crossings-on" } else { "tool-junction-crossings-off" });
            let details = texts.format(
                "tool-junction-details",
                &[
                    ("now", Arg::from(texts.text(now.mode.message_key()))),
                    ("crossings", Arg::from(crossings(now.crossings))),
                    ("next", Arg::from(texts.text(next.mode.message_key()))),
                    ("next_crossings", Arg::from(crossings(next.crossings))),
                ],
            );
            // Règles 35 : voies de tourne et gauche interdite.
            let details = if sim.world.roads().turn_rules() {
                let on_off = |on: bool| texts.text(if on { "tool-junction-crossings-on" } else { "tool-junction-crossings-off" });
                let left = |banned: bool| texts.text(if banned { "tool-junction-left-banned" } else { "tool-junction-left-allowed" });
                let turns = texts.format(
                    "tool-junction-turns",
                    &[
                        ("lanes", Arg::from(on_off(now.turn_lanes))),
                        ("next_lanes", Arg::from(on_off(next.turn_lanes))),
                        ("left", Arg::from(left(now.no_left))),
                        ("next_left", Arg::from(left(next.no_left))),
                    ],
                );
                format!("{details}\n{turns}")
            } else {
                details
            };
            match validity {
                Ok(()) => (format!("{details}\n{hint}"), false),
                Err("tool-error-junction-same") => (format!("{details}\n{}", texts.text("tool-error-junction-same")), true),
                Err(key) => (texts.text(key), true),
            }
        }
        Some(Ghost::Interchange { kind, length_m, validity, .. }) => {
            let details = texts.format("tool-interchange-details", &[("name", Arg::from(texts.text(kind.key()))), ("length", Arg::from(length_m.round()))]);
            match validity {
                Ok(()) => (format!("{details}\n{hint}"), false),
                Err(key) => (format!("{details}\n{}", texts.text(key)), true),
            }
        }
        Some(Ghost::BusStop { plan }) => match plan {
            Ok(_) => {
                let details = texts.format(
                    "bus-stop-details",
                    &[
                        ("cost", Arg::from(text::money(&texts, sim_core::transit::STOP_COST_CENTS))),
                        ("upkeep", Arg::from(text::money(&texts, sim_core::transit::STOP_UPKEEP_CENTS))),
                    ],
                );
                (format!("{details}\n{hint}"), false)
            }
            Err(error) => (texts.text(error.message_key()), true),
        },
        Some(Ghost::TramStop { plan }) => match plan {
            Ok(_) => {
                let details = texts.format(
                    "tram-stop-details",
                    &[
                        ("cost", Arg::from(text::money(&texts, sim_core::transit::TRAM_STOP_COST_CENTS))),
                        ("upkeep", Arg::from(text::money(&texts, sim_core::transit::TRAM_STOP_UPKEEP_CENTS))),
                    ],
                );
                (format!("{details}\n{hint}"), false)
            }
            Err(error) => (texts.text(error.message_key()), true),
        },
        Some(Ghost::TramTracks { segment, remove, plan }) => match (segment, plan) {
            (None, _) => (hint, false),
            (Some(_), Ok(_)) if *remove => (format!("{}\n{hint}", texts.text("tram-tracks-remove")), false),
            (Some(_), Ok(cost)) => {
                let details = texts.format("tram-tracks-details", &[("cost", Arg::from(text::money(&texts, *cost)))]);
                (format!("{details}\n{hint}"), false)
            }
            (Some(_), Err(error)) => (texts.text(error.message_key()), true),
        },
        Some(Ghost::FerryPier { plan }) => match plan {
            Ok(_) => {
                let details = texts.format(
                    "ferry-pier-details",
                    &[
                        ("cost", Arg::from(text::money(&texts, sim_core::ferry::PIER_COST_CENTS))),
                        ("upkeep", Arg::from(text::money(&texts, sim_core::ferry::PIER_UPKEEP_CENTS))),
                    ],
                );
                (format!("{details}\n{hint}"), false)
            }
            Err(error) => (texts.text(error.message_key()), true),
        },
        Some(Ghost::TaxiStand { plan }) => match plan {
            Ok(_) => {
                let details = texts.format(
                    "taxi-stand-details",
                    &[
                        ("cost", Arg::from(text::money(&texts, sim_core::transit::STAND_COST_CENTS))),
                        ("upkeep", Arg::from(text::money(&texts, sim_core::transit::STAND_UPKEEP_CENTS))),
                    ],
                );
                (format!("{details}\n{hint}"), false)
            }
            Err(error) => (texts.text(error.message_key()), true),
        },
        Some(Ghost::BusLine { stops, hover, closes }) => {
            let mut lines = Vec::new();
            if !stops.is_empty() {
                lines.push(texts.format("bus-line-details", &[("count", Arg::from(stops.len()))]));
            }
            if *closes {
                lines.push(texts.text("bus-line-close"));
            } else if hover.is_some_and(|id| stops.contains(&id)) {
                lines.push(texts.text("bus-line-picked"));
            } else {
                lines.push(hint);
            }
            (lines.join("\n"), false)
        }
        Some(Ghost::Parcel { column, row, price }) => {
            let cost = |cents: i64| texts.format("land-price", &[("price", Arg::from(text::money(&texts, cents)))]);
            match price {
                Ok(cents) => (format!("{}\n{hint}", cost(*cents)), false),
                Err(LandError::InsufficientFunds) => {
                    let cents = sim.world.parcel_price_cents(*column, *row);
                    (format!("{}\n{}", cost(cents), texts.text(LandError::InsufficientFunds.message_key())), true)
                }
                Err(error) => (texts.text(error.message_key()), *error != LandError::AlreadyOwned),
            }
        }
        Some(Ghost::Zone { zone, plan, .. }) => match plan {
            Ok(changes) => {
                let cell = world_cell_m2(&sim.world);
                let area = changes.iter().map(ZoneChange::changed).sum::<u32>() * cell;
                let area = text::number(&texts, i64::from(area));
                (format!("{}\n{hint}", texts.format("zone-details", &[("name", Arg::from(text::zone(&texts, *zone))), ("area", Arg::from(area))])), false)
            }
            Err(ZoneError::TooFewCorners | ZoneError::NoEffect) => (hint, false),
            Err(error) => (texts.text(error.message_key()), true),
        },
        Some(Ghost::Paint { stroke, plan, .. }) => match plan {
            Ok(_) => (texts.format("paint-details", &[("name", Arg::from(texts.text(stroke.surface.map_or("paint-natural", |s| s.message_key()))))]), false),
            Err(sim_core::TerraformError::NoEffect) => (String::new(), false),
            Err(error) => (texts.text(error.message_key()), true),
        },
        Some(Ghost::Service { kind, plan }) => {
            let (w, d) = kind.cells();
            let details = texts.format(
                "service-details",
                &[
                    ("name", Arg::from(texts.text(kind.message_key()))),
                    ("width", Arg::from(w * sim_core::service::CELL_M)),
                    ("depth", Arg::from(d * sim_core::service::CELL_M)),
                    ("cost", Arg::from(text::money(&texts, kind.cost_cents()))),
                ],
            );
            match plan {
                Ok(_) => (format!("{details}\n{hint}"), false),
                Err((error, _)) => (format!("{details}\n{}", texts.text(error.message_key())), true),
            }
        }
        Some(Ghost::PowerLine { plan, .. }) => match plan {
            Ok(line) => {
                use sim_core::transmission::LineEnd;
                let world = &sim.world;
                let end = |p: sim_core::Point| match world.line_end(p) {
                    LineEnd::Service(i) => world.services().get(i).map_or_else(String::new, |s| texts.text(s.kind.message_key())),
                    LineEnd::Outside => texts.text("line-end-outside"),
                    LineEnd::Free if world.power_lines().iter().any(|l| l.from == p || l.to == p) => texts.text("line-end-line"),
                    LineEnd::Free => texts.text("line-end-free"),
                };
                let details = texts.format(
                    "line-details",
                    &[
                        ("length", Arg::from(line.length_m())),
                        ("cost", Arg::from(text::money(&texts, line.cost_cents))),
                        ("from", Arg::from(end(line.from))),
                        ("to", Arg::from(end(line.to))),
                    ],
                );
                (details, false)
            }
            Err(error) => (texts.text(error.message_key()), true),
        },
        Some(Ghost::Rail { plan, .. }) if matches!(tools.controller.tool, Tool::Metro { .. }) => match plan {
            Ok(rail) => (
                format!(
                    "{}\n{hint}",
                    texts.format(
                        "metro-details",
                        &[
                            ("level", Arg::from(city_ui::text::metro_level_key(rail.level))),
                            ("length", Arg::from(rail.length_m.to_f32().round() as i64)),
                            ("cost", Arg::from(text::money(&texts, rail.cost_cents))),
                        ],
                    )
                ),
                false,
            ),
            Err(error) => (texts.text(error.metro_message_key()), true),
        },
        Some(Ghost::Rail { plan, .. }) => match plan {
            Ok(rail) => {
                let mut details = texts.format(
                    "rail-details",
                    &[
                        ("elevated", Arg::from(if rail.elevated { "yes" } else { "no" })),
                        ("length", Arg::from(rail.length_m.to_f32().round() as i64)),
                        ("cost", Arg::from(text::money(&texts, rail.cost_cents))),
                    ],
                );
                if rail.crossings > 0 {
                    details = format!("{details}\n{}", texts.format("rail-crossings", &[("count", Arg::from(rail.crossings))]));
                }
                (format!("{details}\n{hint}"), false)
            }
            Err(error) => (texts.text(error.message_key()), true),
        },
        Some(Ghost::RailTarget { .. }) => (texts.text("rail-remove"), false),
        Some(Ghost::MetroTarget { .. }) => (texts.text("metro-remove"), false),
        Some(Ghost::Dam { plan, .. }) => match plan {
            Ok(dam) => {
                let tile = sim.world.config().tile_size_m as f32;
                let before = dam.reservoir.iter().filter_map(|i| sim.world.terrain().water_level_cm(TileId::new(*i))).min().unwrap_or(dam.level_cm);
                let dams: Vec<_> = sim.world.dams().iter().cloned().chain([(**dam).clone()]).collect();
                let details = texts.format(
                    "dam-details",
                    &[
                        ("area", Arg::from((dam.reservoir.len() as f32 * tile * tile / 10_000.0).round())),
                        ("rise", Arg::from(f64::from((dam.level_cm - before) / 10) / 10.0)),
                        ("cost", Arg::from(text::money(&texts, dam.cost_cents))),
                        ("cut", Arg::from(sim_core::dam::flood_cut_percent(&dams))),
                    ],
                );
                (details, false)
            }
            Err(error) => (texts.text(error.message_key()), true),
        },
        Some(Ghost::Terrain { center, stroke, plan, validity }) => {
            let altitude = sim.world.altitude_at(city_ui::tools::point(*center)).to_f32();
            let mut lines = vec![texts.format(
                "terrain-details",
                &[("name", Arg::from(texts.text(stroke.kind.message_key()))), ("altitude", Arg::from((f64::from(altitude) * 10.0).round() / 10.0))],
            )];
            if stroke.kind == BrushKind::Slope && stroke.points.len() > 1 {
                let max = sim_core::terraform::SLOPE_MAX_PERCENT[usize::from(stroke.strength).min(2)];
                lines.push(texts.format("terrain-grade", &[("grade", Arg::from(f64::from(plan.grade_permille) / 10.0)), ("max", Arg::from(max))]));
            }
            if !plan.changes.is_empty() {
                lines.push(texts.format(
                    "terrain-cost",
                    &[("volume", Arg::from(text::number(&texts, plan.volume_m3))), ("cost", Arg::from(text::money(&texts, plan.cost_cents)))],
                ));
            }
            if !plan.locked.is_empty() {
                lines.push(texts.text("terrain-locked"));
            }
            // Pente : sans trajet, ce n'est pas encore une erreur.
            let waiting = stroke.kind == BrushKind::Slope && stroke.points.len() < 2;
            match validity {
                Err(error) if !waiting => lines.push(texts.text(error.message_key())),
                _ => lines.push(hint),
            }
            (lines.join("\n"), validity.is_err() && !waiting)
        }
        _ => (hint, false),
    };
    if text.0 != message {
        text.0 = message;
    }
    color.0 = if error { TEXT_ERROR } else { TEXT };
    // Près du bord droit ou bas, l'infobulle passe de l'autre côté du curseur.
    let (width, height) = windows.iter().next().map_or((f32::MAX, f32::MAX), |w| (w.width(), w.height()));
    place_tooltip(&mut node, cursor.x, width, &text.0);
    node.top = Val::Px(if cursor.y > height - 140.0 { cursor.y - 60.0 } else { cursor.y + 18.0 });
    node.display = Display::Flex;
}

/// Place la bulle à droite du curseur, ou à sa gauche si elle sortirait
/// de l'écran : sa largeur s'estime d'après sa plus longue ligne.
fn place_tooltip(node: &mut Node, x: f32, width: f32, message: &str) {
    let chars = message.lines().map(|l| l.chars().count()).max().unwrap_or(0) as f32;
    let estimate = chars * 7.0 + 24.0;
    let left = if x + 18.0 + estimate > width { (x - 18.0 - estimate).max(4.0) } else { x + 18.0 };
    node.left = Val::Px(left);
}

/// « 3 · Village ».
fn milestone_label(texts: &Texts, milestone: u8) -> String {
    texts.format("hud-milestone-value", &[("number", Arg::from(u32::from(milestone))), ("name", Arg::from(text::milestone_name(texts, milestone)))])
}

/// Panneau des paliers : où en est la ville, et les paliers suivants.
fn progression_content(tools: &Tools, world: &World, texts: &Texts) -> Option<(String, Vec<(String, String)>)> {
    use sim_core::progression::{MILESTONE_REWARD_CENTS, MILESTONE_XP, MILESTONES};
    // Remplacé par la page de progression.
    if !tools.progression_open || tools.development_open {
        return None;
    }
    let p = world.progression()?;
    let number = |v: u64| text::number(texts, v as i64);
    let (_, next) = p.span();
    let xp = next
        .map_or_else(|| number(p.xp()), |next| texts.format("progression-xp-value", &[("xp", Arg::from(number(p.xp()))), ("next", Arg::from(number(next)))]));
    let mut rows = vec![(texts.text("progression-milestone"), milestone_label(texts, p.milestone())), (texts.text("progression-xp"), xp)];
    if let Some(territory) = world.territory() {
        let permits = texts.format("progression-permits-value", &[("used", Arg::from(territory.bought())), ("total", Arg::from(p.permits()))]);
        rows.push((texts.text("progression-permits"), permits));
    }
    if world.development_on() {
        let (earned, available) = p.points();
        let points = texts.format("progression-points-value", &[("available", Arg::from(available)), ("earned", Arg::from(earned))]);
        rows.push((texts.text("progression-points"), points));
    }
    let first = usize::from(p.milestone()) + 1;
    if first < MILESTONES {
        rows.push((texts.text("progression-upcoming"), String::new()));
    }
    for m in first..MILESTONES.min(first + PANEL_ROWS - rows.len() - 1) {
        let value = texts
            .format("progression-step", &[("xp", Arg::from(number(MILESTONE_XP[m]))), ("reward", Arg::from(text::money(texts, MILESTONE_REWARD_CENTS[m])))]);
        rows.push((milestone_label(texts, m as u8), value));
    }
    Some((texts.text("progression-title"), rows))
}

/// Bloc et jauge des paliers, déblocages à venir, bandeau d'un palier atteint.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn update_progression(
    time: Res<Time>,
    sim: Res<Sim>,
    texts: Res<Texts>,
    mut banner: ResMut<MilestoneBanner>,
    mut blocks: Query<&mut Node, (With<ProgressionBlock>, Without<XpFill>, Without<Banner>)>,
    mut fills: Query<&mut Node, (With<XpFill>, Without<ProgressionBlock>, Without<Banner>)>,
    mut banners: Query<&mut Node, (With<Banner>, Without<ProgressionBlock>, Without<XpFill>)>,
    mut unlocks: Query<&mut Text, (With<ProgressionUnlocks>, Without<BannerText>)>,
    mut banner_texts: Query<(&BannerText, &mut Text), Without<ProgressionUnlocks>>,
) {
    let progression = sim.world.progression();
    for mut node in &mut blocks {
        let display = if progression.is_some() { Display::Flex } else { Display::None };
        if node.display != display {
            node.display = display;
        }
    }
    if let Some(p) = progression {
        let (from, next) = p.span();
        let share = next.map_or(1.0, |next| (p.xp().saturating_sub(from)) as f32 / (next - from).max(1) as f32);
        for mut node in &mut fills {
            let width = Val::Percent(share.clamp(0.0, 1.0) * 100.0);
            if node.width != width {
                node.width = width;
            }
        }
        let next_milestone = p.milestone() + 1;
        let line = if usize::from(next_milestone) < sim_core::progression::MILESTONES {
            texts.format(
                "progression-next-unlocks",
                &[
                    ("milestone", Arg::from(milestone_label(&texts, next_milestone))),
                    ("unlocks", Arg::from(unlocks_or_none(&texts, next_milestone, sim.world.rules()))),
                ],
            )
        } else {
            texts.text("progression-all-reached")
        };
        for mut text in &mut unlocks {
            if text.0 != line {
                text.0.clone_from(&line);
            }
        }
    }
    // Bandeau : visible quelques secondes après un palier.
    if let Some((_, _, age)) = &mut banner.shown {
        *age += time.delta_secs();
        if *age > BANNER_SECONDS {
            banner.shown = None;
        }
    }
    for mut node in &mut banners {
        let display = if banner.shown.is_some() { Display::Flex } else { Display::None };
        if node.display != display {
            node.display = display;
        }
    }
    let Some((milestone, reward, _)) = banner.shown else { return };
    for (which, mut text) in &mut banner_texts {
        let value = if which.0 == 0 {
            texts.format("banner-milestone", &[("milestone", Arg::from(milestone_label(&texts, milestone)))])
        } else {
            let detail = texts.format(
                "banner-milestone-detail",
                &[("reward", Arg::from(text::money(&texts, reward))), ("unlocks", Arg::from(unlocks_or_none(&texts, milestone, sim.world.rules())))],
            );
            let points = sim_core::progression::MILESTONE_POINTS[usize::from(milestone)];
            if sim.world.development_on() && points > 0 {
                format!("{detail}\n{}", texts.format("banner-points", &[("points", Arg::from(points))]))
            } else {
                detail
            }
        };
        if text.0 != value {
            text.0 = value;
        }
    }
}

/// `CITYMAYOR_XP=5000` : points d'expansion offerts en début de partie, pour
/// voir paliers et arbre sans jouer (captures ; hors journal).
fn grant_tour_xp(mut sim: ResMut<Sim>) {
    if let Some(xp) = std::env::var("CITYMAYOR_XP").ok().and_then(|v| v.parse().ok()) {
        sim.world.grant_xp_for_tour(xp);
    }
}

/// Bouton et panneau de l'arbre de développement.
#[allow(clippy::type_complexity)]
fn update_development(
    sim: Res<Sim>,
    texts: Res<Texts>,
    mut tools: ResMut<Tools>,
    mut nodes: ParamSet<(Query<&mut Node, With<DevelopmentBlock>>, Query<&mut Node, With<DevelopmentPanel>>, Query<&mut Node, With<HelpLine>>)>,
    mut points: Query<&mut Text, With<DevelopmentPoints>>,
) {
    let on = sim.world.development_on();
    tools.development_open &= sim.world.progression().is_some();
    let open = tools.development_open;
    let show = |node: &mut Node, visible: bool| {
        let display = if visible { Display::Flex } else { Display::None };
        if node.display != display {
            node.display = display;
        }
    };
    for mut node in &mut nodes.p0() {
        show(&mut node, on);
    }
    for mut node in &mut nodes.p1() {
        show(&mut node, open);
    }
    for mut node in &mut nodes.p2() {
        show(&mut node, !open);
    }
    let Some(p) = sim.world.progression().filter(|_| open) else { return };
    let (earned, available) = p.points();
    let line = texts.format("development-points", &[("available", Arg::from(available)), ("earned", Arg::from(earned))]);
    for mut text in &mut points {
        if text.0 != line {
            text.0.clone_from(&line);
        }
    }
}

/// Rubans des lignes : visibles avec les outils et panneaux des transports
/// (ou la vue d'information), la ligne inspectée en avant.
fn update_line_ribbons(
    tools: Res<Tools>,
    sim: Res<Sim>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut ribbons: Query<(&Mesh3d, &mut Visibility), With<LineRibbons>>,
    mut last: Local<Option<(u32, Option<u32>)>>,
) {
    let Ok((mesh, mut visibility)) = ribbons.single_mut() else { return };
    let Some(transit) = sim.world.transit() else { return };
    let focus = match tools.selected {
        Some(Selected::BusLine(id)) => Some(id),
        _ => None,
    };
    let shown = tools.open == Some(Category::Transport)
        || tools.lines_open
        || focus.is_some()
        || matches!(tools.controller.tool, Tool::BusStop | Tool::BusLine | Tool::TaxiStand | Tool::TramStop | Tool::TramTracks | Tool::FerryPier)
        || tools.overlay == Some(Overlay::Transit);
    let wanted = if shown { Visibility::Visible } else { Visibility::Hidden };
    if *visibility != wanted {
        *visibility = wanted;
    }
    let key = (transit.revision(), focus);
    if !shown || *last == Some(key) {
        return;
    }
    *last = Some(key);
    if let Some(mut target) = meshes.get_mut(&mesh.0) {
        *target = urban_mesh_public(crate::transit::line_ribbons(&sim.world, focus));
    }
}

/// Boutons de réglage : seulement dans la fiche d'une ligne de bus.
#[allow(clippy::type_complexity)]
fn update_line_controls(
    tools: Res<Tools>,
    sim: Res<Sim>,
    mut lines: Query<&mut Node, (With<LineControls>, Without<TaxiControls>, Without<CoachControls>)>,
    mut taxis: Query<&mut Node, (With<TaxiControls>, Without<LineControls>, Without<CoachControls>)>,
    mut coaches: Query<&mut Node, (With<CoachControls>, Without<LineControls>, Without<TaxiControls>)>,
) {
    let flex = |on: bool| if on { Display::Flex } else { Display::None };
    let show = |node: &mut Node, display: Display| {
        if node.display != display {
            node.display = display;
        }
    };
    let line = flex(matches!(tools.selected, Some(Selected::BusLine(_))));
    let taxi = flex(transit::taxi_depot_selected(&tools, &sim.world));
    let coach = flex(transit::station_selected(&tools, &sim.world));
    lines.iter_mut().for_each(|mut n| show(&mut n, line));
    taxis.iter_mut().for_each(|mut n| show(&mut n, taxi));
    coaches.iter_mut().for_each(|mut n| show(&mut n, coach));
}

/// Boutons des modules : seulement dans la fiche d'un service qui en
/// accepte (règles 38 et plus) ; « ajouter » tant que le module manque,
/// « démolir » une fois construit.
#[allow(clippy::type_complexity)]
fn update_module_controls(
    tools: Res<Tools>,
    sim: Res<Sim>,
    mut column: Query<&mut Node, (With<ModuleControls>, Without<HudButton>)>,
    mut buttons: Query<(&HudButton, &mut Node), Without<ModuleControls>>,
) {
    let service = match tools.selected {
        Some(Selected::Service(id)) if sim.world.modules_on() => sim.world.services().iter().find(|s| s.id == id),
        _ => None,
    };
    let any = service.is_some_and(|s| sim_core::ServiceModule::for_kind(s.kind).next().is_some());
    let display = |on: bool| if on { Display::Flex } else { Display::None };
    for mut node in &mut column {
        if node.display != display(any) {
            node.display = display(any);
        }
    }
    if !any {
        return;
    }
    for (button, mut node) in &mut buttons {
        let Action::Module(module, build) = button.action else { continue };
        let shown = service.is_some_and(|s| module.fits(s.kind) && sim.world.rules() >= module.rules() && s.modules.has(module) != build);
        if node.display != display(shown) {
            node.display = display(shown);
        }
    }
}

/// Panneau de conflit : visible tant qu'un choix attend ; Échap annule.
fn update_conflict(
    mut tools: ResMut<Tools>,
    sim: Res<Sim>,
    texts: Res<Texts>,
    keys: Res<ButtonInput<KeyCode>>,
    mut panels: Query<&mut Node, With<ConflictPanel>>,
    mut lines: Query<&mut Text, With<ConflictText>>,
) {
    if tools.conflict.is_some() && keys.just_pressed(KeyCode::Escape) {
        tools.conflict = None;
    }
    // `CITYMAYOR_CONFLICTTEST=1` : le panneau s'ouvre une fois, pour la
    // première extension posée (route fictive à travers).
    static TEST: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *TEST.get_or_init(|| std::env::var_os("CITYMAYOR_CONFLICTTEST").is_some()) {
        let first = sim.world.services().iter().find_map(|s| s.modules.iter().find(|b| b.plot.is_some()).map(|b| (s.id, b.module, b.plot)));
        if let (Some((id, module, Some(plot))), None) = (first, &tools.conflict) {
            let road = Command::BuildRoad {
                from: plot.at(-plot.half_width, sim_core::Fixed::ZERO),
                to: plot.at(plot.half_width, sim_core::Fixed::ZERO),
                spec: RoadSpec::TWO_WAY,
            };
            tools.conflict = Some(Conflict::road(city_ui::tools::RoadConflict { extensions: vec![(id, module)], command: road }));
            static SHOWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if SHOWN.swap(true, std::sync::atomic::Ordering::Relaxed) {
                tools.conflict = None;
            }
        }
    }
    let display = if tools.conflict.is_some() { Display::Flex } else { Display::None };
    for mut node in &mut panels {
        if node.display != display {
            node.display = display;
        }
    }
    let Some(conflict) = &tools.conflict else { return };
    let line = conflict.text(&sim.world, &texts);
    for mut text in &mut lines {
        if text.0 != line {
            text.0.clone_from(&line);
        }
    }
}

/// Survol d'un bouton de module : le module en transparence à sa place,
/// vert (rouge s'il est grisé), ou rouge pour une démolition.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn update_module_ghost(
    tools: Res<Tools>,
    sim: Res<Sim>,
    test: Res<ModuleTest>,
    materials: Res<GhostMaterials>,
    buttons: Query<&HudButton>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut ghost: Query<(&Mesh3d, &mut MeshMaterial3d<StandardMaterial>, &mut Visibility), With<ModuleGhost>>,
    mut last: Local<Option<(u32, sim_core::ServiceModule, bool, bool)>>,
) {
    let Ok((mesh, mut material, mut visibility)) = ghost.single_mut() else { return };
    let hovered = test.hover.or_else(|| buttons.iter().find(|b| b.hovered && matches!(b.action, Action::Module(..))).map(|b| b.action));
    let world = &sim.world;
    let target = match (hovered, tools.selected) {
        (Some(action @ Action::Module(module, build)), Some(Selected::Service(id))) => {
            Some((id, module, build, build && module_lock(action, world, tools.selected).is_some()))
        }
        _ => None,
    };
    if *last == target {
        return;
    }
    *last = target;
    let service = target.and_then(|(id, ..)| world.services().iter().find(|s| s.id == id));
    let (Some((_, module, build, locked)), Some(service)) = (target, service) else {
        *visibility = Visibility::Hidden;
        return;
    };
    let data = urban::module_model(world, service, module, 0.12);
    if data.is_empty() {
        *visibility = Visibility::Hidden;
        return;
    }
    if let Some(mut target) = meshes.get_mut(&mesh.0) {
        *target = urban_mesh_public(data);
    }
    material.0 = match (build, locked) {
        (true, false) => materials.valid.clone(),
        (true, true) => materials.invalid.clone(),
        (false, _) => materials.bulldoze.clone(),
    };
    *visibility = Visibility::Visible;
}

/// Infobulle d'un bouton de module : ce qu'il change, son prix et son
/// entretien, ou ce que rend sa démolition.
fn module_hint(world: &World, texts: &Texts, id: u32, module: sim_core::ServiceModule, build: bool) -> Option<String> {
    use sim_core::module::Gain;
    let service = *world.services().iter().find(|s| s.id == id)?;
    let name = texts.text(module.message_key());
    if !build {
        let built = service.modules.get(module)?;
        let refund = world.module_refund_cents(id, module)?;
        let percent = if built.paid_cents > 0 { refund * 100 / built.paid_cents } else { 0 };
        return Some(format!(
            "{name}\n{}",
            texts.format(
                "module-refund",
                &[
                    ("refund", Arg::from(text::money(texts, refund))),
                    ("percent", Arg::from(percent)),
                    ("paid", Arg::from(text::money(texts, built.paid_cents))),
                ]
            )
        ));
    }
    let mut after = service;
    after.modules.insert(sim_core::BuiltModule { module, built: world.current_tick(), paid_cents: 0, plot: None });
    let n = |v: u64| Arg::from(text::number(texts, v as i64));
    let line = |key: &str, before: u64, now: u64| texts.format(key, &[("before", n(before)), ("after", n(now))]);
    let mut lines = vec![name];
    match module.gain(service.kind)? {
        Gain::Places(_) => lines.push(line("module-gain-places", service.school_places().into(), after.school_places().into())),
        Gain::Patients(_) => lines.push(line("module-gain-patients", service.patients_per_day(), after.patients_per_day())),
        Gain::Ambulances(_) => {
            lines.push(line("module-gain-ambulances", service.ambulances().into(), after.ambulances().into()));
            lines.push(line("module-gain-patients", service.patients_per_day(), after.patients_per_day()));
        }
        Gain::Bodies(_) => lines.push(line("module-gain-bodies", service.bodies_per_day(), after.bodies_per_day())),
        Gain::Jail(_) => lines.push(line("module-gain-jail", service.jail_places(), after.jail_places())),
        Gain::FireTrucks(_) => lines.push(line("module-gain-fire-trucks", service.fire_trucks().into(), after.fire_trucks().into())),
        Gain::PatrolCars(_) => {
            lines.push(line("module-gain-patrol-cars", service.patrol_cars().into(), after.patrol_cars().into()));
            lines.push(line("module-gain-cases", service.cases_per_day(), after.cases_per_day()));
        }
        Gain::GarbageTrucks(_) => {
            lines.push(line("module-gain-garbage-trucks", service.garbage_trucks().into(), after.garbage_trucks().into()));
            lines.push(line("module-gain-collection", service.collect_kg_day() / 1_000, after.collect_kg_day() / 1_000));
        }
        Gain::Flow(_) if service.kind.water_peak_l() > 0 => {
            lines.push(line("module-gain-water", service.water_peak_l() / 1_000, after.water_peak_l() / 1_000));
        }
        Gain::Flow(_) => lines.push(line("module-gain-sewage", service.sewage_capacity_l() / 1_000, after.sewage_capacity_l() / 1_000)),
        Gain::Storage(_) => {
            lines.push(line("module-gain-storage", service.battery_capacity_kwh() / 1_000, after.battery_capacity_kwh() / 1_000));
            lines.push(line("module-gain-battery-power", service.battery_power_kw() / 1_000, after.battery_power_kw() / 1_000));
        }
        Gain::Filters(_) => lines.push(line("module-gain-emission", (service.air_emission().0 / 10).into(), (after.air_emission().0 / 10).into())),
        Gain::Fleet(_) => {
            let fleet = |s: &sim_core::Service| u64::from(s.depot_buses() + s.depot_taxis() + s.depot_trams());
            lines.push(line("module-gain-fleet", fleet(&service), fleet(&after)));
        }
        Gain::Repair(_) => lines.push(line("module-gain-repair", service.repair_m_per_day(), after.repair_m_per_day())),
        Gain::Graves(_) => lines.push(line("module-gain-graves", service.graves(), after.graves())),
        Gain::Room(_) => lines.push(line("module-gain-landfill", service.landfill_capacity_kg() / 1_000, after.landfill_capacity_kg() / 1_000)),
        Gain::Output(_) => lines.push(line("module-gain-output", u64::from(service.power_peak_kw() / 1_000), u64::from(after.power_peak_kw() / 1_000))),
        Gain::Helicopters(_) => lines.push(line("module-gain-helicopters", service.helicopters().into(), after.helicopters().into())),
    }
    let upkeep = sim_core::Service::total_upkeep_cents;
    lines.push(texts.format(
        "module-cost",
        &[
            ("cost", Arg::from(text::money(texts, module.cost_cents(service.kind)))),
            ("upkeep", Arg::from(text::money(texts, upkeep(&after) - upkeep(&service)))),
        ],
    ));
    Some(lines.join("\n"))
}

/// Test de la fiche des modules (`CITYMAYOR_MODULETEST=1`, sur la carte
/// `CITYMAYOR_SERVICES=civic`) : un hôpital inspecté, une aile achetée,
/// le survol d'un bouton simulé, deux captures, puis on quitte.
#[derive(Resource, Debug, Default)]
struct ModuleTest {
    active: bool,
    elapsed: f32,
    step: usize,
    hover: Option<Action>,
}

fn module_test(
    mut commands: Commands,
    time: Res<Time>,
    mut test: ResMut<ModuleTest>,
    mut tools: ResMut<Tools>,
    mut sim: ResMut<Sim>,
    mut orbit: Query<&mut crate::viewer::OrbitCamera>,
    mut exit: MessageWriter<AppExit>,
) {
    use sim_core::ServiceModule as M;
    if !test.active {
        return;
    }
    test.elapsed += time.delta_secs();
    let Some(hospital) = sim.world.services().iter().find(|s| s.kind == ServiceKind::Hospital).copied() else { return };
    let shot = |commands: &mut Commands, name: &str| {
        commands
            .spawn(bevy::render::view::screenshot::Screenshot::primary_window())
            .observe(bevy::render::view::screenshot::save_to_disk(format!("citymayor-modules-{name}.png")));
    };
    // (instant, survol) ; une capture à la fin de chaque étape.
    let steps: [(f32, Option<Action>); 4] =
        [(3.0, None), (6.0, Some(Action::Module(M::AmbulanceGarage, true))), (9.0, Some(Action::Module(M::WardWing, false))), (12.0, None)];
    let Some((at, hover)) = steps.get(test.step).copied() else {
        exit.write(AppExit::Success);
        return;
    };
    if test.step == 0 && test.elapsed > 1.0 && tools.selected.is_none() {
        tools.selected = Some(Selected::Service(hospital.id));
        sim.world.queue(Command::BuildModule { service: hospital.id, module: M::WardWing });
        let [x, z] = [hospital.plot.center.x.to_f32(), hospital.plot.center.y.to_f32()];
        for mut camera in &mut orbit {
            camera.look_at(Vec3::new(x, 0.0, z), 0.6, 0.7, 140.0);
        }
    }
    test.hover = hover;
    if test.elapsed > at {
        let name = ["fiche", "ajout", "demolition", "fin"][test.step];
        shot(&mut commands, name);
        test.step += 1;
    }
}

/// Déblocages d'un palier, ou « plus de permis » s'il n'y a rien d'autre.
fn unlocks_or_none(texts: &Texts, milestone: u8, rules: u32) -> String {
    let list = text::unlocks(texts, milestone, rules);
    if list.is_empty() { texts.text("progression-permits-only") } else { list }
}

// ------------------------------------------------------------ test scripté

/// Scénario de vérification des outils (`CITYMAYOR_TOOLTEST=1`) : la souris
/// est simulée (point au sol imposé, converti en pixels par la caméra), le
/// fantôme et les constructions sont capturés, puis on quitte. Vérifie aussi
/// la sélection au sol : pixel → sol doit retrouver le point visé.
#[derive(Resource, Debug, Default)]
pub struct ToolTest {
    pub active: bool,
    step: usize,
    elapsed: f32,
    shot: bool,
    gestured: bool,
    worst_pick_m: f32,
}

impl ToolTest {
    #[must_use]
    pub fn from_env() -> Self {
        Self { active: std::env::var_os("CITYMAYOR_TOOLTEST").is_some(), ..default() }
    }
}

/// Centre de la zone de test (m), au milieu du pâté de `scene::small_block`.
const TEST_X: f32 = 256.0;
const TEST_Z: f32 = 300.0;

/// Étapes : (nom de capture, outil, gestes `(appui?, relâché?, point)`).
/// Un geste scripté : bouton enfoncé ?, relâché ?, point au sol (m).
type Gesture = (bool, bool, [f32; 2]);

/// Panneaux ouverts à une étape du scénario.
#[derive(Clone, Copy, Debug, Default)]
struct TestPanels {
    budget: bool,
    overlay: Option<Overlay>,
    inspect: Option<[f32; 2]>,
}

fn tool_test_panels(step: usize) -> TestPanels {
    if interchange_test() || streets_test() || roundabouts_test() {
        return TestPanels::default();
    }
    match step {
        8 => TestPanels { budget: true, ..default() },
        9 => TestPanels { overlay: Some(Overlay::LandValue), ..default() },
        10 => TestPanels { overlay: Some(Overlay::Zone), inspect: Some([TEST_X + 4.0, 180.0]), ..default() },
        11 => TestPanels { overlay: Some(Overlay::Traffic), ..default() },
        _ => TestPanels::default(),
    }
}

/// Test des échangeurs (`CITYMAYOR_TOOLTEST=echangeurs`) ?
#[must_use]
pub fn interchange_test() -> bool {
    std::env::var_os("CITYMAYOR_TOOLTEST").is_some_and(|v| v == "echangeurs")
}

use crate::scene::INTERCHANGE_TEST_X;

/// Test des types de rues (`CITYMAYOR_TOOLTEST=rues`) ?
#[must_use]
pub fn streets_test() -> bool {
    std::env::var_os("CITYMAYOR_TOOLTEST").is_some_and(|v| v == "rues")
}

/// Test des ronds-points (`CITYMAYOR_TOOLTEST=ronds-points`) ?
#[must_use]
pub fn roundabouts_test() -> bool {
    std::env::var_os("CITYMAYOR_TOOLTEST").is_some_and(|v| v == "ronds-points")
}

/// Ronds-points posés à l'outil sur les carrefours de la carte (clic à
/// quelques mètres : le centre s'y accroche), un par îlot ; un à la taille
/// libre ; un refus ; puis chacun de près et l'ensemble.
fn roundabouts_test_steps() -> Vec<(&'static str, Tool, Vec<Gesture>)> {
    use sim_core::RoundaboutIsland as I;
    let c = crate::scene::ROUNDABOUTS_TEST;
    let off = |k: usize| [c[k][0] + 5.0, c[k][1] - 6.0];
    let tool = |radius: Option<i32>, lanes, island| Tool::Roundabout { radius_m: radius, lanes, island };
    let edge = [c[3][0], c[3][1] + 26.0];
    vec![
        ("o01-fantome", tool(Some(20), 1, I::Lawn), vec![(false, false, off(0))]),
        ("o02-pelouse", tool(Some(20), 1, I::Lawn), vec![(true, true, off(0))]),
        ("o03-fleurs", tool(Some(14), 1, I::Flowers), vec![(true, true, off(1))]),
        ("o04-arbres-biais", tool(Some(28), 2, I::Trees), vec![(true, true, off(2))]),
        ("o05-libre-fantome", tool(None, 2, I::Fountain), vec![(true, true, off(3)), (false, false, edge)]),
        ("o06-fontaine", tool(None, 2, I::Fountain), vec![(true, true, edge)]),
        ("o07-monument-3-voies", tool(Some(20), 3, I::Monument), vec![(true, true, off(4))]),
        ("o08-franchissable", tool(Some(10), 1, I::Mountable), vec![(true, true, off(5))]),
        ("o09-refus", tool(Some(28), 2, I::Lawn), vec![(false, false, [c[5][0] + 30.0, c[5][1] + 4.0])]),
        ("o10-pelouse", Tool::Select, vec![]),
        ("o11-fleurs", Tool::Select, vec![]),
        ("o12-arbres-biais", Tool::Select, vec![]),
        ("o13-fontaine", Tool::Select, vec![]),
        ("o14-monument-3-voies", Tool::Select, vec![]),
        ("o15-franchissable", Tool::Select, vec![]),
        ("o16-ensemble", Tool::Select, vec![]),
    ]
}

/// Une vue rapprochée de chaque type de rue, puis l'ensemble.
fn streets_test_steps() -> Vec<(&'static str, Tool, Vec<Gesture>)> {
    let mut steps: Vec<(&'static str, Tool, Vec<Gesture>)> = RoadSpec::CATALOGUE
        .iter()
        .enumerate()
        .map(|(i, (key, _))| (&*Box::leak(format!("r{:02}-{key}", i + 1).into_boxed_str()), Tool::Select, vec![]))
        .collect();
    // Carrefours réglés (R5a) : stop partout, puis sans passages piétons.
    let at = |row: usize| [450.0, crate::scene::streets_test_row(row)];
    // Voies de tourne et gauche interdite (R5b) : avenue × avenue, avenue
    // 2+1 (poche dans la zone hachurée), rue à stationnement (sous feux).
    use city_ui::tools::JunctionEdit;
    steps.push(("r92-gauche-interdite", Tool::Junction { edit: JunctionEdit::NoLeft }, vec![(true, true, at(4))]));
    steps.push(("r93-voies-de-tourne", Tool::Junction { edit: JunctionEdit::TurnLanes }, vec![(true, true, at(9))]));
    steps.push(("r94-poche-2-1", Tool::Junction { edit: JunctionEdit::TurnLanes }, vec![(true, true, at(10))]));
    steps.push(("r95-stop-partout", Tool::Junction { edit: JunctionEdit::Mode(sim_core::JunctionMode::AllStop) }, vec![(true, true, at(2))]));
    steps.push(("r96-sans-passages", Tool::Junction { edit: city_ui::tools::JunctionEdit::Crossings }, vec![(true, true, at(3))]));
    // Raquettes au bout des rues (R4c) : une de près, puis la rangée.
    steps.push(("r97-raquette", Tool::Select, vec![]));
    steps.push(("r98-raquettes", Tool::Select, vec![]));
    steps.push(("r99-carrefours", Tool::Select, vec![]));
    steps
}

/// Les trois échangeurs : fantôme, posé ; puis l'annulation du dernier.
fn interchange_test_steps() -> Vec<(&'static str, Tool, Vec<Gesture>)> {
    let z = crate::scene::INTERCHANGE_TEST_AXIS_M;
    let [a, b, c] = INTERCHANGE_TEST_X;
    let tool = |kind| Tool::Interchange { kind };
    vec![
        ("e1-trefle-fantome", tool(InterchangeKind::Cloverleaf), vec![(false, false, [a, z + 6.0])]),
        ("e2-trefle", tool(InterchangeKind::Cloverleaf), vec![(true, true, [a, z + 6.0])]),
        ("e3-losange-fantome", tool(InterchangeKind::Diamond), vec![(false, false, [b, z - 6.0])]),
        ("e4-losange", tool(InterchangeKind::Diamond), vec![(true, true, [b, z - 6.0])]),
        ("e5-demi-trefle-fantome", tool(InterchangeKind::Parclo), vec![(false, false, [c, z + 6.0])]),
        ("e6-demi-trefle", tool(InterchangeKind::Parclo), vec![(true, true, [c, z + 6.0])]),
        ("e7-refus-trop-pres", tool(InterchangeKind::Diamond), vec![(false, false, [c - 150.0, z + 6.0])]),
        ("e8-demi-trefle-annule", Tool::Select, vec![]),
        ("e9-vue-ensemble", Tool::Select, vec![]),
        ("e10-voie-ouest", Tool::Select, vec![]),
        ("e11-voie-est", Tool::Select, vec![]),
        ("e12-musoir-ouest", Tool::Select, vec![]),
        ("e13-musoir-est", Tool::Select, vec![]),
    ]
}

fn tool_test_steps() -> Vec<(&'static str, Tool, Vec<Gesture>)> {
    if interchange_test() {
        return interchange_test_steps();
    }
    if streets_test() {
        return streets_test_steps();
    }
    if roundabouts_test() {
        return roundabouts_test_steps();
    }
    let road = Tool::Road { spec: RoadSpec::TWO_WAY, mode: RoadMode::Straight };
    let curve = Tool::Road { spec: RoadSpec::BOULEVARD, mode: RoadMode::Curved };
    let brush = |kind| Tool::Terrain { kind, radius_m: BRUSH_RADII_M[1], strength: 2 };
    let zoning = |brush_m| Tool::Zone { zone: ZoneType::Residential, brush_m };
    let gravel = Tool::Paint { surface: Some(Surface::Gravel), radius_m: BRUSH_RADII_M[0] };
    let p = |dx: f32, dz: f32| [TEST_X + dx, TEST_Z + dz];
    vec![
        ("1-route-fantome", road, vec![(true, true, p(-100.0, 0.0)), (false, false, p(100.0, 0.0))]),
        ("2-route-posee", road, vec![(true, true, p(100.0, 0.0))]),
        ("3-courbe-fantome", curve, vec![(true, true, p(-100.0, 70.0)), (true, true, p(0.0, 150.0)), (false, false, p(110.0, 70.0))]),
        (
            "4-zonage-fantome",
            zoning(None),
            vec![
                (true, true, p(-90.0, 14.0)),
                (true, true, p(80.0, 10.0)),
                (true, true, p(100.0, 46.0)),
                (true, true, p(20.0, 70.0)),
                (false, false, p(-70.0, 40.0)),
            ],
        ),
        ("4b-zonage", zoning(None), vec![(true, true, p(-70.0, 40.0)), (true, true, p(-90.0, 14.0)), (false, false, p(0.0, 170.0))]),
        ("4c-zonage-pinceau", zoning(Some(12)), vec![(true, false, p(-60.0, 90.0)), (false, false, p(0.0, 110.0)), (false, false, p(60.0, 80.0))]),
        (
            "5-rond-point-fantome",
            Tool::Roundabout { radius_m: Some(ROUNDABOUT_RADII_M[1]), lanes: 2, island: sim_core::RoundaboutIsland::Fountain },
            vec![(false, false, p(0.0, -70.0))],
        ),
        ("6-demolition-fantome", Tool::Bulldoze, vec![(false, false, p(0.0, 1.0))]),
        ("7-budget", Tool::Select, vec![]),
        ("8-vue-valeur-fonciere", Tool::Select, vec![]),
        ("9-infos-batiment", Tool::Select, vec![]),
        ("10-vue-trafic", Tool::Select, vec![]),
        // Terrassement : fantôme puis résultat, rue habitée comprise.
        (
            "11-terrain-monter-fantome",
            brush(BrushKind::Raise),
            vec![(true, false, p(-60.0, 60.0)), (false, false, p(-60.0, 60.0)), (false, false, p(60.0, 60.0))],
        ),
        ("12-terrain-monte", brush(BrushKind::Raise), vec![(false, true, p(60.0, 60.0))]),
        ("13-terrain-verrous", brush(BrushKind::Raise), vec![(true, false, p(0.0, -100.0)), (false, false, p(0.0, -100.0))]),
        ("14-terrain-baisse", brush(BrushKind::Lower), vec![(true, false, p(120.0, 110.0)), (false, false, p(120.0, 110.0)), (false, true, p(120.0, 110.0))]),
        ("15-terrain-pente-fantome", brush(BrushKind::Slope), vec![(true, false, p(-60.0, 140.0)), (false, false, p(-60.0, 66.0))]),
        ("16-terrain-pente", brush(BrushKind::Slope), vec![(false, true, p(-60.0, 66.0))]),
        ("17-terrain-lisse", brush(BrushKind::Smooth), vec![(true, false, p(0.0, 60.0)), (false, false, p(0.0, 60.0)), (false, true, p(30.0, 60.0))]),
        ("18-terrain-niveau", brush(BrushKind::Level), vec![(true, false, p(-120.0, 60.0)), (false, false, p(-120.0, 60.0)), (false, true, p(-70.0, 60.0))]),
        (
            "18b-terrain-route",
            brush(BrushKind::Raise),
            vec![(true, false, p(0.0, 0.0)), (false, false, p(0.0, 0.0)), (false, true, p(30.0, 0.0)), (false, false, p(0.0, 170.0))],
        ),
        ("19-terrain-annule", brush(BrushKind::Raise), vec![(false, false, p(0.0, 150.0))]),
        ("20-peinture-fantome", gravel, vec![(true, false, p(-60.0, 90.0)), (false, false, p(-60.0, 90.0)), (false, false, p(60.0, 90.0))]),
        ("21-peinture", gravel, vec![(false, true, p(60.0, 90.0)), (false, false, p(0.0, 180.0))]),
        ("22-service-fantome", Tool::Service(ServiceKind::SmallPark), vec![(false, false, p(-40.0, -22.0))]),
        ("23-service-pose", Tool::Service(ServiceKind::SmallPark), vec![(false, true, p(-40.0, -22.0)), (false, false, p(-60.0, -22.0))]),
        ("24-service-demolition", Tool::Bulldoze, vec![(false, false, p(-40.0, -22.0))]),
        // Accroches : depuis le bout de la rue posée, angle droit et
        // longueur ronde, avec le sous-menu des routes ouvert.
        ("25-route-accroches", road, vec![(true, true, p(100.0, 0.0)), (false, false, p(103.0, -67.0))]),
        // Modes : quadrillage (coin, côté, profondeur), parallèle à la rue
        // posée, continu depuis son bout.
        (
            "26-quadrillage-fantome",
            Tool::Road { spec: RoadSpec::TWO_WAY, mode: RoadMode::Grid },
            vec![(true, true, p(-150.0, -60.0)), (true, true, p(-6.0, -60.0)), (false, false, p(-80.0, -160.0))],
        ),
        ("27-parallele-fantome", Tool::Road { spec: RoadSpec::TWO_WAY, mode: RoadMode::Parallel }, vec![(false, false, p(0.0, -30.0))]),
        (
            "28-continu-fantome",
            Tool::Road { spec: RoadSpec::TWO_WAY, mode: RoadMode::Continuous },
            vec![(true, true, p(100.0, 0.0)), (false, false, p(170.0, -60.0))],
        ),
        // Remplacement : la rue passe à sens unique, puis Ctrl+Z la rend
        // (une avenue mordrait sur le parc d'en face : refusée).
        ("29-remplacement-fantome", Tool::Road { spec: RoadSpec::ONE_WAY, mode: RoadMode::Replace }, vec![(false, false, p(-40.0, 2.0))]),
        (
            "30-remplacement-pose",
            Tool::Road { spec: RoadSpec::ONE_WAY, mode: RoadMode::Replace },
            vec![(true, true, p(-40.0, 2.0)), (false, false, p(0.0, 170.0))],
        ),
        ("31-remplacement-annule", Tool::Road { spec: RoadSpec::ONE_WAY, mode: RoadMode::Replace }, vec![(false, false, p(0.0, 170.0))]),
        // Hauteur : une rue au sol, une rampe jusqu'à 5 m, un viaduc qui
        // passe au-dessus de la rue de test sans carrefour, puis la
        // descente.
        ("32-hauteur-rampe", road, vec![(true, true, p(-60.0, -220.0)), (true, true, p(-60.0, -124.0)), (false, false, p(-60.0, -30.0))]),
        ("33-hauteur-viaduc-fantome", road, vec![(true, true, p(-60.0, -30.0)), (false, false, p(-60.0, 34.0))]),
        ("34-hauteur-viaduc", road, vec![(true, true, p(-60.0, 34.0)), (false, false, p(-60.0, 130.0))]),
        ("35-hauteur-descente", road, vec![(true, true, p(-60.0, 130.0)), (false, false, p(-60.0, 130.0))]),
        ("35b-viaduc-piles", Tool::Select, vec![]),
        // Ouvrages (R2b) : une rue au sol, une rampe qui descend à −7,5 m
        // entre deux murs de soutènement, un tunnel, puis la sortie.
        ("36-tunnel-entree", road, vec![(true, true, p(-210.0, 190.0)), (true, true, p(-162.0, 190.0)), (false, false, p(-18.0, 190.0))]),
        ("37-tunnel-rampe", road, vec![(true, true, p(-18.0, 190.0)), (false, false, p(78.0, 190.0))]),
        ("38-tunnel", road, vec![(true, true, p(78.0, 190.0)), (false, false, p(222.0, 190.0))]),
        ("39-tunnel-sortie", road, vec![(true, true, p(222.0, 190.0)), (false, false, p(222.0, 190.0))]),
    ]
}

#[allow(clippy::too_many_arguments)]
fn tool_test(
    mut commands: Commands,
    time: Res<Time>,
    mut test: ResMut<ToolTest>,
    mut tools: ResMut<Tools>,
    mut sim: ResMut<Sim>,
    cameras: Query<(&Camera, &GlobalTransform), With<Camera3d>>,
    mut orbit: Query<&mut crate::viewer::OrbitCamera>,
    mut exit: MessageWriter<AppExit>,
) {
    if !test.active {
        return;
    }
    let steps = tool_test_steps();
    let Some((name, tool, gestures)) = steps.get(test.step).cloned() else {
        println!("outils : sélection au sol, écart max {:.2} m", test.worst_pick_m);
        exit.write(AppExit::Success);
        return;
    };
    if test.elapsed == 0.0 {
        for mut camera in &mut orbit {
            if roundabouts_test() {
                // Ronds-points : celui qu'on pose, de trois quarts ; puis
                // chacun de près ; puis l'ensemble.
                let c = crate::scene::ROUNDABOUTS_TEST;
                let n = name.get(1..3).and_then(|n| n.parse::<usize>().ok()).unwrap_or(1);
                let k = match n {
                    1 | 2 => 0,
                    3 => 1,
                    4 => 2,
                    5 | 6 => 3,
                    7 => 4,
                    8 | 9 => 5,
                    10..=15 => n - 10,
                    _ => 6,
                };
                if let Some([x, z]) = c.get(k) {
                    let near = n >= 10;
                    camera.look_at(Vec3::new(*x, 0.0, *z), 0.55, if near { 0.62 } else { 0.85 }, if near { 62.0 } else { 120.0 });
                } else {
                    camera.look_at(Vec3::new(620.0, 0.0, 480.0), 0.35, 0.95, 720.0);
                }
            } else if streets_test() {
                // Types de rues : chacune de trois quarts, de près ; puis les
                // carrefours avec l'avenue.
                let i = name.get(1..3).and_then(|n| n.parse::<usize>().ok()).unwrap_or(1);
                if i == 99 {
                    camera.look_at(Vec3::new(450.0, 0.0, crate::scene::streets_test_row(4)), 0.6, 0.8, 120.0);
                } else if (92..=96).contains(&i) {
                    let row = [4, 9, 10, 2, 3][i - 92];
                    if i == 92 {
                        // Gauche interdite : de près, face au panneau du bras ouest.
                        camera.look_at(Vec3::new(432.0, 2.0, crate::scene::streets_test_row(row)), 0.5 + 1.5 * std::f32::consts::PI, 0.2, 13.0);
                    } else {
                        camera.look_at(Vec3::new(450.0, 0.0, crate::scene::streets_test_row(row)), 0.5, 0.7, 50.0);
                    }
                } else if i == 97 {
                    camera.look_at(Vec3::new(crate::scene::STREETS_TEST_END_X, 0.0, crate::scene::streets_test_row(2)), 2.3, 0.75, 45.0);
                } else if i == 98 {
                    camera.look_at(Vec3::new(crate::scene::STREETS_TEST_END_X - 20.0, 0.0, crate::scene::streets_test_row(5)), 2.0, 0.9, 190.0);
                } else {
                    camera.look_at(Vec3::new(crate::scene::STREETS_TEST_X, 0.0, crate::scene::streets_test_row(i - 1)), 0.45, 0.62, 38.0);
                }
            } else if let Some(i) = name.strip_prefix('e').and_then(|n| n.split('-').next()).and_then(|n| n.parse::<usize>().ok()) {
                // Échangeurs : chacun de trois quarts, puis l'ensemble ;
                // de près, les voies d'accélération du losange.
                let z = crate::scene::INTERCHANGE_TEST_AXIS_M;
                if i >= 12 {
                    // Musoirs du losange, à 180 m du centre : lignes de près.
                    let x = INTERCHANGE_TEST_X[1] + if i == 12 { -180.0 } else { 180.0 };
                    camera.look_at(Vec3::new(x, 0.0, z), 0.0, 1.45, 75.0);
                } else if i >= 10 {
                    let x = INTERCHANGE_TEST_X[1] + if i == 10 { -180.0 } else { 180.0 };
                    camera.look_at(Vec3::new(x, 0.0, z), 0.0, 1.35, 240.0);
                } else if i == 9 {
                    camera.look_at(Vec3::new(800.0, 0.0, z), 0.0, 1.2, 1150.0);
                } else {
                    let x = INTERCHANGE_TEST_X[((i - 1) / 2).min(2)];
                    camera.look_at(Vec3::new(x, 0.0, z), 0.5, 0.9, 420.0);
                }
            } else if name == "25-route-accroches" || name == "28-continu-fantome" {
                // De près : l'arc de l'angle et les tirets se lisent.
                camera.look_at(Vec3::new(TEST_X + 100.0, 0.0, TEST_Z + 15.0), 0.35, 0.95, 130.0);
            } else if name.contains("hauteur") {
                // De côté : la hauteur du viaduc se lit.
                camera.look_at(Vec3::new(TEST_X - 60.0, 0.0, TEST_Z), 1.9, 0.3, 110.0);
            } else if name == "35b-viaduc-piles" {
                // Sous le viaduc : piles hors de la rue, culées aux bouts.
                camera.look_at(Vec3::new(TEST_X - 60.0, 0.0, TEST_Z), 5.0, 0.6, 100.0);
            } else if name.contains("tunnel") {
                // De trois quarts : les murs de la rampe et le portail.
                let x = if name.starts_with("39") { 110.0 } else { -50.0 };
                camera.look_at(Vec3::new(TEST_X + x, 0.0, TEST_Z + 190.0), 0.9, 0.45, 80.0);
            } else if name.contains("remplacement") {
                // Presque d'aplomb : la rue se voit entre ses maisons.
                camera.look_at(Vec3::new(TEST_X - 40.0, 0.0, TEST_Z + 10.0), 0.35, 1.3, 120.0);
            } else {
                camera.look_at(Vec3::new(TEST_X, 0.0, TEST_Z + 30.0), 0.35, 0.85, 300.0);
            }
        }
        if tools.controller.tool != tool {
            tools.controller.set_tool(tool);
        }
        tools.controller.elevation_m = match name.split('-').next() {
            Some("33" | "34") => 5.0,
            Some("37" | "38") => -7.5,
            _ => 0.0,
        };
        // Terrain et peinture : sous-menu ouvert ; étape 19 : annuler.
        tools.open = match tool {
            Tool::Terrain { .. } => Some(Category::Terrain),
            Tool::Paint { .. } => Some(Category::Paint),
            Tool::Zone { .. } => Some(Category::Zoning),
            Tool::Interchange { .. } => Some(Category::Roads),
            Tool::Roundabout { .. } => Some(Category::Roundabout),
            Tool::Road { .. } if name.split('-').next().and_then(|n| n.parse::<u32>().ok()).is_some_and(|n| n >= 25) => Some(Category::Roads),
            Tool::Service(kind) => {
                tools.service_group = kind.group();
                Some(Category::Services)
            }
            _ => None,
        };
        if name == "19-terrain-annule" {
            for _ in 0..8 {
                sim.world.queue(Command::Undo);
            }
        }
        if name == "e8-demi-trefle-annule" {
            sim.world.queue(Command::Undo);
        }
        if name == "31-remplacement-annule" {
            sim.world.queue(Command::Undo);
        }
        let panels = tool_test_panels(test.step);
        tools.budget_open = panels.budget;
        tools.overlay = panels.overlay;
        tools.selected = panels.inspect.and_then(|g| pick(&sim.world, g));
        if tool == Tool::Select {
            tools.ghost = None;
        }
    }
    test.elapsed += time.delta_secs();
    // Gestes une fois la caméra posée.
    if test.elapsed > 0.6 && !test.gestured {
        test.gestured = true;
        let mut last = None;
        for (press, release, at) in &gestures {
            // Sélection au sol : le point visé, vu à l'écran, doit se retrouver.
            if let Some((camera, transform)) = cameras.iter().next() {
                let ground = Vec3::new(at[0], ground_altitude_m(&sim.world, at[0], at[1]), at[1]);
                if let Ok(pixel) = camera.world_to_viewport(transform, ground) {
                    if let Some(found) = camera.viewport_to_world(transform, pixel).ok().and_then(|ray| ground_under_cursor(&sim.world, ray)) {
                        let error = ((found[0] - at[0]).powi(2) + (found[1] - at[1]).powi(2)).sqrt();
                        test.worst_pick_m = test.worst_pick_m.max(error);
                    }
                }
            }
            if *press {
                tools.controller.press(Some(*at));
            } else if !*release {
                tools.controller.drag(Some(*at), 0.8);
            }
            if *release {
                let commands_out = tools.controller.release(&sim.world, Some(*at));
                for command in commands_out {
                    sim.world.queue(command);
                }
            }
            last = Some(*at);
        }
        tools.cursor = last;
        tools.ghost = Some(tools.controller.ghost(&sim.world, last));
        // Échangeur posé : on le voit sans son fantôme.
        if name.starts_with('e') && !name.contains("fantome") && !name.contains("refus") {
            tools.ghost = None;
        }
    }
    if test.elapsed > 2.4 && !test.shot {
        test.shot = true;
        commands
            .spawn(bevy::render::view::screenshot::Screenshot::primary_window())
            .observe(bevy::render::view::screenshot::save_to_disk(format!("citymayor-outils-{name}.png")));
    }
    if test.elapsed > 3.2 {
        test.step += 1;
        test.elapsed = 0.0;
        test.shot = false;
        test.gestured = false;
    }
}

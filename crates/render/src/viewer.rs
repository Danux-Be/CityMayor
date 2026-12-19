//! Viewer Bevy : la ville dans son paysage.
//!
//! # Contrat de cette couche
//! - **Aucune règle de jeu ici.** Le viewer lit `scene::*` et `nature::*`
//!   (dérivés de `World`) et pousse des ticks. Une règle de ville change dans
//!   `sim-core`, jamais ici.
//! - **Géométrie statique reconstruite à la demande**, pas par frame. Le sol,
//!   l'eau, le ciel et les forêts du décor sont construits une fois ; la ville
//!   (bâtiments, routes, arbres de la zone jouable) quand elle change.
//! - **Rendu à fréquence libre, simulation à 20 Hz** (`FixedStepClock`).
//!
//! # Une carte « infinie »
//! Le paysage (relief généré, forêts, fleuve, montagnes) s'étend à
//! `nature::DECOR_EXTENT_M` autour de la zone jouable. La caméra est bornée
//! (`nature::CameraBounds`) et le brouillard, couleur d'horizon, efface le
//! décor avant sa fin : on ne voit jamais le bord du monde, mais on ne peut
//! pas non plus quitter sa ville.
//!
//! # Commandes
//! - souris : clic droit + glisser = tourner/incliner, clic milieu (ou
//!   gauche) + glisser = déplacer, molette = zoom ;
//! - clavier : WASD/flèches = déplacer, Q/E = tourner, R/F = incliner,
//!   Z/X = zoom, F12 = capture.
//! - `CITYMAYOR_TOUR=1` : enchaîne des captures depuis plusieurs points de vue
//!   puis quitte (vérification visuelle sans interaction).

use bevy::asset::{RenderAssetUsages, embedded_asset};
use bevy::camera::visibility::VisibilityRange;
use bevy::image::{CompressedImageFormats, ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor, ImageType};
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
use bevy::light::CascadeShadowConfigBuilder;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, Extent3d, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages, TextureViewDescriptor, TextureViewDimension,
};
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use bevy::shader::ShaderRef;

use sim_core::{FixedStepClock, World, ZoneType};

use std::collections::HashMap;

use crate::{hud, nature, pedestrians, roads, scene, screens, urban, vehicles};

/// Ticks simulés avant d'ouvrir la fenêtre : la ville est déjà peuplée.
const PRESIMULATION_TICKS: u64 = crate::session::NEW_GAME_TICKS;

type TerrainMaterial = ExtendedMaterial<StandardMaterial, TerrainExtension>;
type WaterMaterial = ExtendedMaterial<StandardMaterial, WaterExtension>;
type UrbanMaterial = ExtendedMaterial<StandardMaterial, UrbanExtension>;
type VehicleMaterial = ExtendedMaterial<StandardMaterial, VehicleExtension>;
type PersonMaterial = ExtendedMaterial<StandardMaterial, PersonExtension>;
type TreeMaterial = ExtendedMaterial<StandardMaterial, TreeExtension>;

/// Feuillage : matériau standard (atlas détouré par l'alpha). Dans la
/// pré-passe de profondeur, avec son propre shader : celui de Bevy (sans
/// sortie de couleur) ne trame pas les transitions entre niveaux de détail
/// (`VisibilityRange`) ; un arbre effacé y écrivait sa profondeur et le
/// ciel apparaissait au travers. Hors pré-passe, c'était l'inverse : sans
/// profondeur, voitures et bords de route passaient devant le feuillage.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Default)]
struct TreeExtension {
    /// Neige à 0 m et 300 m, automne, hiver.
    #[uniform(100)]
    season: Vec4,
}

impl MaterialExtension for TreeExtension {
    fn fragment_shader() -> ShaderRef {
        "embedded://city_render/shaders/tree.wesl".into()
    }

    fn prepass_fragment_shader() -> ShaderRef {
        "embedded://city_render/shaders/tree_prepass.wesl".into()
    }
}

/// Extension du matériau standard : six couches de sol dans un tableau de
/// textures, mélangées par `shaders/terrain.wesl`.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
struct TerrainExtension {
    #[texture(100, dimension = "2d_array")]
    #[sampler(101)]
    layers: Handle<Image>,
    #[uniform(102)]
    scales_a: Vec4,
    #[uniform(102)]
    scales_b: Vec4,
    #[uniform(102)]
    scales_c: Vec4,
    /// Neige à 0 m et 300 m, automne, hiver.
    #[uniform(102)]
    season: Vec4,
    /// Teinte de l'herbe du biome.
    #[uniform(102)]
    biome: Vec4,
    /// Normale (R, G) et hauteur (B) de chaque couche.
    #[texture(103, dimension = "2d_array")]
    #[sampler(104)]
    relief: Handle<Image>,
}

impl MaterialExtension for TerrainExtension {
    fn fragment_shader() -> ShaderRef {
        "embedded://city_render/shaders/terrain.wesl".into()
    }
}

/// Extension du matériau standard : vagues animées (`shaders/water.wesl`).
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
struct WaterExtension {
    #[uniform(100)]
    waves: Vec4,
    /// Ciel à l'horizon (rgb) ; w : nuit.
    #[uniform(100)]
    horizon: Vec4,
    /// Ciel au zénith (rgb) ; w : intensité du reflet du soleil.
    #[uniform(100)]
    zenith: Vec4,
    /// Direction vers le soleil ; w : échelle du reflet.
    #[uniform(100)]
    sun: Vec4,
}

/// Intensité des lumières de la ville la nuit (l'émission est multipliée
/// par l'exposition de la caméra, ~1/1000 en plein jour).
const NIGHT_LIGHT_SCALE: f32 = 600.0;
/// Échelle du reflet du ciel dans l'eau (le ciel est sans éclairage).
const SKY_REFLECTION_SCALE: f32 = 1.0;

impl MaterialExtension for WaterExtension {
    fn fragment_shader() -> ShaderRef {
        "embedded://city_render/shaders/water.wesl".into()
    }
}

/// Extension du matériau standard : façades, toits et voirie dans un tableau
/// de textures (`urban::LAYER_NAMES`), couche choisie par sommet
/// (`shaders/urban.wesl`).
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
struct UrbanExtension {
    #[texture(100, dimension = "2d_array")]
    #[sampler(101)]
    layers: Handle<Image>,
    /// x : nuit (0..1), y : temps (s), z : intensité des lumières.
    #[uniform(102)]
    lighting: Vec4,
    /// Neige à 0 m et 300 m.
    #[uniform(102)]
    season: Vec4,
    /// Relief (normale) et rugosité de chaque couche.
    #[texture(103, dimension = "2d_array")]
    #[sampler(104)]
    detail: Handle<Image>,
}

impl MaterialExtension for UrbanExtension {
    fn fragment_shader() -> ShaderRef {
        "embedded://city_render/shaders/urban.wesl".into()
    }
}

/// Véhicules : peinture teintée par instance, roues animées
/// (`shaders/vehicle.wesl`), dans toutes les passes.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
struct VehicleExtension {
    #[texture(100, dimension = "2d_array")]
    #[sampler(101)]
    layers: Handle<Image>,
    /// x : nuit (0..1), y : intensité des lumières.
    #[uniform(102)]
    lighting: Vec4,
    /// Ciel à l'horizon et au zénith (reflets).
    #[uniform(102)]
    horizon: Vec4,
    #[uniform(102)]
    zenith: Vec4,
    /// Peinture, rugosité, vitres et optiques.
    #[texture(103, dimension = "2d_array")]
    #[sampler(104)]
    masks: Handle<Image>,
}

impl MaterialExtension for VehicleExtension {
    fn vertex_shader() -> ShaderRef {
        "embedded://city_render/shaders/vehicle.wesl".into()
    }

    fn fragment_shader() -> ShaderRef {
        "embedded://city_render/shaders/vehicle.wesl".into()
    }

    fn prepass_vertex_shader() -> ShaderRef {
        "embedded://city_render/shaders/vehicle.wesl".into()
    }
}

/// Habitants : squelette posé par le vertex shader (`shaders/person.wesl`),
/// y compris dans les ombres.
#[derive(Asset, AsBindGroup, Reflect, Debug, Clone)]
struct PersonExtension {
    #[texture(100, dimension = "2d_array")]
    #[sampler(101)]
    layers: Handle<Image>,
    /// Luminance moyenne du haut et des cheveux de chaque modèle.
    #[uniform(102)]
    shade: [Vec4; 16],
    #[uniform(102)]
    tops: [Vec4; 16],
    #[uniform(102)]
    hairs: [Vec4; 8],
    /// Couleurs des manteaux (`pedestrians::COAT_TINTS`).
    #[uniform(102)]
    coats: [Vec4; 8],
    #[texture(103, dimension = "2d_array")]
    #[sampler(104)]
    masks: Handle<Image>,
    #[texture(105, filterable = false, visibility(vertex))]
    bones: Handle<Image>,
}

impl MaterialExtension for PersonExtension {
    fn vertex_shader() -> ShaderRef {
        "embedded://city_render/shaders/person.wesl".into()
    }

    fn fragment_shader() -> ShaderRef {
        "embedded://city_render/shaders/person.wesl".into()
    }

    fn prepass_vertex_shader() -> ShaderRef {
        "embedded://city_render/shaders/person.wesl".into()
    }

    fn prepass_fragment_shader() -> ShaderRef {
        "embedded://city_render/shaders/person.wesl".into()
    }
}

/// Lancée par le binaire `city-viewer`.
///
/// Déroulé : écran du studio → menu principal → chargement → partie
/// (`screens`). Les tours de captures (`CITYMAYOR_TOUR`), le test des
/// outils (`CITYMAYOR_TOOLTEST`) et `CITYMAYOR_NEWGAME` (nouvelle partie
/// sur carte vierge ; avec `CITYMAYOR_TOUR`, le tour s'y fait) vont droit au
/// chargement.
pub fn run() {
    let tool_test = std::env::var_os("CITYMAYOR_TOOLTEST").is_some();
    crate::progress::report(crate::progress::Stage::Start);
    let trailer = Trailer::from_env();
    let tour = std::env::var_os("CITYMAYOR_TOUR").is_some() || bench_mode() || trailer.is_some();
    let drive = Drive::from_env();
    let (start, request) = if drive.is_some() {
        // Vidéo de conduite : la carte des échangeurs, dès 7 h.
        (screens::AppState::Loading, Some(screens::LoadRequest::New { scenario: "interchanges-built".into(), ticks: 2_100 }))
    } else if tool_test {
        // `CITYMAYOR_TOOLTEST=echangeurs` : les échangeurs, sur leur carte.
        // (À midi : 300 pas par heure.)
        // `CITYMAYOR_TOOLTEST=rues` : une rue de chaque type.
        let (scenario, ticks) = if crate::hud::interchange_test() {
            ("interchanges", 3_600)
        } else if crate::hud::streets_test() {
            ("streets", 3_600)
        } else if crate::hud::roundabouts_test() {
            ("roundabouts", 3_600)
        } else {
            ("block", 1_500)
        };
        (screens::AppState::Loading, Some(screens::LoadRequest::New { scenario: scenario.into(), ticks }))
    } else if let Some(name) = std::env::var_os("CITYMAYOR_NEWGAME") {
        // Raccourci de développement : nouvelle partie sans passer par le menu
        // (`CITYMAYOR_NEWGAME=coast:12` : type et graine ; `blank` : relief
        // d'origine ; `CITYMAYOR_TICKS` : avance d'autant, pour voir une crue).
        let name = name.to_string_lossy().into_owned();
        let scenario = if name == "blank" || name.contains(':') { name } else { crate::session::map_scenario(sim_core::MapType::Valley, 3, false) };
        (
            screens::AppState::Loading,
            Some(screens::LoadRequest::New { scenario, ticks: std::env::var("CITYMAYOR_TICKS").ok().and_then(|t| t.parse().ok()).unwrap_or(2) }),
        )
    } else if std::env::var_os("CITYMAYOR_SERVICES").is_some() {
        // Tous les services le long de quelques rues (vérification visuelle).
        // `CITYMAYOR_SERVICES=civic` : les services procéduraux par quartier.
        let scenario = if std::env::var("CITYMAYOR_SERVICES").as_deref() == Ok("civic") { "civic" } else { "services" };
        (screens::AppState::Loading, Some(screens::LoadRequest::New { scenario: scenario.into(), ticks: 4 }))
    } else if std::env::var_os("CITYMAYOR_CORNERS").is_some() {
        // Quartier en damier : les bâtiments d'angle (vérification visuelle).
        (screens::AppState::Loading, Some(screens::LoadRequest::New { scenario: "corners".into(), ticks: 4_000 }))
    } else if let Some(map) = std::env::var_os("CITYMAYOR_MOTORWAY").filter(|_| tour) {
        // Visite des échangeurs d'une grande carte neuve
        // (`CITYMAYOR_MOTORWAY=valley:3:1024`).
        (screens::AppState::Loading, Some(screens::LoadRequest::New { scenario: map.to_string_lossy().into_owned(), ticks: 4 }))
    } else if tour {
        (
            screens::AppState::Loading,
            Some(screens::LoadRequest::New {
                scenario: "demo".into(),
                // `CITYMAYOR_TICKS` : une démo plus avancée (surélévations).
                ticks: std::env::var("CITYMAYOR_TICKS").ok().and_then(|t| t.parse().ok()).unwrap_or(PRESIMULATION_TICKS),
            }),
        )
    } else {
        (screens::AppState::Splash, None)
    };

    // Langue de l'interface : anglais pour l'instant (fichiers `locales/`).
    let texts = city_i18n::Localizer::english();
    let mut app = App::new();
    app.add_plugins(
        DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: texts.text("window-title"),
                resolution: if trailer.is_some() { (1920u32, 1080u32).into() } else { (1600u32, 900u32).into() },
                // `CITYMAYOR_NOVSYNC=1` : sans synchro verticale (mesures de
                // performance au-delà de 60 i/s).
                // `CITYMAYOR_WINDOW_AT=x,y` : coin de la fenêtre sur le bureau
                // (écran secondaire pour les essais ; respecté sous X11).
                position: std::env::var("CITYMAYOR_WINDOW_AT")
                    .ok()
                    .and_then(|v| {
                        v.split_once(',').and_then(|(x, y)| Some(bevy::window::WindowPosition::At(IVec2::new(x.trim().parse().ok()?, y.trim().parse().ok()?))))
                    })
                    .unwrap_or_default(),
                present_mode: if std::env::var_os("CITYMAYOR_NOVSYNC").is_some() {
                    bevy::window::PresentMode::AutoNoVsync
                } else {
                    bevy::window::PresentMode::AutoVsync
                },
                ..default()
            }),
            ..default()
        }),
    );
    embedded_asset!(app, "shaders/terrain.wesl");
    embedded_asset!(app, "shaders/tree.wesl");
    embedded_asset!(app, "shaders/tree_prepass.wesl");
    embedded_asset!(app, "shaders/water.wesl");
    embedded_asset!(app, "shaders/urban.wesl");
    embedded_asset!(app, "shaders/vehicle.wesl");
    embedded_asset!(app, "shaders/person.wesl");
    // Pas de son pendant les captures (visite, bande-annonce).
    if trailer.is_none() && std::env::var_os("CITYMAYOR_TOUR").is_none() {
        app.add_plugins(crate::audio::SoundPlugin);
    }
    if let Some(drive) = drive {
        app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(std::time::Duration::from_secs_f64(1.0 / TRAILER_FPS)));
        app.insert_resource(drive);
    }
    if let Some(trailer) = trailer {
        // Temps fixe : chaque image avance le jeu de 1/30 s.
        app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(std::time::Duration::from_secs_f64(1.0 / TRAILER_FPS)));
        app.insert_resource(trailer);
    }
    app.insert_resource(Texts(texts))
        .add_plugins((
            MaterialPlugin::<TerrainMaterial>::default(),
            MaterialPlugin::<WaterMaterial>::default(),
            MaterialPlugin::<UrbanMaterial>::default(),
            MaterialPlugin::<TreeMaterial>::default(),
            MaterialPlugin::<VehicleMaterial>::default(),
            MaterialPlugin::<PersonMaterial>::default(),
            screens::ScreensPlugin { start, request },
            hud::HudPlugin,
        ))
        .insert_resource(ClearColor(Color::BLACK))
        .insert_resource(Handles::default())
        .insert_resource(City::default())
        .insert_resource(Cars::default())
        .insert_resource(Crowd::default())
        .insert_resource(Railway::default())
        .insert_resource(Subway::default())
        .insert_resource(Fleet::default())
        .insert_resource(Aircraft::default())
        .insert_resource(Rotorcraft::default())
        .insert_resource(Tour::inactive())
        .init_resource::<Graphics>()
        .init_resource::<CurrentSky>()
        .insert_resource(DayNightEnabled(true))
        // `ScreenshotPlugin` est déjà fourni par `DefaultPlugins` en Bevy 0.20.
        // La scène se construit à la fin du chargement (`screens::BuildScene`).
        .add_systems(Update, setup.run_if(resource_exists::<screens::BuildScene>))
        .add_systems(
            Update,
            (
                step_simulation,
                tour_step,
                trailer_step.run_if(resource_exists::<Trailer>).run_if(in_state(screens::AppState::InGame)),
                drive_step.run_if(resource_exists::<Drive>).run_if(in_state(screens::AppState::InGame)),
                camera_controls,
                follow_sky,
                day_night,
                season_look,
                adapt_fog,
                refresh_city,
                (trial_dam, trial_paint, trial_road, trial_lines, stream_rivers, refresh_power_lines, refresh_bus_stops, refresh_rails).chain(),
                run_trains,
                (run_boats, run_planes, run_helicopters).chain(),
                (refresh_metro, run_metro).chain(),
                animate_traffic,
                signal_clock,
                animate_crowd,
                stream_forest,
                (auto_screenshot, screenshot_on_key).chain(),
            )
                .chain()
                .run_if(in_state(screens::AppState::InGame)),
        )
        .add_systems(Update, apply_graphics.run_if(in_state(screens::AppState::InGame)).run_if(resource_changed::<Graphics>))
        .add_systems(OnEnter(screens::AppState::InGame), apply_graphics);
    if std::env::var_os("CITYMAYOR_FPS").is_some() {
        app.add_systems(Update, fps_probe.run_if(in_state(screens::AppState::InGame)));
    }
    app.run();
}

/// Mesure de performance (`CITYMAYOR_FPS=1`) : images par seconde et temps
/// moyen par image, toutes les 3 s, et sortie après `CITYMAYOR_FPS_EXIT_S`.
fn fps_probe(time: Res<Time>, mut acc: Local<(f32, u32, f32)>, mut exit: MessageWriter<AppExit>) {
    acc.0 += time.delta_secs();
    acc.1 += 1;
    acc.2 += time.delta_secs();
    if acc.0 >= 3.0 {
        println!("fps : {:.1} i/s ({:.1} ms/image)", acc.1 as f32 / acc.0, acc.0 * 1000.0 / acc.1 as f32);
        *acc = (0.0, 0, acc.2);
    }
    let limit: f32 = std::env::var("CITYMAYOR_FPS_EXIT_S").ok().and_then(|v| v.parse().ok()).unwrap_or(f32::MAX);
    if acc.2 > limit {
        exit.write(AppExit::Success);
    }
}

/// Ressources de la partie remises à neuf au retour au menu principal.
pub(crate) fn reset_game_resources(commands: &mut Commands) {
    commands.insert_resource(Handles::default());
    commands.insert_resource(City::default());
    commands.insert_resource(Cars::default());
    commands.insert_resource(Crowd::default());
    commands.insert_resource(Tour::inactive());
    commands.remove_resource::<Forest>();
    commands.remove_resource::<Ground>();
    commands.remove_resource::<Rivers>();
    commands.insert_resource(ClearColor(Color::BLACK));
}

/// Diagnostic de performance : `CITYMAYOR_DISABLE=arbres,ombres,eau,sol,msaa,vehicules,pietons`
/// retire des éléments du rendu pour mesurer leur coût (avec le tour).
fn disabled(feature: &str) -> bool {
    std::env::var("CITYMAYOR_DISABLE").is_ok_and(|list| list.split(',').any(|f| f.trim() == feature))
}

fn srgb(c: [f32; 3]) -> Color {
    Color::srgb(c[0], c[1], c[2])
}

/// Textes de l'interface dans la langue choisie.
#[derive(Resource, Debug)]
pub(crate) struct Texts(city_i18n::Localizer);

impl std::ops::Deref for Texts {
    type Target = city_i18n::Localizer;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// État de simulation possédé par la couche de présentation.
#[derive(Resource)]
pub(crate) struct Sim {
    pub(crate) world: World,
    clock: FixedStepClock,
    /// Vitesse du temps : 0 = pause, 1 = normale, 2 = ×2, 3 = ×4.
    pub(crate) speed: u8,
    /// Vitesse à reprendre après une pause.
    pub(crate) resume_speed: u8,
}

impl Sim {
    pub(crate) fn new(world: World) -> Self {
        Self { world, clock: FixedStepClock::from_hz(20), speed: 1, resume_speed: 1 }
    }

    /// Ce qui, en changeant, impose de reconstruire la géométrie de la ville.
    fn current_signature(&self) -> (u32, u32, u32) {
        let zoning = self.world.zoning();
        let zoned = zoning.count(ZoneType::Residential) + zoning.count(ZoneType::Commercial) + zoning.count(ZoneType::Industrial);
        (self.world.buildings().live_count(), self.world.roads().live_segments(), zoned)
    }
}

#[derive(Resource, Default)]
struct Handles {
    roads: Handle<Mesh>,
    urban: Handle<UrbanMaterial>,
    sky: Handle<Mesh>,
    water: Handle<WaterMaterial>,
}

/// Côté d'un morceau de ville (tuiles) : un maillage par morceau, reconstruit
/// seulement quand ses bâtiments changent.
use urban::CITY_CHUNK_TILES;

/// Temps accordé par passage de `refresh_city` aux morceaux dont seuls les
/// chantiers ont avancé (au moins un morceau) : le reste attend le passage
/// suivant, sans saccade.
const CITY_REBUILD_BUDGET: std::time::Duration = std::time::Duration::from_millis(8);

/// Morceaux de ville construits : empreinte des bâtiments, entité, maillage.
#[derive(Resource, Default)]
struct City {
    roads: urban::RoadIndex,
    /// Empreinte du réseau : segments et avancement des chantiers.
    road_signature: (u32, u32),
    chunks: HashMap<(u32, u32), CityChunk>,
    /// Distance de bascule vers le niveau de détail lointain (m).
    lod_m: f32,
    /// Relief des bâtiments, pour la caméra.
    solids: crate::camera::Solids,
    /// Voies reconstruites, à remettre aux véhicules, et l'empreinte du
    /// réseau correspondant (segments, routes ouvertes, nœuds).
    lanes: Option<vehicles::LaneNetwork>,
    /// Trottoirs reconstruits en même temps, à remettre aux piétons.
    walks: Option<pedestrians::WalkNetwork>,
    lane_signature: (u32, u32, u32, u32),
    /// Relief du dernier passage : version et altitudes (cm), pour savoir où
    /// il a changé, et les rubans de route qui en découlent.
    terrain_revision: u32,
    heights: Vec<i32>,
    strips: Vec<scene::RoadStrip>,
    /// Ponts levants (règles 23 et plus).
    lifts: Vec<Lift>,
    /// Maillages des rubans, repris quand la voirie change ailleurs.
    road_cache: crate::roads::RoadMeshCache,
}

/// Une travée levante affichée : tablier et contrepoids (entités qui
/// bougent), hauteur (0 : baissée, 1 : levée), barrières fermées.
struct Lift {
    span: crate::lift::LiftSpan,
    deck: (Entity, Handle<Mesh>),
    weights: (Entity, Handle<Mesh>),
    raise: f32,
    closed: bool,
}

impl Lift {
    fn deck_y(&self) -> f32 {
        crate::lift::RAISE_M * self.raise
    }
}

/// Empreintes (visuelle, occupation) d'un morceau, et ses entités (une par
/// niveau de détail ayant de la géométrie).
type CityChunk = (u64, u64, Vec<(Entity, Handle<Mesh>)>);

/// Niveau de détail d'une entité de bâtiments (`true` : lointain).
#[derive(Component, Clone, Copy, Debug)]
struct CityLevel(bool);

/// Plage de visibilité d'un niveau de bâtiments : bascule franche (pas de
/// fondu, que la pré-passe de profondeur ne verrait pas), mesurée au centre
/// du carré (ses sommets sont en coordonnées monde).
fn city_lod_range(far: bool, lod_m: f32) -> VisibilityRange {
    // `CITYMAYOR_DISABLE=lod` : toujours le niveau détaillé (comparaisons).
    let lod_m = if disabled("lod") { f32::MAX } else { lod_m };
    let range = if far { VisibilityRange::abrupt(lod_m, f32::MAX) } else { VisibilityRange::abrupt(0.0, lod_m) };
    VisibilityRange { use_aabb: true, ..range }
}

/// Deux rectangles `[x0, z0, x1, z1]` se touchent-ils ?
fn overlaps(a: [f32; 4], b: [f32; 4]) -> bool {
    a[2] >= b[0] && a[0] <= b[2] && a[3] >= b[1] && a[1] <= b[3]
}

/// Emprises (m) des rubans ajoutés, retirés ou déplacés, élargies de la
/// portée du creusement du sol.
fn strips_changed(old: &[scene::RoadStrip], new: &[scene::RoadStrip]) -> Vec<[f32; 4]> {
    let mut out = Vec::new();
    for (list, other) in [(new, old), (old, new)] {
        for strip in list.iter().filter(|s| !other.contains(s)) {
            let pad = roads::Profile::of(strip.spec).reach() + 24.0;
            let (mut x0, mut z0, mut x1, mut z1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for p in &strip.points {
                (x0, z0, x1, z1) = (x0.min(p[0]), z0.min(p[2]), x1.max(p[0]), z1.max(p[2]));
            }
            out.push([x0 - pad, z0 - pad, x1 + pad, z1 + pad]);
        }
    }
    out
}

/// Zone (m) repeinte depuis la dernière fois.
fn paint_change(world: &World, revision: &mut u32, shown: &mut [Option<sim_core::Surface>]) -> Option<[f32; 4]> {
    if *revision == world.paint_revision() {
        return None;
    }
    *revision = world.paint_revision();
    let (w, size) = (world.paint().width() as usize, world.config().tile_size_m as f32);
    changed_rect(shown, world.paint().as_slice(), w, size)
}

/// Emprise (m, avec deux tuiles de marge) des valeurs qui diffèrent ; `old`
/// prend les nouvelles.
fn changed_rect<T: Copy + PartialEq>(old: &mut [T], new: &[T], w: usize, size: f32) -> Option<[f32; 4]> {
    let mut rect: Option<[f32; 4]> = None;
    for (i, (old, new)) in old.iter_mut().zip(new).enumerate() {
        if *old != *new {
            *old = *new;
            let (x, z) = (((i % w) as f32 + 0.5) * size, ((i / w) as f32 + 0.5) * size);
            let r = rect.get_or_insert([x, z, x, z]);
            *r = [r[0].min(x), r[1].min(z), r[2].max(x), r[3].max(z)];
        }
    }
    let pad = 2.0 * size;
    rect.map(|r| [r[0] - pad, r[1] - pad, r[2] + pad, r[3] + pad])
}

/// Emprise (m) des altitudes qui diffèrent, `None` si le relief est le même.
/// `heights` est mis à jour. Élargie : le sol est interpolé entre centres de
/// tuiles et ses normales lisent les voisines.
fn relief_change(world: &World, revision: &mut u32, heights: &mut Vec<i32>) -> Option<[f32; 4]> {
    let grid = world.terrain().heights();
    let current = || grid.as_slice().iter().copied();
    if heights.is_empty() {
        *heights = current().collect();
        *revision = world.terrain_revision();
        return None;
    }
    if *revision == world.terrain_revision() {
        return None;
    }
    *revision = world.terrain_revision();
    let (w, size) = (grid.width() as usize, world.config().tile_size_m as f32);
    changed_rect(heights, grid.as_slice(), w, size)
}

impl City {
    /// Nouvelles travées : leurs tabliers et contrepoids ; une travée déjà
    /// là (même route, même endroit) garde sa hauteur.
    fn set_lifts(
        &mut self,
        spans: Vec<crate::lift::LiftSpan>,
        decks: Vec<urban::UrbanMesh>,
        commands: &mut Commands,
        meshes: &mut Assets<Mesh>,
        handles: &Handles,
    ) {
        let old = std::mem::take(&mut self.lifts);
        for lift in &old {
            for (entity, handle) in [&lift.deck, &lift.weights] {
                commands.entity(*entity).despawn();
                meshes.remove(handle);
            }
        }
        for (span, deck) in spans.into_iter().zip(decks) {
            let raise = old
                .iter()
                .find(|l| l.span.segment == span.segment && (l.span.center[0] - span.center[0]).hypot(l.span.center[2] - span.center[2]) < 1.0)
                .map_or(0.0, |l| l.raise);
            let mut spawn = |mesh: urban::UrbanMesh, y: f32| {
                let handle = meshes.add(urban_mesh(mesh, RenderAssetUsages::RENDER_WORLD));
                let entity = commands.spawn((Mesh3d(handle.clone()), MeshMaterial3d(handles.urban.clone()), Transform::from_xyz(0.0, y, 0.0))).id();
                (entity, handle)
            };
            let y = crate::lift::RAISE_M * raise;
            let deck = spawn(deck, y);
            let weights = spawn(crate::lift::counterweights(&span), -y);
            self.lifts.push(Lift { span, deck, weights, raise, closed: raise > 0.0 });
        }
    }

    /// Travées fermées à la circulation, comme des passages piétons
    /// occupés sur toute leur largeur : les voitures s'arrêtent avant.
    fn closed_lifts(&self, lanes: &vehicles::LaneNetwork) -> Vec<pedestrians::CrossingTraffic> {
        let mut out = Vec::new();
        for lift in self.lifts.iter().filter(|l| l.closed) {
            let span = &lift.span;
            let Some((strip, s)) = lanes.strip_at(span.segment, [span.center[0], span.center[2]]) else { continue };
            let busy = (-8..=8).flat_map(|k| [[k as f32 * 1.5, 1.0, 0.5], [k as f32 * 1.5, -1.0, 0.5]]).collect();
            let gap = span.half + 4.0;
            out.push(pedestrians::CrossingTraffic { strip, s: [s - gap, s + gap], busy, ..Default::default() });
        }
        out
    }

    fn terrain_change(&mut self, world: &World) -> Option<[f32; 4]> {
        relief_change(world, &mut self.terrain_revision, &mut self.heights)
    }

    /// Reconstruit la voirie si le réseau a changé, puis les morceaux dont les
    /// bâtiments (ou la voirie) ont changé. Renvoie les rectangles (m, XZ)
    /// reconstruits : les arbres de la ville n'y sont réévalués que là.
    fn refresh(&mut self, world: &World, commands: &mut Commands, meshes: &mut Assets<Mesh>, handles: &Handles) -> Vec<[f32; 4]> {
        let mut changed = Vec::new();
        // `CITYMAYOR_ROADTEST` : détail des passages lents.
        let mut timer = Lap::new();
        // Terrassement : emprise modifiée (m), puis celle des routes qui ont
        // suivi le relief.
        let terrain_rect = self.terrain_change(world);
        timer.lap("relief");
        let mut reshaped: Vec<[f32; 4]> = terrain_rect.into_iter().collect();
        let size = world.config().tile_size_m as f32;
        // Chantiers : l'avancement (par pas de 5 %) fait partie de l'empreinte.
        let now = world.current_tick();
        let works: u32 =
            world.roads().segments().filter(|(_, s)| !s.is_open(now)).map(|(_, s)| (s.construction_progress(now).to_f32() * 20.0) as u32 + 1).sum();
        // Rails de tram posés ou retirés : le ruban se redessine.
        let rails = world.roads().segments().filter(|(_, s)| s.tram).fold(0u32, |h, (id, _)| h.wrapping_add(id.raw().wrapping_mul(0x9E37_79B9) | 1));
        let works = works.wrapping_add(rails.rotate_left(16));
        // Trajets des bateaux : les ponts levants changent la voirie.
        let works = works.wrapping_add(crate::lift::routes_key(world).rotate_left(7));
        // Réglages de carrefour (règles 34) : panneaux, feux, passages.
        let works = works.wrapping_add(world.roads().junctions_key().rotate_left(11));
        // Stades d'usure (règles 37) : fissures et rapiéçages.
        let works = works.wrapping_add(
            {
                let k = world.roads().wear_key();
                (k ^ (k >> 32)) as u32
            }
            .rotate_left(23),
        );
        let signature = (world.roads().live_segments(), works);
        let network_changed = signature.0 != self.road_signature.0 || self.chunks.is_empty();
        if signature != self.road_signature || self.chunks.is_empty() || terrain_rect.is_some() {
            timer.lap("empreinte");
            let strips = scene::roads(world);
            timer.lap("rubans");
            // Rubans ajoutés, retirés ou déplacés : seuls les morceaux de
            // ville alentour se refont (tout refaire gelait le jeu plusieurs
            // secondes à chaque route posée).
            if terrain_rect.is_some() || (network_changed && !self.chunks.is_empty()) {
                reshaped.extend(strips_changed(&self.strips, &strips));
            }
            timer.lap("rubans changés");
            self.roads = urban::RoadIndex::new(&strips);
            timer.lap("index des routes");
            self.road_signature = signature;
            let (road_mesh, lanes, walks) = vehicles::LaneNetwork::with_mesh_cached(world, &strips, Some(&mut self.road_cache));
            timer.lap("voies et chaussée");
            // Tablier des travées levantes : à part, il monte.
            let spans = crate::lift::spans(world, &strips);
            let (mut road_mesh, decks) = crate::lift::split(road_mesh, &spans);
            for span in &spans {
                road_mesh.append(&crate::lift::towers(world, span));
            }
            self.set_lifts(spans, decks, commands, meshes, handles);
            timer.lap("ponts levants");
            // L'avancement d'un chantier ne change rien pour les véhicules.
            let open = world.roads().segments().filter(|(_, s)| s.is_open(now)).count() as u32;
            timer.lap("tours");
            let lane_signature = (world.roads().live_segments(), open, world.roads().node_count(), world.terrain_revision());
            if lane_signature != self.lane_signature {
                self.lane_signature = lane_signature;
                self.lanes = Some(lanes);
                self.walks = Some(walks);
            }
            if let Some(mut mesh) = meshes.get_mut(&handles.roads) {
                *mesh = urban_mesh(road_mesh, RenderAssetUsages::default());
            }
            timer.lap("maillage de la chaussée");
            let mut patch = crate::camera::SolidPatch::default();
            patch.add_roads(&strips);
            self.solids.replace(crate::camera::ROADS, patch);
            self.strips = strips;
            timer.lap("maillage et solides");
        }
        // Premier passage : tout se construit (morceaux encore absents).
        let roads_changed = self.chunks.is_empty();
        let grid = world.zoning().grid();
        let (w, h) = (grid.width(), grid.height());
        let mut rebuilt = 0usize;
        let started = std::time::Instant::now();
        // Hors du territoire, il n'y a ni bâtiment ni parcelle à regarder.
        let empty = |cx: u32, cy: u32| {
            let (x1, y1) = ((cx + CITY_CHUNK_TILES).min(w - 1), (cy + CITY_CHUNK_TILES).min(h - 1));
            let (x0, y0) = (cx.saturating_sub(1), cy.saturating_sub(1));
            ![(x0, y0), (x1, y0), (x0, y1), (x1, y1)].iter().any(|(x, y)| world.owns_tile(*x, *y))
        };
        for cy in (0..h).step_by(CITY_CHUNK_TILES as usize) {
            for cx in (0..w).step_by(CITY_CHUNK_TILES as usize) {
                if empty(cx, cy) {
                    continue;
                }
                // Une tuile de marge : la parcelle dépend des voisines.
                let (signature, occupancy) =
                    urban::buildings_signature(world, cx.saturating_sub(1), cy.saturating_sub(1), cx + CITY_CHUNK_TILES + 1, cy + CITY_CHUNK_TILES + 1);
                let entry = self.chunks.entry((cx, cy)).or_insert((u64::MAX, u64::MAX, Vec::new()));
                let bounds = [
                    cx as f32 * size - size,
                    cy as f32 * size - size,
                    (cx + CITY_CHUNK_TILES) as f32 * size + size,
                    (cy + CITY_CHUNK_TILES) as f32 * size + size,
                ];
                let reshaped_here = reshaped.iter().any(|r| overlaps(bounds, *r));
                if entry.0 == signature && !roads_changed && !reshaped_here {
                    continue;
                }
                // Budget par passage : les chantiers font évoluer beaucoup de
                // morceaux à la fois ; le reste attend le passage suivant
                // (sauf au premier passage et quand la voirie change).
                if rebuilt > 0 && started.elapsed() >= CITY_REBUILD_BUDGET && !entry.2.is_empty() && !roads_changed && !reshaped_here {
                    continue;
                }
                rebuilt += 1;
                entry.0 = signature;
                // Arbres : seulement si un bâtiment est apparu ou a disparu
                // (pas à chaque palier de chantier). Marge d'une tuile : les
                // arbres voisins dépendent des parcelles.
                let occupancy_changed = entry.1 != occupancy || roads_changed || reshaped_here;
                entry.1 = occupancy;
                if occupancy_changed {
                    changed.push(bounds);
                }
                for (entity, handle) in entry.2.drain(..) {
                    commands.entity(entity).despawn();
                    meshes.remove(&handle);
                }
                let mut patch = crate::camera::SolidPatch::default();
                let area = [cx, cy, cx + CITY_CHUNK_TILES, cy + CITY_CHUNK_TILES];
                let sites = urban::chunk_sites(world, &self.roads, area);
                for far in [false, true] {
                    let data = urban::buildings_from_sites(world, &sites, area, far, (!far).then_some(&mut patch));
                    if data.is_empty() {
                        continue;
                    }
                    let handle = meshes.add(urban_mesh(data, RenderAssetUsages::RENDER_WORLD));
                    let entity = commands
                        .spawn((
                            Mesh3d(handle.clone()),
                            MeshMaterial3d(handles.urban.clone()),
                            Transform::default(),
                            CityLevel(far),
                            city_lod_range(far, self.lod_m),
                        ))
                        .id();
                    entry.2.push((entity, handle));
                }
                self.solids.replace((cx, cy), patch);
            }
        }
        timer.lap(&format!("{rebuilt} carrés de ville"));
        timer.report();
        changed
    }
}

/// Chronomètre des étapes d'un passage ; écrit le détail d'un passage de
/// plus de 20 ms avec `CITYMAYOR_ROADTEST`.
struct Lap {
    on: bool,
    start: std::time::Instant,
    last: std::time::Instant,
    laps: Vec<(String, f32)>,
}

impl Lap {
    fn new() -> Self {
        let now = std::time::Instant::now();
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let on = *ON.get_or_init(|| std::env::var_os("CITYMAYOR_ROADTEST").is_some());
        Self { on, start: now, last: now, laps: Vec::new() }
    }

    fn lap(&mut self, name: &str) {
        if self.on {
            let now = std::time::Instant::now();
            self.laps.push((name.to_owned(), (now - self.last).as_secs_f32() * 1000.0));
            self.last = now;
        }
    }

    fn report_as(&mut self, what: &str) {
        let total = self.start.elapsed().as_secs_f32() * 1000.0;
        if self.on && total > 20.0 {
            info!("{what} : {total:.0} ms");
        }
        let now = std::time::Instant::now();
        (self.start, self.last) = (now, now);
        self.laps.clear();
    }

    fn report(&self) {
        let total = self.start.elapsed().as_secs_f32() * 1000.0;
        if self.on && total > 20.0 {
            let detail: Vec<String> = self.laps.iter().filter(|(_, ms)| *ms >= 0.5).map(|(n, ms)| format!("{n} {ms:.0}")).collect();
            info!("ville : {total:.0} ms ({})", detail.join(", "));
        }
    }
}

/// Sol : morceaux de maillage, creusés sous les routes. Reconstruits (dans
/// la zone jouable) quand le réseau change.
#[derive(Resource)]
struct Ground {
    material: Handle<TerrainMaterial>,
    chunks: Vec<(Entity, Handle<Mesh>, [f32; 4])>,
    signature: (u32, u32, u32),
    /// Tranchées des rampes du métro de la dernière construction.
    trenches: Vec<(Vec<[f32; 3]>, f32)>,
    /// Rubans de la dernière construction : seuls les morceaux touchés par
    /// une route ajoutée ou retirée sont refaits.
    strips: Vec<scene::RoadStrip>,
    terrain_revision: u32,
    heights: Vec<i32>,
    paint_revision: u32,
    paint: Vec<Option<sim_core::Surface>>,
}

/// Empreinte de la géométrie du réseau : nombre de segments et de nœuds.
fn ground_signature(world: &World) -> (u32, u32, u32) {
    (world.roads().live_segments(), world.roads().node_count(), world.metro().map_or(0, |m| m.revision()))
}

/// Sol creusé sous les routes et dans les tranchées du métro.
fn ground_carve(world: &World, strips: &[scene::RoadStrip]) -> nature::RoadCarve {
    nature::RoadCarve::new(strips).with_trenches(&crate::roads::railway::metro_trenches(world))
}

/// Cellules du sol par morceau (sommets d'un côté).
const GROUND_CHUNK_CELLS: usize = 48;

impl Ground {
    fn spawn(&mut self, world: &World, carve: &nature::RoadCarve, commands: &mut Commands, meshes: &mut Assets<Mesh>, only: &dyn Fn([f32; 4]) -> bool) {
        for chunk in nature::ground_chunks(world, GROUND_CHUNK_CELLS, Some(carve), only) {
            let mut ground = mesh(chunk.positions, chunk.normals, Some(chunk.colors), Some(chunk.uvs), chunk.indices, RenderAssetUsages::RENDER_WORLD);
            ground.insert_attribute(Mesh::ATTRIBUTE_UV_1, chunk.uvs_b);
            let handle = meshes.add(ground);
            let entity = commands.spawn((Mesh3d(handle.clone()), MeshMaterial3d(self.material.clone()), Transform::default())).id();
            self.chunks.push((entity, handle, chunk.bounds));
        }
    }

    /// Reconstruit les morceaux de la zone jouable si le réseau a changé.
    fn refresh(&mut self, world: &World, commands: &mut Commands, meshes: &mut Assets<Mesh>) {
        let signature = ground_signature(world);
        let relief = relief_change(world, &mut self.terrain_revision, &mut self.heights);
        let painted = paint_change(world, &mut self.paint_revision, &mut self.paint);
        if (signature == self.signature && relief.is_none() && painted.is_none()) || disabled("sol") {
            return;
        }
        self.signature = signature;
        let strips = scene::roads(world);
        let mut touched = strips_changed(&self.strips, &strips);
        touched.extend(relief);
        touched.extend(painted);
        let trenches = crate::roads::railway::metro_trenches(world);
        if trenches != self.trenches {
            // Rampes posées ou retirées : leurs environs se refont.
            for (points, half) in self.trenches.iter().chain(&trenches) {
                let pad = half + 30.0;
                let xs = points.iter().map(|p| p[0]);
                let zs = points.iter().map(|p| p[2]);
                let (x0, x1) = (xs.clone().fold(f32::MAX, f32::min), xs.fold(f32::MIN, f32::max));
                let (z0, z1) = (zs.clone().fold(f32::MAX, f32::min), zs.fold(f32::MIN, f32::max));
                touched.push([x0 - pad, z0 - pad, x1 + pad, z1 + pad]);
            }
            self.trenches.clone_from(&trenches);
        }
        let carve = nature::RoadCarve::new(&strips).with_trenches(&trenches);
        self.strips = strips;
        let inside = move |b: [f32; 4]| touched.iter().any(|t| overlaps(b, *t));
        let mut kept = Vec::new();
        for (entity, handle, bounds) in self.chunks.drain(..) {
            if inside(bounds) {
                commands.entity(entity).despawn();
                meshes.remove(&handle);
            } else {
                kept.push((entity, handle, bounds));
            }
        }
        self.chunks = kept;
        self.spawn(world, &carve, commands, meshes, &inside);
    }
}

/// Eaux au-dessus de 0 m, par morceaux, et murs des barrages ; refaits quand
/// l'eau ou les barrages changent, quelques morceaux par image.
#[derive(Resource)]
struct Rivers {
    material: Handle<WaterMaterial>,
    concrete: Handle<StandardMaterial>,
    revision: u32,
    chunks: Vec<RiverChunk>,
    /// Morceaux à revoir.
    pending: Vec<usize>,
    dams: Vec<(u32, Entity, Handle<Mesh>)>,
}

/// Coin (tuiles), géométrie affichée et entité d'un morceau d'eau.
type RiverChunk = ((i64, i64), nature::WaterChunk, Option<(Entity, Handle<Mesh>)>);

/// Morceaux d'eau refaits au plus par image.
const RIVER_CHUNKS_PER_FRAME: usize = 12;

impl Rivers {
    fn new(world: &World, material: Handle<WaterMaterial>, concrete: Handle<StandardMaterial>, commands: &mut Commands, meshes: &mut Assets<Mesh>) -> Self {
        let chunks: Vec<RiverChunk> = nature::water_chunk_origins(world).into_iter().map(|o| (o, nature::WaterChunk::default(), None)).collect();
        let pending = (0..chunks.len()).collect();
        let mut rivers = Self { material, concrete, revision: world.water_revision(), chunks, pending, dams: Vec::new() };
        rivers.refresh(world, commands, meshes, usize::MAX);
        rivers
    }

    fn refresh(&mut self, world: &World, commands: &mut Commands, meshes: &mut Assets<Mesh>, budget: usize) {
        if disabled("eau") {
            return;
        }
        if self.revision != world.water_revision() {
            self.revision = world.water_revision();
            let (w, h) = (i64::from(world.terrain().width()), i64::from(world.terrain().height()));
            // Le décor ne change pas : seulement ce qui touche la carte.
            let touches = |o: (i64, i64)| o.0 < w && o.1 < h && o.0 + 70 > 0 && o.1 + 70 > 0;
            self.pending = (0..self.chunks.len()).filter(|k| touches(self.chunks[*k].0)).collect();
        }
        for _ in 0..budget {
            let Some(k) = self.pending.pop() else { break };
            let (origin, built, shown) = &mut self.chunks[k];
            let chunk = nature::water_chunk(world, *origin);
            if chunk == *built {
                continue;
            }
            if let Some((entity, handle)) = shown.take() {
                commands.entity(entity).despawn();
                meshes.remove(&handle);
            }
            if !chunk.indices.is_empty() {
                let normals = vec![[0.0, 1.0, 0.0]; chunk.positions.len()];
                let data = mesh(chunk.positions.clone(), normals, None, Some(chunk.flow.clone()), chunk.indices.clone(), RenderAssetUsages::RENDER_WORLD);
                let handle = meshes.add(data);
                let entity =
                    commands.spawn((Mesh3d(handle.clone()), MeshMaterial3d(self.material.clone()), Transform::default(), bevy::light::NotShadowCaster)).id();
                *shown = Some((entity, handle));
            }
            *built = chunk;
        }
        self.refresh_dams(world, commands, meshes);
    }

    fn refresh_dams(&mut self, world: &World, commands: &mut Commands, meshes: &mut Assets<Mesh>) {
        let ids = world.dams().iter().map(|d| d.id);
        if ids.eq(self.dams.iter().map(|d| d.0)) {
            return;
        }
        for (_, entity, handle) in self.dams.drain(..) {
            commands.entity(entity).despawn();
            meshes.remove(&handle);
        }
        for dam in world.dams() {
            let p = |q: sim_core::Point| [q.x.to_f32(), q.y.to_f32()];
            let mut data = urban::UrbanMesh::default();
            nature::dam_wall(world, p(dam.from), p(dam.to), dam.crest_cm as f32 / 100.0, [1.0; 4], &mut data);
            let mut wall = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD);
            wall.insert_attribute(Mesh::ATTRIBUTE_POSITION, data.positions);
            wall.insert_indices(Indices::U32(data.indices));
            wall.compute_normals();
            let handle = meshes.add(wall);
            let entity = commands.spawn((Mesh3d(handle.clone()), MeshMaterial3d(self.concrete.clone()), Transform::default())).id();
            self.dams.push((dam.id, entity, handle));
        }
    }
}

/// Emprise (m) d'un barrage et de sa retenue.
fn reservoir_rect(world: &World, dam: &sim_core::Dam) -> [f32; 4] {
    let (w, size) = (world.terrain().width(), world.config().tile_size_m as f32);
    dam.wall.iter().chain(&dam.reservoir).fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |r, i| {
        let (x, z) = ((i % w) as f32 * size, (i / w) as f32 * size);
        [r[0].min(x), r[1].min(z), r[2].max(x + size), r[3].max(z + size)]
    })
}

/// `CITYMAYOR_DAM` : construit un barrage là où la vallée s'y prête (captures).
fn trial_dam(mut sim: ResMut<Sim>, mut done: Local<bool>) {
    if *done || std::env::var_os("CITYMAYOR_DAM").is_none() {
        return;
    }
    *done = true;
    if let Some((from, to)) = scene::dam_site(&sim.world) {
        sim.world.queue(sim_core::Command::BuildDam { from, to });
    }
}

/// `CITYMAYOR_LINES` : une ligne haute tension de la première centrale vers
/// le bord ouest de la carte, en deux portées (captures).
fn trial_lines(mut sim: ResMut<Sim>, mut done: Local<bool>) {
    if *done || std::env::var_os("CITYMAYOR_LINES").is_none() {
        return;
    }
    *done = true;
    if let Some((a, b, c)) = trial_line_route(&sim.world) {
        sim.world.queue(sim_core::Command::BuildPowerLine { from: a, to: b });
        sim.world.queue(sim_core::Command::BuildPowerLine { from: b, to: c });
    }
}

/// Tracé de l'essai : centrale, pylône d'angle, bord ouest.
fn trial_line_route(world: &World) -> Option<(sim_core::Point, sim_core::Point, sim_core::Point)> {
    let plant = world.services().iter().find(|s| s.kind.power_peak_kw() > 0)?;
    let a = plant.plot.center;
    let m = sim_core::Fixed::from_int;
    let b = sim_core::Point::new(a.x - m(60), a.y + m(90));
    let c = sim_core::Point::new(sim_core::Fixed::ZERO, b.y + m(40));
    Some((a, b, c))
}

/// `CITYMAYOR_ROADTEST` : pose une rue près du départ à la 30e image, puis
/// écrit dans la console la plus longue image des 20 suivantes et celle des
/// 15 d'avant (mesure du gel à la pose d'une route).
fn trial_road(mut sim: ResMut<Sim>, mut state: Local<(u32, f32, Option<std::time::Instant>)>) {
    if std::env::var_os("CITYMAYOR_ROADTEST").is_none() {
        return;
    }
    let (frames, worst, last) = &mut *state;
    *frames += 1;
    // Horloge réelle : `Time` plafonne l'écart entre images à 250 ms.
    let now = std::time::Instant::now();
    let delta = last.map_or(0.0, |l| (now - l).as_secs_f32());
    *last = Some(now);
    match *frames {
        15..30 => *worst = worst.max(delta),
        30 => {
            info!("avant la pose : image la plus longue {:.0} ms", *worst * 1000.0);
            let [x, _, z] = scene::start_focus(&sim.world);
            let (a, b) = ([x + 40.0, z + 120.0], [x + 200.0, z + 140.0]);
            sim.world.queue(sim_core::Command::BuildRoad { from: city_ui::tools::point(a), to: city_ui::tools::point(b), spec: sim_core::RoadSpec::TWO_WAY });
            *worst = 0.0;
        }
        31..50 => *worst = worst.max(delta),
        50 => info!("pose d'une route : image la plus longue {:.0} ms", *worst * 1000.0),
        _ => {}
    }
}

/// `CITYMAYOR_PAINT` : peint une tache de chaque revêtement au départ (captures).
fn trial_paint(mut sim: ResMut<Sim>, mut done: Local<bool>) {
    if *done || std::env::var_os("CITYMAYOR_PAINT").is_none() {
        return;
    }
    *done = true;
    let [x, _, z] = scene::start_focus(&sim.world);
    for (i, surface) in sim_core::Surface::ALL.into_iter().enumerate() {
        let at = [x - 130.0 + 55.0 * (i % 4) as f32, z + 70.0 + 60.0 * (i / 4) as f32];
        let points = vec![city_ui::tools::point(at), city_ui::tools::point([at[0] + 12.0, at[1] + 8.0])];
        sim.world.queue(sim_core::Command::Paint { stroke: sim_core::PaintStroke { surface: Some(surface), radius_m: 16, points } });
    }
}

/// Lignes affichées : identifiants, révision du relief, entités.
type ShownLines = (Vec<u32>, u32, Vec<(Entity, Handle<Mesh>)>);

/// Lignes haute tension : un maillage par ligne, refait quand les lignes ou
/// le relief changent.
fn refresh_power_lines(sim: Res<Sim>, handles: Res<Handles>, mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut shown: Local<ShownLines>) {
    let world = &sim.world;
    let ids: Vec<u32> = world.power_lines().iter().map(|l| l.id).collect();
    if ids == shown.0 && world.terrain_revision() == shown.1 {
        return;
    }
    for (entity, handle) in shown.2.drain(..) {
        commands.entity(entity).despawn();
        meshes.remove(&handle);
    }
    let p = |q: sim_core::Point| [q.x.to_f32(), q.y.to_f32()];
    for line in world.power_lines() {
        let data = urban::power_line_model(world, p(line.from), p(line.to), 0.0, false);
        let handle = meshes.add(urban_mesh(data, RenderAssetUsages::RENDER_WORLD));
        let entity = commands.spawn((Mesh3d(handle.clone()), MeshMaterial3d(handles.urban.clone()), Transform::default())).id();
        shown.2.push((entity, handle));
    }
    shown.0 = ids;
    shown.1 = world.terrain_revision();
}

/// Voies ferrées affichées, trains et barrières des passages à niveau.
#[derive(Resource, Default)]
struct Railway {
    /// Voies, relief et routes du dernier maillage.
    key: Option<(u32, u32, u32, u32)>,
    tracks: Vec<crate::roads::railway::Track>,
    sites: Vec<crate::roads::railway::CrossingSite>,
    /// Route coupée et point de chaque passage (même ordre que `sites`).
    roads: Vec<(sim_core::SegmentId, [f32; 2])>,
    /// Change avec les voies : les trains refont leurs parcours.
    revision: u32,
    shown: Option<(Entity, Handle<Mesh>)>,
    barriers: Option<(Entity, Handle<Mesh>)>,
    /// Ouverture des barrières (0 : baissées, 1 : levées).
    open: Vec<f32>,
    trains: crate::trains::Trains,
}

impl Railway {
    /// Passages fermés, comme des passages piétons occupés sur toute leur
    /// largeur : les voitures s'arrêtent avant la barrière.
    fn closed_crossings(&self, lanes: &vehicles::LaneNetwork) -> Vec<pedestrians::CrossingTraffic> {
        let mut out = Vec::new();
        for ((road, at), (site, open)) in self.roads.iter().zip(self.sites.iter().zip(&self.open)) {
            if *open > 0.9 {
                continue;
            }
            let Some((strip, s)) = lanes.strip_at(*road, *at) else { continue };
            let busy = (-8..=8).flat_map(|k| [[k as f32 * 1.5, 1.0, 0.5], [k as f32 * 1.5, -1.0, 0.5]]).collect();
            out.push(pedestrians::CrossingTraffic { strip, s: [s - site.gap, s + site.gap], busy, ..Default::default() });
        }
        out
    }
}

/// Voies ferrées : un maillage pour toutes, refait quand les voies, le
/// relief ou les routes (passages à niveau) changent.
fn refresh_rails(sim: Res<Sim>, handles: Res<Handles>, mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut railway: ResMut<Railway>) {
    let world = &sim.world;
    let roads = world.roads();
    let key = world.rails().map(|r| (r.revision(), world.terrain_revision(), roads.live_segments(), roads.segment_slots() as u32));
    if key == railway.key {
        return;
    }
    railway.key = key;
    railway.revision = railway.revision.wrapping_add(1);
    for (entity, handle) in railway.shown.take().into_iter().chain(railway.barriers.take()) {
        commands.entity(entity).despawn();
        meshes.remove(&handle);
    }
    railway.tracks = crate::roads::railway::tracks(world);
    railway.sites = crate::roads::railway::crossing_sites(world, &railway.tracks);
    railway.roads = world
        .level_crossings()
        .iter()
        .filter(|c| railway.tracks.iter().any(|t| t.segment == c.rail))
        .map(|c| (c.road, [c.at.x.to_f32(), c.at.y.to_f32()]))
        .collect();
    railway.open = vec![1.0; railway.sites.len()];
    let data = crate::roads::railway::rail_mesh(world, &railway.tracks);
    if data.is_empty() {
        return;
    }
    let handle = meshes.add(urban_mesh(data, RenderAssetUsages::RENDER_WORLD));
    let entity = commands.spawn((Mesh3d(handle.clone()), MeshMaterial3d(handles.urban.clone()), Transform::default())).id();
    railway.shown = Some((entity, handle));
}

/// Métro (lot T5) : voies (surface, viaducs, rampes, tunnels), rames, vue
/// souterraine.
#[derive(Resource)]
struct Subway {
    /// Voies et relief du dernier maillage.
    key: Option<(u32, u32)>,
    tracks: Vec<crate::roads::railway::Track>,
    revision: u32,
    shown: Option<(Entity, Handle<Mesh>)>,
    trains: crate::trains::Trains,
    /// Caisses à l'air libre (dessinées avec les véhicules).
    surface: Vec<crate::trains::TrainBody>,
    /// Vue souterraine : entité (maillage par-dessus le sol).
    overlay: Option<(Entity, Handle<Mesh>)>,
}

impl Default for Subway {
    fn default() -> Self {
        Self { key: None, tracks: Vec::new(), revision: 0, shown: None, trains: crate::trains::Trains::metro(), surface: Vec::new(), overlay: None }
    }
}

/// Une caisse à plus de 4 m sous le sol : en tunnel.
fn underground_body(world: &World, pose: &vehicles::VehiclePose) -> bool {
    pose.position[1] < nature::ground_altitude_m(world, pose.position[0], pose.position[2]) - 4.0
}

fn refresh_metro(sim: Res<Sim>, handles: Res<Handles>, mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut subway: ResMut<Subway>) {
    let world = &sim.world;
    let key = world.metro().map(|m| (m.revision(), world.terrain_revision()));
    if key == subway.key {
        return;
    }
    subway.key = key;
    subway.revision = subway.revision.wrapping_add(1);
    if let Some((entity, handle)) = subway.shown.take() {
        commands.entity(entity).despawn();
        meshes.remove(&handle);
    }
    subway.tracks = crate::roads::railway::metro_tracks(world);
    let data = crate::roads::railway::rail_mesh(world, &subway.tracks);
    if data.is_empty() {
        return;
    }
    let handle = meshes.add(urban_mesh(data, RenderAssetUsages::RENDER_WORLD));
    let entity = commands.spawn((Mesh3d(handle.clone()), MeshMaterial3d(handles.urban.clone()), Transform::default())).id();
    subway.shown = Some((entity, handle));
}

/// Rames du métro ; vue souterraine (tunnels, quais et rames dessinés
/// par-dessus le sol) quand l'outil du métro est en main, ou une station
/// ou une ligne de métro inspectée (`CITYMAYOR_UNDERGROUND=1` : toujours).
#[allow(clippy::too_many_arguments)]
fn run_metro(
    time: Res<Time>,
    sim: Res<Sim>,
    tools: Option<Res<hud::Tools>>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut subway: ResMut<Subway>,
) {
    let subway = &mut *subway;
    let world = &sim.world;
    subway.trains.refresh(world, &subway.tracks, subway.revision);
    let dt = time.delta_secs().min(0.1) * time_factor(&sim);
    subway.trains.step(dt);
    let (deep, open): (Vec<_>, Vec<_>) = subway.trains.bodies().iter().partition(|b| underground_body(world, &b.2));
    subway.surface = open;
    let view = std::env::var("CITYMAYOR_UNDERGROUND").is_ok_and(|v| v == "1") || tools.is_some_and(|t| t.underground_view(world));
    if let Some((entity, handle)) = subway.overlay.take() {
        if view {
            subway.overlay = Some((entity, handle));
        } else {
            commands.entity(entity).despawn();
            meshes.remove(&handle);
        }
    }
    if !view || subway.tracks.is_empty() {
        return;
    }
    let bodies: Vec<crate::roads::railway::BodyMark> = deep.iter().map(|(_, paint, pose)| (9.2, pose.position, pose.direction, *paint)).collect();
    let data = urban_mesh(crate::roads::railway::underground_overlay(&subway.tracks, &bodies), RenderAssetUsages::default());
    if let Some((_, handle)) = &subway.overlay {
        if let Some(mut mesh) = meshes.get_mut(handle) {
            *mesh = data;
        }
        return;
    }
    let material = materials.add(StandardMaterial {
        base_color: Color::WHITE,
        alpha_mode: AlphaMode::Blend,
        unlit: true,
        cull_mode: None,
        // Par-dessus le sol et les bâtiments.
        depth_bias: 1.0e9,
        ..default()
    });
    let handle = meshes.add(data);
    let entity = commands
        .spawn((
            Mesh3d(handle.clone()),
            MeshMaterial3d(material),
            Transform::default(),
            bevy::camera::visibility::NoFrustumCulling,
            bevy::light::NotShadowCaster,
        ))
        .id();
    subway.overlay = Some((entity, handle));
}

/// Trains : horaires, positions ; barrières baissées quand un train
/// approche d'un passage à niveau.
fn run_trains(time: Res<Time>, sim: Res<Sim>, handles: Res<Handles>, mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut railway: ResMut<Railway>) {
    let railway = &mut *railway;
    railway.trains.refresh(&sim.world, &railway.tracks, railway.revision);
    let dt = time.delta_secs().min(0.1) * time_factor(&sim);
    railway.trains.step(dt);
    if railway.sites.is_empty() {
        return;
    }
    let mut moved = railway.barriers.is_none();
    for (site, open) in railway.sites.iter().zip(railway.open.iter_mut()) {
        let target = if railway.trains.near([site.center[0], site.center[2]], 260.0) { 0.0 } else { 1.0 };
        let next = if target > *open { (*open + dt * 0.25).min(1.0) } else { (*open - dt * 0.35).max(0.0) };
        if (next - *open).abs() > 1e-4 {
            *open = next;
            moved = true;
        }
    }
    if !moved {
        return;
    }
    if let Some((entity, handle)) = railway.barriers.take() {
        commands.entity(entity).despawn();
        meshes.remove(&handle);
    }
    let handle = meshes.add(urban_mesh(crate::roads::railway::barrier_mesh(&railway.sites, &railway.open), RenderAssetUsages::RENDER_WORLD));
    let entity = commands.spawn((Mesh3d(handle.clone()), MeshMaterial3d(handles.urban.clone()), Transform::default())).id();
    railway.barriers = Some((entity, handle));
}

/// Travées levées en permanence (`CITYMAYOR_LIFTS=up`).
fn lifts_forced() -> bool {
    static FORCED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FORCED.get_or_init(|| std::env::var("CITYMAYOR_LIFTS").is_ok_and(|v| v == "up"))
}

/// Bateaux affichés : horaires, un maillage par modèle, entités en service
/// par modèle (réutilisées d'une image à l'autre).
#[derive(Resource, Default)]
struct Fleet {
    boats: crate::boats::Boats,
    meshes: Vec<Handle<Mesh>>,
    pool: [Vec<Entity>; 6],
}

/// Bateaux : horaires des ferries et des navires, promenades des marinas.
#[allow(clippy::too_many_arguments)] // système Bevy : chaque ressource est un paramètre
fn run_boats(
    time: Res<Time>,
    sim: Res<Sim>,
    handles: Res<Handles>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut fleet: ResMut<Fleet>,
    mut city: ResMut<City>,
    mut transforms: Query<(&mut Transform, &mut Visibility)>,
) {
    let fleet = &mut *fleet;
    fleet.boats.refresh(&sim.world);
    let mut dt = time.delta_secs().min(0.1) * time_factor(&sim);
    // `CITYMAYOR_BOATS_AT=s` : les bateaux partent de cette heure (captures).
    if fleet.boats.clock_s() == 0.0 {
        dt += std::env::var("CITYMAYOR_BOATS_AT").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
    }
    fleet.boats.step(dt);
    // Ponts levants : la travée monte avant qu'un bateau passe dessous,
    // les barrières ferment avant qu'elle monte.
    if !city.lifts.is_empty() {
        let spans: Vec<crate::lift::LiftSpan> = city.lifts.iter().map(|l| l.span.clone()).collect();
        let needs = fleet.boats.lift_needs(&spans, crate::lift::CLOSE_LEAD_S);
        for (lift, need) in city.lifts.iter_mut().zip(needs) {
            let (raise, closed) = crate::lift::step(lift.raise, need, dt);
            // `CITYMAYOR_LIFTS=up` : travées levées (captures, réglages).
            let raise = if lifts_forced() { 1.0 } else { raise };
            lift.closed = closed || raise > 0.0;
            if (raise - lift.raise).abs() < 1e-6 {
                continue;
            }
            lift.raise = raise;
            let y = lift.deck_y();
            for (entity, dy) in [(lift.deck.0, y), (lift.weights.0, -y)] {
                if let Ok((mut transform, _)) = transforms.get_mut(entity) {
                    transform.translation.y = dy;
                }
            }
        }
    }
    if fleet.meshes.is_empty() {
        if fleet.boats.poses().is_empty() {
            return;
        }
        fleet.meshes = crate::boats::afloat()
            .iter()
            .map(|model| {
                let mut data = urban::UrbanMesh::default();
                crate::site::push_prop(&mut data, model, [0.0; 3], 0.0);
                meshes.add(urban_mesh(data, RenderAssetUsages::RENDER_WORLD))
            })
            .collect();
    }
    let mut used = [0usize; 6];
    for pose in fleet.boats.poses() {
        let k = pose.kind;
        if used[k] == fleet.pool[k].len() {
            let entity =
                commands.spawn((Mesh3d(fleet.meshes[k].clone()), MeshMaterial3d(handles.urban.clone()), Transform::default(), Visibility::Hidden)).id();
            fleet.pool[k].push(entity);
        }
        let entity = fleet.pool[k][used[k]];
        used[k] += 1;
        // `push_prop` tourne de `yaw` vers +Z : autour de Y, c'est `-yaw`.
        let transform = Transform::from_translation(Vec3::from_array(pose.position)).with_rotation(Quat::from_rotation_y(-pose.yaw));
        if let Ok((mut t, mut v)) = transforms.get_mut(entity) {
            *t = transform;
            *v = Visibility::Inherited;
        } else {
            commands.entity(entity).insert((transform, Visibility::Inherited));
        }
    }
    for (k, pool) in fleet.pool.iter().enumerate() {
        for entity in &pool[used[k]..] {
            if let Ok((_, mut v)) = transforms.get_mut(*entity) {
                *v = Visibility::Hidden;
            }
        }
    }
}

/// Avions affichés : vols, un maillage par modèle, entités en service.
#[derive(Resource, Default)]
struct Aircraft {
    planes: crate::planes::Planes,
    meshes: Vec<Handle<Mesh>>,
    pool: [Vec<Entity>; 4],
}

/// Avions : atterrissages, roulage, postes, décollages.
fn run_planes(
    time: Res<Time>,
    sim: Res<Sim>,
    handles: Res<Handles>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut aircraft: ResMut<Aircraft>,
    mut transforms: Query<(&mut Transform, &mut Visibility)>,
) {
    let aircraft = &mut *aircraft;
    aircraft.planes.refresh(&sim.world);
    aircraft.planes.step(time.delta_secs().min(0.1) * time_factor(&sim));
    if aircraft.meshes.is_empty() {
        if aircraft.planes.poses().is_empty() {
            return;
        }
        aircraft.meshes = crate::planes::models()
            .iter()
            .map(|model| {
                let mut data = urban::UrbanMesh::default();
                crate::site::push_prop(&mut data, model, [0.0; 3], 0.0);
                meshes.add(urban_mesh(data, RenderAssetUsages::RENDER_WORLD))
            })
            .collect();
    }
    let mut used = [0usize; 4];
    for pose in aircraft.planes.poses() {
        let k = pose.kind;
        if used[k] == aircraft.pool[k].len() {
            let entity =
                commands.spawn((Mesh3d(aircraft.meshes[k].clone()), MeshMaterial3d(handles.urban.clone()), Transform::default(), Visibility::Hidden)).id();
            aircraft.pool[k].push(entity);
        }
        let entity = aircraft.pool[k][used[k]];
        used[k] += 1;
        // Cap autour de Y (`-yaw`, comme `push_prop`), puis assiette autour
        // de l'axe des ailes (Z du modèle).
        let rotation = Quat::from_rotation_y(-pose.yaw) * Quat::from_rotation_z(pose.pitch);
        let transform = Transform::from_translation(Vec3::from_array(pose.position)).with_rotation(rotation);
        if let Ok((mut t, mut v)) = transforms.get_mut(entity) {
            *t = transform;
            *v = Visibility::Inherited;
        } else {
            commands.entity(entity).insert((transform, Visibility::Inherited));
        }
    }
    for (k, pool) in aircraft.pool.iter().enumerate() {
        for entity in &pool[used[k]..] {
            if let Ok((_, mut v)) = transforms.get_mut(*entity) {
                *v = Visibility::Hidden;
            }
        }
    }
}

/// Hélicoptères affichés (lot A6a) : vols, maillages (trois livrées, rotor,
/// rotor de queue, seau), entités en service.
#[derive(Resource, Default)]
struct Rotorcraft {
    helicopters: crate::helicopters::Helicopters,
    /// Livrées, puis rotor, rotor de queue et seau.
    meshes: Vec<Handle<Mesh>>,
    /// Par hélicoptère : fuselage, rotor, rotor de queue, seau.
    pool: Vec<[Entity; 4]>,
}

/// Hélicoptères : décollages, transits, vols stationnaires, posés.
fn run_helicopters(
    time: Res<Time>,
    sim: Res<Sim>,
    handles: Res<Handles>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut craft: ResMut<Rotorcraft>,
    mut transforms: Query<(&mut Transform, &mut Visibility)>,
) {
    use crate::helicopters::{HOOK, HUB, TAIL};
    let craft = &mut *craft;
    craft.helicopters.refresh(&sim.world);
    craft.helicopters.step(&sim.world, time.delta_secs().min(0.1) * time_factor(&sim));
    if craft.meshes.is_empty() {
        if craft.helicopters.poses().is_empty() {
            return;
        }
        let models = crate::helicopters::models();
        craft.meshes = models
            .bodies
            .iter()
            .chain([&models.rotor, &models.tail, &models.bucket])
            .map(|model| {
                let mut data = urban::UrbanMesh::default();
                crate::site::push_prop(&mut data, model, [0.0; 3], 0.0);
                meshes.add(urban_mesh(data, RenderAssetUsages::RENDER_WORLD))
            })
            .collect();
    }
    let poses = craft.helicopters.poses().to_vec();
    while craft.pool.len() < poses.len() {
        let spawn = |commands: &mut Commands, mesh: &Handle<Mesh>| {
            commands.spawn((Mesh3d(mesh.clone()), MeshMaterial3d(handles.urban.clone()), Transform::default(), Visibility::Hidden)).id()
        };
        let kind = poses[craft.pool.len()].kind;
        let set = [
            spawn(&mut commands, &craft.meshes[kind]),
            spawn(&mut commands, &craft.meshes[3]),
            spawn(&mut commands, &craft.meshes[4]),
            spawn(&mut commands, &craft.meshes[5]),
        ];
        craft.pool.push(set);
    }
    for (k, set) in craft.pool.iter().enumerate() {
        let Some(pose) = poses.get(k) else {
            for entity in set {
                if let Ok((_, mut v)) = transforms.get_mut(*entity) {
                    *v = Visibility::Hidden;
                }
            }
            continue;
        };
        // Cap autour de Y (`-yaw`, comme `push_prop`), assiette autour de
        // l'axe des patins (Z du modèle), inclinaison autour du nez (X).
        let rotation = Quat::from_rotation_y(-pose.yaw) * Quat::from_rotation_z(pose.pitch) * Quat::from_rotation_x(pose.roll);
        let body = Transform::from_translation(Vec3::from_array(pose.position)).with_rotation(rotation);
        let rotor = body * Transform::from_translation(Vec3::from_array(HUB)).with_rotation(Quat::from_rotation_y(-pose.rotor));
        let tail = body * Transform::from_translation(Vec3::from_array(TAIL)).with_rotation(Quat::from_rotation_z(pose.tail));
        // Le seau pend à la verticale du crochet.
        let hook = body.transform_point(Vec3::from_array(HOOK));
        let bucket = Transform::from_translation(hook).with_rotation(Quat::from_rotation_y(-pose.yaw));
        for (entity, (transform, shown)) in set.iter().zip([(body, true), (rotor, true), (tail, true), (bucket, pose.bucket)]) {
            let visibility = if shown { Visibility::Inherited } else { Visibility::Hidden };
            if let Ok((mut t, mut v)) = transforms.get_mut(*entity) {
                *t = transform;
                *v = visibility;
            } else {
                commands.entity(*entity).insert((transform, visibility));
            }
        }
    }
}

/// Arrêts de bus affichés : révision des transports et du relief, entité.
type ShownStops = (Option<(u32, u32, usize)>, Option<(Entity, Handle<Mesh>)>);

/// Mobilier des arrêts de bus : un maillage pour tous, refait quand les
/// arrêts (ou leurs rues) ou le relief changent.
fn refresh_bus_stops(sim: Res<Sim>, handles: Res<Handles>, mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut shown: Local<ShownStops>) {
    let world = &sim.world;
    // Les marinas posent leurs pontons : le nombre de services compte aussi.
    let key = world.transit().map(|t| (t.revision(), world.terrain_revision(), world.services().len()));
    if key == shown.0 {
        return;
    }
    shown.0 = key;
    if let Some((entity, handle)) = shown.1.take() {
        commands.entity(entity).despawn();
        meshes.remove(&handle);
    }
    let mut data = crate::transit::stop_props(world);
    data.append(&crate::boats::harbour(world));
    if data.is_empty() {
        return;
    }
    let handle = meshes.add(urban_mesh(data, RenderAssetUsages::RENDER_WORLD));
    let entity = commands.spawn((Mesh3d(handle.clone()), MeshMaterial3d(handles.urban.clone()), Transform::default())).id();
    shown.1 = Some((entity, handle));
}

fn stream_rivers(sim: Res<Sim>, rivers: Option<ResMut<Rivers>>, mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>) {
    if let Some(mut rivers) = rivers {
        rivers.refresh(&sim.world, &mut commands, &mut meshes, RIVER_CHUNKS_PER_FRAME);
    }
}

/// Maillage modifiable (fantômes de construction du HUD).
pub(crate) fn urban_mesh_public(data: urban::UrbanMesh) -> Mesh {
    urban_mesh(data, RenderAssetUsages::default())
}

fn urban_mesh(data: urban::UrbanMesh, usage: RenderAssetUsages) -> Mesh {
    mesh(data.positions, data.normals, Some(data.colors), Some(data.uvs), data.indices, usage)
}

/// Niveaux construits à la demande près de la caméra (`stream_forest`).
const STREAMED_LODS: [nature::TreeLod; 2] = [nature::TreeLod::Model, nature::TreeLod::Reduced];

/// Préréglage graphique en vigueur (réglages + carte graphique).
#[derive(Resource, Clone, Copy, Debug)]
pub(crate) struct Graphics(pub(crate) crate::session::GraphicsProfile);

impl Default for Graphics {
    fn default() -> Self {
        Self(crate::session::GraphicsProfile::of(crate::session::Quality::High))
    }
}

/// Niveau de détail d'une entité d'arbres (pour réappliquer un préréglage).
#[derive(Component, Clone, Copy, Debug)]
struct TreeLevel(nature::TreeLod);

/// Plage de visibilité (mètres caméra → origine de la cellule) d'un niveau.
fn tree_lod_range(lod: nature::TreeLod, detail: nature::TreeDetail) -> VisibilityRange {
    let ((s0, s1), (e0, e1)) = nature::tree_lod_distances_scaled(lod, detail);
    VisibilityRange { start_margin: s0..s1, end_margin: e0..e1, use_aabb: false }
}

/// Un niveau d'arbres porte-t-il une ombre avec ce préréglage ? Le modèle
/// complet toujours (s'il y a des ombres), l'allégé en Ultra seulement, la
/// silhouette jamais.
fn tree_casts_shadow(lod: nature::TreeLod, graphics: &Graphics) -> bool {
    match lod {
        nature::TreeLod::Model => true,
        nature::TreeLod::Reduced => graphics.0.distant_tree_shadows,
        nature::TreeLod::Silhouette => false,
    }
}

fn tree_detail(graphics: &Graphics) -> nature::TreeDetail {
    nature::TreeDetail { model: graphics.0.tree_detail, reduced: graphics.0.reduced_tree_detail }
}

fn cascade_config(shadow: crate::session::ShadowProfile) -> bevy::light::CascadeShadowConfig {
    CascadeShadowConfigBuilder { num_cascades: shadow.cascades, first_cascade_far_bound: shadow.first_far_m, maximum_distance: shadow.max_m, ..default() }
        .build()
}

/// Post-traitements du préréglage : halo des lumières (bloom), occlusion
/// ambiante, SMAA. Ajoutés ou retirés à chaud.
fn post_processing(commands: &mut Commands, camera: Entity, graphics: &Graphics) {
    let profile = graphics.0;
    let mut e = commands.entity(camera);
    if profile.bloom {
        e.insert(bevy::post_process::bloom::Bloom::NATURAL);
    } else {
        e.remove::<bevy::post_process::bloom::Bloom>();
    }
    if profile.ssao && !disabled("ao") {
        e.insert(bevy::pbr::ScreenSpaceAmbientOcclusion { quality_level: bevy::pbr::ScreenSpaceAmbientOcclusionQualityLevel::Medium, ..default() });
    } else {
        e.remove::<bevy::pbr::ScreenSpaceAmbientOcclusion>();
    }
    if profile.smaa {
        e.insert(bevy::anti_alias::smaa::Smaa::default());
    } else {
        e.remove::<bevy::anti_alias::smaa::Smaa>();
    }
}

fn msaa_of(graphics: &Graphics) -> Msaa {
    if disabled("msaa") {
        return Msaa::Off;
    }
    match graphics.0.msaa {
        0 | 1 => Msaa::Off,
        2 => Msaa::Sample2,
        _ => Msaa::Sample4,
    }
}

/// Réapplique le préréglage graphique à la scène en cours (changement de
/// réglage pendant la partie, ou fin de chargement).
#[allow(clippy::too_many_arguments)]
fn apply_graphics(
    mut commands: Commands,
    graphics: Res<Graphics>,
    mut lights: Query<(Entity, &mut DirectionalLight)>,
    mut cameras: Query<(Entity, &mut Msaa), With<Camera3d>>,
    mut terrains: ResMut<Assets<TerrainMaterial>>,
    trees: Query<(Entity, &TreeLevel)>,
    city_levels: Query<(Entity, &CityLevel)>,
    city: Option<ResMut<City>>,
    mut cars: ResMut<Cars>,
    mut crowd: ResMut<Crowd>,
) {
    let profile = graphics.0;
    cars.view.limit = profile.vehicles;
    cars.detail_m = profile.vehicle_detail_m;
    crowd.view.limit = profile.pedestrians;
    crowd.detail_m = profile.pedestrian_detail_m;
    if let Some(mut city) = city {
        city.lod_m = profile.building_detail_m;
    }
    for (entity, level) in &city_levels {
        commands.entity(entity).insert(city_lod_range(level.0, profile.building_detail_m));
    }
    for (entity, mut light) in &mut lights {
        light.shadow_maps_enabled = profile.shadows.is_some() && !disabled("ombres");
        if let Some(shadow) = profile.shadows {
            commands.entity(entity).insert(cascade_config(shadow));
        }
    }
    if let Some(shadow) = profile.shadows {
        commands.insert_resource(bevy::light::DirectionalLightShadowMap { size: shadow.map_size });
    }
    for (camera, mut msaa) in &mut cameras {
        *msaa = msaa_of(&graphics);
        post_processing(&mut commands, camera, &graphics);
    }
    for (_, material) in terrains.iter_mut() {
        material.extension.scales_b.z = profile.terrain_detail;
    }
    for (entity, level) in &trees {
        let mut e = commands.entity(entity);
        e.insert(tree_lod_range(level.0, tree_detail(&graphics)));
        if tree_casts_shadow(level.0, &graphics) {
            e.remove::<bevy::light::NotShadowCaster>();
        } else {
            e.insert(bevy::light::NotShadowCaster);
        }
    }
}

fn spawn_tree_entity(
    commands: &mut Commands,
    mesh: Handle<Mesh>,
    material: &Handle<TreeMaterial>,
    lod: nature::TreeLod,
    origin: Vec3,
    graphics: &Graphics,
) -> Entity {
    let mut entity = commands.spawn((
        Mesh3d(mesh),
        MeshMaterial3d(material.clone()),
        Transform::from_translation(origin),
        tree_lod_range(lod, tree_detail(graphics)),
        TreeLevel(lod),
    ));
    if !tree_casts_shadow(lod, graphics) {
        entity.insert(bevy::light::NotShadowCaster);
    }
    entity.id()
}

/// Toutes les forêts (décor et ville), par cellule.
///
/// Les silhouettes existent en permanence ; le modèle complet et le modèle
/// allégé sont construits quand la caméra s'approche et libérés quand elle
/// s'éloigne (`nature::streamed_lod_wanted`). Construire le modèle complet
/// partout saturait la mémoire.
#[derive(Resource)]
struct Forest {
    cells: Vec<ForestCell>,
    models: nature::TreeModels,
    material: Handle<TreeMaterial>,
}

struct ForestCell {
    /// Ville : chaque arbre garde sa tuile, pour céder la place aux bâtiments.
    spots: Vec<(nature::TreeSpot, Option<sim_core::TileId>)>,
    /// Carré d'une cellule de la ville (m) : les arbres des services s'y ajoutent.
    bounds: Option<[f32; 4]>,
    /// Arbres actuellement présents (décor : tous).
    current: Vec<nature::TreeSpot>,
    origin: [f32; 3],
    silhouette: Handle<Mesh>,
    /// Entité et mesh construits pour chaque niveau de `STREAMED_LODS`.
    streamed: [Option<(Entity, Handle<Mesh>)>; 2],
}

impl ForestCell {
    fn is_city(&self) -> bool {
        self.bounds.is_some()
    }
}

/// Caméra orbitale amortie et bornée.
#[derive(Component, Debug)]
pub(crate) struct OrbitCamera {
    pub(crate) focus: Vec3,
    yaw: f32,
    pitch: f32,
    pub(crate) distance: f32,
    /// Cibles : l'entrée modifie la cible, la caméra la rejoint en douceur.
    target_focus: Vec3,
    target_yaw: f32,
    target_pitch: f32,
    target_distance: f32,
    bounds: nature::CameraBounds,
    /// Hauteur du point visé au-dessus du sol, vue de près.
    aim_lift: f32,
    rig: crate::camera::Rig,
}

impl OrbitCamera {
    /// Glisse vers un point (alerte), en se rapprochant au besoin.
    pub(crate) fn glide_to(&mut self, focus: Vec3) {
        self.target_focus = focus;
        self.target_distance = self.target_distance.min(260.0);
    }

    /// Saut immédiat vers un point de vue (tour, tests scriptés).
    pub(crate) fn look_at(&mut self, focus: Vec3, yaw: f32, pitch: f32, distance: f32) {
        self.target_focus = focus;
        self.target_yaw = yaw;
        self.target_pitch = pitch;
        self.target_distance = distance;
        self.focus = focus;
        self.yaw = yaw;
        self.pitch = pitch;
        self.distance = distance;
        self.rig.jump();
    }
}

/// Circulation visible et ses entités.
#[derive(Resource, Default)]
struct Cars {
    view: vehicles::TrafficView,
    /// Distance du modèle complet (m).
    detail_m: f32,
    material: Handle<VehicleMaterial>,
    meshes: Vec<[Handle<Mesh>; vehicles::LOD_COUNT]>,
    beam_mesh: Handle<Mesh>,
    beam_material: Handle<StandardMaterial>,
    /// Entités réutilisées : véhicule, son faisceau, (modèle, niveau) affichés.
    pool: Vec<(Entity, Entity, (usize, usize))>,
}

/// Portée d'affichage des véhicules, en multiples de la distance du modèle
/// complet : fin du modèle allégé, fin de l'affichage.
const VEHICLE_RANGE: [f32; 2] = [3.0, 16.0];
/// Portée des faisceaux de phares (m).
const BEAM_RANGE_M: f32 = 600.0;

/// Tache des phares sur la chaussée : un trapèze devant la voiture et sa
/// texture (deux lobes qui s'estompent).
fn headlight_beam() -> (Mesh, Image) {
    const W: u32 = 64;
    const H: u32 = 128;
    let mut data = Vec::with_capacity((W * H * 4) as usize);
    for y in 0..H {
        // v = 0 : au pied de la voiture.
        let v = (y as f32 + 0.5) / H as f32;
        for x in 0..W {
            let u = (x as f32 + 0.5) / W as f32 * 2.0 - 1.0;
            let lobe = |c: f32| (-((u - c) / 0.42).powi(2)).exp();
            let along = (v / 0.12).min(1.0) * (1.0 - v).powf(1.6);
            let edge = (1.0 - u.abs()).clamp(0.0, 1.0).powf(0.8);
            let l = ((lobe(-0.28) + lobe(0.28)) * along * edge).min(1.0);
            data.extend([(l * 255.0) as u8; 3]);
            data.push(255);
        }
    }
    let mut image = Image::new(
        Extent3d { width: W, height: H, depth_or_array_layers: 1 },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::linear();
    let positions = vec![[0.9, 0.12, 2.0], [-0.9, 0.12, 2.0], [-3.2, 0.12, 19.0], [3.2, 0.12, 19.0]];
    let normals = vec![[0.0, 1.0, 0.0]; 4];
    let uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let beam = mesh(positions, normals, None, Some(uvs), vec![0, 1, 2, 0, 2, 3], RenderAssetUsages::RENDER_WORLD);
    (beam, image)
}

/// Fait rouler les véhicules et met à jour leurs entités.
#[allow(clippy::too_many_arguments)]
fn animate_traffic(
    mut commands: Commands,
    time: Res<Time>,
    sim: Res<Sim>,
    sky: Res<CurrentSky>,
    mut city: ResMut<City>,
    mut cars: ResMut<Cars>,
    mut crowd: ResMut<Crowd>,
    railway: Res<Railway>,
    subway: Res<Subway>,
    mut materials: ResMut<Assets<VehicleMaterial>>,
    camera: Query<&Transform, With<OrbitCamera>>,
    mut shown: Query<(&mut Transform, &mut Visibility, &mut Mesh3d, &mut bevy::mesh::MeshTag), Without<OrbitCamera>>,
    mut beams: Query<&mut Visibility, (With<HeadlightBeam>, Without<bevy::mesh::MeshTag>)>,
) {
    if cars.meshes.is_empty() {
        return;
    }
    if disabled("vehicules") {
        // Sans voitures, les feux tournent quand même (piétons, feux dessinés).
        let dt = time.delta_secs().min(0.1) * time_factor(&sim);
        cars.view.step_signals(dt, &mut crowd.view.crossings);
        return;
    }
    let cars = &mut *cars;
    if let Some(lanes) = city.lanes.take() {
        cars.view.set_network(lanes);
    }
    // Voies et trottoirs changent ensemble : les passages restent d'accord.
    if let Some(walks) = city.walks.take() {
        crowd.view.set_network(walks);
    }
    let crossings = if disabled("pietons") { &mut [][..] } else { &mut crowd.view.crossings[..] };
    let dt = time.delta_secs().min(0.1) * time_factor(&sim);
    // Passages à niveau fermés : à la suite des passages piétons.
    let mut closed = railway.closed_crossings(cars.view.network());
    closed.extend(city.closed_lifts(cars.view.network()));
    if closed.is_empty() {
        cars.view.step_with(&sim.world, hour_shown(&sim), dt, crossings);
    } else {
        let mut all = crossings.to_vec();
        all.extend(closed);
        cars.view.step_with(&sim.world, hour_shown(&sim), dt, &mut all);
        let n = crossings.len();
        crossings.clone_from_slice(&all[..n]);
    }
    let sky = &sky.0;
    if let Some(mut material) = materials.get_mut(&cars.material) {
        material.extension.lighting.x = sky.night;
        material.extension.horizon = Vec4::new(sky.horizon[0], sky.horizon[1], sky.horizon[2], 0.0);
        material.extension.zenith = Vec4::new(sky.zenith[0], sky.zenith[1], sky.zenith[2], 0.0);
    }
    let eye = camera.iter().next().map_or(Vec3::ZERO, |t| t.translation);
    let detail = cars.detail_m.max(20.0);
    // Une entité par caisse : les rames de tram en ont trois.
    let bodies: Vec<(usize, [f32; 3], vehicles::VehiclePose, bool)> = cars
        .view
        .vehicles()
        .iter()
        .flat_map(|v| {
            std::iter::once((v.model, v.paint, v.pose(cars.view.network()), true))
                .chain(v.sections().into_iter().map(|(model, pose)| (model, v.paint, pose, false)))
        })
        .chain(railway.trains.bodies().iter().map(|&(model, paint, pose)| (model, paint, pose, false)))
        .chain(subway.surface.iter().map(|&(model, paint, pose)| (model, paint, pose, false)))
        .collect();
    for (index, &(model, paint, pose, head)) in bodies.iter().enumerate() {
        let position = Vec3::from(pose.position);
        let distance = eye.distance(position);
        let lod = if distance < detail {
            0
        } else if distance < detail * VEHICLE_RANGE[0] {
            1
        } else {
            2
        };
        let visible = distance < detail * VEHICLE_RANGE[1];
        let z = Vec3::from(pose.direction);
        let x = Vec3::Y.cross(z).normalize_or(Vec3::X);
        let transform =
            Transform { translation: position, rotation: Quat::from_mat3(&Mat3::from_cols(x, z.cross(x), z)), scale: Vec3::splat(pose.scale.max(0.01)) };
        let tag = vehicles::instance_tag(model, paint, &pose);
        let beam_on = head && visible && sky.night > 0.25 && distance < BEAM_RANGE_M && pose.scale > 0.9;
        let show = |on: bool| if on { Visibility::Inherited } else { Visibility::Hidden };
        if index >= cars.pool.len() {
            let beam = commands
                .spawn((
                    Mesh3d(cars.beam_mesh.clone()),
                    MeshMaterial3d(cars.beam_material.clone()),
                    Transform::default(),
                    show(beam_on),
                    HeadlightBeam,
                    bevy::light::NotShadowCaster,
                    bevy::light::NotShadowReceiver,
                ))
                .id();
            let entity = commands
                .spawn((
                    Mesh3d(cars.meshes[model][lod].clone()),
                    MeshMaterial3d(cars.material.clone()),
                    bevy::mesh::MeshTag::new(tag),
                    transform,
                    show(visible),
                ))
                .add_child(beam)
                .id();
            cars.pool.push((entity, beam, (model, lod)));
            continue;
        }
        let (entity, beam, current) = &mut cars.pool[index];
        let Ok((mut t, mut visibility, mut mesh3d, mut mesh_tag)) = shown.get_mut(*entity) else { continue };
        visibility.set_if_neq(show(visible));
        if visible {
            *t = transform;
            mesh_tag.value = tag;
            if *current != (model, lod) {
                *current = (model, lod);
                mesh3d.0 = cars.meshes[model][lod].clone();
            }
        }
        if let Ok(mut v) = beams.get_mut(*beam) {
            v.set_if_neq(show(beam_on));
        }
    }
    for (entity, _, _) in &cars.pool[bodies.len().min(cars.pool.len())..] {
        if let Ok((_, mut visibility, _, _)) = shown.get_mut(*entity) {
            visibility.set_if_neq(Visibility::Hidden);
        }
    }
}

/// Piétons visibles et leurs entités.
#[derive(Resource, Default)]
struct Crowd {
    view: pedestrians::CrowdView,
    /// Distance du modèle complet (m).
    detail_m: f32,
    material: Handle<PersonMaterial>,
    meshes: Vec<[Handle<Mesh>; pedestrians::LOD_COUNT]>,
    /// Entités réutilisées : piéton, (modèle, niveau) affichés.
    pool: Vec<(Entity, (usize, usize))>,
}

/// Ce qui change chaque image chez un piéton affiché.
type ShownPerson = (&'static mut Transform, &'static mut Visibility, &'static mut Mesh3d, &'static mut bevy::mesh::MeshTag);

/// Portée d'affichage des piétons, en multiples de la distance du modèle
/// complet : fin du modèle allégé, fin de l'affichage.
const PERSON_RANGE: [f32; 2] = [3.0, 12.0];

/// Fait marcher les piétons et met à jour leurs entités.
#[allow(clippy::too_many_arguments)]
fn animate_crowd(
    mut commands: Commands,
    time: Res<Time>,
    sim: Res<Sim>,
    mut city: ResMut<City>,
    mut crowd: ResMut<Crowd>,
    cars: Res<Cars>,
    camera: Query<&Transform, With<OrbitCamera>>,
    mut shown: Query<ShownPerson, (With<Pedestrian>, Without<OrbitCamera>)>,
) {
    if disabled("pietons") || crowd.meshes.is_empty() {
        return;
    }
    let crowd = &mut *crowd;
    if let Some(walks) = city.walks.take() {
        crowd.view.set_network(walks);
    }
    let dt = time.delta_secs().min(0.1) * time_factor(&sim);
    crowd.view.step(&sim.world, hour_shown(&sim), dt);
    // Voyageurs aux arrêts : ils montent dans les bus aux portes ouvertes.
    let doors: Vec<pedestrians::OpenDoor> = cars.view.vehicles().iter().filter_map(vehicles::Vehicle::open_door).collect();
    crowd.view.step_riders(&sim.world, hour_shown(&sim), &doors, dt);
    let eye = camera.iter().next().map_or(Vec3::ZERO, |t| t.translation);
    let detail = crowd.detail_m.max(10.0);
    let figures: Vec<(usize, pedestrians::WalkerPose, u32)> = crowd
        .view
        .walkers()
        .iter()
        .map(|w| {
            let pose = crowd.view.pose(w);
            (w.model, pose, pedestrians::instance_tag(w, &pose))
        })
        .chain(crowd.view.riders().iter().map(|r| {
            let pose = crowd.view.rider_pose(r);
            (r.model, pose, pedestrians::rider_tag(r, &pose))
        }))
        .collect();
    for (index, &(model, pose, tag)) in figures.iter().enumerate() {
        let position = Vec3::from(pose.position);
        let distance = eye.distance(position);
        let lod = if distance < detail {
            0
        } else if distance < detail * PERSON_RANGE[0] {
            1
        } else {
            2
        };
        // Sur une travée levée (ou qui monte), personne : on ne marche
        // pas dans le vide.
        let lifted = city.lifts.iter().any(|l| l.raise > 0.0 && crate::lift::blocks(&l.span, pose.position, 0.0, 0.0, 0.5));
        let visible = distance < detail * PERSON_RANGE[1] && !lifted;
        let transform = Transform {
            translation: position,
            rotation: Quat::from_rotation_y(pose.direction[0].atan2(pose.direction[1])),
            scale: Vec3::splat(pose.scale.max(0.01)),
        };
        let visibility = if visible { Visibility::Inherited } else { Visibility::Hidden };
        if index >= crowd.pool.len() {
            let entity = commands
                .spawn((
                    Mesh3d(crowd.meshes[model][lod].clone()),
                    MeshMaterial3d(crowd.material.clone()),
                    bevy::mesh::MeshTag::new(tag),
                    transform,
                    visibility,
                    Pedestrian,
                ))
                .id();
            crowd.pool.push((entity, (model, lod)));
            continue;
        }
        let (entity, current) = &mut crowd.pool[index];
        let Ok((mut t, mut v, mut mesh3d, mut mesh_tag)) = shown.get_mut(*entity) else { continue };
        v.set_if_neq(visibility);
        if visible {
            *t = transform;
            mesh_tag.value = tag;
            if *current != (model, lod) {
                *current = (model, lod);
                mesh3d.0 = crowd.meshes[model][lod].clone();
            }
        }
    }
    for (entity, _) in &crowd.pool[figures.len().min(crowd.pool.len())..] {
        if let Ok((_, mut v, _, _)) = shown.get_mut(*entity) {
            v.set_if_neq(Visibility::Hidden);
        }
    }
}

/// Heure affichée (forcée par `CITYMAYOR_HOUR`).
fn hour_shown(sim: &Sim) -> f32 {
    std::env::var("CITYMAYOR_HOUR")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| crate::daylight::hour_of(sim.world.current_tick().raw(), sim.world.config().ticks_per_day))
}

/// Vitesse des habitants et véhicules selon celle du jeu.
fn time_factor(sim: &Sim) -> f32 {
    match sim.speed {
        0 => 0.0,
        1 => 1.0,
        2 => 2.0,
        _ => 4.0,
    }
}

/// Un piéton affiché.
#[derive(Component)]
struct Pedestrian;

/// Tache des phares d'un véhicule.
#[derive(Component)]
struct HeadlightBeam;

#[derive(Component)]
struct SkyDome;

fn mesh(
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    colors: Option<Vec<[f32; 4]>>,
    uvs: Option<Vec<[f32; 2]>>,
    indices: Vec<u32>,
    usage: RenderAssetUsages,
) -> Mesh {
    let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, usage);
    mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
    mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
    if let Some(colors) = colors {
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    }
    if let Some(uvs) = uvs {
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
    }
    mesh.insert_indices(Indices::U32(indices));
    mesh
}

/// Tableau de textures des six couches du sol.
fn terrain_layers() -> Image {
    const SOURCES: [&[u8]; nature::LAYER_COUNT] = [
        include_bytes!("../assets/textures/0_prairie.jpg"),
        include_bytes!("../assets/textures/1_herbe_seche.jpg"),
        include_bytes!("../assets/textures/2_sous_bois.jpg"),
        include_bytes!("../assets/textures/3_roche.jpg"),
        include_bytes!("../assets/textures/4_sable.jpg"),
        include_bytes!("../assets/textures/5_neige.jpg"),
        include_bytes!("../assets/textures/6_terre.jpg"),
        include_bytes!("../assets/textures/7_gravier.jpg"),
    ];
    texture_array("terrain_layers", &SOURCES, &nature::LAYER_NAMES)
}

/// Relief des couches du sol : données brutes, donc format linéaire.
fn terrain_relief_layers() -> Image {
    const SOURCES: [&[u8]; nature::LAYER_COUNT] = [
        include_bytes!("../assets/textures/relief/0_prairie.jpg"),
        include_bytes!("../assets/textures/relief/1_herbe_seche.jpg"),
        include_bytes!("../assets/textures/relief/2_sous_bois.jpg"),
        include_bytes!("../assets/textures/relief/3_roche.jpg"),
        include_bytes!("../assets/textures/relief/4_sable.jpg"),
        include_bytes!("../assets/textures/relief/5_neige.jpg"),
        include_bytes!("../assets/textures/relief/6_terre.jpg"),
        include_bytes!("../assets/textures/relief/7_gravier.jpg"),
    ];
    texture_array_as("terrain_relief", &SOURCES, &nature::LAYER_NAMES, TextureFormat::Rgba8Unorm)
}

/// Tableau de textures urbaines (façades, toits, voirie), rendues par
/// `tools/blender/make_buildings.py`.
fn urban_layers() -> Image {
    macro_rules! layers {
        ($($name:literal),* $(,)?) => {
            [$(include_bytes!(concat!("../assets/urban/", $name, ".jpg")).as_slice()),*]
        };
    }
    const SOURCES: [&[u8]; urban::LAYER_COUNT] = layers!(
        "00_brique_fenetres",
        "01_brique",
        "02_enduit_fenetres",
        "03_enduit",
        "04_bardage_fenetres",
        "05_bardage",
        "06_immeuble",
        "07_vitrine",
        "08_bureaux",
        "09_industrie",
        "10_tuiles",
        "11_ardoises",
        "12_toit_tole",
        "13_toit_plat",
        "14_asphalte",
        "15_marquage",
        "16_trottoir",
        "17_beton",
        "18_pelouse",
        "19_porte",
        "20_chemin",
        "21_chantier",
        "22_fleche",
        "23_glissiere",
        "24_balise",
        "25_palissade",
        "26_lampe",
        "27_villa",
        "28_panneaux_beton",
        "29_moderne",
        "30_panneaux",
        "31_feux",
        "32_brique_claire",
        "33_loft",
        "34_colombage",
        "35_pierre_taille",
        "36_mur_rideau",
        "37_lames",
        "38_beton_grille",
        "39_hotel",
        "40_vitrine_moderne",
        "41_vitrine_bois",
        "42_quai",
        "43_sandwich",
        "44_usine_brique",
        "45_enseignes",
        "46_solaire",
        "47_zinc",
        "48_bardeaux",
        "49_cedre",
        "50_pierre",
        "51_pictos_services",
    );
    texture_array("urban_layers", &SOURCES, &urban::LAYER_NAMES)
}

/// Détail des couches urbaines : R, G = normale (X à droite, Y en haut de
/// l'image), B = rugosité. Blender écrit ces valeurs encodées en sRGB : le
/// format sRGB les ramène en linéaire à l'échantillonnage.
fn urban_detail_layers() -> Image {
    macro_rules! layers {
        ($($name:literal),* $(,)?) => {
            [$(include_bytes!(concat!("../assets/urban/detail/", $name, ".jpg")).as_slice()),*]
        };
    }
    const SOURCES: [&[u8]; urban::LAYER_COUNT] = layers!(
        "00_brique_fenetres",
        "01_brique",
        "02_enduit_fenetres",
        "03_enduit",
        "04_bardage_fenetres",
        "05_bardage",
        "06_immeuble",
        "07_vitrine",
        "08_bureaux",
        "09_industrie",
        "10_tuiles",
        "11_ardoises",
        "12_toit_tole",
        "13_toit_plat",
        "14_asphalte",
        "15_marquage",
        "16_trottoir",
        "17_beton",
        "18_pelouse",
        "19_porte",
        "20_chemin",
        "21_chantier",
        "22_fleche",
        "23_glissiere",
        "24_balise",
        "25_palissade",
        "26_lampe",
        "27_villa",
        "28_panneaux_beton",
        "29_moderne",
        "30_panneaux",
        "31_feux",
        "32_brique_claire",
        "33_loft",
        "34_colombage",
        "35_pierre_taille",
        "36_mur_rideau",
        "37_lames",
        "38_beton_grille",
        "39_hotel",
        "40_vitrine_moderne",
        "41_vitrine_bois",
        "42_quai",
        "43_sandwich",
        "44_usine_brique",
        "45_enseignes",
        "46_solaire",
        "47_zinc",
        "48_bardeaux",
        "49_cedre",
        "50_pierre",
        "51_pictos_services",
    );
    texture_array("urban_detail", &SOURCES, &urban::LAYER_NAMES)
}

/// Couleur et masque des véhicules (`vehicles::VEHICLE_NAMES`).
fn vehicle_layers() -> (Image, Image) {
    macro_rules! layers {
        ($suffix:literal, $($name:literal),* $(,)?) => {
            [$(include_bytes!(concat!("../assets/vehicles/", $name, $suffix)).as_slice()),*]
        };
    }
    const COLORS: [&[u8]; vehicles::VEHICLE_NAMES.len()] = layers!(
        ".jpg",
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
    );
    const MASKS: [&[u8]; vehicles::VEHICLE_NAMES.len()] = layers!(
        "_masque.jpg",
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
    );
    (
        texture_array("vehicle_layers", &COLORS, &vehicles::VEHICLE_NAMES),
        texture_array_as("vehicle_masks", &MASKS, &vehicles::VEHICLE_NAMES, TextureFormat::Rgba8Unorm),
    )
}

/// Couleur et masque des habitants (`pedestrians::PERSON_NAMES`).
fn person_layers() -> (Image, Image) {
    macro_rules! layers {
        ($suffix:literal, $($name:literal),* $(,)?) => {
            [$(include_bytes!(concat!("../assets/people/", $name, $suffix)).as_slice()),*]
        };
    }
    const COLORS: [&[u8]; pedestrians::PERSON_NAMES.len()] = layers!(
        ".jpg",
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
    const MASKS: [&[u8]; pedestrians::PERSON_NAMES.len()] = layers!(
        "_masque.jpg",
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
    (
        texture_array("person_layers", &COLORS, &pedestrians::PERSON_NAMES),
        texture_array_as("person_masks", &MASKS, &pedestrians::PERSON_NAMES, TextureFormat::Rgba8Unorm),
    )
}

/// Texture d'os : une ligne par image de mouvement.
fn bone_texture() -> Image {
    let people = pedestrians::people();
    let mut image = Image::new(
        Extent3d { width: pedestrians::BONE_TEXELS as u32, height: people.rows() as u32, depth_or_array_layers: 1 },
        TextureDimension::D2,
        people.bones.iter().flatten().flat_map(|x| x.to_le_bytes()).collect(),
        TextureFormat::Rgba32Float,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::nearest();
    image
}

/// Tableau de textures JPEG carrées en couleur (sRGB).
fn texture_array(label: &'static str, sources: &[&[u8]], names: &[&str]) -> Image {
    texture_array_as(label, sources, names, TextureFormat::Rgba8UnormSrgb)
}

/// Tableau de textures JPEG 1024², mipmaps calculés au chargement. Avec un
/// format linéaire, les octets sont des données brutes.
fn texture_array_as(label: &'static str, sources: &[&[u8]], names: &[&str], format: TextureFormat) -> Image {
    let mut side = 0;
    let mut data = Vec::new();
    for (index, bytes) in sources.iter().enumerate() {
        let decoded =
            Image::from_buffer(bytes, ImageType::Extension("jpg"), CompressedImageFormats::NONE, true, ImageSampler::Default, RenderAssetUsages::RENDER_WORLD)
                .unwrap_or_else(|e| panic!("texture {} illisible : {e}", names[index]));
        if index == 0 {
            side = decoded.width();
        }
        let rgba = decoded.convert(TextureFormat::Rgba8UnormSrgb).expect("conversion RGBA8");
        let mut level = rgba.data.expect("pixels");
        assert_eq!(level.len(), (side * side * 4) as usize, "{} : les couches doivent avoir la même taille, carrée", names[index]);
        let mut size = side;
        data.extend_from_slice(&level);
        while size > 1 {
            level = downsample(&level, size);
            size /= 2;
            data.extend_from_slice(&level);
        }
    }

    Image {
        data: Some(data),
        texture_descriptor: TextureDescriptor {
            label: Some(label),
            size: Extent3d { width: side, height: side, depth_or_array_layers: sources.len() as u32 },
            mip_level_count: side.ilog2() + 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        },
        texture_view_descriptor: Some(TextureViewDescriptor { dimension: Some(TextureViewDimension::D2Array), ..default() }),
        sampler: ImageSampler::Descriptor(ImageSamplerDescriptor {
            address_mode_u: ImageAddressMode::Repeat,
            address_mode_v: ImageAddressMode::Repeat,
            address_mode_w: ImageAddressMode::Repeat,
            mag_filter: ImageFilterMode::Linear,
            min_filter: ImageFilterMode::Linear,
            mipmap_filter: ImageFilterMode::Linear,
            anisotropy_clamp: 16,
            ..default()
        }),
        asset_usage: RenderAssetUsages::RENDER_WORLD,
        ..default()
    }
}

/// Atlas des arbres avec mipmaps qui préservent la couverture du feuillage
/// (`nature::coverage_preserving_mips`) : sans elles, les arbres lointains
/// deviendraient transparents.
fn tree_atlas() -> Image {
    let decoded = Image::from_buffer(
        nature::TREE_ATLAS_PNG,
        ImageType::Extension("png"),
        CompressedImageFormats::NONE,
        true,
        ImageSampler::Default,
        RenderAssetUsages::RENDER_WORLD,
    )
    .expect("atlas des arbres illisible");
    let size = decoded.width();
    let rgba = decoded.convert(TextureFormat::Rgba8UnormSrgb).expect("conversion RGBA8");
    let levels = nature::coverage_preserving_mips(rgba.data.as_deref().expect("pixels"), size, nature::TREE_ATLAS_CELL, nature::TREE_ALPHA_CUTOFF);
    let mip_level_count = levels.len() as u32;
    Image {
        data: Some(levels.concat()),
        texture_descriptor: TextureDescriptor {
            label: Some("tree_atlas"),
            size: Extent3d { width: size, height: size, depth_or_array_layers: 1 },
            mip_level_count,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8UnormSrgb,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
        },
        sampler: ImageSampler::Descriptor(ImageSamplerDescriptor {
            mag_filter: ImageFilterMode::Linear,
            min_filter: ImageFilterMode::Linear,
            mipmap_filter: ImageFilterMode::Linear,
            anisotropy_clamp: 8,
            ..default()
        }),
        asset_usage: RenderAssetUsages::RENDER_WORLD,
        ..default()
    }
}

/// Réduction 2×2 (boîte) d'une image RGBA8 carrée.
fn downsample(pixels: &[u8], size: u32) -> Vec<u8> {
    let half = (size / 2).max(1);
    let mut out = vec![0u8; (half * half * 4) as usize];
    for y in 0..half {
        for x in 0..half {
            for c in 0..4 {
                let at = |dx: u32, dy: u32| u32::from(pixels[(((y * 2 + dy) * size + x * 2 + dx) * 4 + c) as usize]);
                let sum = at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1);
                out[((y * half + x) * 4 + c) as usize] = ((sum + 2) / 4) as u8;
            }
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut terrain_materials: ResMut<Assets<TerrainMaterial>>,
    mut water_materials: ResMut<Assets<WaterMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut urban_materials: ResMut<Assets<UrbanMaterial>>,
    sim: Res<Sim>,
    mut handles: ResMut<Handles>,
    mut city: ResMut<City>,
    graphics: Res<Graphics>,
    mut tree_materials: ResMut<Assets<TreeMaterial>>,
    mut vehicle_materials: ResMut<Assets<VehicleMaterial>>,
    mut person_materials: ResMut<Assets<PersonMaterial>>,
) {
    // Un seul passage, à la fin de l'écran de chargement.
    commands.remove_resource::<screens::BuildScene>();
    commands.insert_resource(ClearColor(srgb(nature::HORIZON_COLOR)));
    let world = &sim.world;
    let static_usage = RenderAssetUsages::RENDER_WORLD;

    // --- sol : relief généré, texturé, jusqu'à l'horizon
    let s = nature::LAYER_SCALE_M;
    let terrain_mat = terrain_materials.add(TerrainMaterial {
        base: StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 0.92, ..default() },
        extension: TerrainExtension {
            layers: images.add(terrain_layers()),
            scales_a: Vec4::new(s[0], s[1], s[2], s[3]),
            // z : détail du sol selon le préréglage (`terrain.wesl`).
            scales_b: Vec4::new(s[4], s[5], graphics.0.terrain_detail, 0.0),
            scales_c: Vec4::new(s[6], s[7], 0.0, 0.0),
            season: Vec4::ZERO,
            biome: Vec3::from(nature::Biome::of(world).tint).extend(0.0),
            relief: images.add(terrain_relief_layers()),
        },
    });
    let mut ground = Ground {
        material: terrain_mat.clone(),
        chunks: Vec::new(),
        signature: ground_signature(world),
        trenches: crate::roads::railway::metro_trenches(world),
        strips: scene::roads(world),
        terrain_revision: world.terrain_revision(),
        heights: world.terrain().heights().as_slice().to_vec(),
        paint_revision: world.paint_revision(),
        paint: world.paint().as_slice().to_vec(),
    };
    if !disabled("sol") {
        let carve = ground_carve(world, &ground.strips);
        ground.spawn(world, &carve, &mut commands, &mut meshes, &|_| true);
    }
    commands.insert_resource(ground);

    // --- eau : un plan au niveau de la mer ; le relief dessine fleuve et lacs
    let (water_positions, water_indices) = nature::water_plane(world, 96);
    let water_normals = vec![[0.0, 1.0, 0.0]; water_positions.len()];
    let water_mat = water_materials.add(WaterMaterial {
        base: StandardMaterial {
            base_color: Color::srgba(0.04, 0.16, 0.21, 0.9),
            perceptual_roughness: 0.06,
            reflectance: 0.6,
            alpha_mode: AlphaMode::Blend,
            ..default()
        },
        extension: WaterExtension {
            waves: Vec4::new(0.16, 1.0, 450.0, 0.0),
            horizon: Vec4::ZERO,
            zenith: Vec4::ZERO,
            sun: Vec4::new(0.0, 1.0, 0.0, SKY_REFLECTION_SCALE),
        },
    });
    handles.water = water_mat.clone();
    let concrete = materials.add(StandardMaterial {
        base_color: Color::srgb(0.62, 0.61, 0.58),
        perceptual_roughness: 0.9,
        cull_mode: None,
        double_sided: true,
        ..default()
    });
    let rivers = Rivers::new(world, water_mat.clone(), concrete, &mut commands, &mut meshes);
    commands.insert_resource(rivers);
    if !disabled("eau") {
        commands.spawn((
            Mesh3d(meshes.add(mesh(water_positions, water_normals, None, None, water_indices, static_usage))),
            MeshMaterial3d(water_mat),
            Transform::default(),
            bevy::light::NotShadowCaster,
        ));
    }

    // --- la ville (reconstruite par morceaux quand elle change)
    handles.urban = urban_materials.add(UrbanMaterial {
        base: StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 0.8, reflectance: 0.3, ..default() },
        extension: UrbanExtension {
            layers: images.add(urban_layers()),
            lighting: Vec4::new(0.0, 0.0, NIGHT_LIGHT_SCALE, 0.0),
            season: Vec4::ZERO,
            detail: images.add(urban_detail_layers()),
        },
    });
    handles.roads = meshes.add(urban_mesh(urban::UrbanMesh::default(), RenderAssetUsages::default()));
    commands.spawn((Mesh3d(handles.roads.clone()), MeshMaterial3d(handles.urban.clone()), Transform::default()));
    city.lod_m = graphics.0.building_detail_m;
    city.refresh(world, &mut commands, &mut meshes, &handles);

    // --- véhicules : un maillage par modèle et par niveau, un matériau commun
    let (layers, masks) = vehicle_layers();
    let mut cars = Cars::default();
    cars.view.limit = graphics.0.vehicles;
    cars.material = vehicle_materials.add(VehicleMaterial {
        base: StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 0.4, ..default() },
        extension: VehicleExtension {
            layers: images.add(layers),
            lighting: Vec4::new(0.0, NIGHT_LIGHT_SCALE, 0.0, 0.0),
            horizon: Vec4::ZERO,
            zenith: Vec4::ZERO,
            masks: images.add(masks),
        },
    });
    cars.meshes = vehicles::fleet()
        .iter()
        .map(|m| m.lods.clone().map(|l| meshes.add(mesh(l.positions, l.normals, Some(l.hubs), Some(l.uvs), l.indices, static_usage))))
        .collect();
    let (beam_mesh, beam_image) = headlight_beam();
    cars.beam_mesh = meshes.add(beam_mesh);
    cars.beam_material = materials.add(StandardMaterial {
        base_color: Color::srgb(0.42, 0.38, 0.3),
        base_color_texture: Some(images.add(beam_image)),
        alpha_mode: AlphaMode::Add,
        unlit: true,
        fog_enabled: false,
        depth_bias: 60.0,
        ..default()
    });
    commands.insert_resource(cars);

    // --- habitants : même principe, squelette posé par le shader
    let (layers, masks) = person_layers();
    let mut crowd = Crowd::default();
    crowd.view.limit = graphics.0.pedestrians;
    crowd.detail_m = graphics.0.pedestrian_detail_m;
    crowd.material = person_materials.add(PersonMaterial {
        base: StandardMaterial {
            base_color: Color::WHITE,
            perceptual_roughness: 0.85,
            // Mèches découpées ; les ombres ont alors accès à la texture d'os.
            alpha_mode: AlphaMode::Mask(0.5),
            cull_mode: None,
            double_sided: true,
            ..default()
        },
        extension: PersonExtension {
            layers: images.add(layers),
            shade: pedestrians::SHADES.map(|[top, hair]| Vec4::new(top, hair, 0.0, 0.0)),
            tops: pedestrians::TOP_TINTS.map(|c| Vec3::from(c).extend(0.0)),
            hairs: pedestrians::HAIR_TINTS.map(|c| Vec3::from(c).extend(0.0)),
            coats: pedestrians::COAT_TINTS.map(|c| Vec3::from(c).extend(0.0)),
            masks: images.add(masks),
            bones: images.add(bone_texture()),
        },
    });
    crowd.meshes = pedestrians::people()
        .models
        .iter()
        .map(|m| m.lods.clone().map(|l| meshes.add(mesh(l.positions, l.normals, Some(l.weights), Some(l.uvs), l.indices, static_usage))))
        .collect();
    commands.insert_resource(crowd);

    // --- forêts du décor (une entité par cellule de 1 km : culling)
    // Arbres : un seul matériau, l'atlas (cartes de feuillage, écorces,
    // imposteurs) détouré par son alpha. Pas de « double_sided » : les deux
    // faces d'une carte gardent la même normale de canopée.
    let tree_mat = tree_materials.add(TreeMaterial {
        extension: TreeExtension { season: Vec4::ZERO },
        base: StandardMaterial {
            base_color: Color::WHITE,
            base_color_texture: Some(images.add(tree_atlas())),
            alpha_mode: AlphaMode::Mask(nature::TREE_ALPHA_CUTOFF),
            cull_mode: None,
            double_sided: false,
            perceptual_roughness: 0.85,
            reflectance: 0.2,
            ..default()
        },
    });
    // Forêts : silhouettes permanentes ici ; modèle complet et allégé à la
    // demande (`stream_forest`). Les trois niveaux d'une cellule partagent
    // la même origine, pour des fondus (`VisibilityRange`) exacts.
    let models = nature::TreeModels::embedded();
    let mut forest = Forest { cells: Vec::new(), models, material: tree_mat.clone() };
    type Spots = Vec<(nature::TreeSpot, Option<sim_core::TileId>)>;
    let mut cells: Vec<(Spots, Option<[f32; 4]>)> = Vec::new();
    if !disabled("arbres") {
        cells.extend(nature::decor_tree_cells(world, 500.0).into_iter().map(|c| (c.into_iter().map(|s| (s, None)).collect(), None)));
    }
    // Zone jouable : arbres naturels + alignements le long des rues, rangés
    // dans les mêmes cellules de 256 m.
    let mut play_cells = nature::play_area_tree_cells(world, 256.0);
    let columns = (nature::play_size_m(world).0 / 256.0).ceil() as usize;
    for (spot, tile) in urban::street_tree_spots(world, &scene::roads(world)) {
        let index = (spot.base[2] / 256.0) as usize * columns + (spot.base[0] / 256.0) as usize;
        if let Some(cell) = play_cells.get_mut(index) {
            cell.push((spot, tile));
        }
    }
    cells.extend(play_cells.into_iter().enumerate().map(|(i, c)| {
        let (x, z) = ((i % columns) as f32 * 256.0, (i / columns) as f32 * 256.0);
        (c.into_iter().map(|(s, t)| (s, Some(t))).collect(), Some([x, z, x + 256.0, z + 256.0]))
    }));
    for (spots, bounds) in cells {
        let all: Vec<_> = spots.iter().map(|(s, _)| *s).collect();
        let in_city = bounds.is_some();
        let origin = match bounds {
            // Cellule de ville encore nue : son centre.
            Some(b) if all.is_empty() => [b[0] + 128.0, 0.0, b[1] + 128.0],
            _ => nature::spots_center(&all),
        };
        let current = if let Some(b) = bounds { city_spots(world, &city.roads, &spots, b) } else { all };
        let chunk = nature::build_trees(&current, nature::TreeLod::Silhouette, &forest.models, origin);
        // Ville : mesh modifiable (la ville empiète) ; décor : GPU seulement.
        let silhouette = meshes.add(if in_city { tree_mesh(chunk) } else { static_tree_mesh(chunk) });
        spawn_tree_entity(&mut commands, silhouette.clone(), &tree_mat, nature::TreeLod::Silhouette, Vec3::from(origin), &graphics);
        forest.cells.push(ForestCell { spots, bounds, current, origin, silhouette, streamed: [None, None] });
    }
    commands.insert_resource(forest);

    // --- ciel : dôme dégradé qui suit la caméra, hors brouillard
    let (sky_positions, sky_colors, sky_indices) = nature::sky_dome(24, 48);
    let sky_normals = sky_positions.iter().map(|p| [-p[0], -p[1], -p[2]]).collect();
    commands.spawn((
        // Modifiable : ses couleurs suivent l'heure (`day_night`).
        Mesh3d({
            handles.sky = meshes.add(mesh(sky_positions, sky_normals, Some(sky_colors), None, sky_indices, RenderAssetUsages::default()));
            handles.sky.clone()
        }),
        MeshMaterial3d(materials.add(StandardMaterial { base_color: Color::WHITE, unlit: true, fog_enabled: false, cull_mode: None, ..default() })),
        Transform::from_scale(Vec3::splat(nature::SKY_RADIUS_M)),
        bevy::light::NotShadowCaster,
        bevy::light::NotShadowReceiver,
        SkyDome,
    ));

    // --- soleil : assez bas pour sculpter le relief, ombres en cascade
    commands.spawn((
        DirectionalLight {
            illuminance: 9_600.0,
            color: Color::srgb(1.0, 0.96, 0.88),
            shadow_maps_enabled: graphics.0.shadows.is_some() && !disabled("ombres"),
            ..default()
        },
        Transform::from_xyz(-0.55, 0.62, 0.45).looking_at(Vec3::ZERO, Vec3::Y),
        cascade_config(graphics.0.shadows.unwrap_or(crate::session::ShadowProfile { cascades: 1, first_far_m: 100.0, max_m: 200.0, map_size: 512 })),
    ));
    if let Some(shadow) = graphics.0.shadows {
        commands.insert_resource(bevy::light::DirectionalLightShadowMap { size: shadow.map_size });
    }
    commands.insert_resource(GlobalAmbientLight { color: srgb(nature::HORIZON_COLOR), brightness: 950.0, affects_lightmapped_meshes: false });

    // --- caméra
    let bounds = nature::camera_bounds(world);
    let center = scene::start_focus(world);
    let focus = Vec3::new(center[0], nature::ground_altitude_m(world, center[0], center[2]), center[2]);
    // Carte vierge : on démarre près de la route d'entrée, assez bas pour
    // construire ; ville existante : vue d'ensemble.
    let (pitch, distance) = if world.buildings().live_count() == 0 { (0.62, 420.0) } else { (0.42, 1_500.0) };
    let orbit = OrbitCamera {
        focus,
        yaw: 0.8,
        pitch,
        distance,
        target_focus: focus,
        target_yaw: 0.8,
        target_pitch: pitch,
        target_distance: distance,
        bounds,
        aim_lift: 0.0,
        rig: crate::camera::Rig::default(),
    };
    let transform = Transform::from_translation(orbit.wanted_eye(focus)).looking_at(focus, Vec3::Y);
    commands.spawn((
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection { fov: nature::CAMERA_FOV, near: 1.0, far: nature::SKY_RADIUS_M * 1.5, ..default() }),
        transform,
        DistanceFog {
            color: srgb(nature::HORIZON_COLOR),
            directional_light_color: Color::srgba(1.0, 0.92, 0.75, 0.45),
            directional_light_exponent: 24.0,
            falloff: FogFalloff::from_visibility_colors(nature::FOG_VISIBILITY_M, Color::srgb(0.55, 0.62, 0.72), srgb(nature::HORIZON_COLOR)),
        },
        orbit,
        msaa_of(&graphics),
        color_grading(),
        // Pré-passe de profondeur : les shaders coûteux (sol à six couches,
        // eau, feuillage) ne tournent qu'une fois par pixel visible.
        // Mesuré : +30 % d'images/s en Bas, +55 % en Haut sur puce intégrée.
    ));
    if !disabled("prepasse") {
        commands.queue(|world: &mut bevy::ecs::world::World| {
            let mut cameras = world.query_filtered::<Entity, With<Camera3d>>();
            let found: Vec<Entity> = cameras.iter(world).collect();
            for camera in found {
                world.entity_mut(camera).insert(bevy::core_pipeline::prepass::DepthPrepass);
            }
        });
    }
}

/// Étalonnage : un peu plus de relief et de couleur dans les tons moyens
/// (le mappage des tons fait pâlir façades et pelouses), ombres un peu plus
/// denses ; les hautes lumières restent telles quelles (ciel, eau).
fn color_grading() -> bevy::render::view::ColorGrading {
    use bevy::render::view::{ColorGrading, ColorGradingSection};
    ColorGrading {
        shadows: ColorGradingSection { saturation: 1.05, contrast: 1.04, ..default() },
        midtones: ColorGradingSection { saturation: 1.12, contrast: 1.06, ..default() },
        highlights: ColorGradingSection { saturation: 1.02, ..default() },
        ..default()
    }
}

/// Avance la simulation au rythme choisi et publie les événements notables
/// dans le fil d'actualité (textes traduits).
fn step_simulation(time: Res<Time>, mut sim: ResMut<Sim>, texts: Res<Texts>, mut feed: ResMut<hud::Feed>, mut banner: ResMut<hud::MilestoneBanner>) {
    // `CITYMAYOR_SITES` : les chantiers photographiés restent à leur stade.
    static FROZEN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *FROZEN.get_or_init(|| std::env::var_os("CITYMAYOR_SITES").is_some()) {
        return;
    }
    let factor = match sim.speed {
        0 => 0,
        1 => 1,
        2 => 2,
        _ => 4,
    };
    let batch = sim.clock.advance(time.delta() * factor);
    let mut timer = Lap::new();
    for _ in 0..batch.ticks {
        let report = sim.world.tick();
        timer.lap("tick");
        timer.report_as("simulation");
        let month = sim.world.snapshot().month;
        for event in &report.events {
            use sim_core::SimEvent as E;
            let notable = matches!(
                event,
                E::CommandRejected { .. }
                    | E::RoadsOpened { .. }
                    | E::RoundaboutBuilt { .. }
                    | E::TerrainChanged { .. }
                    | E::LandBought { .. }
                    | E::SeasonChanged { .. }
                    | E::FloodAnnounced { .. }
                    | E::FloodStarted
                    | E::FloodEnded
                    | E::FloodDamage { .. }
                    | E::DamBuilt { .. }
                    | E::DamRemoved
                    | E::PowerLineBuilt { .. }
                    | E::PowerLineRemoved
                    | E::ServiceBuilt { .. }
                    | E::ServiceRemoved { .. }
                    | E::ModuleBuilt { .. }
                    | E::ModuleRemoved { .. }
                    | E::Undone { .. }
                    | E::BudgetSettled { .. }
                    | E::RoadsRemoved { .. }
                    | E::RoadReplaced { .. }
                    | E::MilestoneReached { .. }
            );
            if let E::MilestoneReached { milestone, reward_cents } = event {
                banner.show(*milestone, *reward_cents);
            }
            if notable {
                if let Some(message) = city_ui::text::event(&texts, event, month as u32) {
                    feed.push(message, matches!(event, E::CommandRejected { .. }));
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn camera_controls(
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    time: Res<Time>,
    sim: Res<Sim>,
    tour: Res<Tour>,
    tools: Res<hud::Tools>,
    over_hud: Res<hud::PointerOverHud>,
    city: Res<City>,
    mut query: Query<(&mut Transform, &mut OrbitCamera)>,
) {
    let dt = time.delta_secs().min(0.1);
    for (mut transform, mut camera) in &mut query {
        if !tour.active {
            let rotate = 1.6 * dt;
            let pan = camera.target_distance.max(20.0) * 0.9 * dt;
            if keys.pressed(KeyCode::KeyQ) {
                camera.target_yaw += rotate;
            }
            if keys.pressed(KeyCode::KeyE) {
                camera.target_yaw -= rotate;
            }
            if keys.pressed(KeyCode::KeyT) {
                camera.target_pitch += rotate;
            }
            if keys.pressed(KeyCode::KeyG) {
                camera.target_pitch -= rotate;
            }
            let mut zoom = 1.0;
            if keys.any_pressed([KeyCode::KeyR, KeyCode::KeyZ, KeyCode::Equal]) && !keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]) {
                zoom *= 1.0 - 1.6 * dt;
            }
            if keys.any_pressed([KeyCode::KeyF, KeyCode::KeyX, KeyCode::Minus]) {
                zoom *= 1.0 + 1.6 * dt;
            }
            // Molette : un cran = 12 % (pas au-dessus des panneaux).
            if !over_hud.0 {
                zoom *= 0.88f32.powf(scroll.delta.y);
            }
            camera.target_distance *= zoom;

            let forward = Vec3::new(-camera.target_yaw.sin(), 0.0, -camera.target_yaw.cos());
            let right = Vec3::new(-forward.z, 0.0, forward.x);
            let mut shift = Vec3::ZERO;
            if keys.pressed(KeyCode::KeyW) || keys.pressed(KeyCode::ArrowUp) {
                shift += forward;
            }
            if keys.pressed(KeyCode::KeyS) || keys.pressed(KeyCode::ArrowDown) {
                shift -= forward;
            }
            if keys.pressed(KeyCode::KeyD) || keys.pressed(KeyCode::ArrowRight) {
                shift += right;
            }
            if keys.pressed(KeyCode::KeyA) || keys.pressed(KeyCode::ArrowLeft) {
                shift -= right;
            }
            camera.target_focus += shift * pan;

            let delta = motion.delta;
            if buttons.pressed(MouseButton::Right) {
                camera.target_yaw -= delta.x * 0.005;
                camera.target_pitch += delta.y * 0.004;
            }
            // Clic gauche : aux outils, sauf sans outil (il déplace alors la vue).
            let left_pans = tools.controller.tool == city_ui::tools::Tool::Select && !over_hud.0;
            if buttons.pressed(MouseButton::Middle) || (left_pans && buttons.pressed(MouseButton::Left)) {
                // Glisser = attraper le sol : le déplacement suit la souris,
                // proportionnel à la distance.
                let scale = camera.target_distance * 0.0016;
                camera.target_focus += (-right * delta.x + forward * delta.y) * scale;
            }
        }

        // Bornes : on ne quitte pas sa ville.
        let b = camera.bounds;
        camera.target_pitch = camera.target_pitch.clamp(b.min_pitch, b.max_pitch);
        camera.target_distance = camera.target_distance.clamp(b.min_distance, b.max_distance);
        let (fx, fz) = b.clamp_focus(camera.target_focus.x, camera.target_focus.z);
        camera.target_focus = Vec3::new(fx, nature::surface_altitude_m(&sim.world, fx, fz), fz);

        // Amortissement exponentiel, indépendant du framerate.
        let k = 1.0 - (-10.0 * dt).exp();
        let target = (camera.target_focus, camera.target_yaw, camera.target_pitch, camera.target_distance);
        camera.focus = camera.focus.lerp(target.0, k);
        camera.yaw += (target.1 - camera.yaw) * k;
        camera.pitch += (target.2 - camera.pitch) * k;
        camera.distance += (target.3 - camera.distance) * k;
        // Près du sol, on vise à hauteur d'homme ; au-dessus d'un bâtiment,
        // son toit (sinon l'œil, retenu par le toit, ne verrait que lui).
        let camera = &mut *camera;
        let (fx, fz) = (camera.focus.x, camera.focus.z);
        let near = 1.0 - smoothstep(40.0, 160.0, camera.distance);
        let roof = city.solids.top(fx, fz, 0.0) - nature::surface_altitude_m(&sim.world, fx, fz);
        let lift = near * roof.max(1.6);
        camera.aim_lift = if tour.active { near * 1.6 } else { camera.aim_lift + (lift - camera.aim_lift) * (1.0 - (-5.0 * dt).exp()) };
        let aim = camera.focus + Vec3::Y * camera.aim_lift;
        let clearance = camera.bounds.ground_clearance;
        let ground = |x: f32, z: f32| nature::surface_altitude_m(&sim.world, x, z) + clearance;
        let eye = Vec3::from(camera.rig.advance(aim.into(), camera.wanted_eye(aim).into(), &city.solids, ground, dt));
        *transform = Transform::from_translation(eye).looking_to(camera.gaze(eye, aim), Vec3::Y);
    }
}

fn smoothstep(a: f32, b: f32, v: f32) -> f32 {
    let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl OrbitCamera {
    /// Œil sur l'orbite, sans obstacle.
    fn wanted_eye(&self, aim: Vec3) -> Vec3 {
        let horizontal = self.distance * self.pitch.cos();
        aim + Vec3::new(horizontal * self.yaw.sin(), self.distance * self.pitch.sin(), horizontal * self.yaw.cos())
    }

    /// Direction du regard vers le point visé. Retenu par un mur, l'œil peut
    /// se trouver à l'aplomb du point visé ou l'avoir dépassé : le regard
    /// garde alors le cap de l'orbite au lieu de pivoter.
    fn gaze(&self, eye: Vec3, aim: Vec3) -> Vec3 {
        let to = aim - eye;
        let flat = Vec3::new(to.x, 0.0, to.z);
        let heading = Vec3::new(-self.yaw.sin(), 0.0, -self.yaw.cos());
        let ahead = flat.dot(heading);
        // L'orbite libre (cos 1,45 ≈ 0,12) vise exactement le point.
        let sure = smoothstep(0.3, 0.9, ahead / flat.length().max(1e-3)) * smoothstep(0.02, 0.11, ahead / to.length().max(1e-3));
        // Sinon, jamais tout à fait à la verticale.
        let forward = flat * sure + heading * (1.0 - sure) * (0.1 * to.length()).max(0.5);
        Vec3::new(forward.x, to.y, forward.z)
    }
}

/// Le brouillard s'éclaircit quand la caméra plonge (voir `fog_visibility_m`).
fn adapt_fog(sky: Res<CurrentSky>, mut cameras: Query<(&OrbitCamera, &mut DistanceFog)>) {
    let sky = &sky.0;
    // Le brouillard prend la couleur de l'horizon de l'heure : il efface le
    // bord du monde de jour comme de nuit.
    let extinction = [sky.fog[0] * 0.75, sky.fog[1] * 0.78, sky.fog[2] * 0.82];
    for (camera, mut fog) in &mut cameras {
        fog.color = srgb(sky.fog);
        fog.directional_light_color = Color::srgba(sky.light_color[0], sky.light_color[1] * 0.92, sky.light_color[2] * 0.8, 0.45 * (1.0 - sky.night));
        fog.falloff = FogFalloff::from_visibility_colors(nature::fog_visibility_m(camera.pitch, nature::CAMERA_FOV), srgb(extinction), srgb(sky.fog));
    }
}

/// Ambiance de l'instant (cycle jour/nuit).
#[derive(Resource, Clone, Copy, Debug)]
pub(crate) struct CurrentSky(pub(crate) crate::daylight::Sky);

impl Default for CurrentSky {
    fn default() -> Self {
        Self(crate::daylight::sky_at(crate::daylight::FIXED_HOUR))
    }
}

/// Le cycle jour/nuit est-il actif (réglage du joueur) ?
#[derive(Resource, Clone, Copy, Debug)]
pub(crate) struct DayNightEnabled(pub(crate) bool);

/// Cycle jour/nuit : l'heure du jeu fixe la lumière principale, l'ambiance,
/// le ciel, l'eau et l'allumage des lumières de la ville.
#[allow(clippy::too_many_arguments)]
/// Les feux dessinés suivent l'horloge de la circulation (temps de jeu),
/// lue après son pas de l'image : ce qu'on voit est ce que respectent les
/// voitures, même quand une phase change pendant l'image.
fn signal_clock(cars: Res<Cars>, handles: Res<Handles>, mut urban: ResMut<Assets<UrbanMaterial>>) {
    if let Some(mut material) = urban.get_mut(&handles.urban) {
        material.extension.lighting.y = cars.view.clock();
    }
}

#[allow(clippy::too_many_arguments)]
fn day_night(
    time: Res<Time>,
    sim: Res<Sim>,
    enabled: Res<DayNightEnabled>,
    handles: Res<Handles>,
    mut current: ResMut<CurrentSky>,
    mut lights: Query<(&mut DirectionalLight, &mut Transform)>,
    mut ambient: ResMut<GlobalAmbientLight>,
    mut clear: ResMut<ClearColor>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut urban: ResMut<Assets<UrbanMaterial>>,
    mut water: ResMut<Assets<WaterMaterial>>,
    mut sky_timer: Local<f32>,
) {
    let config = sim.world.config();
    // `CITYMAYOR_HOUR=21` fige l'heure (vérification visuelle).
    let forced: Option<f32> = std::env::var("CITYMAYOR_HOUR").ok().and_then(|v| v.parse().ok());
    let hour = if let Some(h) = forced {
        h
    } else if enabled.0 {
        crate::daylight::hour_of(sim.world.current_tick().raw(), config.ticks_per_day)
    } else {
        crate::daylight::FIXED_HOUR
    };
    let sky = crate::daylight::sky_at(hour);
    current.0 = sky;
    for (mut light, mut transform) in &mut lights {
        light.illuminance = sky.light_lux;
        light.color = srgb(sky.light_color);
        *transform = Transform::from_translation(Vec3::from(sky.light_dir)).looking_at(Vec3::ZERO, Vec3::Y);
    }
    ambient.color = srgb(sky.ambient_color);
    ambient.brightness = sky.ambient_brightness;
    clear.0 = srgb(sky.horizon);
    // Coupole : couleurs recalculées dix fois par seconde (1 200 sommets).
    *sky_timer += time.delta_secs();
    if *sky_timer > 0.1 {
        *sky_timer = 0.0;
        if let Some(mut dome) = meshes.get_mut(&handles.sky) {
            let colors: Option<Vec<[f32; 4]>> = dome.attribute(Mesh::ATTRIBUTE_POSITION).and_then(|a| a.as_float3()).map(|positions| {
                positions
                    .iter()
                    .map(|p| {
                        let c = crate::daylight::sky_color(&sky, *p);
                        [c[0], c[1], c[2], 1.0]
                    })
                    .collect()
            });
            if let Some(colors) = colors {
                dome.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
            }
        }
    }
    if let Some(mut material) = urban.get_mut(&handles.urban) {
        // y : horloge des feux, posée après la circulation (`signal_clock`).
        let clock = material.extension.lighting.y;
        material.extension.lighting = Vec4::new(sky.night, clock, NIGHT_LIGHT_SCALE, 0.0);
    }
    if let Some(mut material) = water.get_mut(&handles.water) {
        let glint = (1.0 - sky.night) * 2.5;
        material.extension.horizon = Vec4::new(sky.horizon[0], sky.horizon[1], sky.horizon[2], sky.night);
        material.extension.zenith = Vec4::new(sky.zenith[0], sky.zenith[1], sky.zenith[2], glint);
        material.extension.sun = Vec4::new(sky.sun_dir[0], sky.sun_dir[1], sky.sun_dir[2], SKY_REFLECTION_SCALE);
    }
}

/// Neige, automne et hiver dans les matériaux du sol, de la ville et des arbres.
#[allow(clippy::too_many_arguments)] // système Bevy : chaque ressource est un paramètre
fn season_look(
    time: Res<Time>,
    sim: Res<Sim>,
    handles: Res<Handles>,
    ground: Option<Res<Ground>>,
    forest: Option<Res<Forest>>,
    mut terrain: ResMut<Assets<TerrainMaterial>>,
    mut urban: ResMut<Assets<UrbanMaterial>>,
    mut trees: ResMut<Assets<TreeMaterial>>,
    mut shown: Local<Option<(crate::season::SeasonLook, AssetId<UrbanMaterial>)>>,
) {
    // `CITYMAYOR_SEASON=winter` (ou `autumn`) : aspect forcé (captures).
    let target = crate::season::SeasonLook::forced().unwrap_or_else(|| crate::season::SeasonLook::of(&sim.world));
    let id = handles.urban.id();
    // Nouvelle partie : pas de transition depuis la précédente.
    let look = match *shown {
        Some((look, of)) if of == id => look.towards(target, (time.delta_secs() * 1.5).min(1.0)),
        _ => target,
    };
    if *shown == Some((look, id)) {
        return;
    }
    *shown = Some((look, id));
    let season = Vec4::new(look.snow[0], look.snow[1], look.autumn, look.winter);
    if let Some(mut m) = ground.and_then(|g| terrain.get_mut(&g.material)) {
        m.extension.season = season;
    }
    if let Some(mut m) = urban.get_mut(&handles.urban) {
        m.extension.season = season;
    }
    if let Some(mut m) = forest.and_then(|f| trees.get_mut(&f.material)) {
        m.extension.season = season;
    }
}

fn follow_sky(camera: Query<&Transform, (With<Camera3d>, Without<SkyDome>)>, mut sky: Query<&mut Transform, With<SkyDome>>) {
    let Ok(camera) = camera.single() else {
        return;
    };
    for mut transform in &mut sky {
        transform.translation = camera.translation;
    }
}

/// Reconstruit la géométrie de la ville quand elle change, au plus deux fois
/// par seconde : pendant la croissance, la signature change presque à chaque
/// tick, et tout refaire à chaque image coûtait ~25 ms (mesuré).
#[allow(clippy::too_many_arguments)] // système Bevy : chaque ressource est un paramètre
fn refresh_city(
    sim: Res<Sim>,
    time: Res<Time>,
    mut meshes: ResMut<Assets<Mesh>>,
    handles: Res<Handles>,
    mut city: ResMut<City>,
    mut forest: ResMut<Forest>,
    ground: Option<ResMut<Ground>>,
    mut commands: Commands,
    mut dams: Local<Vec<(u32, [f32; 4])>>,
    mut services: Local<Vec<(u32, [f32; 4])>>,
    mut built_signature: Local<Option<(u32, u32, u32)>>,
    mut since_last: Local<f32>,
    mut rails_seen: Local<u32>,
) {
    *since_last += time.delta_secs();
    // `City::refresh` compare lui-même les empreintes (bâtiments par morceau,
    // réseau, avancement des chantiers) : on ne fait que limiter la cadence.
    if built_signature.is_some() && *since_last < 0.5 {
        return;
    }
    *built_signature = Some(sim.current_signature());
    *since_last = 0.0;
    let world = &sim.world;
    let mut changed = city.refresh(world, &mut commands, &mut meshes, &handles);
    // Retenue créée ou vidée : ses arbres disparaissent ou reviennent.
    if !world.dams().iter().map(|d| d.id).eq(dams.iter().map(|d| d.0)) {
        let now: Vec<(u32, [f32; 4])> = world.dams().iter().map(|d| (d.id, reservoir_rect(world, d))).collect();
        changed.extend(dams.iter().chain(&now).map(|d| d.1));
        *dams = now;
    }
    // Service posé ou démoli : ses arbres arrivent ou s'en vont.
    let mut service_rects = Vec::new();
    if !world.services().iter().map(|s| s.id).eq(services.iter().map(|s| s.0)) {
        let now: Vec<(u32, [f32; 4])> = world
            .services()
            .iter()
            .map(|s| {
                let (c, r) = (s.plot.center, (s.plot.half_width + s.plot.half_depth).to_f32());
                (s.id, [c.x.to_f32() - r, c.y.to_f32() - r, c.x.to_f32() + r, c.y.to_f32() + r])
            })
            .collect();
        service_rects.extend(now.iter().filter(|s| !services.contains(s)).chain(services.iter().filter(|s| !now.contains(s))).map(|s| s.1));
        *services = now;
    }
    if let Some(mut ground) = ground {
        ground.refresh(world, &mut commands, &mut meshes);
    }
    // Forêt : seules les cellules de la ville dont les arbres ont changé. Les
    // niveaux streamés sont libérés ; `stream_forest` les reconstruit.
    let forest = &mut *forest;
    // Voie posée ou retirée (rare) : toutes les cellules de la ville revoient
    // leurs arbres, qui s'écartent du ballast.
    let rails_now = world
        .rails()
        .map_or(0, sim_core::rail::RailNetwork::revision)
        .wrapping_add(world.metro().map_or(0, sim_core::rail::RailNetwork::revision).rotate_left(16));
    let rails_moved = rails_now != *rails_seen;
    *rails_seen = rails_now;
    let touched = |cell: &ForestCell| {
        if rails_moved {
            return true;
        }
        // Cellules de 256 m : écarter d'abord celles qui sont loin.
        let (x, z) = (cell.origin[0], cell.origin[2]);
        if cell.bounds.is_some_and(|b| service_rects.iter().any(|r| overlaps(b, *r))) {
            return true;
        }
        if !changed.iter().any(|r| overlaps([x - 256.0, z - 256.0, x + 256.0, z + 256.0], *r)) {
            return false;
        }
        cell.spots.iter().any(|(s, _)| changed.iter().any(|r| s.base[0] >= r[0] && s.base[0] < r[2] && s.base[2] >= r[1] && s.base[2] < r[3]))
    };
    for cell in forest.cells.iter_mut().filter(|c| c.is_city() && touched(c)) {
        // Terrassement : les arbres suivent le sol.
        for (spot, _) in &mut cell.spots {
            let y = nature::ground_altitude_m(world, spot.base[0], spot.base[2]);
            if spot.base[1].to_bits() != y.to_bits() {
                spot.base[1] = y;
            }
        }
        let spots = city_spots(world, &city.roads, &cell.spots, cell.bounds.unwrap_or_default());
        if spots == cell.current {
            continue;
        }
        cell.current = spots;
        if let Some(mut mesh) = meshes.get_mut(&cell.silhouette) {
            *mesh = tree_mesh(nature::build_trees(&cell.current, nature::TreeLod::Silhouette, &forest.models, cell.origin));
        }
        for slot in &mut cell.streamed {
            if let Some((entity, handle)) = slot.take() {
                commands.entity(entity).despawn();
                meshes.remove(&handle);
            }
        }
    }
}

/// Arbres d'une cellule de la ville qui ont encore leur place : terrains
/// libres, accotements, jardins de derrière (`urban::tree_allowed`).
fn city_spots(world: &World, roads: &urban::RoadIndex, spots: &[(nature::TreeSpot, Option<sim_core::TileId>)], bounds: [f32; 4]) -> Vec<nature::TreeSpot> {
    spots
        .iter()
        .filter_map(|(s, t)| t.map(|t| (*s, t)))
        // Pas d'arbre dans l'eau d'un terrain creusé.
        .filter(|(s, t)| s.base[1] > 0.0 && world.terrain().water_level_cm(*t).is_none())
        .filter(|(s, t)| urban::tree_allowed(world, roads, s.base[0], s.base[2], *t))
        .filter(|(s, _)| !urban::near_rail(world, s.base[0], s.base[2]))
        .map(|(s, _)| s)
        .chain(
            urban::service_tree_spots(world).into_iter().filter(|s| (bounds[0]..bounds[2]).contains(&s.base[0]) && (bounds[1]..bounds[3]).contains(&s.base[2])),
        )
        .collect()
}

/// Construit/libère le modèle complet et le modèle allégé des cellules selon
/// la distance à la caméra, avec un budget d'arbres par passage pour ne pas
/// figer l'image quand la caméra saute.
#[allow(clippy::too_many_arguments)]
fn stream_forest(
    graphics: Res<Graphics>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut forest: ResMut<Forest>,
    cameras: Query<&Transform, With<Camera3d>>,
    time: Res<Time>,
    mut since_last: Local<f32>,
    mut warm: Local<bool>,
) {
    *since_last += time.delta_secs();
    if *warm && *since_last < 0.2 {
        return;
    }
    *since_last = 0.0;
    let Ok(camera) = cameras.single() else {
        return;
    };
    let eye = camera.translation;
    // Premier passage sans limite : l'image initiale est complète.
    let mut budget: usize = if *warm { 40_000 } else { usize::MAX };
    *warm = true;
    let forest = &mut *forest;
    let mut order: Vec<(f32, usize)> = forest.cells.iter().enumerate().map(|(i, c)| (eye.distance(Vec3::from(c.origin)), i)).collect();
    // Les plus proches d'abord : c'est là qu'un manque se verrait.
    order.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (distance, index) in order {
        let cell = &mut forest.cells[index];
        for (slot, lod) in STREAMED_LODS.iter().enumerate() {
            let built = cell.streamed[slot].is_some();
            let wanted = nature::streamed_lod_wanted_scaled(*lod, distance, built, tree_detail(&graphics));
            if wanted && !built && budget >= cell.current.len() {
                budget -= cell.current.len();
                let chunk = nature::build_trees(&cell.current, *lod, &forest.models, cell.origin);
                let handle = meshes.add(static_tree_mesh(chunk));
                let entity = spawn_tree_entity(&mut commands, handle.clone(), &forest.material, *lod, Vec3::from(cell.origin), &graphics);
                cell.streamed[slot] = Some((entity, handle));
            } else if !wanted && built {
                if let Some((entity, handle)) = cell.streamed[slot].take() {
                    commands.entity(entity).despawn();
                    meshes.remove(&handle);
                }
            }
        }
    }
}

/// Mesh d'arbres qui ne changera plus : seule la copie GPU est gardée (la
/// copie CPU du monde principal est libérée après téléversement).
fn static_tree_mesh(chunk: nature::TreeChunk) -> Mesh {
    mesh(chunk.positions, chunk.normals, Some(chunk.colors), Some(chunk.uvs), chunk.indices, RenderAssetUsages::RENDER_WORLD)
}

fn tree_mesh(chunk: nature::TreeChunk) -> Mesh {
    mesh(chunk.positions, chunk.normals, Some(chunk.colors), Some(chunk.uvs), chunk.indices, RenderAssetUsages::default())
}

// ------------------------------------------------------------- tour de captures

/// Tour de vérification : une suite de points de vue capturés puis on quitte.
#[derive(Resource)]
pub(crate) struct Tour {
    pub(crate) active: bool,
    step: usize,
    elapsed: f32,
    shot_taken: bool,
    /// Caméra placée sur la vue courante.
    positioned: bool,
    /// Images rendues et temps cumulé, pour la mesure de performance.
    frames: u32,
    frame_time: f32,
    /// Vues : nom, point visé (m), lacet, inclinaison, distance.
    views: Vec<(String, Vec3, f32, f32, f32)>,
    /// Test graphique : chaque temps d'image mesuré (s).
    times: Vec<f32>,
}

/// Test graphique du lanceur (`CITYMAYOR_BENCH=1`) : le tour de la ville de
/// démonstration, sans captures, puis le résultat sur la sortie standard
/// (`progress::BENCH_PREFIX`).
#[must_use]
pub fn bench_mode() -> bool {
    std::env::var_os("CITYMAYOR_BENCH").is_some()
}

/// Vues rapprochées des repères de la démo (`scene::demo_landmarks`) :
/// (nom, lacet, inclinaison, distance).
const LANDMARK_VIEWS: [(&str, f32, f32, f32); 27] = [
    ("pietons", 2.4, 0.3, 25.0),
    ("passages", 0.6, 0.62, 32.0),
    ("pietons-rue", 2.4, 0.4, 35.0),
    ("voitures", 0.7, 0.45, 24.0),
    ("voitures-feux", 2.4, 0.9, 30.0),
    ("pont", 3.6, 0.22, 110.0),
    ("pont-dessous", 2.2, 0.08, 70.0),
    ("feux", 1.57, 0.32, 30.0),
    ("stop", 4.71, 0.32, 30.0),
    ("carrefour", 0.6, 0.55, 45.0),
    ("carrefour-artere", 0.9, 0.5, 60.0),
    ("carrefour-rasant", 0.0, 0.28, 30.0),
    ("rond-point", 0.7, 0.75, 110.0),
    ("chantier", 2.2, 0.35, 120.0),
    ("autoroute", 1.2, 0.62, 110.0),
    ("boulevard", 1.1, 0.3, 70.0),
    ("sens-unique", 0.2, 0.75, 80.0),
    ("port", 1.0, 0.4, 140.0),
    ("marina", 2.4, 0.45, 110.0),
    ("embarcadere", 0.8, 0.3, 38.0),
    ("aeroport", 2.2, 0.32, 260.0),
    ("aerogare", 1.9, 0.5, 170.0),
    ("fret", 2.4, 0.4, 120.0),
    ("port-fret", 0.9, 0.38, 160.0),
    ("fret-aerien", 2.0, 0.45, 120.0),
    ("pont-levant", 2.2, 0.22, 150.0),
    ("pont-levant-2", 0.9, 0.25, 170.0),
];

impl Tour {
    fn inactive() -> Self {
        Self { active: false, step: 0, elapsed: 0.0, shot_taken: false, positioned: false, frames: 0, frame_time: 0.0, views: Vec::new(), times: Vec::new() }
    }

    pub(crate) fn new(active: bool, world: &World) -> Self {
        let (w, h) = nature::play_size_m(world);
        let mut views: Vec<_> = TOUR_VIEWS
            .iter()
            .map(|(name, fx, fz, yaw, pitch, distance)| ((*name).to_owned(), Vec3::new(w * (0.5 + fx), 0.0, h * (0.5 + fz)), *yaw, *pitch, *distance))
            .collect();
        // Échangeurs d'autoroute (`CITYMAYOR_MOTORWAY`) : trois vues chacun.
        if std::env::var_os("CITYMAYOR_MOTORWAY").is_some() {
            let mut views = Vec::new();
            // Musoirs : nœuds où trois rubans d'autoroute se rejoignent.
            let gore_nodes: Vec<[f32; 3]> = {
                let mut count: std::collections::BTreeMap<u32, (u32, [f32; 3])> = std::collections::BTreeMap::new();
                for strip in scene::roads(world).iter().filter(|s| s.spec.class == sim_core::RoadClass::Highway) {
                    for (node, q) in [(strip.nodes[0], strip.points[0]), (strip.nodes[1], *strip.points.last().unwrap_or(&strip.points[0]))] {
                        let e = count.entry(node).or_insert((0, q));
                        e.0 += 1;
                    }
                }
                count.into_values().filter(|(n, _)| *n == 3).map(|(_, q)| q).collect()
            };
            for (k, p) in scene::interchange_centers(world).into_iter().enumerate() {
                let at = Vec3::new(p[0], nature::ground_altitude_m(world, p[0], p[1]), p[1]);
                views.push((format!("echangeur-{k}-dessus"), at, 0.0, 1.45, 620.0));
                views.push((format!("echangeur-{k}-biais"), at, 0.7, 0.55, 560.0));
                views.push((format!("echangeur-{k}-rasant"), at, 2.3, 0.22, 230.0));
                // De près : le passage inférieur, puis les raccords des bretelles.
                views.push((format!("echangeur-{k}-passage"), at + Vec3::new(0.0, 0.0, 40.0), 0.25, 0.3, 70.0));
                let mut gores: Vec<[f32; 3]> = gore_nodes.iter().copied().filter(|g| (g[0] - p[0]).hypot(g[2] - p[1]) < 320.0).collect();
                gores.sort_by(|a, b| (a[0] - p[0]).hypot(a[2] - p[1]).total_cmp(&(b[0] - p[0]).hypot(b[2] - p[1])));
                for (n, g) in gores.into_iter().take(3).enumerate() {
                    views.push((format!("echangeur-{k}-raccord-{n}"), Vec3::from(g), 0.6, 0.55, 55.0));
                }
            }
            views.push(("autoroute-vue".to_owned(), Vec3::new(w * 0.5, 0.0, h * 0.5), 0.0, 1.5, 6_000.0));
            return Self { active, step: 0, elapsed: 0.0, shot_taken: false, positioned: false, frames: 0, frame_time: 0.0, views, times: Vec::new() };
        }
        // Inspection des carrefours : deux vues par nœud, et rien d'autre.
        if std::env::var_os("CITYMAYOR_NODES").is_some() {
            let views = scene::junction_nodes(world)
                .into_iter()
                .flat_map(|(name, p)| [(format!("{name}-dessus"), Vec3::from(p), 0.3, 1.25, 38.0), (format!("{name}-biais"), Vec3::from(p), 2.0, 0.45, 32.0)])
                .collect();
            return Self { active, step: 0, elapsed: 0.0, shot_taken: false, positioned: false, frames: 0, frame_time: 0.0, views, times: Vec::new() };
        }
        // Bancs : `CITYMAYOR_BENCHES=n`, les n premiers de près, et rien d'autre.
        if let Some(count) = std::env::var("CITYMAYOR_BENCHES").ok().and_then(|v| v.parse::<usize>().ok()) {
            let strips = scene::roads(world);
            let benches = crate::roads::road_network(world, &strips).benches;
            let step = (benches.len() / count.max(1)).max(1);
            let views = benches
                .iter()
                .step_by(step)
                .take(count)
                .enumerate()
                .map(|(k, b)| {
                    // De biais, depuis la chaussée : de profil, sans façade devant.
                    let side = [b.facing[1] * 0.8 - b.facing[0] * 0.6, -b.facing[0] * 0.8 - b.facing[1] * 0.6];
                    (format!("banc-{k}"), Vec3::from(b.center) + Vec3::Y * 0.6, side[0].atan2(side[1]), 0.4, 11.0)
                })
                .collect();
            return Self { active, step: 0, elapsed: 0.0, shot_taken: false, positioned: false, frames: 0, frame_time: 0.0, times: Vec::new(), views };
        }
        // Territoire : la ville et ses parcelles à vendre, d'en haut.
        if world.territory().is_some() {
            let start = Vec3::from(scene::start_focus(world));
            views.push(("territoire".to_owned(), start, 0.8, 0.75, 2_600.0));
            views.push(("depart".to_owned(), start, 0.8, 0.62, 420.0));
        }
        // `CITYMAYOR_PANEL=alerts` : le bâtiment de la première alerte, ses
        // icônes de problème.
        if std::env::var("CITYMAYOR_PANEL").is_ok_and(|p| p == "alerts") {
            if let Some(tile) = world.alerts().iter().find_map(|a| a.at) {
                let size = world.config().tile_size_m as f32;
                let w = world.zoning().width();
                let (x, z) = (((tile.raw() % w) as f32 + 0.5) * size, ((tile.raw() / w) as f32 + 0.5) * size);
                views.push(("alerte".to_owned(), Vec3::new(x, nature::ground_altitude_m(world, x, z), z), 0.7, 0.6, 240.0));
            }
        }
        if std::env::var_os("CITYMAYOR_LINES").is_some() {
            if let Some((a, b, _)) = trial_line_route(world) {
                let (x, z) = (b.x.to_f32(), b.y.to_f32());
                let at = Vec3::new(x, nature::ground_altitude_m(world, x, z) + 12.0, z);
                views.push(("ligne-haute-tension".to_owned(), at, 2.4, 0.3, 140.0));
                views.push(("ligne-de-loin".to_owned(), Vec3::new((a.x.to_f32() + x) * 0.5, at.y, (a.y.to_f32() + z) * 0.5), 0.9, 0.5, 330.0));
            }
        }
        // `CITYMAYOR_GARBAGE` : l'entrée de la première décharge, où passent
        // les bennes.
        if std::env::var_os("CITYMAYOR_GARBAGE").is_some() {
            if let Some((_, face)) = (0..world.services().len()).find(|i| world.services()[*i].kind.garbage_trucks() > 0).and_then(|i| world.service_road(i)) {
                let (x, z) = (face.x.to_f32(), face.y.to_f32());
                let at = Vec3::new(x, nature::ground_altitude_m(world, x, z), z);
                views.push(("decharge".to_owned(), at, 0.8, 0.45, 90.0));
                views.push(("decharge-de-loin".to_owned(), at, 2.2, 0.75, 320.0));
                views.push(("benne".to_owned(), at, 0.6, 0.35, 22.0));
            }
        }
        // `CITYMAYOR_HEALTH` : le premier hôpital, une ambulance, un corbillard.
        if std::env::var_os("CITYMAYOR_HEALTH").is_some() {
            if let Some((_, face)) = (0..world.services().len()).find(|i| world.services()[*i].kind.ambulances() > 0).and_then(|i| world.service_road(i)) {
                let (x, z) = (face.x.to_f32(), face.y.to_f32());
                let at = Vec3::new(x, nature::ground_altitude_m(world, x, z), z);
                views.push(("hopital".to_owned(), at, 2.4, 0.5, 140.0));
                views.push(("ambulance".to_owned(), at, 0.6, 0.6, 24.0));
                views.push(("corbillard".to_owned(), at, 0.6, 0.6, 24.0));
            }
        }
        // `CITYMAYOR_FIRE` : la première caserne, puis un feu (allumé par la
        // vue « incendie ») au milieu de ce qu'elle couvre, et son camion.
        if std::env::var_os("CITYMAYOR_FIRE").is_some() {
            let station = (0..world.services().len()).find(|i| world.services()[*i].kind.fire_trucks() > 0);
            if let (Some(i), Some(fire)) = (station, world.fire()) {
                let ground = |x: f32, z: f32| Vec3::new(x, nature::ground_altitude_m(world, x, z), z);
                if let Some((_, face)) = world.service_road(i) {
                    views.push(("caserne".to_owned(), ground(face.x.to_f32(), face.y.to_f32()), 2.4, 0.5, 120.0));
                }
                let round = fire.round_of(i);
                let target =
                    round.get(round.len() / 2).and_then(|slot| world.buildings().get(sim_core::BuildingId::new(*slot))).and_then(|b| world.lots().at(b.tile));
                if let Some(lot) = target {
                    let at = ground(lot.center.x.to_f32(), lot.center.y.to_f32());
                    views.push(("incendie".to_owned(), at, 0.9, 0.42, 110.0));
                    views.push(("pompiers".to_owned(), at, 0.6, 0.5, 30.0));
                    views.push(("incendie-proche".to_owned(), at, 2.0, 0.3, 70.0));
                    views.push(("incendie-fin".to_owned(), at, 0.9, 0.42, 110.0));
                }
            }
        }
        // `CITYMAYOR_POLICE` : le premier poste de police, une patrouille.
        if std::env::var_os("CITYMAYOR_POLICE").is_some() {
            if let Some((_, face)) = (0..world.services().len()).find(|i| world.services()[*i].kind.patrol_cars() > 0).and_then(|i| world.service_road(i)) {
                let (x, z) = (face.x.to_f32(), face.y.to_f32());
                let at = Vec3::new(x, nature::ground_altitude_m(world, x, z), z);
                views.push(("commissariat".to_owned(), at, 2.4, 0.5, 140.0));
                views.push(("police".to_owned(), at, 0.6, 0.6, 24.0));
            }
        }
        // `CITYMAYOR_EDUCATION` : la première école à bus, la cour (élèves
        // à pied aux heures de classe), un bus scolaire, et le lycée.
        if std::env::var_os("CITYMAYOR_EDUCATION").is_some() {
            let ground = |x: f32, z: f32| Vec3::new(x, nature::ground_altitude_m(world, x, z), z);
            let (mut school, mut high) = (false, false);
            for (i, service) in world.services().iter().enumerate().filter(|(_, s)| s.kind.school_buses() > 0) {
                let Some((_, face)) = world.service_road(i) else { continue };
                let at = ground(face.x.to_f32(), face.y.to_f32());
                if service.kind == sim_core::ServiceKind::ElementarySchool && !school {
                    school = true;
                    views.push(("ecole".to_owned(), at, 2.4, 0.5, 130.0));
                    views.push(("ecole-entree".to_owned(), at, 2.2, 0.7, 55.0));
                    views.push(("bus-scolaire".to_owned(), at, 0.6, 0.85, 38.0));
                } else if service.kind == sim_core::ServiceKind::HighSchool && !high {
                    high = true;
                    views.push(("lycee".to_owned(), at, 2.4, 0.5, 150.0));
                }
            }
        }
        // `CITYMAYOR_TRANSIT` : un arrêt de rue (poteau), un abribus, un bus
        // de ligne suivi, et les lignes vues de haut.
        if let Some(transit) = world.transit().filter(|_| std::env::var_os("CITYMAYOR_TRANSIT").is_some()) {
            let ground = |x: f32, z: f32| Vec3::new(x, nature::ground_altitude_m(world, x, z), z);
            let class = |i: usize| transit.place(i).and_then(|p| world.roads().segment(p.segment)).map(|s| s.spec.class);
            let shelter = (0..transit.stops().len()).find(|i| class(*i).is_some_and(|c| c != sim_core::RoadClass::Street));
            let pole = (0..transit.stops().len()).find(|i| class(*i) == Some(sim_core::RoadClass::Street));
            for (name, stop) in [("arret-poteau", pole), ("abribus", shelter)] {
                if let Some(place) = stop.and_then(|i| transit.place(i)) {
                    views.push((name.to_owned(), ground(place.curb.x.to_f32(), place.curb.y.to_f32()), 2.0, 0.45, 26.0));
                }
            }
            if let Some(place) = transit.place(0) {
                let at = ground(place.curb.x.to_f32(), place.curb.y.to_f32());
                views.push(("bus-ligne".to_owned(), at, 0.6, 0.55, 30.0));
                views.push(("lignes-de-haut".to_owned(), at, 0.4, 1.2, 520.0));
            }
            // Taxis et cars (règles 16) : une station, la gare routière.
            let stand = (0..transit.stops().len()).rfind(|i| transit.stops()[*i].kind == sim_core::transit::StopKind::Taxi);
            if let Some(place) = stand.and_then(|i| transit.place(i)) {
                views.push(("station-taxis".to_owned(), ground(place.curb.x.to_f32(), place.curb.y.to_f32()), 2.6, 0.75, 24.0));
            }
            if let Some(i) = world.services().iter().position(|s| s.kind == sim_core::ServiceKind::BusStation) {
                if let Some((_, face)) = world.service_road(i) {
                    views.push(("gare-routiere".to_owned(), ground(face.x.to_f32(), face.y.to_f32()), 2.6, 0.5, 70.0));
                }
            }
            // Tram (règles 17) : un arrêt de près, la boucle de haut.
            let tram = (0..transit.stops().len()).find(|i| transit.stops()[*i].kind == sim_core::transit::StopKind::Tram);
            if let Some(place) = tram.and_then(|i| transit.place(i)) {
                let at = ground(place.curb.x.to_f32(), place.curb.y.to_f32());
                // Dans l'axe de la rue, de haut : les immeubles cachent le reste.
                let street = world
                    .roads()
                    .segment(place.segment)
                    .map_or(0.0, |seg| (seg.curve.p1.y.to_f32() - seg.curve.p0.y.to_f32()).atan2(seg.curve.p1.x.to_f32() - seg.curve.p0.x.to_f32()));
                for (k, turn) in [0.0f32, 0.5, 1.0, 1.5].into_iter().map(|q| q * std::f32::consts::PI).enumerate() {
                    views.push((format!("arret-tram-{k}"), at, turn - street, 0.95, 34.0));
                }
                views.push(("tram".to_owned(), at, 0.5 - street, 1.25, 120.0));
                // Le milieu de chaque tronçon à rails, presque d'aplomb.
                for (k, (_, seg)) in world.roads().segments().filter(|(_, s)| s.tram).enumerate() {
                    let mid = seg.curve.eval(sim_core::Fixed::from_raw(32_768));
                    let dir = (seg.curve.p1.y.to_f32() - seg.curve.p0.y.to_f32()).atan2(seg.curve.p1.x.to_f32() - seg.curve.p0.x.to_f32());
                    views.push((format!("rails-{k}"), ground(mid.x.to_f32(), mid.y.to_f32()), 0.3 - dir, 1.35, 45.0));
                    views.push((format!("rails-pres-{k}"), ground(mid.x.to_f32(), mid.y.to_f32()), 0.0 - dir, 0.35, 14.0));
                    views.push((format!("rails-long-{k}"), ground(mid.x.to_f32(), mid.y.to_f32()), 1.57 - dir, 0.35, 14.0));
                }
                // Une rame suivie (en fin de tour : le temps qu'elle sorte).
                for (k, (yaw, pitch, distance)) in [(0.6f32, 0.45f32, 30.0f32), (2.6, 0.45, 30.0), (4.2, 0.5, 26.0), (1.0, 1.1, 60.0)].into_iter().enumerate() {
                    views.push((format!("rame-{k}"), at, yaw, pitch, distance));
                }
            }
        }
        // `CITYMAYOR_RAIL` : les gares, la voie de près, le passage à niveau,
        // le viaduc, puis un train de ville et un train de l'extérieur suivis.
        if let Some(rails) = world.rails().filter(|_| std::env::var_os("CITYMAYOR_RAIL").is_some()) {
            let ground = |x: f32, z: f32| Vec3::new(x, nature::ground_altitude_m(world, x, z), z);
            let heading = |c: &sim_core::BezierCubic| (c.p1.y.to_f32() - c.p0.y.to_f32()).atan2(c.p1.x.to_f32() - c.p0.x.to_f32());
            for (k, service) in world.services().iter().filter(|s| s.kind == sim_core::ServiceKind::TrainStation).enumerate() {
                let c = service.plot.center;
                let at = ground(c.x.to_f32(), c.y.to_f32());
                let face = (service.plot.front.y.to_f32()).atan2(service.plot.front.x.to_f32());
                views.push((format!("gare-{k}"), at, face + 0.5, 0.45, 150.0));
                views.push((format!("gare-quais-{k}"), at, face + 2.8, 0.6, 110.0));
            }
            for (k, c) in world.level_crossings().iter().enumerate().take(1) {
                let at = ground(c.at.x.to_f32(), c.at.y.to_f32());
                let dir = rails.segment(c.rail).map_or(0.0, |s| heading(&s.curve));
                views.push((format!("passage-niveau-{k}"), at, 0.7 - dir, 0.45, 45.0));
                views.push((format!("passage-niveau-pres-{k}"), at, 2.4 - dir, 0.3, 24.0));
            }
            if let Some((_, seg)) = rails.segments().filter(|(_, s)| s.elevated).max_by_key(|(_, s)| s.length_m.raw()) {
                let mid = seg.curve.eval(sim_core::Fixed::HALF);
                let at = ground(mid.x.to_f32(), mid.y.to_f32());
                let dir = heading(&seg.curve);
                views.push(("viaduc".to_owned(), at, 1.3 - dir, 0.2, 320.0));
                views.push(("viaduc-dessus".to_owned(), at + Vec3::Y * 9.0, 0.4 - dir, 0.45, 40.0));
            }
            if let Some((_, seg)) = rails.segments().filter(|(_, s)| !s.elevated && s.station.is_none()).max_by_key(|(_, s)| s.length_m.raw()) {
                let mid = seg.curve.eval(sim_core::Fixed::from_ratio(1, 4));
                let at = ground(mid.x.to_f32(), mid.y.to_f32());
                let dir = heading(&seg.curve);
                views.push(("voie-pres".to_owned(), at, 0.35 - dir, 0.35, 16.0));
                views.push(("voie".to_owned(), at, 0.8 - dir, 0.6, 70.0));
            }
            if let Some(service) = world.services().iter().find(|s| s.kind == sim_core::ServiceKind::TrainStation) {
                let c = service.plot.center;
                let at = ground(c.x.to_f32(), c.y.to_f32());
                for (k, (yaw, pitch, distance)) in [(0.6f32, 0.35f32, 70.0f32), (2.6, 0.3, 60.0), (1.4, 0.9, 160.0)].into_iter().enumerate() {
                    views.push((format!("train-{k}"), at, yaw, pitch, distance));
                }
                for (k, (yaw, pitch, distance)) in [(0.9f32, 0.35f32, 80.0f32), (3.4, 0.4, 70.0)].into_iter().enumerate() {
                    views.push((format!("intercite-{k}"), at, yaw, pitch, distance));
                }
            }
        }
        // `CITYMAYOR_METRO` : les stations (édicules), la rampe et sa
        // tranchée, le réseau vu d'en haut (avec `CITYMAYOR_UNDERGROUND=1` :
        // la vue souterraine), puis une rame suivie.
        if let Some(metro) = world.metro().filter(|_| std::env::var_os("CITYMAYOR_METRO").is_some()) {
            let ground = |x: f32, z: f32| Vec3::new(x, nature::ground_altitude_m(world, x, z), z);
            let heading = |c: &sim_core::BezierCubic| (c.p1.y.to_f32() - c.p0.y.to_f32()).atan2(c.p1.x.to_f32() - c.p0.x.to_f32());
            for (k, service) in world.services().iter().filter(|s| s.kind == sim_core::ServiceKind::SubwayStation).enumerate().take(2) {
                let c = service.plot.center;
                let face = (service.plot.front.y.to_f32()).atan2(service.plot.front.x.to_f32());
                views.push((format!("station-metro-{k}"), ground(c.x.to_f32(), c.y.to_f32()), face + 0.6, 0.4, 70.0));
            }
            if let Some((_, seg)) = metro.segments().find(|(_, s)| !s.underground) {
                // La rampe : le bout de la voie de surface qui touche un tunnel.
                let under = |n: u32| metro.neighbors(n).iter().any(|(g, _)| metro.segment(*g).is_some_and(|g| g.underground));
                let (end, toward) = if under(seg.a) { (seg.curve.p0, -1.0) } else { (seg.curve.p1, 1.0) };
                let dir = heading(&seg.curve) + if toward > 0.0 { 0.0 } else { std::f32::consts::PI };
                let at = ground(end.x.to_f32(), end.y.to_f32());
                views.push(("metro-rampe".to_owned(), at, 1.9 - dir, 0.35, 90.0));
                views.push(("metro-rampe-pres".to_owned(), at, 0.9 - dir, 0.3, 40.0));
            }
            let mids: Vec<sim_core::Point> = metro.segments().map(|(_, s)| s.curve.eval(sim_core::Fixed::HALF)).collect();
            if !mids.is_empty() {
                let n = mids.len() as f32;
                let (x, z) = (mids.iter().map(|p| p.x.to_f32()).sum::<f32>() / n, mids.iter().map(|p| p.y.to_f32()).sum::<f32>() / n);
                views.push(("metro-reseau".to_owned(), ground(x, z), 0.3, 1.1, 650.0));
            }
            if let Some(service) = world.services().iter().find(|s| s.kind == sim_core::ServiceKind::SubwayStation) {
                let c = service.plot.center;
                views.push(("metro-rame-0".to_owned(), ground(c.x.to_f32(), c.y.to_f32()), 0.4, 1.0, 260.0));
            }
        }
        if std::env::var_os("CITYMAYOR_DAM").is_some() {
            if let Some((a, b)) = scene::dam_site(world) {
                let (x, z) = ((a.x.to_f32() + b.x.to_f32()) * 0.5, (a.y.to_f32() + b.y.to_f32()) * 0.5);
                let at = Vec3::new(x, nature::ground_altitude_m(world, x, z) + 8.0, z);
                let yaw = (b.y.to_f32() - a.y.to_f32()).atan2(b.x.to_f32() - a.x.to_f32());
                for (name, turn) in [("barrage-aval", 0.5), ("barrage-amont", 3.6)] {
                    views.push((name.to_owned(), at, turn - yaw, 0.35, 260.0));
                }
            }
        }
        // Relief érodé : embouchures des affluents, et la pente la plus raide.
        if let Some(relief) = world.worldgen().and_then(sim_core::WorldGen::relief) {
            let ground = |x: f32, z: f32| Vec3::new(x, nature::ground_altitude_m(world, x, z), z);
            for (k, [mouth, source]) in relief.tributaries().iter().enumerate() {
                let (a, b) = ((mouth.0 as f32 / 100.0, mouth.1 as f32 / 100.0), (source.0 as f32 / 100.0, source.1 as f32 / 100.0));
                let middle = (a.0 * 0.6 + b.0 * 0.4, a.1 * 0.6 + b.1 * 0.4);
                let tile = world.config().tile_size_m as f32;
                let (tx, ty) = ((middle.0 / tile) as i64, (middle.1 / tile) as i64);
                let near = (-40..=40i64)
                    .flat_map(|dy| (-40..=40i64).map(move |dx| (dx, dy)))
                    .filter(|(dx, dy)| world.water_at_tile(tx + dx, ty + dy).is_some_and(|cm| cm > 0))
                    .min_by_key(|(dx, dy)| dx * dx + dy * dy)
                    .unwrap_or((0, 0));
                let p = (middle.0 + near.0 as f32 * tile, middle.1 + near.1 as f32 * tile);
                views.push((format!("affluent-{k}"), ground(p.0, p.1), 0.8, 0.5, 420.0));
            }
            let tile = world.config().tile_size_m as f32;
            let steepest = world.terrain().heights().iter().filter(|(_, h)| **h > 0).max_by_key(|(t, _)| world.terrain().max_slope_cm(*t));
            if let Some((x, z)) = steepest.and_then(|(t, _)| world.terrain().heights().xy(t)) {
                let p = ground((x as f32 + 0.5) * tile, (z as f32 + 0.5) * tile);
                views.push(("falaise".into(), p, 0.8, 0.25, 180.0));
                views.push(("falaise-face".into(), p, 3.9, 0.25, 180.0));
            }
        }
        // Le quartier, puis quelques coins vus de la rue, et rien d'autre.
        if std::env::var_os("CITYMAYOR_CORNERS").is_some() {
            let roads = urban::RoadIndex::new(&scene::roads(world));
            views.clear();
            views.push(("angles-quartier".to_owned(), Vec3::new(300.0, nature::ground_altitude_m(world, 300.0, 300.0), 300.0), 0.8, 0.6, 320.0));
            for (k, site) in crate::corners::corner_sites(world, &roads).iter().step_by(7).enumerate() {
                let lot = &site.lot;
                let [x, z] = lot.at(lot.half_width * lot.corner * 0.5, lot.ahead * 0.5);
                let out = [lot.front[0] + lot.right[0] * lot.corner, lot.front[1] + lot.right[1] * lot.corner];
                views.push((format!("angle-{k:02}"), Vec3::new(x, nature::ground_altitude_m(world, x, z) + 5.0, z), out[0].atan2(out[1]), 0.2, 26.0));
            }
        }
        // `CITYMAYOR_SHAPES` : deux immeubles procéduraux par forme, vus de la
        // rue (`forme-l-0-rue`) puis de la cour (`forme-l-0-cour`).
        if std::env::var_os("CITYMAYOR_SHAPES").is_some() {
            let roads = urban::RoadIndex::new(&scene::roads(world));
            let mut seen: std::collections::HashMap<crate::massing::Shape, u32> = std::collections::HashMap::new();
            let mut features: std::collections::HashMap<&str, u32> = std::collections::HashMap::new();
            views.clear();
            for (_, b) in world.buildings().iter().filter(|(_, b)| b.complete) {
                let Some(site) = urban::site_for(world, &roads, b.tile) else { continue };
                let Some(massing) = crate::massing::Massing::of(&site.lot, site.kind, site.capacity) else { continue };
                let count = seen.entry(massing.shape).or_default();
                let feature = massing.feature().filter(|f| !features.get(f).is_some_and(|n| *n >= 2));
                let name = if let Some(f) = feature {
                    let n = features.entry(f).or_default();
                    *n += 1;
                    format!("detail-{f}-{}", *n - 1)
                } else if *count < 2 {
                    *count += 1;
                    format!("forme-{:?}-{}", massing.shape, *count - 1).to_lowercase()
                } else {
                    continue;
                };
                let lot = &site.lot;
                let yaw = lot.front[0].atan2(lot.front[1]);
                let at = |f: f32, up: f32| {
                    let [x, z] = lot.at(0.0, f);
                    Vec3::new(x, nature::ground_altitude_m(world, x, z) + up, z)
                };
                views.push((format!("{name}-rue"), at(lot.ahead, 7.0), yaw + 0.5, 0.15, 30.0));
                views.push((format!("{name}-cour"), at(0.0, 4.0), yaw + std::f32::consts::PI + 0.45, 0.75, 55.0));
            }
            // Trois maisons du catalogue avec leur jardin.
            let gardens = world.buildings().iter().filter(|(_, b)| b.complete).filter_map(|(_, b)| urban::site_for(world, &roads, b.tile)).filter(|s| {
                s.lot.rows == 0
                    && crate::massing::Massing::of(&s.lot, s.kind, s.capacity).is_none()
                    && crate::catalog::design_for(&s.lot, s.kind, s.capacity).is_some_and(|d| d.family.has_garden())
            });
            for (k, site) in gardens.step_by(7).take(3).enumerate() {
                let lot = &site.lot;
                let [x, z] = lot.at(0.0, lot.ahead - 6.0);
                let yaw = lot.front[0].atan2(lot.front[1]);
                views.push((format!("jardin-{k}"), Vec3::new(x, nature::ground_altitude_m(world, x, z) + 1.0, z), yaw + 0.35, 0.7, 34.0));
            }
        }
        // `CITYMAYOR_SITES` : un chantier d'immeuble procédural par stade.
        if std::env::var_os("CITYMAYOR_SITES").is_some() {
            let roads = urban::RoadIndex::new(&scene::roads(world));
            views.clear();
            let now = world.current_tick();
            let mut seen = std::collections::HashSet::new();
            for (_, b) in world.buildings().iter().filter(|(_, b)| !b.complete || b.renovation(now).is_some()) {
                let (stage, within) = urban::drawn_stage(b, now);
                // Finitions : avant et après l'habillage.
                let key = (stage, stage == sim_core::ConstructionStage::Finishing && within.to_f32() >= 0.5);
                if seen.contains(&key) {
                    continue;
                }
                let Some(site) = urban::site_for(world, &roads, b.tile) else { continue };
                if crate::massing::Massing::of(&site.lot, site.kind, site.capacity).is_none_or(|m| m.shape == crate::massing::Shape::Bar) {
                    continue;
                }
                seen.insert(key);
                let lot = &site.lot;
                let yaw = lot.front[0].atan2(lot.front[1]);
                let [x, z] = lot.at(0.0, 0.0);
                let at = Vec3::new(x, nature::ground_altitude_m(world, x, z) + 6.0, z);
                let name = if stage == sim_core::ConstructionStage::Complete {
                    "site-surelevation".to_owned()
                } else {
                    format!("site-{stage:?}{}", if key.1 { "-habille" } else { "" }).to_lowercase()
                };
                views.push((format!("{name}-rue"), at, yaw + 0.5, 0.45, 55.0));
                views.push((format!("{name}-cour"), at, yaw + std::f32::consts::PI + 0.5, 0.75, 55.0));
            }
        }
        // `CITYMAYOR_DISTRICTS` : chaque caractère de quartier, de haut et de la rue.
        if std::env::var_os("CITYMAYOR_DISTRICTS").is_some() {
            let roads = urban::RoadIndex::new(&scene::roads(world));
            views.clear();
            let mut found: std::collections::HashMap<crate::massing::District, Vec<urban::Lot>> = std::collections::HashMap::new();
            for (_, b) in world.buildings().iter().filter(|(_, b)| b.complete) {
                let Some(site) = urban::site_for(world, &roads, b.tile) else { continue };
                let Some(massing) = crate::massing::Massing::of(&site.lot, site.kind, site.capacity) else { continue };
                found.entry(massing.district).or_default().push(site.lot);
            }
            for district in crate::massing::District::ALL {
                let Some(lots) = found.get(&district) else { continue };
                // Au milieu de la liste : loin des bords du quartier, souvent.
                let lot = &lots[lots.len() / 2];
                let name = format!("{district:?}").to_lowercase();
                let yaw = lot.front[0].atan2(lot.front[1]);
                let [x, z] = lot.at(0.0, lot.ahead);
                let ground = nature::ground_altitude_m(world, x, z);
                views.push((format!("quartier-{name}-haut"), Vec3::new(x, ground + 5.0, z), yaw + 0.6, 0.6, 150.0));
                views.push((format!("quartier-{name}-rue"), Vec3::new(x, ground + 7.0, z), yaw + 0.5, 0.15, 34.0));
            }
        }
        // Une vue par service déjà posé (`CITYMAYOR_SERVICES=1`), et rien d'autre.
        if std::env::var_os("CITYMAYOR_SERVICES").is_some() {
            for s in world.services() {
                let lot = urban::service_lot(&s.plot, false);
                let [x, z] = lot.center;
                let yaw = lot.front[0].atan2(lot.front[1]) + 0.5;
                let reach = lot.half_width + lot.back;
                views.push((s.kind.slug().to_owned(), Vec3::new(x, nature::ground_altitude_m(world, x, z) + 4.0, z), yaw, 0.42, reach * 1.7 + 18.0));
                // Carte civique : aussi de dos (cours, préaux, terrains).
                if std::env::var("CITYMAYOR_SERVICES").as_deref() == Ok("civic") {
                    let back = yaw + std::f32::consts::PI - 1.0;
                    views.push((
                        format!("{}-dos", s.kind.slug()),
                        Vec3::new(x, nature::ground_altitude_m(world, x, z) + 4.0, z),
                        back,
                        0.6,
                        reach * 1.6 + 14.0,
                    ));
                }
            }
            // `CITYMAYOR_SERVICE_KINDS=a,b` : seulement ces services, avec une
            // vue rapprochée de leur cour.
            if let Ok(kinds) = std::env::var("CITYMAYOR_SERVICE_KINDS") {
                let kinds: Vec<&str> = kinds.split(',').collect();
                views.retain(|v| kinds.contains(&v.0.trim_end_matches("-dos")));
                let close: Vec<_> =
                    views.iter().filter(|v| !v.0.ends_with("-dos")).map(|v| (format!("{}-cour", v.0), v.1, v.2 + 0.4, 0.75, v.4 * 0.5)).collect();
                views.extend(close);
            }
            views.retain(|v| sim_core::ServiceKind::from_slug(v.0.trim_end_matches("-dos").trim_end_matches("-cour")).is_some());
        }
        // `CITYMAYOR_HELICOS=fire|medical` : un hélicoptère suivi à chaque
        // étape d'une sortie (« helico-étape-pour-cent-nom »).
        if let Ok(kind) = std::env::var("CITYMAYOR_HELICOS") {
            views.clear();
            let livery = match kind.as_str() {
                "medical" => "sante",
                "police" => "police",
                _ => "pompiers",
            };
            for (leg, percent, label, yaw, pitch, distance) in HELICOPTER_VIEWS {
                views.push((format!("helico-{leg}-{percent}-{label}-{livery}"), Vec3::ZERO, yaw, pitch, distance));
            }
        }
        let marks = scene::demo_landmarks(world);
        for (name, yaw, pitch, distance) in LANDMARK_VIEWS {
            let key = match name {
                "carrefour-rasant" | "stop" | "passages" => "carrefour",
                "feux" | "voitures-feux" => "carrefour-artere",
                "voitures" => "rond-point-route",
                "pont-dessous" => "pont",
                "pietons-rue" => "pietons",
                _ => name,
            };
            if let Some((_, p)) = marks.iter().find(|(n, _)| *n == key) {
                views.push((name.to_owned(), Vec3::from(*p), yaw, pitch, distance));
            }
        }
        // Test graphique : une vue sur deux (une minute environ).
        if bench_mode() {
            views = views.into_iter().step_by(2).collect();
        }
        // `CITYMAYOR_VIEWS=a,b*` : seulement ces vues (vérifications ciblées) ;
        // `b*` : celles dont le nom commence par `b`.
        if let Some(only) = std::env::var_os("CITYMAYOR_VIEWS") {
            let only = only.to_string_lossy().into_owned();
            views.retain(|v| only.split(',').any(|n| n.strip_suffix('*').map_or(n == v.0, |p| v.0.starts_with(p))));
        }
        Self { active, step: 0, elapsed: 0.0, shot_taken: false, positioned: false, frames: 0, frame_time: 0.0, views, times: Vec::new() }
    }
}

/// Livrée suivie par une vue « helico-… ».
fn helicopter_of_view(name: &str) -> usize {
    if name.ends_with("-sante") {
        crate::helicopters::MEDICAL
    } else if name.ends_with("-police") {
        crate::helicopters::POLICE
    } else {
        crate::helicopters::FIRE
    }
}

/// Vues d'une sortie d'hélicoptère : étape, avancement (%), nom, lacet,
/// inclinaison, distance.
const HELICOPTER_VIEWS: [(usize, u32, &str, f32, f32, f32); 10] = [
    (0, 20, "au-repos", 0.9, 0.3, 24.0),
    (1, 60, "decollage", 1.3, 0.22, 28.0),
    (2, 50, "virage", 2.2, 0.25, 30.0),
    (3, 6, "depart", 2.6, 0.25, 34.0),
    (3, 50, "croisiere", 1.9, 0.3, 36.0),
    (3, 50, "croisiere-loin", 2.3, 0.5, 260.0),
    (5, 30, "stationnaire", 0.7, 0.3, 42.0),
    (7, 96, "arrondi", 2.0, 0.25, 34.0),
    (9, 50, "pose", 1.1, 0.28, 28.0),
    (10, 40, "arret", 0.5, 0.35, 22.0),
];

/// (nom, point visé relatif au centre (x, z), lacet, inclinaison, distance).
const TOUR_VIEWS: [(&str, f32, f32, f32, f32, f32); 10] = [
    ("ville", 0.0, 0.0, 0.8, 0.55, 900.0),
    ("rue", -0.2, -0.3, 0.6, 0.30, 70.0),
    ("quartier", -0.2, -0.3, 1.2, 0.55, 260.0),
    ("berge", 0.02, 0.18, 2.0, 0.32, 160.0),
    ("montagne", -0.6, -0.6, 2.4, 0.16, 900.0),
    ("fleuve", 0.15, -0.1, 2.3, 0.30, 420.0),
    ("horizon", 0.0, 0.0, 0.8, 0.10, 2_400.0),
    ("bord-ouest", -0.62, 0.0, -1.57, 0.12, 3_200.0),
    ("coin", 0.62, 0.62, 0.78, 0.10, 3_200.0),
    ("aplomb", 0.0, 0.0, 0.0, 1.45, 3_200.0),
];

#[allow(clippy::too_many_arguments)] // système Bevy : chaque ressource est un paramètre
fn tour_step(
    mut commands: Commands,
    time: Res<Time>,
    mut tour: ResMut<Tour>,
    mut cameras: Query<&mut OrbitCamera>,
    mut exit: MessageWriter<AppExit>,
    cars: Option<Res<Cars>>,
    railway: Option<Res<Railway>>,
    subway: Option<Res<Subway>>,
    mut sim: ResMut<Sim>,
    mut craft: ResMut<Rotorcraft>,
) {
    if !tour.active {
        return;
    }
    let Some((name, focus, yaw, pitch, distance)) = tour.views.get(tour.step).cloned() else {
        if let Some(bench) = crate::progress::Bench::of(&tour.times).filter(|_| bench_mode()) {
            println!("{}{}", crate::progress::BENCH_PREFIX, bench.to_line());
        } else if tour.frames > 0 {
            let average = tour.frame_time / tour.frames as f32;
            println!("tour : {} images, {:.1} ms/image en moyenne ({:.0} i/s)", tour.frames, average * 1_000.0, 1.0 / average);
        }
        exit.write(AppExit::Success);
        return;
    };
    tour.elapsed += time.delta_secs();
    if tour.elapsed > 1.0 {
        // Mesure hors des sauts de caméra (reconstructions éventuelles).
        tour.frames += 1;
        tour.frame_time += time.delta_secs();
        if bench_mode() {
            tour.times.push(time.delta_secs());
        }
    }
    // Une seule fois par vue, quel que soit le temps d'image (à 8 i/s, une
    // image dure plus que la fenêtre de 0,1 s d'avant).
    if !tour.positioned {
        tour.positioned = true;
        // Vue « incendie » : le feu prend au bâtiment visé.
        if name == "incendie" {
            let world = &sim.world;
            let near = world
                .buildings()
                .iter()
                .filter(|(_, b)| b.complete)
                .filter_map(|(_, b)| {
                    world.lots().at(b.tile).map(|l| (b.tile, Vec2::new(l.center.x.to_f32() - focus.x, l.center.y.to_f32() - focus.z).length()))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(tile, _)| tile);
            if let Some(tile) = near {
                sim.world.ignite_for_tour(tile);
            }
        }
        for mut camera in &mut cameras {
            // Saut direct : pas d'interpolation entre deux vues du tour.
            camera.look_at(focus, yaw, pitch, distance);
        }
        // Vues « helico-… » : la sortie mise à l'étape voulue.
        let parts: Vec<&str> = name.split('-').collect();
        if parts.len() > 3 && parts[0] == "helico" {
            let kind = helicopter_of_view(&name);
            if let (Ok(leg), Ok(percent)) = (parts[1].parse::<usize>(), parts[2].parse::<f32>()) {
                craft.helicopters.seek(&sim.world, kind, leg, percent / 100.0);
            }
        }
    }
    if name.starts_with("helico-") {
        let kind = helicopter_of_view(&name);
        if let Some(pose) = craft.helicopters.poses().iter().find(|p| p.kind == kind) {
            // La visée reste au sol : on la prend sur la droite qui va de
            // l'œil voulu à l'appareil, là où elle touche le sol.
            let [x, y, z] = pose.position;
            let aim = Vec3::new(x, y + 2.0, z);
            let ground = nature::surface_altitude_m(&sim.world, x, z);
            let below = ((aim.y - ground) / pitch.sin().max(0.05)).max(0.0);
            let horizontal = Vec3::new(yaw.sin(), 0.0, yaw.cos()) * pitch.cos();
            let dir = horizontal + Vec3::Y * pitch.sin();
            for mut camera in &mut cameras {
                camera.look_at(aim - dir * below, yaw, pitch, distance + below);
            }
        }
    }
    // Vues « benne », « ambulance », « corbillard » : la caméra suit le
    // premier véhicule de ce rôle.
    let duty = match name.as_str() {
        "benne" => Some(vehicles::Duty::Garbage),
        "ambulance" => Some(vehicles::Duty::Ambulance),
        "corbillard" => Some(vehicles::Duty::Hearse),
        "police" => Some(vehicles::Duty::Police),
        "pompiers" => Some(vehicles::Duty::Fire),
        "bus-scolaire" => Some(vehicles::Duty::SchoolBus),
        "bus-ligne" => Some(vehicles::Duty::Line),
        _ => None,
    };
    // Vues « rame-… » : la première rame de tram.
    if name.starts_with("rame") {
        let tram = cars.as_ref().and_then(|c| c.view.vehicles().iter().find(|v| v.model == vehicles::TRAM).map(vehicles::Vehicle::front));
        if let Some([x, y, z]) = tram {
            for mut camera in &mut cameras {
                camera.look_at(Vec3::new(x, y, z), yaw, pitch, distance);
            }
        }
    }
    // Vues « train-… », « intercite-… » : la première caisse de tête.
    let model = if name.starts_with("train-") {
        Some(vehicles::TRAIN)
    } else if name.starts_with("intercite-") {
        Some(vehicles::INTERCITY)
    } else {
        None
    };
    if let Some(model) = model {
        let body = railway.as_ref().and_then(|r| r.trains.bodies().iter().find(|b| b.0 == model).map(|b| b.2.position));
        if let Some([x, y, z]) = body {
            for mut camera in &mut cameras {
                camera.look_at(Vec3::new(x, y, z), yaw, pitch, distance);
            }
        }
    }
    // Vue « metro-rame-… » : la première caisse de tête d'une rame de métro.
    if name.starts_with("metro-rame-") {
        let body = subway.as_ref().and_then(|s| s.trains.bodies().iter().find(|b| b.0 == vehicles::METRO).map(|b| b.2.position));
        if let Some([x, y, z]) = body {
            for mut camera in &mut cameras {
                camera.look_at(Vec3::new(x, y, z), yaw, pitch, distance);
            }
        }
    }
    if let Some(duty) = duty {
        let truck = cars.as_ref().and_then(|c| c.view.vehicles().iter().find(|v| v.duty == Some(duty)).map(vehicles::Vehicle::front));
        if let Some([x, y, z]) = truck {
            for mut camera in &mut cameras {
                camera.look_at(Vec3::new(x, y, z), yaw, pitch, distance);
            }
        }
    }
    if tour.elapsed > 2.5 && !tour.shot_taken && !bench_mode() {
        tour.shot_taken = true;
        commands.spawn(Screenshot::primary_window()).observe(save_to_disk(format!("citymayor-tour-{}-{name}.png", tour.step)));
    }
    if tour.elapsed > 3.5 {
        tour.step += 1;
        tour.elapsed = 0.0;
        tour.shot_taken = false;
        tour.positioned = false;
    }
}

/// Bande-annonce (`CITYMAYOR_TRAILER=dossier`) : des plans de caméra en
/// mouvement sur les repères de la démo, une image enregistrée par pas de
/// temps fixe de 1/30 s (le temps du jeu ne dépend pas de la vitesse de
/// rendu), puis fin du programme. Le montage se fait avec ffmpeg.
#[derive(Resource)]
pub(crate) struct Trailer {
    dir: String,
    shot: usize,
    frame: u32,
    saved: u32,
}

/// Images par seconde de la bande-annonce, et images de mise en place avant
/// chaque plan (le terrain se charge autour de la caméra).
pub(crate) const TRAILER_FPS: f64 = 30.0;
const TRAILER_PREROLL: u32 = 24;

/// Plans : repère (`scene::demo_landmarks`, ou « ville » : le centre),
/// lacet, inclinaison et distance au début et à la fin, durée (s).
type Shot = (&'static str, [f32; 2], [f32; 2], [f32; 2], f32);
const TRAILER_SHOTS: [Shot; 13] = [
    ("ville", [0.2, 0.75], [0.8, 0.62], [1_500.0, 950.0], 6.0),
    ("rond-point", [0.2, 1.1], [0.72, 0.55], [170.0, 115.0], 5.0),
    ("boulevard", [1.0, 1.5], [0.32, 0.28], [95.0, 65.0], 4.5),
    ("pont", [0.35, 0.95], [0.2, 0.3], [150.0, 105.0], 5.0),
    ("pietons", [2.1, 2.7], [0.32, 0.28], [34.0, 24.0], 4.0),
    ("port", [0.7, 1.35], [0.42, 0.38], [190.0, 145.0], 5.0),
    ("marina", [2.1, 2.8], [0.48, 0.42], [130.0, 105.0], 4.0),
    ("fret", [1.9, 2.75], [0.42, 0.36], [150.0, 110.0], 5.0),
    ("port-fret", [0.55, 1.3], [0.4, 0.34], [200.0, 150.0], 6.0),
    ("aeroport", [1.85, 2.5], [0.34, 0.26], [320.0, 250.0], 6.0),
    ("fret-aerien", [1.6, 2.3], [0.46, 0.4], [150.0, 115.0], 4.0),
    ("autoroute", [0.9, 1.5], [0.62, 0.55], [140.0, 100.0], 4.0),
    ("ville", [3.4, 4.3], [0.5, 0.72], [750.0, 1_450.0], 7.0),
];

impl Trailer {
    pub(crate) fn from_env() -> Option<Self> {
        std::env::var("CITYMAYOR_TRAILER").ok().map(|dir| Self { dir, shot: 0, frame: 0, saved: 0 })
    }
}

fn trailer_step(
    mut commands: Commands,
    mut trailer: ResMut<Trailer>,
    mut sim: ResMut<Sim>,
    mut cameras: Query<&mut OrbitCamera>,
    mut exit: MessageWriter<AppExit>,
) {
    let Some(&(name, yaw, pitch, distance, seconds)) = TRAILER_SHOTS.get(trailer.shot) else {
        println!("bande-annonce : {} images dans {}", trailer.saved, trailer.dir);
        exit.write(AppExit::Success);
        return;
    };
    sim.speed = 1;
    let focus = if name == "ville" {
        Some(Vec3::from(scene::start_focus(&sim.world)))
    } else {
        scene::demo_landmarks(&sim.world).into_iter().find(|(n, _)| *n == name).map(|(_, p)| Vec3::from(p))
    };
    let Some(focus) = focus else {
        trailer.shot += 1;
        trailer.frame = 0;
        return;
    };
    let total = (f64::from(seconds) * TRAILER_FPS) as u32;
    let k = trailer.frame.saturating_sub(TRAILER_PREROLL);
    // Douce au départ et à l'arrivée.
    let t = k as f32 / total.max(1) as f32;
    let t = t * t * (3.0 - 2.0 * t);
    let lerp = |a: [f32; 2]| a[0] + (a[1] - a[0]) * t;
    for mut camera in &mut cameras {
        camera.look_at(focus, lerp(yaw), lerp(pitch), lerp(distance));
    }
    if trailer.frame >= TRAILER_PREROLL {
        let path = format!("{}/{:05}.png", trailer.dir, trailer.saved);
        commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
        trailer.saved += 1;
    }
    trailer.frame += 1;
    if trailer.frame >= TRAILER_PREROLL + total {
        trailer.shot += 1;
        trailer.frame = 0;
    }
}

/// Vidéo de conduite (`CITYMAYOR_DRIVE=dossier`) : des voitures empruntent
/// les trois échangeurs de la carte de test, la caméra en suit une par
/// mouvement ; une image JPEG par pas de 1/30 s.
#[derive(Resource)]
pub(crate) struct Drive {
    dir: String,
    phase: usize,
    frame: u32,
    saved: u32,
    followed: Option<u32>,
    /// Images depuis le départ de la voiture suivie.
    since: u32,
    yaw: Option<f32>,
    next_background: u32,
}

impl Drive {
    pub(crate) fn from_env() -> Option<Self> {
        std::env::var("CITYMAYOR_DRIVE").ok().map(|dir| Self { dir, phase: 0, frame: 0, saved: 0, followed: None, since: 0, yaw: None, next_background: 0 })
    }
}

/// Mouvements suivis : échangeur, départ et arrivée (`n`, `s` : bouts de
/// l'avenue ; `e`, `o` : chaussées est et ouest, loin de l'échangeur).
const DRIVE_PHASES: [(usize, char, char); 6] = [(0, 'e', 'n'), (0, 's', 'e'), (1, 'e', 's'), (1, 'n', 'o'), (2, 'o', 'n'), (2, 's', 'e')];

fn drive_point(k: usize, place: char) -> [f32; 2] {
    let (_, north, south) = scene::interchange_test_plan(k);
    let (z, d) = (scene::INTERCHANGE_TEST_AXIS_M, sim_core::interchange::CARRIAGEWAY_OFFSET_M as f32);
    let x = scene::INTERCHANGE_TEST_X[k];
    // Départ 150 m avant les bretelles, arrivée 60 m après.
    let span = sim_core::interchange::ramp_span_m(scene::INTERCHANGE_TEST_KINDS[k]) as f32;
    let edge = scene::INTERCHANGE_TEST_TILES as f32 * 8.0 - 60.0;
    let (from, to) = (span + 150.0, span + 60.0);
    match place {
        'n' => north,
        's' => south,
        // Chaussée est (vers +x) au sud de l'axe : on y entre à l'ouest.
        'e' => [(x - from).max(60.0), z + d],
        'E' => [(x + to).min(edge), z + d],
        'o' => [(x + from).min(edge), z - d],
        _ => [(x - to).max(60.0), z - d],
    }
}

fn drive_step(
    mut commands: Commands,
    mut drive: ResMut<Drive>,
    mut sim: ResMut<Sim>,
    mut cars: ResMut<Cars>,
    mut cameras: Query<&mut OrbitCamera>,
    mut exit: MessageWriter<AppExit>,
) {
    sim.speed = 1;
    drive.frame += 1;
    // Le temps que la voirie et les voies se construisent.
    if drive.frame < 60 {
        return;
    }
    let Some(&(k, from, to)) = DRIVE_PHASES.get(drive.phase) else {
        println!("conduite : {} images dans {}", drive.saved, drive.dir);
        exit.write(AppExit::Success);
        return;
    };
    // De la circulation autour : un mouvement au hasard toutes les 1,5 s.
    if drive.frame >= drive.next_background {
        drive.next_background = drive.frame + 45;
        let n = drive.frame / 45;
        let places = ['n', 's', 'e', 'o'];
        let (bk, a, b) = ((n % 3) as usize, places[(n as usize / 3) % 4], places[(n as usize / 12 + 1 + n as usize / 3) % 4]);
        if a != b {
            let (pa, pb) = (
                drive_point(bk, a),
                drive_point(
                    bk,
                    if b == 'e' {
                        'E'
                    } else if b == 'o' {
                        'O'
                    } else {
                        b
                    },
                ),
            );
            let _ = cars.view.launch_between(&sim.world, pa, pb);
        }
    }
    let world = &sim.world;
    if drive.followed.is_none() {
        let target = match to {
            'e' => 'E',
            'o' => 'O',
            other => other,
        };
        drive.followed = cars.view.launch_between(world, drive_point(k, from), drive_point(k, target));
        drive.yaw = None;
        if drive.followed.is_none() {
            // Place prise par une autre voiture : on réessaie, 10 s au plus.
            drive.since += 1;
            if drive.since > 300 {
                println!("conduite : départ refusé (phase {})", drive.phase);
                drive.phase += 1;
                drive.since = 0;
            }
            return;
        }
        drive.since = 0;
    }
    let serial = drive.followed.unwrap_or_default();
    let car = cars.view.vehicles().iter().find(|v| v.serial() == serial && !v.leaving()).map(|v| (v.nose(), v.tail()));
    drive.since += 1;
    let Some((nose, tail)) = car.filter(|_| drive.since < 30 * 30) else {
        drive.phase += 1;
        drive.followed = None;
        return;
    };
    // Derrière la voiture, un peu au-dessus ; le cap se lisse.
    let heading = Vec2::new(nose[0] - tail[0], nose[1] - tail[1]).normalize_or_zero();
    let want = (-heading.x).atan2(-heading.y);
    let yaw = match drive.yaw {
        Some(y) => {
            let delta = (want - y + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
            y + delta * 0.06
        }
        None => want,
    };
    drive.yaw = Some(yaw);
    let focus = Vec3::new(nose[0], crate::nature::ground_altitude_m(world, nose[0], nose[1]), nose[1]);
    for mut camera in &mut cameras {
        camera.look_at(focus, yaw, 0.42, 48.0);
    }
    let path = format!("{}/{:05}.jpg", drive.dir, drive.saved);
    commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
    drive.saved += 1;
}

fn auto_screenshot(tour: Res<Tour>, mut commands: Commands, mut elapsed: Local<f32>, mut done: Local<bool>, time: Res<Time>) {
    if *done || tour.active || std::env::var_os("CITYMAYOR_TOOLTEST").is_some() {
        return;
    }
    *elapsed += time.delta_secs();
    if *elapsed > 6.0 {
        *done = true;
        commands.spawn(Screenshot::primary_window()).observe(save_to_disk("citymayor-auto.png"));
    }
}

fn screenshot_on_key(mut commands: Commands, keys: Res<ButtonInput<KeyCode>>, mut counter: Local<u32>, time: Res<Time>) {
    if keys.just_pressed(KeyCode::F12) {
        *counter += 1;
        let name = format!("citymayor-{}-{}.png", time.elapsed_secs() as u64, *counter);
        commands.spawn(Screenshot::primary_window()).observe(save_to_disk(name));
    }
}

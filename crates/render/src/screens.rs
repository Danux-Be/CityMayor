//! Écrans hors partie : démarrage du studio, menu principal (continuer,
//! nouvelle partie, charger, réglages, quitter), écran de chargement — non
//! passable — et menu pause.
//!
//! # Déroulé
//! `Splash` (logo Danux Game Studio, passable d'un clic) → `MainMenu` →
//! `Loading` (génération ou rejeu de la partie dans un fil d'exécution à
//! part, puis construction de la scène) → `InGame`. Depuis la partie, le
//! menu pause (Échap) sauvegarde et ramène au menu principal ; la scène est
//! alors entièrement démontée (`cleanup_game`).
//!
//! Tous les textes viennent de `locales/<langue>/menu.ftl`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use bevy::input::keyboard::Key;
use bevy::prelude::*;
use bevy::text::{FontSize, FontSource, FontWeight};
use bevy::ui::{ComputedNode, UiGlobalTransform, UiScale};
use bevy::window::{MonitorSelection, WindowMode};

use city_ui::Arg;
use sim_core::{MapType, SaveGame};

use crate::hud::{self, HudFont};
use crate::map_preview::{self, MapPreview, MapStats};
use crate::progress::Stage;
use crate::session::{self, Session, Settings, UI_SCALES, VOLUME_STEPS};
use crate::viewer::{Graphics, Sim, Texts};
use bevy::render::renderer::RenderAdapterInfo;

const MENU_ART: &[u8] = include_bytes!("../assets/menu/menu.jpg");
const LOADING_ART: &[u8] = include_bytes!("../assets/menu/chargement.jpg");

const TEXT: Color = Color::srgb(0.96, 0.97, 0.99);
const TEXT_DIM: Color = Color::srgb(0.70, 0.74, 0.80);
const ACCENT: Color = Color::srgb(0.42, 0.76, 1.0);
const SHADE: Color = Color::srgba(0.02, 0.05, 0.11, 0.78);
const ROW_HOVER: Color = Color::srgba(0.42, 0.76, 1.0, 0.14);

/// Durée minimale de l'écran de chargement (s) : il ne clignote jamais.
const MIN_LOADING_S: f32 = 4.0;
/// Durée de l'écran du studio (s).
const SPLASH_S: f32 = 3.4;

/// État de l'application.
#[derive(States, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AppState {
    /// Chargement des polices et images (avant tout écran).
    #[default]
    Boot,
    Splash,
    MainMenu,
    Loading,
    InGame,
}

/// Ce que l'écran de chargement doit préparer.
#[derive(Resource, Clone, Debug)]
pub enum LoadRequest {
    New { scenario: String, ticks: u64 },
    Load(PathBuf),
}

/// Méta-données de la partie en cours (pour la sauvegarder).
#[derive(Resource, Clone, Debug)]
pub struct SessionMeta {
    pub scenario: String,
    pub skip: usize,
    pub name: String,
}

/// Marqueur : la scène 3D doit être construite (un passage de `setup`).
#[derive(Resource, Debug)]
pub struct BuildScene;

/// Réglages du joueur, appliqués et enregistrés dès qu'ils changent.
#[derive(Resource, Clone, Debug)]
pub struct PlayerSettings(pub Settings);

/// Écran où aller après `Boot`.
#[derive(Resource, Debug)]
struct StartState(AppState);

#[derive(Resource, Debug)]
struct MenuArt {
    menu: Handle<Image>,
    loading: Handle<Image>,
}

/// Page affichée à droite du menu principal.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
enum MenuPage {
    #[default]
    None,
    NewGame,
    Load,
    Settings,
}

/// Carte choisie pour une nouvelle partie, et son aperçu.
#[derive(Resource, Debug, Default)]
struct NewGame {
    map: MapType,
    seed: u64,
    /// La prochaine frappe remplace la graine au lieu de la compléter.
    fresh: bool,
    /// Tout débloqué d'emblée (pas de paliers).
    unlocked: bool,
    /// Temps depuis le dernier changement (s) : on ne régénère pas la carte à
    /// chaque chiffre tapé.
    idle: f32,
    /// Aperçu affiché : pour quelle carte, image et chiffres.
    /// `None` à la place des chiffres : une ébauche.
    shown: Option<(MapType, u64, Handle<Image>, Option<MapStats>)>,
    draft: Option<PreviewJob>,
    job: Option<PreviewJob>,
}

/// Aperçu en préparation, dans un fil d'exécution à part.
type PreviewJob = Arc<Mutex<Option<(MapType, u64, MapPreview)>>>;

/// Chiffres d'une graine au plus (elle se note et se partage).
const SEED_LIMIT: u64 = 1_000_000_000;

impl NewGame {
    fn set(&mut self, map: MapType, seed: u64) {
        self.map = map;
        self.seed = seed;
        self.idle = 0.0;
    }

    fn randomize(&mut self) {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
        // Brassage : deux clics rapprochés donnent des graines sans rapport.
        let seed = (nanos ^ (nanos >> 29)).wrapping_mul(0xBF58_476D_1CE4_E5B9) >> 20;
        self.fresh = true;
        self.set(self.map, seed % SEED_LIMIT);
    }

    /// L'aperçu de la carte choisie, ou son ébauche.
    fn ready(&self) -> Option<(&Handle<Image>, Option<&MapStats>)> {
        self.shown.as_ref().filter(|(m, s, ..)| (*m, *s) == (self.map, self.seed)).map(|(_, _, image, stats)| (image, stats.as_ref()))
    }
}

/// Sauvegardes trouvées sur le disque (la plus récente d'abord).
#[derive(Resource, Debug, Default)]
struct SaveList(Vec<(PathBuf, SaveGame)>);

/// Dernière erreur à montrer sur le menu (chargement raté…).
#[derive(Resource, Debug, Default)]
struct MenuError(Option<String>);

#[derive(Resource, Debug, Default)]
pub struct PauseMenu {
    pub open: bool,
    /// Échap non utilisé par les outils : ouvrir ou fermer le menu pause.
    pub toggle_requested: bool,
    resume_speed: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuAction {
    Continue,
    NewGame,
    PickMap(MapType),
    RandomSeed,
    /// Paliers, ou tout débloqué d'emblée.
    ToggleUnlocked,
    StartGame,
    LoadPage,
    LoadSave(usize),
    SettingsPage,
    Quit,
    ToggleFullscreen,
    ToggleDayNight,
    CycleQuality,
    /// Ligne d'information (sans effet au clic).
    Info,
    CycleUiScale,
    CycleLanguage,
    CycleMusic,
    CycleAmbience,
    Resume,
    Save,
    MainMenu,
}

#[derive(Component)]
struct MenuButton {
    action: MenuAction,
    hovered: bool,
}

#[derive(Component)]
struct MenuCamera;

#[derive(Component)]
struct SplashText;

#[derive(Component)]
struct SplashLine;

#[derive(Component)]
struct Backdrop;

#[derive(Component)]
struct PagePanel;

#[derive(Component)]
struct ErrorText;

#[derive(Component)]
struct PauseRoot;

#[derive(Component)]
struct LoadingBar;

#[derive(Component)]
struct LoadingLabel;

#[derive(Component)]
struct LoadingPercent;

#[derive(Component)]
struct LoadingTip;

/// Travail de l'écran de chargement.
#[derive(Resource)]
struct LoadingJob {
    progress: Arc<AtomicU32>,
    result: Arc<Mutex<Option<Result<Session, String>>>>,
    elapsed: f32,
    shown: f32,
    replay: bool,
    /// 0 : génération/rejeu, 1 : construction de la scène, 2 : prêt.
    phase: u8,
}

impl std::fmt::Debug for LoadingJob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoadingJob").field("phase", &self.phase).finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub struct ScreensPlugin {
    /// État de départ (`Loading` pour les tours de captures et les tests).
    pub start: AppState,
    pub request: Option<LoadRequest>,
}

impl Plugin for ScreensPlugin {
    fn build(&self, app: &mut App) {
        let settings = Settings::load(&Settings::path());
        // La première transition d'état a lieu avant `Startup` : on démarre en
        // `Boot`, et `load_assets` passe à l'écran voulu une fois les polices
        // et images prêtes.
        app.insert_state(AppState::Boot)
            .insert_resource(StartState(self.start))
            .insert_resource(PlayerSettings(settings))
            .init_resource::<MenuPage>()
            .init_resource::<SaveList>()
            .init_resource::<NewGame>()
            .init_resource::<MenuError>()
            .init_resource::<PauseMenu>()
            .add_systems(Startup, (load_assets, apply_settings, report_stage(Stage::Window)).chain())
            .add_systems(OnEnter(AppState::Splash), (ensure_menu_camera, spawn_splash, report_stage(Stage::Assets)).chain())
            .add_systems(Update, splash.run_if(in_state(AppState::Splash)))
            .add_systems(OnEnter(AppState::MainMenu), (ensure_menu_camera, refresh_saves, spawn_main_menu, report_stage(Stage::Menu)).chain())
            .add_systems(
                Update,
                (menu_hover, menu_clicks, new_game_page, rebuild_page, animate_backdrop, show_error).chain().run_if(in_state(AppState::MainMenu)),
            )
            .add_systems(OnEnter(AppState::Loading), (ensure_menu_camera, start_loading, report_stage(Stage::Loading)).chain())
            .add_systems(Update, loading.run_if(in_state(AppState::Loading)))
            .add_systems(OnEnter(AppState::InGame), (remove_menu_camera, report_stage(Stage::Game)))
            .add_systems(OnExit(AppState::InGame), cleanup_game)
            .add_systems(Update, (pause_menu, menu_hover, menu_clicks).chain().run_if(in_state(AppState::InGame)))
            .add_systems(Update, apply_settings.run_if(resource_changed::<PlayerSettings>))
            // Avant `apply_graphics` et `setup` : le bon préréglage dès la
            // première image de la partie.
            .add_systems(PreUpdate, update_graphics);
        if let Some(request) = &self.request {
            app.insert_resource(request.clone());
        }
        if std::env::var_os("CITYMAYOR_SCREENS").is_some() {
            app.init_resource::<ScreensTest>().add_systems(Update, screens_test);
        }
    }
}

fn font(handle: &HudFont, size: f32, weight: u16) -> TextFont {
    TextFont { font: FontSource::Handle(handle.0.clone()), font_size: FontSize::Px(size), weight: FontWeight(weight), ..default() }
}

fn load_assets(
    mut commands: Commands,
    mut fonts: ResMut<Assets<Font>>,
    mut images: ResMut<Assets<Image>>,
    start: Res<StartState>,
    mut next: ResMut<NextState<AppState>>,
) {
    next.set(start.0);
    commands.insert_resource(HudFont(fonts.add(Font::from_bytes(hud::FONT_TTF.to_vec()))));
    crate::icons::load(&mut images);
    let decode = |bytes: &[u8]| {
        Image::from_buffer(
            bytes,
            bevy::image::ImageType::Extension("jpg"),
            bevy::image::CompressedImageFormats::NONE,
            true,
            bevy::image::ImageSampler::linear(),
            bevy::asset::RenderAssetUsages::RENDER_WORLD,
        )
        .expect("image de menu embarquée illisible")
    };
    commands.insert_resource(MenuArt { menu: images.add(decode(MENU_ART)), loading: images.add(decode(LOADING_ART)) });
}

/// Annonce une étape du démarrage au lanceur (`progress`).
fn report_stage(stage: Stage) -> impl Fn() {
    move || crate::progress::report(stage)
}

/// La carte graphique en service est-elle une puce intégrée (ou un rendu
/// logiciel) ? C'est ce qui oriente le préréglage `Auto`.
fn integrated_gpu(adapter: Option<&RenderAdapterInfo>) -> bool {
    // `wgpu::DeviceType` n'est pas réexporté par Bevy : on compare son nom.
    adapter.is_some_and(|a| matches!(format!("{:?}", a.device_type).as_str(), "IntegratedGpu" | "Cpu"))
}

/// Préréglage graphique effectif : réglage du joueur + carte détectée.
fn update_graphics(settings: Res<PlayerSettings>, adapter: Option<Res<RenderAdapterInfo>>, mut graphics: ResMut<Graphics>) {
    let quality = settings.0.quality.resolve(integrated_gpu(adapter.as_deref()));
    if graphics.0.quality != quality {
        graphics.0 = session::GraphicsProfile::of(quality);
    }
}

fn apply_settings(
    settings: Res<PlayerSettings>,
    mut windows: Query<&mut Window>,
    mut scale: ResMut<UiScale>,
    mut day_night: ResMut<crate::viewer::DayNightEnabled>,
) {
    day_night.0 = settings.0.day_night;
    let s = &settings.0;
    for mut window in &mut windows {
        let mode = if s.fullscreen { WindowMode::BorderlessFullscreen(MonitorSelection::Current) } else { WindowMode::Windowed };
        if window.mode != mode {
            window.mode = mode;
        }
    }
    scale.0 = f32::from(s.ui_scale_percent) / 100.0;
    let _ = s.save(&Settings::path());
}

fn ensure_menu_camera(mut commands: Commands, cameras: Query<(), With<MenuCamera>>) {
    if cameras.is_empty() {
        commands.spawn((MenuCamera, Camera2d));
    }
}

fn remove_menu_camera(mut commands: Commands, cameras: Query<Entity, With<MenuCamera>>) {
    for camera in &cameras {
        commands.entity(camera).despawn();
    }
}

// ------------------------------------------------------------------ studio

fn spawn_splash(mut commands: Commands, ui_font: Res<HudFont>, texts: Res<Texts>) {
    commands
        .spawn((
            DespawnOnExit(AppState::Splash),
            Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                row_gap: Val::Px(14.0),
                ..default()
            },
            BackgroundColor(Color::BLACK),
        ))
        .with_children(|root| {
            root.spawn((SplashText, Text::new(texts.text("splash-studio")), font(&ui_font, 92.0, 800), TextColor(TEXT.with_alpha(0.0))));
            root.spawn((SplashLine, Node { width: Val::Px(260.0), height: Val::Px(2.0), ..default() }, BackgroundColor(ACCENT.with_alpha(0.0))));
            root.spawn((SplashText, Text::new(texts.text("splash-studio-sub")), font(&ui_font, 22.0, 300), TextColor(TEXT.with_alpha(0.0))));
            root.spawn((
                SplashText,
                Text::new(texts.text("splash-presents")),
                font(&ui_font, 14.0, 400),
                TextColor(TEXT_DIM.with_alpha(0.0)),
                Node { margin: UiRect::top(Val::Px(40.0)), ..default() },
            ));
        });
}

#[allow(clippy::type_complexity)]
fn splash(
    time: Res<Time>,
    mut elapsed: Local<f32>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    mut next: ResMut<NextState<AppState>>,
    mut words: Query<&mut TextColor, With<SplashText>>,
    mut line: Query<(&mut BackgroundColor, &mut Node), With<SplashLine>>,
) {
    *elapsed += time.delta_secs();
    let t = *elapsed;
    // Fondu d'entrée (0,9 s), maintien, fondu de sortie (0,8 s).
    let alpha = (t / 0.9).min(1.0).min(((SPLASH_S - t) / 0.8).max(0.0));
    for mut color in &mut words {
        color.0 = color.0.with_alpha(alpha);
    }
    for (mut color, mut node) in &mut line {
        color.0 = ACCENT.with_alpha(alpha);
        // La ligne se dessine de gauche à droite.
        node.width = Val::Px(260.0 * ((t - 0.3) / 0.9).clamp(0.0, 1.0));
    }
    let skip = t > 0.4
        && (mouse.just_pressed(MouseButton::Left)
            || keys.just_pressed(KeyCode::Escape)
            || keys.just_pressed(KeyCode::Space)
            || keys.just_pressed(KeyCode::Enter));
    if t >= SPLASH_S || skip {
        *elapsed = 0.0;
        next.set(AppState::MainMenu);
    }
}

// ------------------------------------------------------------- menu principal

fn refresh_saves(mut list: ResMut<SaveList>) {
    list.0 = session::list_saves(&session::saves_dir());
}

/// Date civile (UTC) d'un horodatage Unix : (année, mois, jour, heure, minute).
fn civil(unix: u64) -> (i64, u32, u32, u32, u32) {
    let days = (unix / 86_400) as i64;
    let secs = unix % 86_400;
    // Algorithme de Howard Hinnant (jours → date grégorienne).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day, (secs / 3600) as u32, ((secs % 3600) / 60) as u32)
}

fn saved_date(texts: &Texts, unix: u64) -> String {
    let (y, mo, d, h, mi) = civil(unix);
    texts.format(
        "date-saved",
        &[
            ("year", Arg::from(y)),
            ("month", Arg::from(format!("{mo:02}"))),
            ("day", Arg::from(format!("{d:02}"))),
            ("hour", Arg::from(format!("{h:02}"))),
            ("minute", Arg::from(format!("{mi:02}"))),
        ],
    )
}

/// Date de jeu d'une sauvegarde (mêmes règles que la barre du haut).
fn game_date(texts: &Texts, tick: u64) -> String {
    let config = sim_core::SimConfig::default();
    let day = tick / config.ticks_per_day;
    let hour = (tick % config.ticks_per_day) * 24 / config.ticks_per_day;
    texts.format(
        "hud-date-value",
        &[("month", Arg::from(day / config.days_per_month + 1)), ("day", Arg::from(day % config.days_per_month + 1)), ("hour", Arg::from(hour))],
    )
}

fn menu_button(parent: &mut ChildSpawnerCommands, ui_font: &HudFont, label: String, detail: Option<String>, action: MenuAction, size: f32) {
    menu_button_tinted(parent, ui_font, label, detail, action, size, TEXT);
}

fn menu_button_tinted(parent: &mut ChildSpawnerCommands, ui_font: &HudFont, label: String, detail: Option<String>, action: MenuAction, size: f32, tint: Color) {
    parent
        .spawn((
            MenuButton { action, hovered: false },
            Node {
                flex_direction: FlexDirection::Column,
                padding: UiRect::new(Val::Px(18.0), Val::Px(28.0), Val::Px(8.0), Val::Px(8.0)),
                border: UiRect::left(Val::Px(4.0)),
                border_radius: BorderRadius::right(Val::Px(8.0)),
                ..default()
            },
            BackgroundColor(Color::NONE),
            BorderColor::all(Color::NONE),
        ))
        .with_children(|b| {
            let text = |b: &mut ChildSpawnerCommands| {
                b.spawn((Text::new(label), font(ui_font, size, 600), TextColor(tint)));
                if let Some(detail) = detail {
                    b.spawn((Text::new(detail), font(ui_font, 13.0, 400), TextColor(TEXT_DIM)));
                }
            };
            // Grandes entrées (menu, pause) : une icône devant.
            match menu_icon(action).filter(|_| size >= 22.0) {
                Some(icon) => {
                    b.spawn(Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, column_gap: Val::Px(size * 0.5), ..default() })
                        .with_children(|row| {
                            row.spawn(crate::icons::bundle(icon, size * 0.95, ACCENT));
                            row.spawn(Node { flex_direction: FlexDirection::Column, ..default() }).with_children(text);
                        });
                }
                None => text(b),
            }
        });
}

/// Icône d'une entrée de menu.
const fn menu_icon(action: MenuAction) -> Option<&'static str> {
    Some(match action {
        MenuAction::Continue => "continue",
        MenuAction::NewGame | MenuAction::StartGame | MenuAction::Resume => "play",
        MenuAction::LoadPage => "folder",
        MenuAction::SettingsPage => "settings",
        MenuAction::Quit => "quit",
        MenuAction::Save => "save",
        MenuAction::MainMenu => "home",
        _ => return None,
    })
}

fn spawn_main_menu(mut commands: Commands, ui_font: Res<HudFont>, texts: Res<Texts>, art: Res<MenuArt>, saves: Res<SaveList>, mut page: ResMut<MenuPage>) {
    *page = MenuPage::None;
    let t = |key: &str| texts.text(key);
    commands
        .spawn((
            DespawnOnExit(AppState::MainMenu),
            Node { width: Val::Percent(100.0), height: Val::Percent(100.0), overflow: Overflow::clip(), ..default() },
            BackgroundColor(Color::BLACK),
        ))
        .with_children(|root| {
            // Vue de la ville, en lent travelling avant.
            root.spawn((
                Backdrop,
                ImageNode::new(art.menu.clone()),
                Node { position_type: PositionType::Absolute, width: Val::Percent(100.0), height: Val::Percent(100.0), ..default() },
            ));
            // Colonne de gauche, fondue sur l'image.
            root.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(0.0),
                    top: Val::Px(0.0),
                    bottom: Val::Px(0.0),
                    width: Val::Px(520.0),
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::new(Val::Px(72.0), Val::Px(24.0), Val::Px(96.0), Val::Px(40.0)),
                    ..default()
                },
                BackgroundColor(SHADE),
            ))
            .with_children(|col| {
                col.spawn((Text::new(t("app-title")), font(&ui_font, 64.0, 800), TextColor(TEXT)));
                col.spawn((
                    Node { width: Val::Px(120.0), height: Val::Px(3.0), margin: UiRect::vertical(Val::Px(10.0)), ..default() },
                    BackgroundColor(ACCENT),
                ));
                col.spawn((
                    Text::new(t("app-tagline")),
                    font(&ui_font, 16.0, 400),
                    TextColor(TEXT_DIM),
                    Node { margin: UiRect::bottom(Val::Px(56.0)), ..default() },
                ));
                if let Some((_, save)) = saves.0.first() {
                    let detail =
                        texts.format("menu-continue-detail", &[("name", Arg::from(save.name.clone())), ("date", Arg::from(saved_date(&texts, save.saved_at)))]);
                    menu_button(col, &ui_font, t("menu-continue"), Some(detail), MenuAction::Continue, 30.0);
                }
                menu_button(col, &ui_font, t("menu-new-game"), None, MenuAction::NewGame, 30.0);
                menu_button(col, &ui_font, t("menu-load-game"), None, MenuAction::LoadPage, 30.0);
                menu_button(col, &ui_font, t("menu-settings"), None, MenuAction::SettingsPage, 30.0);
                menu_button(col, &ui_font, t("menu-quit"), None, MenuAction::Quit, 30.0);
                col.spawn((
                    ErrorText,
                    Text::new(""),
                    font(&ui_font, 14.0, 500),
                    TextColor(Color::srgb(1.0, 0.5, 0.45)),
                    Node { margin: UiRect::top(Val::Px(18.0)), max_width: Val::Px(400.0), ..default() },
                ));
                col.spawn(Node { flex_grow: 1.0, ..default() });
                col.spawn((
                    Text::new(texts.format("menu-version", &[("version", Arg::from(env!("CARGO_PKG_VERSION")))])),
                    font(&ui_font, 12.0, 400),
                    TextColor(TEXT_DIM),
                ));
            });
            // Bord de la colonne fondu dans l'image (pas d'arête franche).
            let shade = SHADE.to_srgba();
            for i in 0..12 {
                let fade = 1.0 - (i as f32 + 1.0) / 13.0;
                root.spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        left: Val::Px(520.0 + i as f32 * 14.0),
                        top: Val::Px(0.0),
                        bottom: Val::Px(0.0),
                        width: Val::Px(14.0),
                        ..default()
                    },
                    BackgroundColor(Color::srgba(shade.red, shade.green, shade.blue, shade.alpha * fade * fade)),
                ));
            }
            root.spawn((
                Text::new(t("menu-studio")),
                font(&ui_font, 13.0, 600),
                TextColor(TEXT.with_alpha(0.8)),
                Node { position_type: PositionType::Absolute, right: Val::Px(28.0), bottom: Val::Px(20.0), ..default() },
            ));
            // Page de droite (chargement, réglages), remplie à la demande.
            root.spawn((
                PagePanel,
                Node {
                    position_type: PositionType::Absolute,
                    right: Val::Percent(6.0),
                    top: Val::Percent(14.0),
                    width: Val::Px(560.0),
                    max_height: Val::Percent(72.0),
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::all(Val::Px(26.0)),
                    row_gap: Val::Px(6.0),
                    border_radius: BorderRadius::all(Val::Px(14.0)),
                    overflow: Overflow::clip(),
                    display: Display::None,
                    ..default()
                },
                BackgroundColor(SHADE.with_alpha(0.9)),
            ));
        });
}

fn animate_backdrop(time: Res<Time>, mut backdrop: Query<&mut Node, With<Backdrop>>) {
    // Travelling lent et continu (40 s par aller-retour) : la ville respire.
    let k = (time.elapsed_secs() * std::f32::consts::TAU / 40.0).sin() * 0.5 + 0.5;
    let zoom = 104.0 + 6.0 * k;
    for mut node in &mut backdrop {
        node.width = Val::Percent(zoom);
        node.height = Val::Percent(zoom);
        node.left = Val::Percent(-(zoom - 100.0) * 0.3);
        node.top = Val::Percent(-(zoom - 100.0) * 0.5);
    }
}

fn show_error(error: Res<MenuError>, mut texts: Query<&mut Text, With<ErrorText>>) {
    if !error.is_changed() {
        return;
    }
    for mut text in &mut texts {
        text.0 = error.0.clone().unwrap_or_default();
    }
}

#[allow(clippy::too_many_arguments)]
fn rebuild_page(
    mut commands: Commands,
    page: Res<MenuPage>,
    settings: Res<PlayerSettings>,
    saves: Res<SaveList>,
    ui_font: Res<HudFont>,
    texts: Res<Texts>,
    adapter: Option<Res<RenderAdapterInfo>>,
    new_game: Res<NewGame>,
    mut panels: Query<(Entity, &mut Node), With<PagePanel>>,
) {
    if !page.is_changed() && !settings.is_changed() && !(new_game.is_changed() && *page == MenuPage::NewGame) {
        return;
    }
    let Ok((panel, mut node)) = panels.single_mut() else { return };
    commands.entity(panel).despawn_related::<Children>();
    node.display = if *page == MenuPage::None { Display::None } else { Display::Flex };
    node.width = Val::Px(if *page == MenuPage::NewGame { 690.0 } else { 560.0 });
    let t = |key: &str| texts.text(key);
    commands.entity(panel).with_children(|p| match *page {
        MenuPage::None => {}
        MenuPage::NewGame => new_game_panel(p, &ui_font, &texts, &new_game),
        MenuPage::Load => {
            p.spawn((Text::new(t("load-title")), font(&ui_font, 28.0, 700), TextColor(TEXT), Node { margin: UiRect::bottom(Val::Px(12.0)), ..default() }));
            if saves.0.is_empty() {
                p.spawn((Text::new(t("load-empty")), font(&ui_font, 15.0, 400), TextColor(TEXT_DIM)));
            }
            for (i, (_, save)) in saves.0.iter().enumerate().take(8) {
                let detail = texts.format(
                    "load-entry-detail",
                    &[("game_date", Arg::from(game_date(&texts, save.tick))), ("date", Arg::from(saved_date(&texts, save.saved_at)))],
                );
                menu_button(p, &ui_font, save.name.clone(), Some(detail), MenuAction::LoadSave(i), 20.0);
            }
        }
        MenuPage::Settings => {
            let s = &settings.0;
            let on_off = |v: bool| if v { t("settings-on") } else { t("settings-off") };
            p.spawn((Text::new(t("settings-title")), font(&ui_font, 28.0, 700), TextColor(TEXT), Node { margin: UiRect::bottom(Val::Px(12.0)), ..default() }));
            let integrated = integrated_gpu(adapter.as_deref());
            let quality = match s.quality {
                session::Quality::Auto => {
                    texts.format("quality-auto", &[("resolved", Arg::from(t(&format!("quality-{}", s.quality.resolve(integrated).name()))))])
                }
                q => t(&format!("quality-{}", q.name())),
            };
            let gpu_name = adapter.as_ref().map_or_else(String::new, |a| a.name.clone());
            let gpu = if integrated { texts.format("settings-gpu-integrated", &[("name", Arg::from(gpu_name))]) } else { gpu_name };
            let rows = [
                (t("settings-quality"), quality, MenuAction::CycleQuality),
                (t("settings-fullscreen"), on_off(s.fullscreen), MenuAction::ToggleFullscreen),
                (t("settings-day-night"), on_off(s.day_night), MenuAction::ToggleDayNight),
                (t("settings-ui-scale"), texts.format("settings-percent", &[("value", Arg::from(s.ui_scale_percent))]), MenuAction::CycleUiScale),
                (t("settings-language"), t(&format!("language-{}", s.language)), MenuAction::CycleLanguage),
                (t("settings-music"), texts.format("settings-percent", &[("value", Arg::from(s.music_percent))]), MenuAction::CycleMusic),
                (t("settings-ambience"), texts.format("settings-percent", &[("value", Arg::from(s.ambience_percent))]), MenuAction::CycleAmbience),
                (t("settings-gpu"), gpu, MenuAction::Info),
            ];
            for (label, value, action) in rows {
                menu_button(p, &ui_font, label, Some(value), action, 20.0);
            }
        }
    });
}

fn new_game_panel(p: &mut ChildSpawnerCommands, ui_font: &HudFont, texts: &Texts, game: &NewGame) {
    let t = |key: &str| texts.text(key);
    p.spawn((Text::new(t("new-title")), font(ui_font, 28.0, 700), TextColor(TEXT), Node { margin: UiRect::bottom(Val::Px(8.0)), ..default() }));
    p.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(14.0), ..default() }).with_children(|row| {
        row.spawn(Node { flex_direction: FlexDirection::Column, width: Val::Px(304.0), row_gap: Val::Px(2.0), ..default() }).with_children(|col| {
            for map in MapType::ALL {
                let [name, detail] = map.message_keys();
                let tint = if map == game.map { ACCENT } else { TEXT };
                menu_button_tinted(col, ui_font, t(name), Some(t(detail)), MenuAction::PickMap(map), 20.0, tint);
            }
            let seed = texts.format("new-seed", &[("seed", Arg::from(game.seed.to_string()))]);
            menu_button(col, ui_font, seed, Some(t("new-seed-hint")), MenuAction::RandomSeed, 18.0);
            let (mode, hint) = if game.unlocked { ("new-unlocked-on", "new-unlocked-on-hint") } else { ("new-unlocked-off", "new-unlocked-off-hint") };
            menu_button(col, ui_font, t(mode), Some(t(hint)), MenuAction::ToggleUnlocked, 18.0);
            menu_button_tinted(col, ui_font, t("new-start"), None, MenuAction::StartGame, 24.0, ACCENT);
        });
        row.spawn(Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(3.0), ..default() }).with_children(|col| {
            let side = Val::Px(320.0);
            let Some((image, stats)) = game.ready() else {
                col.spawn((
                    Node {
                        width: side,
                        height: side,
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        border_radius: BorderRadius::all(Val::Px(8.0)),
                        ..default()
                    },
                    BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.06)),
                ))
                .with_children(|b| {
                    b.spawn((Text::new(t("new-generating")), font(ui_font, 15.0, 500), TextColor(TEXT_DIM)));
                });
                return;
            };
            col.spawn((ImageNode::new(image.clone()), Node { width: side, height: side, margin: UiRect::bottom(Val::Px(6.0)), ..default() }));
            let Some(stats) = stats else {
                col.spawn((Text::new(t("new-generating")), font(ui_font, 15.0, 500), TextColor(TEXT_DIM)));
                return;
            };
            let percent = |v: u32| texts.format("new-percent", &[("value", Arg::from(v))]);
            let km2 = (f64::from(stats.area_km2) * 10.0).round() / 10.0;
            let rows = [
                ("new-area", texts.format("new-area-value", &[("km2", Arg::from(km2))])),
                ("new-buildable", percent(stats.buildable_percent)),
                ("new-water", percent(stats.water_percent)),
                ("new-forest", percent(stats.forest_percent)),
                ("new-highest", texts.format("new-highest-value", &[("meters", Arg::from(stats.highest_m))])),
                ("new-tributaries", stats.tributaries.to_string()),
            ];
            for (label, value) in rows {
                col.spawn(Node { flex_direction: FlexDirection::Row, justify_content: JustifyContent::SpaceBetween, width: side, ..default() }).with_children(
                    |line| {
                        line.spawn((Text::new(t(label)), font(ui_font, 14.0, 400), TextColor(TEXT_DIM)));
                        line.spawn((Text::new(value), font(ui_font, 14.0, 600), TextColor(TEXT)));
                    },
                );
            }
        });
    });
}

/// Saisie de la graine au clavier et préparation de l'aperçu.
fn new_game_page(page: Res<MenuPage>, time: Res<Time>, keys: Res<ButtonInput<Key>>, mut game: ResMut<NewGame>, mut images: ResMut<Assets<Image>>) {
    if *page != MenuPage::NewGame {
        return;
    }
    for key in keys.get_just_pressed() {
        match key {
            Key::Character(c) => {
                let Some(digit) = c.parse::<u64>().ok().filter(|d| *d < 10) else { continue };
                let typed = if game.fresh { digit } else { game.seed * 10 + digit };
                if typed < SEED_LIMIT {
                    let map = game.map;
                    game.fresh = false;
                    game.set(map, typed);
                }
            }
            Key::Backspace => {
                let (map, seed) = (game.map, game.seed / 10);
                game.fresh = false;
                game.set(map, seed);
            }
            _ => {}
        }
    }
    // L'ébauche n'écrase jamais l'aperçu complet de la même carte.
    let take = |job: &Option<PreviewJob>| job.as_ref().and_then(|job| job.lock().ok().and_then(|mut slot| slot.take()));
    let quiet = game.bypass_change_detection();
    quiet.idle += time.delta_secs();
    let (draft, full) = (take(&quiet.draft), take(&quiet.job));
    if draft.is_some() {
        quiet.draft = None;
    }
    if full.is_some() {
        quiet.job = None;
    }
    let mut fresh = None;
    for (map, seed, preview) in [draft, full].into_iter().flatten() {
        let wanted = (map, seed) == (quiet.map, quiet.seed);
        let better = quiet.ready().is_none_or(|(_, stats)| stats.is_none());
        if wanted && better {
            fresh = Some((map, seed, preview));
        }
    }
    // Rien de neuf à montrer : on ne refait pas la page.
    if quiet.idle > 0.2 && quiet.ready().is_none() && fresh.is_none() && quiet.draft.is_none() {
        let (map, seed) = (quiet.map, quiet.seed);
        quiet.draft = Some(spawn_preview(map, seed, move || map_preview::draft(map, seed)));
    }
    let missing = quiet.ready().is_none_or(|(_, stats)| stats.is_none()) && fresh.as_ref().is_none_or(|(_, _, p)| p.stats.is_none());
    if quiet.job.is_none() && missing && quiet.idle > 0.6 {
        let (map, seed) = (quiet.map, quiet.seed);
        quiet.job = Some(spawn_preview(map, seed, move || {
            let mut world = crate::scene::large_map_world(map, seed);
            session::remember(session::map_scenario(map, seed, false), world.clone());
            world.tick();
            map_preview::preview(&world)
        }));
    }
    if let Some((map, seed, preview)) = fresh {
        let size = bevy::render::render_resource::Extent3d { width: map_preview::SIZE, height: map_preview::SIZE, depth_or_array_layers: 1 };
        let image = images.add(Image::new(
            size,
            bevy::render::render_resource::TextureDimension::D2,
            preview.pixels,
            bevy::render::render_resource::TextureFormat::Rgba8UnormSrgb,
            bevy::asset::RenderAssetUsages::RENDER_WORLD,
        ));
        game.shown = Some((map, seed, image, preview.stats));
    }
}

/// Prépare une image dans un fil d'exécution à part.
fn spawn_preview(map: MapType, seed: u64, build: impl FnOnce() -> MapPreview + Send + 'static) -> PreviewJob {
    let job: PreviewJob = Arc::new(Mutex::new(None));
    let slot = job.clone();
    std::thread::spawn(move || {
        let preview = build();
        if let Ok(mut slot) = slot.lock() {
            *slot = Some((map, seed, preview));
        }
    });
    job
}

fn menu_hover(windows: Query<&Window>, mut buttons: Query<(&mut MenuButton, &ComputedNode, &UiGlobalTransform, &mut BackgroundColor, &mut BorderColor)>) {
    let cursor = windows.iter().next().and_then(Window::physical_cursor_position);
    for (mut button, node, transform, mut color, mut border) in &mut buttons {
        let hovered = cursor.is_some_and(|c| node.size().x > 0.0 && node.contains_point(*transform, c));
        button.hovered = hovered;
        let (bg, edge) = if hovered { (ROW_HOVER, ACCENT) } else { (Color::NONE, Color::NONE) };
        if color.0 != bg {
            color.0 = bg;
            *border = BorderColor::all(edge);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn menu_clicks(
    mut commands: Commands,
    mouse: Res<ButtonInput<MouseButton>>,
    buttons: Query<&MenuButton>,
    mut page: ResMut<MenuPage>,
    saves: Res<SaveList>,
    mut settings: ResMut<PlayerSettings>,
    mut next: ResMut<NextState<AppState>>,
    mut exit: MessageWriter<AppExit>,
    mut pause: ResMut<PauseMenu>,
    sim: Option<ResMut<Sim>>,
    meta: Option<Res<SessionMeta>>,
    texts: Res<Texts>,
    feed: Option<ResMut<hud::Feed>>,
    mut error: ResMut<MenuError>,
    mut new_game: ResMut<NewGame>,
) {
    if !mouse.just_released(MouseButton::Left) {
        return;
    }
    let Some(action) = buttons.iter().find(|b| b.hovered).map(|b| b.action) else { return };
    match action {
        MenuAction::Continue => {
            if let Some((path, _)) = saves.0.first() {
                commands.insert_resource(LoadRequest::Load(path.clone()));
                error.0 = None;
                next.set(AppState::Loading);
            }
        }
        MenuAction::NewGame => {
            if *page == MenuPage::NewGame {
                *page = MenuPage::None;
            } else {
                new_game.randomize();
                *page = MenuPage::NewGame;
            }
        }
        MenuAction::PickMap(map) => {
            let seed = new_game.seed;
            new_game.set(map, seed);
        }
        MenuAction::RandomSeed => new_game.randomize(),
        MenuAction::ToggleUnlocked => new_game.unlocked = !new_game.unlocked,
        MenuAction::StartGame => {
            // Carte vierge (la démo pré-construite reste pour le tour de
            // captures). Quelques ticks pour poser la route d'entrée.
            let scenario = session::map_scenario(new_game.map, new_game.seed, new_game.unlocked);
            commands.insert_resource(LoadRequest::New { scenario, ticks: 2 });
            error.0 = None;
            next.set(AppState::Loading);
        }
        MenuAction::LoadSave(i) => {
            if let Some((path, _)) = saves.0.get(i) {
                commands.insert_resource(LoadRequest::Load(path.clone()));
                error.0 = None;
                next.set(AppState::Loading);
            }
        }
        MenuAction::LoadPage => *page = if *page == MenuPage::Load { MenuPage::None } else { MenuPage::Load },
        MenuAction::SettingsPage => *page = if *page == MenuPage::Settings { MenuPage::None } else { MenuPage::Settings },
        MenuAction::Quit => {
            exit.write(AppExit::Success);
        }
        MenuAction::ToggleFullscreen => settings.0.fullscreen = !settings.0.fullscreen,
        MenuAction::ToggleDayNight => settings.0.day_night = !settings.0.day_night,
        MenuAction::CycleQuality => {
            let all = session::Quality::ALL;
            let i = all.iter().position(|q| *q == settings.0.quality).unwrap_or(0);
            settings.0.quality = all[(i + 1) % all.len()];
        }
        MenuAction::Info => {}
        MenuAction::CycleMusic => settings.0.music_percent = next_volume(settings.0.music_percent),
        MenuAction::CycleAmbience => settings.0.ambience_percent = next_volume(settings.0.ambience_percent),
        MenuAction::CycleUiScale => {
            let i = UI_SCALES.iter().position(|v| *v == settings.0.ui_scale_percent).unwrap_or(1);
            settings.0.ui_scale_percent = UI_SCALES[(i + 1) % UI_SCALES.len()];
        }
        MenuAction::CycleLanguage => {
            // Une seule langue livrée pour l'instant : le réglage reste prêt.
            let dir = std::path::Path::new("locales");
            let languages = city_i18n::available_languages(dir);
            let i = languages.iter().position(|l| *l == settings.0.language).unwrap_or(0);
            settings.0.language = languages.get((i + 1) % languages.len().max(1)).cloned().unwrap_or_else(|| "en".into());
        }
        MenuAction::Resume => pause.toggle_requested = true,
        MenuAction::Save => {
            if let (Some(sim), Some(meta)) = (sim.as_ref(), meta.as_ref()) {
                let saved = session::save_world(&sim.world, &meta.scenario, meta.skip, &meta.name, &session::saves_dir());
                if let Some(mut feed) = feed {
                    match saved {
                        Ok(_) => feed.push(texts.text("pause-saved"), false),
                        Err(_) => feed.push(texts.text("pause-save-failed"), true),
                    }
                }
            }
            pause.toggle_requested = true;
        }
        MenuAction::MainMenu => next.set(AppState::MainMenu),
    }
}

// ------------------------------------------------------------- chargement

fn start_loading(mut commands: Commands, request: Option<Res<LoadRequest>>, ui_font: Res<HudFont>, texts: Res<Texts>, art: Res<MenuArt>) {
    let request = request.map_or(LoadRequest::New { scenario: "demo".into(), ticks: session::NEW_GAME_TICKS }, |r| r.clone());
    let progress = Arc::new(AtomicU32::new(0));
    let result = Arc::new(Mutex::new(None));
    let replay = matches!(request, LoadRequest::Load(_));
    {
        let (progress, result) = (progress.clone(), result.clone());
        let taken: Vec<String> = session::list_saves(&session::saves_dir()).into_iter().map(|(_, save)| save.name).collect();
        let name = session::free_name(&texts.text("default-city-name"), &taken);
        // La génération et la simulation tournent à part : l'écran reste fluide.
        std::thread::spawn(move || {
            let mut report = |p: f32| progress.store(p.to_bits(), Ordering::Relaxed);
            let outcome = match request {
                LoadRequest::New { scenario, ticks } => session::new_game(&scenario, &name, ticks, &mut report),
                LoadRequest::Load(path) => std::fs::read_to_string(&path)
                    .map_err(|e| e.to_string())
                    .and_then(|text| SaveGame::from_text(&text))
                    .and_then(|save| session::load(&save, &mut report)),
            };
            if let Ok(mut slot) = result.lock() {
                *slot = Some(outcome);
            }
        });
    }
    commands.insert_resource(LoadingJob { progress, result, elapsed: 0.0, shown: 0.0, replay, phase: 0 });

    let t = |key: &str| texts.text(key);
    commands
        .spawn((DespawnOnExit(AppState::Loading), Node { width: Val::Percent(100.0), height: Val::Percent(100.0), ..default() }, BackgroundColor(Color::BLACK)))
        .with_children(|root| {
            root.spawn((
                ImageNode::new(art.loading.clone()),
                Node { position_type: PositionType::Absolute, width: Val::Percent(100.0), height: Val::Percent(100.0), ..default() },
            ));
            root.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(0.0),
                    right: Val::Px(0.0),
                    bottom: Val::Px(0.0),
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::new(Val::Percent(8.0), Val::Percent(8.0), Val::Px(28.0), Val::Px(44.0)),
                    row_gap: Val::Px(10.0),
                    ..default()
                },
                BackgroundColor(SHADE),
            ))
            .with_children(|band| {
                band.spawn((Text::new(t("app-title")), font(&ui_font, 40.0, 800), TextColor(TEXT)));
                band.spawn(Node { flex_direction: FlexDirection::Row, justify_content: JustifyContent::SpaceBetween, ..default() }).with_children(|row| {
                    row.spawn((LoadingLabel, Text::new(t("loading-generating")), font(&ui_font, 16.0, 500), TextColor(TEXT_DIM)));
                    row.spawn((LoadingPercent, Text::new("0%"), font(&ui_font, 16.0, 700), TextColor(TEXT)));
                });
                band.spawn((
                    Node { width: Val::Percent(100.0), height: Val::Px(6.0), border_radius: BorderRadius::all(Val::Px(3.0)), ..default() },
                    BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.14)),
                ))
                .with_children(|track| {
                    track.spawn((
                        LoadingBar,
                        Node { width: Val::Percent(0.0), height: Val::Percent(100.0), border_radius: BorderRadius::all(Val::Px(3.0)), ..default() },
                        BackgroundColor(ACCENT),
                    ));
                });
                band.spawn((
                    LoadingTip,
                    Text::new(t("tip-1")),
                    font(&ui_font, 14.0, 400),
                    TextColor(TEXT_DIM),
                    Node { margin: UiRect::top(Val::Px(8.0)), ..default() },
                ));
            });
        });
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn loading(
    mut commands: Commands,
    time: Res<Time>,
    job: Option<ResMut<LoadingJob>>,
    texts: Res<Texts>,
    build: Option<Res<BuildScene>>,
    mut next: ResMut<NextState<AppState>>,
    mut error: ResMut<MenuError>,
    mut bar: Query<&mut Node, With<LoadingBar>>,
    mut label: Query<&mut Text, (With<LoadingLabel>, Without<LoadingPercent>, Without<LoadingTip>)>,
    mut percent: Query<&mut Text, (With<LoadingPercent>, Without<LoadingLabel>, Without<LoadingTip>)>,
    mut tip: Query<&mut Text, (With<LoadingTip>, Without<LoadingLabel>, Without<LoadingPercent>)>,
) {
    let Some(mut job) = job else { return };
    job.elapsed += time.delta_secs();
    let raw = f32::from_bits(job.progress.load(Ordering::Relaxed));
    // Phase 0 : la partie se prépare à part.
    if job.phase == 0 {
        let done = job.result.lock().ok().and_then(|mut slot| slot.take());
        match done {
            Some(Ok(session)) => {
                let tour_active = std::env::var_os("CITYMAYOR_TOUR").is_some() || crate::viewer::bench_mode();
                commands.insert_resource(crate::viewer::Tour::new(tour_active, &session.world));
                commands.insert_resource(SessionMeta { scenario: session.scenario.clone(), skip: session.skip, name: session.name.clone() });
                commands.insert_resource(Sim::new(session.world));
                commands.insert_resource(BuildScene);
                job.phase = 1;
            }
            Some(Err(reason)) => {
                error.0 = Some(texts.format("error-load-failed", &[("reason", Arg::from(reason))]));
                commands.remove_resource::<LoadingJob>();
                next.set(AppState::MainMenu);
                return;
            }
            None => {}
        }
    } else if job.phase == 1 && build.is_none() {
        // `setup` a construit la scène (il retire `BuildScene`).
        job.phase = 2;
    }
    let target = match job.phase {
        0 => raw * 0.85,
        1 => 0.92,
        _ => 1.0,
    };
    // La barre rejoint sa cible en douceur, jamais en arrière.
    let shown = job.shown + (target - job.shown) * (time.delta_secs() * 4.0).min(1.0);
    job.shown = shown.max(job.shown);
    let key = match job.phase {
        0 if raw < 0.03 => "loading-generating",
        0 if job.replay => "loading-replaying",
        0 => "loading-simulating",
        1 => "loading-building",
        _ => "loading-ready",
    };
    for mut node in &mut bar {
        node.width = Val::Percent(job.shown * 100.0);
    }
    let set = |text: &mut Text, value: String| {
        if text.0 != value {
            text.0 = value;
        }
    };
    for mut text in &mut label {
        set(&mut text, texts.text(key));
    }
    for mut text in &mut percent {
        set(&mut text, format!("{:.0}%", job.shown * 100.0));
    }
    let tip_index = (job.elapsed / 5.0) as usize % 8 + 1;
    for mut text in &mut tip {
        set(&mut text, texts.text(&format!("tip-{tip_index}")));
    }
    // Non passable : on n'écoute aucune touche, et l'écran reste au moins
    // `MIN_LOADING_S` (pas de clignotement sur une machine rapide).
    if job.phase == 2 && job.elapsed >= MIN_LOADING_S && job.shown > 0.97 {
        commands.remove_resource::<LoadingJob>();
        next.set(AppState::InGame);
    }
}

// ------------------------------------------------------------- en partie

#[allow(clippy::too_many_arguments)]
fn pause_menu(
    mut commands: Commands,
    mut pause: ResMut<PauseMenu>,
    mut sim: ResMut<Sim>,
    roots: Query<Entity, With<PauseRoot>>,
    ui_font: Res<HudFont>,
    texts: Res<Texts>,
    tour: Res<crate::viewer::Tour>,
) {
    if !pause.toggle_requested || tour.active {
        pause.toggle_requested = false;
        return;
    }
    pause.toggle_requested = false;
    pause.open = !pause.open;
    if !pause.open {
        for root in &roots {
            commands.entity(root).despawn();
        }
        sim.speed = pause.resume_speed.max(1);
        return;
    }
    pause.resume_speed = sim.speed;
    sim.speed = 0;
    let t = |key: &str| texts.text(key);
    commands
        .spawn((
            PauseRoot,
            hud::Blocker,
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.55)),
            GlobalZIndex(10),
        ))
        .with_children(|root| {
            root.spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::all(Val::Px(30.0)),
                    row_gap: Val::Px(4.0),
                    min_width: Val::Px(360.0),
                    border_radius: BorderRadius::all(Val::Px(16.0)),
                    ..default()
                },
                BackgroundColor(SHADE),
            ))
            .with_children(|panel| {
                panel.spawn((
                    Text::new(t("pause-title")),
                    font(&ui_font, 34.0, 800),
                    TextColor(TEXT),
                    Node { margin: UiRect::bottom(Val::Px(16.0)), ..default() },
                ));
                menu_button(panel, &ui_font, t("pause-resume"), None, MenuAction::Resume, 22.0);
                menu_button(panel, &ui_font, t("pause-save"), None, MenuAction::Save, 22.0);
                menu_button(panel, &ui_font, t("pause-main-menu"), None, MenuAction::MainMenu, 22.0);
                menu_button(panel, &ui_font, t("pause-quit"), None, MenuAction::Quit, 22.0);
            });
        });
}

/// Retour au menu : on démonte toute la scène (maillages, caméra, lumière,
/// interface) et les ressources de la partie.
#[allow(clippy::type_complexity)]
fn cleanup_game(
    mut commands: Commands,
    scene: Query<Entity, Or<(With<Mesh3d>, With<Camera3d>, With<DirectionalLight>)>>,
    ui_roots: Query<Entity, (With<Node>, Without<ChildOf>)>,
    mut pause: ResMut<PauseMenu>,
) {
    for entity in scene.iter().chain(ui_roots.iter()) {
        commands.entity(entity).try_despawn();
    }
    *pause = PauseMenu::default();
    commands.remove_resource::<Sim>();
    commands.remove_resource::<SessionMeta>();
    commands.insert_resource(hud::Tools::default());
    commands.insert_resource(hud::Feed::default());
    crate::viewer::reset_game_resources(&mut commands);
}

/// Volume suivant (cycle 0 → 25 → … → 100 → 0).
fn next_volume(v: u8) -> u8 {
    let i = VOLUME_STEPS.iter().position(|s| *s >= v).unwrap_or(0);
    if VOLUME_STEPS[i] == v { VOLUME_STEPS[(i + 1) % VOLUME_STEPS.len()] } else { VOLUME_STEPS[i] }
}

#[cfg(test)]
mod tests {
    use super::civil;

    #[test]
    fn unix_dates_are_civil_dates() {
        assert_eq!(civil(0), (1970, 1, 1, 0, 0));
        assert_eq!(civil(951_782_400), (2000, 2, 29, 0, 0));
        assert_eq!(civil(1_795_712_912), (2026, 11, 26, 17, 8));
    }
}

// ------------------------------------------------------------ test scripté

/// Parcours des écrans sans souris (`CITYMAYOR_SCREENS=1`) : studio, menu,
/// réglages, chargement (petit pâté), partie, pause, sauvegarde, retour au
/// menu (« Continuer » apparaît), avec une capture à chaque étape.
#[derive(Resource, Debug, Default)]
pub struct ScreensTest {
    step: usize,
    elapsed: f32,
    shot: bool,
}

#[allow(clippy::too_many_arguments)]
fn screens_test(
    mut commands: Commands,
    time: Res<Time>,
    mut test: ResMut<ScreensTest>,
    state: Res<State<AppState>>,
    mut next: ResMut<NextState<AppState>>,
    mut page: ResMut<MenuPage>,
    mut pause: ResMut<PauseMenu>,
    mut new_game: ResMut<NewGame>,
    sim: Option<Res<Sim>>,
    meta: Option<Res<SessionMeta>>,
    mut exit: MessageWriter<AppExit>,
) {
    test.elapsed += time.delta_secs();
    // (état attendu, délai avant capture, nom)
    let steps: [(AppState, f32, &str); 8] = [
        (AppState::Splash, 1.6, "1-studio"),
        (AppState::MainMenu, 2.0, "2-menu"),
        (AppState::MainMenu, 1.0, "3-reglages"),
        (AppState::MainMenu, 14.0, "3b-nouvelle-partie"),
        (AppState::Loading, 1.5, "4-chargement"),
        (AppState::InGame, 3.0, "5-partie"),
        (AppState::InGame, 1.0, "6-pause"),
        (AppState::MainMenu, 2.0, "7-menu-continuer"),
    ];
    let Some(&(expected, delay, name)) = steps.get(test.step) else {
        exit.write(AppExit::Success);
        return;
    };
    if *state.get() != expected {
        test.elapsed = 0.0;
        return;
    }
    if test.elapsed > delay && !test.shot {
        test.shot = true;
        commands
            .spawn(bevy::render::view::screenshot::Screenshot::primary_window())
            .observe(bevy::render::view::screenshot::save_to_disk(format!("citymayor-ecran-{name}.png")));
    }
    if test.elapsed < delay + 0.6 {
        return;
    }
    // Action pour passer à l'étape suivante.
    match test.step {
        1 => *page = MenuPage::Settings,
        2 => {
            new_game.set(MapType::Coast, 2);
            *page = MenuPage::NewGame;
        }
        3 => {
            commands.insert_resource(LoadRequest::New { scenario: "block".into(), ticks: 600 });
            next.set(AppState::Loading);
        }
        5 => pause.toggle_requested = true,
        6 => {
            if let (Some(sim), Some(meta)) = (sim, meta) {
                let _ = session::save_world(&sim.world, &meta.scenario, meta.skip, &meta.name, &session::saves_dir());
            }
            next.set(AppState::MainMenu);
        }
        _ => {}
    }
    test.step += 1;
    test.elapsed = 0.0;
    test.shot = false;
}

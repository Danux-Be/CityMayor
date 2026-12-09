//! CityMayor Launcher : une petite fenêtre qui s'ouvre tout de suite et met
//! le jeu en route. Elle suit le démarrage du jeu (plusieurs secondes de
//! chargement et de compilation des shaders), règle les graphismes avant
//! qu'il ne charge (avec une suggestion selon la carte graphique), lance un
//! test graphique qui dit si un préréglage est fluide, et montre les
//! versions publiées sur GitHub avec leurs notes.
//!
//! Il vit à côté de `city-viewer` et partage ses réglages (`settings.cfg`).
//! Les morceaux : `game` lance le jeu et lit ses étapes, `releases` parle à
//! GitHub, `config` garde ce qui est propre au lanceur, `style` dessine.
//!
//! `--play` : lance le jeu dès l'ouverture (raccourci de bureau).
//! `--update` : installe la dernière version dès qu'elle est connue.
//!
//! `CITYMAYOR_LAUNCHER_SHOT=page.png` (et `CITYMAYOR_LAUNCHER_PAGE=home`,
//! `graphics`, `updates` ou `settings`) : capture d'une page, puis sortie.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod config;
mod game;
mod releases;
mod style;
mod system;
mod update;

use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use city_i18n::{Arg, Localizer};
use city_render::progress::{Bench, Stage, Verdict};
use city_render::session::{GraphicsProfile, Quality, Settings, UI_SCALES, VOLUME_STEPS};
use eframe::egui::{self, Align2, Color32, CornerRadius, Rect, ResizeDirection, Sense, Ui, ViewportCommand, pos2, vec2};
use eframe::wgpu;

use config::Config;
use releases::Release;
use style::{ACCENT, BAD, DIM, FAINT, OK, TEXT, WARN};

const BACKGROUND: &[u8] = include_bytes!("../../render/assets/menu/menu.jpg");
const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Préréglages testables, du plus léger au plus lourd.
const LEVELS: [Quality; 4] = [Quality::Low, Quality::Medium, Quality::High, Quality::Ultra];

fn main() -> eframe::Result {
    let viewport = egui::ViewportBuilder::default()
        .with_title("CityMayor Launcher")
        .with_app_id("citymayor-launcher")
        .with_inner_size([1140.0, 720.0])
        .with_min_inner_size([960.0, 620.0])
        // Notre propre barre de titre.
        .with_decorations(false)
        .with_resizable(true);
    let mut options = eframe::NativeOptions { viewport, centered: true, ..Default::default() };
    // Sans synchro : une fenêtre couverte par le jeu (Wayland) attendrait le
    // compositeur à chaque image et ne suivrait plus le démarrage.
    options.wgpu_options.surface.present_mode = wgpu::PresentMode::AutoNoVsync;
    eframe::run_native(
        "CityMayor Launcher",
        options,
        Box::new(|cc| {
            let adapter = cc.wgpu_render_state.as_ref().map(|rs| rs.adapter.get_info());
            Ok(Box::new(App::new(&cc.egui_ctx, adapter)))
        }),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Home,
    Graphics,
    Updates,
    Settings,
}

impl Page {
    fn from_env() -> Self {
        match std::env::var("CITYMAYOR_LAUNCHER_PAGE").as_deref() {
            Ok("graphics") => Self::Graphics,
            Ok("updates") => Self::Updates,
            Ok("settings") => Self::Settings,
            _ => Self::Home,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GpuKind {
    Dedicated,
    Integrated,
    Software,
}

#[derive(Clone, Debug)]
struct Gpu {
    name: String,
    kind: GpuKind,
    backend: String,
}

impl Gpu {
    fn of(info: &wgpu::AdapterInfo) -> Self {
        let kind = match info.device_type {
            wgpu::DeviceType::IntegratedGpu => GpuKind::Integrated,
            wgpu::DeviceType::Cpu => GpuKind::Software,
            _ => GpuKind::Dedicated,
        };
        Self { name: info.name.clone(), kind, backend: format!("{:?}", info.backend) }
    }

    /// Ce que le jeu choisit en `Auto` (même règle : `Quality::resolve`).
    fn suggested(&self) -> Quality {
        Quality::Auto.resolve(self.kind != GpuKind::Dedicated)
    }
}

enum Releases {
    Unknown,
    /// En cours de demande ; la liste d'avant reste affichée.
    Checking(Receiver<Result<Vec<Release>, String>>, Vec<Release>),
    Ready(Vec<Release>),
    Failed(String, Vec<Release>),
}

impl Releases {
    fn list(&self) -> &[Release] {
        match self {
            Self::Unknown => &[],
            Self::Checking(_, list) | Self::Ready(list) | Self::Failed(_, list) => list,
        }
    }
}

/// Ce que fait le jeu pour nous.
enum Task {
    Idle,
    Playing { run: game::Running, ready_at: Option<Instant> },
    Testing { run: game::Running, quality: Quality, result: Option<Bench> },
}

/// Recherche du meilleur préréglage.
#[derive(Debug, Default)]
struct Plan {
    tested: Vec<(Quality, Option<Bench>)>,
    best: Option<Quality>,
}

impl Plan {
    fn smooth(&self, q: Quality) -> Option<bool> {
        self.tested.iter().find(|(t, _)| *t == q).map(|(_, b)| b.is_some_and(|b| b.verdict() == Verdict::Smooth))
    }

    /// Préréglage à tester après `last` : on monte tant que c'est fluide, on
    /// descend sinon ; `None` quand c'est tranché.
    fn next(&self, last: Quality) -> Option<Quality> {
        let k = LEVELS.iter().position(|q| *q == last)?;
        let candidate = if self.smooth(last)? { LEVELS.get(k + 1) } else { k.checked_sub(1).and_then(|j| LEVELS.get(j)) };
        candidate.copied().filter(|q| self.smooth(*q).is_none())
    }

    /// Le plus lourd des fluides, sinon le plus lourd des jouables, sinon Bas.
    fn conclude(&self) -> Quality {
        let best = |v: Verdict| {
            self.tested.iter().filter(|(_, b)| b.is_some_and(|b| b.verdict() >= v)).map(|(q, _)| *q).max_by_key(|q| LEVELS.iter().position(|l| l == q))
        };
        best(Verdict::Smooth).or_else(|| best(Verdict::Playable)).unwrap_or(Quality::Low)
    }
}

struct App {
    texts: Localizer,
    cfg: Config,
    cfg_path: PathBuf,
    settings: Settings,
    settings_path: PathBuf,
    page: Page,
    game: PathBuf,
    gpu: Option<Gpu>,
    releases: Releases,
    task: Task,
    plan: Option<Plan>,
    /// Message de la barre du bas (texte, erreur ?).
    message: Option<(String, bool)>,
    background: egui::TextureHandle,
    /// Capture demandée (`CITYMAYOR_LAUNCHER_SHOT`).
    shot: Option<PathBuf>,
    shot_requested: bool,
    /// Installation d'une mise à jour : version, suivi, dernier état.
    install: Option<(String, Receiver<update::Progress>, update::Progress)>,
    /// `--update` : installer dès que la liste des versions arrive.
    update_asked: bool,
    opened: Instant,
}

impl App {
    fn new(ctx: &egui::Context, adapter: Option<wgpu::AdapterInfo>) -> Self {
        style::install(ctx);
        let picture = image::load_from_memory(BACKGROUND).map(|i| i.to_rgba8()).unwrap_or_default();
        let size = [picture.width() as usize, picture.height() as usize];
        let background = ctx.load_texture("background", egui::ColorImage::from_rgba_unmultiplied(size, picture.as_raw()), egui::TextureOptions::LINEAR);
        let cfg_path = Config::path();
        let cfg = Config::load(&cfg_path);
        let settings_path = Settings::path();
        let shot = std::env::var_os("CITYMAYOR_LAUNCHER_SHOT").map(PathBuf::from);
        let mut app = Self {
            texts: Localizer::english(),
            settings: Settings::load(&settings_path),
            settings_path,
            page: if shot.is_some() { Page::from_env() } else { Page::Home },
            game: game::game_path(),
            gpu: adapter.as_ref().map(Gpu::of),
            releases: Releases::Unknown,
            task: Task::Idle,
            plan: None,
            message: None,
            background,
            shot,
            shot_requested: false,
            opened: Instant::now(),
            install: None,
            update_asked: std::env::args().any(|a| a == "--update"),
            cfg,
            cfg_path,
        };
        if app.cfg.check_updates || app.shot.is_some() || app.update_asked {
            app.check_releases(ctx);
        }
        // Restes d'une mise à jour : anciens fichiers, dossier de travail.
        if let Some(dir) = update::install_dir() {
            update::cleanup(&dir);
        }
        if std::env::args().any(|a| a == "--play") {
            app.play(ctx);
        }
        app
    }

    fn t(&self, key: &str) -> String {
        self.texts.text(key)
    }

    fn f(&self, key: &str, args: &[(&str, Arg)]) -> String {
        self.texts.format(key, args)
    }

    fn quality_name(&self, q: Quality) -> String {
        match q {
            Quality::Auto => self.f("quality-auto", &[("resolved", Arg::from(self.t(&format!("quality-{}", self.resolved(q).name()))))]),
            other => self.t(&format!("quality-{}", other.name())),
        }
    }

    /// Préréglage effectif (`Auto` selon la carte).
    fn resolved(&self, q: Quality) -> Quality {
        q.resolve(self.gpu.as_ref().is_some_and(|g| g.kind != GpuKind::Dedicated))
    }

    fn save_settings(&mut self) {
        if let Err(e) = self.settings.save(&self.settings_path) {
            self.message = Some((e.to_string(), true));
        }
    }

    fn save_config(&mut self) {
        if let Err(e) = self.cfg.save(&self.cfg_path) {
            self.message = Some((e.to_string(), true));
        }
    }

    fn check_releases(&mut self, ctx: &egui::Context) {
        let ctx = ctx.clone();
        let rx = releases::fetch(move || ctx.request_repaint());
        let before = self.releases.list().to_vec();
        self.releases = Releases::Checking(rx, before);
    }

    fn busy(&self) -> bool {
        !matches!(self.task, Task::Idle) || self.installing()
    }

    /// Mise à jour en cours (ou installée, en attente de relance).
    fn installing(&self) -> bool {
        self.install.as_ref().is_some_and(|(_, _, p)| !matches!(p, update::Progress::Failed(_)))
    }

    /// Peut-on installer cette version sur place ? Sinon on ouvre sa page.
    fn installable(release: &Release) -> bool {
        release.package(&releases::platform()).is_some() && update::install_dir().is_some_and(|d| update::writable(&d))
    }

    fn update_to(&mut self, ctx: &egui::Context, release: &Release) {
        if self.busy() {
            if !self.installing() {
                self.message = Some((self.t("launcher-update-busy"), true));
            }
            return;
        }
        let (Some((archive, sum)), Some(dir)) = (release.package(&releases::platform()), update::install_dir().filter(|d| update::writable(d))) else {
            system::open(&release.url);
            self.message = Some((self.t("launcher-update-manual"), false));
            return;
        };
        let wake = {
            let ctx = ctx.clone();
            move || ctx.request_repaint()
        };
        let rx = update::start(archive.clone(), sum.clone(), dir, wake);
        self.message = None;
        self.install = Some((release.name.clone(), rx, update::Progress::Downloading(0, archive.size)));
    }

    /// Relance le lanceur installé, puis ferme celui-ci.
    fn restart(&mut self, ctx: &egui::Context, launcher: &std::path::Path) {
        match std::process::Command::new(launcher).spawn() {
            Ok(_) => ctx.send_viewport_cmd(ViewportCommand::Close),
            Err(e) => self.message = Some((self.f("launcher-update-failed", &[("reason", Arg::from(e.to_string()))]), true)),
        }
    }

    fn play(&mut self, ctx: &egui::Context) {
        if self.busy() {
            return;
        }
        if !self.game.exists() {
            self.message = Some((self.f("launcher-game-missing", &[("path", Arg::from(self.game.display().to_string()))]), true));
            return;
        }
        let wake = {
            let ctx = ctx.clone();
            move || ctx.request_repaint()
        };
        match game::spawn(&self.game, &[], wake) {
            Ok(run) => {
                self.message = None;
                self.task = Task::Playing { run, ready_at: None };
            }
            Err(e) => self.message = Some((self.f("launcher-game-start-failed", &[("reason", Arg::from(e.to_string()))]), true)),
        }
    }

    fn start_test(&mut self, ctx: &egui::Context, quality: Quality) {
        if self.busy() || !self.game.exists() {
            if !self.game.exists() {
                self.message = Some((self.f("launcher-game-missing", &[("path", Arg::from(self.game.display().to_string()))]), true));
            }
            return;
        }
        // Les réglages du joueur, au préréglage testé, dans un fichier à part.
        let path = self.cfg_path.with_file_name("bench-settings.cfg");
        let settings = Settings { quality, ..self.settings.clone() };
        if let Err(e) = settings.save(&path) {
            self.message = Some((e.to_string(), true));
            return;
        }
        let envs = [("CITYMAYOR_BENCH", "1".to_owned()), ("CITYMAYOR_NOVSYNC", "1".to_owned()), ("CITYMAYOR_CONFIG", path.display().to_string())];
        let wake = {
            let ctx = ctx.clone();
            move || ctx.request_repaint()
        };
        match game::spawn(&self.game, &envs, wake) {
            Ok(run) => {
                self.message = None;
                self.task = Task::Testing { run, quality, result: None };
            }
            Err(e) => self.message = Some((self.f("launcher-game-start-failed", &[("reason", Arg::from(e.to_string()))]), true)),
        }
    }

    fn cancel_test(&mut self) {
        if let Task::Testing { run, .. } = &self.task {
            run.kill();
        }
        self.plan = None;
    }

    /// Lit ce que disent le jeu et GitHub.
    fn poll(&mut self, ctx: &egui::Context) {
        if let Some((_, rx, state)) = &mut self.install {
            while let Ok(p) = rx.try_recv() {
                *state = p;
            }
            if let update::Progress::Failed(reason) = state.clone() {
                self.message = Some((self.f("launcher-update-failed", &[("reason", Arg::from(reason))]), true));
                self.install = None;
            }
        }
        if let Releases::Checking(rx, before) = &self.releases
            && let Ok(result) = rx.try_recv()
        {
            self.releases = match result {
                Ok(list) => Releases::Ready(list),
                Err(e) => Releases::Failed(e, before.clone()),
            };
            if std::mem::take(&mut self.update_asked) {
                match releases::newer(self.releases.list(), VERSION).cloned() {
                    Some(release) => self.update_to(ctx, &release),
                    None => self.message = Some((self.t("launcher-up-to-date"), false)),
                }
            }
        }
        // Fin du jeu : code de sortie, et pour un test, préréglage et mesure.
        type Finished = (Option<i32>, Option<(Quality, Option<Bench>)>);
        let mut finished: Option<Finished> = None;
        match &mut self.task {
            Task::Idle => {}
            Task::Playing { run, ready_at } => {
                while let Ok(event) = run.events.try_recv() {
                    match event {
                        game::Event::Stage(stage, at) => {
                            if !run.reached(stage) {
                                run.stages.push((stage, at));
                            }
                            if stage == Stage::Menu && ready_at.is_none() {
                                *ready_at = Some(Instant::now());
                                self.cfg.last_start = run.stages.iter().map(|(s, d)| (*s, d.as_millis() as u64)).collect();
                                if let Err(e) = self.cfg.save(&self.cfg_path) {
                                    self.message = Some((e.to_string(), true));
                                }
                                if self.cfg.minimise_when_ready {
                                    ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                                }
                            }
                        }
                        game::Event::Bench(_) => {}
                        game::Event::Exit(code) => {
                            if let Some(at) = ready_at {
                                self.cfg.played_s += at.elapsed().as_secs();
                            }
                            finished = Some((code, None));
                        }
                    }
                }
            }
            Task::Testing { run, quality, result } => {
                while let Ok(event) = run.events.try_recv() {
                    match event {
                        game::Event::Stage(stage, at) => {
                            if !run.reached(stage) {
                                run.stages.push((stage, at));
                            }
                        }
                        game::Event::Bench(bench) => *result = Some(bench),
                        game::Event::Exit(code) => finished = Some((code, Some((*quality, *result)))),
                    }
                }
            }
        }
        let Some((code, test)) = finished else { return };
        self.task = Task::Idle;
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
        match test {
            None => {
                if code.is_some_and(|c| c != 0) {
                    self.message = Some((self.f("launcher-game-failed", &[("code", Arg::from(code.unwrap_or(-1).to_string()))]), true));
                }
            }
            Some((quality, result)) => {
                match result {
                    Some(bench) => {
                        self.cfg.bench.insert(quality.name(), bench);
                    }
                    None => self.message = Some((self.t("launcher-test-failed"), true)),
                }
                if let Some(plan) = &mut self.plan {
                    plan.tested.push((quality, result));
                    match plan.next(quality).filter(|_| result.is_some()) {
                        Some(next) => self.start_test(ctx, next),
                        None => plan.best = Some(plan.conclude()),
                    }
                }
            }
        }
        self.save_config();
    }

    // --- dessin ----------------------------------------------------------

    fn title_bar(&self, ui: &mut Ui) {
        let rect = ui.max_rect();
        let drag = ui.interact(rect, ui.scope_id().with("title-drag"), Sense::click_and_drag());
        if drag.drag_started() {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if drag.double_clicked() {
            let maximised = ui.input(|i| i.viewport().maximized.unwrap_or(false));
            ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!maximised));
        }
        let painter = ui.painter();
        let brand = painter.text(pos2(rect.left() + 18.0, rect.center().y), Align2::LEFT_CENTER, "CITYMAYOR", style::font(14.0), TEXT);
        painter.text(pos2(brand.right() + 8.0, rect.center().y), Align2::LEFT_CENTER, self.t("launcher-title").to_uppercase(), style::font(14.0), ACCENT);
        let maximised = ui.input(|i| i.viewport().maximized.unwrap_or(false));
        let buttons = [
            (style::Icon::Close, "launcher-close", ViewportCommand::Close),
            (style::Icon::Maximise, "launcher-maximise", ViewportCommand::Maximized(!maximised)),
            (style::Icon::Minimise, "launcher-minimise", ViewportCommand::Minimized(true)),
        ];
        for (k, (glyph, key, command)) in buttons.into_iter().enumerate() {
            let cell = Rect::from_min_size(pos2(rect.right() - 46.0 * (k + 1) as f32, rect.top()), vec2(46.0, rect.height()));
            let response = ui.interact(cell, ui.scope_id().with(("window-button", k)), Sense::click()).on_hover_text(self.t(key));
            if response.hovered() {
                ui.painter().rect_filled(cell, CornerRadius::ZERO, if k == 0 { Color32::from_rgb(196, 43, 28) } else { style::CONTROL });
            }
            style::icon(ui.painter(), glyph, cell.center(), if response.hovered() { TEXT } else { DIM });
            if response.clicked() {
                ui.ctx().send_viewport_cmd(command);
            }
        }
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        ui.add_space(14.0);
        let update = releases::newer(self.releases.list(), VERSION).is_some();
        for (page, icon, key, dot) in [
            (Page::Home, style::Icon::Home, "launcher-nav-home", false),
            (Page::Graphics, style::Icon::Screen, "launcher-nav-graphics", false),
            (Page::Updates, style::Icon::Download, "launcher-nav-updates", update),
            (Page::Settings, style::Icon::Sliders, "launcher-nav-settings", false),
        ] {
            if style::nav_item(ui, icon, &self.t(key), self.page == page, dot).clicked() {
                self.page = page;
            }
            ui.add_space(2.0);
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.add_space(14.0);
            let width = ui.available_width();
            let (rect, response) = ui.allocate_exact_size(vec2(width, 40.0), Sense::click());
            ui.painter().rect(
                rect,
                CornerRadius::same(6),
                if response.hovered() { style::CONTROL_HOVER } else { style::CONTROL },
                egui::Stroke::new(1.0, style::LINE),
                egui::StrokeKind::Inside,
            );
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, self.t("launcher-github"), style::font(15.0), TEXT);
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                system::open(&format!("https://github.com/{}", releases::REPOSITORY));
            }
        });
    }

    fn bottom_bar(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        ui.horizontal_centered(|ui| {
            ui.add_space(30.0);
            ui.vertical(|ui| {
                ui.add_space(4.0);
                self.status(ui);
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(26.0);
                let installed = match &self.install {
                    Some((_, _, update::Progress::Done(path))) => Some(path.clone()),
                    _ => None,
                };
                if let Some(path) = installed {
                    if style::primary(ui, &self.t("launcher-update-restart"), vec2(220.0, 58.0), true).clicked() {
                        self.restart(&ctx, &path);
                    }
                } else {
                    let playing = matches!(self.task, Task::Playing { .. });
                    let text = if playing { self.t("launcher-playing") } else { self.t("launcher-play") };
                    if style::primary(ui, &text, vec2(220.0, 58.0), !self.busy()).clicked() {
                        self.play(&ctx);
                    }
                }
                ui.add_space(26.0);
                if self.cfg.played_s >= 60 {
                    style::label(ui, self.f("launcher-played", &[("time", Arg::from(self.duration(self.cfg.played_s)))]), 14.5, DIM);
                }
            });
        });
    }

    fn duration(&self, seconds: u64) -> String {
        let (hours, minutes) = (seconds / 3_600, seconds / 60 % 60);
        if hours > 0 {
            self.f("launcher-hours-minutes", &[("hours", Arg::from(hours as f64)), ("minutes", Arg::from(format!("{minutes:02}")))])
        } else {
            self.f("launcher-minutes", &[("minutes", Arg::from(minutes as f64))])
        }
    }

    fn status(&self, ui: &mut Ui) {
        let width = 420.0;
        if let Some((version, _, state)) = &self.install {
            let mb = |b: u64| format!("{:.1}", b as f64 / 1_048_576.0);
            let (title, fraction, detail) = match state {
                update::Progress::Downloading(done, total) => (
                    self.f("launcher-update-downloading", &[("version", Arg::from(version.clone()))]),
                    (*total > 0).then(|| (*done as f32 / *total as f32).min(1.0)),
                    Some(self.f("launcher-update-progress", &[("done", Arg::from(mb(*done))), ("total", Arg::from(mb(*total)))])),
                ),
                update::Progress::Verifying => (self.t("launcher-update-verifying"), None, None),
                update::Progress::Installing => (self.t("launcher-update-installing"), None, None),
                update::Progress::Done(_) => {
                    (self.f("launcher-update-done", &[("version", Arg::from(version.clone()))]), Some(1.0), Some(self.t("launcher-update-done-detail")))
                }
                update::Progress::Failed(_) => (String::new(), None, None),
            };
            style::label(ui, title, 17.0, TEXT);
            style::progress_bar(ui, fraction, width);
            if let Some(detail) = detail {
                style::label(ui, detail, 13.0, FAINT);
            }
            ui.ctx().request_repaint_after(Duration::from_millis(100));
            return;
        }
        match &self.task {
            Task::Playing { run, ready_at } => {
                let stage = run.last_stage();
                style::label(ui, self.t(&format!("launcher-stage-{}", stage.name())), 17.0, TEXT);
                if ready_at.is_none() {
                    style::progress_bar(ui, Some(run.start_fraction(&self.cfg.last_start)), width);
                    ui.ctx().request_repaint_after(Duration::from_millis(50));
                } else {
                    style::label(ui, self.ready_detail(), 13.0, FAINT);
                }
            }
            Task::Testing { quality, .. } => {
                style::label(ui, self.f("launcher-test-running", &[("quality", Arg::from(self.quality_name(*quality)))]), 17.0, TEXT);
                style::progress_bar(ui, None, width);
                ui.ctx().request_repaint_after(Duration::from_millis(50));
            }
            Task::Idle => match &self.message {
                Some((text, error)) => {
                    style::label(ui, text, 15.0, if *error { BAD } else { TEXT });
                }
                None => {
                    style::label(ui, self.t("launcher-ready"), 17.0, TEXT);
                    style::label(ui, self.ready_detail(), 13.0, FAINT);
                }
            },
        }
    }

    fn ready_detail(&self) -> String {
        let quality = self.quality_name(self.settings.quality);
        let version = format!("v{VERSION}");
        match self.cfg.last_start_s() {
            Some(s) => {
                self.f("launcher-ready-detail", &[("version", Arg::from(version)), ("quality", Arg::from(quality)), ("seconds", Arg::from(format!("{s:.1}")))])
            }
            None => self.f("launcher-ready-first", &[("version", Arg::from(version)), ("quality", Arg::from(quality))]),
        }
    }

    fn content(&mut self, ui: &mut Ui) {
        let rect = ui.max_rect();
        // Image du menu du jeu, en couverture, assombrie vers la gauche.
        let size = self.background.resolution_vec2();
        let scale = (rect.width() / size.x).max(rect.height() / size.y);
        let shown = size * scale;
        let uv = Rect::from_center_size(pos2(0.5, 0.5), vec2(rect.width() / shown.x, rect.height() / shown.y));
        ui.painter().image(self.background.id(), rect, uv, Color32::from_gray(150));
        let mut shade = egui::Mesh::default();
        let (left, right) = (Color32::from_rgba_premultiplied(12, 14, 18, 235), Color32::from_rgba_premultiplied(12, 14, 18, 90));
        shade.colored_vertex(rect.left_top(), left);
        shade.colored_vertex(rect.right_top(), right);
        shade.colored_vertex(rect.right_bottom(), right);
        shade.colored_vertex(rect.left_bottom(), left);
        shade.add_triangle(0, 1, 2);
        shade.add_triangle(0, 2, 3);
        ui.painter().add(shade);
        let ctx = ui.ctx().clone();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(26.0);
            ui.horizontal(|ui| {
                ui.add_space(32.0);
                ui.vertical(|ui| {
                    ui.set_max_width((rect.width() - 64.0).min(880.0));
                    style::card(ui, |ui| match self.page {
                        Page::Home => self.home(ui),
                        Page::Graphics => self.graphics(ui, &ctx),
                        Page::Updates => self.updates(ui, &ctx),
                        Page::Settings => self.settings_page(ui),
                    });
                    ui.add_space(26.0);
                });
            });
        });
    }

    fn page_title(ui: &mut Ui, text: &str) {
        style::label(ui, text, 30.0, TEXT);
        ui.add_space(6.0);
        style::separator(ui);
    }

    fn home(&mut self, ui: &mut Ui) {
        style::label(ui, self.t("launcher-home-title"), 34.0, TEXT);
        style::label(ui, self.t("launcher-home-subtitle"), 15.5, DIM);
        ui.add_space(14.0);
        if let Some(release) = releases::newer(self.releases.list(), VERSION).cloned() {
            egui::Frame::new()
                .fill(Color32::from_rgba_premultiplied(42, 32, 10, 220))
                .stroke(egui::Stroke::new(1.0, Color32::from_rgb(120, 90, 30)))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(16, 12))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            style::label(ui, self.f("launcher-update-banner", &[("version", Arg::from(release.name.clone()))]), 17.0, TEXT);
                            style::label(ui, self.f("launcher-update-banner-detail", &[("current", Arg::from(format!("v{VERSION}")))]), 13.5, DIM);
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let key = if Self::installable(&release) { "launcher-update-install" } else { "launcher-update-download" };
                            if style::primary(ui, &self.t(key), vec2(170.0, 36.0), !self.busy()).clicked() {
                                let ctx = ui.ctx().clone();
                                self.update_to(&ctx, &release);
                            }
                            if style::secondary(ui, &self.t("launcher-update-see")).clicked() {
                                self.page = Page::Updates;
                            }
                        });
                    });
                });
            ui.add_space(8.0);
        }
        style::separator(ui);
        let gpu_detail = match &self.gpu {
            Some(g) => {
                let key = match g.kind {
                    GpuKind::Dedicated => "launcher-gpu-dedicated",
                    GpuKind::Integrated => "launcher-gpu-integrated",
                    GpuKind::Software => "launcher-gpu-software",
                };
                (g.name.clone(), self.f(key, &[("backend", Arg::from(g.backend.clone()))]))
            }
            None => (self.t("launcher-gpu-unknown"), String::new()),
        };
        self.info_row(ui, &self.t("launcher-gpu"), &gpu_detail.0, &gpu_detail.1, None);
        style::separator(ui);
        let quality = self.quality_name(self.settings.quality);
        let summary = self.preset_summary(self.resolved(self.settings.quality));
        if self.info_row(ui, &self.t("launcher-graphics"), &quality, &summary, Some(&self.t("launcher-change"))) {
            self.page = Page::Graphics;
        }
        style::separator(ui);
        ui.add_space(8.0);
        let latest = self.releases.list().first().cloned();
        match latest {
            Some(release) => {
                ui.horizontal(|ui| {
                    style::label(ui, self.t("launcher-whats-new").to_uppercase(), 12.5, FAINT);
                    style::label(ui, &release.date, 12.5, FAINT);
                });
                style::label(ui, &release.name, 19.0, TEXT);
                let lines = releases::note_lines(&release.notes);
                for (title, line) in lines.iter().take(7) {
                    if *title {
                        style::label(ui, line, 14.5, TEXT);
                    } else {
                        ui.horizontal_wrapped(|ui| {
                            style::label(ui, "•", 14.0, ACCENT);
                            style::label(ui, line, 14.0, DIM);
                        });
                    }
                }
                if lines.len() > 7 {
                    style::label(ui, "…", 14.0, FAINT);
                }
                if ui.link(self.t("launcher-release-notes")).clicked() {
                    self.page = Page::Updates;
                }
            }
            None => {
                style::label(ui, self.t("launcher-whats-new").to_uppercase(), 12.5, FAINT);
                ui.add(egui::Label::new(egui::RichText::new(self.t("launcher-no-release")).font(style::font(14.5)).color(DIM)).wrap());
            }
        }
    }

    /// Ligne « titre — valeur (détail) — bouton » ; vrai si le bouton est cliqué.
    fn info_row(&self, ui: &mut Ui, title: &str, value: &str, detail: &str, button: Option<&str>) -> bool {
        let mut clicked = false;
        ui.horizontal(|ui| {
            ui.set_min_height(40.0);
            let (rect, _) = ui.allocate_exact_size(vec2(150.0, 20.0), Sense::hover());
            ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, title, style::font(15.0), DIM);
            let (rect, _) = ui.allocate_exact_size(vec2(250.0, 20.0), Sense::hover());
            ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, value, style::font(15.5), TEXT);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(b) = button {
                    clicked = style::secondary(ui, b).clicked();
                }
                ui.add(egui::Label::new(egui::RichText::new(detail).font(style::font(13.0)).color(FAINT)).truncate());
            });
        });
        clicked
    }

    /// Résumé d'un préréglage pour l'accueil.
    fn preset_summary(&self, q: Quality) -> String {
        let p = GraphicsProfile::of(q);
        let mut parts = vec![if p.shadows.is_some() {
            self.t("launcher-detail-shadows")
        } else {
            format!("{} : {}", self.t("launcher-detail-shadows"), self.t("launcher-detail-shadows-off"))
        }];
        if p.ssao {
            parts.push(self.t("launcher-detail-ao"));
        }
        parts.push(format!("{} {}", p.vehicles, self.t("launcher-detail-vehicles").to_lowercase()));
        parts.join(" · ")
    }

    fn graphics(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        Self::page_title(ui, &self.t("launcher-graphics-title"));
        style::section(ui, &self.t("launcher-preset"));
        let names: Vec<String> = Quality::ALL.iter().map(|q| self.quality_name(*q)).collect();
        let selected = Quality::ALL.iter().position(|q| *q == self.settings.quality).unwrap_or(0);
        let suggested = self.gpu.as_ref().map(Gpu::suggested);
        let marked = suggested.and_then(|s| Quality::ALL.iter().position(|q| *q == s));
        if let Some(k) = style::segmented(ui, &names, selected, marked) {
            self.settings.quality = Quality::ALL[k];
            self.save_settings();
        }
        if let Some(s) = suggested {
            ui.horizontal(|ui| {
                style::label(ui, "●", 10.0, ACCENT);
                style::label(ui, self.f("launcher-suggested", &[("quality", Arg::from(self.quality_name(s)))]), 13.5, DIM);
            });
        }
        ui.add_space(8.0);
        style::section(ui, &self.t("launcher-preset-details"));
        let p = GraphicsProfile::of(self.resolved(self.settings.quality));
        let on_off = |b: bool| self.t(if b { "settings-on" } else { "settings-off" });
        let shadows = match p.shadows {
            Some(s) => self.f(
                "launcher-detail-shadows-on",
                &[("cascades", Arg::from(s.cascades as f64)), ("range", Arg::from(f64::from(s.max_m))), ("size", Arg::from(s.map_size as f64))],
            ),
            None => self.t("launcher-detail-shadows-off"),
        };
        let percent = |v: f32| self.f("settings-percent", &[("value", Arg::from(f64::from((v * 100.0).round())))]);
        let details = [
            (self.t("launcher-detail-shadows"), shadows),
            (self.t("launcher-detail-ao"), on_off(p.ssao)),
            (self.t("launcher-detail-bloom"), on_off(p.bloom)),
            (self.t("launcher-detail-smaa"), on_off(p.smaa)),
            (self.t("launcher-detail-trees"), percent(p.tree_detail)),
            (self.t("launcher-detail-buildings"), self.f("launcher-detail-meters", &[("value", Arg::from(f64::from(p.building_detail_m)))])),
            (self.t("launcher-detail-vehicles"), self.f("launcher-detail-up-to", &[("value", Arg::from(p.vehicles as f64))])),
            (self.t("launcher-detail-pedestrians"), self.f("launcher-detail-up-to", &[("value", Arg::from(p.pedestrians as f64))])),
        ];
        egui::Grid::new("details").num_columns(2).spacing(vec2(40.0, 6.0)).show(ui, |ui| {
            for (name, value) in details {
                style::label(ui, name, 14.0, DIM);
                style::label(ui, value, 14.0, TEXT);
                ui.end_row();
            }
        });
        ui.add_space(10.0);
        style::separator(ui);
        style::section(ui, &self.t("launcher-display"));
        let mut fullscreen = self.settings.fullscreen;
        style::row(ui, &self.t("settings-fullscreen"), None, |ui| if style::toggle(ui, &mut fullscreen).changed() {});
        if fullscreen != self.settings.fullscreen {
            self.settings.fullscreen = fullscreen;
            self.save_settings();
        }
        let scales: Vec<String> = UI_SCALES.iter().map(|v| self.f("settings-percent", &[("value", Arg::from(f64::from(*v)))])).collect();
        let current = UI_SCALES.iter().position(|v| *v == self.settings.ui_scale_percent).unwrap_or(1);
        let mut picked = None;
        style::row(ui, &self.t("settings-ui-scale"), None, |ui| picked = style::segmented(ui, &scales, current, None));
        if let Some(k) = picked {
            self.settings.ui_scale_percent = UI_SCALES[k];
            self.save_settings();
        }
        style::separator(ui);
        style::section(ui, &self.t("launcher-world"));
        let mut day_night = self.settings.day_night;
        style::row(ui, &self.t("settings-day-night"), None, |ui| {
            style::toggle(ui, &mut day_night);
        });
        if day_night != self.settings.day_night {
            self.settings.day_night = day_night;
            self.save_settings();
        }
        style::separator(ui);
        style::section(ui, &self.t("launcher-sound"));
        let volumes: Vec<String> = VOLUME_STEPS.iter().map(|v| self.f("settings-percent", &[("value", Arg::from(f64::from(*v)))])).collect();
        let nearest = |v: u8| VOLUME_STEPS.iter().enumerate().min_by_key(|(_, s)| s.abs_diff(v)).map_or(0, |(i, _)| i);
        let mut music = None;
        style::row(ui, &self.t("settings-music"), None, |ui| music = style::segmented(ui, &volumes, nearest(self.settings.music_percent), None));
        let mut ambience = None;
        style::row(ui, &self.t("settings-ambience"), None, |ui| ambience = style::segmented(ui, &volumes, nearest(self.settings.ambience_percent), None));
        if let Some(k) = music {
            self.settings.music_percent = VOLUME_STEPS[k];
            self.save_settings();
        }
        if let Some(k) = ambience {
            self.settings.ambience_percent = VOLUME_STEPS[k];
            self.save_settings();
        }
        style::separator(ui);
        self.test_section(ui, ctx);
    }

    fn test_section(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        style::section(ui, &self.t("launcher-test"));
        ui.add(egui::Label::new(egui::RichText::new(self.t("launcher-test-hint")).font(style::font(13.5)).color(DIM)).wrap());
        ui.add_space(4.0);
        egui::Grid::new("bench").num_columns(3).spacing(vec2(24.0, 6.0)).show(ui, |ui| {
            for q in LEVELS {
                style::label(ui, self.quality_name(q), 14.5, TEXT);
                match self.cfg.bench.get(q.name()) {
                    Some(b) => {
                        let verdict = b.verdict();
                        let color = match verdict {
                            Verdict::Smooth => OK,
                            Verdict::Playable => WARN,
                            Verdict::TooHeavy => BAD,
                        };
                        style::label(ui, self.t(verdict.key()), 14.5, color);
                        style::label(
                            ui,
                            self.f("launcher-test-result", &[("fps", Arg::from(format!("{:.0}", b.fps()))), ("p95", Arg::from(format!("{:.0}", b.p95_ms)))]),
                            13.5,
                            DIM,
                        );
                    }
                    None => {
                        style::label(ui, "—", 14.5, FAINT);
                        style::label(ui, self.t("launcher-test-none"), 13.5, FAINT);
                    }
                }
                ui.end_row();
            }
        });
        ui.add_space(6.0);
        let testing = matches!(self.task, Task::Testing { .. });
        ui.horizontal(|ui| {
            if testing {
                if style::secondary(ui, &self.t("launcher-test-cancel")).clicked() {
                    self.cancel_test();
                }
            } else if !self.busy() {
                let current = self.resolved(self.settings.quality);
                if style::secondary(ui, &self.f("launcher-test-this", &[("quality", Arg::from(self.quality_name(current)))])).clicked() {
                    self.plan = None;
                    self.start_test(ctx, current);
                }
                if style::secondary(ui, &self.t("launcher-test-best")).clicked() {
                    let start = self.gpu.as_ref().map_or(Quality::Medium, Gpu::suggested);
                    self.plan = Some(Plan::default());
                    self.start_test(ctx, start);
                }
            }
        });
        if let Some(best) = self.plan.as_ref().and_then(|p| p.best) {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                style::label(ui, self.f("launcher-test-found", &[("quality", Arg::from(self.quality_name(best)))]), 15.0, TEXT);
                if self.settings.quality != best
                    && style::primary(ui, &self.f("launcher-test-use", &[("quality", Arg::from(self.quality_name(best)))]), vec2(170.0, 34.0), true).clicked()
                {
                    self.settings.quality = best;
                    self.save_settings();
                }
            });
        }
    }

    fn updates(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        Self::page_title(ui, &self.t("launcher-updates-title"));
        let latest = self.releases.list().iter().find(|r| !r.prerelease).cloned();
        let newer = releases::newer(self.releases.list(), VERSION).cloned();
        ui.horizontal(|ui| {
            egui::Grid::new("versions").num_columns(2).spacing(vec2(40.0, 4.0)).show(ui, |ui| {
                style::label(ui, self.t("launcher-installed"), 14.0, DIM);
                style::label(ui, format!("v{VERSION}"), 14.0, TEXT);
                ui.end_row();
                style::label(ui, self.t("launcher-latest"), 14.0, DIM);
                style::label(ui, latest.as_ref().map_or_else(|| "—".to_owned(), |r| format!("{} ({})", r.tag, r.date)), 14.0, TEXT);
                ui.end_row();
                style::label(ui, self.t("launcher-platform"), 14.0, DIM);
                style::label(ui, releases::platform(), 14.0, TEXT);
                ui.end_row();
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(r) = &newer {
                    let key = if Self::installable(r) { "launcher-update-install" } else { "launcher-update-download" };
                    if style::primary(ui, &self.t(key), vec2(170.0, 36.0), !self.busy()).clicked() {
                        self.update_to(ctx, r);
                    }
                }
                let checking = matches!(self.releases, Releases::Checking(..));
                let label = if checking { self.t("launcher-checking") } else { self.t("launcher-check-now") };
                if style::secondary(ui, &label).clicked() && !checking {
                    self.check_releases(ctx);
                }
            });
        });
        match &self.releases {
            Releases::Failed(reason, _) => {
                style::label(ui, self.f("launcher-check-failed", &[("reason", Arg::from(reason.clone()))]), 13.5, BAD);
            }
            Releases::Ready(list) if newer.is_none() && !list.is_empty() => {
                style::label(ui, self.t("launcher-up-to-date"), 13.5, OK);
            }
            _ => {}
        }
        style::separator(ui);
        let list = self.releases.list().to_vec();
        if list.is_empty() {
            ui.add(egui::Label::new(egui::RichText::new(self.t("launcher-no-release")).font(style::font(14.5)).color(DIM)).wrap());
        }
        for release in list {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                style::label(ui, &release.name, 20.0, TEXT);
                if release.prerelease {
                    style::label(ui, self.t("launcher-prerelease"), 12.5, WARN);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.link(self.t("launcher-on-github")).clicked() {
                        system::open(&release.url);
                    }
                    style::label(ui, &release.date, 13.0, FAINT);
                });
            });
            for (title, line) in releases::note_lines(&release.notes) {
                if title {
                    style::label(ui, line, 15.0, TEXT);
                } else {
                    ui.horizontal_wrapped(|ui| {
                        style::label(ui, "•", 14.0, ACCENT);
                        style::label(ui, line, 14.0, DIM);
                    });
                }
            }
        }
    }

    fn settings_page(&mut self, ui: &mut Ui) {
        Self::page_title(ui, &self.t("launcher-settings-title"));
        style::section(ui, &self.t("launcher-section-launcher"));
        let (mut minimise, mut check) = (self.cfg.minimise_when_ready, self.cfg.check_updates);
        style::row(ui, &self.t("launcher-minimise-ready"), None, |ui| {
            style::toggle(ui, &mut minimise);
        });
        style::row(ui, &self.t("launcher-check-on-start"), None, |ui| {
            style::toggle(ui, &mut check);
        });
        if (minimise, check) != (self.cfg.minimise_when_ready, self.cfg.check_updates) {
            self.cfg.minimise_when_ready = minimise;
            self.cfg.check_updates = check;
            self.save_config();
        }
        style::separator(ui);
        style::section(ui, &self.t("launcher-section-files"));
        let folder = self.game.parent().map(|p| p.display().to_string()).unwrap_or_default();
        style::row(ui, &self.t("launcher-game-folder"), None, |ui| {
            if style::secondary(ui, &self.t("launcher-open-folder")).clicked() {
                system::open(&folder);
            }
        });
        style::label(ui, &folder, 12.5, FAINT);
        let log = game::log_path();
        let hint = self.t("launcher-last-log-hint");
        style::row(ui, &self.t("launcher-last-log"), Some(&hint), |ui| {
            if log.exists() && style::secondary(ui, &self.t("launcher-open-log")).clicked() {
                system::open(&log.display().to_string());
            }
        });
        style::separator(ui);
        style::section(ui, &self.t("launcher-section-about"));
        egui::Grid::new("about").num_columns(2).spacing(vec2(40.0, 4.0)).show(ui, |ui| {
            style::label(ui, self.t("launcher-about-launcher"), 14.0, DIM);
            style::label(ui, VERSION, 14.0, TEXT);
            ui.end_row();
            style::label(ui, self.t("launcher-about-game"), 14.0, DIM);
            style::label(ui, format!("v{VERSION}"), 14.0, TEXT);
            ui.end_row();
            style::label(ui, self.t("launcher-about-graphics"), 14.0, DIM);
            style::label(ui, self.gpu.as_ref().map_or_else(|| self.t("launcher-gpu-unknown"), |g| format!("{} · {}", g.name, g.backend)), 14.0, TEXT);
            ui.end_row();
        });
    }

    /// Bords de la fenêtre (sans décorations) : redimensionnement à la main.
    fn resize_edges(ui: &mut Ui) {
        let rect = ui.ctx().content_rect();
        let m = 5.0;
        let edges = [
            (Rect::from_min_max(rect.left_top(), pos2(rect.right(), rect.top() + m)), ResizeDirection::North, egui::CursorIcon::ResizeVertical),
            (Rect::from_min_max(pos2(rect.left(), rect.bottom() - m), rect.right_bottom()), ResizeDirection::South, egui::CursorIcon::ResizeVertical),
            (Rect::from_min_max(rect.left_top(), pos2(rect.left() + m, rect.bottom())), ResizeDirection::West, egui::CursorIcon::ResizeHorizontal),
            (Rect::from_min_max(pos2(rect.right() - m, rect.top()), rect.right_bottom()), ResizeDirection::East, egui::CursorIcon::ResizeHorizontal),
            (
                Rect::from_min_max(pos2(rect.right() - 3.0 * m, rect.bottom() - 3.0 * m), rect.right_bottom()),
                ResizeDirection::SouthEast,
                egui::CursorIcon::ResizeNwSe,
            ),
        ];
        for (k, (area, direction, cursor)) in edges.into_iter().enumerate() {
            let response = ui.interact(area, egui::Id::unique(("resize", k)), Sense::drag()).on_hover_cursor(cursor);
            if response.drag_started() {
                ui.ctx().send_viewport_cmd(ViewportCommand::BeginResize(direction));
            }
        }
    }

    /// Capture d'une page (`CITYMAYOR_LAUNCHER_SHOT`), puis fermeture.
    fn shoot(&mut self, ui: &mut Ui) {
        let Some(path) = self.shot.clone() else { return };
        let settled = self.opened.elapsed() > Duration::from_secs(2) && !matches!(self.releases, Releases::Checking(..));
        if !self.shot_requested && (settled || self.opened.elapsed() > Duration::from_secs(8)) {
            self.shot_requested = true;
            let ctx = ui.ctx().clone();
            let callback = egui::ScreenshotCallback::new(move |image| {
                let [w, h] = image.resolution();
                let bytes: Vec<u8> = image.pixels().iter().flat_map(|c| c.to_array()).collect();
                if let Err(e) = image::save_buffer(&path, &bytes, w as u32, h as u32, image::ExtendedColorType::Rgba8) {
                    eprintln!("capture : {e}");
                }
                ctx.send_viewport_cmd(ViewportCommand::Close);
                ctx.request_repaint();
            });
            ui.ctx().send_viewport_cmd(ViewportCommand::Screenshot(callback));
        }
        ui.ctx().request_repaint();
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        egui::Panel::top("title").exact_size(36.0).frame(egui::Frame::new().fill(style::BACK)).show(ui, |ui| self.title_bar(ui));
        egui::Panel::left("nav")
            .exact_size(250.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(style::SIDE).inner_margin(egui::Margin::symmetric(16, 0)))
            .show(ui, |ui| self.sidebar(ui));
        egui::Panel::bottom("play")
            .exact_size(92.0)
            .frame(egui::Frame::new().fill(style::BACK).stroke(egui::Stroke::new(1.0, style::LINE)))
            .show(ui, |ui| self.bottom_bar(ui));
        egui::CentralPanel::no_frame().show(ui, |ui| self.content(ui));
        Self::resize_edges(ui);
        self.shoot(ui);
    }

    fn on_exit(&mut self) {
        // Un test en cours ne survit pas au lanceur ; une partie, si.
        if let Task::Testing { run, .. } = &self.task {
            run.kill();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bench(fps: f32) -> Option<Bench> {
        Some(Bench { frames: 1_000, average_ms: 1_000.0 / fps, p95_ms: 1_000.0 / fps * 1.2 })
    }

    #[test]
    fn the_search_climbs_while_smooth_and_settles() {
        let mut plan = Plan::default();
        plan.tested.push((Quality::High, bench(90.0)));
        assert_eq!(plan.next(Quality::High), Some(Quality::Ultra));
        plan.tested.push((Quality::Ultra, bench(35.0)));
        assert_eq!(plan.next(Quality::Ultra), None);
        assert_eq!(plan.conclude(), Quality::High);

        let mut plan = Plan::default();
        plan.tested.push((Quality::High, bench(20.0)));
        assert_eq!(plan.next(Quality::High), Some(Quality::Medium));
        plan.tested.push((Quality::Medium, bench(40.0)));
        assert_eq!(plan.next(Quality::Medium), Some(Quality::Low));
        plan.tested.push((Quality::Low, bench(70.0)));
        assert_eq!(plan.next(Quality::Low), None, "Moyen est déjà testé");
        assert_eq!(plan.conclude(), Quality::Low);
    }

    #[test]
    fn every_launcher_text_exists_in_english() {
        let texts = Localizer::english();
        let source = [include_str!("main.rs"), include_str!("style.rs")].concat();
        for key in source.split('"').filter(|s| s.starts_with("launcher-") && !s.ends_with('-') && !s.contains('{')) {
            assert!(texts.has(key), "clé absente : {key}");
        }
        for stage in Stage::ALL {
            assert!(texts.has(&format!("launcher-stage-{}", stage.name())));
        }
        for v in [Verdict::Smooth, Verdict::Playable, Verdict::TooHeavy] {
            assert!(texts.has(v.key()));
        }
    }
}

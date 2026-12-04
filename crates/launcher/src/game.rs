//! Le jeu, lancé par le lanceur : pour jouer ou pour le test graphique.
//!
//! Le jeu part avec `CITYMAYOR_PROGRESS=1` et annonce chaque étape de son
//! démarrage sur sa sortie standard (`city_render::progress`). Sa sortie
//! d'erreur va dans `last-run.log`, à côté des réglages.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use city_render::progress::{BENCH_PREFIX, Bench, PROGRESS_PREFIX, Stage};
use city_render::session::Settings;

/// Ce que disent les fils qui lisent le jeu.
#[derive(Debug)]
pub enum Event {
    Stage(Stage, Duration),
    Bench(Bench),
    Exit(Option<i32>),
}

#[derive(Debug)]
pub struct Running {
    child: Arc<Mutex<Child>>,
    pub events: Receiver<Event>,
    pub started: Instant,
    /// Étapes atteintes et leur instant.
    pub stages: Vec<(Stage, Duration)>,
}

impl Running {
    pub fn kill(&self) {
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
        }
    }

    #[must_use]
    pub fn reached(&self, stage: Stage) -> bool {
        self.stages.iter().any(|(s, _)| *s == stage)
    }

    #[must_use]
    pub fn last_stage(&self) -> Stage {
        self.stages.last().map_or(Stage::Start, |(s, _)| *s)
    }

    /// Avancement du démarrage jusqu'au menu (0..1), d'après les étapes déjà
    /// atteintes et les durées du dernier démarrage (`history`, ms).
    #[must_use]
    pub fn start_fraction(&self, history: &[(Stage, u64)]) -> f32 {
        if self.reached(Stage::Menu) {
            return 1.0;
        }
        let expected = |stage: Stage| -> f32 {
            history.iter().find(|(s, _)| *s == stage).map_or_else(
                || match stage {
                    Stage::Start => 0.0,
                    Stage::Window => 1_500.0,
                    Stage::Assets => 3_500.0,
                    _ => 8_000.0,
                },
                |(_, ms)| *ms as f32,
            )
        };
        let total = expected(Stage::Menu).max(1.0);
        let elapsed = self.started.elapsed().as_secs_f32() * 1_000.0;
        let last = self.last_stage();
        let next = match last {
            Stage::Start => Stage::Window,
            Stage::Window => Stage::Assets,
            _ => Stage::Menu,
        };
        let low = expected(last) / total;
        let high = (expected(next) / total * 0.98).max(low);
        (elapsed / total).clamp(low, high)
    }
}

/// Le jeu, à côté du lanceur.
#[must_use]
pub fn game_path() -> PathBuf {
    let name = if cfg!(windows) { "city-viewer.exe" } else { "city-viewer" };
    std::env::current_exe().ok().and_then(|exe| exe.parent().map(|d| d.join(name))).unwrap_or_else(|| PathBuf::from(name))
}

/// Journal de la dernière partie lancée d'ici.
#[must_use]
pub fn log_path() -> PathBuf {
    Settings::path().with_file_name("last-run.log")
}

/// Lance le jeu avec ces variables d'environnement ; `wake` réveille la
/// fenêtre du lanceur à chaque message.
///
/// # Errors
/// Le jeu ne peut pas démarrer.
pub fn spawn(exe: &Path, envs: &[(&str, String)], wake: impl Fn() + Send + Clone + 'static) -> std::io::Result<Running> {
    let mut command = Command::new(exe);
    command.env("CITYMAYOR_PROGRESS", "1").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    for (key, value) in envs {
        command.env(key, value);
    }
    // Le test graphique écrit ses fichiers éventuels à côté du jeu.
    if let Some(dir) = exe.parent().filter(|d| !d.as_os_str().is_empty()) {
        command.current_dir(dir);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Pas de console à lui (CREATE_NO_WINDOW).
        command.creation_flags(0x0800_0000);
    }
    let mut child = command.spawn()?;
    let started = Instant::now();
    let (tx, events) = channel();
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let child = Arc::new(Mutex::new(child));
    if let Some(out) = out {
        let (tx, wake) = (tx.clone(), wake.clone());
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                let event = if let Some(stage) = line.strip_prefix(PROGRESS_PREFIX).and_then(|s| Stage::from_name(s.trim())) {
                    Event::Stage(stage, started.elapsed())
                } else if let Some(bench) = line.strip_prefix(BENCH_PREFIX).and_then(Bench::parse) {
                    Event::Bench(bench)
                } else {
                    continue;
                };
                let _ = tx.send(event);
                wake();
            }
        });
    }
    if let Some(err) = err {
        std::thread::spawn(move || {
            let path = log_path();
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let mut file = std::fs::File::create(&path).ok();
            // Les dernières lignes seulement si le fichier est impossible.
            let mut tail = VecDeque::new();
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                match &mut file {
                    Some(f) => {
                        let _ = writeln!(f, "{line}");
                    }
                    None => {
                        tail.push_back(line);
                        if tail.len() > 200 {
                            tail.pop_front();
                        }
                    }
                }
            }
        });
    }
    {
        let child = child.clone();
        std::thread::spawn(move || wait(&child, &tx, wake));
    }
    Ok(Running { child, events, started, stages: vec![(Stage::Start, Duration::ZERO)] })
}

fn wait(child: &Mutex<Child>, tx: &Sender<Event>, wake: impl Fn()) {
    loop {
        let status = child.lock().ok().and_then(|mut c| c.try_wait().transpose());
        match status {
            Some(Ok(status)) => {
                let _ = tx.send(Event::Exit(status.code()));
                break;
            }
            Some(Err(_)) => {
                let _ = tx.send(Event::Exit(None));
                break;
            }
            None => std::thread::sleep(Duration::from_millis(200)),
        }
    }
    wake();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_follows_the_stages_and_the_last_start() {
        let mut running = Running {
            child: Arc::new(Mutex::new(Command::new(if cfg!(windows) { "cmd" } else { "true" }).spawn().expect("processus"))),
            events: channel().1,
            started: Instant::now(),
            stages: vec![(Stage::Start, Duration::ZERO)],
        };
        let history = [(Stage::Start, 0), (Stage::Window, 2_000), (Stage::Assets, 4_000), (Stage::Menu, 10_000)];
        // Tout juste parti : pas au-delà de la fenêtre attendue.
        let f = running.start_fraction(&history);
        assert!(f <= 0.2, "{f}");
        running.stages.push((Stage::Assets, Duration::from_millis(500)));
        // Les images chargées : au moins leur part, même en avance.
        assert!(running.start_fraction(&history) >= 0.4);
        running.stages.push((Stage::Menu, Duration::from_millis(900)));
        assert!((running.start_fraction(&history) - 1.0).abs() < f32::EPSILON);
        running.kill();
    }
}

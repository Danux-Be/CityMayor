//! Ce dont le lanceur se souvient (`launcher.cfg`, à côté des réglages du
//! jeu) : ses options, le temps de jeu, la durée du dernier démarrage et les
//! résultats du test graphique. Les réglages du jeu restent dans
//! `settings.cfg` (`session::Settings`), lus et écrits tels quels.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use city_render::progress::{Bench, Stage};
use city_render::session::{Quality, Settings};

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub minimise_when_ready: bool,
    pub check_updates: bool,
    /// Temps passé en jeu depuis le lanceur (s).
    pub played_s: u64,
    /// Dernier démarrage : instant (ms) où chaque étape a été atteinte.
    pub last_start: Vec<(Stage, u64)>,
    /// Résultats du test graphique, par préréglage.
    pub bench: BTreeMap<&'static str, Bench>,
}

impl Default for Config {
    fn default() -> Self {
        Self { minimise_when_ready: true, check_updates: true, played_s: 0, last_start: Vec::new(), bench: BTreeMap::new() }
    }
}

impl Config {
    /// À côté de `settings.cfg`.
    #[must_use]
    pub fn path() -> PathBuf {
        Settings::path().with_file_name("launcher.cfg")
    }

    #[must_use]
    pub fn load(path: &Path) -> Self {
        let mut config = Self::default();
        let Ok(text) = std::fs::read_to_string(path) else { return config };
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else { continue };
            let (key, value) = (key.trim(), value.trim());
            match key {
                "minimise_when_ready" => config.minimise_when_ready = value != "false",
                "check_updates" => config.check_updates = value != "false",
                "played_s" => config.played_s = value.parse().unwrap_or(0),
                "last_start" => {
                    config.last_start = value
                        .split(',')
                        .filter_map(|pair| {
                            let (stage, ms) = pair.split_once(':')?;
                            Some((Stage::from_name(stage.trim())?, ms.trim().parse().ok()?))
                        })
                        .collect();
                }
                _ => {
                    if let Some(quality) = key.strip_prefix("bench.").and_then(Quality::from_name)
                        && let Some(bench) = Bench::parse(value)
                    {
                        config.bench.insert(quality.name(), bench);
                    }
                }
            }
        }
        config
    }

    /// # Errors
    /// Dossier ou fichier impossible à écrire.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let mut text = format!(
            "# CityMayor launcher\nminimise_when_ready = {}\ncheck_updates = {}\nplayed_s = {}\nlast_start = {}\n",
            self.minimise_when_ready,
            self.check_updates,
            self.played_s,
            self.last_start.iter().map(|(s, ms)| format!("{}:{ms}", s.name())).collect::<Vec<_>>().join(","),
        );
        for (quality, bench) in &self.bench {
            text.push_str(&format!("bench.{quality} = {}\n", bench.to_line()));
        }
        std::fs::write(path, text)
    }

    /// Durée du dernier démarrage jusqu'au menu (s).
    #[must_use]
    pub fn last_start_s(&self) -> Option<f32> {
        self.last_start.iter().find(|(s, _)| *s == Stage::Menu).map(|(_, ms)| *ms as f32 / 1_000.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_round_trips() {
        let dir = std::env::temp_dir().join(format!("citymayor-launcher-{}", std::process::id()));
        let path = dir.join("launcher.cfg");
        let mut config = Config { minimise_when_ready: false, played_s: 4_321, ..Config::default() };
        config.last_start = vec![(Stage::Start, 0), (Stage::Window, 900), (Stage::Menu, 7_400)];
        config.bench.insert("high", Bench { frames: 3_000, average_ms: 16.5, p95_ms: 21.0 });
        config.save(&path).unwrap();
        let back = Config::load(&path);
        assert!(!back.minimise_when_ready);
        assert_eq!(back.played_s, 4_321);
        assert_eq!(back.last_start, config.last_start);
        assert_eq!(back.bench.get("high").map(|b| b.frames), Some(3_000));
        assert_eq!(back.last_start_s(), Some(7.4));
        let _ = std::fs::remove_dir_all(dir);
    }
}

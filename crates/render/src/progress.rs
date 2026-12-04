//! Ce que le jeu dit au lanceur (`citymayor-launcher`), sur sa sortie
//! standard, une ligne par message :
//!
//! - `@citymayor-progress <étape>` : une étape du démarrage (`Stage`) est
//!   atteinte. Seulement avec `CITYMAYOR_PROGRESS=1`.
//! - `@citymayor-bench <mesure>` : résultat du test graphique
//!   (`CITYMAYOR_BENCH=1`), en `clé=valeur` séparés par des espaces.
//!
//! Le module est partagé : le jeu écrit, le lanceur lit (sans Bevy).

use std::io::Write;

/// Préfixe d'une étape du démarrage.
pub const PROGRESS_PREFIX: &str = "@citymayor-progress ";
/// Préfixe du résultat du test graphique.
pub const BENCH_PREFIX: &str = "@citymayor-bench ";

/// Étapes du démarrage, dans l'ordre.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stage {
    /// Le processus a démarré (avant la fenêtre et la carte graphique).
    Start,
    /// Fenêtre ouverte, carte graphique prête.
    Window,
    /// Polices et images chargées : écran du studio.
    Assets,
    /// Menu principal affiché : le jeu attend le joueur.
    Menu,
    /// Partie (ou test graphique) en cours de chargement.
    Loading,
    /// Partie lancée.
    Game,
}

impl Stage {
    pub const ALL: [Self; 6] = [Self::Start, Self::Window, Self::Assets, Self::Menu, Self::Loading, Self::Game];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Window => "window",
            Self::Assets => "assets",
            Self::Menu => "menu",
            Self::Loading => "loading",
            Self::Game => "game",
        }
    }

    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }
}

/// Le lanceur suit-il le démarrage ?
#[must_use]
pub fn enabled() -> bool {
    std::env::var_os("CITYMAYOR_PROGRESS").is_some()
}

/// Annonce une étape (si le lanceur écoute).
pub fn report(stage: Stage) {
    if enabled() {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{PROGRESS_PREFIX}{}", stage.name());
        let _ = out.flush();
    }
}

/// Résultat du test graphique.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bench {
    /// Images mesurées.
    pub frames: u32,
    /// Temps moyen d'une image (ms).
    pub average_ms: f32,
    /// 95e centile : 5 % des images durent plus (ms).
    pub p95_ms: f32,
}

impl Bench {
    /// Mesure à partir des temps d'image (s).
    #[must_use]
    pub fn of(frame_times: &[f32]) -> Option<Self> {
        if frame_times.is_empty() {
            return None;
        }
        let mut sorted = frame_times.to_vec();
        sorted.sort_by(f32::total_cmp);
        let p95 = sorted[((sorted.len() as f32 * 0.95) as usize).min(sorted.len() - 1)];
        let average = sorted.iter().sum::<f32>() / sorted.len() as f32;
        Some(Self { frames: sorted.len() as u32, average_ms: average * 1_000.0, p95_ms: p95 * 1_000.0 })
    }

    /// Images par seconde en moyenne.
    #[must_use]
    pub fn fps(&self) -> f32 {
        1_000.0 / self.average_ms.max(0.01)
    }

    /// Ligne écrite par le jeu (sans le préfixe).
    #[must_use]
    pub fn to_line(&self) -> String {
        format!("frames={} average_ms={:.2} p95_ms={:.2}", self.frames, self.average_ms, self.p95_ms)
    }

    /// Lit une ligne écrite par `to_line`.
    #[must_use]
    pub fn parse(line: &str) -> Option<Self> {
        let mut bench = Self { frames: 0, average_ms: 0.0, p95_ms: 0.0 };
        let mut seen = 0;
        for pair in line.split_whitespace() {
            let (key, value) = pair.split_once('=')?;
            match key {
                "frames" => bench.frames = value.parse().ok()?,
                "average_ms" => bench.average_ms = value.parse().ok()?,
                "p95_ms" => bench.p95_ms = value.parse().ok()?,
                _ => continue,
            }
            seen += 1;
        }
        (seen == 3).then_some(bench)
    }

    /// Verdict : fluide (≥ 50 i/s, 95 % des images sous 33 ms), jouable
    /// (≥ 30 i/s), trop lourd.
    #[must_use]
    pub fn verdict(&self) -> Verdict {
        if self.fps() >= 50.0 && self.p95_ms <= 33.4 {
            Verdict::Smooth
        } else if self.fps() >= 30.0 {
            Verdict::Playable
        } else {
            Verdict::TooHeavy
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Verdict {
    TooHeavy,
    Playable,
    Smooth,
}

impl Verdict {
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Smooth => "launcher-verdict-smooth",
            Self::Playable => "launcher-verdict-playable",
            Self::TooHeavy => "launcher-verdict-heavy",
        }
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Smooth => "smooth",
            Self::Playable => "playable",
            Self::TooHeavy => "heavy",
        }
    }

    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Smooth, Self::Playable, Self::TooHeavy].into_iter().find(|v| v.name() == name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stages_round_trip() {
        for s in Stage::ALL {
            assert_eq!(Stage::from_name(s.name()), Some(s));
        }
    }

    #[test]
    fn bench_lines_round_trip_and_judge() {
        let times: Vec<f32> = (0..100).map(|i| if i < 96 { 0.016 } else { 0.05 }).collect();
        let bench = Bench::of(&times).expect("mesure");
        assert_eq!(bench.frames, 100);
        assert!((bench.p95_ms - 16.0).abs() < 0.1, "{}", bench.p95_ms);
        let back = Bench::parse(&bench.to_line()).expect("relue");
        assert_eq!(back.frames, 100);
        assert!((back.average_ms - bench.average_ms).abs() < 0.01);
        assert_eq!(bench.verdict(), Verdict::Smooth);
        assert_eq!(Bench { frames: 10, average_ms: 25.0, p95_ms: 40.0 }.verdict(), Verdict::Playable);
        assert_eq!(Bench { frames: 10, average_ms: 50.0, p95_ms: 80.0 }.verdict(), Verdict::TooHeavy);
        assert!(Bench::parse("frames=3").is_none());
    }
}

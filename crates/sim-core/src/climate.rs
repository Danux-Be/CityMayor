//! Climat : saisons, température, précipitations et neige.
//!
//! Une année dure douze mois de jeu ; la partie commence en avril. Tout se
//! déduit de la graine et du jour, sauf le manteau neigeux, qui s'accumule et
//! fond jour après jour. La neige est suivie à deux altitudes (0 et 300 m) :
//! entre les deux, on interpole.

use crate::time::{Calendar, Tick};
use crate::worldgen::{ONE, hash};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Season {
    Spring,
    Summer,
    Autumn,
    Winter,
}

impl Season {
    pub const ALL: [Self; 4] = [Self::Spring, Self::Summer, Self::Autumn, Self::Winter];

    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::Spring => "season-spring",
            Self::Summer => "season-summer",
            Self::Autumn => "season-autumn",
            Self::Winter => "season-winter",
        }
    }
}

/// Climat d'une carte, en dixièmes de degré.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClimateParams {
    /// Moyenne annuelle au niveau de la mer.
    pub mean_dc: i32,
    /// Écart entre la moyenne et le cœur de l'été ou de l'hiver.
    pub amplitude_dc: i32,
    /// Jours de pluie ou de neige (%).
    pub wet_percent: i64,
}

pub const MONTHS_PER_YEAR: u64 = 12;
/// Mois de l'année (0 = janvier) où commence la partie.
const FIRST_MONTH: u64 = 3;
/// Écart à la moyenne annuelle au milieu de chaque mois (% de l'amplitude).
const MONTH_PERCENT: [i32; 12] = [-100, -88, -50, 0, 50, 88, 100, 88, 50, 0, -50, -88];
/// Écart au fil des heures (dixièmes de degré), toutes les trois heures.
const HOUR_DC: [i32; 8] = [-25, -35, -30, -5, 20, 35, 20, -5];
/// Froid supplémentaire à 300 m (dixièmes de degré).
const LAPSE_300M_DC: i32 = 20;
/// La précipitation tombe en neige sous cette température (dixièmes).
const SNOW_BELOW_DC: i32 = 8;
const SNOW_MAX_MM: i32 = 600;
/// Fonte par degré et par jour (mm).
const MELT_MM: i32 = 25;
/// Neige au sol à partir de laquelle on déneige (mm).
const PLOW_MM: i32 = 20;

/// Déneigement d'un tronçon pendant un mois entier sous la neige (cents).
pub const PLOW_PER_SEGMENT_CENTS: i64 = 150;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Climate {
    params: ClimateParams,
    seed: u64,
    /// Prochain jour à simuler.
    next_day: u64,
    day_dc: i32,
    precipitation_mm: i32,
    snow_mm: [i32; 2],
    /// Jours déneigés depuis le début du mois.
    plow_days: u32,
}

impl Climate {
    #[must_use]
    pub const fn new(params: ClimateParams, seed: u64) -> Self {
        Self { params, seed, next_day: 0, day_dc: 0, precipitation_mm: 0, snow_mm: [0; 2], plow_days: 0 }
    }

    /// Saison d'un mois de jeu (0 = premier).
    #[must_use]
    pub const fn season(month: u64) -> Season {
        match (month + FIRST_MONTH) % MONTHS_PER_YEAR {
            2..=4 => Season::Spring,
            5..=7 => Season::Summer,
            8..=10 => Season::Autumn,
            _ => Season::Winter,
        }
    }

    /// Position dans l'année, en milliers (0 : 1er janvier).
    #[must_use]
    pub fn year_permille(calendar: &Calendar, tick: Tick) -> u64 {
        let year = calendar.ticks_per_month() * MONTHS_PER_YEAR;
        ((tick.raw() + calendar.ticks_per_month() * FIRST_MONTH) % year) * 1_000 / year
    }

    /// Température moyenne attendue à ce moment de l'année.
    fn seasonal_dc(&self, permille: u64) -> i32 {
        // Le milieu du mois m est à (m + 1/2) douzièmes : on interpole de l'un
        // à l'autre, en 24es d'année.
        let x = permille as i32 * 12;
        let shifted = (x + 12_000 - 500) % 12_000;
        let (m, f) = ((shifted / 1_000) as usize, shifted % 1_000);
        let percent = MONTH_PERCENT[m] * (1_000 - f) + MONTH_PERCENT[(m + 1) % 12] * f;
        self.params.mean_dc + self.params.amplitude_dc * percent / 100_000
    }

    /// Avance d'un jour quand `tick` en ouvre un.
    pub fn step(&mut self, calendar: &Calendar, tick: Tick) {
        let day = calendar.day(tick);
        if day < self.next_day {
            return;
        }
        self.next_day = day + 1;
        if calendar.is_month_start(tick) {
            self.plow_days = 0;
        }
        let spread = hash(self.seed, day as i64, 1, 0xC11A) * 100 / ONE - 50;
        self.day_dc = self.seasonal_dc(Self::year_permille(calendar, tick)) + spread as i32;
        let wet = hash(self.seed, day as i64, 2, 0xC11A) * 100 / ONE < self.params.wet_percent;
        self.precipitation_mm = if wet { 3 + (hash(self.seed, day as i64, 3, 0xC11A) * 15 / ONE) as i32 } else { 0 };
        for (k, snow) in self.snow_mm.iter_mut().enumerate() {
            let t = self.day_dc - LAPSE_300M_DC * k as i32;
            if t < SNOW_BELOW_DC {
                *snow += self.precipitation_mm * 10;
            }
            *snow = (*snow - t.max(0) * MELT_MM / 10).clamp(0, SNOW_MAX_MM);
        }
        if self.snow_mm[0] >= PLOW_MM {
            self.plow_days += 1;
        }
    }

    #[must_use]
    pub const fn params(&self) -> &ClimateParams {
        &self.params
    }

    /// Température de l'heure, au niveau de la mer (dixièmes de degré).
    #[must_use]
    pub fn temperature_dc(&self, hour: u8) -> i32 {
        self.day_dc + HOUR_DC[usize::from(hour / 3).min(7)]
    }

    /// Pluie ou neige du jour (mm d'eau).
    #[must_use]
    pub const fn precipitation_mm(&self) -> i32 {
        self.precipitation_mm
    }

    #[must_use]
    pub const fn snows(&self) -> bool {
        self.precipitation_mm > 0 && self.day_dc < SNOW_BELOW_DC
    }

    /// Neige au sol (mm), à 0 m et à 300 m.
    #[must_use]
    pub const fn snow_mm(&self) -> [i32; 2] {
        self.snow_mm
    }

    /// Déneigement du mois jusqu'ici.
    #[must_use]
    pub fn plow_cents(&self, segments: u32, days_per_month: u64) -> i64 {
        i64::from(segments) * PLOW_PER_SEGMENT_CENTS * i64::from(self.plow_days) / days_per_month.max(1) as i64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COLD: ClimateParams = ClimateParams { mean_dc: 50, amplitude_dc: 120, wet_percent: 50 };
    const MILD: ClimateParams = ClimateParams { mean_dc: 160, amplitude_dc: 60, wet_percent: 50 };

    /// Température et neige de chaque jour de trois ans.
    fn years(params: ClimateParams) -> Vec<(Season, i32, i32, i32)> {
        let calendar = Calendar::new(100, 5);
        let mut c = Climate::new(params, 9);
        (0..180)
            .map(|day| {
                let tick = Tick::new(day * 100);
                c.step(&calendar, tick);
                (Climate::season(calendar.month(tick)), c.temperature_dc(12), c.snow_mm()[0], c.snow_mm()[1])
            })
            .collect()
    }

    #[test]
    fn the_game_starts_in_spring_and_seasons_turn() {
        assert_eq!(Climate::season(0), Season::Spring);
        assert_eq!([2, 5, 8, 11].map(Climate::season), [Season::Summer, Season::Autumn, Season::Winter, Season::Spring]);
        assert_eq!(Climate::season(12), Climate::season(0));
    }

    #[test]
    fn winters_are_cold_and_snowy_summers_are_not() {
        let days = years(COLD);
        let mean = |s: Season| {
            let t: Vec<i32> = days.iter().filter(|d| d.0 == s).map(|d| d.1).collect();
            t.iter().sum::<i32>() / t.len() as i32
        };
        assert!(mean(Season::Summer) > mean(Season::Spring) && mean(Season::Spring) > mean(Season::Winter));
        assert!(days.iter().any(|d| d.0 == Season::Winter && d.2 > 50));
        assert!(days.iter().filter(|d| d.0 == Season::Summer).all(|d| d.2 == 0), "pas de neige l'été");
        assert!(days.iter().all(|d| d.3 >= d.2), "plus de neige en hauteur");
        assert!(years(MILD).iter().all(|d| d.2 == 0));
        assert_eq!(days, years(COLD));
    }

    #[test]
    fn a_day_is_only_counted_once() {
        let calendar = Calendar::new(100, 5);
        let mut a = Climate::new(COLD, 3);
        a.step(&calendar, Tick::new(0));
        let once = a;
        a.step(&calendar, Tick::new(50));
        assert_eq!(a, once);
    }
}

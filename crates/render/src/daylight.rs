//! Cycle jour/nuit, sans Bevy : à partir de l'heure du jeu, la direction et
//! la couleur de la lumière principale (soleil, ou lune la nuit), la
//! lumière ambiante, les couleurs du ciel et du brouillard, et un facteur
//! « nuit » qui allume les fenêtres et les lampadaires.
//!
//! Les couleurs sont interpolées entre quatre ambiances selon la hauteur du
//! soleil : plein jour, heure dorée, crépuscule, nuit. La nuit reste
//! lisible (clair de lune bleuté, ambiance non nulle) : c'est un jeu, pas
//! un simulateur d'astronomie.

/// Ambiance lumineuse à un instant de la journée.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sky {
    /// Direction **vers** la source de lumière principale (unitaire, Y en haut).
    pub light_dir: [f32; 3],
    pub light_color: [f32; 3],
    /// Éclairement de la lumière principale (lux).
    pub light_lux: f32,
    pub ambient_color: [f32; 3],
    pub ambient_brightness: f32,
    pub horizon: [f32; 3],
    pub zenith: [f32; 3],
    /// Couleur du halo autour du soleil (ciel), nulle la nuit.
    pub sun_glow: [f32; 3],
    /// Direction du soleil (même sous l'horizon) pour le halo du ciel.
    pub sun_dir: [f32; 3],
    /// 0 en plein jour, 1 en pleine nuit : allumage des lumières.
    pub night: f32,
    /// Couleur du brouillard : l'horizon, désaturé (sinon un couchant teinte
    /// toute la ville).
    pub fog: [f32; 3],
}

/// Heure fixe quand le cycle est désactivé (début d'après-midi).
pub const FIXED_HOUR: f32 = 14.0;

/// Hauteur maximale du soleil à midi (radians).
const MAX_ELEVATION: f32 = 0.95;

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Les quatre ambiances : (ciel à l'horizon, au zénith, lumière, lux,
/// ambiance, luminosité ambiante). Le jour, le ciel remplit les ombres :
/// une surface à l'ombre garde environ le quart de l'éclairage d'une
/// surface au soleil (un dixième auparavant : ombres presque noires).
struct Mood {
    horizon: [f32; 3],
    zenith: [f32; 3],
    light: [f32; 3],
    lux: f32,
    ambient: [f32; 3],
    ambient_brightness: f32,
}

const NOON: Mood = Mood {
    horizon: [0.72, 0.80, 0.88],
    zenith: [0.30, 0.50, 0.80],
    light: [1.0, 0.96, 0.88],
    lux: 10_400.0,
    ambient: [0.72, 0.80, 0.88],
    ambient_brightness: 820.0,
};
const GOLDEN: Mood = Mood {
    horizon: [0.95, 0.78, 0.60],
    zenith: [0.38, 0.52, 0.76],
    light: [1.0, 0.80, 0.56],
    lux: 7_400.0,
    ambient: [0.84, 0.74, 0.68],
    ambient_brightness: 780.0,
};
const DUSK: Mood = Mood {
    horizon: [0.84, 0.64, 0.58],
    zenith: [0.22, 0.28, 0.48],
    light: [1.0, 0.64, 0.44],
    lux: 4_000.0,
    ambient: [0.64, 0.58, 0.66],
    ambient_brightness: 520.0,
};
const NIGHT: Mood = Mood {
    horizon: [0.07, 0.10, 0.18],
    zenith: [0.015, 0.025, 0.06],
    light: [0.55, 0.65, 0.95],
    lux: 650.0,
    ambient: [0.30, 0.38, 0.60],
    ambient_brightness: 150.0,
};

/// Ambiance à l'heure `hour` (0..24, fractionnaire).
#[must_use]
pub fn sky_at(hour: f32) -> Sky {
    // Le soleil se lève à 6 h, culmine à 12 h, se couche à 18 h ; sa course
    // va de l'est (+X) à l'ouest (-X) en passant par le sud (+Z).
    let angle = (hour - 6.0) / 12.0 * std::f32::consts::PI;
    let elevation = angle.sin() * MAX_ELEVATION;
    let azimuth = angle.cos();
    let sun = normalize([azimuth * 0.85, elevation.sin(), 0.45 + 0.2 * elevation.cos()]);
    let e = elevation; // radians au-dessus de l'horizon (négatif la nuit)

    // Poids des ambiances selon la hauteur du soleil.
    let (a, b, t) = if e > 0.3 {
        (&GOLDEN, &NOON, smoothstep(0.3, 0.6, e))
    } else if e > 0.02 {
        (&DUSK, &GOLDEN, smoothstep(0.02, 0.3, e))
    } else {
        (&NIGHT, &DUSK, smoothstep(-0.16, 0.02, e))
    };
    let night = 1.0 - smoothstep(-0.12, 0.12, e);
    // La nuit, la lumière principale est la lune, de l'autre côté du ciel.
    let moon = normalize([-sun[0], 0.75, -sun[2] * 0.5 + 0.3]);
    // La lumière qui porte les ombres ne descend pas sous ~15° : un soleil
    // rasant étire les ombres sur des kilomètres, et le volume des cascades
    // englobe alors des forêts entières (mesuré : 60 → 21 i/s à 17 h 20).
    // Le ciel et les couleurs, eux, suivent le vrai soleil.
    let low = 0.26;
    let light_dir = if e > -0.02 {
        if sun[1] < low {
            let flat = (sun[0] * sun[0] + sun[2] * sun[2]).sqrt().max(1e-6);
            let k = (1.0 - low * low).sqrt() / flat;
            [sun[0] * k, low, sun[2] * k]
        } else {
            sun
        }
    } else {
        moon
    };
    let glow = mix(DUSK.light, GOLDEN.light, smoothstep(0.0, 0.3, e));
    let glow_strength = (1.0 - smoothstep(0.2, 0.6, e)) * (1.0 - night) * 0.8;
    Sky {
        light_dir,
        light_color: mix(a.light, b.light, t),
        light_lux: a.lux + (b.lux - a.lux) * t,
        ambient_color: mix(a.ambient, b.ambient, t),
        ambient_brightness: a.ambient_brightness + (b.ambient_brightness - a.ambient_brightness) * t,
        horizon: mix(a.horizon, b.horizon, t),
        zenith: mix(a.zenith, b.zenith, t),
        sun_glow: [glow[0] * glow_strength, glow[1] * glow_strength, glow[2] * glow_strength],
        sun_dir: sun,
        night,
        fog: {
            let h = mix(a.horizon, b.horizon, t);
            let grey = (h[0] + h[1] + h[2]) / 3.0;
            mix(h, [grey * 0.92, grey * 0.97, grey * 1.08], 0.55)
        },
    }
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-6);
    [v[0] / l, v[1] / l, v[2] / l]
}

/// Heure du jeu (0..24) au tick `tick`.
#[must_use]
pub fn hour_of(tick: u64, ticks_per_day: u64) -> f32 {
    (tick % ticks_per_day.max(1)) as f32 / ticks_per_day.max(1) as f32 * 24.0
}

/// Couleur d'un sommet de la coupole céleste, direction unitaire `dir` :
/// dégradé horizon → zénith, halo autour du soleil.
#[must_use]
pub fn sky_color(sky: &Sky, dir: [f32; 3]) -> [f32; 3] {
    let up = dir[1].clamp(0.0, 1.0);
    let base = mix(sky.horizon, sky.zenith, up.powf(0.6));
    let toward_sun = (dir[0] * sky.sun_dir[0] + dir[1] * sky.sun_dir[1] + dir[2] * sky.sun_dir[2]).max(0.0);
    let halo = toward_sun.powf(6.0) * 0.35 + toward_sun.powf(64.0) * 0.5;
    [base[0] + sky.sun_glow[0] * halo, base[1] + sky.sun_glow[1] * halo, base[2] + sky.sun_glow[2] * halo]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noon_is_bright_and_midnight_is_dark_but_readable() {
        let noon = sky_at(12.0);
        let midnight = sky_at(0.0);
        assert!(noon.light_dir[1] > 0.7, "soleil haut à midi");
        assert!(noon.night < 0.01 && midnight.night > 0.99);
        assert!(noon.light_lux > 9_000.0 && midnight.light_lux < 1_000.0);
        assert!(midnight.light_dir[1] > 0.3, "la lune éclaire d'en haut");
        assert!(midnight.ambient_brightness > 100.0, "la nuit reste lisible");
        assert!(midnight.zenith[2] < noon.zenith[2]);
    }

    #[test]
    fn days_are_continuous_and_lights_come_on_at_dusk() {
        let mut previous = sky_at(0.0);
        for k in 1..=480 {
            let sky = sky_at(k as f32 * 0.05);
            assert!((sky.light_lux - previous.light_lux).abs() < 900.0, "saut de lumière à {}", k as f32 * 0.05);
            assert!((sky.night - previous.night).abs() < 0.08);
            assert!(sky.light_dir[1] >= 0.25, "pas d'ombres rasantes (coût des cascades)");
            previous = sky;
        }
        assert!(sky_at(17.5).night < 0.5 && sky_at(20.0).night > 0.9, "allumage au crépuscule");
        assert!(sky_at(7.5).night < 0.2, "extinction le matin");
        // Heure dorée : lumière chaude, horizon orangé.
        let golden = sky_at(17.0);
        assert!(golden.light_color[2] < golden.light_color[0] * 0.8);
    }

    #[test]
    fn the_sun_glows_in_the_sky_near_its_direction() {
        let sky = sky_at(17.2);
        let toward = sky_color(&sky, sky.sun_dir);
        let away = sky_color(&sky, [-sky.sun_dir[0], sky.sun_dir[1], -sky.sun_dir[2]]);
        assert!(toward[0] > away[0] + 0.1);
        assert_eq!(hour_of(600, 1200), 12.0);
    }
}

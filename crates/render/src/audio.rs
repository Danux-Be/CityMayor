//! Musique et ambiances sonores (`tools/audio/compose_audio.py` les
//! synthétise ; Ogg Vorbis embarqués dans l'exécutable).
//!
//! - **Musique** : quatre morceaux en ordre aléatoire (jamais deux fois le
//!   même de suite), un silence de 20 à 60 s entre deux, entrée en fondu.
//!   Elle joue aussi dans les menus.
//! - **Ambiances** : cinq boucles toujours lancées, dont le volume suit la
//!   caméra en partie : la ville (bâtiments autour du point visé), les
//!   oiseaux le jour, les grillons la nuit (ni l'un ni l'autre en hiver),
//!   l'eau proche, et le vent qui monte avec l'altitude.
//!
//! `M` coupe ou rend le son. Volumes : réglages du joueur (`Settings`).

use bevy::audio::{AudioPlayer, AudioSink, AudioSinkPlayback, AudioSource, PlaybackSettings, Volume};
use bevy::prelude::*;

use crate::screens::{AppState, PlayerSettings};
use crate::viewer::{CurrentSky, OrbitCamera, Sim};

const MUSIC: [&[u8]; 4] = [
    include_bytes!("../assets/audio/music_morning_avenue.ogg"),
    include_bytes!("../assets/audio/music_green_belt.ogg"),
    include_bytes!("../assets/audio/music_harbour_lights.ogg"),
    include_bytes!("../assets/audio/music_night_shift.ogg"),
];

/// Ambiances, dans l'ordre de [`Ambience`].
const AMBIENCES: [&[u8]; 5] = [
    include_bytes!("../assets/audio/ambience_city.ogg"),
    include_bytes!("../assets/audio/ambience_birds.ogg"),
    include_bytes!("../assets/audio/ambience_night.ogg"),
    include_bytes!("../assets/audio/ambience_water.ogg"),
    include_bytes!("../assets/audio/ambience_wind.ogg"),
];

/// Niveau de chaque ambiance à pleine intensité (les boucles sont
/// normalisées ; la ville et l'eau masqueraient le reste).
const AMBIENCE_GAIN: [f32; 5] = [0.85, 0.75, 0.7, 0.7, 0.6];

/// Niveau de la musique à 100 %.
const MUSIC_GAIN: f32 = 0.9;
/// Entrée en fondu d'un morceau (s).
const MUSIC_FADE_S: f32 = 4.0;
/// Temps de réponse des ambiances (s).
const AMBIENCE_EASE_S: f32 = 1.6;

#[derive(Debug)]
pub struct SoundPlugin;

impl Plugin for SoundPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Jukebox>()
            .init_resource::<Soundscape>()
            .init_resource::<Muted>()
            .add_systems(Startup, load_sounds)
            .add_systems(Update, (toggle_mute, play_music, mix_ambience));
    }
}

#[derive(Resource, Default)]
struct Muted(bool);

#[derive(Resource, Default)]
struct Sounds {
    music: Vec<Handle<AudioSource>>,
    ambiences: Vec<Handle<AudioSource>>,
}

#[derive(Component)]
struct MusicTrack {
    age_s: f32,
}

#[derive(Component)]
struct AmbienceLoop(usize);

/// Le morceau courant, le silence avant le suivant.
#[derive(Resource)]
struct Jukebox {
    last: Option<usize>,
    /// Silence restant avant le prochain morceau (s).
    wait_s: f32,
    seed: u64,
}

impl Default for Jukebox {
    fn default() -> Self {
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(7, |d| d.as_nanos() as u64);
        Self { last: None, wait_s: 2.0, seed }
    }
}

impl Jukebox {
    fn roll(&mut self) -> u64 {
        // xorshift64*
        self.seed ^= self.seed >> 12;
        self.seed ^= self.seed << 25;
        self.seed ^= self.seed >> 27;
        self.seed.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn next_track(&mut self) -> usize {
        let n = MUSIC.len();
        let mut pick = (self.roll() % n as u64) as usize;
        if Some(pick) == self.last {
            pick = (pick + 1 + (self.roll() % (n as u64 - 1)) as usize) % n;
        }
        self.last = Some(pick);
        pick
    }
}

/// Niveaux des ambiances (0..1) et relevé du voisinage de la caméra.
#[derive(Resource, Default)]
struct Soundscape {
    levels: [f32; 5],
    targets: [f32; 5],
    since_survey_s: f32,
}

fn load_sounds(mut commands: Commands, mut sources: ResMut<Assets<AudioSource>>) {
    let mut add = |bytes: &'static [u8]| sources.add(AudioSource { bytes: bytes.into() });
    let sounds = Sounds { music: MUSIC.iter().map(|b| add(b)).collect(), ambiences: AMBIENCES.iter().map(|b| add(b)).collect() };
    for (k, handle) in sounds.ambiences.iter().enumerate() {
        commands.spawn((AudioPlayer(handle.clone()), PlaybackSettings { volume: Volume::Linear(0.0), ..PlaybackSettings::LOOP }, AmbienceLoop(k)));
    }
    commands.insert_resource(sounds);
}

fn toggle_mute(keys: Res<ButtonInput<KeyCode>>, mut muted: ResMut<Muted>) {
    if keys.just_pressed(KeyCode::KeyM) {
        muted.0 = !muted.0;
    }
}

fn play_music(
    mut commands: Commands,
    time: Res<Time>,
    sounds: Option<Res<Sounds>>,
    settings: Option<Res<PlayerSettings>>,
    muted: Res<Muted>,
    mut jukebox: ResMut<Jukebox>,
    mut tracks: Query<(Entity, &mut MusicTrack, Option<&mut AudioSink>)>,
) {
    let Some(sounds) = sounds else { return };
    let dt = time.delta_secs();
    let volume = settings.map_or(0.5, |s| f32::from(s.0.music_percent) / 100.0) * MUSIC_GAIN * if muted.0 { 0.0 } else { 1.0 };
    let mut playing = false;
    for (entity, mut track, sink) in &mut tracks {
        track.age_s += dt;
        let Some(mut sink) = sink else {
            playing = true;
            continue;
        };
        if sink.empty() {
            commands.entity(entity).despawn();
            // Silence avant le morceau suivant.
            jukebox.wait_s = 20.0 + (jukebox.roll() % 40) as f32;
            continue;
        }
        playing = true;
        let fade = (track.age_s / MUSIC_FADE_S).clamp(0.0, 1.0);
        sink.set_volume(Volume::Linear(volume * fade * fade));
    }
    if playing {
        return;
    }
    jukebox.wait_s -= dt;
    if jukebox.wait_s > 0.0 {
        return;
    }
    let k = jukebox.next_track();
    commands.spawn((
        AudioPlayer(sounds.music[k].clone()),
        PlaybackSettings { volume: Volume::Linear(0.0), ..PlaybackSettings::DESPAWN },
        MusicTrack { age_s: 0.0 },
    ));
}

/// Ce que le joueur entend autour du point visé : (ville, oiseaux, nuit,
/// eau, vent), chacun dans 0..1.
fn survey(sim: &Sim, focus: Vec3, eye: Vec3, night: f32) -> [f32; 5] {
    let world = &sim.world;
    let tile = world.config().tile_size_m as f32;
    let grid = world.zoning().grid();
    let ground = crate::nature::ground_altitude_m(world, focus.x, focus.z);
    let height = (eye.y - ground).max(0.0);
    // Proche du sol : tout s'entend ; de très haut, presque plus rien
    // sinon le vent.
    let near = (1.0 - (height - 60.0) / 900.0).clamp(0.12, 1.0);
    // Rayon d'écoute : plus large quand on voit de plus haut.
    let radius_m = (120.0 + height * 0.35).min(450.0);
    let (cx, cz) = (focus.x / tile, focus.z / tile);
    let r = (radius_m / tile).ceil() as i32;
    let step = (r / 6).max(1);
    let (mut built, mut wet, mut count) = (0u32, 0u32, 0u32);
    for dz in (-r..=r).step_by(step as usize) {
        for dx in (-r..=r).step_by(step as usize) {
            if dx * dx + dz * dz > r * r {
                continue;
            }
            let (x, z) = (cx as i64 + i64::from(dx), cz as i64 + i64::from(dz));
            count += 1;
            if world.water_at_tile(x, z).is_some() {
                wet += 1;
            }
            let (Ok(ux), Ok(uz)) = (u32::try_from(x), u32::try_from(z)) else { continue };
            if grid.tile_at(ux, uz).and_then(|t| world.buildings().at(t)).is_some() {
                built += 1;
            }
        }
    }
    let count = count.max(1) as f32;
    // Une ville dense occupe à peu près un tiers des tuiles.
    let city = (built as f32 / count * 3.0).min(1.0);
    let water = (wet as f32 / count * 2.5).min(1.0);
    let season = crate::season::SeasonLook::of(world);
    let alive = 1.0 - season.winter.clamp(0.0, 1.0) * 0.85;
    let day = 1.0 - night;
    let wind = 0.12 + 0.88 * ((height - 150.0) / 1_300.0).clamp(0.0, 1.0);
    [
        city * near * (1.0 - 0.45 * night),
        day * alive * (1.0 - city * 0.75) * near,
        night * alive * (1.0 - city * 0.6) * near,
        water * near,
        wind + season.winter * 0.15,
    ]
}

#[allow(clippy::too_many_arguments)]
fn mix_ambience(
    time: Res<Time>,
    state: Res<State<AppState>>,
    sim: Option<Res<Sim>>,
    sky: Res<CurrentSky>,
    cameras: Query<(&GlobalTransform, &OrbitCamera)>,
    settings: Option<Res<PlayerSettings>>,
    muted: Res<Muted>,
    mut scape: ResMut<Soundscape>,
    mut loops: Query<(&AmbienceLoop, &mut AudioSink)>,
) {
    let dt = time.delta_secs();
    scape.since_survey_s += dt;
    let in_game = *state.get() == AppState::InGame;
    if scape.since_survey_s >= 0.5 {
        scape.since_survey_s = 0.0;
        scape.targets = match (in_game, sim.as_deref(), cameras.iter().next()) {
            (true, Some(sim), Some((eye, orbit))) => survey(sim, orbit.focus, eye.translation(), sky.0.night),
            _ => [0.0; 5],
        };
        debug!("ambiances (ville, oiseaux, nuit, eau, vent) : {:.2?}", scape.targets);
    }
    let ease = 1.0 - (-dt / AMBIENCE_EASE_S).exp();
    let master = settings.map_or(0.75, |s| f32::from(s.0.ambience_percent) / 100.0) * if muted.0 { 0.0 } else { 1.0 };
    for k in 0..5 {
        scape.levels[k] += (scape.targets[k] - scape.levels[k]) * ease;
    }
    for (ambience, mut sink) in &mut loops {
        let level = scape.levels[ambience.0];
        sink.set_volume(Volume::Linear(level * AMBIENCE_GAIN[ambience.0] * master));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_jukebox_never_plays_the_same_track_twice_in_a_row() {
        let mut jukebox = Jukebox { last: None, wait_s: 0.0, seed: 42 };
        let mut previous = jukebox.next_track();
        let mut seen = [false; MUSIC.len()];
        for _ in 0..200 {
            let next = jukebox.next_track();
            assert_ne!(next, previous);
            seen[next] = true;
            previous = next;
        }
        assert!(seen.iter().all(|s| *s), "tous les morceaux passent");
    }

    #[test]
    fn every_sound_is_an_ogg_file() {
        for bytes in MUSIC.iter().chain(AMBIENCES.iter()) {
            assert_eq!(&bytes[..4], b"OggS");
        }
    }
}

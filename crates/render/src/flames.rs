//! Flammes et fumée des bâtiments en feu (services, lot 9).
//!
//! Pour chaque feu proche de la caméra : des flammes sur la hauteur du
//! bâtiment, plus hautes à mesure qu'il brûle, et un panache de fumée noire
//! qui monte et s'élargit. Pompiers sur place : flammes réduites, vapeur
//! blanche. La nuit, une lueur orange qui vacille. Ce n'est que de
//! l'affichage : la simulation ne lit rien d'ici.

use bevy::asset::RenderAssetUsages;
use bevy::image::ImageSampler;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

use crate::nature::ground_altitude_m;
use crate::urban;
use crate::viewer::Sim;

/// Feux affichés au plus (les plus proches de la caméra).
const MAX_FIRES: usize = 24;
/// Feux éclairés au plus (lueur la nuit).
const MAX_GLOWS: usize = 4;
/// Distance maximale d'un feu affiché (m).
const FIRE_RANGE_M: f32 = 2_000.0;
/// Flammes et bouffées de fumée par feu.
const FLAMES: usize = 10;
const PUFFS: usize = 12;
/// Paliers de transparence de la fumée (du plus dense au plus léger).
const SMOKE_STEPS: usize = 4;

#[derive(Component)]
pub(crate) struct FirePart;

/// Flammes et bouffées : position, visibilité, matériau.
type Parts<'w, 's> =
    Query<'w, 's, (&'static mut Transform, &'static mut Visibility, &'static mut MeshMaterial3d<StandardMaterial>), (With<FirePart>, Without<FireGlow>)>;
/// Lueurs : position, visibilité, lumière.
type Glows<'w, 's> = Query<'w, 's, (&'static mut Transform, &'static mut Visibility, &'static mut PointLight), (With<FireGlow>, Without<FirePart>)>;

#[derive(Component)]
pub(crate) struct FireGlow;

#[derive(Default)]
pub(crate) struct FireFx {
    quad: Handle<Mesh>,
    flame: Handle<StandardMaterial>,
    glow: Handle<StandardMaterial>,
    /// Fumée noire, puis vapeur blanche, par palier de transparence.
    smoke: Vec<Handle<StandardMaterial>>,
    steam: Vec<Handle<StandardMaterial>>,
    parts: Vec<Entity>,
    glows: Vec<Entity>,
}

/// Disque flou : blanc au centre, transparent au bord.
fn soft_disc() -> Image {
    const N: u32 = 64;
    let mut data = Vec::with_capacity((N * N * 4) as usize);
    for y in 0..N {
        for x in 0..N {
            let (u, v) = ((x as f32 + 0.5) / N as f32 * 2.0 - 1.0, (y as f32 + 0.5) / N as f32 * 2.0 - 1.0);
            let r2 = (u * u + v * v).min(1.0);
            let a = (1.0 - r2).powi(2);
            data.extend([255, 255, 255, (a * 255.0) as u8]);
        }
    }
    let mut image = Image::new(
        Extent3d { width: N, height: N, depth_or_array_layers: 1 },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::linear();
    image
}

/// Bruit pseudo-aléatoire stable dans `[0, 1)`.
fn hash01(a: u32, b: u32) -> f32 {
    let mut z = u64::from(a).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ u64::from(b).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z ^= z >> 29;
    z = z.wrapping_mul(0x94D0_49BB_1331_11EB);
    ((z >> 40) as f32) / (1u64 << 24) as f32
}

/// Un feu à dessiner : position du pied, hauteur, rayon, dégâts, pompiers.
struct Shown {
    distance: f32,
    base: Vec3,
    height: f32,
    radius: f32,
    damage: f32,
    fighting: bool,
    seed: u32,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn fire_effects(
    mut commands: Commands,
    sim: Res<Sim>,
    time: Res<Time>,
    cameras: Query<&GlobalTransform, With<Camera3d>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut state: Local<FireFx>,
    mut parts: Parts,
    mut glows: Glows,
) {
    let Some(eye) = cameras.iter().next().map(GlobalTransform::translation) else { return };
    let world = &sim.world;
    let Some(fire) = world.fire() else {
        for (_, mut visibility, _) in &mut parts {
            *visibility = Visibility::Hidden;
        }
        for (_, mut visibility, _) in &mut glows {
            *visibility = Visibility::Hidden;
        }
        return;
    };
    if state.smoke.is_empty() {
        let disc = images.add(soft_disc());
        let quad = Rectangle::new(1.0, 1.0);
        state.quad = meshes.add(quad);
        let material = |color: Color, mode: AlphaMode| StandardMaterial {
            base_color: color,
            base_color_texture: Some(disc.clone()),
            alpha_mode: mode,
            unlit: true,
            cull_mode: None,
            fog_enabled: true,
            ..default()
        };
        // Cœur opaque (visible en plein jour) ; halo additif autour.
        state.flame = materials.add(material(Color::srgba(1.0, 0.62, 0.16, 0.95), AlphaMode::Blend));
        state.glow = materials.add(material(Color::srgb(1.0, 0.35, 0.05), AlphaMode::Add));
        for k in 0..SMOKE_STEPS {
            let alpha = 0.9 * (1.0 - k as f32 / SMOKE_STEPS as f32);
            state.smoke.push(materials.add(material(Color::srgba(0.12, 0.11, 0.1, alpha), AlphaMode::Blend)));
            state.steam.push(materials.add(material(Color::srgba(0.92, 0.92, 0.94, alpha * 0.8), AlphaMode::Blend)));
        }
    }

    // Les feux les plus proches de la caméra.
    let now = world.current_tick();
    let mut shown: Vec<Shown> = fire
        .blazes()
        .filter_map(|(slot, blaze)| {
            let b = world.buildings().get(sim_core::BuildingId::new(slot as u32))?;
            let lot = world.lots().at(b.tile)?;
            let (x, z) = (lot.center.x.to_f32(), lot.center.y.to_f32());
            let distance = Vec2::new(x - eye.x, z - eye.z).length();
            if distance > FIRE_RANGE_M {
                return None;
            }
            let (arch, floors) = urban::archetype(b.kind, world.building_density(b));
            let radius = lot.width.min(lot.depth).to_f32() * 0.32;
            Some(Shown {
                distance,
                base: Vec3::new(x, ground_altitude_m(world, x, z), z),
                height: urban::archetype_height_m(arch, floors).max(4.0),
                radius: radius.max(2.0),
                damage: blaze.damage as f32 / 1_000.0,
                fighting: blaze.fighting(now),
                seed: slot as u32,
            })
        })
        .collect();
    shown.sort_by(|a, b| a.distance.total_cmp(&b.distance));
    shown.truncate(MAX_FIRES);

    let wanted = shown.len() * (FLAMES + PUFFS);
    while state.parts.len() < wanted {
        let entity = commands
            .spawn((
                FirePart,
                Mesh3d(state.quad.clone()),
                MeshMaterial3d(state.flame.clone()),
                Transform::default(),
                Visibility::Hidden,
                bevy::light::NotShadowCaster,
            ))
            .id();
        state.parts.push(entity);
    }
    while state.glows.len() < shown.len().min(MAX_GLOWS) {
        let entity = commands
            .spawn((
                FireGlow,
                PointLight { color: Color::srgb(1.0, 0.5, 0.15), intensity: 0.0, range: 60.0, shadow_maps_enabled: false, ..default() },
                Transform::default(),
                Visibility::Hidden,
            ))
            .id();
        state.glows.push(entity);
    }

    let t = time.elapsed_secs();
    let face = |at: Vec3| {
        let d = eye - at;
        Quat::from_rotation_y(d.x.atan2(d.z))
    };
    for (k, entity) in state.parts.clone().into_iter().enumerate() {
        let Ok((mut transform, mut visibility, mut material)) = parts.get_mut(entity) else { continue };
        let Some(fire) = shown.get(k / (FLAMES + PUFFS)) else {
            *visibility = Visibility::Hidden;
            continue;
        };
        let i = k % (FLAMES + PUFFS);
        let (r1, r2, r3) = (hash01(fire.seed, i as u32), hash01(fire.seed, i as u32 + 101), hash01(fire.seed, i as u32 + 203));
        // Le feu prend vite, puis grandit avec les dégâts ; les pompiers
        // l'étouffent.
        let strength = (0.7 + fire.damage) * if fire.fighting { 0.4 } else { 1.0 };
        let angle = r1 * std::f32::consts::TAU;
        let ring = Vec3::new(angle.cos(), 0.0, angle.sin()) * fire.radius * (0.3 + 0.7 * r2);
        if i < FLAMES {
            // Flamme : sur la hauteur du bâtiment, vacille.
            // Une sur trois : halo plus large derrière les flammes.
            let halo = i % 3 == 0;
            let flicker = 0.75 + 0.25 * (t * (7.0 + 5.0 * r3) + r1 * 20.0).sin();
            let size = (6.0 + 8.0 * r3) * strength * if halo { 1.8 } else { 1.0 };
            let at = fire.base + ring + Vec3::Y * (fire.height * (0.45 + 0.55 * r2) + size * 0.35);
            transform.translation = at;
            transform.rotation = face(at);
            transform.scale = Vec3::new(size * 0.7, size * flicker * 1.5, 1.0);
            material.0 = if halo { state.glow.clone() } else { state.flame.clone() };
        } else {
            // Bouffée : part du toit, monte, s'élargit, s'efface.
            let phase = (t / (5.0 + 3.0 * r3) + r1).fract();
            let size = (7.0 + 26.0 * phase) * (0.5 + 0.5 * strength);
            let drift = Vec3::new(10.0, 0.0, 5.0) * phase;
            let at = fire.base + ring * 0.5 + drift + Vec3::Y * (fire.height + 4.0 + 50.0 * phase);
            transform.translation = at;
            transform.rotation = face(at);
            transform.scale = Vec3::new(size, size, 1.0);
            let step = ((phase * SMOKE_STEPS as f32) as usize).min(SMOKE_STEPS - 1);
            material.0 = if fire.fighting { state.steam[step].clone() } else { state.smoke[step].clone() };
        }
        *visibility = Visibility::Visible;
    }
    for (k, entity) in state.glows.clone().into_iter().enumerate() {
        let Ok((mut transform, mut visibility, mut light)) = glows.get_mut(entity) else { continue };
        match shown.get(k) {
            Some(fire) => {
                let flicker = 0.8 + 0.2 * (t * 9.0 + fire.seed as f32).sin();
                let strength = (0.45 + fire.damage) * if fire.fighting { 0.3 } else { 1.0 };
                transform.translation = fire.base + Vec3::Y * (fire.height * 0.6 + 3.0);
                light.intensity = 4.0e6 * strength * flicker;
                *visibility = Visibility::Visible;
            }
            None => *visibility = Visibility::Hidden,
        }
    }
}

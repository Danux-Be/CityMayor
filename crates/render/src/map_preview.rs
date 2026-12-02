//! Aperçu d'une carte avant de commencer : image vue du dessus et chiffres.
//!
//! Aucun Bevy ici. L'aperçu est tiré du **monde réellement généré** (celui de
//! la partie), donc ce qu'on voit est ce qu'on joue ; une ébauche l'attend.

use sim_core::{MapType, RoadClass, World, WorldGen, WorldGenParams};

/// Côté de l'image (pixels) et couleur de la route d'entrée.
pub const SIZE: u32 = 320;
const ROAD: [f32; 3] = [0.98, 0.92, 0.70];

/// Ce que le joueur compare entre deux cartes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MapStats {
    pub area_km2: f32,
    /// Part (%) hors d'eau et à moins de 10 % de pente.
    pub buildable_percent: u32,
    pub water_percent: u32,
    pub forest_percent: u32,
    /// Altitude maximale (m) de la zone jouable.
    pub highest_m: i32,
    pub tributaries: usize,
}

/// Image RGBA (sRVB 8 bits, ligne par ligne) et chiffres.
#[derive(Clone, Debug, PartialEq)]
pub struct MapPreview {
    pub pixels: Vec<u8>,
    /// `None` : ébauche.
    pub stats: Option<MapStats>,
}

/// Aperçu de la zone jouable d'un monde.
#[must_use]
pub fn preview(world: &World) -> MapPreview {
    let (w, h) = crate::nature::play_size_m(world);
    let step = [w / SIZE as f32, h / SIZE as f32];
    let mut pixels = relief(
        step,
        |x, z| crate::nature::ground_altitude_m(world, x, z),
        |x, z, a| crate::nature::forest_density(world, x, z, a),
        |x, z| crate::nature::water_level_m(world, x, z),
    );
    draw_roads(world, step, &mut pixels);
    draw_territory(world, step, &mut pixels);
    MapPreview { pixels, stats: Some(stats(world)) }
}

/// Image immédiate d'une grande carte, sans érosion ni chiffres.
#[must_use]
pub fn draft(map: MapType, seed: u64) -> MapPreview {
    let side = i64::from(crate::scene::LARGE_MAP_TILES) * i64::from(sim_core::TILE_SIZE_M);
    let generator = WorldGen::draft(WorldGenParams::large_map(map, seed), side, side);
    let cm = |v: f32| (v * 100.0) as i64;
    let step = [side as f32 / SIZE as f32; 2];
    let pixels = relief(
        step,
        |x, z| generator.altitude_cm(cm(x), cm(z)) as f32 / 100.0,
        |x, z, a| generator.forest_density_q16(cm(x), cm(z), (a * 100.0) as i32) as f32 / 65_536.0,
        |_, _| None,
    );
    MapPreview { pixels, stats: None }
}

/// Relief ombré : eau, plages, roche, herbe et forêts.
fn relief(step: [f32; 2], altitude: impl Fn(f32, f32) -> f32, forest: impl Fn(f32, f32, f32) -> f32, water: impl Fn(f32, f32) -> Option<f32>) -> Vec<u8> {
    let heights: Vec<f32> = (0..SIZE * SIZE)
        .map(|i| altitude(((i % SIZE) as f32 + 0.5) * step[0], ((i / SIZE) as f32 + 0.5) * step[1]))
        .collect();
    let height = |px: u32, py: u32| heights[(py.min(SIZE - 1) * SIZE + px.min(SIZE - 1)) as usize];
    let mut pixels = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for py in 0..SIZE {
        for px in 0..SIZE {
            let a = height(px, py);
            let dx = (height(px + 1, py) - a) / step[0];
            let dz = (height(px, py + 1) - a) / step[1];
            let slope = dx.hypot(dz);
            let level = water((px as f32 + 0.5) * step[0], (py as f32 + 0.5) * step[1]).or((a <= 0.0).then_some(0.0));
            let color = if let Some(level) = level {
                let depth = ((level - a) / 8.0).clamp(0.0, 1.0);
                [0.36 - 0.22 * depth, 0.60 - 0.26 * depth, 0.72 - 0.20 * depth]
            } else {
                let x = (px as f32 + 0.5) * step[0];
                let z = (py as f32 + 0.5) * step[1];
                let forest = forest(x, z, a);
                let base = if a < 1.2 {
                    [0.84, 0.77, 0.58]
                } else if slope > 0.55 {
                    [0.58, 0.54, 0.49]
                } else {
                    let mix = |g: f32, t: f32| g + (t - g) * forest;
                    [mix(0.50, 0.24), mix(0.62, 0.42), mix(0.34, 0.22)]
                };
                // Soleil au nord-ouest, relief accentué pour se lire.
                let (nx, nz) = (dx * 3.0, dz * 3.0);
                let light = ((-0.6 * nx - 0.6 * nz + 0.8) / (nx * nx + nz * nz + 1.0).sqrt()).clamp(0.25, 1.35);
                base.map(|c: f32| c * (0.35 + 0.75 * light))
            };
            for c in color {
                pixels.push((c.clamp(0.0, 1.0) * 255.0) as u8);
            }
            pixels.push(255);
        }
    }
    pixels
}

/// Contour du territoire de départ.
fn draw_territory(world: &World, step: [f32; 2], pixels: &mut [u8]) {
    let tile = world.config().tile_size_m as f32;
    let owned = |px: u32, py: u32| {
        px < SIZE && py < SIZE && world.owns_tile(((px as f32 + 0.5) * step[0] / tile) as u32, ((py as f32 + 0.5) * step[1] / tile) as u32)
    };
    if world.territory().is_none() {
        return;
    }
    for py in 0..SIZE {
        for px in 0..SIZE {
            let edge = owned(px, py) && [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|&(dx, dy)| !owned(px.wrapping_add_signed(dx), py.wrapping_add_signed(dy)));
            if edge {
                let i = (py * SIZE + px) as usize * 4;
                pixels[i..i + 3].copy_from_slice(&[255, 255, 255]);
            }
        }
    }
}

/// Routes de départ, par-dessus le relief.
fn draw_roads(world: &World, step: [f32; 2], pixels: &mut [u8]) {
    for (id, segment) in world.roads().segments() {
        let Some(line) = world.roads().segment_polyline(id, segment.curve.suggested_steps().max(2)) else { continue };
        let radius = if segment.spec.class == RoadClass::Highway { 2i32 } else { 1 };
        for w in line.windows(2) {
            let a = [w[0].x.to_f32() / step[0], w[0].y.to_f32() / step[1]];
            let b = [w[1].x.to_f32() / step[0], w[1].y.to_f32() / step[1]];
            let n = (b[0] - a[0]).abs().max((b[1] - a[1]).abs()).ceil().max(1.0) as i32;
            for k in 0..=n {
                let t = k as f32 / n as f32;
                let (cx, cy) = ((a[0] + (b[0] - a[0]) * t) as i32, (a[1] + (b[1] - a[1]) * t) as i32);
                for y in cy - radius..=cy + radius {
                    for x in cx - radius..=cx + radius {
                        if x >= 0 && y >= 0 && x < SIZE as i32 && y < SIZE as i32 {
                            let i = (y as usize * SIZE as usize + x as usize) * 4;
                            for (c, v) in ROAD.iter().enumerate() {
                                pixels[i + c] = (v * 255.0) as u8;
                            }
                        }
                    }
                }
            }
        }
    }
}

fn stats(world: &World) -> MapStats {
    let heights = world.terrain().heights();
    let tile = world.config().tile_size_m;
    let total = heights.len().max(1);
    let (mut water, mut flat, mut forest, mut highest) = (0usize, 0usize, 0usize, 0);
    for (id, &cm) in heights.iter() {
        highest = highest.max(cm);
        if world.terrain().water_level_cm(id).is_some() {
            water += 1;
            continue;
        }
        flat += usize::from(world.terrain().max_slope_cm(id) <= tile * 10);
        if let Some((x, y)) = heights.xy(id) {
            let at = |v: u32| (v as f32 + 0.5) * tile as f32;
            forest += usize::from(crate::nature::forest_density(world, at(x), at(y), cm as f32 / 100.0) > 0.5);
        }
    }
    let percent = |n: usize| (n * 100 / total) as u32;
    MapStats {
        area_km2: total as f32 * (tile * tile) as f32 / 1.0e6,
        buildable_percent: percent(flat),
        water_percent: percent(water),
        forest_percent: percent(forest),
        highest_m: highest / 100,
        tributaries: world.worldgen().and_then(sim_core::WorldGen::relief).map_or(0, |r| r.tributaries().len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_shows_the_map_and_its_road() {
        let mut world = crate::scene::map_world(MapType::Coast, 2);
        world.tick();
        let preview = preview(&world);
        assert_eq!(preview.pixels.len(), (SIZE * SIZE * 4) as usize);
        let s = preview.stats.unwrap();
        assert!((4.0..4.4).contains(&s.area_km2), "{s:?}");
        assert!(s.buildable_percent >= 45 && s.water_percent > 5 && s.highest_m > 5, "{s:?}");
        let road = ROAD.map(|c| (c * 255.0) as u8);
        assert!(preview.pixels.chunks_exact(4).filter(|p| p[..3] == road).count() > 30, "route d'entrée visible");
    }
}

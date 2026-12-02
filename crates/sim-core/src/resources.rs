//! Ressources naturelles du sous-sol et du sol : terres fertiles, minerai,
//! pétrole, nappes d'eau.
//!
//! La richesse se déduit de la graine et du relief **naturel** : elle ne
//! change pas en jeu. Chaque type de carte fixe la part de terre ferme qui
//! porte chaque ressource ; le seuil s'y ajuste, quelle que soit la graine.

use crate::fixed::Fixed;
use crate::grid::Grid;
use crate::ids::TileId;
use crate::worldgen::{fbm, isqrt};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Resource {
    Fertile,
    Ore,
    Oil,
    Groundwater,
}

impl Resource {
    pub const ALL: [Self; 4] = [Self::Fertile, Self::Ore, Self::Oil, Self::Groundwater];
    /// Ressources que l'industrie exploite (les nappes serviront au réseau
    /// d'eau).
    pub const INDUSTRIAL: [Self; 3] = [Self::Fertile, Self::Ore, Self::Oil];

    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::Fertile => "resource-fertile",
            Self::Ore => "resource-ore",
            Self::Oil => "resource-oil",
            Self::Groundwater => "resource-groundwater",
        }
    }
}

/// Part (%) de la terre ferme portant chaque ressource, dans l'ordre de
/// [`Resource::ALL`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResourceParams {
    pub percent: [u8; 4],
}

/// Redevance mensuelle par emploi d'une usine sur un gisement plein (cents).
pub const ROYALTY_PER_JOB_CENTS: i64 = 300;

/// Côté d'une case de ressource (tuiles).
const CELL: u32 = 4;

/// Richesse de chaque ressource par case de 4 × 4 tuiles (0 à 255).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resources {
    width: u32,
    cells: Vec<[u8; 4]>,
}

impl Resources {
    /// `ground` : relief naturel (cm) ; `wet` : la tuile est sous l'eau.
    #[must_use]
    pub fn generate(params: ResourceParams, seed: u64, ground: &Grid<i32>, tile_size_m: i32, wet: impl Fn(TileId) -> bool) -> Self {
        let (width, height) = (ground.width().div_ceil(CELL), ground.height().div_ceil(CELL));
        let size = i64::from(tile_size_m) * 100 * i64::from(CELL);
        let tile = |cx: u32, cy: u32| ground.tile_at((cx * CELL + CELL / 2).min(ground.width() - 1), (cy * CELL + CELL / 2).min(ground.height() - 1));
        let altitude = |cx: u32, cy: u32| tile(cx.min(width - 1), cy.min(height - 1)).and_then(|t| ground.get(t)).map_or(0, |a| i64::from(*a));
        let mut land = Vec::with_capacity((width * height) as usize);
        let mut scores: Vec<[i64; 4]> = Vec::with_capacity((width * height) as usize);
        for cy in 0..height {
            for cx in 0..width {
                let (x, y, alt) = (i64::from(cx) * size, i64::from(cy) * size, altitude(cx, cy));
                let slope = (altitude(cx + 1, cy) - alt).abs().max((altitude(cx, cy + 1) - alt).abs());
                // Bruit 0..65536 ; le relief décale le score.
                let noise = |wavelength_m: i64, salt: u64| fbm(seed, x, y, wavelength_m * 100, 3, salt);
                land.push(tile(cx, cy).is_some_and(|t| !wet(t)));
                scores.push([
                    noise(1_400, 0x41) - slope * 30 - (alt - 2_500).max(0) * 4,
                    noise(1_100, 0x42) + slope.min(400) * 20 + alt.clamp(0, 8_000) * 2,
                    noise(1_700, 0x43),
                    noise(1_500, 0x44) - alt.clamp(0, 8_000) * 2,
                ]);
            }
        }
        let mut cells = vec![[0u8; 4]; scores.len()];
        for (k, percent) in params.percent.into_iter().enumerate() {
            let mut sorted: Vec<i64> = scores.iter().zip(&land).filter(|(_, l)| **l).map(|(s, _)| s[k]).collect();
            sorted.sort_unstable();
            let count = sorted.len() * usize::from(percent.min(100)) / 100;
            if count == 0 {
                continue;
            }
            let (low, high) = (sorted[sorted.len() - count], sorted[sorted.len() - 1]);
            let span = (high - low).max(1);
            for ((cell, score), land) in cells.iter_mut().zip(&scores).zip(&land) {
                if *land && score[k] >= low {
                    // Racine : les gisements sont riches vite, pas au seul sommet.
                    cell[k] = isqrt((score[k] - low) * 255 * 255 / span).clamp(1, 255) as u8;
                }
            }
        }
        Self { width, cells }
    }

    /// Richesse d'une ressource sur une tuile, `[0, 1]`.
    #[must_use]
    pub fn richness(&self, resource: Resource, tile_x: u32, tile_y: u32) -> Fixed {
        let cell = self.cells.get(((tile_y / CELL) * self.width + tile_x / CELL) as usize);
        Fixed::from_ratio(cell.map_or(0, |c| i32::from(c[resource as usize])), 255)
    }

    /// La plus riche des ressources industrielles d'une tuile.
    #[must_use]
    pub fn best_industrial(&self, tile_x: u32, tile_y: u32) -> Option<(Resource, Fixed)> {
        Resource::INDUSTRIAL
            .into_iter()
            .map(|r| (r, self.richness(r, tile_x, tile_y)))
            .filter(|(_, v)| *v > Fixed::ZERO)
            .max_by_key(|(_, v)| *v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slope() -> Grid<i32> {
        let mut g = Grid::new_filled(256, 256, 0);
        for i in 0..256 * 256u32 {
            let t = TileId::new(i);
            if let Some(v) = g.get_mut(t) {
                *v = (i % 256) as i32 * 20 - 500;
            }
        }
        g
    }

    #[test]
    fn shares_are_met_on_land_only_and_repeat() {
        let ground = slope();
        let wet = |t: TileId| ground.get(t).is_some_and(|a| *a <= 0);
        let params = ResourceParams { percent: [20, 10, 5, 0] };
        let a = Resources::generate(params, 7, &ground, 8, wet);
        assert_eq!(a, Resources::generate(params, 7, &ground, 8, wet));
        assert_ne!(a, Resources::generate(params, 8, &ground, 8, wet));
        let land = a.cells.iter().enumerate().filter(|(i, _)| ((*i % 64) * 4 + 2) as i32 * 20 - 500 > 0).count();
        for (k, percent) in params.percent.into_iter().enumerate() {
            let found = a.cells.iter().filter(|c| c[k] > 0).count();
            let wanted = land * usize::from(percent) / 100;
            assert!(found >= wanted && found <= wanted + wanted / 10, "{k} : {found} / {wanted}");
        }
        assert_eq!(a.richness(Resource::Ore, 2, 100), Fixed::ZERO, "sous l'eau");
    }
}

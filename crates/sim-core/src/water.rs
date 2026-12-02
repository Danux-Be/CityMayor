//! Eau : surface des plans d'eau, tuile par tuile.
//!
//! La mer et le fleuve restent à 0 m : tout sol à cette altitude ou dessous est
//! de l'eau. Les rivières en pente et les lacs perchés (grandes cartes) ont une
//! surface **naturelle** par tuile, donnée par le générateur. Le relief peut
//! changer (terrassement) : [`settle`] en déduit la surface réelle.
//!
//! # Règles
//! - une tuile naturellement en eau le reste tant que son sol est sous sa
//!   surface ; comblée, elle est sèche ;
//! - un creux relié à une rivière se remplit à son niveau s'il est fermé ; s'il
//!   donne sur plus bas, l'eau n'y fait qu'un filet qui s'épuise.
//!
//! C'est un équilibre, pas un écoulement : même relief, même eau, sans état
//! caché ni coût par tick.

use std::collections::VecDeque;

use crate::grid::Grid;
use crate::relief::DRY;
use crate::terrain::{Terrain, WATER_LEVEL_CM};
use crate::world::World;

/// Tuiles au plus dans un creux rempli : au-delà, c'est un débordement.
const FILL_LIMIT: usize = 20_000;
/// Épaisseur d'un filet d'eau qui s'échappe (cm), et perte par tuile.
const SHEET_CM: i32 = 60;
const SHEET_LOSS_CM: i32 = 2;

/// Voisines orthogonales d'un indice.
pub(crate) fn around(i: usize, w: usize, h: usize) -> impl Iterator<Item = usize> {
    let (x, y) = (i % w, i / w);
    [(x > 0).then(|| i - 1), (x + 1 < w).then(|| i + 1), (y > 0).then(|| i - w), (y + 1 < h).then(|| i + w)].into_iter().flatten()
}

/// Surface de l'eau (cm, [`DRY`] à sec) sur ce relief.
#[must_use]
pub(crate) fn settle(heights: &Grid<i32>, natural: &[i32]) -> Vec<i32> {
    let (w, h) = (heights.width() as usize, heights.height() as usize);
    let ground = heights.as_slice();
    let mut surface: Vec<i32> = ground
        .iter()
        .zip(natural)
        .map(|(g, n)| {
            if *n != DRY && g < n {
                *n
            } else if *g <= WATER_LEVEL_CM {
                WATER_LEVEL_CM
            } else {
                DRY
            }
        })
        .collect();
    // Bords où l'eau passe : une tuile sèche plus basse que l'eau voisine.
    let mut seeds: Vec<(i32, usize)> = Vec::new();
    for i in 0..ground.len() {
        if natural[i] == DRY || surface[i] != natural[i] {
            continue;
        }
        seeds.extend(around(i, w, h).filter(|k| surface[*k] < surface[i] && natural[*k] == DRY && ground[*k] < surface[i]).map(|k| (surface[i], k)));
    }
    // Les niveaux les plus hauts d'abord, ordre total.
    seeds.sort_unstable_by_key(|(level, i)| (core::cmp::Reverse(*level), *i));
    for (level, start) in seeds {
        if surface[start] >= level {
            continue;
        }
        let mut seen = std::collections::HashSet::from([start]);
        let mut region = vec![start];
        let mut spills = false;
        let mut k = 0;
        while k < region.len() && !spills {
            let i = region[k];
            k += 1;
            let (x, y) = (i % w, i / w);
            spills |= x == 0 || y == 0 || x == w - 1 || y == h - 1 || region.len() > FILL_LIMIT;
            for n in around(i, w, h) {
                // Eau plus basse (rivière d'aval, mer) : ça s'y déverse. Un
                // creux isolé sous 0 m (nappe) se laisse recouvrir.
                if natural[n] != DRY && surface[n] == natural[n] {
                    spills |= surface[n] < level - 30;
                } else if ground[n] < level && seen.insert(n) {
                    region.push(n);
                }
            }
        }
        if !spills {
            for i in region {
                surface[i] = surface[i].max(level);
            }
            continue;
        }
        let mut queue = VecDeque::from([(start, SHEET_CM.min(level - ground[start]))]);
        while let Some((i, depth)) = queue.pop_front() {
            let top = ground[i] + depth;
            if depth <= 0 || surface[i] >= top {
                continue;
            }
            surface[i] = top;
            queue.extend(around(i, w, h).filter(|n| ground[*n] <= ground[i] && (natural[*n] == DRY || surface[*n] != natural[*n])).map(|n| (n, depth - SHEET_LOSS_CM)));
        }
    }
    surface
}

impl Terrain {
    /// Surface de l'eau (cm) sur une tuile en eau, `None` à sec.
    #[must_use]
    pub fn water_level_cm(&self, tile: crate::ids::TileId) -> Option<i32> {
        let ground = self.altitude_cm(tile)?;
        match self.water() {
            Some(water) => water.get(tile).copied().filter(|level| *level != DRY && *level > ground || ground <= WATER_LEVEL_CM && *level != DRY),
            None => (ground <= WATER_LEVEL_CM).then_some(WATER_LEVEL_CM),
        }
    }
}

impl World {
    /// Surface de l'eau (cm) sur une tuile, aussi hors de la carte (décor) ;
    /// `None` à sec.
    #[must_use]
    pub fn water_at_tile(&self, x: i64, y: i64) -> Option<i32> {
        let heights = self.terrain().heights();
        if let (Ok(tx), Ok(ty)) = (u32::try_from(x), u32::try_from(y)) {
            if let Some(tile) = heights.tile_at(tx, ty) {
                return self.terrain().water_level_cm(tile);
            }
        }
        let generator = self.worldgen()?;
        let size = i64::from(self.config().tile_size_m) * 100;
        let (cx, cy) = (x * size + size / 2, y * size + size / 2);
        generator.raised_level_cm(cx, cy).or_else(|| (generator.altitude_cm(cx, cy) <= WATER_LEVEL_CM).then_some(WATER_LEVEL_CM))
    }

    /// Surface naturelle des rivières en pente de la carte, si elle en a.
    pub(crate) fn natural_levels(&self) -> Option<Vec<i32>> {
        let generator = self.worldgen().filter(|g| g.relief().is_some_and(crate::Relief::is_sloped))?;
        let (w, h) = (i64::from(self.terrain().width()), i64::from(self.terrain().height()));
        let size = i64::from(self.config().tile_size_m) * 100;
        Some((0..w * h).map(|i| generator.raised_level_cm(i % w * size + size / 2, i / w * size + size / 2).unwrap_or(DRY)).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: u32 = 24;

    /// Plaine à 10 m, rivière à 9 m (lit à 7 m) sur la colonne 4.
    fn scene(edit: impl Fn(u32, u32) -> Option<i32>) -> (Grid<i32>, Vec<i32>) {
        let at = |i: u32| (i % W, i / W);
        let natural: Vec<i32> = (0..W * W).map(|i| if at(i).0 == 4 { 900 } else { DRY }).collect();
        let ground = (0..W * W).map(|i| edit(at(i).0, at(i).1).unwrap_or(if at(i).0 == 4 { 700 } else { 1_000 })).collect();
        (Grid::from_vec(W, W, ground).unwrap(), natural)
    }

    fn wet(surface: &[i32], x: u32, y: u32) -> Option<i32> {
        Some(surface[(y * W + x) as usize]).filter(|s| *s != DRY)
    }

    #[test]
    fn rivers_stay_in_their_bed() {
        let (ground, natural) = scene(|_, _| None);
        assert_eq!(settle(&ground, &natural), natural);
    }

    #[test]
    fn a_closed_basin_dug_next_to_a_river_fills_to_its_level() {
        let (ground, natural) = scene(|x, y| ((5..12).contains(&x) && (8..12).contains(&y)).then_some(600));
        let surface = settle(&ground, &natural);
        assert_eq!(wet(&surface, 11, 9), Some(900));
        assert_eq!(wet(&surface, 12, 9), None);
    }

    #[test]
    fn a_filled_river_tile_is_dry() {
        let (ground, natural) = scene(|x, y| (x == 4 && y == 6).then_some(950));
        assert_eq!(wet(&settle(&ground, &natural), 4, 6), None);
    }

    #[test]
    fn a_breach_towards_lower_land_is_only_a_trickle() {
        // Une tranchée jusqu'au bord de la carte, en pente.
        let (ground, natural) = scene(|x, y| (x > 4 && y == 9).then(|| 880 - x as i32 * 20));
        let surface = settle(&ground, &natural);
        let trench = wet(&surface, 8, 9).unwrap();
        assert!(trench < 900 - 50 && trench > 880 - 160, "{trench}");
        assert_eq!(wet(&surface, 8, 8), None);
    }
}

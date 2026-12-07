//! Peinture du sol : ce que le joueur pose sur la carte, tuile par tuile.
//!
//! Purement visuel et gratuit ; seule la ville se peint (parcelles possédées).
//! Le geste est une commande journalisée, annulable comme un terrassement.

use crate::grid::Grid;
use crate::ids::TileId;
use crate::road::Point;
use crate::terraform::{BRUSH_RADII_M, MAX_STROKE_POINTS, TerraformError};
use crate::world::World;

/// Revêtement peint.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Surface {
    Meadow,
    DryGrass,
    ForestFloor,
    Rock,
    Sand,
    Soil,
    Gravel,
}

impl Surface {
    pub const ALL: [Self; 7] = [Self::Meadow, Self::DryGrass, Self::ForestFloor, Self::Rock, Self::Sand, Self::Soil, Self::Gravel];

    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::Meadow => "surface-meadow",
            Self::DryGrass => "surface-dry-grass",
            Self::ForestFloor => "surface-forest-floor",
            Self::Rock => "surface-rock",
            Self::Sand => "surface-sand",
            Self::Soil => "surface-soil",
            Self::Gravel => "surface-gravel",
        }
    }
}

/// Un geste de peinture ; `surface: None` rend le sol naturel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaintStroke {
    pub surface: Option<Surface>,
    pub radius_m: u16,
    pub points: Vec<Point>,
}

/// Revêtement d'une tuile avant et après un geste.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaintChange {
    pub tile: TileId,
    pub before: Option<Surface>,
    pub after: Option<Surface>,
}

impl World {
    /// Ce qu'un geste peindrait, dans l'ordre des tuiles.
    ///
    /// # Errors
    /// Rien à changer, ou tout est hors de la ville.
    pub fn plan_paint(&self, stroke: &PaintStroke) -> Result<Vec<PaintChange>, TerraformError> {
        let grid = self.paint();
        let size = i64::from(self.config().tile_size_m);
        let radius = i64::from(stroke.radius_m.clamp(8, BRUSH_RADII_M[3]));
        let (w, h) = (i64::from(grid.width()), i64::from(grid.height()));
        // Deux fois les mètres : les centres de tuiles restent entiers.
        let points: Vec<[i64; 2]> =
            stroke.points.iter().take(MAX_STROKE_POINTS).map(|p| [i64::from(p.x.floor_to_int()) * 2, i64::from(p.y.floor_to_int()) * 2]).collect();
        let mut hit = std::collections::BTreeSet::new();
        let mut outside = false;
        for [px, py] in points {
            let range = |c: i64, n: i64| ((c - 2 * radius).div_euclid(2 * size).clamp(0, n), ((c + 2 * radius).div_euclid(2 * size) + 1).clamp(0, n));
            let ((x0, x1), (y0, y1)) = (range(px, w), range(py, h));
            for y in y0..y1 {
                for x in x0..x1 {
                    let (dx, dy) = ((2 * x + 1) * size - px, (2 * y + 1) * size - py);
                    if dx * dx + dy * dy <= 4 * radius * radius {
                        if self.owns_tile(x as u32, y as u32) {
                            hit.insert((y * w + x) as u32);
                        } else {
                            outside = true;
                        }
                    }
                }
            }
        }
        let nothing = if hit.is_empty() && outside { TerraformError::Locked } else { TerraformError::NoEffect };
        let changes: Vec<PaintChange> = hit
            .into_iter()
            .map(TileId::new)
            .filter_map(|tile| {
                let before = *grid.get(tile)?;
                (before != stroke.surface).then_some(PaintChange { tile, before, after: stroke.surface })
            })
            .collect();
        if changes.is_empty() { Err(nothing) } else { Ok(changes) }
    }
}

/// Carte vierge.
#[must_use]
pub(crate) fn blank(width: u32, height: u32) -> Grid<Option<Surface>> {
    Grid::new_filled(width, height, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::Command;
    use crate::fixed::Fixed;
    use crate::terrain::Terrain;
    use crate::territory::Territory;
    use crate::world::SimConfig;

    fn stroke(surface: Option<Surface>, x: i32, y: i32) -> PaintStroke {
        PaintStroke { surface, radius_m: 16, points: vec![Point::new(Fixed::from_int(x), Fixed::from_int(y))] }
    }

    #[test]
    fn paint_is_free_and_can_be_undone() {
        let mut w = World::new(SimConfig::default(), 1, Terrain::flat(64, 64));
        let funds = w.treasury().funds_cents;
        let tile = w.paint().tile_at(20, 20).unwrap();
        w.queue(Command::Paint { stroke: stroke(Some(Surface::Gravel), 164, 164) });
        w.tick();
        assert_eq!(w.paint().get(tile), Some(&Some(Surface::Gravel)));
        assert_eq!(w.paint().get(w.paint().tile_at(30, 20).unwrap()), Some(&None));
        assert_eq!((w.treasury().funds_cents, w.paint_revision()), (funds, 1));
        assert_eq!(w.plan_paint(&stroke(Some(Surface::Gravel), 164, 164)), Err(TerraformError::NoEffect));
        // Repeindre, puis annuler les deux gestes.
        w.queue(Command::Paint { stroke: stroke(Some(Surface::Sand), 164, 164) });
        w.queue(Command::Undo);
        w.tick();
        assert_eq!(w.paint().get(tile), Some(&Some(Surface::Gravel)));
        w.queue(Command::Undo);
        w.tick();
        assert!(w.paint().iter().all(|(_, s)| s.is_none()));
    }

    #[test]
    fn only_the_city_is_painted() {
        let mut w = World::new(SimConfig::default(), 1, Terrain::flat(512, 512));
        w.set_territory(Territory::starting(512, 512, 128));
        assert_eq!(w.plan_paint(&stroke(Some(Surface::Soil), 3_000, 1_000)), Err(TerraformError::Locked));
        // À cheval sur la limite (2 048 m) : seules nos tuiles.
        let changes = w.plan_paint(&stroke(Some(Surface::Soil), 2_048, 1_000)).unwrap();
        assert!(!changes.is_empty() && changes.iter().all(|c| c.tile.raw() % 512 < 256));
        // Hors carte : rien, sans erreur de calcul.
        assert_eq!(w.plan_paint(&stroke(Some(Surface::Soil), -9_000, 90_000)), Err(TerraformError::NoEffect));
    }
}

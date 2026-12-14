//! Zonage : une zone par tuile, et des cellules de 2 m là où une forme libre
//! coupe la tuile.
//!
//! La grille de tuiles reste la référence des autres systèmes (croissance,
//! valeur foncière, vues). Une tuile que traverse le bord d'une zone est
//! **mixte** : elle garde ses [`ZONE_CELLS`] cellules, et sa valeur dans la
//! grille en est déduite (zone dominante, voir [`dominant`]). Les tuiles
//! uniformes, presque toutes, ne coûtent rien de plus. Voir
//! `docs/ZONAGE_LIBRE.md`.

use std::collections::BTreeMap;

use crate::grid::Grid;
use crate::ids::TileId;

/// Cellules par côté de tuile (2 m pour une tuile de 8 m).
pub const ZONE_CELLS_PER_SIDE: u32 = 4;
/// Cellules par tuile.
pub const ZONE_CELLS: usize = (ZONE_CELLS_PER_SIDE * ZONE_CELLS_PER_SIDE) as usize;

/// Les cellules d'une tuile, ligne par ligne (x croissant, puis y).
pub type ZoneCells = [ZoneType; ZONE_CELLS];

/// Zone d'une tuile d'après ses cellules : la zone constructible la plus
/// présente (à égalité, la première), si elle couvre au moins un quart de la
/// tuile.
#[must_use]
pub fn dominant(cells: &ZoneCells) -> ZoneType {
    let mut best = (ZONE_CELLS / 4 - 1, ZoneType::Unzoned);
    for zone in ZoneType::DEVELOPABLE {
        let count = cells.iter().filter(|z| **z == zone).count();
        if count > best.0 {
            best = (count, zone);
        }
    }
    best.1
}

/// Type de zone. `Unzoned` est la valeur par défaut (dézonifier = réaffecter).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum ZoneType {
    #[default]
    Unzoned = 0,
    Residential = 1,
    Commercial = 2,
    Industrial = 3,
}

impl ZoneType {
    /// Toutes les zones, non zoné compris.
    pub const ALL: [Self; 4] = [Self::Unzoned, Self::Residential, Self::Commercial, Self::Industrial];

    /// Zones constructibles, dans l'ordre d'évaluation du système de croissance.
    pub const DEVELOPABLE: [Self; 3] = [Self::Residential, Self::Commercial, Self::Industrial];

    /// Index dense `0..3` pour les tableaux de curseur/quota, `None` si non zoné.
    #[must_use]
    pub const fn developable_index(self) -> Option<usize> {
        match self {
            Self::Residential => Some(0),
            Self::Commercial => Some(1),
            Self::Industrial => Some(2),
            Self::Unzoned => None,
        }
    }

    /// Clé du nom affiché dans les fichiers de langue.
    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::Unzoned => "zone-unzoned",
            Self::Residential => "zone-residential",
            Self::Commercial => "zone-commercial",
            Self::Industrial => "zone-industrial",
        }
    }
}

/// Couche de zonage (même indexation que le terrain).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Zoning {
    grid: Grid<ZoneType>,
    /// Cellules des tuiles mixtes, par tuile.
    mixed: BTreeMap<u32, ZoneCells>,
    revision: u32,
}

impl Zoning {
    #[must_use]
    pub fn new(width: u32, height: u32) -> Self {
        Self { grid: Grid::new_filled(width, height, ZoneType::Unzoned), mixed: BTreeMap::new(), revision: 0 }
    }

    #[must_use]
    pub fn grid(&self) -> &Grid<ZoneType> {
        &self.grid
    }

    #[must_use]
    pub const fn width(&self) -> u32 {
        self.grid.width()
    }

    #[must_use]
    pub const fn height(&self) -> u32 {
        self.grid.height()
    }

    #[must_use]
    pub fn get(&self, tile: TileId) -> Option<ZoneType> {
        self.grid.get(tile).copied()
    }

    /// Change à chaque modification : les vues savent quand se refaire.
    #[must_use]
    pub const fn revision(&self) -> u32 {
        self.revision
    }

    /// La tuile porte-t-elle plusieurs zones ?
    #[must_use]
    pub fn is_mixed(&self, tile: TileId) -> bool {
        self.mixed.contains_key(&tile.raw())
    }

    /// Cellules d'une tuile (toutes égales si elle est uniforme).
    #[must_use]
    pub fn cells(&self, tile: TileId) -> Option<ZoneCells> {
        let zone = self.get(tile)?;
        Some(self.mixed.get(&tile.raw()).copied().unwrap_or([zone; ZONE_CELLS]))
    }

    /// Affecte les cellules d'une tuile ; sa zone en découle.
    pub fn set_cells(&mut self, tile: TileId, cells: ZoneCells) {
        let uniform = cells.iter().all(|z| *z == cells[0]);
        if self.set(tile, if uniform { cells[0] } else { dominant(&cells) }).is_some() && !uniform {
            self.mixed.insert(tile.raw(), cells);
        }
    }

    /// Affecte une zone à toute la tuile. Renvoie l'ancienne valeur si la
    /// tuile existe.
    pub fn set(&mut self, tile: TileId, zone: ZoneType) -> Option<ZoneType> {
        let slot = self.grid.get_mut(tile)?;
        let old = *slot;
        *slot = zone;
        let was_mixed = self.mixed.remove(&tile.raw()).is_some();
        if was_mixed || old != zone {
            self.revision = self.revision.wrapping_add(1);
        }
        Some(old)
    }

    #[must_use]
    pub fn count(&self, zone: ZoneType) -> u32 {
        self.grid.iter().filter(|(_, z)| **z == zone).count() as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_unzoned() {
        let z = Zoning::new(3, 3);
        assert_eq!(z.get(TileId::new(0)), Some(ZoneType::Unzoned));
        assert_eq!(z.count(ZoneType::Unzoned), 9);
    }

    #[test]
    fn set_returns_previous_value() {
        let mut z = Zoning::new(3, 3);
        assert_eq!(z.set(TileId::new(4), ZoneType::Residential), Some(ZoneType::Unzoned));
        assert_eq!(z.set(TileId::new(4), ZoneType::Commercial), Some(ZoneType::Residential));
        assert_eq!(z.count(ZoneType::Commercial), 1);
    }

    #[test]
    fn mixed_tiles_keep_their_cells_until_zoned_whole() {
        let mut z = Zoning::new(3, 3);
        let tile = TileId::new(4);
        let mut cells = [ZoneType::Unzoned; ZONE_CELLS];
        cells[..3].fill(ZoneType::Residential);
        z.set_cells(tile, cells);
        assert_eq!((z.get(tile), z.is_mixed(tile)), (Some(ZoneType::Unzoned), true), "moins d'un quart : non zonée");
        cells[3..8].fill(ZoneType::Commercial);
        z.set_cells(tile, cells);
        assert_eq!((z.get(tile), z.cells(tile)), (Some(ZoneType::Commercial), Some(cells)));
        z.set(tile, ZoneType::Commercial);
        assert_eq!((z.is_mixed(tile), z.cells(tile)), (false, Some([ZoneType::Commercial; ZONE_CELLS])));
        z.set_cells(tile, [ZoneType::Unzoned; ZONE_CELLS]);
        assert_eq!(z, Zoning { revision: z.revision(), ..Zoning::new(3, 3) }, "une tuile uniforme ne laisse pas de trace");
    }

    #[test]
    fn developable_index_is_dense() {
        assert_eq!(ZoneType::Residential.developable_index(), Some(0));
        assert_eq!(ZoneType::Commercial.developable_index(), Some(1));
        assert_eq!(ZoneType::Industrial.developable_index(), Some(2));
        assert_eq!(ZoneType::Unzoned.developable_index(), None);
    }
}

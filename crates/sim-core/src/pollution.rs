//! Pollution de l'air, du sol et bruit (étape 8, lot 3 ; étude :
//! `docs/CS2_SERVICES.md`).
//!
//! - **Air** : les usines et certains services émettent ; le panache part
//!   sous le vent du jour et s'étale (décroissance quadratique) ; les
//!   panaches se cumulent avec saturation douce (`s / (1 + s)`) ; la pluie en
//!   lave la moitié ; les parcs en filtrent un quart. Recalculé à chaque
//!   bilan, sans mémoire.
//! - **Sol** : s'accumule chaque mois sous les usines, la décharge et les
//!   centrales à charbon (moitié moins dans les cases voisines), et se
//!   résorbe lentement ailleurs.
//! - **Bruit** : la charge des routes proches et les usines voisines ; moitié
//!   moins en forêt (peinture « sol de forêt ») ou près d'un parc. Les
//!   pistes d'aéroport (`crate::air`) s'y ajoutent, sans atténuation.
//!
//! L'air et le sol sont tenus par cases de [`CELL_TILES`] × [`CELL_TILES`]
//! tuiles, en millièmes (0 à 1 000). Tout est en entiers, et le vent est
//! déduit du jour : aucun tirage dans le générateur du monde.

use crate::building::{BuildingKind, Buildings};
use crate::fixed::Fixed;
use crate::grid::Grid;
use crate::ids::TileId;
use crate::paint::Surface;
use crate::power::{MIN_GAP_TICKS, UPDATE_TICKS};
use crate::service::{Service, ServiceGroup, ServiceKind};
use crate::time::Tick;

/// Côté d'une case de pollution, en tuiles (64 m).
pub const CELL_TILES: u32 = 8;
/// Pleine échelle (millièmes).
pub const FULL: u32 = 1_000;
/// Sol plus pollué que ce seuil : une pompe à nappe y tire une eau polluée.
pub const GROUND_FOULS_WATER: u32 = 300;
/// Résorption du sol par mois, sans source (millièmes).
pub const GROUND_RECOVERY_PER_MONTH: u32 = 10;

impl ServiceKind {
    /// Émission dans l'air (millièmes à la source) et portée (cases).
    #[must_use]
    pub const fn air_emission(self) -> (u32, i32) {
        match self {
            Self::SmallCoalPlant => (900, 6),
            Self::CoalPlant => (1_000, 8),
            Self::GasPlant => (400, 4),
            Self::GeothermalPlant => (100, 3),
            Self::IncinerationPlant => (700, 6),
            Self::Landfill => (300, 4),
            Self::RecyclingCenter => (100, 2),
            _ => (0, 0),
        }
    }

    /// Pollution du sol ajoutée chaque mois sous l'emprise (millièmes).
    #[must_use]
    pub const fn ground_emission(self) -> u32 {
        match self {
            Self::Landfill => 150,
            Self::SmallCoalPlant | Self::CoalPlant => 40,
            Self::IncinerationPlant => 30,
            _ => 0,
        }
    }
}

/// Émission d'une usine selon ses emplois : (air, portée, sol par mois).
#[must_use]
pub const fn factory_emission(jobs: u32) -> (u32, i32, u32) {
    let air = if jobs * 4 > 300 { 300 } else { jobs * 4 };
    let ground = if jobs / 2 > 30 { 30 } else { jobs / 2 };
    (air, 2, ground)
}

/// Direction du vent du jour (8 directions), déduite du jour seul.
#[must_use]
pub fn wind_of_day(day: u64) -> (i32, i32) {
    const DIRS: [(i32, i32); 8] = [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)];
    let mut x = day.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x0A1B_2C3D;
    x ^= x >> 29;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 32;
    DIRS[(x % 8) as usize]
}

/// Ce que le bilan a besoin de savoir de la ville.
#[derive(Debug)]
pub struct PollutionInputs<'a> {
    pub buildings: &'a Buildings,
    pub services: &'a [Service],
    /// Largeur et hauteur de la carte, en tuiles.
    pub tiles: (u32, u32),
    pub tile_size_m: i32,
    pub now: Tick,
    pub day: u64,
    /// Mois en cours (le sol avance une fois par mois).
    pub month: u64,
    pub raining: bool,
    /// Charge des routes par tuile (bruit).
    pub traffic: &'a Grid<Fixed>,
    pub paint: &'a Grid<Option<Surface>>,
    /// Marques du profil en travers par tuile (règles 33).
    pub marks: &'a Grid<u8>,
}

/// État de la pollution de la ville.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pollution {
    cells: (u32, u32),
    air: Vec<u16>,
    ground: Vec<u16>,
    /// Cases avec un parc (ou voisines) : air filtré, bruit atténué.
    quiet: Vec<bool>,
    /// Bruit des pistes d'aéroport (millièmes, règles 21 et plus : sans
    /// aéroport, tout à zéro).
    aircraft: Vec<u16>,
    /// Exposition moyenne des habitants, `[0, 1]`.
    pub exposure: Fixed,
    /// Habitants exposés à plus de la moitié de la pleine échelle.
    pub exposed_residents: u32,
    last_update: Option<Tick>,
    last_month: Option<u64>,
    dirty: bool,
}

impl Pollution {
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    #[must_use]
    pub fn due(&self, now: Tick) -> bool {
        match self.last_update {
            None => true,
            Some(last) => {
                let gap = now.raw().saturating_sub(last.raw());
                gap >= UPDATE_TICKS || (self.dirty && gap >= MIN_GAP_TICKS)
            }
        }
    }

    fn cell(&self, x: u32, y: u32) -> Option<usize> {
        let (cx, cy) = (x / CELL_TILES, y / CELL_TILES);
        (cx < self.cells.0 && cy < self.cells.1).then_some((cy * self.cells.0 + cx) as usize)
    }

    fn per_mille(v: u32) -> Fixed {
        Fixed::from_ratio(v.min(FULL) as i32, FULL as i32)
    }

    /// Air sur une tuile, `[0, 1]`.
    #[must_use]
    pub fn air_at(&self, x: u32, y: u32) -> Fixed {
        self.cell(x, y).map_or(Fixed::ZERO, |c| Self::per_mille(u32::from(self.air[c])))
    }

    /// Sol sur une tuile, `[0, 1]`.
    #[must_use]
    pub fn ground_at(&self, x: u32, y: u32) -> Fixed {
        self.cell(x, y).map_or(Fixed::ZERO, |c| Self::per_mille(u32::from(self.ground[c])))
    }

    /// Sol d'une tuile en millièmes.
    #[must_use]
    pub fn ground_permille(&self, x: u32, y: u32) -> u32 {
        self.cell(x, y).map_or(0, |c| u32::from(self.ground[c]))
    }

    /// Bruit sur une tuile, `[0, 1]` : la route la plus chargée à deux
    /// tuiles au plus (atténuée avec la distance), plus 0,3 par usine
    /// voisine ; moitié moins en forêt ou près d'un parc.
    #[must_use]
    pub fn noise_at(&self, x: u32, y: u32, traffic: &Grid<Fixed>, buildings: &Buildings, paint: &Grid<Option<Surface>>, marks: Option<&Grid<u8>>) -> Fixed {
        use crate::road::marks::{NOISE_WALL, TREES};
        let mark = |tile| marks.and_then(|m| m.get(tile)).copied().unwrap_or(0);
        let mut road = Fixed::ZERO;
        let mut industry = Fixed::ZERO;
        for dy in -2i32..=2 {
            for dx in -2i32..=2 {
                let (Ok(nx), Ok(ny)) = (u32::try_from(x as i32 + dx), u32::try_from(y as i32 + dy)) else { continue };
                let Some(tile) = traffic.tile_at(nx, ny) else { continue };
                let d = dx.abs().max(dy.abs());
                let mut load = traffic.get(tile).copied().unwrap_or(Fixed::ZERO).clamp01();
                // Murs antibruit (règles 33) : un quart du bruit passe.
                if d > 0 && mark(tile) & NOISE_WALL != 0 {
                    load = load.mul(Fixed::from_permille(250));
                }
                road = road.max(load.mul(Fixed::from_ratio(3 - d, 3)));
                let factory = d <= 1 && buildings.at(tile).and_then(|id| buildings.get(id)).is_some_and(|b| b.complete && b.kind == BuildingKind::Factory);
                if factory {
                    industry += Fixed::from_permille(300);
                }
            }
        }
        let noise = (road + industry).clamp01();
        let tile = traffic.tile_at(x, y);
        let forest = tile.and_then(|t| paint.get(t)).is_some_and(|s| *s == Some(Surface::ForestFloor));
        let cell = self.cell(x, y);
        let quiet = cell.is_some_and(|c| self.quiet[c]);
        let aircraft = cell.and_then(|c| self.aircraft.get(c)).map_or(Fixed::ZERO, |a| Self::per_mille(u32::from(*a)));
        // Arbres d'alignement (règles 33) : un quart de bruit en moins.
        let noise = if tile.is_some_and(|t| mark(t) & TREES != 0) { noise.mul(Fixed::from_permille(750)) } else { noise };
        (if forest || quiet { noise.mul(Fixed::HALF) } else { noise } + aircraft).clamp01()
    }

    /// Refait le bilan : l'air à chaque fois, le sol au changement de mois.
    pub fn update(&mut self, input: &PollutionInputs<'_>) {
        let cells = (input.tiles.0.div_ceil(CELL_TILES), input.tiles.1.div_ceil(CELL_TILES));
        if cells != self.cells {
            self.cells = cells;
            let n = (cells.0 * cells.1) as usize;
            self.air = vec![0; n];
            self.ground = vec![0; n];
            self.quiet = vec![false; n];
            self.aircraft = vec![0; n];
        }
        let width = input.tiles.0;
        let tile_xy = |tile: TileId| (tile.raw() % width, tile.raw() / width);
        let service_xy = |s: &Service| {
            let size = input.tile_size_m;
            let x = s.plot.center.x.floor_to_int().div_euclid(size).max(0) as u32;
            let y = s.plot.center.y.floor_to_int().div_euclid(size).max(0) as u32;
            (x, y)
        };

        // Sources : (case x, case y, air, portée, sol par mois).
        let mut sources: Vec<(i32, i32, u32, i32, u32)> = Vec::new();
        for (_, b) in input.buildings.iter() {
            if b.complete && b.kind == BuildingKind::Factory {
                let (x, y) = tile_xy(b.tile);
                let (air, reach, ground) = factory_emission(b.capacity);
                sources.push(((x / CELL_TILES) as i32, (y / CELL_TILES) as i32, air, reach, ground));
            }
        }
        self.quiet.fill(false);
        for s in input.services {
            let (x, y) = service_xy(s);
            let (cx, cy) = ((x / CELL_TILES) as i32, (y / CELL_TILES) as i32);
            let (air, reach) = s.kind.air_emission();
            let ground = s.kind.ground_emission();
            if air > 0 || ground > 0 {
                sources.push((cx, cy, air, reach, ground));
            }
            if s.kind.group() == ServiceGroup::Parks {
                for (dx, dy) in (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (dx, dy))) {
                    if let Some(c) = self.cell_index(cx + dx, cy + dy) {
                        self.quiet[c] = true;
                    }
                }
            }
        }

        // --- bruit des pistes : au centre de chaque case.
        self.aircraft.fill(0);
        let cell_m = (CELL_TILES as i32) * input.tile_size_m;
        for s in input.services {
            let Some(class) = crate::air::AirportClass::of(s.kind) else { continue };
            let spec = class.spec();
            let reach = (spec.half_length_m + spec.noise_along_m + s.plot.half_depth.ceil_to_int()) / cell_m + 1;
            let (x, y) = service_xy(s);
            let (cx, cy) = ((x / CELL_TILES) as i32, (y / CELL_TILES) as i32);
            for dy in -reach..=reach {
                for dx in -reach..=reach {
                    let Some(c) = self.cell_index(cx + dx, cy + dy) else { continue };
                    let center = |k: i32| Fixed::from_int(k * cell_m + cell_m / 2);
                    let n = crate::air::noise_permille(class, &s.plot, crate::road::Point::new(center(cx + dx), center(cy + dy)));
                    self.aircraft[c] = (u32::from(self.aircraft[c]) + n).min(FULL) as u16;
                }
            }
        }

        // --- air : panaches sous le vent.
        let (wx, wy) = wind_of_day(input.day);
        let mut air = vec![0u32; self.air.len()];
        for &(cx, cy, emission, reach, _) in &sources {
            if emission == 0 {
                continue;
            }
            let (px, py) = (cx + wx * reach / 2, cy + wy * reach / 2);
            for dy in -reach..=reach {
                for dx in -reach..=reach {
                    let Some(c) = self.cell_index(px + dx, py + dy) else { continue };
                    // Décroissance quadratique : des bords de panache fins.
                    let (d, r) = (dx.abs().max(dy.abs()) as u32, (reach + 1) as u32);
                    air[c] += emission * (r - d) * (r - d) / (r * r);
                }
            }
        }
        for (c, a) in air.iter_mut().enumerate() {
            // Saturation douce : les panaches s'ajoutent sans jamais tout
            // noircir (deux sources pleines : deux tiers).
            *a = *a * FULL / (*a + FULL);
            if input.raining {
                *a /= 2;
            }
            if self.quiet[c] {
                *a = *a * 3 / 4;
            }
            self.air[c] = (*a).min(FULL) as u16;
        }

        // --- sol : une fois par mois.
        if self.last_month != Some(input.month) {
            if self.last_month.is_some() {
                let mut added = vec![0u32; self.ground.len()];
                // La case de la source, et la moitié autour.
                for &(cx, cy, _, _, ground) in &sources {
                    for (dx, dy) in (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (dx, dy))) {
                        if let Some(c) = self.cell_index(cx + dx, cy + dy) {
                            added[c] += if dx == 0 && dy == 0 { ground } else { ground / 2 };
                        }
                    }
                }
                for (g, add) in self.ground.iter_mut().zip(added) {
                    let v = if add > 0 { u32::from(*g) + add } else { u32::from(*g).saturating_sub(GROUND_RECOVERY_PER_MONTH) };
                    *g = v.min(FULL) as u16;
                }
            }
            self.last_month = Some(input.month);
        }

        // --- exposition des habitants : air, plus la moitié du sol et du bruit.
        let (mut weighted, mut residents, mut exposed) = (0u64, 0u64, 0u32);
        for (_, b) in input.buildings.iter() {
            if !(b.complete && b.is_household()) || b.occupants == 0 {
                continue;
            }
            let (x, y) = tile_xy(b.tile);
            let noise = self.noise_at(x, y, input.traffic, input.buildings, input.paint, Some(input.marks));
            let e = (self.air_at(x, y) + (self.ground_at(x, y) + noise).mul(Fixed::HALF)).clamp01();
            weighted += e.raw() as u64 * u64::from(b.occupants);
            residents += u64::from(b.occupants);
            if e > Fixed::HALF {
                exposed += b.occupants;
            }
        }
        self.exposure = weighted.checked_div(residents).map_or(Fixed::ZERO, |mean| Fixed::from_raw(mean as i64).clamp01());
        self.exposed_residents = exposed;
        self.last_update = Some(input.now);
        self.dirty = false;
    }

    fn cell_index(&self, cx: i32, cy: i32) -> Option<usize> {
        (cx >= 0 && cy >= 0 && (cx as u32) < self.cells.0 && (cy as u32) < self.cells.1).then(|| (cy as u32 * self.cells.0 + cx as u32) as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wind_turns_and_stays_the_same_for_a_day() {
        let dirs: std::collections::BTreeSet<_> = (0..64).map(wind_of_day).collect();
        assert!(dirs.len() >= 6, "{dirs:?}");
        assert_eq!(wind_of_day(17), wind_of_day(17));
    }

    #[test]
    fn noise_fades_from_busy_roads_and_forests_muffle_it() {
        let mut traffic = Grid::new_filled(16, 16, Fixed::ZERO);
        for y in 0..16 {
            *traffic.get_mut(traffic.tile_at(4, y).unwrap()).unwrap() = Fixed::ONE;
        }
        let buildings = Buildings::new(16 * 16);
        let mut paint = Grid::new_filled(16, 16, None);
        let mut p = Pollution::default();
        p.update(&PollutionInputs {
            buildings: &buildings,
            services: &[],
            tiles: (16, 16),
            tile_size_m: 8,
            now: Tick::ZERO,
            day: 0,
            month: 0,
            raining: false,
            traffic: &traffic,
            paint: &paint,
            marks: &Grid::new_filled(16, 16, 0),
        });
        let at = |p: &Pollution, x, paint: &Grid<Option<Surface>>| p.noise_at(x, 8, &traffic, &buildings, paint, None);
        assert_eq!(at(&p, 4, &paint), Fixed::ONE);
        assert!(at(&p, 5, &paint) < Fixed::ONE && at(&p, 5, &paint) > at(&p, 6, &paint));
        assert_eq!(at(&p, 9, &paint), Fixed::ZERO);
        *paint.get_mut(paint.tile_at(5, 8).unwrap()).unwrap() = Some(Surface::ForestFloor);
        assert_eq!(at(&p, 5, &paint), Fixed::from_ratio(2, 3).mul(Fixed::HALF));
    }

    #[test]
    fn clean_power_and_most_services_emit_nothing() {
        for kind in [ServiceKind::NuclearPlant, ServiceKind::SolarStation, ServiceKind::WindTurbine, ServiceKind::WaterTower] {
            assert_eq!((kind.air_emission().0, kind.ground_emission()), (0, 0), "{kind:?}");
        }
        assert!(ServiceKind::CoalPlant.air_emission().0 > ServiceKind::GasPlant.air_emission().0);
        assert_eq!(factory_emission(1_000), (300, 2, 30));
    }
}

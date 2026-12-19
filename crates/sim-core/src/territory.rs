//! Territoire : les parcelles de la carte que la ville possède.
//!
//! Une grande carte est découpée en carrés de [`PARCEL_TILES`] tuiles. La ville
//! commence avec un bloc de parcelles autour de son autoroute et achète les
//! voisines. Hors de son territoire, on ne construit rien et on ne terrasse pas.
//! Les petites cartes (et les anciennes sauvegardes) n'ont **pas** de
//! territoire : tout y appartient à la ville.

use crate::road::Point;
use crate::world::World;

/// Côté d'une parcelle (tuiles) : 512 m.
pub const PARCEL_TILES: u32 = 64;
/// Parcelles de départ, en largeur et en hauteur : 2 × 2 km.
pub const START_PARCELS: u32 = 4;
/// Prix d'une première parcelle entièrement plate (centimes).
const BASE_PRICE_CENTS: i64 = 400_000;
/// Part du prix (%) d'une parcelle où rien n'est constructible.
const BARREN_PERCENT: i64 = 25;
/// Hausse du prix (%) à chaque parcelle déjà achetée.
const RISE_PERCENT: i64 = 8;

/// Pourquoi une parcelle ne peut pas être achetée.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LandError {
    AlreadyOwned,
    /// Elle ne touche pas le territoire.
    NotAdjacent,
    InsufficientFunds,
    /// Hors de la carte, ou carte sans territoire.
    Unavailable,
    /// Tous les permis du palier sont utilisés (règles 13 et plus).
    NoPermit,
}

impl LandError {
    pub const ALL: [Self; 5] = [Self::AlreadyOwned, Self::NotAdjacent, Self::InsufficientFunds, Self::Unavailable, Self::NoPermit];

    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::AlreadyOwned => "error-land-owned",
            Self::NotAdjacent => "error-land-not-adjacent",
            Self::InsufficientFunds => "error-insufficient-funds",
            Self::Unavailable => "error-out-of-bounds",
            Self::NoPermit => "error-land-no-permit",
        }
    }
}

/// Parcelles possédées.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Territory {
    columns: u32,
    rows: u32,
    owned: Vec<bool>,
    bought: u32,
}

impl Territory {
    /// Bloc de départ contre le bord ouest, centré au mieux sur la rangée de
    /// tuiles `row` (celle de l'autoroute).
    #[must_use]
    pub fn starting(width: u32, height: u32, row: u32) -> Self {
        let (columns, rows) = (width.div_ceil(PARCEL_TILES), height.div_ceil(PARCEL_TILES));
        let first = ((row + PARCEL_TILES / 2) / PARCEL_TILES).saturating_sub(START_PARCELS / 2).min(rows.saturating_sub(START_PARCELS));
        let owned = (0..columns * rows).map(|i| i % columns < START_PARCELS && (first..first + START_PARCELS).contains(&(i / columns))).collect();
        Self { columns, rows, owned, bought: 0 }
    }

    #[must_use]
    pub const fn columns(&self) -> u32 {
        self.columns
    }

    #[must_use]
    pub const fn rows(&self) -> u32 {
        self.rows
    }

    #[must_use]
    pub fn owns(&self, column: u32, row: u32) -> bool {
        column < self.columns && row < self.rows && self.owned[(row * self.columns + column) as usize]
    }

    /// Parcelles possédées.
    #[must_use]
    pub fn count(&self) -> usize {
        self.owned.iter().filter(|o| **o).count()
    }

    #[must_use]
    pub fn touches(&self, column: u32, row: u32) -> bool {
        [(1, 0), (-1, 0), (0, 1), (0, -1)]
            .iter()
            .any(|&(dx, dy)| matches!((column.checked_add_signed(dx), row.checked_add_signed(dy)), (Some(c), Some(r)) if self.owns(c, r)))
    }

    /// Parcelles achetées depuis le départ.
    #[must_use]
    pub const fn bought(&self) -> u32 {
        self.bought
    }

    pub(crate) fn add(&mut self, column: u32, row: u32) {
        self.owned[(row * self.columns + column) as usize] = true;
        self.bought += 1;
    }
}

impl World {
    /// La tuile appartient-elle à la ville ? Toujours vrai sans territoire.
    #[must_use]
    pub fn owns_tile(&self, x: u32, y: u32) -> bool {
        self.territory().is_none_or(|t| t.owns(x / PARCEL_TILES, y / PARCEL_TILES))
    }

    /// Le point (m) appartient-il à la ville ? Le bord de la carte compte avec
    /// la parcelle qu'il longe ; au-delà, rien n'est à elle.
    #[must_use]
    pub fn owns_point(&self, p: Point) -> bool {
        let Some(territory) = self.territory() else { return true };
        let tile = self.config().tile_size_m;
        let side = PARCEL_TILES as i32 * tile;
        let parcel = |v: crate::fixed::Fixed, tiles: u32, n: u32| {
            if v > crate::fixed::Fixed::from_int(tiles as i32 * tile) {
                return None;
            }
            u32::try_from(v.floor_to_int().div_euclid(side)).ok().map(|c| c.min(n - 1))
        };
        let (x, y) = (parcel(p.x, self.terrain().width(), territory.columns()), parcel(p.y, self.terrain().height(), territory.rows()));
        matches!((x, y), (Some(c), Some(r)) if territory.owns(c, r))
    }

    /// Prix d'une parcelle (centimes) : la terre plate coûte plus cher, et
    /// chaque achat fait monter le prix des suivants.
    #[must_use]
    pub fn parcel_price_cents(&self, column: u32, row: u32) -> i64 {
        let (x0, y0) = (column * PARCEL_TILES, row * PARCEL_TILES);
        let grid = self.terrain().heights();
        let (mut good, mut total) = (0i64, 0i64);
        for y in (y0..y0 + PARCEL_TILES).step_by(2) {
            for x in (x0..x0 + PARCEL_TILES).step_by(2) {
                if let Some(tile) = grid.tile_at(x, y) {
                    total += 1;
                    good += i64::from(self.terrain().is_buildable(tile, self.config().tile_size_m * 10));
                }
            }
        }
        let share = BARREN_PERCENT + (100 - BARREN_PERCENT) * good / total.max(1);
        let rise = 100 + RISE_PERCENT * self.territory().map_or(0, |t| i64::from(t.bought));
        // Arrondi à la centaine de dollars.
        BASE_PRICE_CENTS * share / 100 * rise / 100 / 10_000 * 10_000
    }

    /// La ville peut-elle acheter cette parcelle ? Renvoie son prix.
    ///
    /// # Errors
    /// Voir [`LandError`].
    pub fn check_parcel(&self, column: u32, row: u32) -> Result<i64, LandError> {
        let Some(territory) = self.territory().filter(|t| column < t.columns && row < t.rows) else { return Err(LandError::Unavailable) };
        if territory.owns(column, row) {
            return Err(LandError::AlreadyOwned);
        }
        if !territory.touches(column, row) {
            return Err(LandError::NotAdjacent);
        }
        if self.progression().is_some_and(|p| territory.bought() >= p.permits()) {
            return Err(LandError::NoPermit);
        }
        let price = self.parcel_price_cents(column, row);
        if price > self.treasury().funds_cents { Err(LandError::InsufficientFunds) } else { Ok(price) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{Command, CommandError, Rect};
    use crate::fixed::Fixed;
    use crate::road::RoadSpec;
    use crate::terraform::{BrushKind, TerraformError, TerrainStroke};
    use crate::terrain::Terrain;
    use crate::world::{SimConfig, SimEvent};
    use crate::zoning::ZoneType;

    /// 512 × 512 tuiles plates (8 × 8 parcelles), départ en haut à gauche.
    fn world() -> World {
        let mut world = World::new(SimConfig { road_construction: false, road_prices: false, ..SimConfig::default() }, 1, Terrain::flat(512, 512));
        world.set_territory(Territory::starting(512, 512, 128));
        world
    }

    fn at(x: i32, y: i32) -> Point {
        Point::new(Fixed::from_int(x), Fixed::from_int(y))
    }

    fn errors(world: &mut World, command: Command) -> Vec<CommandError> {
        world.queue(command);
        world.tick().rejects().cloned().collect()
    }

    #[test]
    fn start_block_is_around_the_highway() {
        let t = Territory::starting(1_024, 1_024, 512);
        assert_eq!(t.count(), 16);
        assert!(t.owns(0, 6) && t.owns(3, 9) && !t.owns(4, 8) && !t.owns(0, 5) && !t.owns(0, 10));
        // Contre un bord, le bloc reste entier.
        assert_eq!(Territory::starting(1_024, 1_024, 5).count(), 16);
        assert_eq!(Territory::starting(1_024, 1_024, 1_020).count(), 16);
    }

    #[test]
    fn land_is_bought_next_to_the_city() {
        let mut w = world();
        let funds = w.treasury().funds_cents;
        let price = w.check_parcel(4, 1).unwrap();
        assert_eq!(price, BASE_PRICE_CENTS);
        w.queue(Command::BuyLand { column: 4, row: 1 });
        let report = w.tick();
        assert!(report.events.iter().any(|e| matches!(e, SimEvent::LandBought { cost_cents } if *cost_cents == price)));
        assert_eq!(w.treasury().funds_cents, funds - price);
        assert!(w.owns_tile(4 * PARCEL_TILES, PARCEL_TILES));
        assert_eq!(w.check_parcel(4, 1), Err(LandError::AlreadyOwned));
        assert_eq!(w.check_parcel(7, 7), Err(LandError::NotAdjacent));
        assert_eq!(w.check_parcel(8, 0), Err(LandError::Unavailable));
        assert!(w.check_parcel(5, 1).unwrap() > price, "le prix monte");
        assert_eq!(errors(&mut w, Command::BuyLand { column: 7, row: 7 }), [CommandError::Land(LandError::NotAdjacent)]);
        // Jusqu'à épuisement des fonds.
        for column in 5..8 {
            w.queue(Command::BuyLand { column, row: 1 });
        }
        for row in 0..8 {
            w.queue(Command::BuyLand { column: 4, row });
        }
        for _ in 0..3 {
            w.tick();
        }
        assert!(w.treasury().funds_cents >= 0);
        assert!((4..8).any(|c| (0..8).any(|r| w.check_parcel(c, r) == Err(LandError::InsufficientFunds))));
    }

    #[test]
    fn nothing_is_built_outside() {
        let mut w = world();
        let road = |from, to| Command::BuildRoad { from, to, spec: RoadSpec::TWO_WAY };
        assert!(errors(&mut w, road(at(1_000, 1_000), at(1_200, 1_000))).is_empty());
        let roads = w.roads().live_segments();
        assert_eq!(errors(&mut w, road(at(1_900, 1_000), at(2_200, 1_000))), [CommandError::NotOwned]);
        assert_eq!(errors(&mut w, road(at(2_500, 1_000), at(2_700, 1_000))), [CommandError::NotOwned]);
        // Extrémités dedans, ventre dehors.
        let bulge = Command::BuildCurve { from: at(1_900, 400), to: at(1_900, 900), from_handle: at(600, 0), to_handle: at(-600, 0), spec: RoadSpec::TWO_WAY };
        assert_eq!(errors(&mut w, bulge), [CommandError::NotOwned]);
        let ring = Command::BuildRoundabout {
            center: at(2_040, 1_000),
            radius_m: Fixed::from_int(20),
            spec: RoadSpec::ONE_WAY,
            island: crate::road::RoundaboutIsland::Lawn,
        };
        assert_eq!(errors(&mut w, ring), [CommandError::NotOwned]);
        assert_eq!(w.roads().live_segments(), roads);

        // Le zonage est découpé au territoire.
        w.queue(Command::ZoneRect { rect: Rect::new(250, 10, 260, 10), zone: ZoneType::Residential });
        w.tick();
        let zone = |x| w.zoning().get(w.zoning().grid().tile_at(x, 10).unwrap());
        assert_eq!((zone(255), zone(256)), (Some(ZoneType::Residential), Some(ZoneType::Unzoned)));

        let stroke = TerrainStroke { kind: BrushKind::Raise, radius_m: 16, strength: 2, points: vec![at(2_300, 1_000)] };
        assert_eq!(errors(&mut w, Command::Terraform { stroke }), [CommandError::Terraform(TerraformError::Locked)]);
    }

    #[test]
    fn the_map_edge_is_owned_but_nothing_beyond() {
        let mut w = world();
        let mut t = Territory::starting(512, 512, 128);
        for row in 0..t.rows() {
            for column in 0..t.columns() {
                if !t.owns(column, row) {
                    t.add(column, row);
                }
            }
        }
        w.set_territory(t);
        assert!(w.owns_point(at(4_096, 1_000)) && w.owns_point(at(1_000, 4_096)));
        assert!(!w.owns_point(at(4_097, 1_000)) && !w.owns_point(at(1_000, 4_097)) && !w.owns_point(at(-1, 1_000)));
        // Extrémités sur la carte, ventre au-delà du bord est, puis sud.
        for (from, to, handle) in [(at(4_000, 1_000), at(4_000, 1_500), at(400, 0)), (at(1_000, 4_000), at(1_500, 4_000), at(0, 400))] {
            let curve = Command::BuildCurve { from, to, from_handle: handle, to_handle: handle, spec: RoadSpec::TWO_WAY };
            assert_eq!(errors(&mut w, curve), [CommandError::NotOwned]);
        }
        assert_eq!(w.roads().live_segments(), 0);
    }

    #[test]
    fn milestones_grant_land_permits() {
        use crate::progression::{Feature, MILESTONE_PERMITS};
        let mut w = world();
        w.queue(Command::SetProgression { enabled: true });
        w.tick();
        // Fondation : ni achat, ni permis.
        assert_eq!(errors(&mut w, Command::BuyLand { column: 4, row: 1 }), [CommandError::Locked { milestone: Feature::Land.milestone() }]);
        // Trois routes de 1,9 km : 114 points, premier palier.
        for y in [100, 600, 1_100] {
            w.queue(Command::BuildRoad { from: at(40, y), to: at(1_940, y), spec: RoadSpec::TWO_WAY });
        }
        let mut reached = Vec::new();
        for _ in 0..crate::progression::ROUND_TICKS {
            reached.extend(w.tick().events.into_iter().filter(|e| matches!(e, SimEvent::MilestoneReached { .. })));
        }
        assert_eq!(reached.len(), 1, "{reached:?}");
        assert_eq!(w.progression().unwrap().milestone(), 1);
        assert_eq!(MILESTONE_PERMITS[1], 1);
        assert!(w.check_parcel(4, 1).is_ok());
        w.queue(Command::BuyLand { column: 4, row: 1 });
        w.tick();
        assert!(w.owns_tile(4 * PARCEL_TILES, PARCEL_TILES));
        // Le permis est pris : la parcelle suivante attend le palier 2.
        assert_eq!(w.check_parcel(5, 1), Err(LandError::NoPermit));
        assert_eq!(errors(&mut w, Command::BuyLand { column: 5, row: 1 }), [CommandError::Land(LandError::NoPermit)]);
    }

    #[test]
    fn small_maps_have_no_territory() {
        let w = World::new(SimConfig::default(), 1, Terrain::flat(64, 64));
        assert!(w.owns_tile(63, 63) && w.owns_point(at(500, 500)));
        assert_eq!(w.check_parcel(0, 0), Err(LandError::Unavailable));
    }
}

//! Barrages : un mur en travers d'une rivière en pente, et sa retenue.
//!
//! Le joueur tire une ligne d'une rive à l'autre ; tout le reste en découle.
//! La crête suit la plus basse des deux rives, l'amont est le côté où l'eau est
//! la plus haute, et la retenue monte jusqu'à un mètre sous la crête, ou moins
//! si la vallée laisse passer l'eau avant. [`World::plan_dam`] ne change rien :
//! l'aperçu et la commande partagent ce calcul.
//!
//! La retenue amortit les crues (voir [`flood_cut_percent`]).

use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap, HashSet};

use crate::fixed::Fixed;
use crate::ids::TileId;
use crate::relief::DRY;
use crate::road::Point;
use crate::terrain::WATER_LEVEL_CM;
use crate::water::around;
use crate::world::World;

/// Longueur permise (m).
const LENGTH_M: std::ops::RangeInclusive<i32> = 24..=480;
/// Demi-épaisseur du mur (cm) : assez pour qu'aucune tuile ne laisse passer l'eau.
const HALF_THICKNESS_CM: i64 = 640;
/// Hauteur d'eau gagnée minimale, et hauteur maximale du mur (cm).
const MIN_GAIN_CM: i32 = 150;
const MAX_HEIGHT_CM: i32 = 5_000;
/// Revanche : la crête dépasse la retenue (cm).
const FREEBOARD_CM: i32 = 100;
/// Tuiles au plus dans une retenue.
const RESERVOIR_LIMIT: usize = 40_000;
/// Prix du mur (centimes par m³).
const WALL_CENTS_PER_M3: i64 = 150;
/// Stockage (m³) qui retire 1 % à une crue, et réduction maximale (%).
const STORAGE_PER_PERCENT_M3: i64 = 300_000;
const MAX_CUT_PERCENT: i64 = 50;

/// Pourquoi un barrage est refusé.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DamError {
    /// Il ne barre aucune rivière en pente.
    NoRiver,
    /// Trop court ou trop long.
    Length,
    /// Hors du territoire ou de la carte.
    NotOwned,
    /// Rives trop basses, ou vallée trop ouverte pour retenir l'eau.
    ValleyTooOpen,
    /// Le mur serait trop haut.
    TooHigh,
    /// Une route, un bâtiment ou un barrage est sous le mur ou la retenue.
    Blocked,
    InsufficientFunds,
}

impl DamError {
    pub const ALL: [Self; 7] = [Self::NoRiver, Self::Length, Self::NotOwned, Self::ValleyTooOpen, Self::TooHigh, Self::Blocked, Self::InsufficientFunds];

    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::NoRiver => "error-dam-no-river",
            Self::Length => "error-dam-length",
            Self::NotOwned => "error-land-not-owned",
            Self::ValleyTooOpen => "error-dam-valley",
            Self::TooHigh => "error-dam-too-high",
            Self::Blocked => "error-dam-blocked",
            Self::InsufficientFunds => "error-insufficient-funds",
        }
    }
}

/// Un barrage construit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dam {
    pub id: u32,
    pub from: Point,
    pub to: Point,
    pub crest_cm: i32,
    /// Surface de la retenue.
    pub level_cm: i32,
    /// Tuiles du mur et de la retenue, dans l'ordre.
    pub wall: Vec<u32>,
    pub reservoir: Vec<u32>,
    /// Eau ajoutée à la rivière (m³).
    pub storage_m3: i64,
    pub cost_cents: i64,
}

/// Réduction (%) de la hauteur des crues par les retenues.
#[must_use]
pub fn flood_cut_percent(dams: &[Dam]) -> i32 {
    (dams.iter().map(|d| d.storage_m3).sum::<i64>() / STORAGE_PER_PERCENT_M3).min(MAX_CUT_PERCENT) as i32
}

fn cm(v: Fixed) -> i64 {
    (v.raw() * 100) >> crate::fixed::FRAC_BITS
}

impl World {
    /// Barrage sous une tuile (mur).
    #[must_use]
    pub fn dam_at(&self, tile: TileId) -> Option<&Dam> {
        self.dams().iter().find(|d| d.wall.binary_search(&tile.raw()).is_ok())
    }

    /// Tuiles du mur d'une ligne `from` → `to`.
    fn dam_wall(&self, from: Point, to: Point) -> Vec<u32> {
        let size = i64::from(self.config().tile_size_m) * 100;
        let (w, h) = (i64::from(self.terrain().width()), i64::from(self.terrain().height()));
        let (a, b) = ((cm(from.x), cm(from.y)), (cm(to.x), cm(to.y)));
        let range = |p: i64, q: i64, n: i64| ((p.min(q) / size - 2).clamp(0, n - 1), (p.max(q) / size + 2).clamp(0, n - 1));
        let ((x0, x1), (y0, y1)) = (range(a.0, b.0, w), range(a.1, b.1, h));
        let (abx, aby) = (b.0 - a.0, b.1 - a.1);
        let len2 = (abx * abx + aby * aby).max(1);
        let mut wall = Vec::new();
        for y in y0..=y1 {
            for x in x0..=x1 {
                let (px, py) = (x * size + size / 2 - a.0, y * size + size / 2 - a.1);
                let t = (px * abx + py * aby).clamp(0, len2);
                let (dx, dy) = (px - abx * t / len2, py - aby * t / len2);
                if dx * dx + dy * dy <= HALF_THICKNESS_CM * HALF_THICKNESS_CM {
                    wall.push((y * w + x) as u32);
                }
            }
        }
        wall
    }

    /// Tuiles sous l'axe des routes, et leurs voisines.
    fn road_tiles(&self) -> HashSet<u32> {
        let size = self.config().tile_size_m;
        let mut tiles = HashSet::new();
        for (id, segment) in self.roads().segments() {
            let steps = (segment.length_m.floor_to_int() / 4).clamp(2, 400) as u32;
            for p in self.roads().segment_polyline(id, steps).into_iter().flatten() {
                let (x, y) = (p.x.floor_to_int() / size, p.y.floor_to_int() / size);
                for (dx, dy) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)] {
                    if let (Ok(tx), Ok(ty)) = (u32::try_from(x + dx), u32::try_from(y + dy)) {
                        tiles.extend(self.terrain().heights().tile_at(tx, ty).map(TileId::raw));
                    }
                }
            }
        }
        tiles
    }

    /// Ce que donnerait un barrage entre ces deux rives, sans le construire.
    ///
    /// # Errors
    /// Voir [`DamError`].
    pub fn plan_dam(&self, from: Point, to: Point) -> Result<Dam, DamError> {
        let natural = self.resting_water();
        if natural.is_empty() {
            return Err(DamError::NoRiver);
        }
        let heights = self.terrain().heights();
        let ground = heights.as_slice();
        let (w, h) = (heights.width() as usize, heights.height() as usize);
        let size = self.config().tile_size_m;
        let inside = |p: Point| p.x >= Fixed::ZERO && p.y >= Fixed::ZERO && p.x < Fixed::from_int(w as i32 * size) && p.y < Fixed::from_int(h as i32 * size);
        if !inside(from) || !inside(to) {
            return Err(DamError::NotOwned);
        }
        let (dx, dy) = (cm(to.x) - cm(from.x), cm(to.y) - cm(from.y));
        let length_m = (crate::worldgen::isqrt(dx * dx + dy * dy) / 100) as i32;
        if !LENGTH_M.contains(&length_m) {
            return Err(DamError::Length);
        }
        let tile_of = |p: Point| (p.y.floor_to_int() / size) as usize * w + (p.x.floor_to_int() / size) as usize;
        let ends = [tile_of(from), tile_of(to)];
        let owned = |i: usize| self.owns_tile((i % w) as u32, (i / w) as u32);
        let wall = self.dam_wall(from, to);
        if !wall.iter().all(|i| owned(*i as usize)) {
            return Err(DamError::NotOwned);
        }
        let is_wall = |i: usize| wall.binary_search(&(i as u32)).is_ok();
        let wet_wall: Vec<usize> = wall.iter().map(|i| *i as usize).filter(|i| natural[*i] != DRY).collect();
        // Les deux rives au sec, une rivière au-dessus de 0 m entre elles.
        if wet_wall.iter().all(|i| natural[*i] <= WATER_LEVEL_CM) || ends.iter().any(|i| natural[*i] != DRY) {
            return Err(DamError::NoRiver);
        }
        let crest_cm = ends.iter().map(|i| ground[*i]).min().unwrap_or(0);
        let foot = wall.iter().map(|i| ground[*i as usize]).min().unwrap_or(0);
        if crest_cm - foot > MAX_HEIGHT_CM {
            return Err(DamError::TooHigh);
        }
        // Rives du mur en eau : d'un côté l'amont, de l'autre l'aval.
        let beside: BTreeSet<usize> = wet_wall.iter().flat_map(|i| around(*i, w, h)).filter(|i| !is_wall(*i) && natural[*i] != DRY).collect();
        let mut sides: Vec<(i64, Vec<usize>)> = Vec::new();
        let mut seen: HashSet<usize> = HashSet::new();
        for start in &beside {
            if !seen.insert(*start) {
                continue;
            }
            let mut body = vec![*start];
            let mut k = 0;
            while k < body.len() && body.len() < 400 {
                for n in around(body[k], w, h) {
                    if natural[n] != DRY && !is_wall(n) && seen.insert(n) {
                        body.push(n);
                    }
                }
                k += 1;
            }
            let mean = body.iter().map(|i| i64::from(natural[*i])).sum::<i64>() / body.len() as i64;
            sides.push((mean, body));
        }
        let Some((_, upstream)) = sides.iter().max_by_key(|(mean, _)| *mean).filter(|_| sides.len() >= 2) else { return Err(DamError::NoRiver) };
        let start: Vec<usize> = upstream.iter().copied().filter(|i| beside.contains(i)).collect();
        let before = start.iter().map(|i| natural[*i]).max().unwrap_or(0);

        // L'eau monte derrière le mur jusqu'à trouver une issue.
        let mut heap: BinaryHeap<Reverse<(i32, usize)>> = start.iter().map(|i| Reverse((natural[*i], *i))).collect();
        let mut reached: HashSet<usize> = start.iter().copied().collect();
        let mut spill = before;
        let mut visited: Vec<(i32, usize)> = Vec::new();
        while let Some(Reverse((height, i))) = heap.pop() {
            let (x, y) = (i % w, i / w);
            let lower_water = natural[i] != DRY && natural[i] < before - 5;
            let edge = x == 0 || y == 0 || x == w - 1 || y == h - 1;
            spill = spill.max(height);
            if lower_water || edge || !owned(i) || visited.len() >= RESERVOIR_LIMIT || spill >= crest_cm {
                break;
            }
            visited.push((spill, i));
            for n in around(i, w, h) {
                if !is_wall(n) && reached.insert(n) {
                    heap.push(Reverse((ground[n].max(natural[n]), n)));
                }
            }
        }
        let level_cm = (crest_cm - FREEBOARD_CM).min(spill - 30);
        if level_cm < before + MIN_GAIN_CM {
            return Err(DamError::ValleyTooOpen);
        }
        let mut reservoir: Vec<u32> = visited.iter().filter(|(_, i)| ground[*i].max(natural[*i]) < level_cm).map(|(_, i)| *i as u32).collect();
        reservoir.sort_unstable();
        let roads = self.road_tiles();
        let taken = |i: u32| {
            roads.contains(&i) || self.buildings().at(TileId::new(i)).is_some() || self.dam_at(TileId::new(i)).is_some() || self.service_tile(TileId::new(i))
        };
        if wall.iter().chain(&reservoir).any(|i| taken(*i)) {
            return Err(DamError::Blocked);
        }
        let area_m2 = i64::from(size) * i64::from(size);
        let deeper = |i: &u32| i64::from(level_cm - ground[*i as usize].max(natural[*i as usize]));
        let storage_m3 = reservoir.iter().map(deeper).sum::<i64>() * area_m2 / 100;
        let wall_m3 = wall.iter().map(|i| i64::from((crest_cm - ground[*i as usize]).max(0))).sum::<i64>() * area_m2 / 100;
        let cost_cents = wall_m3 * WALL_CENTS_PER_M3;
        if cost_cents > self.treasury().funds_cents {
            return Err(DamError::InsufficientFunds);
        }
        Ok(Dam { id: 0, from, to, crest_cm, level_cm, wall, reservoir, storage_m3, cost_cents })
    }
}

//! Zonage en forme libre : un polygone ou un trait de pinceau, écrit dans les
//! cellules de 2 m du zonage.
//!
//! Le même calcul sert au fantôme de l'outil et à la commande. Tout est en
//! entiers : une partie se rejoue à l'identique.

use std::collections::BTreeMap;

use crate::ids::TileId;
use crate::road::Point;
use crate::terraform::MAX_STROKE_POINTS;
use crate::world::World;
use crate::zoning::{ZONE_CELLS, ZONE_CELLS_PER_SIDE, ZoneCells, ZoneType};

/// Rayons du pinceau de zonage (m), petit/moyen/grand.
pub const ZONE_BRUSH_RADII_M: [u16; 3] = [6, 12, 24];
/// Sommets au plus dans un polygone.
pub const MAX_ZONE_CORNERS: usize = 128;

/// Forme à zoner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ZoneShape {
    /// Sommets dans l'ordre ; le dernier rejoint le premier.
    Polygon { corners: Vec<Point> },
    /// Disques de `radius_m` le long d'un trait.
    Brush { radius_m: u16, points: Vec<Point> },
}

/// Cellules d'une tuile avant et après un geste.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZoneChange {
    pub tile: TileId,
    pub before: ZoneCells,
    pub after: ZoneCells,
}

impl ZoneChange {
    /// Cellules qui changent de zone.
    #[must_use]
    pub fn changed(&self) -> u32 {
        self.before.iter().zip(&self.after).filter(|(a, b)| a != b).count() as u32
    }
}

/// Refus d'une forme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoneError {
    /// Moins de trois sommets distincts (ou aucun point).
    TooFewCorners,
    /// Plus de [`MAX_ZONE_CORNERS`] sommets.
    TooManyCorners,
    /// Les côtés du polygone se croisent.
    SelfCrossing,
    /// Tout est hors de la ville.
    NotOwned,
    /// Déjà zoné ainsi, ou tout est bâti.
    NoEffect,
}

impl ZoneError {
    pub const ALL: [Self; 5] = [Self::TooFewCorners, Self::TooManyCorners, Self::SelfCrossing, Self::NotOwned, Self::NoEffect];

    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::TooFewCorners => "error-zone-corners",
            Self::TooManyCorners => "error-zone-too-many-corners",
            Self::SelfCrossing => "error-zone-crossing",
            Self::NotOwned => "error-land-not-owned",
            Self::NoEffect => "error-zone-no-effect",
        }
    }
}

type Raw = [i128; 2];

/// Signe du virage `a → b → c`.
fn turn(a: Raw, b: Raw, c: Raw) -> i128 {
    ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).signum()
}

/// `p`, aligné avec `a` et `b`, est-il entre eux ?
fn between(a: Raw, b: Raw, p: Raw) -> bool {
    (0..2).all(|k| p[k] >= a[k].min(b[k]) && p[k] <= a[k].max(b[k]))
}

/// Les segments `ab` et `cd` se touchent-ils ?
fn touch(a: Raw, b: Raw, c: Raw, d: Raw) -> bool {
    let (t1, t2, t3, t4) = (turn(a, b, c), turn(a, b, d), turn(c, d, a), turn(c, d, b));
    (t1 != t2 && t3 != t4) || (t1 == 0 && between(a, b, c)) || (t2 == 0 && between(a, b, d)) || (t3 == 0 && between(c, d, a)) || (t4 == 0 && between(c, d, b))
}

/// Sommets distincts du polygone, s'il est simple.
fn simple_polygon(corners: &[Point]) -> Result<Vec<Raw>, ZoneError> {
    let mut p: Vec<Raw> = corners.iter().map(|c| [i128::from(c.x.raw()), i128::from(c.y.raw())]).collect();
    p.dedup();
    while p.len() > 1 && p.first() == p.last() {
        p.pop();
    }
    let n = p.len();
    if n < 3 {
        return Err(ZoneError::TooFewCorners);
    }
    if n > MAX_ZONE_CORNERS {
        return Err(ZoneError::TooManyCorners);
    }
    for i in 0..n {
        // Deux côtés voisins partagent un sommet : seul un demi-tour compte.
        let (a, b, c) = (p[i], p[(i + 1) % n], p[(i + 2) % n]);
        if turn(a, b, c) == 0 && (between(a, b, c) || between(b, c, a)) {
            return Err(ZoneError::SelfCrossing);
        }
        for j in i + 2..n {
            if (j + 1) % n != i && touch(p[i], p[i + 1], p[j], p[(j + 1) % n]) {
                return Err(ZoneError::SelfCrossing);
            }
        }
    }
    Ok(p)
}

/// Cellules touchées, par tuile : un bit par cellule.
#[derive(Default)]
struct Mask {
    tiles: BTreeMap<u32, u16>,
}

impl Mask {
    fn add(&mut self, x: i64, y: i64, width: i64) {
        let n = i64::from(ZONE_CELLS_PER_SIDE);
        *self.tiles.entry((y / n * width + x / n) as u32).or_default() |= 1 << (y % n * n + x % n);
    }
}

impl World {
    /// Ce qu'une forme zonerait, dans l'ordre des tuiles. Les tuiles bâties,
    /// sous un service ou hors de la ville ne changent pas.
    ///
    /// # Errors
    /// Forme invalide, hors de la ville ou sans effet.
    pub fn plan_zone(&self, shape: &ZoneShape, zone: ZoneType) -> Result<Vec<ZoneChange>, ZoneError> {
        let zoning = self.zoning();
        let side = i64::from(ZONE_CELLS_PER_SIDE);
        let (w, h) = (i64::from(zoning.width()) * side, i64::from(zoning.height()) * side);
        // Côté d'une cellule en unités `Fixed` brutes : les centres sont exacts.
        let cell = i64::from(self.config().tile_size_m) * crate::fixed::ONE_RAW / side;
        let mask = match shape {
            ZoneShape::Polygon { corners } => polygon_mask(&simple_polygon(corners)?, cell, w, h),
            ZoneShape::Brush { radius_m, points } => {
                if points.is_empty() {
                    return Err(ZoneError::TooFewCorners);
                }
                brush_mask(points, i64::from((*radius_m).clamp(ZONE_BRUSH_RADII_M[0], ZONE_BRUSH_RADII_M[2])), cell, w, h)
            }
        };
        let (mut changes, mut inside, mut outside) = (Vec::new(), false, false);
        let width = zoning.width();
        for (raw, bits) in mask.tiles {
            let tile = TileId::new(raw);
            if !self.owns_tile(raw % width, raw / width) {
                outside = true;
                continue;
            }
            inside = true;
            if self.zone_locked(tile) {
                continue;
            }
            let Some(before) = zoning.cells(tile) else { continue };
            let mut after = before;
            for (k, z) in after.iter_mut().enumerate().take(ZONE_CELLS) {
                if bits >> k & 1 == 1 {
                    *z = zone;
                }
            }
            if after != before {
                changes.push(ZoneChange { tile, before, after });
            }
        }
        match (changes.is_empty(), outside && !inside) {
            (false, _) => Ok(changes),
            (true, true) => Err(ZoneError::NotOwned),
            (true, false) => Err(ZoneError::NoEffect),
        }
    }

    /// Un bâtiment ou un service fige la zone de sa tuile.
    pub(crate) fn zone_locked(&self, tile: TileId) -> bool {
        self.buildings().at(tile).is_some() || self.service_tile(tile)
    }
}

/// Cellules dont le centre est dans le polygone (règle pair-impair).
fn polygon_mask(p: &[Raw], cell: i64, w: i64, h: i64) -> Mask {
    let mut mask = Mask::default();
    let (cell, half) = (i128::from(cell), i128::from(cell / 2));
    // Premier centre de cellule à partir de `v`, dans `0..=n`.
    let first = |v: i128, n: i64| (v - half + cell - 1).div_euclid(cell).clamp(0, i128::from(n));
    let (lo, hi) = p.iter().fold((i128::MAX, i128::MIN), |(lo, hi), c| (lo.min(c[1]), hi.max(c[1])));
    let mut cuts = Vec::new();
    for y in first(lo, h)..first(hi, h) {
        let cy = y * cell + half;
        cuts.clear();
        for (i, a) in p.iter().enumerate() {
            let b = p[(i + 1) % p.len()];
            if (a[1] <= cy) != (b[1] <= cy) {
                cuts.push(a[0] + ((cy - a[1]) * (b[0] - a[0])).div_euclid(b[1] - a[1]));
            }
        }
        cuts.sort_unstable();
        for pair in cuts.chunks_exact(2) {
            for x in first(pair[0], w)..first(pair[1], w) {
                mask.add(x as i64, y as i64, w / i64::from(ZONE_CELLS_PER_SIDE));
            }
        }
    }
    mask
}

/// Cellules dont le centre est à moins de `radius_m` d'un point du trait.
fn brush_mask(points: &[Point], radius_m: i64, cell: i64, w: i64, h: i64) -> Mask {
    let mut mask = Mask::default();
    let radius = radius_m * crate::fixed::ONE_RAW;
    // Point très loin de la carte : ramené à portée, sans dépassement.
    let bound = |v: i64, n: i64| v.clamp(-2 * radius, n * cell + 2 * radius);
    let range = |c: i64, n: i64| ((c - radius).div_euclid(cell).clamp(0, n), ((c + radius).div_euclid(cell) + 1).clamp(0, n));
    let mut last = None;
    for p in points.iter().take(MAX_STROKE_POINTS) {
        let (px, py) = (bound(p.x.raw(), w), bound(p.y.raw(), h));
        if last.replace((px, py)) == Some((px, py)) {
            continue;
        }
        let ((x0, x1), (y0, y1)) = (range(px, w), range(py, h));
        for y in y0..y1 {
            for x in x0..x1 {
                let (dx, dy) = (i128::from(x * cell + cell / 2 - px), i128::from(y * cell + cell / 2 - py));
                if dx * dx + dy * dy <= i128::from(radius) * i128::from(radius) {
                    mask.add(x, y, w / i64::from(ZONE_CELLS_PER_SIDE));
                }
            }
        }
    }
    mask
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{Command, CommandError};
    use crate::fixed::Fixed;
    use crate::terrain::Terrain;
    use crate::territory::Territory;
    use crate::world::{SimConfig, SimEvent};

    fn p(x: i32, y: i32) -> Point {
        Point::new(Fixed::from_int(x), Fixed::from_int(y))
    }

    fn polygon(corners: &[(i32, i32)]) -> ZoneShape {
        ZoneShape::Polygon { corners: corners.iter().map(|(x, y)| p(*x, *y)).collect() }
    }

    fn world() -> World {
        World::new(SimConfig::default(), 1, Terrain::flat(64, 64))
    }

    fn cells(changes: &[ZoneChange]) -> u32 {
        changes.iter().map(ZoneChange::changed).sum()
    }

    #[test]
    fn polygons_cover_their_area_in_any_order() {
        let w = world();
        let square = [(16, 16), (48, 16), (48, 40), (16, 40)];
        let plan = w.plan_zone(&polygon(&square), ZoneType::Residential).unwrap();
        // 32 × 24 m : 192 cellules de 4 m², 12 tuiles entières.
        assert_eq!((plan.len(), cells(&plan)), (12, 192));
        let mut reversed = square;
        reversed.reverse();
        assert_eq!(w.plan_zone(&polygon(&reversed), ZoneType::Residential).unwrap(), plan);
        // Triangle : moitié de la surface, à une rangée de cellules près.
        let half = cells(&w.plan_zone(&polygon(&[(16, 16), (116, 16), (16, 116)]), ZoneType::Residential).unwrap());
        assert!((1_200..=1_300).contains(&half), "{half}");
        // Forme en L : le creux reste vide.
        let l = w.plan_zone(&polygon(&[(16, 16), (48, 16), (48, 32), (32, 32), (32, 48), (16, 48)]), ZoneType::Residential).unwrap();
        assert_eq!(cells(&l), 192);
    }

    #[test]
    fn bad_shapes_are_refused() {
        let w = world();
        let error = |s: &ZoneShape| w.plan_zone(s, ZoneType::Commercial).unwrap_err();
        assert_eq!(error(&polygon(&[(0, 0), (50, 50), (50, 50), (0, 0)])), ZoneError::TooFewCorners);
        assert_eq!(error(&polygon(&[(0, 0), (50, 50), (50, 0), (0, 50)])), ZoneError::SelfCrossing);
        assert_eq!(error(&polygon(&[(0, 0), (50, 0), (20, 0)])), ZoneError::SelfCrossing);
        assert_eq!(error(&ZoneShape::Polygon { corners: (0..200).map(|k| p(k, k * k)).collect() }), ZoneError::TooManyCorners);
        assert_eq!(error(&ZoneShape::Brush { radius_m: 12, points: vec![] }), ZoneError::TooFewCorners);
        assert_eq!(error(&ZoneShape::Brush { radius_m: 12, points: vec![p(-9_000, 30_000)] }), ZoneError::NoEffect);
        assert_eq!(w.plan_zone(&polygon(&[(10, 10), (60, 10), (60, 60)]), ZoneType::Unzoned), Err(ZoneError::NoEffect));
        // Un sommet au milieu d'un côté droit n'est pas une erreur.
        assert!(w.plan_zone(&polygon(&[(16, 16), (32, 16), (48, 16), (48, 48), (16, 48)]), ZoneType::Commercial).is_ok());
    }

    #[test]
    fn brush_strokes_zone_undo_and_replay() {
        let brush = ZoneShape::Brush { radius_m: 12, points: vec![p(100, 100), p(106, 100), p(112, 100)] };
        let play = || {
            let mut w = world();
            w.queue(Command::ZoneShape { shape: brush.clone(), zone: ZoneType::Industrial });
            w.tick();
            w
        };
        let mut w = play();
        assert_eq!(w.zoning(), play().zoning());
        let tile = w.zoning().grid().tile_at(12, 12).unwrap();
        assert_eq!(w.zoning().get(tile), Some(ZoneType::Industrial));
        assert!(w.zoning().grid().iter().any(|(t, _)| w.zoning().is_mixed(t)), "bord arrondi");
        assert_eq!(w.plan_zone(&brush, ZoneType::Industrial), Err(ZoneError::NoEffect));
        w.queue(Command::Undo);
        w.tick();
        assert_eq!(w.zoning().count(ZoneType::Unzoned), 64 * 64);
        assert!(w.zoning().grid().iter().all(|(t, _)| !w.zoning().is_mixed(t)));
    }

    #[test]
    fn undo_leaves_later_zoning_alone() {
        let mut w = world();
        w.queue(Command::ZoneShape { shape: polygon(&[(16, 16), (64, 16), (64, 32), (16, 32)]), zone: ZoneType::Residential });
        w.queue(Command::ZoneRect { rect: crate::command::Rect::new(2, 2, 3, 3), zone: ZoneType::Commercial });
        w.queue(Command::Undo);
        w.tick();
        assert_eq!((w.zoning().count(ZoneType::Commercial), w.zoning().count(ZoneType::Residential)), (4, 0));
    }

    #[test]
    fn only_the_city_is_zoned() {
        let mut w = World::new(SimConfig::default(), 1, Terrain::flat(512, 512));
        w.set_territory(Territory::starting(512, 512, 128));
        let outside = polygon(&[(3_000, 900), (3_100, 900), (3_100, 1_000)]);
        w.queue(Command::ZoneShape { shape: outside, zone: ZoneType::Residential });
        assert!(w.tick().events.contains(&SimEvent::CommandRejected { error: CommandError::Zone(ZoneError::NotOwned) }));
        // À cheval sur la limite (2 048 m) : seules nos tuiles.
        let plan = w.plan_zone(&polygon(&[(2_000, 900), (2_100, 900), (2_100, 1_000), (2_000, 1_000)]), ZoneType::Residential).unwrap();
        assert!(!plan.is_empty() && plan.iter().all(|c| c.tile.raw() % 512 < 256));
    }
}

//! Zonage en forme libre : un polygone ou un trait de pinceau, écrit dans les
//! cellules de 2 m du zonage.
//!
//! Le même calcul sert au fantôme de l'outil et à la commande. Tout est en
//! entiers : une partie se rejoue à l'identique.

use std::collections::BTreeMap;

use crate::fixed::Fixed;
use crate::ids::TileId;
use crate::road::Point;
use crate::terraform::MAX_STROKE_POINTS;
use crate::world::World;
use crate::zoning::{ZONE_CELLS, ZONE_CELLS_PER_SIDE, ZoneCells, ZoneType};

/// Rayons du pinceau de zonage (m), petit/moyen/grand.
pub const ZONE_BRUSH_RADII_M: [u16; 3] = [6, 12, 24];
/// Sommets au plus dans un polygone.
pub const MAX_ZONE_CORNERS: usize = 128;

/// Une zone tracée à moins que cela d'un trottoir est prolongée jusqu'à lui (m).
pub const ZONE_ROAD_GAP_M: i32 = 12;
/// Profondeur où une zone peut en prolonger une autre, pareille, qui touche
/// déjà la rue (m).
const ZONE_DEPTH_M: i32 = 40;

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
    /// Aucune route attenante (règles 26).
    NoRoad,
    /// Déjà zoné ainsi, ou tout est bâti.
    NoEffect,
}

impl ZoneError {
    pub const ALL: [Self; 6] = [Self::TooFewCorners, Self::TooManyCorners, Self::SelfCrossing, Self::NotOwned, Self::NoRoad, Self::NoEffect];

    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::TooFewCorners => "error-zone-corners",
            Self::TooManyCorners => "error-zone-too-many-corners",
            Self::SelfCrossing => "error-zone-crossing",
            Self::NotOwned => "error-land-not-owned",
            Self::NoRoad => "error-zone-no-road",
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

    fn has(&self, tile: TileId, cell: usize) -> bool {
        self.tiles.get(&tile.raw()).is_some_and(|bits| bits >> cell & 1 == 1)
    }
}

impl World {
    /// Ce qu'une forme zonerait, dans l'ordre des tuiles. Les tuiles bâties,
    /// sous un service ou hors de la ville ne changent pas.
    ///
    /// Règles 26 : une zone touche toujours une rue. Tracée à quelques mètres
    /// du trottoir, elle est prolongée jusqu'à lui ; plus loin, refusée.
    ///
    /// # Errors
    /// Forme invalide, hors de la ville, sans rue attenante ou sans effet.
    pub fn plan_zone(&self, shape: &ZoneShape, zone: ZoneType) -> Result<Vec<ZoneChange>, ZoneError> {
        let zoning = self.zoning();
        let side = i64::from(ZONE_CELLS_PER_SIDE);
        let (w, h) = (i64::from(zoning.width()) * side, i64::from(zoning.height()) * side);
        // Côté d'une cellule en unités `Fixed` brutes : les centres sont exacts.
        let cell = i64::from(self.config().tile_size_m) * crate::fixed::ONE_RAW / side;
        let mut mask = match shape {
            ZoneShape::Polygon { corners } => polygon_mask(&simple_polygon(corners)?, cell, w, h),
            ZoneShape::Brush { radius_m, points } => {
                if points.is_empty() {
                    return Err(ZoneError::TooFewCorners);
                }
                brush_mask(points, i64::from((*radius_m).clamp(ZONE_BRUSH_RADII_M[0], ZONE_BRUSH_RADII_M[2])), cell, w, h)
            }
        };
        let attached = !self.parcels_on() || zone == ZoneType::Unzoned || self.attach_to_streets(&mut mask, zone);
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
            (false, _) if !attached => Err(ZoneError::NoRoad),
            (false, _) => Ok(changes),
            (true, true) => Err(ZoneError::NotOwned),
            (true, false) => Err(ZoneError::NoEffect),
        }
    }

    /// Prolonge la forme jusqu'aux trottoirs proches ; dit si elle touche une
    /// rue, directement ou par une zone pareille qui la touche déjà.
    ///
    /// Tous les mètres le long de chaque rue, un rayon part du trottoir. Il
    /// franchit le terrain libre (au plus [`ZONE_ROAD_GAP_M`]) et les cellules
    /// déjà de cette zone, jamais une autre zone.
    fn attach_to_streets(&self, mask: &mut Mask, zone: ZoneType) -> bool {
        let (zoning, size) = (self.zoning(), self.config().tile_size_m);
        let width = zoning.width();
        // Rues trop loin de la forme : écartées d'emblée.
        let Some(bounds) = mask
            .tiles
            .keys()
            .map(|t| [(t % width) as i32, (t / width) as i32])
            .fold(None, |b: Option<[i32; 4]>, [x, y]| Some(b.map_or([x, y, x, y], |b| [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)])))
        else {
            return false;
        };
        let cell_at = |p: Point| -> Option<(TileId, usize)> {
            let cell = size / ZONE_CELLS_PER_SIDE as i32;
            let (x, y) = (u32::try_from(p.x.floor_to_int()).ok()?, u32::try_from(p.y.floor_to_int()).ok()?);
            let (size, cell) = (size as u32, cell as u32);
            let tile = zoning.grid().tile_at(x / size, y / size)?;
            Some((tile, (y % size / cell * ZONE_CELLS_PER_SIDE + x % size / cell) as usize))
        };
        let (mut attached, mut filled) = (false, Vec::new());
        let mut line = Vec::new();
        for (id, seg) in self.roads().segments() {
            if !seg.spec.class.serves_lots() || self.roads().is_ring_segment(id) {
                continue;
            }
            let reach = seg.spec.reach_m();
            let margin = ZONE_DEPTH_M + reach.ceil_to_int() + size;
            let near = |p: Point| {
                let (x, y) = (p.x.floor_to_int(), p.y.floor_to_int());
                x >= bounds[0] * size - margin && y >= bounds[1] * size - margin && x <= (bounds[2] + 1) * size + margin && y <= (bounds[3] + 1) * size + margin
            };
            // La courbe tient dans le rectangle de ses points de contrôle.
            let hull = [seg.curve.p0, seg.curve.c0, seg.curve.c1, seg.curve.p1];
            let span = |k: fn(&Point) -> Fixed| {
                hull.iter().map(k).fold((Fixed::from_int(i32::MAX / 2), Fixed::from_int(i32::MIN / 2)), |(lo, hi), v| (lo.min(v), hi.max(v)))
            };
            let ((x0, x1), (y0, y1)) = (span(|p| p.x), span(|p| p.y));
            let apart = |lo: Fixed, hi: Fixed, b0: i32, b1: i32| hi.floor_to_int() < b0 * size - margin || lo.floor_to_int() > (b1 + 1) * size + margin;
            if apart(x0, x1, bounds[0], bounds[2]) || apart(y0, y1, bounds[1], bounds[3]) {
                continue;
            }
            seg.curve.sample_into(seg.curve.suggested_steps(), &mut line);
            for w in line.windows(2) {
                let length = w[0].distance(w[1]);
                if length.is_zero() || !(near(w[0]) || near(w[1])) {
                    continue;
                }
                let dir = Point::new((w[1].x - w[0].x).div(length), (w[1].y - w[0].y).div(length));
                for step in 0..length.ceil_to_int() {
                    let s = Fixed::from_int(step);
                    let axis = Point::new(w[0].x + dir.x.mul(s), w[0].y + dir.y.mul(s));
                    for side in [Fixed::ONE, -Fixed::ONE] {
                        let (mut gap, start) = (0, filled.len());
                        let mut hit = false;
                        for out in 1..=ZONE_DEPTH_M {
                            let o = (reach + Fixed::from_int(out)).mul(side);
                            let Some((tile, cell)) = cell_at(Point::new(axis.x - dir.y.mul(o), axis.y + dir.x.mul(o))) else { break };
                            if mask.has(tile, cell) {
                                hit = true;
                                break;
                            }
                            let here = zoning.cells(tile).map_or(ZoneType::Unzoned, |c| c[cell]);
                            if here == zone {
                                continue;
                            }
                            gap += 1;
                            if here != ZoneType::Unzoned || gap > ZONE_ROAD_GAP_M || self.service_tile(tile) {
                                break;
                            }
                            filled.push((tile, cell));
                        }
                        attached |= hit;
                        if !hit {
                            filled.truncate(start);
                        }
                    }
                }
            }
        }
        for (tile, cell) in filled {
            *mask.tiles.entry(tile.raw()).or_default() |= 1 << cell;
        }
        attached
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
    use crate::road::RoadSpec;
    use crate::terrain::Terrain;
    use crate::territory::Territory;
    use crate::world::{SimConfig, SimEvent};

    fn p(x: i32, y: i32) -> Point {
        Point::new(Fixed::from_int(x), Fixed::from_int(y))
    }

    fn polygon(corners: &[(i32, i32)]) -> ZoneShape {
        ZoneShape::Polygon { corners: corners.iter().map(|(x, y)| p(*x, *y)).collect() }
    }

    /// Sans rue : les formes seules, avec les règles d'avant l'accroche.
    fn world() -> World {
        let mut w = World::new(SimConfig::default(), 1, Terrain::flat(64, 64));
        w.set_rules(crate::world::PARCEL_RULES - 1);
        w
    }

    /// Une rue de 20 à 480 m, à y = 100.
    fn street() -> World {
        let mut w = World::new(SimConfig::default(), 1, Terrain::flat(64, 64));
        w.queue(Command::BuildRoad { from: p(20, 100), to: p(480, 100), spec: RoadSpec::TWO_WAY });
        w.tick();
        w
    }

    fn zone_at(w: &World, x: u32, y: u32) -> ZoneType {
        w.zoning().cells(w.zoning().grid().tile_at(x / 8, y / 8).unwrap()).unwrap()[(y % 8 / 2 * 4 + x % 8 / 2) as usize]
    }

    #[test]
    fn a_zone_needs_a_street_beside_it() {
        let mut w = street();
        let far = polygon(&[(100, 130), (200, 130), (200, 160), (100, 160)]);
        assert_eq!(w.plan_zone(&far, ZoneType::Residential), Err(ZoneError::NoRoad));
        w.queue(Command::ZoneShape { shape: far.clone(), zone: ZoneType::Residential });
        assert!(w.tick().events.contains(&SimEvent::CommandRejected { error: CommandError::Zone(ZoneError::NoRoad) }));
        // Derrière une zone pareille qui touche la rue, elle l'agrandit ;
        // derrière une autre zone, elle n'a toujours pas de rue.
        w.queue(Command::ZoneShape { shape: polygon(&[(60, 106), (300, 106), (300, 130), (60, 130)]), zone: ZoneType::Residential });
        w.tick();
        assert!(w.plan_zone(&far, ZoneType::Residential).is_ok());
        assert_eq!(w.plan_zone(&far, ZoneType::Commercial), Err(ZoneError::NoRoad));
        // Dézoner reste possible partout.
        w.queue(Command::ZoneShape { shape: far.clone(), zone: ZoneType::Residential });
        w.tick();
        assert!(w.plan_zone(&far, ZoneType::Unzoned).is_ok());
        // Une autoroute ne dessert rien.
        let mut w = World::new(SimConfig::default(), 1, Terrain::flat(64, 64));
        w.queue(Command::BuildRoad { from: p(20, 100), to: p(480, 100), spec: RoadSpec::HIGHWAY });
        w.tick();
        assert_eq!(w.plan_zone(&polygon(&[(60, 112), (300, 112), (300, 130), (60, 130)]), ZoneType::Residential), Err(ZoneError::NoRoad));
    }

    #[test]
    fn a_zone_near_a_street_reaches_its_kerb() {
        // Le bord de la zone est à une dizaine de mètres du trottoir.
        for shape in
            [polygon(&[(100, 115), (200, 115), (200, 140), (100, 140)]), ZoneShape::Brush { radius_m: 12, points: (100..=200).map(|x| p(x, 127)).collect() }]
        {
            let mut w = street();
            w.queue(Command::ZoneShape { shape, zone: ZoneType::Commercial });
            w.tick();
            for x in (104..196).step_by(2) {
                for y in (107..139).step_by(2) {
                    assert_eq!(zone_at(&w, x, y), ZoneType::Commercial, "{x}, {y}");
                }
                assert_eq!(zone_at(&w, x, 100), ZoneType::Unzoned, "la chaussée reste libre");
                assert_eq!(zone_at(&w, x, 92), ZoneType::Unzoned, "l'autre côté aussi");
            }
            assert_eq!(zone_at(&w, 80, 108), ZoneType::Unzoned, "rien au-delà de la forme");
            // Un seul geste à annuler.
            w.queue(Command::Undo);
            w.tick();
            assert_eq!(w.zoning().count(ZoneType::Unzoned), 64 * 64);
        }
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
        w.set_rules(crate::world::PARCEL_RULES - 1);
        w.set_territory(Territory::starting(512, 512, 128));
        let outside = polygon(&[(3_000, 900), (3_100, 900), (3_100, 1_000)]);
        w.queue(Command::ZoneShape { shape: outside, zone: ZoneType::Residential });
        assert!(w.tick().events.contains(&SimEvent::CommandRejected { error: CommandError::Zone(ZoneError::NotOwned) }));
        // À cheval sur la limite (2 048 m) : seules nos tuiles.
        let plan = w.plan_zone(&polygon(&[(2_000, 900), (2_100, 900), (2_100, 1_000), (2_000, 1_000)]), ZoneType::Residential).unwrap();
        assert!(!plan.is_empty() && plan.iter().all(|c| c.tile.raw() % 512 < 256));
    }
}

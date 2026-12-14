//! Terrassement : le relief de la zone jouable modifié au pinceau.
//!
//! La grille d'altitudes de [`crate::Terrain`] reste la **seule** source de
//! vérité : ce module calcule ce qu'un geste y changerait ([`World::plan_terrain`],
//! sans effet) et la commande `Command::Terraform` applique exactement ce
//! plan. L'aperçu de l'interface et la simulation passent donc par le même
//! code, en entiers (cm, Q16) : même geste, même relief sur toute machine.
//!
//! # Verrous
//! - **Bord de carte** ([`EDGE_LOCK_TILES`]) : le décor prolonge le relief
//!   *généré* ; ne pas toucher au bord garantit l'absence de couture.
//! - **Territoire** : on ne terrasse que chez soi.
//! - **Barrages** : le sol sous un mur.
//! - **Services** : leur emprise, une tuile de marge comprise.
//! - **Bâtiments** : l'emprise de leur parcelle (jardin compris) et l'axe de
//!   la route qui les dessert, dont le profil fixe le niveau des façades.
//!
//! Les autres routes suivent le terrain. L'eau se remet à l'équilibre ([`crate::water`]) ; à 0 m ou dessous :
//! creuser dessous, c'est de l'eau, comme pour le relief généré.

use std::collections::HashSet;

use crate::fixed::{Fixed, ONE_RAW};
use crate::history::HeightChange;
use crate::ids::TileId;
use crate::lots::Lot;
use crate::road::Point;
use crate::world::World;
use crate::zoning::ZoneType;

/// Bande intouchable le long du bord de la carte (tuiles).
pub const EDGE_LOCK_TILES: u32 = 4;
/// Altitudes extrêmes du terrassement (cm).
pub const MIN_ALTITUDE_CM: i32 = -2_000;
pub const MAX_ALTITUDE_CM: i32 = 60_000;
/// Rayons proposés (m).
pub const BRUSH_RADII_M: [u16; 4] = [16, 32, 56, 88];
/// Points d'un geste au plus.
pub const MAX_STROKE_POINTS: usize = 512;
/// Forces du pinceau (faible, moyenne, forte).
pub const STRENGTHS: usize = 3;
/// Monter / baisser : cm au centre, par passage.
const RAISE_CM: [i64; STRENGTHS] = [8, 25, 60];
/// Niveler, adoucir : part de l'écart comblée par passage (Q16).
const LEVEL_Q16: [i64; STRENGTHS] = [ONE_RAW / 12, ONE_RAW / 5, ONE_RAW / 2];
const SMOOTH_Q16: [i64; STRENGTHS] = [ONE_RAW / 7, ONE_RAW / 3, ONE_RAW * 7 / 10];
/// Pente : inclinaison maximale de la rampe (%), selon la force.
pub const SLOPE_MAX_PERCENT: [u16; STRENGTHS] = [6, 12, 25];
/// Marge autour d'une parcelle bâtie (m) : le sol y est interpolé entre les
/// centres de tuiles, jusqu'à une diagonale de tuile.
const LOT_MARGIN_M: i32 = 12;
/// Rangs zonés qu'une parcelle peut annexer derrière elle (comme le rendu).
const LOT_EXTRA_ROWS: i32 = 3;

/// Outil de terrassement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrushKind {
    Raise,
    Lower,
    /// Amène le sol à l'altitude du premier point.
    Level,
    Smooth,
    /// Rampe du premier au dernier point.
    Slope,
}

impl BrushKind {
    pub const ALL: [Self; 5] = [Self::Raise, Self::Lower, Self::Level, Self::Smooth, Self::Slope];

    /// Clé du nom de l'outil (fichiers de langue).
    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::Raise => "terrain-raise",
            Self::Lower => "terrain-lower",
            Self::Level => "terrain-level",
            Self::Smooth => "terrain-smooth",
            Self::Slope => "terrain-slope",
        }
    }
}

/// Un geste de terrassement : le pinceau passe par `points` (m).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerrainStroke {
    pub kind: BrushKind,
    pub radius_m: u16,
    /// Indice de force, `0..STRENGTHS`.
    pub strength: u8,
    pub points: Vec<Point>,
}

/// Pourquoi un terrassement (ou une annulation) est refusé.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerraformError {
    /// Rien à changer ici.
    NoEffect,
    /// Tout ce que touche le pinceau est verrouillé.
    Locked,
    InsufficientFunds,
    NothingToUndo,
    /// On a construit depuis sur le terrain à rétablir.
    UndoBlocked,
}

impl TerraformError {
    pub const ALL: [Self; 5] = [Self::NoEffect, Self::Locked, Self::InsufficientFunds, Self::NothingToUndo, Self::UndoBlocked];

    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::NoEffect => "error-terrain-no-effect",
            Self::Locked => "error-terrain-locked",
            Self::InsufficientFunds => "error-insufficient-funds",
            Self::NothingToUndo => "error-nothing-to-undo",
            Self::UndoBlocked => "error-undo-blocked",
        }
    }
}

/// Ce qu'un geste changerait.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TerrainPlan {
    /// Altitudes modifiées, dans l'ordre des tuiles.
    pub changes: Vec<HeightChange>,
    /// Tuiles sous le pinceau mais verrouillées, dans l'ordre.
    pub locked: Vec<TileId>,
    /// Terre déplacée (m³) et prix.
    pub volume_m3: i64,
    pub cost_cents: i64,
    /// Pente de la rampe (‰, signée), outil Pente seulement.
    pub grade_permille: i32,
}

/// Coordonnée (m, virgule fixe) → centimètres.
fn cm(v: Fixed) -> i64 {
    (v.raw() * 100) >> crate::fixed::FRAC_BITS
}

/// Poids du pinceau à la distance² `d2` (Q16) : cloche douce, ou plateau à
/// bord adouci (`flat`).
fn weight(d2: i64, r2: i64, flat: bool) -> i64 {
    if d2 >= r2 {
        return 0;
    }
    let t = (r2 - d2) * ONE_RAW / r2;
    if flat { (t * 2).min(ONE_RAW) } else { (t * t) >> crate::fixed::FRAC_BITS }
}

/// Verrous d'une fenêtre de tuiles.
struct Locks<'a> {
    world: &'a World,
    /// Tuiles verrouillées par un bâtiment ou sa route.
    tiles: HashSet<u32>,
}

impl<'a> Locks<'a> {
    /// Verrous des tuiles de la fenêtre `[x0, x1] × [y0, y1]`.
    fn new(world: &'a World, window: [i64; 4]) -> Self {
        let mut locks = Self { world, tiles: HashSet::new() };
        let size = world.config().tile_size_m;
        let mut served = HashSet::new();
        for (_, building) in world.buildings().iter() {
            if let Some(lot) = world.lots().at(building.tile) {
                locks.lot(lot, window);
                served.insert(lot.segment.raw());
            } else {
                // Bâtiment sans parcelle (route disparue) : deux tuiles autour.
                let c = tile_center(world, building.tile);
                locks.around(c, Fixed::from_int(size * 2 + size / 2), window);
            }
        }
        for service in world.services() {
            let plot = service.plot;
            let reach = plot.half_width + plot.half_depth + Fixed::from_int(size);
            let c = plot.center;
            locks.add(Point::new(c.x - reach, c.y - reach), Point::new(c.x + reach, c.y + reach), window, |p| plot.contains(p, Fixed::from_int(size)));
        }
        for (id, segment) in world.roads().segments() {
            if !served.contains(&id.raw()) {
                continue;
            }
            let reach = (segment.spec.reach_m() + Fixed::from_int(size)).max(Fixed::from_int(LOT_MARGIN_M));
            let Some(line) = world.roads().segment_polyline(id, segment.curve.suggested_steps().max(2)) else { continue };
            for w in line.windows(2) {
                locks.corridor(w[0], w[1], reach, window);
            }
        }
        locks
    }

    /// Tuiles de la fenêtre dans le rectangle `min..max` (m), filtrées.
    fn add(&mut self, min: Point, max: Point, window: [i64; 4], inside: impl Fn(Point) -> bool) {
        let size = i64::from(self.world.config().tile_size_m);
        let tile = |v: Fixed| i64::from(v.floor_to_int()).div_euclid(size);
        let width = i64::from(self.world.terrain().width());
        for y in tile(min.y).max(window[1])..=tile(max.y).min(window[3]) {
            for x in tile(min.x).max(window[0])..=tile(max.x).min(window[2]) {
                let id = TileId::new((y * width + x) as u32);
                if inside(tile_center(self.world, id)) {
                    self.tiles.insert(id.raw());
                }
            }
        }
    }

    fn around(&mut self, c: Point, reach: Fixed, window: [i64; 4]) {
        let (min, max) = (Point::new(c.x - reach, c.y - reach), Point::new(c.x + reach, c.y + reach));
        self.add(min, max, window, |p| (p.x - c.x).abs() <= reach && (p.y - c.y).abs() <= reach);
    }

    fn corridor(&mut self, a: Point, b: Point, reach: Fixed, window: [i64; 4]) {
        let min = Point::new(a.x.min(b.x) - reach, a.y.min(b.y) - reach);
        let max = Point::new(a.x.max(b.x) + reach, a.y.max(b.y) + reach);
        self.add(min, max, window, |p| crate::lots::distance_to_chord(p, a, b) <= reach);
    }

    /// Parcelle bâtie : façade, profondeur et rangs annexés derrière.
    fn lot(&mut self, lot: &Lot, window: [i64; 4]) {
        let world = self.world;
        let margin = Fixed::from_int(LOT_MARGIN_M);
        let size = Fixed::from_int(world.config().tile_size_m);
        let grid = world.zoning().grid();
        let mut back = lot.depth.mul(Fixed::HALF);
        // Règles 26 : la parcelle connaît son fond.
        back += lot.yard;
        for _ in 0..if lot.is_parcel() { 0 } else { LOT_EXTRA_ROWS } {
            let probe = back + size.mul(Fixed::HALF);
            let p = Point::new(lot.center.x - lot.front.x.mul(probe), lot.center.y - lot.front.y.mul(probe));
            if p.x < Fixed::ZERO || p.y < Fixed::ZERO {
                break;
            }
            let t = world.config().tile_size_m;
            let Some(tile) = grid.tile_at((p.x.floor_to_int() / t) as u32, (p.y.floor_to_int() / t) as u32) else { break };
            let free = tile != lot.tile
                && grid.get(tile).is_some_and(|z| *z != ZoneType::Unzoned)
                && world.buildings().at(tile).is_none()
                && world.lots().at(tile).is_none();
            if !free {
                break;
            }
            back += size;
        }
        let half = lot.width.mul(Fixed::HALF) + margin;
        let (ahead, back) = (lot.depth.mul(Fixed::HALF) + margin, back + margin);
        let reach = half.max(ahead).max(back) + size;
        let c = lot.center;
        self.add(Point::new(c.x - reach, c.y - reach), Point::new(c.x + reach, c.y + reach), window, |p| {
            let d = Point::new(p.x - c.x, p.y - c.y);
            let f = d.x.mul(lot.front.x) + d.y.mul(lot.front.y);
            let r = d.x.mul(lot.front.y) - d.y.mul(lot.front.x);
            f <= ahead && f >= -back && r.abs() <= half
        });
    }

    fn is_locked(&self, x: i64, y: i64) -> bool {
        let (w, h) = (i64::from(self.world.terrain().width()), i64::from(self.world.terrain().height()));
        let edge = i64::from(EDGE_LOCK_TILES);
        x < edge
            || y < edge
            || x >= w - edge
            || y >= h - edge
            || !self.world.owns_tile(x as u32, y as u32)
            || self.tiles.contains(&((y * w + x) as u32))
            || self.world.dam_at(TileId::new((y * w + x) as u32)).is_some()
    }
}

fn tile_center(world: &World, tile: TileId) -> Point {
    let (x, y) = world.terrain().heights().xy(tile).unwrap_or((0, 0));
    Point::new(crate::tile_center_in(x as i32, world.config().tile_size_m), crate::tile_center_in(y as i32, world.config().tile_size_m))
}

impl World {
    /// Altitude du sol (m) en un point, terrassement compris : interpolation
    /// bilinéaire entre les centres de tuiles, relief généré au-delà. **La**
    /// requête de hauteur de la simulation (outils, routes de l'étape 2) ;
    /// le rendu échantillonne la même grille.
    #[must_use]
    pub fn altitude_at(&self, p: Point) -> Fixed {
        let tile = self.config().tile_size_m;
        let terrain = self.terrain();
        if let Some(generator) = self.worldgen() {
            let half = Fixed::from_ratio(tile, 2);
            let max = |n: u32| Fixed::from_int(n as i32 * tile) - half;
            if p.x < half || p.y < half || p.x > max(terrain.width()) || p.y > max(terrain.height()) {
                return Fixed::from_ratio(generator.altitude_cm(cm(p.x), cm(p.y)), 100);
            }
        }
        terrain.altitude_at(p, tile)
    }

    /// Tuile dont le relief ne peut pas être modifié (bord, bâtiment).
    #[must_use]
    pub fn terrain_locked(&self, tile: TileId) -> bool {
        !self.heights_unlocked(&[HeightChange { tile, before: 0, after: 0 }])
    }

    /// Aucune de ces tuiles n'est verrouillée.
    pub(crate) fn heights_unlocked(&self, list: &[HeightChange]) -> bool {
        let heights = self.terrain().heights();
        let at: Vec<(i64, i64)> = list.iter().filter_map(|c| heights.xy(c.tile)).map(|(x, y)| (i64::from(x), i64::from(y))).collect();
        let window = at.iter().fold([i64::MAX, i64::MAX, i64::MIN, i64::MIN], |b, p| [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)]);
        let locks = Locks::new(self, window);
        at.iter().all(|(x, y)| !locks.is_locked(*x, *y))
    }

    /// Ne garde que les changements des tuiles libres.
    pub(crate) fn retain_unlocked(&self, list: &mut Vec<HeightChange>) {
        let heights = self.terrain().heights();
        let at = |tile| heights.xy(tile).map_or((0, 0), |(x, y)| (i64::from(x), i64::from(y)));
        let window =
            list.iter().map(|c| at(c.tile)).fold([i64::MAX, i64::MAX, i64::MIN, i64::MIN], |b, p| [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)]);
        let locks = Locks::new(self, window);
        list.retain(|c| {
            let (x, y) = at(c.tile);
            !locks.is_locked(x, y)
        });
    }

    /// Ce que changerait un geste, sans l'appliquer.
    #[must_use]
    pub fn plan_terrain(&self, stroke: &TerrainStroke) -> TerrainPlan {
        let mut plan = TerrainPlan::default();
        let terrain = self.terrain();
        let (w, h) = (i64::from(terrain.width()), i64::from(terrain.height()));
        let size_m = self.config().tile_size_m;
        let size = i64::from(size_m) * 100;
        let radius = i64::from(stroke.radius_m.clamp(8, BRUSH_RADII_M[3])) * 100;
        let r2 = radius * radius;
        let force = usize::from(stroke.strength).min(STRENGTHS - 1);
        // Points hors carte : ramenés au bord (et jamais de débordement).
        let bound = |v: Fixed, n: i64| cm(v.clamp(Fixed::ZERO, Fixed::from_int((n * i64::from(size_m)) as i32)));
        let points: Vec<[i64; 2]> = stroke.points.iter().take(MAX_STROKE_POINTS).map(|p| [bound(p.x, w), bound(p.y, h)]).collect();
        let (Some(first), Some(last)) = (points.first().copied(), points.last().copied()) else { return plan };

        // Fenêtre de tuiles touchées, avec une tuile de marge (voisines).
        let range = |k: usize, n: i64| {
            let (lo, hi) = points.iter().fold((i64::MAX, i64::MIN), |(lo, hi), p| (lo.min(p[k]), hi.max(p[k])));
            (((lo - radius) / size - 1).clamp(0, n - 1), ((hi + radius) / size + 1).clamp(0, n - 1))
        };
        let ((x0, x1), (y0, y1)) = (range(0, w), range(1, h));
        let width = x1 - x0 + 1;
        let index = |x: i64, y: i64| ((y - y0) * width + (x - x0)) as usize;
        let before: Vec<i32> =
            (y0..=y1).flat_map(|y| (x0..=x1).map(move |x| (x, y))).map(|(x, y)| terrain.heights().get_xy(x as u32, y as u32).copied().unwrap_or(0)).collect();
        let locks = Locks::new(self, [x0, y0, x1, y1]);
        let locked: Vec<bool> = (y0..=y1).flat_map(|y| (x0..=x1).map(move |x| (x, y))).map(|(x, y)| locks.is_locked(x, y)).collect();
        let mut after = before.clone();
        let mut hit = vec![false; before.len()];
        let set = |after: &mut Vec<i32>, hit: &mut Vec<bool>, k: usize, value: i64| {
            hit[k] = true;
            if !locked[k] {
                // Une altitude déjà hors bornes n'est pas ramenée de force.
                let lo = i64::from(MIN_ALTITUDE_CM.min(before[k]));
                let hi = i64::from(MAX_ALTITUDE_CM.max(before[k]));
                after[k] = value.clamp(lo, hi) as i32;
            }
        };
        let target = |p: [i64; 2]| {
            let fixed = |v: i64| Fixed::from_raw(v * ONE_RAW / 100);
            cm(terrain.altitude_at(Point::new(fixed(p[0]), fixed(p[1])), size_m))
        };

        if stroke.kind == BrushKind::Slope {
            let (dx, dy) = (last[0] - first[0], last[1] - first[1]);
            let len2 = dx * dx + dy * dy;
            if len2 > 0 {
                let len = cm_sqrt(len2);
                let from = target(first);
                let most = len * i64::from(SLOPE_MAX_PERCENT[force]) / 100;
                let rise = (target(last) - from).clamp(-most, most);
                plan.grade_permille = (rise * 1_000 / len.max(1)) as i32;
                for y in y0..=y1 {
                    for x in x0..=x1 {
                        let (px, py) = (x * size + size / 2 - first[0], y * size + size / 2 - first[1]);
                        let along = (px * dx + py * dy).clamp(0, len2);
                        let (qx, qy) = (px - div_round(dx, along, len2), py - div_round(dy, along, len2));
                        let k = weight(qx * qx + qy * qy, r2, true);
                        if k > 0 {
                            let ramp = from + div_round(rise, along, len2);
                            let i = index(x, y);
                            let delta = ((ramp - i64::from(before[i])) * k) >> crate::fixed::FRAC_BITS;
                            set(&mut after, &mut hit, i, i64::from(before[i]) + delta);
                        }
                    }
                }
            }
        } else {
            let level = target(first);
            for p in &points {
                // Tout le passage lit le relief d'avant ce passage.
                let mut dab: Vec<(usize, i64)> = Vec::new();
                let near = |v: i64, lo: i64, hi: i64| (((v - radius) / size - 1).clamp(lo, hi), ((v + radius) / size + 1).clamp(lo, hi));
                let ((ax, bx), (ay, by)) = (near(p[0], x0, x1), near(p[1], y0, y1));
                for y in ay..=by {
                    for x in ax..=bx {
                        let (dx, dy) = (x * size + size / 2 - p[0], y * size + size / 2 - p[1]);
                        let k = weight(dx * dx + dy * dy, r2, stroke.kind == BrushKind::Level);
                        if k == 0 {
                            continue;
                        }
                        let i = index(x, y);
                        let here = i64::from(after[i]);
                        let part = |delta: i64, share: i64| {
                            let step = (((delta * k) >> crate::fixed::FRAC_BITS) * share) / ONE_RAW;
                            // Les derniers centimètres ne restent pas en plan.
                            if step == 0 && k > ONE_RAW / 2 { delta.signum() } else { step }
                        };
                        let next = match stroke.kind {
                            BrushKind::Raise => here + ((RAISE_CM[force] * k) >> crate::fixed::FRAC_BITS),
                            BrushKind::Lower => here - ((RAISE_CM[force] * k) >> crate::fixed::FRAC_BITS),
                            BrushKind::Level => here + part(level - here, LEVEL_Q16[force]),
                            BrushKind::Smooth | BrushKind::Slope => {
                                let mut sum = 0;
                                for ny in y - 1..=y + 1 {
                                    for nx in x - 1..=x + 1 {
                                        let inside = (x0..=x1).contains(&nx) && (y0..=y1).contains(&ny);
                                        sum += if inside { i64::from(after[index(nx, ny)]) } else { here };
                                    }
                                }
                                let mean = sum.div_euclid(9);
                                here + (((mean - here) * k) >> crate::fixed::FRAC_BITS) * SMOOTH_Q16[force] / ONE_RAW
                            }
                        };
                        dab.push((i, next));
                    }
                }
                for (i, next) in dab {
                    set(&mut after, &mut hit, i, next);
                }
            }
        }

        let mut moved = 0i64;
        for y in y0..=y1 {
            for x in x0..=x1 {
                let i = index(x, y);
                let tile = TileId::new((y * w + x) as u32);
                if hit[i] && locked[i] {
                    plan.locked.push(tile);
                } else if after[i] != before[i] {
                    moved += i64::from((after[i] - before[i]).abs());
                    plan.changes.push(HeightChange { tile, before: before[i], after: after[i] });
                }
            }
        }
        plan.volume_m3 = moved * i64::from(size_m) * i64::from(size_m) / 100;
        plan.cost_cents = plan.volume_m3 * self.config().budget.terraform_cents_per_m3;
        plan
    }

    /// Le geste est-il applicable tel quel ?
    ///
    /// # Errors
    /// Rien à changer, tout verrouillé, ou pas assez d'argent.
    pub fn check_terrain(&self, plan: &TerrainPlan) -> Result<(), TerraformError> {
        if plan.changes.is_empty() {
            return Err(if plan.locked.is_empty() { TerraformError::NoEffect } else { TerraformError::Locked });
        }
        if plan.cost_cents > self.treasury().funds_cents {
            return Err(TerraformError::InsufficientFunds);
        }
        Ok(())
    }
}

/// `a · num / den` sans débordement.
fn div_round(a: i64, num: i64, den: i64) -> i64 {
    (i128::from(a) * i128::from(num) / i128::from(den)) as i64
}

/// Racine carrée entière (longueurs en cm).
fn cm_sqrt(n: i64) -> i64 {
    let mut x = n.max(0);
    if x < 2 {
        return x;
    }
    let mut y = (x + 1) / 2;
    while y < x {
        x = y;
        y = (x + n / x) / 2;
    }
    x
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{Command, CommandError, Rect};
    use crate::road::RoadSpec;
    use crate::terrain::Terrain;
    use crate::world::{SimConfig, SimEvent};
    use crate::worldgen::WorldGenParams;

    fn at(x: i32, y: i32) -> Point {
        Point::new(Fixed::from_int(x), Fixed::from_int(y))
    }

    fn stroke(kind: BrushKind, points: Vec<Point>) -> TerrainStroke {
        TerrainStroke { kind, radius_m: 32, strength: 1, points }
    }

    fn world() -> World {
        World::new(SimConfig::default(), 7, Terrain::flat(64, 64))
    }

    fn apply(world: &mut World, s: TerrainStroke) -> Vec<SimEvent> {
        world.queue(Command::Terraform { stroke: s });
        world.tick().events
    }

    fn height(world: &World, x: u32, y: u32) -> i32 {
        *world.terrain().heights().get_xy(x, y).unwrap()
    }

    #[test]
    fn raise_and_lower_are_bells_and_cost_money() {
        let mut w = world();
        let funds = w.treasury().funds_cents;
        let plan = w.plan_terrain(&stroke(BrushKind::Raise, vec![at(256, 256); 8]));
        assert_eq!(w.terrain(), &Terrain::flat(64, 64), "l'aperçu ne change rien");
        assert!(plan.cost_cents > 0 && plan.volume_m3 > 0);
        apply(&mut w, stroke(BrushKind::Raise, vec![at(256, 256); 8]));
        assert!(plan.changes.iter().all(|c| w.terrain().altitude_cm(c.tile) == Some(c.after)), "l'aperçu est ce qui est appliqué");
        assert_eq!(w.treasury().funds_cents, funds - plan.cost_cents);
        assert!(height(&w, 32, 32) > height(&w, 34, 32) && height(&w, 34, 32) > 500);
        assert_eq!(height(&w, 40, 32), 500, "hors du pinceau");
        apply(&mut w, stroke(BrushKind::Lower, vec![at(256, 256); 8]));
        assert!((height(&w, 32, 32) - 500).abs() <= 1);
    }

    #[test]
    fn level_and_smooth_flatten() {
        let mut w = world();
        apply(&mut w, stroke(BrushKind::Raise, vec![at(256, 256); 20]));
        let rough = |w: &World| (28..36).map(|x| (height(w, x, 32) - height(w, x + 1, 32)).abs()).sum::<i32>();
        let peak = rough(&w);
        apply(&mut w, stroke(BrushKind::Smooth, vec![at(256, 256); 12]));
        assert!(rough(&w) < peak);
        // Niveler depuis la plaine : la butte revient à 5 m.
        let path: Vec<Point> = std::iter::once(at(200, 256)).chain((0..120).map(|_| at(256, 256))).collect();
        apply(&mut w, stroke(BrushKind::Level, path));
        assert_eq!(height(&w, 32, 32), 500);
    }

    #[test]
    fn slope_is_a_straight_ramp_with_a_bounded_grade() {
        let mut heights = vec![500; 64 * 64];
        for y in 0..64 {
            for x in 40..64 {
                heights[y * 64 + x] = 1_300;
            }
        }
        let mut w = World::new(SimConfig::default(), 7, Terrain::from_heights(64, 64, heights).unwrap());
        let s = stroke(BrushKind::Slope, vec![at(196, 260), at(356, 260)]);
        let plan = w.plan_terrain(&s);
        assert!((48..=52).contains(&plan.grade_permille), "8 m sur 160 m : {}", plan.grade_permille);
        apply(&mut w, s);
        let steps: Vec<i32> = (25..43).map(|x| height(&w, x + 1, 32) - height(&w, x, 32)).collect();
        assert!(steps.iter().all(|d| (37..=43).contains(d)), "{steps:?}");
        // Trop raide : la rampe s'arrête à la pente maximale.
        let steep = TerrainStroke { strength: 0, ..stroke(BrushKind::Slope, vec![at(300, 100), at(340, 100)]) };
        assert_eq!(w.plan_terrain(&steep).grade_permille, i32::from(SLOPE_MAX_PERCENT[0]) * 10);
    }

    #[test]
    fn map_edge_is_locked_and_seamless() {
        let mut w = World::generated(SimConfig::default(), 1, WorldGenParams { river: None, ..WorldGenParams::default() }, 64, 64);
        let natural = w.terrain().clone();
        let events = apply(&mut w, TerrainStroke { radius_m: 88, ..stroke(BrushKind::Raise, vec![at(0, 250); 10]) });
        assert!(!events.iter().any(|e| matches!(e, SimEvent::CommandRejected { .. })));
        for y in 0..64u32 {
            for x in 0..64u32 {
                if x.min(y).min(63 - x).min(63 - y) < EDGE_LOCK_TILES {
                    assert_eq!(natural.heights().get_xy(x, y), w.terrain().heights().get_xy(x, y));
                }
            }
        }
        assert_ne!(&natural, w.terrain());
        // Continuité de la requête au passage du décor.
        for z in (8..500).step_by(7) {
            let inside = w.altitude_at(Point::new(Fixed::from_ratio(41, 10), Fixed::from_int(z)));
            let outside = w.altitude_at(Point::new(Fixed::from_ratio(39, 10), Fixed::from_int(z)));
            assert!((inside - outside).abs() < Fixed::ONE, "couture en z = {z}");
        }
        assert!(
            apply(&mut w, TerrainStroke { radius_m: 16, ..stroke(BrushKind::Raise, vec![at(4, 4)]) })
                .contains(&SimEvent::CommandRejected { error: CommandError::Terraform(TerraformError::Locked) })
        );
    }

    /// Petite rue habitée.
    fn town() -> World {
        // L'eau n'est pas le sujet ici.
        let config =
            SimConfig { road_construction: false, building_construction: false, road_access_radius_tiles: 3, water_required: false, ..SimConfig::default() };
        let mut w = World::new(config, 7, Terrain::flat(64, 64));
        w.queue(Command::BuildRoad { from: at(100, 256), to: at(480, 256), spec: RoadSpec::TWO_WAY });
        w.queue(Command::BuildService { kind: crate::ServiceKind::SmallCoalPlant, at: at(445, 226) });
        w.queue(Command::ZoneRect { rect: Rect::new(12, 28, 50, 31), zone: crate::zoning::ZoneType::Residential });
        w.queue(Command::ZoneRect { rect: Rect::new(12, 32, 50, 36), zone: crate::zoning::ZoneType::Industrial });
        for _ in 0..3_000 {
            w.tick();
        }
        assert!(w.buildings().live_count() > 5, "{} bâtiments", w.buildings().live_count());
        w
    }

    #[test]
    fn buildings_and_their_street_never_move() {
        let mut w = town();
        let before = w.terrain().clone();
        apply(&mut w, TerrainStroke { radius_m: 88, strength: 2, ..stroke(BrushKind::Raise, (10..45).map(|x| at(x * 10, 256)).collect()) });
        assert_ne!(&before, w.terrain(), "le terrain libre autour bouge");
        let mut checked = 0;
        for (_, b) in w.buildings().iter() {
            let c = tile_center(&w, b.tile);
            for (dx, dy) in [(0, 0), (6, 0), (-6, 0), (0, 6), (0, -6)] {
                let p = Point::new(c.x + Fixed::from_int(dx), c.y + Fixed::from_int(dy));
                assert_eq!(w.altitude_at(p), before.altitude_at(p, 8));
                checked += 1;
            }
        }
        for x in 100..=400 {
            assert_eq!(w.altitude_at(at(x, 256)), Fixed::from_int(5), "axe de la rue");
        }
        assert!(checked > 20);
    }

    #[test]
    fn roads_without_buildings_follow_the_ground() {
        let mut w = world();
        w.queue(Command::BuildRoad { from: at(100, 256), to: at(400, 256), spec: RoadSpec::TWO_WAY });
        w.tick();
        apply(&mut w, stroke(BrushKind::Raise, vec![at(256, 256); 8]));
        assert!(w.altitude_at(at(256, 256)) > Fixed::from_int(6));
    }

    #[test]
    fn money_is_required() {
        let mut w = world();
        let s = TerrainStroke { radius_m: 88, strength: 2, ..stroke(BrushKind::Raise, vec![at(256, 256); 400]) };
        let events = apply(&mut w, s);
        assert!(events.contains(&SimEvent::CommandRejected { error: CommandError::Terraform(TerraformError::InsufficientFunds) }));
        assert_eq!(w.terrain(), &Terrain::flat(64, 64), "un refus ne change rien");
    }

    #[test]
    fn undo_restores_heights_and_money() {
        let mut w = world();
        let funds = w.treasury().funds_cents;
        apply(&mut w, stroke(BrushKind::Raise, vec![at(256, 256); 8]));
        let one = w.terrain().clone();
        apply(&mut w, stroke(BrushKind::Lower, vec![at(280, 256); 5]));
        w.queue(Command::Undo);
        w.tick();
        assert_eq!(w.terrain(), &one);
        w.queue(Command::Undo);
        w.tick();
        assert_eq!(w.terrain(), &Terrain::flat(64, 64));
        assert_eq!(w.treasury().funds_cents, funds);
        w.queue(Command::Undo);
        assert!(w.tick().events.contains(&SimEvent::CommandRejected { error: CommandError::Terraform(TerraformError::NothingToUndo) }));
    }

    #[test]
    fn undo_is_refused_under_new_buildings() {
        let config = SimConfig { road_construction: false, building_construction: false, road_access_radius_tiles: 3, ..SimConfig::default() };
        let mut w = World::new(config, 7, Terrain::flat(64, 64));
        apply(&mut w, TerrainStroke { strength: 0, ..stroke(BrushKind::Raise, vec![at(256, 256); 3]) });
        let raised = w.terrain().clone();
        w.queue(Command::BuildRoad { from: at(100, 256), to: at(400, 256), spec: RoadSpec::TWO_WAY });
        w.queue(Command::ZoneRect { rect: Rect::new(12, 28, 50, 36), zone: crate::zoning::ZoneType::Residential });
        for _ in 0..400 {
            w.tick();
        }
        w.queue(Command::Undo);
        assert!(w.tick().events.contains(&SimEvent::CommandRejected { error: CommandError::Terraform(TerraformError::UndoBlocked) }));
        assert_eq!(w.terrain(), &raised);
    }

    #[test]
    fn terraforming_replays_identically() {
        let mut w = town();
        apply(&mut w, stroke(BrushKind::Raise, (10..40).map(|x| at(x * 10, 330)).collect()));
        apply(&mut w, stroke(BrushKind::Slope, vec![at(150, 340), at(300, 380)]));
        w.queue(Command::Undo);
        w.tick();
        let entries = w.journal().to_vec();
        let config = SimConfig { road_construction: false, building_construction: false, road_access_radius_tiles: 3, ..SimConfig::default() };
        let mut replay = World::new(config, 7, Terrain::flat(64, 64));
        let mut next = 0;
        while replay.current_tick() < w.current_tick() {
            while next < entries.len() && entries[next].0 == replay.current_tick().raw() {
                let text = crate::journal::encode(&entries[next].1);
                replay.queue(crate::journal::decode(&text).unwrap());
                next += 1;
            }
            replay.tick();
        }
        assert_eq!(replay.terrain(), w.terrain());
        assert_eq!(replay.treasury(), w.treasury());
    }

    #[test]
    fn terraforming_changes_where_the_city_can_grow() {
        let mut w = world();
        let max = w.config().max_slope_cm;
        let tile = TileId::new(32 * 64 + 34);
        assert!(w.terrain().is_buildable(tile, max));
        apply(&mut w, TerrainStroke { radius_m: 16, strength: 2, ..stroke(BrushKind::Raise, vec![at(276, 260); 30]) });
        assert!(!w.terrain().is_buildable(tile, max), "la pente devient trop forte");
    }

    #[test]
    fn square_root_is_exact_floor() {
        for n in [0i64, 1, 2, 3, 4, 15, 16, 17, 999_999, 1_000_000, 4_194_304_000_001] {
            let r = cm_sqrt(n);
            assert!(r * r <= n && (r + 1) * (r + 1) > n, "{n} → {r}");
        }
    }
}

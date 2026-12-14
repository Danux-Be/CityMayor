//! Bâtiments d'angle : au coin de deux rues, la parcelle du carrefour se
//! réunit à ses voisines sur les deux rues, va jusqu'aux deux trottoirs et
//! porte un modèle à deux façades (`tools/blender/make_corners.py`).
//!
//! [`CornerLayer`] ne dépend que des routes et des parcelles ; les bâtiments
//! présents décident ensuite de la taille du groupe ([`corner_site`]).

use std::collections::{HashMap, HashSet};

use sim_core::{BuildingKind, ConstructionStage, TileId, World};

use crate::nature::ground_altitude_m;
use crate::urban::{CITY_CHUNK_TILES, Lot, RoadIndex, Site, lot_for, neighbour_lot, tile_hash};

/// Vide maximal entre la parcelle et le trottoir de la rue latérale (m).
const MAX_GAP_M: f32 = 10.0;
/// Écart admis, sur le flanc de la parcelle, entre la rue latérale et
/// l'équerre (m).
const MAX_SKEW_M: f32 = 2.6;
/// Parcelles réunies de part et d'autre du coin, au plus.
const MAX_WING: usize = 2;
/// Dénivelé maximal sous un bâtiment d'angle (m).
const MAX_DROP_M: f32 = 3.5;
/// Plus long jardin d'une parcelle ordinaire, depuis son centre (m).
const MAX_GARDEN_M: f32 = 28.5;
/// Étirement admis des modèles d'angle, en largeur et en profondeur.
pub const CORNER_STRETCH: (f32, f32) = (0.8, 1.2);
/// Côté maximal d'un modèle d'angle (cases), et d'une parcelle d'angle (m).
const MAX_CELLS: u32 = 3;
const MAX_SIDE_M: f32 = 28.8;

/// Une parcelle de carrefour et ses voisines réunissables.
#[derive(Clone, Debug, PartialEq)]
struct Corner {
    tile: TileId,
    /// La rue latérale est à droite (+1) ou à gauche (−1).
    side: f32,
    /// Point du trottoir latéral, au droit de la parcelle.
    edge: [f32; 2],
    /// Voisines sur la même rue, puis sur la rue latérale, en s'éloignant.
    along: Vec<TileId>,
    across: Vec<TileId>,
}

/// Coins de toutes les rues ; une parcelle n'appartient qu'à un coin.
#[derive(Clone, Debug, Default)]
pub struct CornerLayer {
    corners: Vec<Corner>,
    by_tile: HashMap<u32, u32>,
    /// Cœurs d'îlot : le jardin d'une parcelle ordinaire s'arrête avant.
    courts: HashSet<u32>,
}

fn plan(p: sim_core::Point) -> [f32; 2] {
    [p.x.to_f32(), p.y.to_f32()]
}

/// Repère (droite, avant) d'une parcelle de la simulation.
struct Frame {
    center: [f32; 2],
    front: [f32; 2],
    right: [f32; 2],
}

impl Frame {
    fn of(lot: &sim_core::Lot) -> Self {
        let front = plan(lot.front);
        Self { center: plan(lot.center), front, right: [-front[1], front[0]] }
    }
    fn at(&self, r: f32, f: f32) -> [f32; 2] {
        [self.center[0] + self.right[0] * r + self.front[0] * f, self.center[1] + self.right[1] * r + self.front[1] * f]
    }
    fn local(&self, p: [f32; 2]) -> [f32; 2] {
        let d = [p[0] - self.center[0], p[1] - self.center[1]];
        [d[0] * self.right[0] + d[1] * self.right[1], d[0] * self.front[0] + d[1] * self.front[1]]
    }
}

/// Distance (m, depuis le centre) du trottoir latéral d'une parcelle, si une
/// rue la borde à peu près d'équerre.
fn side_edge(roads: &RoadIndex, frame: &Frame, half_w: f32, half_d: f32, side: f32) -> Option<f32> {
    let free = |r: f32, f: f32| roads.clearance(frame.at(side * r, f), 2.0) > 0.03;
    let mut edges = [0.0f32; 3];
    for (edge, f) in edges.iter_mut().zip([-half_d + 0.4, 0.0, half_d - 0.4]) {
        let mut lo = half_w - 1.0;
        if !free(lo, f) {
            return None;
        }
        let mut hi = lo;
        while free(hi, f) {
            lo = hi;
            hi += 1.0;
            if hi > half_w + MAX_GAP_M + 1.0 {
                return None;
            }
        }
        for _ in 0..8 {
            let mid = (lo + hi) * 0.5;
            if free(mid, f) { lo = mid } else { hi = mid }
        }
        *edge = lo;
    }
    let (min, max) = edges.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |m, e| (m.0.min(*e), m.1.max(*e)));
    if max - min > MAX_SKEW_M || min > half_w + MAX_GAP_M {
        return None;
    }
    // Une rue qui dessert des parcelles, pas une voie rapide.
    let beyond = frame.at(side * (min + 0.2), 0.0);
    roads.nearest(beyond, 40.0).filter(|n| n.distance - n.reach < 0.1)?;
    Some(min)
}

impl CornerLayer {
    #[must_use]
    pub fn build(world: &World, roads: &RoadIndex) -> Self {
        const BUCKET: f32 = 32.0;
        let lots = world.lots();
        let grid = world.zoning().grid();
        let key = |p: [f32; 2]| ((p[0] / BUCKET).floor() as i32, (p[1] / BUCKET).floor() as i32);
        let mut buckets: HashMap<(i32, i32), Vec<&sim_core::Lot>> = HashMap::new();
        for lot in lots.iter() {
            buckets.entry(key(plan(lot.center))).or_default().push(lot);
        }
        let around = |p: [f32; 2]| {
            let (x, y) = key(p);
            (x - 1..=x + 1).flat_map(move |x| (y - 1..=y + 1).map(move |y| (x, y))).filter_map(|k| buckets.get(&k)).flatten().copied()
        };
        let chunk = |t: TileId| grid.xy(t).map(|(x, y)| (x / CITY_CHUNK_TILES, y / CITY_CHUNK_TILES));
        let mut layer = Self::default();
        let mut found: Vec<(f32, Corner)> = Vec::new();
        for lot in lots.iter() {
            let frame = Frame::of(lot);
            let (hw, hd) = (lot.width.to_f32() * 0.5, lot.depth.to_f32() * 0.5);
            for side in [1.0f32, -1.0] {
                let Some(edge) = side_edge(roads, &frame, hw, hd, side) else { continue };
                // Le coin est à une autre parcelle.
                let crowded = around(frame.center).any(|o| {
                    let [r, f] = frame.local(plan(o.center));
                    o.tile != lot.tile && r * side > hw && r * side < edge && f.abs() < hd + 1.0
                });
                if crowded {
                    continue;
                }
                let near = |t: &TileId| chunk(*t) == chunk(lot.tile);
                let along = (1..=MAX_WING as i64).map_while(|k| neighbour_lot(world, lot, -(side as i64) * k).filter(near)).collect();
                // Rue latérale : parcelles tournées vers elle, en s'éloignant.
                let mut facing: Vec<(f32, &sim_core::Lot)> = around(frame.center)
                    .filter(|o| {
                        let front = plan(o.front);
                        (front[0] * frame.right[0] + front[1] * frame.right[1]) * side > 0.94
                    })
                    .filter_map(|o| {
                        let [r, f] = frame.local(plan(o.center));
                        let aligned = (r * side - (edge - o.depth.to_f32() * 0.5)).abs() < MAX_SKEW_M;
                        (aligned && f < -hd).then_some((f, o))
                    })
                    .collect();
                facing.sort_by(|a, b| b.0.total_cmp(&a.0));
                let mut across: Vec<TileId> = Vec::new();
                let mut reach = -hd;
                for (f, o) in facing {
                    let half = o.width.to_f32() * 0.5;
                    let gap = reach - (f + half);
                    let limit = if across.is_empty() { MAX_GAP_M } else { 0.8 };
                    if across.len() == MAX_WING || !(-3.0..=limit).contains(&gap) || !near(&o.tile) {
                        break;
                    }
                    across.push(o.tile);
                    reach = f - half;
                }
                found.push((edge - hw, Corner { tile: lot.tile, side, edge: frame.at(side * edge, 0.0), along, across }));
            }
        }
        // Le coin revient à la parcelle la plus proche de la rue latérale ; la
        // première de l'autre rue, derrière elle, devient sa voisine.
        found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.tile.raw().cmp(&b.1.tile.raw())));
        let mut taken: HashSet<u32> = HashSet::new();
        for (gap, corner) in found {
            // Une autre parcelle occupe déjà le vide jusqu'à la rue.
            let Some(lot) = lots.at(corner.tile) else { continue };
            let frame = Frame::of(lot);
            let (hw, hd) = (lot.width.to_f32() * 0.5, lot.depth.to_f32() * 0.5);
            let behind = layer.corners.iter().any(|c| {
                lots.at(c.tile).is_some_and(|o| {
                    let [r, f] = frame.local(plan(o.center));
                    r * corner.side > hw && r * corner.side < hw + gap && (-hd - 9.0..hd + 1.0).contains(&f)
                })
            });
            if behind || taken.contains(&corner.tile.raw()) {
                continue;
            }
            taken.insert(corner.tile.raw());
            taken.extend(corner.across.first().map(|t| t.raw()));
            layer.by_tile.insert(corner.tile.raw(), layer.corners.len() as u32);
            layer.corners.push(corner);
        }
        // Voisines disputées : au coin le plus proche, puis au premier.
        for ring in 0..MAX_WING {
            for k in 0..layer.corners.len() {
                for wing in 0..2 {
                    let corner = &mut layer.corners[k];
                    let list = if wing == 0 { &mut corner.along } else { &mut corner.across };
                    let Some(tile) = list.get(ring).copied() else { continue };
                    if let std::collections::hash_map::Entry::Vacant(slot) = layer.by_tile.entry(tile.raw()) {
                        slot.insert(k as u32);
                    } else {
                        list.truncate(ring);
                    }
                }
            }
        }
        let size = world.config().tile_size_m as f32;
        for corner in &layer.corners {
            let (Some(last), Some(far), Some(lot)) = (corner.along.last(), corner.across.last(), lots.at(corner.tile)) else { continue };
            let (Some(last), Some(far)) = (lots.at(*last), lots.at(*far)) else { continue };
            let frame = Frame::of(lot);
            let outer = frame.local(corner.edge)[0] * corner.side;
            let inner = frame.local(plan(last.center))[0] * corner.side - last.width.to_f32() * 0.5;
            let rear = frame.local(plan(far.center))[1] - far.width.to_f32() * 0.5;
            let (nr, nf) = (((outer - inner) / 2.0) as i32, (-rear / 2.0) as i32);
            for i in 0..=nr {
                for j in 0..=nf {
                    let p = frame.at(corner.side * (inner + i as f32 * 2.0), rear + j as f32 * 2.0);
                    let tile = grid.tile_at((p[0].max(0.0) / size) as u32, (p[1].max(0.0) / size) as u32);
                    layer.courts.extend(tile.filter(|t| lots.at(*t).is_none()).map(TileId::raw));
                }
            }
        }
        layer
    }

    /// Tuile réservée aux bâtiments d'angle.
    pub(crate) fn is_court(&self, tile: TileId) -> bool {
        self.courts.contains(&tile.raw())
    }

    fn owner(&self, tile: TileId) -> Option<&Corner> {
        self.by_tile.get(&tile.raw()).map(|i| &self.corners[*i as usize])
    }
}

/// Cases d'un modèle d'angle qui remplit `length` mètres.
fn cells_for(length: f32) -> u32 {
    ((length / (crate::catalog::CELL_M * CORNER_STRETCH.0)) as u32).min(MAX_CELLS)
}

/// Tailles essayées, la préférée d'abord : voisines sur la rue, sur la rue
/// latérale.
fn sizes(tile: TileId) -> Vec<(usize, usize)> {
    let preferred = match tile_hash(tile, 0xA961) % 100 {
        0..=39 => (1, 1),
        40..=54 => (2, 1),
        55..=69 => (1, 2),
        70..=82 => (2, 2),
        83..=90 => (1, 0),
        91..=95 => (0, 1),
        _ => (0, 0),
    };
    let mut list = vec![preferred];
    list.extend([(1, 1), (2, 1), (1, 2), (1, 0), (0, 1), (2, 0), (0, 0)].into_iter().filter(|s| *s != preferred));
    list
}

/// Bâtiment d'angle qui couvre `tile`, s'il y en a un.
#[must_use]
pub fn corner_site(world: &World, roads: &RoadIndex, tile: TileId) -> Option<Site> {
    let corner = roads.corners(world).owner(tile)?;
    let kind = world.buildings().get(world.buildings().at(corner.tile)?)?.kind;
    if kind == BuildingKind::Factory {
        return None;
    }
    let site = sizes(corner.tile).into_iter().find_map(|(a, b)| {
        let (along, across) = (corner.along.get(..a)?, corner.across.get(..b)?);
        joined(world, roads, corner, along, across)
    })?;
    site.tiles.contains(&tile).then_some(site)
}

/// Bâtiments d'angle de la ville, un par coin.
#[must_use]
pub fn corner_sites(world: &World, roads: &RoadIndex) -> Vec<Site> {
    roads.corners(world).corners.iter().filter_map(|c| corner_site(world, roads, c.tile)).collect()
}

fn joined(world: &World, roads: &RoadIndex, corner: &Corner, along: &[TileId], across: &[TileId]) -> Option<Site> {
    let building = |t: &TileId| world.buildings().get(world.buildings().at(*t)?);
    let tiles: Vec<TileId> = std::iter::once(corner.tile).chain(along.iter().copied()).chain(across.iter().copied()).collect();
    let members = tiles.iter().map(building).collect::<Option<Vec<_>>>()?;
    let kind = members[0].kind;
    // Mêmes règles que les parcelles réunies d'une rue : un seul usage, et
    // des chantiers qui se sont chevauchés.
    let together = members.iter().map(|b| b.started_at).max() <= members.iter().map(|b| b.ready_at).min();
    if !together || members.iter().any(|b| b.kind != kind) {
        return None;
    }
    let first = lot_for(world, roads, corner.tile)?;
    let local = |p: [f32; 2]| {
        let d = [p[0] - first.center[0], p[1] - first.center[1]];
        [d[0] * first.right[0] + d[1] * first.right[1], d[0] * first.front[0] + d[1] * first.front[1]]
    };
    let side = corner.side;
    let outer = local(corner.edge)[0] * side;
    let (mut inner, mut ahead, mut rear) = (-first.half_width, first.ahead, -first.back);
    for t in along {
        let lot = lot_for(world, roads, *t)?;
        let [r, f] = local(lot.center);
        inner = inner.min(r * side - lot.half_width);
        ahead = ahead.min(f + lot.ahead);
        rear = rear.max(f - lot.back);
    }
    if !across.is_empty() {
        rear = f32::INFINITY;
        for t in across {
            let lot = lot_for(world, roads, *t)?;
            rear = rear.min(local(lot.center)[1] - lot.half_width);
        }
    }
    // Pas au-delà des parcelles de la rue latérale laissées à d'autres.
    let grid = world.zoning().grid();
    let size = world.config().tile_size_m as f32;
    let steps = (((ahead - rear).min(MAX_SIDE_M) / 4.0).ceil() as i32, ((outer - inner) / 4.0).ceil() as i32);
    for i in 0..=steps.0 {
        for j in 0..=steps.1 {
            let p = first.at(side * (inner + (outer - inner) * j as f32 / steps.1 as f32), ahead - 4.0 * i as f32);
            let tile = grid.tile_at((p[0].max(0.0) / size) as u32, (p[1].max(0.0) / size) as u32)?;
            let Some(other) = world.lots().at(tile).filter(|o| !tiles.contains(&o.tile)) else { continue };
            let [r, f] = local(plan(other.center));
            if r * side > inner && r * side < outer && f < 0.0 {
                rear = rear.max(f + other.width.to_f32() * 0.5 + 0.1);
            }
        }
    }
    let rear = rear.max(ahead - MAX_SIDE_M);
    let (width, depth) = (outer - inner, ahead - rear);
    let (cells, rows) = (cells_for(width), cells_for(depth));
    if cells == 0 || rows == 0 {
        return None;
    }
    let center = first.at(side * (outer + inner) * 0.5, (ahead + rear) * 0.5);
    let lot = Lot { center, half_width: width * 0.5, ahead: depth * 0.5, back: depth * 0.5, cells, rows, corner: side, ..first };
    if !is_free(world, roads, &lot, &tiles) {
        return None;
    }
    // La façade principale est sur la rue la plus longue.
    let lot = if rows > cells {
        let front = [lot.right[0] * side, lot.right[1] * side];
        Lot {
            front,
            right: [-front[1], front[0]],
            half_width: depth * 0.5,
            ahead: width * 0.5,
            back: width * 0.5,
            cells: rows,
            rows: cells,
            corner: -side,
            ..lot
        }
    } else {
        lot
    };
    let capacity = members.iter().map(|b| world.building_density(b)).sum::<u32>() / members.len() as u32;
    // Le bon niveau de richesse, quitte à prendre une taille plus petite.
    crate::catalog::design_for(&lot, kind, capacity).filter(|d| d.levels[lot.wealth.min(2) as usize])?;
    let now = world.current_tick();
    let latest = members.iter().min_by_key(|b| b.construction_progress(now))?;
    let (stage, within) = if members.iter().all(|b| b.complete) {
        (ConstructionStage::Complete, 1.0)
    } else {
        let (stage, within) = latest.stage(now);
        (if stage == ConstructionStage::Complete { ConstructionStage::Finishing } else { stage }, within.to_f32())
    };
    Some(Site { lot, tiles, kind, capacity, stage, within })
}

/// Le rectangle est à sec, peu pentu, hors des routes, des services et des
/// parcelles des autres.
fn is_free(world: &World, roads: &RoadIndex, lot: &Lot, members: &[TileId]) -> bool {
    let grid = world.zoning().grid();
    let size = world.config().tile_size_m as f32;
    let (mut low, mut high) = (f32::INFINITY, f32::NEG_INFINITY);
    let (nx, ny) = ((lot.half_width * 2.0 / 2.0).ceil() as i32, (lot.depth() / 2.0).ceil() as i32);
    for i in 0..=nx {
        for j in 0..=ny {
            let p = lot.at(lot.half_width * (2.0 * i as f32 / nx as f32 - 1.0), -lot.back + lot.depth() * j as f32 / ny as f32);
            if p[0] < 0.0 || p[1] < 0.0 || roads.clearance(p, 2.0) < -0.1 {
                return false;
            }
            let Some(tile) = grid.tile_at((p[0] / size) as u32, (p[1] / size) as u32) else { return false };
            if world.terrain().water_level_cm(tile).is_some() || world.service_tile(tile) {
                return false;
            }
            let y = ground_altitude_m(world, p[0], p[1]);
            (low, high) = (low.min(y), high.max(y));
        }
    }
    if high - low > MAX_DROP_M {
        return false;
    }
    let reach = lot.half_width + lot.depth() * 0.5 + MAX_GARDEN_M.max(size);
    let range = |c: f32| ((c - reach).max(0.0) / size) as u32..=((c + reach) / size) as u32;
    range(lot.center[1]).all(|y| {
        range(lot.center[0]).all(|x| {
            let Some(tile) = grid.tile_at(x, y).filter(|t| !members.contains(t)) else { return true };
            // Ni sur le jardin d'un voisin.
            if let (Some(plot), true) = (world.lots().at(tile), world.buildings().at(tile).is_some()) {
                let hits = |c: [f32; 2], front: [f32; 2], half: f32, ahead: f32, back: f32| {
                    let steps = (((ahead + back) / 2.0).ceil() as i32).max(1);
                    (0..=steps).any(|k| {
                        let f = -back + 0.3 + (ahead + back - 0.6) * k as f32 / steps as f32;
                        // Bords compris : une parcelle peut faire 30 m de large.
                        let columns = ((half / 2.0).ceil() as i32).max(2);
                        (0..=columns).any(|i| {
                            let r = (half - 0.4) * (2.0 * i as f32 / columns as f32 - 1.0);
                            let d = [c[0] - lot.center[0], c[1] - lot.center[1]];
                            let d = [d[0] - front[1] * r + front[0] * f, d[1] + front[0] * r + front[1] * f];
                            let (x, y) = (d[0] * lot.right[0] + d[1] * lot.right[1], d[0] * lot.front[0] + d[1] * lot.front[1]);
                            x.abs() < lot.half_width && y.abs() < lot.ahead
                        })
                    })
                };
                // D'abord le plus long jardin possible : calcul immédiat.
                let possible = hits(plan(plot.center), plan(plot.front), plot.width.to_f32() * 0.5, 4.5, MAX_GARDEN_M);
                if possible && lot_for(world, roads, tile).is_some_and(|o| hits(o.center, o.front, o.half_width, o.ahead, o.back)) {
                    return false;
                }
            }
            let center = match world.lots().at(tile) {
                Some(other) => plan(other.center),
                None if world.buildings().at(tile).is_some() => [(x as f32 + 0.5) * size, (y as f32 + 0.5) * size],
                None => return true,
            };
            let d = [center[0] - lot.center[0], center[1] - lot.center[1]];
            let (r, f) = (d[0] * lot.right[0] + d[1] * lot.right[1], d[0] * lot.front[0] + d[1] * lot.front[1]);
            r.abs() > lot.half_width + 2.5 || f < -lot.back - 2.5 || f > lot.ahead + 2.5
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene;

    fn city() -> (World, RoadIndex) {
        let mut world = scene::corner_district();
        for _ in 0..4_000 {
            world.tick();
        }
        let roads = RoadIndex::new(&scene::roads(&world));
        (world, roads)
    }

    #[test]
    fn corner_buildings_reach_both_sidewalks() {
        let (world, roads) = city();
        let mut sites: Vec<Site> = Vec::new();
        for (_, b) in world.buildings().iter() {
            let Some(site) = corner_site(&world, &roads, b.tile) else { continue };
            // Chaque membre voit le même bâtiment.
            for t in &site.tiles {
                assert_eq!(corner_site(&world, &roads, *t).as_ref(), Some(&site));
            }
            if site.tiles[0] == b.tile {
                sites.push(site);
            }
        }
        assert!(sites.len() >= 70, "{} angles", sites.len());
        assert!(sites.iter().any(|s| s.lot.corner > 0.0) && sites.iter().any(|s| s.lot.corner < 0.0));
        assert!(sites.iter().any(|s| s.tiles.len() >= 3));
        for s in &sites {
            let lot = &s.lot;
            let edge = lot.half_width * lot.corner;
            for p in [lot.at(0.0, lot.ahead), lot.at(edge, 0.0)] {
                let c = roads.clearance(p, 30.0);
                assert!((-0.2..0.8).contains(&c), "{:?} : trottoir à {c} m", s.tiles);
            }
        }
        // Aucun bâtiment ne déborde sur un angle.
        for (_, b) in world.buildings().iter() {
            let Some(site) = crate::urban::site_for(&world, &roads, b.tile) else { continue };
            for s in sites.iter().filter(|s| !s.tiles.contains(&b.tile)) {
                for (r, f) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0), (0.0, 0.0)] {
                    let half = site.lot.depth() * 0.5;
                    let p = site.lot.at(r * (site.lot.half_width - 0.6), (site.lot.ahead - site.lot.back) * 0.5 + f * (half - 0.6));
                    let d = [p[0] - s.lot.center[0], p[1] - s.lot.center[1]];
                    let (x, y) = (d[0] * s.lot.right[0] + d[1] * s.lot.right[1], d[0] * s.lot.front[0] + d[1] * s.lot.front[1]);
                    assert!(x.abs() > s.lot.half_width || y.abs() > s.lot.ahead, "{:?} mord sur {:?} ({x:.1}, {y:.1})", site.tiles, s.tiles);
                }
            }
        }
    }
}

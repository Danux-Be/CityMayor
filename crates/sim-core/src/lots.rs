//! Parcelles alignées sur les routes.
//!
//! Le zonage reste peint sur la grille de tuiles, mais les bâtiments ne
//! poussent plus « une par tuile » : chaque côté de chaque route est découpé
//! en parcelles de [`LOT_FRONTAGE_M`] de façade sur [`LOT_ROWS`] rangs de
//! [`LOT_DEPTH_M`], orientées comme la route (y compris dans les courbes).
//! Une parcelle est rattachée à la tuile qui contient son centre : c'est
//! cette tuile qui porte zone, desserte, valeur foncière et bâtiment. Une
//! tuile porte au plus une parcelle.
//!
//! Les parcelles qui empiètent sur une route (la leur ou une voisine) ou
//! sur une parcelle déjà retenue sont écartées. L'ordre de construction
//! (segments par identifiant, puis abscisse, côté, rang) est déterministe.
//!
//! Tout est en virgule fixe : la couche se reconstruit à l'identique au
//! rechargement d'une partie.
//!
//! # Parcelles variables (règles 26)
//! [`LotLayer::subdivide`] part du zonage : le rang de façade est coupé en
//! parcelles d'une à quatre cases ([`partitions`]), puis chaque parcelle
//! gagne du fond ([`Lot::yard`]), toutes en même temps, jusqu'à toucher une
//! voisine, une route ou le bord de la zone. Deux rues dos à dos se partagent
//! donc l'îlot. Une parcelle bâtie est reprise telle quelle.

use std::collections::HashMap;

use crate::fixed::Fixed;
use crate::ids::{SegmentId, TileId};
use crate::road::{Point, RoadClass, RoadNetwork};
use crate::service::Plot;
use crate::zoning::{ZONE_CELLS_PER_SIDE, ZoneType, Zoning};

/// Façade d'une parcelle (m, approximative : ajustée pour remplir le côté).
pub const LOT_FRONTAGE_M: i32 = 8;
/// Profondeur d'un rang de parcelles (m).
pub const LOT_DEPTH_M: i32 = 8;
/// Rangs de parcelles de chaque côté d'une route : un seul, en bord de
/// route. Un zonage plus profond agrandit la parcelle (jardin, bâtiment
/// plus profond), il ne crée pas de rang sans accès à la rue.
pub const LOT_ROWS: i32 = 1;
/// Recul aux bouts d'un segment qui aboutit à un carrefour (m) : l'angle
/// appartient au bras voisin.
const JUNCTION_MARGIN_M: i32 = 3;
/// Recul au bout d'une impasse (m).
const DEAD_END_MARGIN_M: i32 = 3;
/// Fond le plus long derrière le rang de façade (m).
pub const MAX_YARD_M: i32 = 24;
/// Le fond grandit par pas (m).
const YARD_STEP_M: i32 = 2;
/// Retrait des points qui occupent une parcelle (m) : deux voisines mitoyennes
/// ne se gênent jamais, un chevauchement de moins de 3 m est toléré (l'arrière
/// des parcelles se resserre à l'intérieur d'une courbe).
const CLAIM_INSET: (i32, i32) = (3, 2);
/// Cosinus de l'écart de cap admis entre les bouts d'une façade de plusieurs
/// cases (millièmes) : au-delà, la rue tourne trop pour un seul bâtiment.
const STRAIGHT_PERMILLE: u16 = 997;
/// Segment d'une parcelle bâtie dont la rue a disparu : il n'existe pas, elle
/// n'est plus desservie.
pub const NO_SEGMENT: SegmentId = SegmentId::new(u32::MAX);

/// Une parcelle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lot {
    /// Route qui la dessert.
    pub segment: SegmentId,
    /// Centre (m).
    pub center: Point,
    /// Direction unitaire vers la route (la façade).
    pub front: Point,
    /// Façade et profondeur (m).
    pub width: Fixed,
    pub depth: Fixed,
    /// Rang depuis la route (0 = en bord de route).
    pub row: u8,
    /// Rang le long de la rue, croissant vers la droite de qui regarde depuis
    /// la parcelle vers la route : `0, 1…` à gauche de la route, `-1, -2…` à
    /// sa droite (les deux côtés ne se confondent pas).
    pub slot: i32,
    /// Tuile porteuse.
    pub tile: TileId,
    /// Façade en cases de [`LOT_FRONTAGE_M`] : la taille du bâtiment.
    pub cells: u8,
    /// Fond derrière les `depth` mètres de façade (m, règles 26).
    pub yard: Fixed,
    /// Zone d'après laquelle elle a été découpée ; `Unzoned` avant les règles
    /// 26, où les parcelles ignorent le zonage.
    pub zone: ZoneType,
}

impl Lot {
    /// Toute la parcelle, fond compris.
    #[must_use]
    pub fn plot(&self) -> Plot {
        let half = self.yard.mul(Fixed::HALF);
        Plot {
            center: Point::new(self.center.x - self.front.x.mul(half), self.center.y - self.front.y.mul(half)),
            front: self.front,
            half_width: self.width.mul(Fixed::HALF),
            half_depth: self.depth.mul(Fixed::HALF) + half,
        }
    }

    /// Les variables des règles 26 la décrivent-elles en entier ?
    #[must_use]
    pub fn is_parcel(&self) -> bool {
        self.zone != ZoneType::Unzoned
    }
}

/// Découpages possibles d'une suite de six cases, par zone.
#[must_use]
pub fn partitions(zone: ZoneType) -> &'static [&'static [u8]] {
    match zone {
        ZoneType::Commercial => &[&[1, 2, 1, 2], &[2, 2, 2], &[1, 1, 1, 1, 2], &[3, 3], &[4, 2], &[1, 1, 1, 3], &[2, 1, 3]],
        ZoneType::Industrial => &[&[2, 2, 2], &[3, 3], &[4, 2], &[1, 2, 3], &[2, 4], &[3, 1, 2]],
        _ => &[&[1, 1, 1, 1, 1, 1], &[2, 2, 2], &[1, 1, 2, 1, 1], &[3, 3], &[2, 1, 1, 2], &[4, 2], &[1, 2, 3]],
    }
}

/// Mélange d'entiers (SplitMix64) : le découpage d'une rue, toujours le même.
fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// Toutes les parcelles, indexées par tuile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LotLayer {
    lots: Vec<Lot>,
    by_tile: HashMap<u32, u32>,
}

/// Échantillons d'un segment : points et abscisses curvilignes cumulées.
struct Sampled {
    points: Vec<Point>,
    arc: Vec<Fixed>,
}

impl Sampled {
    fn new(network: &RoadNetwork, id: SegmentId) -> Option<Self> {
        let seg = network.segment(id)?;
        let points = network.segment_polyline(id, seg.curve.suggested_steps().max(2))?;
        let mut arc = Vec::with_capacity(points.len());
        let mut s = Fixed::ZERO;
        for (i, p) in points.iter().enumerate() {
            if i > 0 {
                s += points[i - 1].distance(*p);
            }
            arc.push(s);
        }
        Some(Self { points, arc })
    }

    fn length(&self) -> Fixed {
        *self.arc.last().unwrap_or(&Fixed::ZERO)
    }

    /// Point et tangente unitaire à l'abscisse `s`.
    fn at(&self, s: Fixed) -> (Point, Point) {
        let n = self.points.len();
        let i = self.arc.partition_point(|a| *a < s).clamp(1, n - 1);
        let (a, b) = (self.points[i - 1], self.points[i]);
        let span = self.arc[i] - self.arc[i - 1];
        let t = if span.is_zero() { Fixed::ZERO } else { (s - self.arc[i - 1]).div(span).clamp01() };
        let len = a.distance(b);
        let dir = if len.is_zero() { Point::new(Fixed::ONE, Fixed::ZERO) } else { Point::new((b.x - a.x).div(len), (b.y - a.y).div(len)) };
        (a.lerp(b, t), dir)
    }
}

/// Distance d'un point à un segment de droite.
pub(crate) fn distance_to_chord(p: Point, a: Point, b: Point) -> Fixed {
    chord_foot(p, a, b).distance(p)
}

/// `distance_to_chord(p, a, b) >= limit`, sans la racine : la racine
/// entière par défaut vérifie `isqrt(v) >= L ⇔ v >= L²` (même résultat).
fn beyond_chord(p: Point, a: Point, b: Point, limit: Fixed) -> bool {
    if limit.raw() <= 0 {
        return true;
    }
    let squared = chord_foot(p, a, b).distance_squared(p).raw();
    (squared.max(0) as u128) << crate::fixed::FRAC_BITS >= (limit.raw() as u128).pow(2)
}

/// Point de la corde `[a, b]` le plus proche de `p`.
fn chord_foot(p: Point, a: Point, b: Point) -> Point {
    let (abx, aby) = (i128::from((b.x - a.x).raw()), i128::from((b.y - a.y).raw()));
    let (apx, apy) = (i128::from((p.x - a.x).raw()), i128::from((p.y - a.y).raw()));
    let len2 = abx * abx + aby * aby;
    let one = i128::from(crate::fixed::ONE_RAW);
    let t = if len2 == 0 { 0 } else { crate::fixed::div_i128((apx * abx + apy * aby) * one, len2).clamp(0, one) };
    a.lerp(b, Fixed::from_raw(t as i64))
}

/// Taille des cases de l'index spatial (m).
const BUCKET_M: i32 = 32;

fn bucket(p: Point) -> (i32, i32) {
    (p.x.floor_to_int().div_euclid(BUCKET_M), p.y.floor_to_int().div_euclid(BUCKET_M))
}

/// Emprises à éviter : routes et autres couloirs, en cordes indexées.
struct Corridors {
    sampled: HashMap<u32, Sampled>,
    degree: HashMap<u32, u32>,
    /// `(a, b, emprise, route)`.
    chords: Vec<(Point, Point, Fixed, Option<SegmentId>)>,
    buckets: HashMap<(i32, i32), Vec<u32>>,
}

impl Corridors {
    fn new(network: &RoadNetwork, obstacles: &[(Point, Point, Fixed)], ids: &[SegmentId]) -> Self {
        // Degré des nœuds (carrefour ou impasse).
        let mut degree: HashMap<u32, u32> = HashMap::new();
        for (_, seg) in network.segments() {
            *degree.entry(seg.a.raw()).or_default() += 1;
            *degree.entry(seg.b.raw()).or_default() += 1;
        }
        let sampled: HashMap<u32, Sampled> = ids.iter().filter_map(|id| Sampled::new(network, *id).map(|s| (id.raw(), s))).collect();
        let mut all = Self { sampled: HashMap::new(), degree, chords: Vec::new(), buckets: HashMap::new() };
        for id in ids {
            let (Some(seg), Some(s)) = (network.segment(*id), sampled.get(&id.raw())) else { continue };
            // Un tunnel ne prend pas de place en surface.
            if network.underground(seg) {
                continue;
            }
            for w in s.points.windows(2) {
                all.add(w[0], w[1], seg.spec.reach_m(), Some(*id));
            }
        }
        for &(a, b, reach) in obstacles {
            all.add(a, b, reach, None);
        }
        all.sampled = sampled;
        all
    }

    fn add(&mut self, a: Point, b: Point, reach: Fixed, id: Option<SegmentId>) {
        let index = self.chords.len() as u32;
        self.chords.push((a, b, reach, id));
        let (b0, b1) = (bucket(a), bucket(b));
        for bx in b0.0.min(b1.0) - 1..=b0.0.max(b1.0) + 1 {
            for by in b0.1.min(b1.1) - 1..=b0.1.max(b1.1) + 1 {
                self.buckets.entry((bx, by)).or_default().push(index);
            }
        }
    }

    /// Le point est-il à plus de `margin` de toute emprise ?
    fn clear(&self, p: Point, margin: Fixed) -> bool {
        self.buckets.get(&bucket(p)).is_none_or(|list| {
            list.iter().all(|&i| {
                let (a, b, reach, _) = self.chords[i as usize];
                let limit = reach + margin;
                // Rejet rapide : la boîte de la corde est déjà assez loin
                // (avec une marge qui couvre les arrondis du calcul exact,
                // le résultat ne change pas).
                let dx = (a.x.min(b.x) - p.x).max(p.x - a.x.max(b.x));
                let dy = (a.y.min(b.y) - p.y).max(p.y - a.y.max(b.y));
                if dx.max(dy) >= limit + Fixed::from_ratio(1, 16) {
                    return true;
                }
                beyond_chord(p, a, b, limit)
            })
        })
    }

    /// Rue dont le trottoir passe au ras de `p`, la plus proche (à distance
    /// égale, la plus ancienne).
    fn street_at(&self, network: &RoadNetwork, p: Point) -> Option<SegmentId> {
        let slack = Fixed::from_ratio(3, 2);
        let list = self.buckets.get(&bucket(p))?;
        let near = list.iter().filter_map(|&i| {
            let (a, b, reach, id) = self.chords[i as usize];
            let id = id.filter(|id| network.segment(*id).is_some_and(|s| network.serves_lots(s)))?;
            let gap = (distance_to_chord(p, a, b) - reach).abs();
            (gap <= slack).then_some((gap, id.raw()))
        });
        near.min().map(|(_, id)| SegmentId::new(id))
    }
}

/// Cellules de 2 m occupées par les parcelles et les services.
struct Claims {
    width: i32,
    height: i32,
    cell_m: i32,
    /// Par tuile, un bit par cellule.
    taken: Vec<u16>,
}

impl Claims {
    fn new(width: u32, height: u32, tile_size_m: i32) -> Self {
        let n = ZONE_CELLS_PER_SIDE as i32;
        Self { width: width as i32 * n, height: height as i32 * n, cell_m: tile_size_m / n, taken: vec![0; (width * height) as usize] }
    }

    /// Tuile et cellule d'un point ; `None` hors de la carte.
    fn locate(&self, p: Point) -> Option<(usize, usize)> {
        let (x, y) = (p.x.floor_to_int().div_euclid(self.cell_m), p.y.floor_to_int().div_euclid(self.cell_m));
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return None;
        }
        let n = ZONE_CELLS_PER_SIDE as i32;
        Some(((y / n * (self.width / n) + x / n) as usize, (y % n * n + x % n) as usize))
    }

    /// Libre ; hors de la carte, rien ne l'est.
    fn free(&self, p: Point) -> bool {
        self.locate(p).is_some_and(|(t, c)| self.taken[t] >> c & 1 == 0)
    }

    fn take(&mut self, p: Point) {
        if let Some((t, c)) = self.locate(p) {
            self.taken[t] |= 1 << c;
        }
    }
}

/// Points qui occupent la bande `from..=to` (m derrière la façade) d'une
/// parcelle, rentrés de [`CLAIM_INSET`] sur les côtés, tous les 2 m au plus.
fn strip_points(lot: &Lot, from: Fixed, to: Fixed) -> impl Iterator<Item = Point> {
    let inset = Fixed::from_ratio(CLAIM_INSET.0, CLAIM_INSET.1);
    let half = (lot.width.mul(Fixed::HALF) - inset).max(Fixed::ZERO);
    let front = lot.depth.mul(Fixed::HALF);
    let steps = |length: Fixed| length.mul(Fixed::HALF).ceil_to_int().max(1);
    let (nx, ny) = (steps(half + half), steps(to - from));
    let (center, f) = (lot.center, lot.front);
    (0..=ny).flat_map(move |j| {
        let back = from + (to - from).mul(Fixed::from_ratio(j, ny)) - front;
        (0..=nx).map(move |i| {
            let r = half.mul(Fixed::from_ratio(2 * i - nx, nx));
            Point::new(center.x - f.y.mul(r) - f.x.mul(back), center.y + f.x.mul(r) - f.y.mul(back))
        })
    })
}

const BLANK: Lot = Lot {
    segment: NO_SEGMENT,
    center: Point { x: Fixed::ZERO, y: Fixed::ZERO },
    front: Point { x: Fixed::ONE, y: Fixed::ZERO },
    width: Fixed::ZERO,
    depth: Fixed::ZERO,
    row: 0,
    slot: 0,
    tile: TileId::new(0),
    cells: 1,
    yard: Fixed::ZERO,
    zone: ZoneType::Unzoned,
};

/// Tuile et cellule de zonage d'un point.
fn claims_cell(p: Point, zoning: &Zoning, tile_size_m: i32) -> Option<(TileId, usize)> {
    let n = ZONE_CELLS_PER_SIDE as i32;
    let cell = tile_size_m / n;
    let (x, y) = (p.x.floor_to_int().div_euclid(cell), p.y.floor_to_int().div_euclid(cell));
    let tile = zoning.grid().tile_at(u32::try_from(x / n).ok().filter(|_| x >= 0)?, u32::try_from(y / n).ok().filter(|_| y >= 0)?)?;
    Some((tile, (y % n * n + x % n) as usize))
}

/// Cases voulues pour la parcelle qui commence à la case `k` d'un côté de
/// rue. Les cases de carrefour restent seules : elles portent les bâtiments
/// d'angle.
fn wanted_cells(id: SegmentId, side: Fixed, k: i32, slots: i32, junctions: (bool, bool), zone_of: impl Fn(i32) -> Option<ZoneType>) -> i32 {
    let last = if junctions.1 { slots - 1 } else { slots };
    if (k == 0 && junctions.0) || k >= last {
        return 1;
    }
    let Some(zone) = zone_of(k) else { return 1 };
    let start = i32::from(junctions.0);
    let (block, mut at) = ((k - start) / BLOCK_SLOTS, (k - start) % BLOCK_SLOTS);
    let seed = mix(u64::from(id.raw()) << 32 | u64::from(side > Fixed::ZERO) << 31 | block as u64);
    let choices = partitions(zone);
    let mut wanted = 1;
    for &cells in choices[(seed % choices.len() as u64) as usize] {
        let cells = i32::from(cells);
        if at < cells {
            // Entamé en route (une parcelle bâtie décale le découpage).
            wanted = cells - at;
            break;
        }
        at -= cells;
    }
    wanted.min(last - k)
}

/// Cases d'un motif de [`partitions`].
const BLOCK_SLOTS: i32 = 6;

impl LotLayer {
    /// Parcelles variables (règles 26) : le rang de façade des rues zonées,
    /// coupé selon [`partitions`], puis le fond de chacune. `kept` : les
    /// parcelles bâties, reprises telles quelles (leur rue suit si elle a été
    /// coupée en deux). Rend aussi les tuiles de celles qu'une route neuve
    /// traverse : leur bâtiment doit disparaître.
    #[must_use]
    pub fn subdivide(
        network: &RoadNetwork,
        obstacles: &[(Point, Point, Fixed)],
        services: &[Plot],
        kept: impl Iterator<Item = Lot>,
        zoning: &Zoning,
        tile_size_m: i32,
    ) -> (Self, Vec<TileId>) {
        let mut ids: Vec<SegmentId> = network.segments().map(|(id, _)| id).collect();
        ids.sort_by_key(|id| id.raw());
        let corridors = Corridors::new(network, obstacles, &ids);
        let mut claims = Claims::new(zoning.width(), zoning.height(), tile_size_m);
        for plot in services {
            let lot =
                Lot { center: plot.center, front: plot.front, width: plot.half_width + plot.half_width, depth: plot.half_depth + plot.half_depth, ..BLANK };
            strip_points(&lot, Fixed::ZERO, lot.depth).for_each(|p| claims.take(p));
        }
        let mut layer = Self::default();
        let inset = Fixed::from_ratio(CLAIM_INSET.0, CLAIM_INSET.1);
        let touch = Fixed::from_ratio(-1, 4);
        let half = Fixed::HALF;
        let mut crossed = Vec::new();
        for mut lot in kept {
            // Une route ou une voie passe désormais sur la façade : le
            // bâtiment tombe. Au fond du jardin, elle ne prend que le fond.
            if !strip_points(&lot, inset, lot.depth - inset).all(|p| corridors.clear(p, -inset)) {
                crossed.push(lot.tile);
                continue;
            }
            while lot.yard > Fixed::ZERO && !strip_points(&lot, lot.depth, lot.depth + lot.yard).all(|p| corridors.clear(p, touch)) {
                lot.yard -= Fixed::from_int(YARD_STEP_M);
            }
            lot.yard = lot.yard.max(Fixed::ZERO);
            let plot = lot.plot();
            lot.segment = corridors.street_at(network, plot.at(Fixed::ZERO, plot.half_depth)).unwrap_or(NO_SEGMENT);
            layer.push(lot, &mut claims, inset);
        }
        let built = layer.lots.len();

        // --- rang de façade
        let grid = zoning.grid();
        let depth = Fixed::from_int(LOT_DEPTH_M);
        // Zone d'un point : sa cellule, si toute la tuile en porte le nom (la
        // croissance et la valeur foncière lisent la tuile).
        let zone_at = |p: Point| -> Option<(TileId, ZoneType)> {
            let (t, c) = claims_cell(p, zoning, tile_size_m)?;
            let zone = zoning.cells(t)?[c];
            (zone != ZoneType::Unzoned && grid.get(t) == Some(&zone)).then_some((t, zone))
        };
        for id in &ids {
            let (Some(seg), Some(sampled)) = (network.segment(*id), corridors.sampled.get(&id.raw())) else { continue };
            if !network.serves_lots(seg) || network.is_ring_segment(*id) {
                continue;
            }
            let junction = |node: crate::ids::NodeId| corridors.degree.get(&node.raw()).copied().unwrap_or(0) >= 2;
            let margin = |node| Fixed::from_int(if junction(node) { JUNCTION_MARGIN_M } else { DEAD_END_MARGIN_M });
            let (m0, m1) = (margin(seg.a), margin(seg.b));
            let usable = sampled.length() - m0 - m1;
            let slots = usable.div(Fixed::from_int(LOT_FRONTAGE_M)).floor_to_int();
            if slots < 1 {
                continue;
            }
            let cell_w = usable.div(Fixed::from_int(slots));
            for side in [Fixed::ONE, -Fixed::ONE] {
                // Parcelle de `cells` cases à partir de la case `k`.
                let parcel = |k: i32, cells: i32, layer: &Self, claims: &Claims| -> Option<Lot> {
                    let at = |q: Fixed| sampled.at(m0 + cell_w.mul(Fixed::from_int(k) + q));
                    let n = Fixed::from_int(cells);
                    let (p, dir) = at(n.mul(half));
                    if cells > 1 {
                        let (d0, d1) = (at(half).1, at(n - half).1);
                        if d0.x.mul(d1.x) + d0.y.mul(d1.y) < Fixed::from_permille(STRAIGHT_PERMILLE) {
                            return None;
                        }
                    }
                    let out = Point::new(-dir.y.mul(side), dir.x.mul(side));
                    let offset = seg.spec.reach_m() + Fixed::from_ratio(1, 20) + depth.mul(half);
                    let center = Point::new(p.x + out.x.mul(offset), p.y + out.y.mul(offset));
                    let (tile, zone) = zone_at(center)?;
                    let lot = Lot {
                        segment: *id,
                        center,
                        front: Point::new(-out.x, -out.y),
                        width: cell_w.mul(n),
                        depth,
                        row: 0,
                        slot: if side > Fixed::ZERO { k } else { -k - cells },
                        tile,
                        cells: cells as u8,
                        yard: Fixed::ZERO,
                        zone,
                    };
                    let plot = lot.plot();
                    // Chaque case est zonée pareil en son milieu.
                    let same = (0..cells).all(|c| {
                        let r = cell_w.mul(Fixed::from_int(c) + half) - plot.half_width;
                        claims_cell(plot.at(r, Fixed::ZERO), zoning, tile_size_m).and_then(|(t, c)| zoning.cells(t).map(|z| z[c])) == Some(zone)
                    });
                    (same
                        && !layer.by_tile.contains_key(&tile.raw())
                        && plot.corners().iter().all(|c| corridors.clear(*c, touch))
                        && strip_points(&lot, inset, depth - inset).all(|p| claims.free(p)))
                    .then_some(lot)
                };
                let mut k = 0;
                while k < slots {
                    let wanted = wanted_cells(*id, side, k, slots, (junction(seg.a), junction(seg.b)), |k| {
                        let (p, dir) = sampled.at(m0 + cell_w.mul(Fixed::from_int(k) + half));
                        let offset = seg.spec.reach_m() + depth.mul(half);
                        zone_at(Point::new(p.x - dir.y.mul(side).mul(offset), p.y + dir.x.mul(side).mul(offset))).map(|(_, z)| z)
                    });
                    // À défaut de la taille voulue, la plus grande qui tient.
                    let found = (1..=wanted).rev().find_map(|cells| parcel(k, cells, &layer, &claims));
                    if let Some(lot) = found {
                        k += i32::from(lot.cells);
                        strip_points(&lot, inset, depth - inset).for_each(|p| claims.take(p));
                        layer.insert(lot);
                    } else {
                        k += 1;
                    }
                }
            }
        }

        // --- fonds : un pas chacune, tant que quelque chose avance
        let step = Fixed::from_int(YARD_STEP_M);
        let mut growing: Vec<usize> = (built..layer.lots.len()).collect();
        for _ in 0..MAX_YARD_M / YARD_STEP_M {
            growing.retain(|&i| {
                let lot = layer.lots[i];
                let (from, to) = (lot.depth + lot.yard, lot.depth + lot.yard + step);
                let ok = strip_points(&lot, to - inset, to - inset)
                    .all(|p| claims.free(p) && claims_cell(p, zoning, tile_size_m).and_then(|(t, c)| zoning.cells(t).map(|z| z[c])) == Some(lot.zone))
                    && Lot { yard: lot.yard + step, ..lot }.plot().corners()[2..].iter().all(|c| corridors.clear(*c, touch));
                if ok {
                    strip_points(&lot, from - inset, to - inset).for_each(|p| claims.take(p));
                    layer.lots[i].yard += step;
                }
                ok
            });
        }
        (layer, crossed)
    }

    fn insert(&mut self, lot: Lot) {
        self.by_tile.insert(lot.tile.raw(), self.lots.len() as u32);
        self.lots.push(lot);
    }

    fn push(&mut self, lot: Lot, claims: &mut Claims, inset: Fixed) {
        strip_points(&lot, inset, lot.depth + lot.yard - inset).for_each(|p| claims.take(p));
        self.insert(lot);
    }

    /// Découpe les côtés de toutes les routes (hors autoroutes et anneaux de
    /// rond-point) en parcelles, sur une carte de `width × height` tuiles.
    #[must_use]
    pub fn build(network: &RoadNetwork, width: u32, height: u32, tile_size_m: i32) -> Self {
        Self::build_with(network, &[], width, height, tile_size_m)
    }

    /// Comme [`Self::build`], les parcelles évitant aussi ces cordes
    /// (`a`, `b`, emprise) : les voies ferrées.
    #[must_use]
    pub fn build_with(network: &RoadNetwork, obstacles: &[(Point, Point, Fixed)], width: u32, height: u32, tile_size_m: i32) -> Self {
        let mut ids: Vec<SegmentId> = network.segments().map(|(id, _)| id).collect();
        ids.sort_by_key(|id| id.raw());
        let corridors = Corridors::new(network, obstacles, &ids);
        let clear_of_roads = |p: Point, margin: Fixed| corridors.clear(p, margin);

        let mut layer = Self::default();
        let mut taken: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
        let (frontage, depth) = (Fixed::from_int(LOT_FRONTAGE_M), Fixed::from_int(LOT_DEPTH_M));
        let half = Fixed::HALF;
        let map_w = Fixed::from_int(width as i32 * tile_size_m);
        let map_h = Fixed::from_int(height as i32 * tile_size_m);
        for id in &ids {
            let Some(seg) = network.segment(*id) else { continue };
            if seg.spec.class == RoadClass::Highway || network.is_ring_segment(*id) {
                continue;
            }
            let Some(sampled) = corridors.sampled.get(&id.raw()) else { continue };
            let margin = |node: crate::ids::NodeId| {
                Fixed::from_int(if corridors.degree.get(&node.raw()).copied().unwrap_or(0) >= 2 { JUNCTION_MARGIN_M } else { DEAD_END_MARGIN_M })
            };
            let (m0, m1) = (margin(seg.a), margin(seg.b));
            let usable = sampled.length() - m0 - m1;
            let slots = usable.div(frontage).floor_to_int();
            if slots < 1 {
                continue;
            }
            let width_m = usable.div(Fixed::from_int(slots));
            let reach = seg.spec.reach_m();
            for k in 0..slots {
                let s = m0 + width_m.mul(Fixed::from_int(k) + half);
                let (p, dir) = sampled.at(s);
                // Normale à gauche (+) et à droite (−) du sens de la route.
                let normal = Point::new(-dir.y, dir.x);
                for side in [Fixed::ONE, -Fixed::ONE] {
                    for row in 0..LOT_ROWS {
                        // Au ras du trottoir : les façades le bordent.
                        let offset = reach + Fixed::from_ratio(1, 20) + depth.mul(Fixed::from_int(row) + half);
                        let n = Point::new(normal.x.mul(side), normal.y.mul(side));
                        let center = Point::new(p.x + n.x.mul(offset), p.y + n.y.mul(offset));
                        if center.x < Fixed::ZERO || center.y < Fixed::ZERO || center.x >= map_w || center.y >= map_h {
                            continue;
                        }
                        let tx = center.x.floor_to_int() / tile_size_m;
                        let ty = center.y.floor_to_int() / tile_size_m;
                        let tile = TileId::new(ty as u32 * width + tx as u32);
                        if layer.by_tile.contains_key(&tile.raw()) {
                            continue;
                        }
                        // Coins de la parcelle hors de toute emprise routière.
                        let (hw, hd) = (width_m.mul(half), depth.mul(half));
                        let right = Point::new(-n.y, n.x);
                        let corners = [(hw, hd), (-hw, hd), (hw, -hd), (-hw, -hd)]
                            .map(|(r, f)| Point::new(center.x + right.x.mul(r) + n.x.mul(f), center.y + right.y.mul(r) + n.y.mul(f)));
                        if !corners.iter().all(|c| clear_of_roads(*c, Fixed::from_ratio(-1, 4))) {
                            continue;
                        }
                        // Pas de chevauchement avec une parcelle retenue.
                        let min_gap = width_m.min(depth).mul(Fixed::from_permille(880));
                        let key = bucket(center);
                        let clash = (key.0 - 1..=key.0 + 1).any(|bx| {
                            (key.1 - 1..=key.1 + 1).any(|by| {
                                taken.get(&(bx, by)).is_some_and(|list| list.iter().any(|&j| layer.lots[j as usize].center.distance(center) < min_gap))
                            })
                        });
                        if clash {
                            continue;
                        }
                        let index = layer.lots.len() as u32;
                        layer.lots.push(Lot {
                            segment: *id,
                            center,
                            front: Point::new(-n.x, -n.y),
                            width: width_m,
                            depth,
                            row: row as u8,
                            slot: if side > Fixed::ZERO { k } else { -1 - k },
                            tile,
                            cells: 1,
                            yard: Fixed::ZERO,
                            zone: ZoneType::Unzoned,
                        });
                        layer.by_tile.insert(tile.raw(), index);
                        taken.entry(key).or_default().push(index);
                    }
                }
            }
        }
        layer
    }

    /// Parcelle portée par une tuile.
    #[must_use]
    pub fn at(&self, tile: TileId) -> Option<&Lot> {
        self.by_tile.get(&tile.raw()).map(|&i| &self.lots[i as usize])
    }

    pub fn iter(&self) -> impl Iterator<Item = &Lot> + '_ {
        self.lots.iter()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.lots.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lots.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::road::{RoadNetwork, RoadSpec};

    /// Le test sans racine répond comme la distance exacte, limites
    /// comprises (les parcelles ne changent pas d'une version à l'autre).
    #[test]
    fn beyond_chord_matches_the_distance() {
        let mut v = 0x2545_F491_4F6C_DD1Du64;
        let mut next = |span: i64| {
            v ^= v << 13;
            v ^= v >> 7;
            v ^= v << 17;
            Fixed::from_raw((v % (2 * span as u64)) as i64 - span)
        };
        let span = 400 * crate::fixed::ONE_RAW;
        for _ in 0..50_000 {
            let (p, a, b) = (Point::new(next(span), next(span)), Point::new(next(span), next(span)), Point::new(next(span), next(span)));
            let d = distance_to_chord(p, a, b);
            // Autour de la distance exacte, et au hasard.
            for limit in [d, d + Fixed::from_raw(1), d - Fixed::from_raw(1), next(span), Fixed::ZERO] {
                assert_eq!(beyond_chord(p, a, b, limit), d >= limit, "{p:?} {a:?} {b:?} {limit:?}");
            }
        }
    }

    fn curved_network() -> RoadNetwork {
        let mut net = RoadNetwork::new();
        let a = net.add_node(Point::new(Fixed::from_int(60), Fixed::from_int(300)));
        let b = net.add_node(Point::new(Fixed::from_int(700), Fixed::from_int(300)));
        net.set_node_handle(a, Point::new(Fixed::from_int(200), Fixed::from_int(-260))).unwrap();
        net.set_node_handle(b, Point::new(Fixed::from_int(200), Fixed::from_int(260))).unwrap();
        net.connect(a, b, RoadSpec::TWO_WAY).unwrap();
        net
    }

    #[test]
    fn lots_line_up_along_a_curved_road_without_overlap() {
        let net = curved_network();
        let layer = LotLayer::build(&net, 100, 100, 8);
        assert!(layer.len() > 60, "{} parcelles", layer.len());
        assert_eq!(layer, LotLayer::build(&net, 100, 100, 8), "déterministe");
        let reach = RoadSpec::TWO_WAY.reach_m();
        let mut tiles = std::collections::HashSet::new();
        let lots: Vec<&Lot> = layer.iter().collect();
        for (i, lot) in lots.iter().enumerate() {
            assert!(tiles.insert(lot.tile), "une parcelle par tuile");
            // Façade vers la route : le rang 0 est juste derrière le trottoir.
            if lot.row == 0 {
                let front = Point::new(lot.center.x + lot.front.x.mul(Fixed::from_int(4)), lot.center.y + lot.front.y.mul(Fixed::from_int(4)));
                let mut pts = Vec::new();
                net.segments().next().unwrap().1.curve.sample_into(256, &mut pts);
                let d = pts.iter().map(|p| p.distance(front)).min().unwrap();
                assert!(d >= reach - Fixed::from_int(1) && d <= reach + Fixed::from_int(2), "façade à {} m de l'axe", d.to_f32());
            }
            for other in &lots[i + 1..] {
                assert!(lot.center.distance(other.center) >= Fixed::from_int(6), "parcelles qui se chevauchent");
            }
        }
    }

    /// Deux rues parallèles à `gap` mètres, et une rue en biais.
    fn blocks(gap: i32) -> RoadNetwork {
        let mut net = RoadNetwork::new();
        let mut street = |a: (i32, i32), b: (i32, i32)| {
            let [a, b] = [a, b].map(|(x, y)| net.add_node(Point::new(Fixed::from_int(x), Fixed::from_int(y))));
            net.connect(a, b, RoadSpec::TWO_WAY).unwrap();
        };
        street((40, 100), (600, 100));
        street((40, 100 + gap), (600, 100 + gap));
        street((40, 420), (560, 700));
        net
    }

    fn cut(net: &RoadNetwork, kept: &[Lot], zoning: &Zoning) -> (LotLayer, Vec<TileId>) {
        LotLayer::subdivide(net, &[], &[], kept.iter().copied(), zoning, 8)
    }

    fn zoned(zone: ZoneType) -> Zoning {
        let mut zoning = Zoning::new(100, 100);
        (0..10_000).for_each(|t| {
            zoning.set(TileId::new(t), zone);
        });
        zoning
    }

    /// Les parcelles ne se chevauchent pas (à 3 m près, en fond de courbe).
    fn assert_apart(layer: &LotLayer) {
        let plots: Vec<Plot> = layer
            .iter()
            .map(|l| {
                let p = l.plot();
                Plot { half_width: p.half_width - Fixed::from_ratio(3, 2), half_depth: p.half_depth - Fixed::from_ratio(3, 2), ..p }
            })
            .collect();
        for (i, a) in plots.iter().enumerate() {
            assert!(plots[i + 1..].iter().all(|b| !a.overlaps(b)), "{:?}", layer.lots[i]);
        }
    }

    #[test]
    fn parcels_vary_and_share_the_block() {
        let (net, zoning) = (blocks(60), zoned(ZoneType::Residential));
        let (layer, _) = cut(&net, &[], &zoning);
        assert_eq!(layer, cut(&net, &[], &zoning).0, "déterministe");
        assert_apart(&layer);
        for cells in 1..=4 {
            assert!(layer.iter().any(|l| l.cells == cells), "aucune parcelle de {cells} cases");
        }
        let tiles: std::collections::HashSet<_> = layer.iter().map(|l| l.tile).collect();
        assert_eq!(tiles.len(), layer.len(), "une parcelle par tuile");
        // Entre deux rues à 60 m : chacune sa moitié d'îlot, sans trou.
        let half = (60 - 2 * RoadSpec::TWO_WAY.reach_m().ceil_to_int()) / 2;
        let facing: Vec<&Lot> = layer.iter().filter(|l| l.center.y > Fixed::from_int(100) && l.center.y < Fixed::from_int(160)).collect();
        assert!(facing.len() > 20);
        for lot in &facing {
            let depth = (lot.depth + lot.yard).ceil_to_int();
            assert!((half - 3..=half + 3).contains(&depth), "{depth} m pour {half}");
        }
        // Au-delà des rues : le fond s'arrête à sa limite.
        assert!(layer.iter().all(|l| l.yard <= Fixed::from_int(MAX_YARD_M)));
        assert!(layer.iter().any(|l| l.yard == Fixed::from_int(MAX_YARD_M)));
    }

    #[test]
    fn parcels_stay_in_their_zone() {
        let net = blocks(60);
        let mut zoning = zoned(ZoneType::Unzoned);
        // Une bande de 12 m le long de la première rue, commerce à l'est.
        let reach = RoadSpec::TWO_WAY.reach_m().ceil_to_int();
        for t in 0..10_000u32 {
            let (tx, ty) = ((t % 100) as i32, (t / 100) as i32);
            let mut cells = [ZoneType::Unzoned; 16];
            for (k, z) in cells.iter_mut().enumerate() {
                let (x, y) = (tx * 8 + (k as i32 % 4) * 2 + 1, ty * 8 + (k as i32 / 4) * 2 + 1);
                if y > 100 && y < 100 + reach + 12 {
                    *z = if x < 300 { ZoneType::Residential } else { ZoneType::Commercial };
                }
            }
            zoning.set_cells(TileId::new(t), cells);
        }
        let (layer, _) = cut(&net, &[], &zoning);
        assert!(layer.len() > 15, "{}", layer.len());
        for lot in layer.iter() {
            assert!(lot.center.y > Fixed::from_int(100) && lot.yard <= Fixed::from_int(6), "{lot:?}");
            let plot = lot.plot();
            let east = plot.corners().iter().filter(|c| c.x > Fixed::from_int(304)).count();
            assert_eq!(lot.zone, if east > 0 { ZoneType::Commercial } else { ZoneType::Residential }, "{lot:?}");
        }
    }

    #[test]
    fn built_parcels_never_move() {
        let zoning = zoned(ZoneType::Commercial);
        let mut net = blocks(60);
        let built: Vec<Lot> = cut(&net, &[], &zoning).0.iter().copied().step_by(3).collect();
        let place = |l: &Lot| (l.tile, l.center, l.width, l.yard, l.cells);
        // Une rue traverse l'îlot : les parcelles de la première rue coupée
        // en deux suivent leur tronçon.
        let first = net.segments().next().unwrap().0;
        let middle = net.split_segment(first, Fixed::HALF).unwrap();
        let end = net.add_node(Point::new(Fixed::from_int(320), Fixed::from_int(20)));
        net.connect(middle, end, RoadSpec::TWO_WAY).unwrap();
        let (layer, crossed) = cut(&net, &built, &zoning);
        assert!(crossed.len() <= 2, "{crossed:?}");
        for lot in built.iter().filter(|l| !crossed.contains(&l.tile)) {
            let now = layer.at(lot.tile).unwrap();
            let shorter = now.yard < lot.yard;
            assert!(shorter || place(now) == place(lot), "{lot:?} → {now:?}");
            let street = net.segment(now.segment).expect("toujours desservie");
            assert!(street.spec == RoadSpec::TWO_WAY);
        }
        assert_apart(&layer);
        // Rue démolie : la parcelle reste, sans desserte.
        let diagonal = built.iter().find(|l| l.center.y > Fixed::from_int(400)).unwrap();
        net.bulldoze(diagonal.segment).unwrap();
        assert_eq!(cut(&net, &built, &zoning).0.at(diagonal.tile).map(|l| l.segment), Some(NO_SEGMENT));
    }

    #[test]
    fn curved_streets_get_parcels_too() {
        let net = curved_network();
        let (layer, _) = cut(&net, &[], &zoned(ZoneType::Residential));
        assert!(layer.len() > 50, "{}", layer.len());
        assert_apart(&layer);
    }
}

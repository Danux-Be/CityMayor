//! Desserte par la route des services à véhicules (déchets, santé…).
//!
//! Une installation envoie ses véhicules par sa route : on mesure le temps
//! de parcours jusqu'à chaque bâtiment (Dijkstra sur le graphe orienté des
//! routes ouvertes, sens uniques compris), et l'installation sert d'abord
//! les plus proches. Tout est en entiers et dans un ordre fixe.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

use crate::building::Buildings;
use crate::fixed::Fixed;
use crate::ids::{NodeId, SegmentId};
use crate::lots::LotLayer;
use crate::road::{Point, RoadNetwork};
use crate::service::{Service, ServiceKind};
use crate::time::Tick;

/// Distance de la façade d'une installation à sa route (m).
const SERVICE_REACH_M: i32 = 24;

/// Route devant la façade d'un service : segment et point de la façade.
#[must_use]
pub fn service_road(roads: &RoadNetwork, service: &Service) -> Option<(SegmentId, Point)> {
    let p = &service.plot;
    let face = Point::new(p.center.x + p.front.x.mul(p.half_depth), p.center.y + p.front.y.mul(p.half_depth));
    roads.nearest_on_road(face, Fixed::from_int(SERVICE_REACH_M)).map(|(seg, ..)| (seg, face))
}

/// Bâtiments à portée des installations retenues.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reach {
    /// Par service (même ordre que `World::services`) : cases du slab des
    /// bâtiments à portée, du plus proche au plus loin (vide hors filtre).
    pub rounds: Vec<Vec<u32>>,
    /// Par service : temps de route (ms) de chaque bâtiment de `rounds`,
    /// dans le même ordre.
    pub costs: Vec<Vec<u64>>,
    /// Par case du slab : installation la plus proche (indice + 1, 0 : aucune).
    pub served_by: Vec<u32>,
    /// Par case du slab : temps de route depuis l'installation la plus
    /// proche (ms ; `u64::MAX` : aucune).
    pub best_ms: Vec<u64>,
}

impl Reach {
    /// Portées des services dont le genre passe `wants`, jusqu'à `range_ms`
    /// de route. Tous les bâtiments d'un tronçon sont à mi-tronçon (voir
    /// [`Reach::compute_along`] pour tenir compte de leur place).
    pub fn compute(
        roads: &RoadNetwork,
        lots: &LotLayer,
        buildings: &Buildings,
        services: &[Service],
        now: Tick,
        range_ms: u64,
        wants: impl Fn(ServiceKind) -> bool,
    ) -> Self {
        Self::compute_with(roads, lots, buildings, services, now, range_ms, wants, false)
    }

    /// Comme [`Reach::compute`], mais chaque bâtiment est placé le long de
    /// son tronçon : on compte la part du tronçon à parcourir depuis le bout
    /// par lequel on arrive (ou depuis la façade de l'installation, sur son
    /// propre tronçon). Les plus proches sont alors vraiment servis d'abord.
    pub fn compute_along(
        roads: &RoadNetwork,
        lots: &LotLayer,
        buildings: &Buildings,
        services: &[Service],
        now: Tick,
        range_ms: u64,
        wants: impl Fn(ServiceKind) -> bool,
    ) -> Self {
        Self::compute_with(roads, lots, buildings, services, now, range_ms, wants, true)
    }

    #[allow(clippy::too_many_arguments)]
    fn compute_with(
        roads: &RoadNetwork,
        lots: &LotLayer,
        buildings: &Buildings,
        services: &[Service],
        now: Tick,
        range_ms: u64,
        wants: impl Fn(ServiceKind) -> bool,
        along: bool,
    ) -> Self {
        let slots = buildings.slot_len();
        let mut out = Self {
            rounds: vec![Vec::new(); services.len()],
            costs: vec![Vec::new(); services.len()],
            served_by: vec![0; slots],
            best_ms: vec![u64::MAX; slots],
        };
        // Bâtiments par segment de leur parcelle.
        let mut by_segment: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for (id, b) in buildings.iter() {
            if let Some(lot) = lots.at(b.tile) {
                by_segment.entry(lot.segment.raw()).or_default().push(id.index() as u32);
            }
        }
        for (index, service) in services.iter().enumerate() {
            if !wants(service.kind) {
                continue;
            }
            let Some((start_seg, face)) = service_road(roads, service) else { continue };
            let dist = travel_times(roads, start_seg, now, range_ms);
            let mut found: Vec<(u64, u32)> = Vec::new();
            for (seg_raw, homes) in &by_segment {
                let seg = SegmentId::new(*seg_raw);
                let Some(s) = roads.segment(seg) else { continue };
                let whole = crate::traffic::travel_ms(roads, seg);
                let half = whole / 2;
                let at = |n: NodeId| dist.get(&n.raw()).copied().unwrap_or(u64::MAX);
                if !along {
                    let cost = if seg == start_seg { half } else { at(s.a).min(at(s.b)).saturating_add(half) };
                    if cost <= range_ms {
                        found.extend(homes.iter().map(|slot| (cost, *slot)));
                    }
                    continue;
                }
                let (Some(a), Some(b)) = (roads.node(s.a), roads.node(s.b)) else { continue };
                // Part du tronçon depuis `a` (millièmes), d'après les distances
                // aux deux bouts.
                let share = |p: Point| {
                    let (da, db) = (distance_raw(a.pos, p), distance_raw(b.pos, p));
                    (da * 1_000).checked_div(da + db).map_or(500, |f| f as u64)
                };
                let face_share = share(face);
                for slot in homes {
                    let Some(lot) = buildings.get(crate::ids::BuildingId::new(*slot)).and_then(|b| lots.at(b.tile)) else { continue };
                    let f = share(lot.center);
                    let cost = if seg == start_seg {
                        whole * f.abs_diff(face_share) / 1_000
                    } else {
                        let via_a = at(s.a).saturating_add(whole * f / 1_000);
                        let via_b = at(s.b).saturating_add(whole * (1_000 - f) / 1_000);
                        via_a.min(via_b)
                    };
                    if cost <= range_ms {
                        found.push((cost, *slot));
                    }
                }
            }
            found.sort_unstable();
            for (cost, slot) in &found {
                if *cost < out.best_ms[*slot as usize] {
                    out.best_ms[*slot as usize] = *cost;
                    out.served_by[*slot as usize] = index as u32 + 1;
                }
            }
            out.costs[index] = found.iter().map(|(cost, _)| *cost).collect();
            out.rounds[index] = found.into_iter().map(|(_, slot)| slot).collect();
        }
        out
    }

    /// Installation la plus proche de la case `slot` (indice de service).
    #[must_use]
    pub fn nearest(&self, slot: usize) -> Option<usize> {
        self.served_by.get(slot).and_then(|s| s.checked_sub(1)).map(|s| s as usize)
    }

    /// Temps de route (ms) depuis l'installation la plus proche de la case
    /// `slot`.
    #[must_use]
    pub fn nearest_ms(&self, slot: usize) -> Option<u64> {
        self.best_ms.get(slot).copied().filter(|ms| *ms != u64::MAX)
    }

    /// Bâtiments à portée du service d'indice `index`.
    #[must_use]
    pub fn round(&self, index: usize) -> &[u32] {
        self.rounds.get(index).map_or(&[], Vec::as_slice)
    }
}

/// Distance entre deux points (unités brutes de [`Fixed`]), en entiers.
fn distance_raw(p: Point, q: Point) -> u128 {
    let (dx, dy) = (i128::from((p.x - q.x).raw()), i128::from((p.y - q.y).raw()));
    ((dx * dx + dy * dy) as u128).isqrt()
}

/// Temps de route (ms) depuis un segment vers chaque nœud, jusqu'à
/// `range_ms` (Dijkstra sur le graphe orienté des routes ouvertes).
fn travel_times(roads: &RoadNetwork, start: SegmentId, now: Tick, range_ms: u64) -> BTreeMap<u32, u64> {
    let mut best: BTreeMap<u32, u64> = BTreeMap::new();
    let mut open: BinaryHeap<Reverse<(u64, u32)>> = BinaryHeap::new();
    let Some(seg) = roads.segment(start) else { return best };
    if !seg.is_open(now) {
        return best;
    }
    let half = crate::traffic::travel_ms(roads, start) / 2;
    for node in [seg.a, seg.b] {
        best.insert(node.raw(), half);
        open.push(Reverse((half, node.raw())));
    }
    while let Some(Reverse((g, raw))) = open.pop() {
        if best.get(&raw).is_some_and(|b| g > *b) {
            continue;
        }
        for edge in roads.neighbors(NodeId::new(raw)) {
            if roads.segment(edge.segment).is_none_or(|s| !s.is_open(now)) {
                continue;
            }
            let cost = g + crate::traffic::travel_ms(roads, edge.segment);
            if cost > range_ms {
                continue;
            }
            let next = edge.to.raw();
            if best.get(&next).is_none_or(|b| cost < *b) {
                best.insert(next, cost);
                open.push(Reverse((cost, next)));
            }
        }
    }
    best
}

/// Retire jusqu'à `budget` des stocks des cases de `round`, dans l'ordre ;
/// renvoie ce qui a été pris.
pub fn sweep(stock: &mut [u64], round: &[u32], budget: u64) -> u64 {
    let mut left = budget;
    for slot in round {
        if left == 0 {
            break;
        }
        if let Some(s) = stock.get_mut(*slot as usize) {
            let take = (*s).min(left);
            *s -= take;
            left -= take;
        }
    }
    budget - left
}

/// Personnes touchées parmi `n` à `bp` dix-millièmes par jour pendant
/// `round_ticks` : la partie entière, plus une avec la probabilité du
/// reste, tirée d'un hachage de `seed` (même état, même tirage ; juste en
/// moyenne même pour un petit logement).
#[must_use]
pub fn draw(n: u64, bp: u64, round_ticks: u64, per_day: u64, seed: u64) -> u64 {
    let x = n * bp * round_ticks;
    let unit = 10_000 * per_day;
    x / unit + u64::from(mix(seed) % unit < x % unit)
}

/// Hachage SplitMix64.
pub(crate) const fn mix(seed: u64) -> u64 {
    let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

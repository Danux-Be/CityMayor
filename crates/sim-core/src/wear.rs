//! Usure des routes et dépôts d'entretien (lot R6b, règles 37 ; étude :
//! `docs/CS2_ROUTES.md`).
//!
//! - **Usure** : à chaque tournée ([`ROUND_TICKS`]), chaque segment vieillit
//!   un peu ([`AGE_PPM_PER_DAY`]) et s'use selon la charge du trafic
//!   ([`LOAD_PPM_PER_DAY`] à pleine charge). Une rue chargée est hors
//!   d'usage en un peu plus de cinq mois ; une rue vide, en sept ans.
//! - **Effets** : à partir de mi-usure, la chaussée ralentit les voitures,
//!   jusqu'à [`MAX_SLOWDOWN_PERCENT`] % hors d'usage
//!   ([`RoadNetwork::wear_slowdown_percent`]). Le rendu montre fissures et
//!   rapiéçages ([`RoadNetwork::wear_stage`]).
//! - **Dépôts** : un dépôt d'entretien des routes répare, par la route
//!   jusqu'à [`DEPOT_RANGE_M`], les segments usés à plus de
//!   [`REPAIR_FROM_PPM`], les plus usés d'abord, dans la limite de
//!   [`DEPOT_M_PER_DAY`] mètres par jour.
//!
//! Tout est entier et suit l'ordre des indices : la même ville donne la
//! même usure.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::fixed::Fixed;
use crate::ids::{NodeId, SegmentId};
use crate::road::{Point, RoadNetwork};
use crate::time::Tick;

/// Intervalle entre deux tournées (ticks).
pub const ROUND_TICKS: u64 = 600;
/// Usure complète (millionièmes).
pub const FULL_PPM: u32 = 1_000_000;
/// Vieillissement par jour, sans trafic (millionièmes).
pub const AGE_PPM_PER_DAY: u64 = 400;
/// Usure par jour à pleine charge (millionièmes).
pub const LOAD_PPM_PER_DAY: u64 = 6_000;
/// Ralentissement d'une chaussée hors d'usage (%).
pub const MAX_SLOWDOWN_PERCENT: u32 = 30;
/// Fissures visibles à partir de cette usure.
pub const CRACKED_PPM: u32 = 350_000;
/// Chaussée abîmée (rapiéçages, nids-de-poule) à partir de cette usure.
pub const DAMAGED_PPM: u32 = 650_000;
/// Un dépôt ne répare qu'à partir de cette usure.
pub const REPAIR_FROM_PPM: u32 = 250_000;
/// Portée d'un dépôt, par la route (m).
pub const DEPOT_RANGE_M: i32 = 3_000;
/// Mètres de chaussée qu'un dépôt refait par jour.
pub const DEPOT_M_PER_DAY: u64 = 2_000;
/// Mètres d'avance qu'un dépôt peut garder (un long tronçon se refait
/// d'un coup quand il les a).
const MAX_CREDIT_M: u64 = 4_000;
/// Entretien d'un dépôt par mois (centimes).
pub const DEPOT_UPKEEP_CENTS: i64 = 250_000;
/// Un dépôt dessert le nœud le plus proche de son entrée, jusqu'à cette
/// distance (m).
const DEPOT_SNAP_M: i32 = 80;

/// Dépôts et leur avance de travaux.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoadWear {
    /// Par dépôt (identifiant de service) : mètres d'avance.
    credit_m: Vec<(u32, u64)>,
    /// Mètres refaits à la dernière tournée, et depuis le début.
    last_repaired_m: u64,
    total_repaired_m: u64,
}

/// Un dépôt d'entretien : identifiant de service et entrée sur la route.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Depot {
    pub id: u32,
    pub front: Point,
    /// Mètres réparés par jour (garage d'engins compris).
    pub m_per_day: u64,
}

impl RoadWear {
    /// Tournée à ce tick ?
    #[must_use]
    pub const fn due(now: Tick) -> bool {
        now.raw() % ROUND_TICKS == 0
    }

    /// Mètres refaits à la dernière tournée.
    #[must_use]
    pub const fn last_repaired_m(&self) -> u64 {
        self.last_repaired_m
    }

    /// Mètres refaits depuis le début.
    #[must_use]
    pub const fn total_repaired_m(&self) -> u64 {
        self.total_repaired_m
    }

    /// Une tournée : usure selon `load` (saturation de chaque segment),
    /// puis réparations des dépôts.
    pub fn update(&mut self, roads: &mut RoadNetwork, load: impl Fn(SegmentId) -> Fixed, depots: &[Depot], ticks_per_day: u64) {
        if !roads.wear_rules() {
            return;
        }
        let per_day = ticks_per_day.max(1);
        let age = AGE_PPM_PER_DAY * ROUND_TICKS / per_day;
        let ids: Vec<SegmentId> = roads.segments().map(|(id, _)| id).collect();
        for id in &ids {
            let l = load(*id).clamp(Fixed::ZERO, Fixed::from_int(2));
            let traffic = ((LOAD_PPM_PER_DAY * ROUND_TICKS / per_day) as i64 * l.raw()) >> crate::fixed::FRAC_BITS;
            let wear = roads.wear_ppm(*id).saturating_add((age as i64 + traffic.max(0)) as u32);
            roads.set_wear_ppm(*id, wear);
        }
        self.repair(roads, depots, per_day);
    }

    fn repair(&mut self, roads: &mut RoadNetwork, depots: &[Depot], per_day: u64) {
        // L'avance suit les dépôts présents (un dépôt démoli la perd).
        let mut credit: Vec<(u32, u64)> = depots.iter().map(|d| (d.id, self.credit_m.iter().find(|(id, _)| *id == d.id).map_or(0, |c| c.1))).collect();
        self.last_repaired_m = 0;
        for (depot, (_, credit)) in depots.iter().zip(credit.iter_mut()) {
            let gain = depot.m_per_day * ROUND_TICKS / per_day;
            *credit = (*credit + gain).min(MAX_CREDIT_M);
            let Some(start) = nearest_node(roads, depot.front) else { continue };
            let mut worn: Vec<(u32, SegmentId, u64)> = in_range(roads, start)
                .into_iter()
                .filter_map(|id| {
                    let wear = roads.wear_ppm(id);
                    let length = roads.segment(id)?.length_m.ceil_to_int().max(1) as u64;
                    (wear >= REPAIR_FROM_PPM).then_some((wear, id, length))
                })
                .collect();
            worn.sort_by_key(|(wear, id, _)| (Reverse(*wear), id.raw()));
            for (_, id, length) in worn {
                let cost = length.min(MAX_CREDIT_M);
                if *credit < cost {
                    break; // le plus usé d'abord : on attend d'avoir l'avance
                }
                *credit -= cost;
                roads.set_wear_ppm(id, 0);
                self.last_repaired_m += length;
            }
        }
        self.total_repaired_m += self.last_repaired_m;
        self.credit_m = credit;
    }
}

/// Nœud le plus proche de `p`, jusqu'à [`DEPOT_SNAP_M`].
fn nearest_node(roads: &RoadNetwork, p: Point) -> Option<NodeId> {
    let reach = Fixed::from_int(DEPOT_SNAP_M);
    roads
        .nodes()
        .filter(|(id, _)| !roads.neighbors(*id).is_empty())
        .map(|(id, n)| (n.pos.distance(p), id))
        .filter(|(d, _)| *d <= reach)
        .min_by_key(|(d, id)| (d.raw(), id.raw()))
        .map(|(_, id)| id)
}

/// Segments à portée d'un dépôt par la route (un bout au moins à moins de
/// [`DEPOT_RANGE_M`]), sans tenir compte des sens uniques.
fn in_range(roads: &RoadNetwork, start: NodeId) -> Vec<SegmentId> {
    let range = Fixed::from_int(DEPOT_RANGE_M).raw();
    let mut best: std::collections::HashMap<u32, i64> = std::collections::HashMap::new();
    let mut open = BinaryHeap::new();
    best.insert(start.raw(), 0);
    open.push(Reverse((0i64, start.raw())));
    let mut found = std::collections::BTreeSet::new();
    while let Some(Reverse((d, node))) = open.pop() {
        if best.get(&node).is_some_and(|b| *b < d) {
            continue;
        }
        for edge in roads.neighbors(NodeId::new(node)) {
            found.insert(edge.segment.raw());
            let Some(seg) = roads.segment(edge.segment) else { continue };
            let next = if seg.a.raw() == node { seg.b } else { seg.a };
            let nd = d + seg.length_m.raw().max(0);
            if nd <= range && best.get(&next.raw()).is_none_or(|b| nd < *b) {
                best.insert(next.raw(), nd);
                open.push(Reverse((nd, next.raw())));
            }
        }
    }
    found.into_iter().map(SegmentId::new).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::road::RoadSpec;

    /// Une rue de 6 km en six tronçons d'un kilomètre, d'ouest en est.
    fn street() -> (RoadNetwork, Vec<SegmentId>) {
        let mut n = RoadNetwork::new();
        let nodes: Vec<NodeId> = (0..7).map(|k| n.add_node(Point::new(Fixed::from_int(k * 1_000), Fixed::ZERO))).collect();
        let segments = nodes.windows(2).map(|w| n.connect(w[0], w[1], RoadSpec::TWO_WAY).unwrap()).collect();
        n.ensure_topology();
        n.set_wear_rules(true);
        (n, segments)
    }

    const DAY: u64 = 7_200;

    #[test]
    fn roads_wear_with_age_and_traffic() {
        let (mut n, s) = street();
        let mut wear = RoadWear::default();
        let busy = s[0];
        let rounds = DAY / ROUND_TICKS * 30; // un mois
        for _ in 0..rounds {
            wear.update(&mut n, |id| if id == busy { Fixed::ONE } else { Fixed::ZERO }, &[], DAY);
        }
        let age = (AGE_PPM_PER_DAY * ROUND_TICKS / DAY) as u32 * rounds as u32;
        assert_eq!(n.wear_ppm(s[1]), age, "sans trafic : l'âge seul");
        assert_eq!(n.wear_ppm(busy), age + (LOAD_PPM_PER_DAY * ROUND_TICKS / DAY) as u32 * rounds as u32);
        assert_eq!(n.wear_slowdown_percent(busy), 0, "pas encore à mi-usure");
        n.set_wear_ppm(busy, FULL_PPM);
        assert_eq!(n.wear_slowdown_percent(busy), MAX_SLOWDOWN_PERCENT);
        assert!(crate::traffic::car_kph(&n, busy, RoadSpec::TWO_WAY) < crate::traffic::car_kph(&n, s[1], RoadSpec::TWO_WAY));
        assert_eq!(n.wear_stage(busy), 2);
        // Avant les règles 37 : ni usure, ni effet.
        n.set_wear_rules(false);
        assert_eq!((n.wear_ppm(busy), n.wear_slowdown_percent(busy)), (0, 0));
    }

    #[test]
    fn depots_repair_the_most_worn_roads_in_range() {
        let (mut n, s) = street();
        for (k, id) in s.iter().enumerate() {
            n.set_wear_ppm(*id, 900_000 - 100_000 * k as u32);
        }
        // Le dépôt est au bout ouest : un tronçon est à portée si son bout
        // ouest est à moins de 3 km ; les deux derniers ne le sont pas.
        let depot = Depot { id: 7, front: Point::new(Fixed::from_int(-20), Fixed::ZERO), m_per_day: DEPOT_M_PER_DAY };
        let mut wear = RoadWear::default();
        let mut repaired = Vec::new();
        for _ in 0..(DAY / ROUND_TICKS * 3) {
            wear.update(&mut n, |_| Fixed::ZERO, &[depot], DAY);
            repaired.push(s.iter().map(|id| n.wear_ppm(*id) < REPAIR_FROM_PPM).collect::<Vec<_>>());
        }
        // Le plus usé d'abord, puis les suivants.
        let first = repaired.iter().position(|r| r[0]).expect("le plus usé est refait");
        let second = repaired.iter().position(|r| r[1]).expect("le suivant aussi");
        assert!(first < second);
        assert!(repaired.last().is_some_and(|r| r[0] && r[1] && r[2] && r[3]));
        assert!(n.wear_ppm(s[4]) >= 500_000 && n.wear_ppm(s[5]) >= 400_000, "hors de portée");
        assert_eq!(wear.total_repaired_m(), 4_000);
        // Sans dépôt, rien n'est refait.
        let (mut alone, s) = street();
        alone.set_wear_ppm(s[0], 900_000);
        let mut idle = RoadWear::default();
        idle.update(&mut alone, |_| Fixed::ZERO, &[], DAY);
        assert!(alone.wear_ppm(s[0]) >= 900_000);
    }
}

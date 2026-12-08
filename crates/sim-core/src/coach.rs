//! Cars interurbains, lot T2 (règles 16 et plus ; étude :
//! `docs/CS2_TRANSPORTS.md`).
//!
//! - **Gare routière** : chaque gare (`ServiceKind::BusStation`) loge
//!   [`COACHES_PER_STATION`] cars et relie la ville à l'extérieur par la
//!   **sortie** la plus proche : un bout de route au bord de la carte, ou le
//!   bout en impasse d'une autoroute (elle continue hors de la ville).
//! - **Réglages** par gare : départs par heure (0 : fermée) et prix du
//!   billet. Les départs possibles sont limités par les cars : un car fait
//!   l'aller, le retour et une pause au bout.
//! - **Voyageurs** par jour : des habitants qui partent, des visiteurs qui
//!   arrivent (d'autant plus que la ville est grande et commerçante),
//!   moins si le billet est cher, dans la limite des places. Les visiteurs
//!   soutiennent la demande commerciale.
//!
//! En entiers, dans l'ordre des gares ; recalculé avec le reste des
//! transports.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::fixed::{FRAC_BITS, Fixed};
use crate::ids::{NodeId, SegmentId};
use crate::road::{Point, RoadClass, RoadNetwork};
use crate::time::Tick;

/// Cars logés par une gare routière.
pub const COACHES_PER_STATION: u32 = 6;
/// Places d'un car.
pub const COACH_SEATS: u32 = 50;
/// Départs par heure d'une gare neuve, et au plus.
pub const DEFAULT_COACH_DEPARTURES: u8 = 2;
pub const MAX_COACH_DEPARTURES: u8 = 12;
/// Billet (centimes) : par défaut, au plus, pas de réglage.
pub const DEFAULT_COACH_FARE_CENTS: u16 = 1_500;
pub const MAX_COACH_FARE_CENTS: u16 = 5_000;
pub const COACH_FARE_STEP_CENTS: u16 = 250;
/// Entretien mensuel d'un car en service (centimes : 3 000 $).
pub const COACH_UPKEEP_CENTS: i64 = 300_000;
/// Heures de service par jour (dans chaque sens).
pub const SERVICE_HOURS: u32 = 16;
/// Vitesse d'un car (km/h, au plus celle de la route) et temps perdu par
/// carrefour (ms).
const COACH_KPH: u64 = 90;
const COACH_JUNCTION_MS: u64 = 6_000;
/// Pause au bout de la ligne, avant le retour (ms).
const LAYOVER_MS: u64 = 900_000;
/// Habitants qui partent en car chaque jour (‰), au prix par défaut.
const OUTBOUND_PERMILLE: u64 = 6;
/// Visiteurs par jour (‰ des habitants, ‰ des emplois de commerce).
const VISITORS_PER_RESIDENT_PERMILLE: u64 = 3;
const VISITORS_PER_SHOP_JOB_PERMILLE: u64 = 20;
/// Le billet pèse : −100 % de voyageurs pour 30 $ de plus que le prix par
/// défaut (+50 % au plus s'il est moins cher).
const FARE_SPAN_CENTS: i64 = 3_000;
/// Demande commerciale ajoutée par les visiteurs (‰ au plus).
pub const VISITOR_BONUS_MAX_PERMILLE: i64 = 120;

/// Réglages d'une gare routière.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CoachSettings {
    /// Identifiant du service (gare routière).
    pub station: u32,
    /// Départs par heure (0 : pas de cars).
    pub departures: u8,
    pub fare_cents: u16,
}

impl CoachSettings {
    /// Réglages d'une gare jamais réglée.
    #[must_use]
    pub const fn default_for(station: u32) -> Self {
        Self { station, departures: DEFAULT_COACH_DEPARTURES, fare_cents: DEFAULT_COACH_FARE_CENTS }
    }
}

/// Pourquoi les cars d'une gare ne roulent pas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoachState {
    Running,
    /// Zéro départ demandé.
    Off,
    /// La gare n'est au bord d'aucune route.
    NoRoad,
    /// Aucune route de la gare vers une sortie de la ville.
    NoExit,
}

impl CoachState {
    pub const ALL: [Self; 4] = [Self::Running, Self::Off, Self::NoRoad, Self::NoExit];

    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::Running => "coach-state-running",
            Self::Off => "coach-state-off",
            Self::NoRoad => "coach-state-no-road",
            Self::NoExit => "coach-state-no-exit",
        }
    }
}

/// Ce que font les cars d'une gare sur le réseau actuel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoachStatus {
    pub station: u32,
    pub state: CoachState,
    /// De la gare à la sortie (tronçons, sens `a → b` ?).
    pub route: Vec<(SegmentId, bool)>,
    /// Sortie atteinte.
    pub exit: Option<NodeId>,
    /// Trajet de la gare à la sortie (ms, m).
    pub one_way_ms: u64,
    pub length_m: Fixed,
    /// Départs par heure assurés (au plus ceux demandés).
    pub departures: u32,
    /// Cars en service.
    pub coaches: u32,
    /// Places par jour dans chaque sens.
    pub seats_per_day: u32,
}

/// Voyageurs d'une gare par jour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CoachFlow {
    pub station: u32,
    /// Habitants qui partent, visiteurs qui arrivent.
    pub outbound: u32,
    pub visitors: u32,
}

/// Cars interurbains de la ville.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Coaches {
    settings: Vec<CoachSettings>,
    status: Vec<CoachStatus>,
}

/// Sorties de la ville : bouts de route au bord de la carte (`size` en m),
/// bouts en impasse des autoroutes. Dans l'ordre des nœuds.
#[must_use]
pub fn exits(network: &RoadNetwork, size: (Fixed, Fixed)) -> Vec<NodeId> {
    network
        .nodes()
        .filter(|(id, node)| {
            let edges = network.neighbors(*id);
            if edges.is_empty() {
                return false;
            }
            let dead_highway = edges.len() == 1 && network.segment(edges[0].segment).is_some_and(|s| s.spec.class == RoadClass::Highway);
            dead_highway || crate::transmission::on_edge(node.pos, size)
        })
        .map(|(id, _)| id)
        .collect()
}

/// Temps de parcours d'un tronçon entier par un car (ms).
fn coach_ms(network: &RoadNetwork, segment: SegmentId) -> u64 {
    let Some(seg) = network.segment(segment) else { return u64::MAX / 4 };
    let kph = u64::from(seg.spec.speed_kph.max(1)).min(COACH_KPH);
    let millimeters = (seg.length_m.raw().max(0) as u64 * 1000) >> FRAC_BITS;
    millimeters * 36 / (10 * kph) + COACH_JUNCTION_MS
}

/// Plus court chemin d'un tronçon (dans un sens ou l'autre) jusqu'à une
/// sortie : tronçons parcourus, `start` compris, et la sortie. Dijkstra en
/// entiers sur les tronçons orientés, sans demi-tour ; à coût égal, le plus
/// petit état d'abord.
/// Route vers la sortie : tronçons (sens), sortie atteinte, durée (ms).
type ExitRoute = (Vec<(SegmentId, bool)>, NodeId, u64);

fn to_exit(network: &RoadNetwork, start: SegmentId, exits: &[NodeId], now: Tick) -> Option<ExitRoute> {
    let slots = network.segment_slots();
    let state = |(s, f): (SegmentId, bool)| s.index() * 2 + usize::from(f);
    let end_node = |(s, f): (SegmentId, bool)| network.segment(s).map(|seg| if f { seg.b } else { seg.a });
    let mut dist = vec![u64::MAX; slots * 2];
    let mut came: Vec<u32> = vec![u32::MAX; slots * 2];
    let mut open: BinaryHeap<Reverse<(u64, u32)>> = BinaryHeap::new();
    let seg = network.segment(start)?;
    let half = coach_ms(network, start) / 2;
    for forward in [false, true] {
        let lanes = if forward { seg.spec.forward_lanes } else { seg.spec.backward_lanes };
        if lanes == 0 {
            continue;
        }
        let k = state((start, forward));
        dist[k] = half;
        open.push(Reverse((half, k as u32)));
    }
    let mut expanded = 0u32;
    while let Some(Reverse((g, k))) = open.pop() {
        let k = k as usize;
        if g > dist[k] {
            continue;
        }
        let at = (SegmentId::new((k / 2) as u32), k % 2 == 1);
        let node = end_node(at)?;
        if exits.contains(&node) {
            let mut path = vec![at];
            let mut j = k;
            while came[j] != u32::MAX {
                j = came[j] as usize;
                path.push((SegmentId::new((j / 2) as u32), j % 2 == 1));
                if path.len() > slots * 2 {
                    return None;
                }
            }
            path.reverse();
            return Some((path, node, g));
        }
        expanded += 1;
        if expanded > 200_000 {
            return None;
        }
        for edge in network.neighbors(node) {
            if edge.segment == at.0 {
                continue;
            }
            let Some(s) = network.segment(edge.segment) else { continue };
            if !s.is_open(now) {
                continue;
            }
            let next = (edge.segment, edge.from == s.a);
            let lanes = if next.1 { s.spec.forward_lanes } else { s.spec.backward_lanes };
            if lanes == 0 {
                continue;
            }
            let cost = g + coach_ms(network, edge.segment);
            let n = state(next);
            if cost < dist[n] {
                dist[n] = cost;
                came[n] = k as u32;
                open.push(Reverse((cost, n as u32)));
            }
        }
    }
    None
}

impl Coaches {
    /// Réglages d'une gare (ceux par défaut si elle n'a jamais été réglée).
    #[must_use]
    pub fn settings(&self, station: u32) -> CoachSettings {
        self.settings.iter().find(|s| s.station == station).copied().unwrap_or(CoachSettings::default_for(station))
    }

    /// Change les réglages d'une gare (bornés).
    pub fn set(&mut self, settings: CoachSettings) {
        let s = CoachSettings {
            station: settings.station,
            departures: settings.departures.min(MAX_COACH_DEPARTURES),
            fare_cents: settings.fare_cents.min(MAX_COACH_FARE_CENTS),
        };
        match self.settings.iter_mut().find(|o| o.station == s.station) {
            Some(o) => *o = s,
            None => self.settings.push(s),
        }
    }

    /// Cars de chaque gare, dans l'ordre des gares.
    #[must_use]
    pub fn status(&self) -> &[CoachStatus] {
        &self.status
    }

    /// Cars de la gare `station`.
    #[must_use]
    pub fn status_of(&self, station: u32) -> Option<&CoachStatus> {
        self.status.iter().find(|s| s.station == station)
    }

    /// Cars en service, toutes gares confondues.
    #[must_use]
    pub fn running(&self) -> u32 {
        self.status.iter().map(|s| s.coaches).sum()
    }

    /// Entretien mensuel des cars en service (centimes).
    #[must_use]
    pub fn upkeep_cents(&self) -> i64 {
        i64::from(self.running()) * COACH_UPKEEP_CENTS
    }

    /// Trace les cars de chaque gare : `stations` = (identifiant, route au
    /// bord de laquelle elle est), `size` = taille de la carte (m).
    pub fn refresh(&mut self, network: &RoadNetwork, stations: &[(u32, Option<SegmentId>)], size: (Fixed, Fixed), now: Tick) {
        let exits = exits(network, size);
        self.status = stations
            .iter()
            .map(|&(station, road)| {
                let settings = self.settings(station);
                let mut status = CoachStatus {
                    station,
                    state: CoachState::Running,
                    route: Vec::new(),
                    exit: None,
                    one_way_ms: 0,
                    length_m: Fixed::ZERO,
                    departures: 0,
                    coaches: 0,
                    seats_per_day: 0,
                };
                let Some(road) = road else {
                    status.state = CoachState::NoRoad;
                    return status;
                };
                let Some((route, exit, ms)) = to_exit(network, road, &exits, now) else {
                    status.state = CoachState::NoExit;
                    return status;
                };
                status.length_m = route.iter().map(|(s, _)| network.segment(*s).map_or(Fixed::ZERO, |seg| seg.length_m)).fold(Fixed::ZERO, |a, b| a + b);
                (status.route, status.exit, status.one_way_ms) = (route, Some(exit), ms);
                if settings.departures == 0 {
                    status.state = CoachState::Off;
                    return status;
                }
                // Un car : aller, pause, retour, pause.
                let round = 2 * (ms + LAYOVER_MS);
                let most = u64::from(COACHES_PER_STATION) * 3_600_000 / round.max(1);
                let departures = u64::from(settings.departures).min(most.max(1));
                status.departures = departures as u32;
                status.coaches = (departures * round).div_ceil(3_600_000).clamp(1, u64::from(COACHES_PER_STATION)) as u32;
                status.seats_per_day = status.departures * SERVICE_HOURS * COACH_SEATS;
                status
            })
            .collect();
    }

    /// Voyageurs par jour de chaque gare qui roule, pour `population`
    /// habitants et `shop_jobs` emplois de commerce : la demande, réduite
    /// par le billet, est partagée selon les places, dans leur limite.
    #[must_use]
    pub fn flows(&self, population: u32, shop_jobs: u32) -> Vec<CoachFlow> {
        let running: Vec<&CoachStatus> = self.status.iter().filter(|s| s.state == CoachState::Running).collect();
        let seats: u64 = running.iter().map(|s| u64::from(s.seats_per_day)).sum();
        if seats == 0 {
            return Vec::new();
        }
        let outbound = u64::from(population) * OUTBOUND_PERMILLE / 1000;
        let visitors = (u64::from(population) * VISITORS_PER_RESIDENT_PERMILLE + u64::from(shop_jobs) * VISITORS_PER_SHOP_JOB_PERMILLE) / 1000;
        running
            .iter()
            .map(|s| {
                let fare = i64::from(self.settings(s.station).fare_cents);
                let factor = (1000 + (i64::from(DEFAULT_COACH_FARE_CENTS) - fare) * 1000 / FARE_SPAN_CENTS).clamp(0, 1500) as u64;
                let share = |demand: u64| (demand * factor / 1000 * u64::from(s.seats_per_day) / seats).min(u64::from(s.seats_per_day)) as u32;
                CoachFlow { station: s.station, outbound: share(outbound), visitors: share(visitors) }
            })
            .collect()
    }

    /// Demande commerciale ajoutée par `visitors` visiteurs par jour, pour
    /// `population` habitants (‰).
    #[must_use]
    pub fn visitor_bonus_permille(visitors: u32, population: u32) -> i64 {
        (i64::from(visitors) * 4_000 / i64::from(population.max(500))).min(VISITOR_BONUS_MAX_PERMILLE)
    }

    /// Passages de cars par heure sur chaque tronçon de leur route (aller et
    /// retour).
    #[must_use]
    pub fn passes(&self) -> Vec<(SegmentId, u32)> {
        self.status.iter().filter(|s| s.state == CoachState::Running).flat_map(|s| s.route.iter().map(move |(seg, _)| (*seg, 2 * s.departures))).collect()
    }
}

/// Point d'une sortie (pour le rendu).
#[must_use]
pub fn exit_point(network: &RoadNetwork, exit: NodeId) -> Option<Point> {
    network.node(exit).map(|n| n.pos)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::road::RoadSpec;

    fn at(x: i32, y: i32) -> Point {
        Point::new(Fixed::from_int(x), Fixed::from_int(y))
    }

    /// Une rue de 0 à 1 000 m, puis une autoroute jusqu'au bord ouest
    /// (impasse) ; une rue en cul-de-sac au milieu de la carte.
    fn roads() -> (RoadNetwork, SegmentId, SegmentId) {
        let mut n = RoadNetwork::new();
        let [a, b, c, d, e] = [at(2_000, 500), at(1_000, 500), at(200, 500), at(3_000, 3_000), at(3_200, 3_000)].map(|p| n.add_node(p));
        let street = n.connect(a, b, RoadSpec::TWO_WAY).expect("rue");
        n.connect(b, c, RoadSpec::HIGHWAY).expect("autoroute");
        let lost = n.connect(d, e, RoadSpec::TWO_WAY).expect("cul-de-sac");
        n.ensure_topology();
        (n, street, lost)
    }

    #[test]
    fn coaches_reach_the_highway_end_and_fill_by_fare() {
        let (n, street, lost) = roads();
        let size = (Fixed::from_int(4_000), Fixed::from_int(4_000));
        let exit = exits(&n, size);
        assert_eq!(exit.len(), 1, "seul le bout de l'autoroute sort");
        let mut c = Coaches::default();
        c.refresh(&n, &[(7, Some(street)), (8, Some(lost)), (9, None)], size, Tick::ZERO);
        let s = c.status_of(7).unwrap();
        assert_eq!(s.state, CoachState::Running);
        assert_eq!(s.route.last().map(|r| r.0), n.segments().find(|(_, g)| g.spec.class == RoadClass::Highway).map(|(id, _)| id));
        // Un tour (aller, retour, deux pauses) dure plus de 30 min : 2 cars.
        assert_eq!((s.departures, s.coaches), (2, 2));
        assert_eq!(s.seats_per_day, 2 * SERVICE_HOURS * COACH_SEATS);
        assert_eq!(c.status_of(8).map(|s| s.state), Some(CoachState::NoExit));
        assert_eq!(c.status_of(9).map(|s| s.state), Some(CoachState::NoRoad));
        // 10 000 habitants, 2 000 emplois de commerce : 60 départs, 70 visiteurs.
        let flow = c.flows(10_000, 2_000)[0];
        assert_eq!((flow.station, flow.outbound, flow.visitors), (7, 60, 70));
        // Billet plus cher : moins de monde ; zéro départ : rien.
        c.set(CoachSettings { station: 7, departures: 2, fare_cents: 3_000 });
        c.refresh(&n, &[(7, Some(street))], size, Tick::ZERO);
        assert_eq!(c.flows(10_000, 2_000)[0].outbound, 30);
        c.set(CoachSettings { station: 7, departures: 0, fare_cents: 3_000 });
        c.refresh(&n, &[(7, Some(street))], size, Tick::ZERO);
        assert_eq!(c.status_of(7).map(|s| s.state), Some(CoachState::Off));
        assert!(c.flows(10_000, 2_000).is_empty());
        assert_eq!(c.upkeep_cents(), 0);
    }

    #[test]
    fn departures_are_limited_by_the_coaches_and_settings_are_bounded() {
        let (n, street, _) = roads();
        let size = (Fixed::from_int(4_000), Fixed::from_int(4_000));
        let mut c = Coaches::default();
        c.set(CoachSettings { station: 1, departures: 200, fare_cents: 60_000 });
        assert_eq!(c.settings(1), CoachSettings { station: 1, departures: MAX_COACH_DEPARTURES, fare_cents: MAX_COACH_FARE_CENTS });
        c.refresh(&n, &[(1, Some(street))], size, Tick::ZERO);
        let s = c.status_of(1).unwrap();
        // Six cars, ≈ 31 min par tour : 11 départs par heure au plus.
        assert!(s.departures < u32::from(MAX_COACH_DEPARTURES) && s.departures >= 10, "{}", s.departures);
        assert_eq!(s.coaches, COACHES_PER_STATION);
        assert_eq!(c.upkeep_cents(), i64::from(COACHES_PER_STATION) * COACH_UPKEEP_CENTS);
    }

    #[test]
    fn visitors_help_trade_up_to_a_ceiling() {
        assert_eq!(Coaches::visitor_bonus_permille(0, 10_000), 0);
        assert_eq!(Coaches::visitor_bonus_permille(100, 10_000), 40);
        assert_eq!(Coaches::visitor_bonus_permille(100_000, 10_000), VISITOR_BONUS_MAX_PERMILLE);
        // Petite ville : au moins 500 habitants comptés.
        assert_eq!(Coaches::visitor_bonus_permille(10, 0), 80);
    }
}

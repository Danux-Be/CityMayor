//! Bateaux, lot T6 (règles 20 et plus ; étude : `docs/CS2_TRANSPORTS.md`).
//!
//! - **Eau navigable** ([`WaterMap`]) : les tuiles d'eau au repos d'au moins
//!   [`MIN_DEPTH_CM`] de fond (ni barrage, ni filet d'eau). Pas de graphe à
//!   tracer : les bateaux cherchent leur chemin de tuile en tuile (A*, huit
//!   voisines, sans couper les coins), au milieu du chenal autant que
//!   possible, puis en lignes droites d'eau libre.
//! - **Port de voyageurs** (`ServiceKind::FerryPort`) : au bord de l'eau, il
//!   pose son quai (un arrêt de ferry) sur l'eau navigable la plus proche de
//!   l'arrière du bâtiment et loge [`FERRIES_PER_PORT`] ferries. Relié par
//!   l'eau au bord de la carte, il envoie aussi des **navires** vers
//!   l'extérieur ([`Seaways`]), comme les trains intercités.
//! - **Embarcadères** : de petits quais posés sur la rive
//!   (`Command::BuildFerryPier`), arrêts des lignes de ferry.
//! - **Lignes de ferry** : comme les lignes de bus, d'un quai au suivant
//!   puis retour au premier, sur l'eau.
//! - **Marinas** (`ServiceKind::Marina`) : des pontons et des bateaux de
//!   plaisance ; elles louent leurs places, attirent des visiteurs et
//!   relèvent la valeur foncière autour d'elles.
//!
//! En entiers, dans l'ordre des tuiles ; recalculé quand l'eau, les quais ou
//! les ports changent.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::fixed::Fixed;
use crate::road::Point;

/// Fond minimal d'une tuile navigable (cm).
pub const MIN_DEPTH_CM: i32 = 200;
/// Embarcadère : coût, entretien mensuel (centimes).
pub const PIER_COST_CENTS: i64 = 400_000;
pub const PIER_UPKEEP_CENTS: i64 = 4_000;
/// Distance au plus du clic (ou de la rive) à l'eau navigable (m).
pub const PIER_REACH_M: i32 = 40;
/// Écart minimal entre deux quais de ferry (m).
pub const PIER_SPACING_M: i32 = 120;
/// Port et marina : eau navigable à cette distance au plus de l'arrière
/// du bâtiment (m).
pub const DOCK_REACH_M: i32 = 48;
/// Ferries logés par un port.
pub const FERRIES_PER_PORT: u32 = 4;
/// Places d'un ferry.
pub const SEATS: u32 = 300;
/// Vitesse (km/h) et arrêt à quai (ms).
pub const KPH: u64 = 25;
pub const DWELL_MS: u64 = 60_000;
/// Entretien mensuel (centimes) : ferry en service, port.
pub const UPKEEP_CENTS: i64 = 200_000;
pub const PORT_UPKEEP_CENTS: i64 = 300_000;
/// Billet d'une ligne neuve (centimes).
pub const DEFAULT_FARE_CENTS: u16 = 300;

/// Navires vers l'extérieur logés par un port, leurs places, leur vitesse
/// (km/h).
pub const SHIPS_PER_PORT: u32 = 2;
pub const SHIP_SEATS: u32 = 900;
const SHIP_KPH: u64 = 30;
/// Départs par heure d'un port neuf, et au plus.
pub const DEFAULT_SHIP_DEPARTURES: u8 = 1;
pub const MAX_SHIP_DEPARTURES: u8 = 4;
/// Billet (centimes) : par défaut, au plus, pas de réglage.
pub const DEFAULT_SHIP_FARE_CENTS: u16 = 2_500;
pub const MAX_SHIP_FARE_CENTS: u16 = 8_000;
pub const SHIP_FARE_STEP_CENTS: u16 = 250;
/// Entretien mensuel d'un navire en service (centimes : 6 000 $).
pub const SHIP_UPKEEP_CENTS: i64 = 600_000;
/// Escale au bout du trajet, avant le retour (ms).
const LAYOVER_MS: u64 = 1_800_000;
/// Habitants qui partent en bateau chaque jour (‰), visiteurs (‰ des
/// habitants, ‰ des emplois de commerce), au prix par défaut.
const OUTBOUND_PERMILLE: u64 = 4;
const VISITORS_PER_RESIDENT_PERMILLE: u64 = 2;
const VISITORS_PER_SHOP_JOB_PERMILLE: u64 = 15;
/// −100 % de voyageurs pour 60 $ de plus que le prix par défaut.
const FARE_SPAN_CENTS: i64 = 6_000;

/// Places d'une marina, loyer mensuel d'une place, entretien (centimes).
pub const MARINA_BERTHS: u32 = 36;
pub const BERTH_FEE_CENTS: i64 = 15_000;
pub const MARINA_UPKEEP_CENTS: i64 = 250_000;
/// Visiteurs par jour d'une marina : une base, plus 2 ‰ des habitants, au
/// plus [`MARINA_MAX_VISITORS`].
const MARINA_BASE_VISITORS: u32 = 60;
const MARINA_VISITORS_PERMILLE: u32 = 2;
pub const MARINA_MAX_VISITORS: u32 = 240;
/// Valeur foncière ajoutée au bord de la marina, nulle à
/// [`MARINA_REACH_M`].
pub const MARINA_BONUS_PERMILLE: i32 = 150;
pub const MARINA_REACH_M: i32 = 400;

/// Quai d'un port de voyageurs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dock {
    /// Identifiant du service (port).
    pub service: u32,
    /// Son arrêt de ferry.
    pub stop: u32,
    /// Sur l'eau navigable, et à l'arrière du port.
    pub dock: Point,
    pub shore: Point,
}

/// Visiteurs par jour d'une marina.
#[must_use]
pub fn marina_visitors(population: u32) -> u32 {
    (MARINA_BASE_VISITORS + population / 1000 * MARINA_VISITORS_PERMILLE).min(MARINA_MAX_VISITORS)
}

/// Valeur foncière ajoutée par les marinas (centres) à un point.
#[must_use]
pub fn marina_bonus(marinas: &[Point], at: Point) -> Fixed {
    let reach = i64::from(MARINA_REACH_M);
    let best = marinas.iter().map(|m| reach - i64::from(m.distance(at).floor_to_int())).max().unwrap_or(0).max(0);
    Fixed::from_raw(Fixed::from_permille(MARINA_BONUS_PERMILLE as u16).raw() * best / reach)
}

/// Durée d'un trajet de `length` mètres à `kph` (ms).
#[must_use]
pub fn sail_ms(length: Fixed, kph: u64) -> u64 {
    (length.raw().max(0) as u64 * 3_600 / kph.max(1)) >> crate::fixed::FRAC_BITS
}

/// Longueur d'une ligne brisée (m).
#[must_use]
pub fn length_of(points: &[Point]) -> Fixed {
    points.windows(2).map(|w| w[0].distance(w[1])).fold(Fixed::ZERO, |a, b| a + b)
}

/// Où l'on peut naviguer, tuile par tuile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WaterMap {
    width: u32,
    height: u32,
    tile_m: i32,
    /// Tuile navigable ?
    deep: Vec<bool>,
    /// Tuile navigable au bord du chenal (une voisine ne l'est pas).
    edge: Vec<bool>,
}

/// Coûts d'un pas droit, en diagonale, et en plus au bord du chenal.
const STEP: u32 = 10;
const DIAGONAL: u32 = 14;
const EDGE_PENALTY: u32 = 20;

impl WaterMap {
    /// Carte des tuiles navigables : `depth(i)` donne le fond d'eau de la
    /// tuile d'indice `i` (cm, `None` à sec).
    #[must_use]
    pub fn new(width: u32, height: u32, tile_m: i32, depth: impl Fn(usize) -> Option<i32>) -> Self {
        let n = width as usize * height as usize;
        let deep: Vec<bool> = (0..n).map(|i| depth(i).is_some_and(|d| d >= MIN_DEPTH_CM)).collect();
        let (w, h) = (width as i32, height as i32);
        let edge = (0..n)
            .map(|i| {
                let (x, y) = ((i % width as usize) as i32, (i / width as usize) as i32);
                deep[i]
                    && (-1..=1).any(|dy| {
                        (-1..=1).any(|dx| {
                            let (nx, ny) = (x + dx, y + dy);
                            // Le bord de la carte n'est pas une rive.
                            (0..w).contains(&nx) && (0..h).contains(&ny) && !deep[(ny * w + nx) as usize]
                        })
                    })
            })
            .collect();
        Self { width, height, tile_m: tile_m.max(1), deep, edge }
    }

    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    fn index(&self, x: i32, y: i32) -> Option<usize> {
        ((0..self.width as i32).contains(&x) && (0..self.height as i32).contains(&y)).then(|| (y * self.width as i32 + x) as usize)
    }

    /// La tuile `(x, y)` est-elle navigable ?
    #[must_use]
    pub fn is_deep(&self, x: i32, y: i32) -> bool {
        self.index(x, y).is_some_and(|i| self.deep[i])
    }

    fn tile_of(&self, p: Point) -> (i32, i32) {
        (p.x.floor_to_int().div_euclid(self.tile_m), p.y.floor_to_int().div_euclid(self.tile_m))
    }

    fn center(&self, i: usize) -> Point {
        let (x, y) = ((i % self.width as usize) as i32, (i / self.width as usize) as i32);
        Point::new(crate::tile_center_in(x, self.tile_m), crate::tile_center_in(y, self.tile_m))
    }

    /// Le point est-il sur l'eau navigable ?
    #[must_use]
    pub fn deep_at(&self, p: Point) -> bool {
        let (x, y) = self.tile_of(p);
        self.is_deep(x, y)
    }

    /// Centre de la tuile la plus proche de `p` (à `reach_m` au plus) qui
    /// passe `keep` ; à distance égale, la première dans l'ordre des tuiles.
    fn nearest(&self, p: Point, reach_m: i32, keep: impl Fn(usize) -> bool) -> Option<Point> {
        let (cx, cy) = self.tile_of(p);
        let r = reach_m / self.tile_m + 1;
        let reach = Fixed::from_int(reach_m);
        let mut best: Option<(Fixed, usize)> = None;
        for y in cy - r..=cy + r {
            for x in cx - r..=cx + r {
                let Some(i) = self.index(x, y) else { continue };
                if !keep(i) {
                    continue;
                }
                let d = self.center(i).distance(p);
                if d <= reach && best.is_none_or(|b| (d, i) < b) {
                    best = Some((d, i));
                }
            }
        }
        best.map(|(_, i)| self.center(i))
    }

    /// Eau navigable la plus proche (centre de tuile).
    #[must_use]
    pub fn nearest_deep(&self, p: Point, reach_m: i32) -> Option<Point> {
        self.nearest(p, reach_m, |i| self.deep[i])
    }

    /// Terre (ou eau trop basse) la plus proche (centre de tuile).
    #[must_use]
    pub fn nearest_shallow(&self, p: Point, reach_m: i32) -> Option<Point> {
        self.nearest(p, reach_m, |i| !self.deep[i])
    }

    /// Ligne droite d'eau libre de `a` à `b` (indices de tuiles) : les
    /// tuiles traversées sont navigables, et hors du bord du chenal sauf
    /// aux deux bouts.
    fn clear(&self, a: usize, b: usize) -> bool {
        let w = self.width as usize;
        let (ax, ay, bx, by) = ((a % w) as i64 * 4 + 2, (a / w) as i64 * 4 + 2, (b % w) as i64 * 4 + 2, (b / w) as i64 * 4 + 2);
        let n = (bx - ax).abs().max((by - ay).abs()).max(1);
        (0..=n).all(|k| {
            let (qx, qy) = (ax + (bx - ax) * k / n, ay + (by - ay) * k / n);
            let i = self.index(qx.div_euclid(4) as i32, qy.div_euclid(4) as i32);
            i.is_some_and(|i| self.deep[i] && (!self.edge[i] || i == a || i == b))
        })
    }

    /// A* de la tuile `start` à une tuile qui passe `goal` ; `h`, une
    /// estimation du reste qui ne surestime jamais. Tuiles parcourues, du
    /// départ à l'arrivée.
    fn search(&self, start: usize, goal: impl Fn(usize) -> bool, h: impl Fn(usize) -> u32) -> Option<Vec<usize>> {
        if !self.deep.get(start).copied().unwrap_or(false) {
            return None;
        }
        let n = self.deep.len();
        let w = self.width as i32;
        let mut cost = vec![u32::MAX; n];
        let mut came = vec![u32::MAX; n];
        let mut open = BinaryHeap::new();
        cost[start] = 0;
        open.push(Reverse((h(start), 0u32, start)));
        while let Some(Reverse((_, g, i))) = open.pop() {
            if g > cost[i] {
                continue;
            }
            if goal(i) {
                let mut path = vec![i];
                let mut at = i;
                while at != start {
                    at = came[at] as usize;
                    path.push(at);
                }
                path.reverse();
                return Some(path);
            }
            let (x, y) = ((i as i32) % w, (i as i32) / w);
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
                let Some(j) = self.index(x + dx, y + dy) else { continue };
                if !self.deep[j] {
                    continue;
                }
                let diagonal = dx != 0 && dy != 0;
                // Pas de coin coupé sur la rive.
                if diagonal && !(self.is_deep(x + dx, y) && self.is_deep(x, y + dy)) {
                    continue;
                }
                let step = if diagonal { DIAGONAL } else { STEP } + if self.edge[j] { EDGE_PENALTY } else { 0 };
                let next = g + step;
                if next < cost[j] {
                    cost[j] = next;
                    came[j] = i as u32;
                    open.push(Reverse((next + h(j), next, j)));
                }
            }
        }
        None
    }

    /// Tuiles d'un chemin → points : départ, lignes droites d'eau libre les
    /// plus longues possible, arrivée.
    fn pull(&self, tiles: &[usize]) -> Vec<Point> {
        let mut out = vec![self.center(tiles[0])];
        let mut i = 0;
        while i + 1 < tiles.len() {
            let mut j = i + 1;
            while j + 1 < tiles.len() && self.clear(tiles[i], tiles[j + 1]) {
                j += 1;
            }
            out.push(self.center(tiles[j]));
            i = j;
        }
        out
    }

    /// Chemin sur l'eau de `from` à `to` (centres de tuiles navigables).
    #[must_use]
    pub fn path(&self, from: Point, to: Point) -> Option<Vec<Point>> {
        let ((fx, fy), (tx, ty)) = (self.tile_of(from), self.tile_of(to));
        let (start, end) = (self.index(fx, fy)?, self.index(tx, ty)?);
        if start == end {
            return Some(vec![self.center(start)]);
        }
        let octile = |i: usize| {
            let (x, y) = ((i % self.width as usize) as i32, (i / self.width as usize) as i32);
            let (dx, dy) = ((x - tx).unsigned_abs(), (y - ty).unsigned_abs());
            STEP * dx.max(dy) + (DIAGONAL - STEP) * dx.min(dy)
        };
        let tiles = self.search(start, |i| i == end, octile)?;
        Some(self.pull(&tiles))
    }

    /// Chemin sur l'eau de `from` au bord de la carte le plus proche.
    #[must_use]
    pub fn to_edge(&self, from: Point) -> Option<Vec<Point>> {
        let (fx, fy) = self.tile_of(from);
        let start = self.index(fx, fy)?;
        let (w, h) = (self.width as i32, self.height as i32);
        let border = |i: usize| {
            let (x, y) = ((i % self.width as usize) as i32, (i / self.width as usize) as i32);
            x.min(y).min(w - 1 - x).min(h - 1 - y) as u32
        };
        let tiles = self.search(start, |i| border(i) == 0, |i| STEP * border(i))?;
        Some(self.pull(&tiles))
    }
}

/// Réglages des navires d'un port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShipSettings {
    /// Identifiant du service (port).
    pub port: u32,
    /// Départs par heure (0 : aucun).
    pub departures: u8,
    pub fare_cents: u16,
}

impl ShipSettings {
    /// Réglages d'un port jamais réglé.
    #[must_use]
    pub const fn default_for(port: u32) -> Self {
        Self { port, departures: DEFAULT_SHIP_DEPARTURES, fare_cents: DEFAULT_SHIP_FARE_CENTS }
    }
}

/// Pourquoi les navires d'un port ne partent pas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeawayState {
    Running,
    /// Zéro départ demandé.
    Off,
    /// Pas d'eau navigable du port au bord de la carte.
    NoExit,
}

impl SeawayState {
    pub const ALL: [Self; 3] = [Self::Running, Self::Off, Self::NoExit];

    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::Running => "seaway-state-running",
            Self::Off => "seaway-state-off",
            Self::NoExit => "seaway-state-no-exit",
        }
    }
}

/// Ce que font les navires d'un port.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeawayStatus {
    pub port: u32,
    pub state: SeawayState,
    /// Du quai du port au bord de la carte.
    pub route: Vec<Point>,
    /// Trajet du port au bord (ms, m).
    pub one_way_ms: u64,
    pub length_m: Fixed,
    /// Départs par heure assurés, navires en service, places par jour.
    pub departures: u32,
    pub ships: u32,
    pub seats_per_day: u32,
}

/// Voyageurs d'un port par jour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShipFlow {
    pub port: u32,
    pub outbound: u32,
    pub visitors: u32,
}

/// Navires vers l'extérieur de la ville.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seaways {
    settings: Vec<ShipSettings>,
    status: Vec<SeawayStatus>,
    /// Eau et ports du dernier calcul (`None` : à refaire).
    key: Option<(u64, Vec<(u32, Point)>)>,
}

impl Seaways {
    /// Réglages d'un port (ceux par défaut s'il n'a jamais été réglé).
    #[must_use]
    pub fn settings(&self, port: u32) -> ShipSettings {
        self.settings.iter().find(|s| s.port == port).copied().unwrap_or(ShipSettings::default_for(port))
    }

    /// Change les réglages d'un port (bornés).
    pub fn set(&mut self, settings: ShipSettings) {
        let s = ShipSettings {
            port: settings.port,
            departures: settings.departures.min(MAX_SHIP_DEPARTURES),
            fare_cents: settings.fare_cents.min(MAX_SHIP_FARE_CENTS),
        };
        match self.settings.iter_mut().find(|o| o.port == s.port) {
            Some(o) => *o = s,
            None => self.settings.push(s),
        }
        self.key = None;
    }

    #[must_use]
    pub fn status(&self) -> &[SeawayStatus] {
        &self.status
    }

    #[must_use]
    pub fn status_of(&self, port: u32) -> Option<&SeawayStatus> {
        self.status.iter().find(|s| s.port == port)
    }

    /// Navires en service, tous ports confondus.
    #[must_use]
    pub fn running(&self) -> u32 {
        self.status.iter().map(|s| s.ships).sum()
    }

    #[must_use]
    pub fn upkeep_cents(&self) -> i64 {
        i64::from(self.running()) * SHIP_UPKEEP_CENTS
    }

    /// Trace les navires de chaque port (identifiant, quai) jusqu'au bord de
    /// la carte ; `water_key` change quand l'eau change.
    pub fn refresh(&mut self, water: &WaterMap, water_key: u64, ports: &[(u32, Point)]) {
        let key = (water_key, ports.to_vec());
        if self.key.as_ref() == Some(&key) {
            return;
        }
        self.key = Some(key);
        self.status = ports
            .iter()
            .map(|&(port, dock)| {
                let settings = self.settings(port);
                let mut status = SeawayStatus {
                    port,
                    state: SeawayState::NoExit,
                    route: Vec::new(),
                    one_way_ms: 0,
                    length_m: Fixed::ZERO,
                    departures: 0,
                    ships: 0,
                    seats_per_day: 0,
                };
                let Some(route) = water.to_edge(dock) else { return status };
                status.length_m = length_of(&route);
                status.one_way_ms = sail_ms(status.length_m, SHIP_KPH);
                status.route = route;
                if settings.departures == 0 {
                    status.state = SeawayState::Off;
                    return status;
                }
                status.state = SeawayState::Running;
                let round = 2 * (status.one_way_ms + LAYOVER_MS);
                let most = u64::from(SHIPS_PER_PORT) * 3_600_000 / round.max(1);
                let departures = u64::from(settings.departures).min(most.max(1));
                status.departures = departures as u32;
                status.ships = (departures * round).div_ceil(3_600_000).clamp(1, u64::from(SHIPS_PER_PORT)) as u32;
                status.seats_per_day = status.departures * crate::coach::SERVICE_HOURS * SHIP_SEATS;
                status
            })
            .collect();
    }

    /// Voyageurs par jour de chaque port dont les navires partent : la
    /// demande, réduite par le billet, partagée selon les places.
    #[must_use]
    pub fn flows(&self, population: u32, shop_jobs: u32) -> Vec<ShipFlow> {
        let running: Vec<&SeawayStatus> = self.status.iter().filter(|s| s.state == SeawayState::Running).collect();
        let seats: u64 = running.iter().map(|s| u64::from(s.seats_per_day)).sum();
        if seats == 0 {
            return Vec::new();
        }
        let outbound = u64::from(population) * OUTBOUND_PERMILLE / 1000;
        let visitors = (u64::from(population) * VISITORS_PER_RESIDENT_PERMILLE + u64::from(shop_jobs) * VISITORS_PER_SHOP_JOB_PERMILLE) / 1000;
        running
            .iter()
            .map(|s| {
                let fare = i64::from(self.settings(s.port).fare_cents);
                let factor = (1000 + (i64::from(DEFAULT_SHIP_FARE_CENTS) - fare) * 1000 / FARE_SPAN_CENTS).clamp(0, 1500) as u64;
                let share = |demand: u64| (demand * factor / 1000 * u64::from(s.seats_per_day) / seats).min(u64::from(s.seats_per_day)) as u32;
                ShipFlow { port: s.port, outbound: share(outbound), visitors: share(visitors) }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: i32, y: i32) -> Point {
        Point::new(Fixed::from_int(x), Fixed::from_int(y))
    }

    /// Une carte de 40 × 20 tuiles de 8 m : un fleuve vertical (x 10 à 15)
    /// qui touche le bord sud, un lac fermé (x 25 à 32, y 5 à 12), une anse
    /// peu profonde (x 16 à 18, y 8).
    fn map() -> WaterMap {
        let (w, h) = (40u32, 20u32);
        WaterMap::new(w, h, 8, |i| {
            let (x, y) = ((i % w as usize) as i32, (i / w as usize) as i32);
            if (10..=15).contains(&x) {
                Some(400)
            } else if (25..=32).contains(&x) && (5..=12).contains(&y) {
                Some(300)
            } else if (16..=18).contains(&x) && y == 8 {
                Some(80)
            } else {
                None
            }
        })
    }

    #[test]
    fn boats_keep_to_deep_water_and_straighten_their_course() {
        let m = map();
        assert!(m.deep_at(at(100, 40)) && !m.deep_at(at(140, 68)) && !m.deep_at(at(60, 40)));
        let path = m.path(at(84, 4), at(124, 156)).expect("le long du fleuve");
        // Départ et arrivée au centre de leurs tuiles, tout le reste sur l'eau.
        assert_eq!((path[0], *path.last().unwrap()), (at(84, 4), at(124, 156)));
        assert!(path.iter().all(|p| m.deep_at(*p)));
        // Quelques lignes droites, pas une tuile par pas.
        assert!(path.len() <= 4, "{path:?}");
        let straight = at(84, 4).distance(at(124, 156));
        assert!(length_of(&path) >= straight && length_of(&path) < straight + Fixed::from_int(20));
        // Le lac fermé n'est pas joignable ; l'anse est trop basse.
        assert!(m.path(at(100, 40), at(220, 60)).is_none());
        assert!(m.path(at(100, 40), at(140, 68)).is_none());
    }

    #[test]
    fn piers_find_the_water_and_the_shore() {
        let m = map();
        // Clic sur la rive ouest : l'eau à 16 m au plus.
        let dock = m.nearest_deep(at(70, 42), PIER_REACH_M).expect("eau");
        assert_eq!(dock, at(84, 44));
        assert_eq!(m.nearest_shallow(dock, PIER_REACH_M), Some(at(76, 44)));
        assert!(m.nearest_deep(at(10, 40), PIER_REACH_M).is_none());
    }

    #[test]
    fn ships_sail_to_the_nearest_edge_and_fill_by_fare() {
        let m = map();
        let mut s = Seaways::default();
        s.refresh(&m, 1, &[(7, at(100, 40)), (8, at(220, 60))]);
        let open = s.status_of(7).expect("port");
        assert_eq!(open.state, SeawayState::Running);
        assert!(m.deep_at(*open.route.last().unwrap()));
        // Le lac ne mène nulle part.
        assert_eq!(s.status_of(8).map(|s| s.state), Some(SeawayState::NoExit));
        assert!(open.ships >= 1 && open.seats_per_day == u32::from(DEFAULT_SHIP_DEPARTURES) * crate::coach::SERVICE_HOURS * SHIP_SEATS);
        let flows = s.flows(20_000, 2_000);
        assert_eq!(flows.len(), 1);
        assert!(flows[0].outbound > 0 && flows[0].visitors > 0);
        s.set(ShipSettings { port: 7, departures: 1, fare_cents: MAX_SHIP_FARE_CENTS });
        s.refresh(&m, 1, &[(7, at(100, 40))]);
        assert!(s.flows(20_000, 2_000)[0].visitors < flows[0].visitors);
        s.set(ShipSettings { port: 7, departures: 0, fare_cents: 0 });
        s.refresh(&m, 1, &[(7, at(100, 40))]);
        assert_eq!(s.status_of(7).map(|s| s.state), Some(SeawayState::Off));
        assert!(s.flows(20_000, 2_000).is_empty() && s.upkeep_cents() == 0);
    }

    #[test]
    fn marinas_lift_land_value_nearby_only() {
        let marinas = [at(0, 0)];
        assert_eq!(marina_bonus(&marinas, at(0, 0)), Fixed::from_permille(150));
        assert!(marina_bonus(&marinas, at(200, 0)) < Fixed::from_permille(80));
        assert_eq!(marina_bonus(&marinas, at(500, 0)), Fixed::ZERO);
        assert_eq!(marina_bonus(&[], at(0, 0)), Fixed::ZERO);
        assert_eq!(marina_visitors(0), 60);
        assert_eq!(marina_visitors(10_000_000), MARINA_MAX_VISITORS);
    }
}

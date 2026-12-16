//! Trafic, lot 1 : itinéraires domicile → travail et charge des routes.
//!
//! - **Trajets** : chaque logement habité envoie ses actifs vers un lieu
//!   d'emploi (commerce ou industrie livré). Le choix est déterministe :
//!   quelques candidats tirés au sort selon les emplois, le plus proche
//!   l'emporte (on travaille plutôt près de chez soi).
//! - **Itinéraires** : A* sur le graphe orienté du réseau (sens uniques
//!   respectés, routes ouvertes seulement). Coût = temps de parcours
//!   (longueur / vitesse) + une pénalité par carrefour, en millisecondes
//!   entières : même monde → mêmes trajets, sur toutes les machines.
//! - **Mode** (règles 3 et plus) : marche ou voiture selon le temps de
//!   chacun, comme CS2. À pied à 1,4 m/s ; en voiture, le parcours plus le
//!   temps d'aller à la voiture et de se garer. Une part entière (‰) des
//!   actifs marche, d'autant plus que la marche est rapide en comparaison.
//!   Avant les règles 3, tous les actifs roulent.
//! - **Bus** (règles 15 et plus, [`crate::transit`]) : parmi ceux qui ne
//!   marchent pas, une part prend le bus si une ligne passe près des deux
//!   parcelles, d'autant plus que le bus est rapide face à la voiture
//!   ([`RIDE_SHARE`]) ; une ligne pleine renvoie les suivants vers la
//!   voiture. Les bus eux-mêmes chargent les routes de leur tracé.
//! - **Taxis** (règles 16 et plus) : parmi ceux qui restent, une part prend
//!   un taxi s'il y a une station à deux pas (ou la centrale), selon le
//!   temps perdu face à la voiture, prix compris ([`TAXI_SHARE`]) ; la
//!   flotte des dépôts a un temps de course limité, au-delà on reprend sa
//!   voiture. Les taxis chargent les routes comme des voitures ; les cars
//!   interurbains chargent la route de leur gare à la sortie.
//! - **Charge** : chaque route cumule les véhicules qui l'empruntent à
//!   l'heure de pointe, rapportés à sa capacité (voies × débit) ; et les
//!   piétons qui la longent.
//!
//! Le travail est étalé : un balayage traite au plus [`ROUTES_PER_TICK`]
//! trajets par tick ; la charge publiée est celle du dernier balayage complet.
//! Un balayage repart de zéro quand le réseau change.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

use crate::building::{BuildingKind, Buildings};
use crate::fixed::Fixed;
use crate::grid::Grid;
use crate::ids::{BuildingId, NodeId, SegmentId, TileId};
use crate::lots::LotLayer;
use crate::road::{Point, RoadClass, RoadNetwork};
use crate::time::Tick;
use crate::transit::Transit;

/// Trajets calculés par tick au plus.
pub const ROUTES_PER_TICK: usize = 64;
/// Pénalité de carrefour (ms).
const JUNCTION_PENALTY_MS: u64 = 4_000;
/// Part des habitants qui vont travailler à l'heure de pointe (‰). Avant
/// les règles 3, tous en voiture.
const COMMUTER_PERMILLE: u64 = 600;
/// Temps à pied (ms par mètre, 1,4 m/s).
const WALK_MS_PER_M: u64 = 714;
/// Aller à la voiture, se garer, revenir à pied (ms).
const PARKING_MS: u64 = 240_000;
/// Part des actifs qui marchent (‰) selon l'avance de la voiture (temps à
/// pied − temps en voiture, en s) : points d'une courbe, interpolée.
const WALK_SHARE: [(i64, i64); 6] = [(-300, 950), (0, 750), (250, 400), (500, 150), (900, 30), (1_500, 0)];
/// Part de ceux qui ne marchent pas qui prend le bus (‰) selon l'avance de
/// la voiture (temps en bus − temps en voiture, en s) : points d'une
/// courbe, interpolée.
const RIDE_SHARE: [(i64, i64); 7] = [(-900, 850), (-300, 650), (0, 450), (300, 250), (600, 110), (1_200, 20), (1_800, 0)];
/// Part de ceux qui restent qui prend un taxi (‰) selon l'avance de la
/// voiture (temps en taxi − temps en voiture, en s).
const TAXI_SHARE: [(i64, i64); 6] = [(-300, 100), (0, 60), (300, 30), (600, 12), (1_200, 3), (1_800, 0)];
/// Piétons par heure de pointe pour une vue « piétons » pleine.
pub const WALK_FULL_PER_HOUR: u32 = 400;
/// Débit d'une voie (véhicules / heure).
pub const LANE_CAPACITY_PER_HOUR: u32 = 900;
/// Candidats d'emploi tirés au sort par logement.
const JOB_CANDIDATES: usize = 6;

/// Un trajet domicile → travail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trip {
    pub home: BuildingId,
    pub work: BuildingId,
    /// Véhicules à l'heure de pointe.
    pub vehicles: u32,
    /// Actifs qui y vont à pied à l'heure de pointe.
    pub walkers: u32,
    /// Actifs qui y vont en bus (règles 15 et plus) : combien, et par quelle
    /// ligne (identifiant), de quel arrêt à quel arrêt (identifiants).
    pub riders: u32,
    pub ride: Option<(u32, u32, u32)>,
    /// Actifs qui y vont en taxi (règles 16 et plus), et la station de
    /// départ (identifiant ; `None` : la centrale).
    pub taxis: u32,
    pub taxi: Option<Option<u32>>,
    /// Actifs qui y vont à vélo (règles 33), par les pistes cyclables.
    pub cyclists: u32,
    /// Segments parcourus, dans l'ordre, avec le sens (`true` : de `a` vers `b`).
    pub route: Vec<(SegmentId, bool)>,
}

/// État du trafic.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Traffic {
    /// Empreinte du réseau, du bâti et des lignes de bus pour laquelle le
    /// balayage en cours vaut.
    signature: (u32, u32, u32, u32),
    /// Trajets à calculer (logement, actifs), dans l'ordre des logements.
    pending: Vec<(BuildingId, u32)>,
    cursor: usize,
    /// Charge du balayage en cours, par indice de segment : véhicules, piétons.
    building_load: Vec<u32>,
    building_walk: Vec<u32>,
    building_trips: Vec<Trip>,
    /// Voyageurs du balayage en cours : par ligne (indice), refusés faute
    /// de place par ligne, montées et descentes par arrêt (indice).
    building_riders: Vec<u32>,
    building_refused: Vec<u32>,
    building_boardings: Vec<u32>,
    building_alightings: Vec<u32>,
    /// Reste (‰) des parts de bus déjà arrondies : les petits trajets
    /// comptent ensemble au lieu de tomber tous à zéro.
    ride_carry: u64,
    /// Taxis du balayage en cours : courses, refusées, temps de course
    /// pris à la flotte (ms), recettes à l'heure de pointe (centimes), reste
    /// des parts arrondies.
    building_taxis: u32,
    building_taxi_refused: u32,
    building_taxi_ms: u64,
    building_taxi_cents: u64,
    taxi_carry: u64,
    /// Publiés : courses, refusées, temps de course, recettes.
    taxis: u32,
    taxi_refused: u32,
    taxi_ms: u64,
    taxi_cents: u64,
    /// Résultat publié (dernier balayage complet).
    riders: Vec<u32>,
    refused: Vec<u32>,
    boardings: Vec<u32>,
    alightings: Vec<u32>,
    load: Vec<u32>,
    walk: Vec<u32>,
    trips: Vec<Trip>,
    /// Trajets sans itinéraire (réseau coupé) au dernier balayage.
    unreachable: u32,
    /// Nombre de balayages publiés (change à chaque nouvelle charge).
    generation: u32,
    /// Prochain balayage (hors changement du réseau) : les trajets évoluent
    /// lentement, inutile de les recalculer en continu.
    next_sweep: u64,
}

/// Délai entre deux balayages complets (ticks, 10 s à 20 Hz).
const SWEEP_INTERVAL_TICKS: u64 = 200;

impl Traffic {
    /// Véhicules à l'heure de pointe sur un segment.
    #[must_use]
    pub fn load(&self, segment: SegmentId) -> u32 {
        self.load.get(segment.index()).copied().unwrap_or(0)
    }

    /// Piétons à l'heure de pointe le long d'un segment.
    #[must_use]
    pub fn walk_load(&self, segment: SegmentId) -> u32 {
        self.walk.get(segment.index()).copied().unwrap_or(0)
    }

    /// Actifs à pied et en voiture au dernier balayage.
    #[must_use]
    pub fn modes(&self) -> (u64, u64) {
        self.trips.iter().fold((0, 0), |(w, v), t| (w + u64::from(t.walkers), v + u64::from(t.vehicles)))
    }

    /// Actifs à vélo au dernier balayage (règles 33).
    #[must_use]
    pub fn cyclists(&self) -> u64 {
        self.trips.iter().map(|t| u64::from(t.cyclists)).sum()
    }

    /// Actifs en bus au dernier balayage.
    #[must_use]
    pub fn riders(&self) -> u64 {
        self.riders.iter().map(|r| u64::from(*r)).sum()
    }

    /// Voyageurs de la ligne d'indice `line` à l'heure de pointe, et ceux
    /// qu'elle a dû laisser à la voiture faute de place.
    #[must_use]
    pub fn line_riders(&self, line: usize) -> (u32, u32) {
        (self.riders.get(line).copied().unwrap_or(0), self.refused.get(line).copied().unwrap_or(0))
    }

    /// Courses en taxi à l'heure de pointe, et celles refusées faute de
    /// taxis libres.
    #[must_use]
    pub const fn taxi_trips(&self) -> (u32, u32) {
        (self.taxis, self.taxi_refused)
    }

    /// Taxis occupés à l'heure de pointe (temps de course / une heure).
    #[must_use]
    pub const fn busy_taxis(&self) -> u32 {
        self.taxi_ms.div_ceil(3_600_000) as u32
    }

    /// Recettes des courses de l'heure de pointe (centimes).
    #[must_use]
    pub const fn taxi_fares_cents(&self) -> u64 {
        self.taxi_cents
    }

    /// Montées et descentes à l'arrêt d'indice `stop` à l'heure de pointe.
    #[must_use]
    pub fn stop_use(&self, stop: usize) -> (u32, u32) {
        (self.boardings.get(stop).copied().unwrap_or(0), self.alightings.get(stop).copied().unwrap_or(0))
    }

    /// Charge rapportée à la capacité (1 = saturé), 0 si inconnue.
    #[must_use]
    pub fn saturation(&self, network: &RoadNetwork, segment: SegmentId) -> Fixed {
        let Some(seg) = network.segment(segment) else { return Fixed::ZERO };
        // Voies de bus (règles 33) : une voie de moins par sens pour les
        // voitures, s'il en reste une.
        let lanes = if network.profile_effects() && seg.spec.features.has(crate::road::RoadFeatures::BUS) {
            let less = |n: u8| if n > 1 { n - 1 } else { n };
            less(seg.spec.forward_lanes) + less(seg.spec.backward_lanes)
        } else {
            seg.spec.total_lanes()
        };
        let capacity = u32::from(lanes.max(1)) * LANE_CAPACITY_PER_HOUR;
        Fixed::from_ratio(self.load(segment).min(i32::MAX as u32) as i32, capacity as i32)
    }

    /// Trajets du dernier balayage complet.
    #[must_use]
    pub fn trips(&self) -> &[Trip] {
        &self.trips
    }

    /// Nombre de balayages publiés.
    #[must_use]
    pub const fn generation(&self) -> u32 {
        self.generation
    }

    /// Trajets sans itinéraire au dernier balayage.
    #[must_use]
    pub const fn unreachable(&self) -> u32 {
        self.unreachable
    }

    /// Avance d'un pas : recommence si le réseau ou le bâti a changé, calcule
    /// au plus [`ROUTES_PER_TICK`] trajets, publie la charge en fin de
    /// balayage.
    pub fn step(&mut self, network: &RoadNetwork, buildings: &Buildings, lots: &LotLayer, now: Tick, rules: u32, transit: Option<&Transit>) {
        let open = network.segments().filter(|(_, s)| s.is_open(now)).count() as u32;
        let signature = (network.live_segments(), open, buildings.live_count(), transit.map_or(0, Transit::revision));
        let idle = self.pending.is_empty() && self.cursor == 0;
        if signature != self.signature || (idle && now.raw() >= self.next_sweep) {
            self.restart(signature, network, buildings, transit);
            self.next_sweep = now.raw() + SWEEP_INTERVAL_TICKS;
        }
        if self.pending.is_empty() {
            return;
        }
        let jobs = JobIndex::new(buildings, lots);
        let mut done = 0;
        while done < ROUTES_PER_TICK && self.cursor < self.pending.len() {
            let (home, commuters) = self.pending[self.cursor];
            self.cursor += 1;
            done += 1;
            let Some(work) = jobs.pick(buildings, lots, home) else { continue };
            match route(network, lots, buildings, home, work, now) {
                Some(path) => {
                    let (from, to) = (lot_center(buildings, lots, home), lot_center(buildings, lots, work));
                    let walkers = if rules < 3 {
                        0
                    } else {
                        // Sur une seule rue : d'une parcelle à l'autre.
                        let apart = from.zip(to).map(|(a, b)| a.distance(b));
                        walkers(network, &path, apart, commuters)
                    };
                    let (riders, ride) = match (transit, from, to) {
                        (Some(t), Some(a), Some(b)) => self.ride(t, network, &path, a, b, commuters - walkers),
                        _ => (0, None),
                    };
                    let (taxis, taxi) = match (transit, from) {
                        (Some(t), Some(a)) => self.taxi(t, network, &path, a, commuters - walkers - riders),
                        _ => (0, None),
                    };
                    let cyclists = cyclists(network, &path, commuters - walkers - riders - taxis);
                    let vehicles = commuters - walkers - riders - taxis - cyclists;
                    for (segment, _) in &path {
                        if let Some(slot) = self.building_load.get_mut(segment.index()) {
                            *slot = slot.saturating_add(vehicles + taxis);
                        }
                        if let Some(slot) = self.building_walk.get_mut(segment.index()) {
                            *slot = slot.saturating_add(walkers);
                        }
                    }
                    // Les voyageurs vont à pied à l'arrêt, dans leur rue.
                    if riders > 0 {
                        for (segment, _) in [path[0], path[path.len() - 1]] {
                            if let Some(slot) = self.building_walk.get_mut(segment.index()) {
                                *slot = slot.saturating_add(riders);
                            }
                        }
                    }
                    self.building_trips.push(Trip { home, work, vehicles, walkers, riders, ride, taxis, taxi, cyclists, route: path });
                }
                None => self.unreachable += 1,
            }
        }
        if self.cursor >= self.pending.len() && !self.pending.is_empty() {
            // Les bus chargent les routes de leur tracé (passages par heure).
            if let Some(t) = transit {
                for status in (0..t.lines().len()).filter_map(|i| t.status(i)) {
                    let Some(route) = status.route.as_ref().filter(|_| status.running > 0) else { continue };
                    let passes = (u64::from(status.running) * 3_600_000 / route.cycle_ms().max(1)).min(u64::from(u32::MAX)) as u32;
                    for (segment, _) in &route.route[..route.route.len().saturating_sub(1)] {
                        if let Some(slot) = self.building_load.get_mut(segment.index()) {
                            *slot = slot.saturating_add(passes);
                        }
                    }
                }
                // Cars interurbains : de la gare à la sortie, aller et retour.
                for (segment, passes) in t.coaches().passes() {
                    if let Some(slot) = self.building_load.get_mut(segment.index()) {
                        *slot = slot.saturating_add(passes);
                    }
                }
            }
            // Balayage complet : on publie, et on recommence au prochain pas
            // (les occupants évoluent).
            self.load = std::mem::take(&mut self.building_load);
            self.walk = std::mem::take(&mut self.building_walk);
            self.trips = std::mem::take(&mut self.building_trips);
            self.riders = std::mem::take(&mut self.building_riders);
            self.refused = std::mem::take(&mut self.building_refused);
            self.boardings = std::mem::take(&mut self.building_boardings);
            self.alightings = std::mem::take(&mut self.building_alightings);
            (self.taxis, self.taxi_refused, self.taxi_ms, self.taxi_cents) =
                (self.building_taxis, self.building_taxi_refused, self.building_taxi_ms, self.building_taxi_cents);
            self.generation = self.generation.wrapping_add(1);
            self.pending.clear();
            self.cursor = 0;
        }
    }

    /// Voyageurs en bus parmi `drivers` (ceux qui ne marchent pas) : la
    /// meilleure ligne, selon l'avance de la voiture, dans la limite de ses
    /// places.
    fn ride(
        &mut self,
        transit: &Transit,
        network: &RoadNetwork,
        path: &[(SegmentId, bool)],
        from: Point,
        to: Point,
        drivers: u32,
    ) -> (u32, Option<(u32, u32, u32)>) {
        if drivers == 0 {
            return (0, None);
        }
        let Some(ride) = transit.best_ride(from, to) else { return (0, None) };
        let drive_ms = path.iter().fold(PARKING_MS, |ms, (segment, forward)| ms + leg_ms(network, *segment, *forward));
        let lead_s = ride.total_ms as i64 / 1000 - drive_ms as i64 / 1000;
        let wanted = u64::from(drivers) * share_permille(&RIDE_SHARE, lead_s) + self.ride_carry;
        self.ride_carry = wanted % 1000;
        let wished = (wanted / 1000) as u32;
        let capacity = transit.status(ride.line).map_or(0, |s| s.capacity);
        let (Some(used), Some(refused)) = (self.building_riders.get_mut(ride.line), self.building_refused.get_mut(ride.line)) else { return (0, None) };
        let riders = wished.min(capacity.saturating_sub(*used));
        *used += riders;
        *refused += wished - riders;
        if riders == 0 {
            return (0, None);
        }
        if let Some(slot) = self.building_boardings.get_mut(ride.board) {
            *slot += riders;
        }
        if let Some(slot) = self.building_alightings.get_mut(ride.alight) {
            *slot += riders;
        }
        let id = |i: usize| transit.stops().get(i).map_or(0, |s| s.id);
        (riders, Some((transit.lines()[ride.line].id, id(ride.board), id(ride.alight))))
    }

    /// Courses en taxi parmi `drivers` (ceux qui n'ont ni marché ni pris le
    /// bus) : selon le temps perdu face à la voiture, dans la limite du temps
    /// de course de la flotte. Chaque voyageur a son taxi.
    fn taxi(&mut self, transit: &Transit, network: &RoadNetwork, path: &[(SegmentId, bool)], from: Point, drivers: u32) -> (u32, Option<Option<u32>>) {
        if drivers == 0 || !transit.taxis_on() {
            return (0, None);
        }
        let drive_ms = path.iter().fold(0, |ms, (segment, forward)| ms + leg_ms(network, *segment, *forward));
        let meters: u64 =
            path.iter().map(|(segment, _)| network.segment(*segment).map_or(0, |s| (s.length_m.raw().max(0) as u64) >> crate::fixed::FRAC_BITS)).sum();
        let Some(ride) = transit.best_taxi(from, drive_ms, meters) else { return (0, None) };
        let lead_s = ride.total_ms as i64 / 1000 - (drive_ms + PARKING_MS) as i64 / 1000;
        let wanted = u64::from(drivers) * share_permille(&TAXI_SHARE, lead_s) + self.taxi_carry;
        self.taxi_carry = wanted % 1000;
        let wished = (wanted / 1000) as u32;
        if wished == 0 {
            return (0, None);
        }
        let each = 2 * drive_ms + crate::transit::TAXI_PICKUP_MS;
        let room = (u64::from(transit.taxi_fleet()) * 3_600_000).saturating_sub(self.building_taxi_ms);
        let taxis = (room / each.max(1)).min(u64::from(wished)) as u32;
        self.building_taxi_refused += wished - taxis;
        if taxis == 0 {
            return (0, None);
        }
        self.building_taxis += taxis;
        self.building_taxi_ms += u64::from(taxis) * each;
        self.building_taxi_cents += u64::from(taxis) * u64::from(ride.fare_cents);
        if let Some(slot) = ride.stand.and_then(|i| self.building_boardings.get_mut(i)) {
            *slot += taxis;
        }
        let stand = ride.stand.and_then(|i| transit.stops().get(i)).map(|s| s.id);
        (taxis, Some(stand))
    }

    fn restart(&mut self, signature: (u32, u32, u32, u32), network: &RoadNetwork, buildings: &Buildings, transit: Option<&Transit>) {
        self.signature = signature;
        self.pending = buildings
            .iter()
            .filter(|(_, b)| b.is_household() && b.complete && b.occupants > 0)
            .map(|(id, b)| (id, ((u64::from(b.occupants) * COMMUTER_PERMILLE).div_ceil(1000)) as u32))
            .collect();
        self.cursor = 0;
        self.building_load = vec![0; network.segment_slots()];
        self.building_walk = vec![0; network.segment_slots()];
        self.building_trips.clear();
        let (lines, stops) = transit.map_or((0, 0), |t| (t.lines().len(), t.stops().len()));
        self.building_riders = vec![0; lines];
        self.building_refused = vec![0; lines];
        self.building_boardings = vec![0; stops];
        self.building_alightings = vec![0; stops];
        self.ride_carry = 0;
        (self.building_taxis, self.building_taxi_refused, self.building_taxi_ms, self.building_taxi_cents, self.taxi_carry) = (0, 0, 0, 0, 0);
        self.unreachable = 0;
    }

    /// Charge par tuile (vue d'information) : saturation maximale des routes
    /// qui la traversent.
    #[must_use]
    pub fn tile_saturation(&self, network: &RoadNetwork, width: u32, height: u32, tile_size_m: i32) -> Grid<Fixed> {
        self.tiles(network, width, height, tile_size_m, |id| self.saturation(network, id))
    }

    /// Piétons par tuile (vue d'information) : la rue la plus fréquentée qui
    /// la traverse, rapportée à [`WALK_FULL_PER_HOUR`] (plafonnée à 1).
    #[must_use]
    pub fn tile_walking(&self, network: &RoadNetwork, width: u32, height: u32, tile_size_m: i32) -> Grid<Fixed> {
        self.tiles(network, width, height, tile_size_m, |id| Fixed::from_ratio(self.walk_load(id).min(WALK_FULL_PER_HOUR) as i32, WALK_FULL_PER_HOUR as i32))
    }

    pub(crate) fn tiles(&self, network: &RoadNetwork, width: u32, height: u32, tile_size_m: i32, value_of: impl Fn(SegmentId) -> Fixed) -> Grid<Fixed> {
        let mut grid = Grid::new_filled(width, height, Fixed::ZERO);
        let mut samples = Vec::new();
        for (id, seg) in network.segments() {
            let value = value_of(id);
            if value.is_zero() {
                continue;
            }
            seg.curve.sample_into((seg.length_m.ceil_to_int().max(1) as u32 / 4).max(2), &mut samples);
            for p in &samples {
                let (x, y) = (p.x.floor_to_int() / tile_size_m, p.y.floor_to_int() / tile_size_m);
                if x < 0 || y < 0 {
                    continue;
                }
                if let Some(tile) = grid.tile_at(x as u32, y as u32) {
                    if let Some(cell) = grid.get_mut(tile) {
                        if *cell < value {
                            *cell = value;
                        }
                    }
                }
            }
        }
        grid
    }
}

/// Lieux d'emploi livrés, avec leurs places, pour le tirage des trajets.
struct JobIndex {
    /// (bâtiment, emplois cumulés).
    cumulative: Vec<(BuildingId, u64)>,
    total: u64,
}

impl JobIndex {
    fn new(buildings: &Buildings, lots: &LotLayer) -> Self {
        let mut cumulative = Vec::new();
        let mut total = 0u64;
        for (id, b) in buildings.iter() {
            if b.complete && !b.is_household() && matches!(b.kind, BuildingKind::Shop | BuildingKind::Factory) && lots.at(b.tile).is_some() {
                total += u64::from(b.capacity.max(1));
                cumulative.push((id, total));
            }
        }
        Self { cumulative, total }
    }

    /// Lieu de travail d'un logement : quelques candidats tirés selon les
    /// emplois, le plus proche l'emporte.
    fn pick(&self, buildings: &Buildings, lots: &LotLayer, home: BuildingId) -> Option<BuildingId> {
        if self.total == 0 {
            return None;
        }
        let from = lot_center(buildings, lots, home)?;
        let mut best: Option<(Fixed, BuildingId)> = None;
        for k in 0..JOB_CANDIDATES {
            let roll = mix(u64::from(home.raw()) << 8 | k as u64) % self.total;
            let i = self.cumulative.partition_point(|(_, c)| *c <= roll);
            let Some(&(id, _)) = self.cumulative.get(i) else { continue };
            let Some(to) = lot_center(buildings, lots, id) else { continue };
            let d = from.distance(to);
            if best.is_none_or(|(bd, bid)| d < bd || (d == bd && id.raw() < bid.raw())) {
                best = Some((d, id));
            }
        }
        best.map(|(_, id)| id)
    }
}

fn lot_center(buildings: &Buildings, lots: &LotLayer, id: BuildingId) -> Option<Point> {
    let tile: TileId = buildings.get(id)?.tile;
    lots.at(tile).map(|l| l.center)
}

/// Mélange entier (SplitMix64) : tirages déterministes.
fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// Actifs qui vont à pied, sur `commuters`, pour un itinéraire : selon
/// l'avance de la voiture ([`WALK_SHARE`]).
/// `apart` : distance entre les deux parcelles, qui suffit quand elles
/// donnent sur la même rue.
fn walkers(network: &RoadNetwork, path: &[(SegmentId, bool)], apart: Option<Fixed>, commuters: u32) -> u32 {
    let (mut meters, mut drive_ms) = (0u64, PARKING_MS);
    for (segment, forward) in path {
        if let Some(seg) = network.segment(*segment) {
            meters += seg.length_m.raw().max(0) as u64 >> crate::fixed::FRAC_BITS;
        }
        drive_ms += leg_ms(network, *segment, *forward);
    }
    let apart = apart.map_or(0, |d| d.raw().max(0) as u64 >> crate::fixed::FRAC_BITS);
    if path.len() < 2 {
        meters = apart;
    } else if let (Some(first), Some(last)) = (network.segment(path[0].0), network.segment(path[path.len() - 1].0)) {
        // Départ et arrivée au milieu des segments d'extrémité (jamais moins
        // qu'à vol d'oiseau).
        let ends = (first.length_m.raw().max(0) as u64 + last.length_m.raw().max(0) as u64) >> (crate::fixed::FRAC_BITS + 1);
        meters = meters.saturating_sub(ends).max(apart);
    }
    let lead_s = (meters * WALK_MS_PER_M) as i64 / 1000 - drive_ms as i64 / 1000;
    (u64::from(commuters) * walk_share_permille(lead_s) / 1000) as u32
}

/// Trajet le plus long fait à vélo (m).
pub const BIKE_MAX_M: u64 = 4_000;

/// Cyclistes parmi `drivers` (règles 33) : sur un trajet de moins de
/// [`BIKE_MAX_M`] dont la moitié au moins suit des pistes cyclables, une
/// part qui croît avec la part de piste (jusqu'à 30 %).
fn cyclists(network: &RoadNetwork, path: &[(SegmentId, bool)], drivers: u32) -> u32 {
    if !network.profile_effects() || drivers == 0 {
        return 0;
    }
    let (mut meters, mut on_bike) = (0u64, 0u64);
    for (segment, _) in path {
        if let Some(seg) = network.segment(*segment) {
            let m = seg.length_m.raw().max(0) as u64 >> crate::fixed::FRAC_BITS;
            meters += m;
            if seg.spec.features.has(crate::road::RoadFeatures::BIKE) {
                on_bike += m;
            }
        }
    }
    if meters == 0 || meters > BIKE_MAX_M || on_bike * 2 < meters {
        return 0;
    }
    (u64::from(drivers) * 300 * on_bike / meters / 1000) as u32
}

/// Part qui marche (‰) quand la voiture a `lead_s` secondes d'avance.
fn walk_share_permille(lead_s: i64) -> u64 {
    share_permille(&WALK_SHARE, lead_s)
}

/// Valeur (‰) d'une courbe par points, interpolée, en `lead_s`.
fn share_permille(curve: &[(i64, i64)], lead_s: i64) -> u64 {
    let (first, last) = (curve[0], curve[curve.len() - 1]);
    if lead_s <= first.0 {
        return first.1 as u64;
    }
    if lead_s >= last.0 {
        return last.1 as u64;
    }
    let k = curve.windows(2).position(|w| lead_s < w[1].0).unwrap_or(0);
    let ((x0, y0), (x1, y1)) = (curve[k], curve[k + 1]);
    (y0 + (y1 - y0) * (lead_s - x0) / (x1 - x0)) as u64
}

/// Temps de parcours d'un segment (ms).
pub(crate) fn travel_ms(network: &RoadNetwork, segment: SegmentId) -> u64 {
    let Some(seg) = network.segment(segment) else { return u64::MAX / 4 };
    // t (ms) = 3,6 × longueur (mm) / vitesse (km/h).
    let millimeters = (seg.length_m.raw().max(0) as u64 * 1000) >> crate::fixed::FRAC_BITS;
    // Sur une autoroute (règles 31), on s'insère ou on sort par une voie
    // d'accélération ou de décélération : pas d'arrêt.
    let penalty = if network.free_merges() && seg.spec.class == RoadClass::Highway { 0 } else { JUNCTION_PENALTY_MS };
    millimeters * 36 / (10 * u64::from(car_kph(network, segment, seg.spec))) + penalty
}

/// [`route_between`] à partir des règles 35 : la recherche suit les
/// tronçons parcourus (état : segment et sens), pour compter le mouvement à
/// chaque nœud ([`RoadNetwork::movement_ms`]) : tourner à gauche attend,
/// et peut être interdit ; pas de demi-tour hors des impasses.
fn route_by_legs(network: &RoadNetwork, from: SegmentId, to: (SegmentId, Point), now: Tick) -> Option<Vec<(SegmentId, bool)>> {
    let (to, target) = to;
    let to_seg = network.segment(to)?;
    let from_seg = network.segment(from)?;
    let key = |segment: SegmentId, forward: bool| u64::from(segment.raw()) * 2 + u64::from(forward);
    let unkey = |k: u64| (SegmentId::new((k / 2) as u32), k % 2 == 1);
    // Heuristique : du nœud d'arrivée du tronçon à la cible, à 120 km/h.
    let heuristic = |segment: SegmentId, forward: bool| -> u64 {
        network.segment(segment).and_then(|s| network.node(if forward { s.b } else { s.a })).map_or(0, |node| {
            let d = node.pos.distance(target);
            (d.raw().max(0) as u64 * 30) >> crate::fixed::FRAC_BITS
        })
    };
    let mut best: HashMap<u64, u64> = HashMap::new();
    let mut came: HashMap<u64, u64> = HashMap::new();
    let mut open: BinaryHeap<Reverse<(u64, u64)>> = BinaryHeap::new();
    for forward in [true, false] {
        let lanes = if forward { from_seg.spec.forward_lanes } else { from_seg.spec.backward_lanes };
        if lanes > 0 {
            let g = leg_ms(network, from, forward) / 2;
            best.insert(key(from, forward), g);
            open.push(Reverse((g + heuristic(from, forward), key(from, forward))));
        }
    }
    // Arrivée : entrer sur le segment visé dans un sens permis.
    let goal = |segment: SegmentId, forward: bool| segment == to && if forward { to_seg.spec.forward_lanes > 0 } else { to_seg.spec.backward_lanes > 0 };
    let mut reached = None;
    let mut expanded = 0u32;
    while let Some(Reverse((f, k))) = open.pop() {
        let (segment, forward) = unkey(k);
        let g = best.get(&k).copied().unwrap_or(u64::MAX);
        let is_goal = goal(segment, forward) && came.contains_key(&k);
        if f > g + if is_goal { 0 } else { heuristic(segment, forward) } {
            continue; // entrée périmée
        }
        if is_goal {
            reached = Some(k);
            break;
        }
        expanded += 1;
        if expanded > 100_000 {
            return None;
        }
        let Some(seg) = network.segment(segment) else { continue };
        let node = if forward { seg.b } else { seg.a };
        for edge in network.neighbors(node) {
            let Some(next) = network.segment(edge.segment) else { continue };
            if !next.is_open(now) {
                continue;
            }
            let next_forward = edge.from == next.a;
            let Some(turn) = network.movement_ms((segment, forward), (edge.segment, next_forward)) else { continue };
            let nk = key(edge.segment, next_forward);
            // Le segment visé : on y entre, sans le parcourir.
            let (cost, h) = if goal(edge.segment, next_forward) {
                (g + turn, 0)
            } else if edge.segment == to {
                continue;
            } else {
                (g + turn + leg_ms(network, edge.segment, next_forward), heuristic(edge.segment, next_forward))
            };
            if best.get(&nk).is_none_or(|b| cost < *b) {
                best.insert(nk, cost);
                came.insert(nk, k);
                open.push(Reverse((cost + h, nk)));
            }
        }
    }
    let mut cur = reached?;
    let mut path = vec![unkey(cur)];
    while let Some(&prev) = came.get(&cur) {
        path.push(unkey(prev));
        cur = prev;
        if path.len() > 100_000 {
            return None;
        }
    }
    path.reverse();
    Some(path)
}

/// Temps pour parcourir un segment dans un sens (ms), attente au
/// carrefour d'arrivée comprise : selon son régime et sa charge à partir des
/// règles 34, sinon comme [`travel_ms`].
pub(crate) fn leg_ms(network: &RoadNetwork, segment: SegmentId, forward: bool) -> u64 {
    if !network.junction_controls() {
        return travel_ms(network, segment);
    }
    let Some(seg) = network.segment(segment) else { return u64::MAX / 4 };
    let millimeters = (seg.length_m.raw().max(0) as u64 * 1000) >> crate::fixed::FRAC_BITS;
    millimeters * 36 / (10 * u64::from(car_kph(network, segment, seg.spec))) + u64::from(network.wait_ms(segment, forward))
}

/// Vitesse des voitures sur un type de route (km/h) : le stationnement
/// la freine de 10 km/h (règles 33).
#[must_use]
pub fn car_kph(network: &RoadNetwork, segment: SegmentId, spec: crate::road::RoadSpec) -> u16 {
    let kph = spec.speed_kph.max(1);
    let kph = if network.profile_effects() && spec.features.has(crate::road::RoadFeatures::PARKING) { kph.saturating_sub(10).max(20) } else { kph };
    // Chaussée usée (règles 37) : plus lente à partir de mi-usure.
    let slow = network.wear_slowdown_percent(segment);
    if slow == 0 { kph } else { ((u32::from(kph) * (100 - slow.min(90)) / 100) as u16).max(5) }
}

/// Itinéraire d'un logement à un lieu de travail : on quitte la parcelle
/// par sa route (vers l'un ou l'autre bout, selon les sens permis) et on
/// arrive par la route de la parcelle d'arrivée.
pub fn route(network: &RoadNetwork, lots: &LotLayer, buildings: &Buildings, home: BuildingId, work: BuildingId, now: Tick) -> Option<Vec<(SegmentId, bool)>> {
    let from_lot = lots.at(buildings.get(home)?.tile)?;
    let to_lot = lots.at(buildings.get(work)?.tile)?;
    route_between(network, from_lot.segment, (to_lot.segment, to_lot.center), now)
}

/// Itinéraire d'une route à une autre (`to` : segment d'arrivée et point
/// visé, pour l'heuristique) : un service et un bâtiment, par exemple.
pub fn route_between(network: &RoadNetwork, from: SegmentId, to: (SegmentId, Point), now: Tick) -> Option<Vec<(SegmentId, bool)>> {
    let (to, target) = to;
    let (from_seg, to_seg) = (network.segment(from)?, network.segment(to)?);
    if !from_seg.is_open(now) || !to_seg.is_open(now) {
        return None;
    }
    if from == to {
        return Some(vec![(from, from_seg.spec.forward_lanes > 0)]);
    }
    if network.turn_rules() {
        return route_by_legs(network, from, (to, target), now);
    }
    // Départs : les bouts du segment de départ atteignables depuis la parcelle.
    let half = travel_ms(network, from) / 2;
    let mut starts: Vec<(NodeId, bool)> = Vec::new();
    if from_seg.spec.forward_lanes > 0 {
        starts.push((from_seg.b, true));
    }
    if from_seg.spec.backward_lanes > 0 {
        starts.push((from_seg.a, false));
    }
    // Arrivées : bouts d'où l'on peut entrer sur le segment d'arrivée.
    let mut goals: HashMap<u32, bool> = HashMap::new();
    if to_seg.spec.forward_lanes > 0 {
        goals.insert(to_seg.a.raw(), true);
    }
    if to_seg.spec.backward_lanes > 0 {
        goals.insert(to_seg.b.raw(), false);
    }
    // Borne inférieure admissible : la distance à vol d'oiseau à 120 km/h
    // (30 ms par mètre).
    let heuristic = |n: NodeId| -> u64 {
        network.node(n).map_or(0, |node| {
            let d = node.pos.distance(target);
            (d.raw().max(0) as u64 * 30) >> crate::fixed::FRAC_BITS
        })
    };
    let mut best: HashMap<u32, u64> = HashMap::new();
    let mut came: HashMap<u32, (NodeId, SegmentId, bool)> = HashMap::new();
    let mut open: BinaryHeap<Reverse<(u64, u32)>> = BinaryHeap::new();
    for (node, _) in &starts {
        best.insert(node.raw(), half);
        open.push(Reverse((half + heuristic(*node), node.raw())));
    }
    let mut reached: Option<NodeId> = None;
    let mut expanded = 0u32;
    while let Some(Reverse((f, raw))) = open.pop() {
        let node = NodeId::new(raw);
        let g = best.get(&raw).copied().unwrap_or(u64::MAX);
        if f > g + heuristic(node) {
            continue; // entrée périmée
        }
        if goals.contains_key(&raw) {
            reached = Some(node);
            break;
        }
        expanded += 1;
        if expanded > 50_000 {
            return None;
        }
        for edge in network.neighbors(node) {
            let Some(seg) = network.segment(edge.segment) else { continue };
            if !seg.is_open(now) || edge.segment == to {
                continue;
            }
            let cost = g + leg_ms(network, edge.segment, edge.from == seg.a);
            let next = edge.to.raw();
            if best.get(&next).is_none_or(|b| cost < *b) {
                best.insert(next, cost);
                came.insert(next, (node, edge.segment, edge.from == seg.a));
                open.push(Reverse((cost + heuristic(edge.to), next)));
            }
        }
    }
    let end = reached?;
    let mut path = vec![(to, goals[&end.raw()])];
    let mut cur = end;
    while let Some(&(prev, seg, forward)) = came.get(&cur.raw()) {
        path.push((seg, forward));
        cur = prev;
    }
    path.push((from, starts.iter().find(|(n, _)| *n == cur).is_none_or(|(_, f)| *f)));
    path.reverse();
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_street_trips_measure_from_lot_to_lot() {
        let mut network = RoadNetwork::new();
        let a = network.add_node(Point::new(Fixed::ZERO, Fixed::ZERO));
        let b = network.add_node(Point::new(Fixed::from_int(2_000), Fixed::ZERO));
        let segment = network.connect(a, b, crate::road::RoadSpec::TWO_WAY).expect("segment");
        let path = [(segment, true)];
        // 1,8 km sur la même rue : presque tous en voiture ; 60 m : à pied.
        assert!(walkers(&network, &path, Some(Fixed::from_int(1_800)), 1_000) < 50);
        assert!(walkers(&network, &path, Some(Fixed::from_int(60)), 1_000) > 800);
    }

    #[test]
    fn walking_wins_when_it_is_quick() {
        assert_eq!(walk_share_permille(-1_000), 950);
        assert_eq!(walk_share_permille(0), 750);
        assert_eq!(walk_share_permille(125), 575);
        assert_eq!(walk_share_permille(2_000), 0);
        let mut last = u64::MAX;
        for lead in (-400..1_600).step_by(10) {
            let share = walk_share_permille(lead);
            assert!(share <= last && share <= 1000);
            last = share;
        }
        // Le bus : moins on perd de temps face à la voiture, plus on le prend.
        let mut last = u64::MAX;
        for lead in (-1_000..2_000).step_by(10) {
            let share = share_permille(&RIDE_SHARE, lead);
            assert!(share <= last && share <= 1000);
            last = share;
        }
        assert_eq!(share_permille(&RIDE_SHARE, 0), 450);
    }

    #[test]
    fn street_profiles_slow_cars_take_lanes_and_bring_bikes() {
        use crate::road::RoadSpec;
        let mut network = RoadNetwork::new();
        let node = |n: &mut RoadNetwork, x: i32| n.add_node(Point::new(Fixed::from_int(x), Fixed::ZERO));
        let (a, b, c, d) = (node(&mut network, 0), node(&mut network, 1_000), node(&mut network, 2_000), node(&mut network, 3_000));
        let parking = network.connect(a, b, RoadSpec::STREET_PARKING).expect("segment");
        let bus = network.connect(b, c, RoadSpec::AVENUE_BUS).expect("segment");
        let bike = network.connect(c, d, RoadSpec::STREET_BIKE).expect("segment");
        let traffic = Traffic { load: vec![900; 3], ..Traffic::default() };
        // Sans les règles 33 : rien ne change.
        let slow = travel_ms(&network, parking);
        let jam = traffic.saturation(&network, bus);
        assert_eq!(cyclists(&network, &[(bike, true)], 1_000), 0);
        network.set_profile_effects(true);
        assert!(travel_ms(&network, parking) > slow, "le stationnement freine");
        assert!(traffic.saturation(&network, bus) > jam, "une voie de moins pour les voitures");
        // Sur 1 km de piste : 30 % à vélo ; la moitié du trajet : 15 %.
        assert_eq!(cyclists(&network, &[(bike, true)], 1_000), 300);
        assert_eq!(cyclists(&network, &[(bus, true), (bike, true)], 1_000), 150);
        // Moins de la moitié en piste, ou trop loin : pas de vélo.
        assert_eq!(cyclists(&network, &[(parking, true), (bus, true), (bike, true)], 1_000), 0);
        let far = node(&mut network, 9_000);
        let long = network.connect(d, far, RoadSpec::STREET_BIKE).expect("segment");
        assert_eq!(cyclists(&network, &[(long, true)], 1_000), 0);
    }
}

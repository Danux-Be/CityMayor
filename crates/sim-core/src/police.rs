//! Police et criminalité (étape 8, lot 8 ; étude : `docs/CS2_SERVICES.md`).
//!
//! - **Délits** : chaque jour, une petite part des habitants (et des employés,
//!   comptés pour un quart) commet un délit : 0,3 % de base, plus quand la ville est malheureuse
//!   (jusqu'à +1 %) ou au chômage (jusqu'à +1 %). Le délit reste ouvert
//!   au bâtiment ; les affaires anciennes s'oublient (2 % par jour).
//! - **Patrouilles** : un poste de police ou un commissariat central envoie
//!   ses voitures par la route chez les plus proches (jusqu'à
//!   [`PATROL_RANGE_MS`]), dans la limite des affaires qu'il traite par jour.
//!   Chaque affaire résolue fait un détenu.
//! - **Détenus** : ils vont en prison s'il y en a une (qui en libère 10 % par
//!   jour), sinon restent dans les cellules du poste, qui en libèrent la
//!   moitié par jour. Un poste aux cellules pleines n'arrête plus personne.
//! - Un bâtiment dont les affaires ouvertes atteignent [`FLAG_PERMILLE`] ‰
//!   de ses occupants (une au moins) est signalé ; les habitants des
//!   logements signalés sont moins heureux.
//!
//! Comptes entiers et tirages reproductibles ([`crate::coverage::draw`]).

use std::collections::BTreeMap;

use crate::building::{Building, BuildingKind, Buildings};
use crate::coverage::{Reach, draw, sweep};
use crate::fixed::Fixed;
use crate::heli::{AIR_CASES_PER_DAY, SORTIES_PER_ROUND, SortieKind, sweep_slots};
use crate::lots::LotLayer;
use crate::road::RoadNetwork;
use crate::service::{Service, ServiceKind};
use crate::time::Tick;

/// Intervalle entre deux tournées (ticks).
pub const ROUND_TICKS: u64 = 300;
/// Temps de route maximal d'une patrouille (ms : 8 min).
pub const PATROL_RANGE_MS: u64 = 480_000;
/// Délits par jour, de base (dix-millièmes des personnes).
const BASE_CRIME_BP: u64 = 30;
/// En plus, quand personne n'est heureux (dix-millièmes par jour).
const UNHAPPY_CRIME_BP: u64 = 100;
/// En plus, quand tous les actifs sont au chômage (dix-millièmes par jour).
const JOBLESS_CRIME_BP: u64 = 100;
/// Affaires oubliées chaque jour (dix-millièmes).
const FORGET_BP: u64 = 200;
/// Détenus libérés chaque jour d'une prison (dix-millièmes).
const PRISON_RELEASE_BP: u64 = 1_000;
/// Détenus libérés chaque jour des cellules d'un poste (dix-millièmes).
const CELL_RELEASE_BP: u64 = 5_000;
/// Affaires ouvertes, en millièmes des occupants, à partir desquelles un
/// bâtiment est signalé.
pub const FLAG_PERMILLE: u64 = 50;

/// Affaires ouvertes qui font signaler un bâtiment de `people` personnes.
#[must_use]
pub const fn flag_cases(people: u64) -> u64 {
    let n = (people * FLAG_PERMILLE).div_ceil(1_000);
    if n == 0 { 1 } else { n }
}

impl ServiceKind {
    /// Voitures de patrouille.
    #[must_use]
    pub const fn patrol_cars(self) -> u32 {
        match self {
            Self::PoliceStation => 4,
            Self::PoliceHeadquarters => 15,
            _ => 0,
        }
    }

    /// Affaires traitées au plus par jour.
    #[must_use]
    pub const fn cases_per_day(self) -> u64 {
        match self {
            Self::PoliceStation => 80,
            Self::PoliceHeadquarters => 400,
            _ => 0,
        }
    }

    /// Places de détention : cellules d'un poste, ou prison.
    #[must_use]
    pub const fn jail_places(self) -> u64 {
        match self {
            Self::PoliceStation => 60,
            Self::PoliceHeadquarters => 200,
            Self::Prison => 2_000,
            _ => 0,
        }
    }

    /// Entretien mensuel des installations de police (centimes).
    #[must_use]
    pub const fn police_upkeep_cents(self) -> i64 {
        match self {
            Self::PoliceStation => 100_000,
            Self::PoliceHeadquarters => 400_000,
            Self::Prison => 500_000,
            _ => 0,
        }
    }
}

/// Personnes d'un bâtiment livré : ses habitants, ou ses emplois (comptés
/// pour un quart : les employés sont aussi des habitants).
const fn people(b: &Building) -> u64 {
    if !b.complete {
        return 0;
    }
    match b.kind {
        BuildingKind::Household => b.occupants as u64,
        BuildingKind::Shop | BuildingKind::Factory => (b.capacity as u64).div_ceil(4),
    }
}

/// Ce que la police a besoin de savoir de la ville.
#[derive(Debug)]
pub struct PoliceInputs<'a> {
    pub roads: &'a RoadNetwork,
    pub lots: &'a LotLayer,
    pub buildings: &'a Buildings,
    pub services: &'a [Service],
    /// Alimenté en courant, par service (toujours vrai sans électricité).
    pub powered: &'a [bool],
    /// Bonheur de la ville.
    pub happiness: Fixed,
    /// Part des actifs au chômage.
    pub unemployment: Fixed,
    pub ticks_per_day: u64,
    pub now: Tick,
    /// Hélicoptères de police (règles 41).
    pub air: bool,
}

/// État de la police et de la criminalité.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Police {
    /// Affaires ouvertes, par case du slab des bâtiments.
    cases: Vec<u64>,
    /// Seuil de signalement, par case (0 : pas de bâtiment occupé).
    flags: Vec<u64>,
    reach: Reach,
    /// Détenus, par identifiant de service (postes et prisons).
    held: BTreeMap<u32, u64>,
    service_carry: Vec<u64>,
    /// Affaires traitées par jour, par service.
    rates: Vec<u64>,
    /// Délits par jour (dernière tournée).
    pub crimes_per_day: u64,
    /// Affaires ouvertes dans la ville.
    pub open_cases: u64,
    /// Affaires que les postes en marche traitent par jour.
    pub capacity_per_day: u64,
    /// Postes aux cellules pleines.
    pub full_stations: u32,
    /// Prisons pleines.
    pub full_prisons: u32,
    /// Habitants des logements signalés.
    pub unsafe_residents: u32,
    /// Règles 41 : bâtiments hors de portée des patrouilles que les
    /// hélicoptères atteignent, par service ; report de leur capacité.
    air_rounds: Vec<Vec<u32>>,
    air_carry: Vec<u64>,
    /// Interventions de la dernière tournée : service (indice), bâtiment.
    sorties: Vec<(usize, u32)>,
    /// Affaires que les hélicoptères traitent par jour, au plus.
    pub air_capacity: u64,
    last_round: Option<Tick>,
    dirty: bool,
    complete_seen: usize,
}

impl Police {
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    #[must_use]
    pub fn due(&self, now: Tick) -> bool {
        self.last_round.is_none_or(|last| now.raw().saturating_sub(last.raw()) >= ROUND_TICKS)
    }

    /// Affaires ouvertes au bâtiment de la case `slot`.
    #[must_use]
    pub fn cases_at(&self, slot: usize) -> u64 {
        self.cases.get(slot).copied().unwrap_or(0)
    }

    /// Le bâtiment de la case `slot` est-il signalé ?
    #[must_use]
    pub fn is_unsafe(&self, slot: usize) -> bool {
        self.flags.get(slot).is_some_and(|f| *f > 0 && self.cases_at(slot) >= *f)
    }

    /// Affaires ouvertes au bâtiment `slot`, rapportées à deux fois son
    /// seuil de signalement, `[0, 1]`.
    #[must_use]
    pub fn level(&self, slot: usize) -> Fixed {
        let full = 2 * self.flags.get(slot).copied().unwrap_or(0);
        if full == 0 {
            return Fixed::ZERO;
        }
        Fixed::from_ratio(self.cases_at(slot).min(full) as i32, full as i32)
    }

    /// Poste le plus proche de la case `slot` (indice de service).
    #[must_use]
    pub fn patrolled_by(&self, slot: usize) -> Option<usize> {
        self.reach.nearest(slot)
    }

    /// Bâtiments à portée du poste d'indice `index`.
    #[must_use]
    pub fn round_of(&self, index: usize) -> &[u32] {
        self.reach.round(index)
    }

    /// Affaires traitées par jour par le poste d'indice `index`.
    #[must_use]
    pub fn rate_per_day(&self, index: usize) -> u64 {
        self.rates.get(index).copied().unwrap_or(0)
    }

    /// Détenus du poste ou de la prison `id`.
    #[must_use]
    pub fn held(&self, id: u32) -> u64 {
        self.held.get(&id).copied().unwrap_or(0)
    }

    /// Part des habitants des logements signalés.
    #[must_use]
    pub fn unsafe_share(&self, population: u32) -> Fixed {
        if population == 0 {
            return Fixed::ZERO;
        }
        Fixed::from_ratio(self.unsafe_residents.min(population) as i32, population as i32).clamp01()
    }

    /// Remplit un poste ou une prison (tests).
    #[cfg(test)]
    pub(crate) fn fill(&mut self, id: u32, held: u64) {
        self.held.insert(id, held);
    }

    /// Une tournée : délits, patrouilles, détenus.
    /// Interventions de la dernière tournée : service (indice), bâtiment.
    #[must_use]
    pub fn sorties(&self) -> &[(usize, u32)] {
        &self.sorties
    }

    pub fn update(&mut self, input: &PoliceInputs<'_>) {
        let slots = input.buildings.slot_len();
        let per_day = input.ticks_per_day.max(1);
        self.cases.resize(slots, 0);
        self.flags = vec![0; slots];
        let complete = input.buildings.iter().filter(|(_, b)| b.complete).count();
        if self.dirty || complete != self.complete_seen || self.reach.rounds.len() != input.services.len() || self.reach.served_by.len() != slots {
            self.reach = Reach::compute(input.roads, input.lots, input.buildings, input.services, input.now, PATROL_RANGE_MS, |k| k.patrol_cars() > 0);
            self.air_rounds = if input.air {
                crate::heli::air_rounds(
                    input.lots,
                    input.buildings,
                    input.services,
                    &self.reach,
                    |s| s.kind.air_mission() == Some(SortieKind::Police),
                    |_| true,
                )
            } else {
                Vec::new()
            };
            self.dirty = false;
            self.complete_seen = complete;
        }
        if self.service_carry.len() != input.services.len() {
            self.service_carry = vec![0; input.services.len()];
        }
        let tick = input.now.raw();
        let scaled = |max: u64, share: Fixed| (i64::try_from(max).unwrap_or(0) * share.clamp01().raw() / Fixed::ONE.raw()) as u64;
        let rate = BASE_CRIME_BP + scaled(UNHAPPY_CRIME_BP, Fixed::ONE - input.happiness) + scaled(JOBLESS_CRIME_BP, input.unemployment);

        // --- délits et oubli, bâtiment par bâtiment.
        let mut live = vec![false; slots];
        let mut crimes = 0u64;
        for (id, b) in input.buildings.iter() {
            let slot = id.index();
            let n = people(b);
            if n == 0 {
                continue;
            }
            live[slot] = true;
            self.flags[slot] = flag_cases(n);
            let seed = |k: u64| (tick << 24) ^ ((slot as u64) << 3) ^ k ^ 0x5A5A;
            let new = draw(n, rate, ROUND_TICKS, per_day, seed(0));
            let old = self.cases[slot];
            let forgotten = draw(old, FORGET_BP, ROUND_TICKS, per_day, seed(1)).min(old);
            self.cases[slot] = old - forgotten + new;
            crimes += new;
        }
        for (slot, alive) in live.iter().enumerate() {
            if !alive {
                self.cases[slot] = 0;
            }
        }

        // --- détenus : libérés, puis transférés en prison.
        self.held.retain(|id, _| input.services.iter().any(|s| s.id == *id));
        for service in input.services {
            let release = if service.kind == ServiceKind::Prison { PRISON_RELEASE_BP } else { CELL_RELEASE_BP };
            if let Some(h) = self.held.get_mut(&service.id) {
                *h -= draw(*h, release, ROUND_TICKS, per_day, (tick << 24) ^ u64::from(service.id) ^ 0xA5A5).min(*h);
            }
        }
        let prisons: Vec<(u32, u64)> = input.services.iter().filter(|s| s.kind == ServiceKind::Prison).map(|s| (s.id, s.jail_places())).collect();
        let mut full_prisons = 0;
        for (prison, places) in &prisons {
            let mut room = places.saturating_sub(self.held(*prison));
            for s in input.services.iter().filter(|s| s.kind.patrol_cars() > 0) {
                let moved = self.held(s.id).min(room);
                if moved > 0 {
                    *self.held.entry(s.id).or_default() -= moved;
                    *self.held.entry(*prison).or_default() += moved;
                    room -= moved;
                }
            }
            full_prisons += u32::from(room == 0);
        }

        // --- patrouilles, poste par poste.
        self.rates = vec![0; input.services.len()];
        let (mut capacity, mut full, mut air_capacity) = (0u64, 0u32, 0u64);
        if input.air && self.air_carry.len() != input.services.len() {
            self.air_carry = vec![0; input.services.len()];
        }
        self.sorties.clear();
        for (index, service) in input.services.iter().enumerate() {
            let kind = service.kind;
            if kind.patrol_cars() == 0 || !input.powered.get(index).copied().unwrap_or(false) {
                continue;
            }
            let room = service.jail_places().saturating_sub(self.held(service.id));
            if room == 0 {
                full += 1;
                continue;
            }
            let cases = service.cases_per_day();
            capacity += cases;
            let carry = &mut self.service_carry[index];
            *carry += cases * ROUND_TICKS;
            let budget = (*carry / per_day).min(room);
            *carry %= per_day;
            let solved = sweep(&mut self.cases, self.reach.round(index), budget);
            *self.held.entry(service.id).or_default() += solved;
            self.rates[index] = (solved * per_day / ROUND_TICKS).min(cases);
            // Hélicoptère (règles 41) : affaires hors de portée des
            // patrouilles, dans la place des cellules qui reste.
            if let Some(round) = self.air_rounds.get(index).filter(|r| !r.is_empty()) {
                let per_air = AIR_CASES_PER_DAY * u64::from(service.helicopters());
                air_capacity += per_air;
                let carry = &mut self.air_carry[index];
                *carry += per_air * ROUND_TICKS;
                let budget = (*carry / per_day).min(room - solved.min(room));
                *carry %= per_day;
                let (taken, served) = sweep_slots(&mut self.cases, round, budget, SORTIES_PER_ROUND);
                *self.held.entry(service.id).or_default() += taken;
                self.sorties.extend(served.into_iter().map(|slot| (index, slot)));
            }
        }

        // --- bilan.
        self.crimes_per_day = crimes * per_day / ROUND_TICKS;
        self.open_cases = self.cases.iter().sum();
        self.capacity_per_day = capacity;
        self.air_capacity = air_capacity;
        self.full_stations = full;
        self.full_prisons = full_prisons;
        self.unsafe_residents =
            input.buildings.iter().filter(|(id, b)| b.is_household() && b.complete && self.is_unsafe(id.index())).map(|(_, b)| b.occupants).sum();
        self.last_round = Some(input.now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stations_and_prisons_are_sized() {
        assert!(ServiceKind::PoliceHeadquarters.cases_per_day() > ServiceKind::PoliceStation.cases_per_day());
        assert_eq!(ServiceKind::Prison.patrol_cars(), 0);
        assert!(ServiceKind::Prison.jail_places() > ServiceKind::PoliceHeadquarters.jail_places());
    }
}

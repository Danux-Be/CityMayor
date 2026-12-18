//! Santé et services funéraires (étape 8, lot 7 ; étude :
//! `docs/CS2_SERVICES.md`).
//!
//! - **Maladie** : chaque jour, une part des habitants tombe malade : 1 %
//!   de base, plus avec la pollution, l'eau polluée et les déchets qui
//!   débordent. Sans soins, un malade guérit seul (15 % par jour) ou meurt
//!   (4 % par jour).
//! - **Soins** : une clinique ou un hôpital envoie ses ambulances par la
//!   route chercher les malades les plus proches (jusqu'à
//!   [`CARE_RANGE_MS`]), dans la limite des patients qu'il soigne par jour.
//!   Il lui faut du courant.
//! - **Décès** : de vieillesse (0,05 % par jour), ou de maladie. Le défunt
//!   quitte son logement (d'autres habitants viendront) et attend un
//!   corbillard ; un cimetière garde les tombes jusqu'à sa contenance, un
//!   crématorium (avec du courant) n'a pas de limite.
//! - Un logement où au moins [`SICK_FLAG_PERMILLE`] ‰ des habitants sont
//!   malades, ou où un défunt attend depuis plus d'un jour, est signalé ; ses
//!   habitants sont moins heureux.
//!
//! Comptes entiers : les parts de personnes sont cumulées par logement d'une
//! tournée à l'autre (pas de hasard), installations servies dans l'ordre de
//! `World::services`, logements du plus proche au plus loin.

use std::collections::BTreeMap;

use crate::building::Buildings;
use crate::coverage::{Reach, sweep};
use crate::fixed::Fixed;
use crate::heli::{AIR_PATIENTS_PER_DAY, SORTIES_PER_ROUND, SortieKind, sweep_slots};
use crate::ids::BuildingId;
use crate::lots::LotLayer;
use crate::road::RoadNetwork;
use crate::service::{Service, ServiceKind};
use crate::time::Tick;

/// Intervalle entre deux tournées (ticks).
pub const ROUND_TICKS: u64 = 300;
/// Temps de route maximal d'une ambulance ou d'un corbillard (ms : 10 min).
pub const CARE_RANGE_MS: u64 = 600_000;
/// Habitants qui tombent malades chaque jour, de base (dix-millièmes).
pub const BASE_SICK_BP: u32 = 100;
/// En plus, à pleine exposition à la pollution (dix-millièmes par jour).
pub const EXPOSURE_SICK_BP: u32 = 300;
/// En plus, avec une eau polluée (dix-millièmes par jour).
pub const POLLUTED_WATER_SICK_BP: u32 = 150;
/// En plus, quand les déchets débordent (dix-millièmes par jour).
pub const GARBAGE_SICK_BP: u32 = 100;
/// Malades non soignés qui guérissent seuls (dix-millièmes par jour).
const RECOVER_BP: u64 = 1_500;
/// Malades non soignés qui meurent (dix-millièmes par jour).
const SICK_DEATH_BP: u64 = 400;
/// Morts de vieillesse (dix-millièmes des habitants par jour).
const OLD_AGE_DEATH_BP: u64 = 5;
/// Part de malades à partir de laquelle un logement est signalé (‰).
pub const SICK_FLAG_PERMILLE: u64 = 50;

impl ServiceKind {
    /// Ambulances de l'installation.
    #[must_use]
    pub const fn ambulances(self) -> u32 {
        match self {
            Self::MedicalClinic => 4,
            Self::Hospital => 15,
            _ => 0,
        }
    }

    /// Patients soignés au plus par jour.
    #[must_use]
    pub const fn patients_per_day(self) -> u64 {
        match self {
            Self::MedicalClinic => 100,
            Self::Hospital => 500,
            _ => 0,
        }
    }

    /// Corbillards de l'installation.
    #[must_use]
    pub const fn hearses(self) -> u32 {
        match self {
            Self::Cemetery => 4,
            Self::Crematorium => 3,
            _ => 0,
        }
    }

    /// Défunts reçus au plus par jour.
    #[must_use]
    pub const fn bodies_per_day(self) -> u64 {
        match self {
            Self::Cemetery => 60,
            Self::Crematorium => 80,
            _ => 0,
        }
    }

    /// Tombes d'un cimetière ; nul pour les autres.
    #[must_use]
    pub const fn graves(self) -> u64 {
        match self {
            Self::Cemetery => 3_000,
            _ => 0,
        }
    }

    /// A besoin de courant (soins, crémation).
    #[must_use]
    pub const fn health_needs_power(self) -> bool {
        matches!(self, Self::MedicalClinic | Self::Hospital | Self::Crematorium)
    }

    /// Entretien mensuel des installations de santé (centimes).
    #[must_use]
    pub const fn health_upkeep_cents(self) -> i64 {
        match self {
            Self::MedicalClinic => 80_000,
            Self::Hospital => 450_000,
            Self::Cemetery => 50_000,
            Self::Crematorium => 120_000,
            _ => 0,
        }
    }
}

/// Ce que la santé a besoin de savoir de la ville.
#[derive(Debug)]
pub struct HealthInputs<'a> {
    pub roads: &'a RoadNetwork,
    pub lots: &'a LotLayer,
    pub buildings: &'a Buildings,
    pub services: &'a [Service],
    /// Alimenté en courant, par service (toujours vrai sans électricité).
    pub powered: &'a [bool],
    /// Risque de maladie en plus du risque de base, par case du slab
    /// (dix-millièmes par jour).
    pub risk_bp: &'a [u32],
    pub ticks_per_day: u64,
    pub now: Tick,
    /// Évacuations par hélicoptère (règles 41).
    pub air: bool,
}

/// État de la santé de la ville.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Health {
    /// Malades non soignés, par case du slab.
    sick: Vec<u64>,
    /// Défunts qui attendent un corbillard, par case.
    bodies: Vec<u64>,
    /// Tournées depuis que le premier défunt attend, par case.
    waiting: Vec<u32>,
    /// Report des capacités, par service.
    service_carry: Vec<u64>,
    care: Reach,
    funeral: Reach,
    /// Tombes occupées, par identifiant de cimetière.
    graves: BTreeMap<u32, u64>,
    /// Patients soignés ou défunts reçus, par service (par jour).
    rates: Vec<u64>,
    /// Malades non soignés dans la ville.
    pub sick_residents: u32,
    /// Habitants des logements signalés pour les malades.
    pub sick_flagged_residents: u32,
    /// Habitants des logements où un défunt attend depuis plus d'un jour.
    pub mourning_residents: u32,
    /// Décès par jour (à la dernière tournée).
    pub deaths_per_day: u64,
    /// Défunts qui attendent.
    pub bodies_waiting: u64,
    /// Patients que les installations en marche soignent par jour.
    pub care_capacity: u64,
    /// Défunts que les installations en marche reçoivent par jour.
    pub funeral_capacity: u64,
    /// Cimetières pleins.
    pub full_cemeteries: u32,
    /// Règles 41 : logements hors de portée des ambulances que les
    /// hélicoptères atteignent, par service ; report de leur capacité.
    air_rounds: Vec<Vec<u32>>,
    air_carry: Vec<u64>,
    /// Évacuations de la dernière tournée : service (indice), logement.
    sorties: Vec<(usize, u32)>,
    /// Patients que les hélicoptères évacuent par jour, au plus.
    pub air_capacity: u64,
    last_round: Option<Tick>,
    dirty: bool,
    complete_seen: usize,
}

/// Personnes touchées en une tournée (voir [`crate::coverage::draw`]).
fn draw(n: u64, bp: u64, per_day: u64, seed: u64) -> u64 {
    crate::coverage::draw(n, bp, ROUND_TICKS, per_day, seed)
}

impl Health {
    /// Évacuations de la dernière tournée : service (indice), logement.
    #[must_use]
    pub fn sorties(&self) -> &[(usize, u32)] {
        &self.sorties
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    #[must_use]
    pub fn due(&self, now: Tick) -> bool {
        self.last_round.is_none_or(|last| now.raw().saturating_sub(last.raw()) >= ROUND_TICKS)
    }

    /// Malades non soignés du logement de la case `slot`.
    #[must_use]
    pub fn sick_at(&self, slot: usize) -> u32 {
        self.sick.get(slot).copied().unwrap_or(0) as u32
    }

    /// Défunts qui attendent au logement de la case `slot`.
    #[must_use]
    pub fn bodies_at(&self, slot: usize) -> u32 {
        self.bodies.get(slot).copied().unwrap_or(0) as u32
    }

    /// Le logement de la case `slot` (`occupants` habitants) a-t-il trop de
    /// malades ?
    #[must_use]
    pub fn is_sick(&self, slot: usize, occupants: u32) -> bool {
        let sick = self.sick.get(slot).copied().unwrap_or(0);
        sick > 0 && sick * 1_000 >= u64::from(occupants) * SICK_FLAG_PERMILLE
    }

    /// Un défunt attend-il depuis plus d'un jour à la case `slot` ?
    #[must_use]
    pub fn is_mourning(&self, slot: usize, ticks_per_day: u64) -> bool {
        self.bodies.get(slot).is_some_and(|b| *b > 0) && u64::from(self.waiting.get(slot).copied().unwrap_or(0)) * ROUND_TICKS >= ticks_per_day
    }

    /// Clinique ou hôpital le plus proche de la case `slot`.
    #[must_use]
    pub fn care_of(&self, slot: usize) -> Option<usize> {
        self.care.nearest(slot)
    }

    /// Logements à portée d'une installation de soins ou funéraire.
    #[must_use]
    pub fn round_of(&self, index: usize) -> &[u32] {
        let care = self.care.round(index);
        if care.is_empty() { self.funeral.round(index) } else { care }
    }

    /// Patients soignés ou défunts reçus par le service d'indice `index`
    /// (par jour).
    #[must_use]
    pub fn rate_per_day(&self, index: usize) -> u64 {
        self.rates.get(index).copied().unwrap_or(0)
    }

    /// Tombes occupées du cimetière `id`.
    #[must_use]
    pub fn graves_used(&self, id: u32) -> u64 {
        self.graves.get(&id).copied().unwrap_or(0)
    }

    /// Part des habitants des logements signalés (malades, deuil).
    #[must_use]
    pub fn shares(&self, population: u32) -> (Fixed, Fixed) {
        let share = |n: u32| if population == 0 { Fixed::ZERO } else { Fixed::from_ratio(n.min(population) as i32, population as i32).clamp01() };
        (share(self.sick_flagged_residents), share(self.mourning_residents))
    }

    /// Remplit un cimetière (tests).
    #[cfg(test)]
    pub(crate) fn fill_cemetery(&mut self, id: u32, graves: u64) {
        self.graves.insert(id, graves);
    }

    /// Une tournée ; renvoie les logements endeuillés et leurs habitants
    /// restants (le monde les applique).
    pub fn update(&mut self, input: &HealthInputs<'_>) -> Vec<(BuildingId, u32)> {
        let slots = input.buildings.slot_len();
        let per_day = input.ticks_per_day.max(1);
        for v in [&mut self.sick, &mut self.bodies] {
            v.resize(slots, 0);
        }
        self.waiting.resize(slots, 0);
        let complete = input.buildings.iter().filter(|(_, b)| b.complete).count();
        if self.dirty || complete != self.complete_seen || self.care.rounds.len() != input.services.len() || self.care.served_by.len() != slots {
            let (roads, lots, buildings, services, now) = (input.roads, input.lots, input.buildings, input.services, input.now);
            self.care = Reach::compute(roads, lots, buildings, services, now, CARE_RANGE_MS, |k| k.ambulances() > 0);
            self.funeral = Reach::compute(roads, lots, buildings, services, now, CARE_RANGE_MS, |k| k.hearses() > 0);
            self.air_rounds = if input.air {
                crate::heli::air_rounds(lots, buildings, services, &self.care, |s| s.kind.air_mission() == Some(SortieKind::Medical), |b| b.is_household())
            } else {
                Vec::new()
            };
            self.dirty = false;
            self.complete_seen = complete;
        }
        if self.service_carry.len() != input.services.len() {
            self.service_carry = vec![0; input.services.len()];
        }
        if input.air && self.air_carry.len() != input.services.len() {
            self.air_carry = vec![0; input.services.len()];
        }
        self.sorties.clear();

        // --- maladie, guérison et décès, logement par logement.
        let mut live = vec![false; slots];
        let mut deaths = Vec::new();
        let mut died = 0u64;
        let tick = input.now.raw();
        for (id, b) in input.buildings.iter() {
            let slot = id.index();
            if !b.is_household() || !b.complete || b.occupants == 0 {
                continue;
            }
            live[slot] = true;
            let people = u64::from(b.occupants);
            let sick = self.sick[slot].min(people);
            let risk = u64::from(BASE_SICK_BP + input.risk_bp.get(slot).copied().unwrap_or(0));
            let seed = |k: u64| (tick << 24) ^ ((slot as u64) << 3) ^ k;
            let fallen = draw(people - sick, risk, per_day, seed(0)).min(people - sick);
            let healed = draw(sick, RECOVER_BP, per_day, seed(1)).min(sick);
            let lost = draw(sick, SICK_DEATH_BP, per_day, seed(2)).min(sick - healed);
            let old = draw(people - sick, OLD_AGE_DEATH_BP, per_day, seed(3)).min(people - sick - fallen);
            self.sick[slot] = sick + fallen - healed - lost;
            let gone = lost + old;
            if gone > 0 {
                died += gone;
                self.bodies[slot] += gone;
                deaths.push((id, (people - gone) as u32));
            }
        }
        // Les défunts d'un logement démoli ou vidé restent à prendre ; le reste
        // repart de zéro.
        for (slot, alive) in live.iter().enumerate() {
            if !alive {
                self.sick[slot] = 0;
                if input.buildings.get(BuildingId::new(slot as u32)).is_none() {
                    self.bodies[slot] = 0;
                }
            }
        }

        // --- soins, puis corbillards, installation par installation.
        self.rates = vec![0; input.services.len()];
        self.graves.retain(|id, _| input.services.iter().any(|s| s.id == *id));
        let (mut care, mut funeral, mut full, mut air_care) = (0u64, 0u64, 0u32, 0u64);
        for (index, service) in input.services.iter().enumerate() {
            let kind = service.kind;
            let (patients, bodies) = (service.patients_per_day(), service.bodies_per_day());
            let per = patients + bodies;
            if per == 0 || (kind.health_needs_power() && !input.powered.get(index).copied().unwrap_or(false)) {
                continue;
            }
            let room = service.graves();
            if room > 0 && self.graves_used(service.id) >= room {
                full += 1;
                continue;
            }
            let carry = &mut self.service_carry[index];
            *carry += per * ROUND_TICKS;
            let mut budget = *carry / per_day;
            *carry %= per_day;
            if room > 0 {
                budget = budget.min(room - self.graves_used(service.id));
            }
            let taken = if kind.ambulances() > 0 {
                care += patients;
                sweep(&mut self.sick, self.care.round(index), budget)
            } else {
                funeral += bodies;
                sweep(&mut self.bodies, self.funeral.round(index), budget)
            };
            self.rates[index] = (taken * per_day / ROUND_TICKS).min(per);
            // Hélicoptère : malades hors de portée des ambulances.
            if let Some(round) = self.air_rounds.get(index).filter(|r| !r.is_empty()) {
                let per_air = AIR_PATIENTS_PER_DAY * u64::from(service.helicopters());
                air_care += per_air;
                let carry = &mut self.air_carry[index];
                *carry += per_air * ROUND_TICKS;
                let budget = *carry / per_day;
                *carry %= per_day;
                let (_, served) = sweep_slots(&mut self.sick, round, budget, SORTIES_PER_ROUND);
                self.sorties.extend(served.into_iter().map(|slot| (index, slot)));
            }
            if room > 0 {
                *self.graves.entry(service.id).or_default() += taken;
            }
        }

        // --- bilan.
        for (slot, w) in self.waiting.iter_mut().enumerate() {
            *w = if self.bodies[slot] > 0 { w.saturating_add(1) } else { 0 };
        }
        self.care_capacity = care;
        self.air_capacity = air_care;
        self.funeral_capacity = funeral;
        self.full_cemeteries = full;
        self.deaths_per_day = died * per_day / ROUND_TICKS;
        self.bodies_waiting = self.bodies.iter().sum();
        let (mut sick, mut flagged, mut mourning) = (0u32, 0u32, 0u32);
        for (id, b) in input.buildings.iter().filter(|(_, b)| b.is_household() && b.complete) {
            let slot = id.index();
            sick += self.sick[slot] as u32;
            // Habitants restants après les décès de cette tournée.
            let occupants = deaths.iter().find(|(d, _)| *d == id).map_or(b.occupants, |(_, left)| *left);
            if self.is_sick(slot, occupants) {
                flagged += occupants;
            }
            if self.is_mourning(slot, per_day) {
                mourning += occupants;
            }
        }
        (self.sick_residents, self.sick_flagged_residents, self.mourning_residents) = (sick, flagged, mourning);
        self.last_round = Some(input.now);
        deaths
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_match_the_rate_on_average() {
        // 10 personnes à 1 % par jour, 2 400 tournées (100 jours) : ≈ 10.
        let total: u64 = (0..2_400).map(|k| draw(10, 100, 7_200, k)).sum();
        assert!((7..=13).contains(&total), "{total}");
        assert_eq!(draw(1_000, 100, 7_200, 5), draw(1_000, 100, 7_200, 5));
        assert_eq!(ServiceKind::Hospital.patients_per_day(), 500);
        assert!(ServiceKind::Cemetery.graves() > 0 && ServiceKind::Crematorium.graves() == 0);
        assert!(ServiceKind::Hospital.health_needs_power() && !ServiceKind::Cemetery.health_needs_power());
    }
}

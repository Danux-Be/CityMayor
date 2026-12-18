//! Déchets (étape 8, lot 6 ; étude : `docs/CS2_SERVICES.md`).
//!
//! - **Production** : chaque bâtiment livré produit des déchets chaque jour
//!   (habitants, emplois de commerce, emplois industriels) ; ils s'entassent
//!   chez lui tant que personne ne les ramasse.
//! - **Collecte** : une décharge, une usine d'incinération ou un centre de
//!   recyclage envoie ses bennes sur les routes. Elles ramassent d'abord les
//!   bâtiments les plus proches (temps de parcours sur le réseau, sens
//!   uniques compris), jusqu'à [`COLLECT_RANGE_MS`] de route, dans la limite
//!   de ce que la flotte porte chaque jour.
//! - **Traitement** : la décharge stocke jusqu'à sa contenance, puis ne
//!   reçoit plus rien ; l'incinération et le recyclage traitent tout ce
//!   qu'ils ramassent, mais ont besoin de courant.
//! - Un bâtiment qui garde plus de [`PILE_DAYS`] jours de déchets est
//!   signalé ; ses habitants sont moins heureux.
//!
//! Tout est en entiers (grammes), une tournée toutes les [`ROUND_TICKS`] ;
//! installations servies dans l'ordre de `World::services`, bâtiments du plus
//! proche au plus loin : même état, même collecte.

use std::collections::BTreeMap;

use crate::building::{Building, BuildingKind, Buildings};
use crate::fixed::Fixed;
use crate::lots::LotLayer;
use crate::road::RoadNetwork;
use crate::service::{Service, ServiceKind};

pub use crate::coverage::service_road;
use crate::time::Tick;

/// Déchets d'un habitant (grammes par jour).
pub const RESIDENT_G: u64 = 1_200;
/// Déchets d'un emploi de commerce (grammes par jour).
pub const SHOP_JOB_G: u64 = 600;
/// Déchets d'un emploi industriel (grammes par jour).
pub const FACTORY_JOB_G: u64 = 1_500;
/// Intervalle entre deux tournées (ticks).
pub const ROUND_TICKS: u64 = 300;
/// Temps de route maximal d'une benne jusqu'à un bâtiment (ms : 8 min).
pub const COLLECT_RANGE_MS: u64 = 480_000;
/// Ce qu'une benne ramasse par jour (kg).
pub const TRUCK_KG_DAY: u64 = 10_000;
/// Jours de déchets au-delà desquels un bâtiment est signalé.
pub const PILE_DAYS: u64 = 2;

impl ServiceKind {
    /// Bennes de l'installation.
    #[must_use]
    pub const fn garbage_trucks(self) -> u32 {
        match self {
            Self::Landfill => 6,
            Self::IncinerationPlant => 14,
            Self::RecyclingCenter => 8,
            _ => 0,
        }
    }

    /// Ce que la flotte ramasse au plus (kg par jour).
    #[must_use]
    pub const fn collect_kg_day(self) -> u64 {
        self.garbage_trucks() as u64 * TRUCK_KG_DAY
    }

    /// Contenance d'une décharge (kg) ; nulle pour les autres.
    #[must_use]
    pub const fn landfill_capacity_kg(self) -> u64 {
        match self {
            Self::Landfill => 6_000_000,
            _ => 0,
        }
    }

    /// A besoin de courant pour traiter les déchets.
    #[must_use]
    pub const fn garbage_needs_power(self) -> bool {
        matches!(self, Self::IncinerationPlant | Self::RecyclingCenter)
    }

    /// Entretien mensuel des installations de déchets (centimes).
    #[must_use]
    pub const fn garbage_upkeep_cents(self) -> i64 {
        match self {
            Self::Landfill => 60_000,
            Self::IncinerationPlant => 350_000,
            Self::RecyclingCenter => 180_000,
            _ => 0,
        }
    }
}

/// Déchets d'un bâtiment livré (grammes par jour).
#[must_use]
pub const fn building_garbage_g(b: &Building) -> u64 {
    if !b.complete {
        return 0;
    }
    match b.kind {
        BuildingKind::Household => b.occupants as u64 * RESIDENT_G,
        BuildingKind::Shop => b.capacity as u64 * SHOP_JOB_G,
        BuildingKind::Factory => b.capacity as u64 * FACTORY_JOB_G,
    }
}

/// Ce que la collecte a besoin de savoir de la ville.
#[derive(Debug)]
pub struct GarbageInputs<'a> {
    pub roads: &'a RoadNetwork,
    pub lots: &'a LotLayer,
    pub buildings: &'a Buildings,
    pub services: &'a [Service],
    /// Alimenté en courant, par service (toujours vrai sans électricité).
    pub powered: &'a [bool],
    pub ticks_per_day: u64,
    pub now: Tick,
}

/// État de la collecte des déchets.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Garbage {
    /// Déchets en attente, par case du slab des bâtiments (grammes).
    stock_g: Vec<u64>,
    /// Installation la plus proche à portée (indice de service + 1, 0 : aucune).
    served_by: Vec<u32>,
    /// Bâtiments à portée de chaque installation (case du slab), du plus
    /// proche au plus loin.
    reach: Vec<Vec<u32>>,
    /// Contenu de chaque décharge (kg), par identifiant de service.
    stored_kg: BTreeMap<u32, u64>,
    /// Ramassé à la dernière tournée, par service (kg par jour).
    rates: Vec<u64>,
    /// Déchets produits par la ville (kg par jour).
    pub produced_kg_day: u64,
    /// Ce que les installations en marche peuvent ramasser (kg par jour).
    pub capacity_kg_day: u64,
    /// Déchets en attente dans la ville (kg).
    pub waiting_kg: u64,
    /// Habitants dont le logement déborde.
    pub piled_residents: u32,
    /// Décharges pleines.
    pub full_landfills: u32,
    last_round: Option<Tick>,
    /// Réseau, bâti ou services changés : portées à refaire.
    dirty: bool,
    /// Bâtiments livrés au dernier calcul des portées.
    complete_seen: usize,
}

impl Garbage {
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    #[must_use]
    pub fn due(&self, now: Tick) -> bool {
        self.last_round.is_none_or(|last| now.raw().saturating_sub(last.raw()) >= ROUND_TICKS)
    }

    /// Déchets en attente chez le bâtiment de la case `slot` (kg).
    #[must_use]
    pub fn waiting_at_kg(&self, slot: usize) -> u64 {
        self.stock_g.get(slot).copied().unwrap_or(0) / 1_000
    }

    /// Le bâtiment de la case `slot` déborde-t-il ?
    #[must_use]
    pub fn is_piled(&self, slot: usize, building: &Building) -> bool {
        let daily = building_garbage_g(building);
        daily > 0 && self.stock_g.get(slot).copied().unwrap_or(0) >= daily * PILE_DAYS
    }

    /// Part du seuil de débordement atteinte, `[0, 1]`.
    #[must_use]
    pub fn fill(&self, slot: usize, building: &Building) -> Fixed {
        let limit = building_garbage_g(building) * PILE_DAYS;
        if limit == 0 {
            return Fixed::ZERO;
        }
        let stock = self.stock_g.get(slot).copied().unwrap_or(0).min(limit);
        Fixed::from_ratio((stock * 1_000 / limit) as i32, 1_000)
    }

    /// Installation qui dessert la case `slot` (indice dans `World::services`).
    #[must_use]
    pub fn served_by(&self, slot: usize) -> Option<usize> {
        self.served_by.get(slot).and_then(|s| s.checked_sub(1)).map(|s| s as usize)
    }

    /// Bâtiments desservis par l'installation d'indice `index` (cases du
    /// slab, du plus proche au plus loin).
    #[must_use]
    pub fn round_of(&self, index: usize) -> &[u32] {
        self.reach.get(index).map_or(&[], Vec::as_slice)
    }

    /// Ramassé par l'installation d'indice `index` (kg par jour).
    #[must_use]
    pub fn rate_kg_day(&self, index: usize) -> u64 {
        self.rates.get(index).copied().unwrap_or(0)
    }

    /// Contenu de la décharge `id` (kg).
    #[must_use]
    pub fn stored_kg(&self, id: u32) -> u64 {
        self.stored_kg.get(&id).copied().unwrap_or(0)
    }

    /// Part des habitants dont le logement déborde.
    #[must_use]
    pub fn piled_share(&self, population: u32) -> Fixed {
        if population == 0 {
            return Fixed::ZERO;
        }
        Fixed::from_ratio(self.piled_residents.min(population) as i32, population as i32).clamp01()
    }

    /// Remplit une décharge (tests).
    #[cfg(test)]
    pub(crate) fn fill_landfill(&mut self, id: u32, kg: u64) {
        self.stored_kg.insert(id, kg);
    }

    /// Une tournée : production, puis collecte.
    pub fn update(&mut self, input: &GarbageInputs<'_>) {
        let slots = input.buildings.slot_len();
        self.stock_g.resize(slots, 0);
        let complete = input.buildings.iter().filter(|(_, b)| b.complete).count();
        if self.dirty || complete != self.complete_seen || self.reach.len() != input.services.len() || self.served_by.len() != slots {
            self.recompute_reach(input);
            self.dirty = false;
            self.complete_seen = complete;
        }
        let per_day = input.ticks_per_day.max(1);
        // Tournée plus longue au premier passage (ou après une pause) : on
        // ne compte que l'intervalle normal.
        let share = |g_day: u64| g_day * ROUND_TICKS / per_day;

        // --- production (cases vides : remises à zéro).
        let mut live = vec![false; slots];
        let mut produced_g = 0u64;
        for (id, b) in input.buildings.iter() {
            let slot = id.index();
            let daily = building_garbage_g(b);
            if daily > 0 {
                live[slot] = true;
                produced_g += daily;
                self.stock_g[slot] = self.stock_g[slot].saturating_add(share(daily));
            }
        }
        for (slot, alive) in live.iter().enumerate() {
            if !alive {
                self.stock_g[slot] = 0;
            }
        }

        // --- collecte, installation par installation.
        self.rates.clear();
        self.rates.resize(input.services.len(), 0);
        self.stored_kg.retain(|id, _| input.services.iter().any(|s| s.id == *id));
        let (mut capacity, mut full) = (0u64, 0u32);
        for (index, service) in input.services.iter().enumerate() {
            let kind = service.kind;
            if kind.garbage_trucks() == 0 || (kind.garbage_needs_power() && !input.powered.get(index).copied().unwrap_or(false)) {
                continue;
            }
            let mut budget = share(service.collect_kg_day() * 1_000);
            let room = service.landfill_capacity_kg();
            if room > 0 {
                let stored = self.stored_kg(service.id);
                if stored >= room {
                    full += 1;
                    continue;
                }
                budget = budget.min((room - stored) * 1_000);
            }
            capacity += service.collect_kg_day();
            let taken = crate::coverage::sweep(&mut self.stock_g, self.reach.get(index).map_or(&[][..], Vec::as_slice), budget);
            self.rates[index] = taken * per_day / ROUND_TICKS / 1_000;
            if room > 0 {
                *self.stored_kg.entry(service.id).or_default() += taken / 1_000;
            }
        }

        // --- bilan.
        self.produced_kg_day = produced_g / 1_000;
        self.capacity_kg_day = capacity;
        self.full_landfills = full;
        self.waiting_kg = self.stock_g.iter().sum::<u64>() / 1_000;
        self.piled_residents = input.buildings.iter().filter(|(id, b)| b.is_household() && self.is_piled(id.index(), b)).map(|(_, b)| b.occupants).sum();
        self.last_round = Some(input.now);
    }

    /// Bâtiments à portée de chaque installation de déchets, par temps de
    /// route croissant.
    fn recompute_reach(&mut self, input: &GarbageInputs<'_>) {
        let reach =
            crate::coverage::Reach::compute(input.roads, input.lots, input.buildings, input.services, input.now, COLLECT_RANGE_MS, |k| k.garbage_trucks() > 0);
        (self.reach, self.served_by) = (reach.rounds, reach.served_by);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fleets_and_landfill_are_sized() {
        assert_eq!(ServiceKind::Landfill.collect_kg_day(), 60_000);
        assert!(ServiceKind::IncinerationPlant.collect_kg_day() > ServiceKind::RecyclingCenter.collect_kg_day());
        assert_eq!(ServiceKind::Hospital.garbage_trucks(), 0);
        assert!(ServiceKind::Landfill.landfill_capacity_kg() > 0 && ServiceKind::IncinerationPlant.landfill_capacity_kg() == 0);
        assert!(!ServiceKind::Landfill.garbage_needs_power() && ServiceKind::RecyclingCenter.garbage_needs_power());
    }
}

//! Eau et égouts (étape 8, lot 2 ; étude : `docs/CS2_SERVICES.md`).
//!
//! Comme l'électricité ([`crate::power`]), **les routes portent les tuyaux** :
//! chaque partie connexe du réseau routier ouvert fait son propre bilan.
//!
//! - Eau : les châteaux d'eau et les pompes à nappe tirent de la nappe sous
//!   eux (selon sa richesse) ; une station de pompage tire de l'eau de
//!   surface, au bord de laquelle elle est posée.
//! - Égouts : chaque bâtiment rejette ce qu'il consomme ; une station
//!   d'épuration traite, une sortie d'égout rejette sans traiter dans l'eau
//!   voisine.
//! - Pollution : une sortie d'égout qui rejette pollue les stations de
//!   pompage proches dont l'eau est au même niveau ou plus bas (en aval).
//!   L'eau propre est servie d'abord, la polluée ensuite.
//! - Les pompes et la station d'épuration ont besoin de courant.
//!
//! Volumes en litres par jour, en entiers ; consommateurs servis dans un ordre
//! fixe (services, puis bâtiments par tuile) : le même état donne toujours le
//! même résultat.

use std::collections::BTreeMap;

use crate::building::{Building, BuildingKind, Buildings};
use crate::fixed::Fixed;
use crate::lots::LotLayer;
use crate::power::{Components, MIN_GAP_TICKS, UPDATE_TICKS};
use crate::road::RoadNetwork;
use crate::service::{Service, ServiceGroup, ServiceKind};
use crate::time::Tick;

/// Consommation d'un habitant (litres par jour).
pub const RESIDENT_L: u64 = 150;
/// Consommation d'un emploi de commerce (litres par jour).
pub const SHOP_JOB_L: u64 = 50;
/// Consommation d'un emploi industriel (litres par jour).
pub const FACTORY_JOB_L: u64 = 120;
/// Consommation d'un service par case d'emprise (litres par jour).
pub const SERVICE_CELL_L: u64 = 100;
/// Distance de l'eau de surface pour une station de pompage ou une sortie
/// d'égout (m, autour de l'emprise).
pub const SHORE_REACH_M: i32 = 24;
/// Portée de la pollution d'une sortie d'égout (m, entre centres).
pub const POLLUTION_REACH_M: i64 = 800;

impl ServiceKind {
    /// Débit maximal d'un captage (litres par jour) : nappe pleine, ou eau de
    /// surface à portée.
    #[must_use]
    pub const fn water_peak_l(self) -> u64 {
        match self {
            Self::WaterTower => 1_000_000,
            Self::GroundwaterPump => 4_000_000,
            Self::WaterPumpingStation => 12_000_000,
            _ => 0,
        }
    }

    /// Eaux usées reçues au plus (litres par jour).
    #[must_use]
    pub const fn sewage_capacity_l(self) -> u64 {
        match self {
            Self::WastewaterPlant => 10_000_000,
            Self::SewageOutlet => 8_000_000,
            _ => 0,
        }
    }

    /// Tire de la nappe (selon sa richesse sous l'emprise).
    #[must_use]
    pub const fn draws_groundwater(self) -> bool {
        matches!(self, Self::WaterTower | Self::GroundwaterPump)
    }

    /// Doit être posé au bord de l'eau de surface.
    #[must_use]
    pub const fn needs_shore(self) -> bool {
        matches!(self, Self::WaterPumpingStation | Self::SewageOutlet)
    }

    /// A besoin de courant pour fonctionner.
    #[must_use]
    pub const fn water_needs_power(self) -> bool {
        matches!(self, Self::WaterTower | Self::GroundwaterPump | Self::WaterPumpingStation | Self::WastewaterPlant)
    }

    /// Entretien mensuel des installations d'eau (centimes).
    #[must_use]
    pub const fn water_upkeep_cents(self) -> i64 {
        match self {
            Self::WaterTower => 30_000,
            Self::GroundwaterPump => 60_000,
            Self::WaterPumpingStation => 120_000,
            Self::WastewaterPlant => 400_000,
            Self::SewageOutlet => 40_000,
            _ => 0,
        }
    }

    /// Consommation d'eau d'un service posé (litres par jour) : les
    /// installations d'eau n'en ont pas.
    #[must_use]
    pub const fn water_demand_l(self) -> u64 {
        if matches!(self.group(), ServiceGroup::Water) {
            return 0;
        }
        let (w, d) = self.cells();
        (w * d) as u64 * SERVICE_CELL_L
    }
}

/// Consommation d'eau d'un bâtiment livré (litres par jour) ; il rejette
/// autant aux égouts.
#[must_use]
pub const fn building_water_l(b: &Building) -> u64 {
    if !b.complete {
        return 0;
    }
    match b.kind {
        BuildingKind::Household => b.occupants as u64 * RESIDENT_L,
        BuildingKind::Shop => b.capacity as u64 * SHOP_JOB_L,
        BuildingKind::Factory => b.capacity as u64 * FACTORY_JOB_L,
    }
}

/// Ce que le monde sait d'un service pour l'eau.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WaterSite {
    /// Niveau de l'eau de surface à portée (cm), s'il y en a.
    pub shore_cm: Option<i32>,
    /// Richesse de la nappe sous l'emprise, `[0, 1]`.
    pub aquifer: Fixed,
    /// Alimenté en courant (toujours vrai si l'électricité ne compte pas).
    pub powered: bool,
    /// Nappe sous un sol pollué (règles 6 et plus) : eau polluée.
    pub fouled: bool,
}

/// Ce que le bilan a besoin de savoir de la ville.
#[derive(Debug)]
pub struct WaterInputs<'a> {
    pub roads: &'a RoadNetwork,
    pub lots: &'a LotLayer,
    pub buildings: &'a Buildings,
    pub services: &'a [Service],
    /// Une entrée par service, dans le même ordre.
    pub sites: &'a [WaterSite],
    pub now: Tick,
}

/// Eau reçue par un bâtiment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tap {
    #[default]
    Dry,
    Polluted,
    Clean,
}

/// Bilan de l'eau et des égouts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WaterGrid {
    /// Eau du bâtiment de chaque case du slab.
    taps: Vec<Tap>,
    /// Eaux usées du bâtiment de chaque case évacuées.
    drained: Vec<bool>,
    /// Débit de chaque service (captage, ou eaux usées reçues), litres par
    /// jour, dans l'ordre de `World::services`.
    flows: Vec<u64>,
    /// Captages pollués par une sortie d'égout, même ordre.
    polluted_intakes: Vec<bool>,
    /// Eau disponible (litres par jour).
    pub supply_l: u64,
    /// Eau demandée (litres par jour).
    pub demand_l: u64,
    /// Eau polluée disponible (litres par jour).
    pub polluted_supply_l: u64,
    /// Capacité d'évacuation des eaux usées (litres par jour).
    pub sewage_capacity_l: u64,
    /// Eaux usées rejetées sans traitement (litres par jour).
    pub untreated_l: u64,
    pub dry_residents: u32,
    pub undrained_residents: u32,
    pub polluted_residents: u32,
    last_update: Option<Tick>,
    dirty: bool,
}

/// Part de `room` prise pour `need`, si elle suffit.
fn take(room: Option<&mut u64>, need: u64) -> bool {
    room.is_some_and(|r| {
        if *r >= need {
            *r -= need;
            true
        } else {
            false
        }
    })
}

impl WaterGrid {
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    #[must_use]
    pub fn due(&self, now: Tick) -> bool {
        match self.last_update {
            None => true,
            Some(last) => {
                let gap = now.raw().saturating_sub(last.raw());
                gap >= UPDATE_TICKS || (self.dirty && gap >= MIN_GAP_TICKS)
            }
        }
    }

    /// Eau du bâtiment de la case `slot` au dernier bilan.
    #[must_use]
    pub fn tap(&self, slot: usize) -> Tap {
        self.taps.get(slot).copied().unwrap_or_default()
    }

    /// Eaux usées du bâtiment de la case `slot` évacuées.
    #[must_use]
    pub fn is_drained(&self, slot: usize) -> bool {
        self.drained.get(slot).copied().unwrap_or(false)
    }

    /// Débit du service d'indice `index` (litres par jour).
    #[must_use]
    pub fn flow_l(&self, index: usize) -> u64 {
        self.flows.get(index).copied().unwrap_or(0)
    }

    /// Captage d'indice `index` pollué par une sortie d'égout.
    #[must_use]
    pub fn intake_polluted(&self, index: usize) -> bool {
        self.polluted_intakes.get(index).copied().unwrap_or(false)
    }

    /// Parts des habitants sans eau, sans égouts, et servis en eau polluée.
    #[must_use]
    pub fn shares(&self, population: u32) -> (Fixed, Fixed, Fixed) {
        let share = |n: u32| if population == 0 { Fixed::ZERO } else { Fixed::from_ratio(n.min(population) as i32, population as i32).clamp01() };
        (share(self.dry_residents), share(self.undrained_residents), share(self.polluted_residents))
    }

    /// Refait le bilan.
    pub fn update(&mut self, input: &WaterInputs<'_>) {
        let roads = input.roads;
        let mut parts = Components::of_open_roads(roads, input.now);
        let service_parts: Vec<Option<u32>> = input.services.iter().map(|s| parts.part_of_service(roads, s, input.now)).collect();
        let building_parts: Vec<(usize, &Building, Option<u32>)> = input
            .buildings
            .iter()
            .filter(|(_, b)| b.complete)
            .map(|(id, b)| (id.index(), b, input.lots.at(b.tile).and_then(|lot| parts.part_of_segment(roads, lot.segment, input.now))))
            .collect();
        let site = |i: usize| input.sites.get(i).copied().unwrap_or(WaterSite { shore_cm: None, aquifer: Fixed::ZERO, powered: false, fouled: false });

        // --- égouts d'abord : ce que rejettent les sorties pollue les captages.
        let works = |i: usize, kind: ServiceKind| {
            let s = site(i);
            (!kind.water_needs_power() || s.powered) && (!kind.needs_shore() || s.shore_cm.is_some())
        };
        let mut treat: BTreeMap<u32, u64> = BTreeMap::new();
        let mut dump: BTreeMap<u32, u64> = BTreeMap::new();
        let mut capacity = 0u64;
        for (i, (service, part)) in input.services.iter().zip(&service_parts).enumerate() {
            let cap = service.kind.sewage_capacity_l();
            if let (true, Some(part)) = (cap > 0 && works(i, service.kind), part) {
                capacity += cap;
                let into = if service.kind == ServiceKind::SewageOutlet { &mut dump } else { &mut treat };
                *into.entry(*part).or_default() += cap;
            }
        }
        // Services d'abord (sans coupure : ils prennent ce qui reste), puis
        // bâtiments par tuile ; traité d'abord, rejeté ensuite.
        let (mut left_treat, mut left_dump) = (treat.clone(), dump.clone());
        for (service, part) in input.services.iter().zip(&service_parts) {
            let Some(p) = part else { continue };
            let mut need = service.kind.water_demand_l();
            for left in [&mut left_treat, &mut left_dump] {
                if let Some(room) = left.get_mut(p) {
                    let used = need.min(*room);
                    *room -= used;
                    need -= used;
                }
            }
        }
        self.drained.clear();
        self.drained.resize(input.buildings.slot_len(), false);
        let mut undrained_residents = 0u32;
        for (slot, b, part) in &building_parts {
            let need = building_water_l(b);
            if part.is_some_and(|p| take(left_treat.get_mut(&p), need) || take(left_dump.get_mut(&p), need)) {
                self.drained[*slot] = true;
            } else if b.is_household() {
                undrained_residents += b.occupants;
            }
        }
        // Débit de chaque installation : ce que sa partie a utilisé, réparti
        // dans l'ordre des services.
        let used = |all: &BTreeMap<u32, u64>, left: &BTreeMap<u32, u64>| -> BTreeMap<u32, u64> {
            all.iter().map(|(p, cap)| (*p, cap - left.get(p).copied().unwrap_or(0))).collect()
        };
        let (mut treated, mut dumped) = (used(&treat, &left_treat), used(&dump, &left_dump));
        self.flows.clear();
        self.flows.resize(input.services.len(), 0);
        let mut outlets: Vec<usize> = Vec::new();
        for (i, (service, part)) in input.services.iter().zip(&service_parts).enumerate() {
            let cap = service.kind.sewage_capacity_l();
            if cap == 0 || !works(i, service.kind) {
                continue;
            }
            let pools = if service.kind == ServiceKind::SewageOutlet { &mut dumped } else { &mut treated };
            if let Some(pool) = part.and_then(|p| pools.get_mut(&p)) {
                let flow = cap.min(*pool);
                *pool -= flow;
                self.flows[i] = flow;
                if flow > 0 && service.kind == ServiceKind::SewageOutlet {
                    outlets.push(i);
                }
            }
        }
        self.untreated_l = outlets.iter().map(|i| self.flows[*i]).sum();

        // --- eau : captages, propres ou pollués.
        let plot_of = |i: usize| input.services[i].plot.center;
        self.polluted_intakes.clear();
        self.polluted_intakes.resize(input.services.len(), false);
        let mut clean: BTreeMap<u32, u64> = BTreeMap::new();
        let mut dirty: BTreeMap<u32, u64> = BTreeMap::new();
        let (mut supply, mut polluted_supply) = (0u64, 0u64);
        for (i, (service, part)) in input.services.iter().zip(&service_parts).enumerate() {
            let kind = service.kind;
            let s = site(i);
            if kind.water_peak_l() == 0 || !s.powered {
                continue;
            }
            let output = if kind.draws_groundwater() {
                (u128::from(kind.water_peak_l()) * s.aquifer.clamp01().raw().max(0) as u128 / Fixed::ONE.raw() as u128) as u64
            } else if s.shore_cm.is_some() {
                kind.water_peak_l()
            } else {
                0
            };
            let Some(part) = part else { continue };
            if output == 0 {
                continue;
            }
            // En aval d'une sortie d'égout qui rejette, ou nappe sous un sol
            // pollué : eau polluée.
            let polluted = (kind.draws_groundwater() && s.fouled)
                || kind.needs_shore()
                    && outlets.iter().any(|o| {
                        let (a, b) = (plot_of(*o), plot_of(i));
                        let (dx, dy) = (i64::from((a.x - b.x).floor_to_int()), i64::from((a.y - b.y).floor_to_int()));
                        dx * dx + dy * dy <= POLLUTION_REACH_M * POLLUTION_REACH_M && s.shore_cm <= site(*o).shore_cm
                    });
            self.polluted_intakes[i] = polluted;
            self.flows[i] = output;
            supply += output;
            if polluted {
                polluted_supply += output;
                *dirty.entry(*part).or_default() += output;
            } else {
                *clean.entry(*part).or_default() += output;
            }
        }
        let mut demand = 0u64;
        for (service, part) in input.services.iter().zip(&service_parts) {
            let need = service.kind.water_demand_l();
            demand += need;
            if let Some(p) = part {
                let _ = take(clean.get_mut(p), need) || take(dirty.get_mut(p), need);
            }
        }
        self.taps.clear();
        self.taps.resize(input.buildings.slot_len(), Tap::Dry);
        let (mut dry_residents, mut polluted_residents) = (0u32, 0u32);
        for (slot, b, part) in &building_parts {
            let need = building_water_l(b);
            demand += need;
            let tap = match part {
                Some(p) if take(clean.get_mut(p), need) => Tap::Clean,
                Some(p) if take(dirty.get_mut(p), need) => Tap::Polluted,
                _ => Tap::Dry,
            };
            self.taps[*slot] = tap;
            if b.is_household() {
                match tap {
                    Tap::Dry => dry_residents += b.occupants,
                    Tap::Polluted => polluted_residents += b.occupants,
                    Tap::Clean => {}
                }
            }
        }
        self.supply_l = supply;
        self.polluted_supply_l = polluted_supply;
        self.demand_l = demand;
        self.sewage_capacity_l = capacity;
        self.dry_residents = dry_residents;
        self.undrained_residents = undrained_residents;
        self.polluted_residents = polluted_residents;
        self.last_update = Some(input.now);
        self.dirty = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_water_services_pump_or_drain_and_they_drink_nothing() {
        for kind in ServiceKind::ALL {
            let works = kind.water_peak_l() > 0 || kind.sewage_capacity_l() > 0;
            assert_eq!(works, kind.group() == ServiceGroup::Water, "{kind:?}");
            assert_eq!(kind.water_demand_l() == 0, kind.group() == ServiceGroup::Water, "{kind:?}");
            assert_eq!(kind.water_upkeep_cents() > 0, kind.group() == ServiceGroup::Water, "{kind:?}");
            assert!(!kind.needs_shore() || works);
        }
    }

    #[test]
    fn take_never_overdraws() {
        let mut room = 10;
        assert!(take(Some(&mut room), 4));
        assert!(!take(Some(&mut room), 7));
        assert_eq!(room, 6);
        assert!(!take(None, 0));
    }
}

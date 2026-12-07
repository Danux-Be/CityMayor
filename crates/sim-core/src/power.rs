//! Électricité (étape 8, lot 1 ; étude : `docs/CS2_SERVICES.md`).
//!
//! Comme dans Cities: Skylines II, **les routes portent le courant** : une
//! centrale alimente toute la partie du réseau routier (ouvert) où elle est
//! raccordée, et chaque bâtiment se raccorde à la route qui dessert sa
//! parcelle. Chaque partie connexe fait son propre bilan :
//!
//! - production : somme des centrales raccordées (le solaire suit le jour,
//!   l'éolien un vent déduit de l'heure) ;
//! - consommation : habitants, emplois et services raccordés ;
//! - quand la production manque, les bâtiments sont servis dans l'ordre des
//!   tuiles et les derniers sont coupés : le même état donne toujours les
//!   mêmes coupures (déterminisme, aucun tirage).
//!
//! Tout est en entiers (kW), sans flottants. Le bilan est refait toutes les
//! [`UPDATE_TICKS`], ou plus tôt quand le réseau change (pose d'une centrale,
//! d'une route, nouveau bâtiment), sans descendre sous [`MIN_GAP_TICKS`] : le
//! coût reste borné même dans une ville qui grandit à chaque tick.

use crate::building::{Building, BuildingKind, Buildings};
use crate::fixed::Fixed;
use crate::lots::LotLayer;
use crate::road::{Point, RoadNetwork};
use crate::service::{Service, ServiceGroup, ServiceKind};
use crate::time::Tick;

/// Intervalle normal entre deux bilans (ticks : un tiers d'heure de jeu).
pub const UPDATE_TICKS: u64 = 100;
/// Intervalle minimal quand le réseau a changé (ticks).
pub const MIN_GAP_TICKS: u64 = 20;
/// Distance de raccordement d'un service à sa route, depuis sa façade (m).
const SERVICE_REACH_M: i32 = 24;

/// Consommation d'un habitant (kW).
pub const RESIDENT_KW: u32 = 1;
/// Consommation d'un emploi de commerce (kW).
pub const SHOP_JOB_KW: u32 = 1;
/// Consommation d'un emploi industriel (kW).
pub const FACTORY_JOB_KW: u32 = 2;
/// Consommation d'un service par case d'emprise (kW).
pub const SERVICE_CELL_KW: u32 = 2;

impl ServiceKind {
    /// Production maximale d'une centrale (kW) ; 0 pour les autres services.
    #[must_use]
    pub const fn power_peak_kw(self) -> u32 {
        match self {
            Self::SmallCoalPlant => 25_000,
            Self::CoalPlant => 80_000,
            Self::GasPlant => 60_000,
            Self::NuclearPlant => 400_000,
            Self::GeothermalPlant => 40_000,
            Self::SolarStation => 20_000,
            Self::WindTurbine => 4_000,
            _ => 0,
        }
    }

    /// Entretien mensuel (centimes). Seule l'électricité a un effet dans ce
    /// lot : les autres services n'ont pas encore d'entretien.
    #[must_use]
    pub const fn upkeep_cents(self) -> i64 {
        match self {
            Self::SmallCoalPlant => 200_000,
            Self::CoalPlant => 600_000,
            Self::GasPlant => 450_000,
            Self::NuclearPlant => 2_000_000,
            Self::GeothermalPlant => 300_000,
            Self::SolarStation => 150_000,
            Self::WindTurbine => 20_000,
            Self::TransformerStation => 10_000,
            _ => 0,
        }
    }

    /// Consommation d'un service posé (kW) : les installations électriques
    /// n'en ont pas.
    #[must_use]
    pub const fn power_demand_kw(self) -> u32 {
        if matches!(self.group(), ServiceGroup::Electricity) {
            return 0;
        }
        let (w, d) = self.cells();
        (w * d) as u32 * SERVICE_CELL_KW
    }
}

/// Production d'une centrale à cette heure (kW).
#[must_use]
pub fn output_kw(kind: ServiceKind, hour: u8, wind_permille: u32) -> u32 {
    let peak = kind.power_peak_kw();
    let share = match kind {
        ServiceKind::SolarStation => daylight_permille(hour),
        ServiceKind::WindTurbine => wind_permille,
        _ => 1_000,
    };
    (u64::from(peak) * u64::from(share) / 1_000) as u32
}

/// Part du plein soleil selon l'heure (‰) : nuit de 20 h à 6 h.
#[must_use]
pub const fn daylight_permille(hour: u8) -> u32 {
    match hour {
        6 => 200,
        7 => 500,
        8 => 800,
        9..=16 => 1_000,
        17 => 800,
        18 => 500,
        19 => 200,
        _ => 0,
    }
}

/// Vent de l'heure (‰ de la puissance nominale d'une éolienne), de 200 à
/// 1 200 ‰. Déduit de l'heure seule : il ne consomme pas le générateur
/// aléatoire du monde (les parties enregistrées se rejouent à l'identique).
#[must_use]
pub fn wind_permille(hour_index: u64) -> u32 {
    let mut x = hour_index.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x57_1D_C0_DE;
    x ^= x >> 31;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 29;
    200 + (x % 1_001) as u32
}

/// Consommation d'un bâtiment (kW). Un chantier ne consomme rien.
#[must_use]
pub const fn building_demand_kw(b: &Building) -> u32 {
    if !b.complete {
        return 0;
    }
    match b.kind {
        BuildingKind::Household => b.occupants * RESIDENT_KW,
        BuildingKind::Shop => b.capacity * SHOP_JOB_KW,
        BuildingKind::Factory => b.capacity * FACTORY_JOB_KW,
    }
}

/// Bilan électrique de la ville.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PowerGrid {
    /// Bâtiment de la tuile alimenté, par case du slab des bâtiments.
    powered: Vec<bool>,
    /// Services alimentés, dans l'ordre de `World::services`.
    services_powered: Vec<bool>,
    /// Production disponible à l'heure du bilan (kW), toutes parties
    /// confondues.
    pub supply_kw: u32,
    /// Consommation demandée (kW).
    pub demand_kw: u32,
    /// Consommation servie (kW).
    pub served_kw: u32,
    /// Bâtiments livrés sans courant.
    pub unpowered_buildings: u32,
    /// Habitants sans courant.
    pub unpowered_residents: u32,
    last_update: Option<Tick>,
    dirty: bool,
}

/// Union-find sur les nœuds du réseau routier (partagé avec l'eau).
pub(crate) struct Components {
    parent: Vec<u32>,
}

impl Components {
    pub(crate) fn new(n: usize) -> Self {
        Self { parent: (0..n as u32).collect() }
    }

    /// Parties connexes des routes ouvertes à `now`.
    pub(crate) fn of_open_roads(roads: &RoadNetwork, now: Tick) -> Self {
        let mut parts = Self::new(roads.node_count() as usize);
        for (_, seg) in roads.segments() {
            if seg.is_open(now) {
                parts.union(seg.a.raw(), seg.b.raw());
            }
        }
        parts
    }

    /// Partie d'une route (par un de ses nœuds), si elle est ouverte.
    pub(crate) fn part_of_segment(&mut self, roads: &RoadNetwork, seg: crate::ids::SegmentId, now: Tick) -> Option<u32> {
        let s = roads.segment(seg)?;
        s.is_open(now).then(|| self.find(s.a.raw()))
    }

    /// Partie de la route devant la façade d'un service.
    pub(crate) fn part_of_service(&mut self, roads: &RoadNetwork, service: &Service, now: Tick) -> Option<u32> {
        let p = &service.plot;
        let face = Point::new(p.center.x + p.front.x.mul(p.half_depth), p.center.y + p.front.y.mul(p.half_depth));
        roads.nearest_on_road(face, Fixed::from_int(SERVICE_REACH_M)).and_then(|(seg, ..)| self.part_of_segment(roads, seg, now))
    }

    pub(crate) fn find(&mut self, mut i: u32) -> u32 {
        while self.parent[i as usize] != i {
            let up = self.parent[self.parent[i as usize] as usize];
            self.parent[i as usize] = up;
            i = up;
        }
        i
    }

    pub(crate) fn union(&mut self, a: u32, b: u32) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            // Toujours la plus petite racine : résultat indépendant de l'ordre.
            let (lo, hi) = if ra < rb { (ra, rb) } else { (rb, ra) };
            self.parent[hi as usize] = lo;
        }
    }
}

/// Ce que le bilan a besoin de savoir de la ville.
#[derive(Debug)]
pub struct PowerInputs<'a> {
    pub roads: &'a RoadNetwork,
    pub lots: &'a LotLayer,
    pub buildings: &'a Buildings,
    pub services: &'a [Service],
    pub now: Tick,
    pub hour: u8,
    /// Heures écoulées depuis le début de la partie (vent).
    pub hour_index: u64,
}

impl PowerGrid {
    /// Le réseau a changé : refaire le bilan dès que possible.
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    /// Bilan dû à ce tick ?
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

    /// Bâtiment de la case `slot` alimenté au dernier bilan.
    #[must_use]
    pub fn is_powered(&self, slot: usize) -> bool {
        self.powered.get(slot).copied().unwrap_or(false)
    }

    /// Service d'indice `index` alimenté au dernier bilan.
    #[must_use]
    pub fn service_powered(&self, index: usize) -> bool {
        self.services_powered.get(index).copied().unwrap_or(false)
    }

    /// Part des habitants sans courant, `[0, 1]`.
    #[must_use]
    pub fn unpowered_share(&self, population: u32) -> Fixed {
        if population == 0 {
            return Fixed::ZERO;
        }
        Fixed::from_ratio(self.unpowered_residents.min(population) as i32, population as i32).clamp01()
    }

    /// Refait le bilan.
    pub fn update(&mut self, input: &PowerInputs<'_>) {
        let roads = input.roads;
        let mut parts = Components::of_open_roads(roads, input.now);

        // Production et consommation des services, par partie.
        let mut supply: std::collections::BTreeMap<u32, u64> = std::collections::BTreeMap::new();
        let mut service_parts: Vec<Option<u32>> = Vec::with_capacity(input.services.len());
        let wind = wind_permille(input.hour_index);
        for service in input.services {
            let part = parts.part_of_service(roads, service, input.now);
            if let Some(part) = part {
                *supply.entry(part).or_default() += u64::from(output_kw(service.kind, input.hour, wind));
            }
            service_parts.push(part);
        }

        // Consommateurs dans l'ordre : services, puis bâtiments par tuile.
        let mut left = supply.clone();
        let mut served = 0u64;
        let mut demand = 0u64;
        self.services_powered.clear();
        for (service, part) in input.services.iter().zip(&service_parts) {
            let need = u64::from(service.kind.power_demand_kw());
            demand += need;
            let ok = part.and_then(|p| left.get_mut(&p)).is_some_and(|room| {
                if *room >= need {
                    *room -= need;
                    true
                } else {
                    false
                }
            });
            if ok {
                served += need;
            }
            self.services_powered.push(ok || (need == 0 && part.is_some_and(|p| supply.contains_key(&p))));
        }
        self.powered.clear();
        self.powered.resize(input.buildings.slot_len(), false);
        let (mut unpowered_buildings, mut unpowered_residents) = (0u32, 0u32);
        for (id, b) in input.buildings.iter() {
            if !b.complete {
                continue;
            }
            let need = u64::from(building_demand_kw(b));
            demand += need;
            let part = input.lots.at(b.tile).and_then(|lot| parts.part_of_segment(roads, lot.segment, input.now));
            let ok = part.and_then(|p| left.get_mut(&p)).is_some_and(|room| {
                if *room >= need {
                    *room -= need;
                    true
                } else {
                    false
                }
            });
            if ok {
                served += need;
                self.powered[id.index()] = true;
            } else {
                unpowered_buildings += 1;
                if b.is_household() {
                    unpowered_residents += b.occupants;
                }
            }
        }
        let clamp = |v: u64| v.min(u64::from(u32::MAX)) as u32;
        self.supply_kw = clamp(supply.values().sum());
        self.demand_kw = clamp(demand);
        self.served_kw = clamp(served);
        self.unpowered_buildings = unpowered_buildings;
        self.unpowered_residents = unpowered_residents;
        self.last_update = Some(input.now);
        self.dirty = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solar_sleeps_at_night_and_wind_varies() {
        assert_eq!(output_kw(ServiceKind::SolarStation, 2, 500), 0);
        assert_eq!(output_kw(ServiceKind::SolarStation, 12, 500), ServiceKind::SolarStation.power_peak_kw());
        assert_eq!(output_kw(ServiceKind::CoalPlant, 2, 0), 80_000);
        let winds: Vec<u32> = (0..200).map(wind_permille).collect();
        assert!(winds.iter().all(|w| (200..=1_200).contains(w)));
        let (lo, hi) = (winds.iter().min().unwrap(), winds.iter().max().unwrap());
        assert!(hi - lo > 600, "vent trop régulier : {lo}..{hi}");
        assert_eq!(wind_permille(42), wind_permille(42));
    }

    #[test]
    fn only_power_services_produce_and_they_consume_nothing() {
        for kind in ServiceKind::ALL {
            let producer = kind.power_peak_kw() > 0;
            assert!(!producer || kind.group() == ServiceGroup::Electricity, "{kind:?}");
            assert_eq!(kind.power_demand_kw() == 0, kind.group() == ServiceGroup::Electricity, "{kind:?}");
            assert!(!producer || kind.upkeep_cents() > 0, "{kind:?}");
        }
    }

    #[test]
    fn components_do_not_depend_on_union_order() {
        let mut a = Components::new(6);
        a.union(4, 5);
        a.union(1, 4);
        let mut b = Components::new(6);
        b.union(1, 4);
        b.union(5, 4);
        for i in 0..6 {
            assert_eq!(a.find(i), b.find(i));
        }
        assert_ne!(a.find(0), a.find(1));
    }
}

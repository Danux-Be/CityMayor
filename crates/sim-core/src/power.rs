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
use crate::transmission::{HvNetwork, OUTSIDE_KW, TRANSFORMER_KW};
use std::collections::BTreeMap;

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
            Self::BatteryStorage => 100_000,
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

/// Production d'une centrale à cette heure (kW), extensions comprises.
#[must_use]
pub fn output_kw(service: &crate::service::Service, hour: u8, wind_permille: u32) -> u32 {
    let (kind, peak) = (service.kind, service.power_peak_kw());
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
    /// Puissance achetée à l'extérieur au dernier bilan (kW).
    pub import_kw: u32,
    /// Puissance vendue à l'extérieur au dernier bilan (kW).
    pub export_kw: u32,
    /// Puissance passée par les lignes haute tension d'un quartier à un
    /// autre au dernier bilan (kW).
    pub transfer_kw: u32,
    /// Batteries : identifiant du service, énergie stockée (kWh), puissance
    /// en cours (kW, positive en charge).
    /// Par batterie : énergie stockée (kWh), puissance du moment (kW,
    /// négative en décharge), capacité (kWh) et puissance maximale (kW).
    batteries: BTreeMap<u32, (u64, i64, u64, u64)>,
    /// Échanges du mois : kW × ticks achetés, vendus, et ticks comptés.
    ledger: [u64; 3],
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
    /// Haute tension, batteries et échanges (règles
    /// [`crate::TRANSMISSION_RULES`]) : réseaux haute tension posés.
    pub transmission: Option<&'a [HvNetwork]>,
    /// Ticks par heure de jeu (énergie des batteries).
    pub ticks_per_hour: u64,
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

    /// Énergie stockée dans les batteries (kWh) et capacité totale.
    #[must_use]
    pub fn stored_kwh(&self) -> (u64, u64) {
        (self.batteries.values().map(|b| b.0).sum(), self.batteries.values().map(|b| b.2).sum())
    }

    /// Énergie stockée dans la batterie d'identifiant `id` (kWh).
    #[must_use]
    pub fn battery_kwh(&self, id: u32) -> u64 {
        self.batteries.get(&id).map_or(0, |b| b.0)
    }

    /// Puissances moyennes achetée et vendue depuis le début du mois (kW).
    #[must_use]
    pub fn month_trade_kw(&self) -> (u64, u64) {
        let [bought, sold, ticks] = self.ledger;
        match (bought.checked_div(ticks), sold.checked_div(ticks)) {
            (Some(b), Some(s)) => (b, s),
            _ => (u64::from(self.import_kw), u64::from(self.export_kw)),
        }
    }

    /// Nouveau mois : les échanges repartent de zéro.
    pub fn reset_ledger(&mut self) {
        self.ledger = [0; 3];
    }

    /// Refait le bilan.
    pub fn update(&mut self, input: &PowerInputs<'_>) {
        let roads = input.roads;
        let mut parts = Components::of_open_roads(roads, input.now);

        // Ce qui s'est passé depuis le bilan précédent : énergie des
        // batteries, échanges du mois.
        let elapsed = self.last_update.map_or(0, |last| input.now.raw().saturating_sub(last.raw()));
        let tph = input.ticks_per_hour.max(1);
        for (stored, rate, capacity, _) in self.batteries.values_mut() {
            let moved = rate.unsigned_abs() * elapsed / tph;
            *stored = if *rate >= 0 { (*stored + moved).min(*capacity) } else { stored.saturating_sub(moved) };
        }
        self.ledger[0] += u64::from(self.import_kw) * elapsed;
        self.ledger[1] += u64::from(self.export_kw) * elapsed;
        self.ledger[2] += elapsed;

        // Production et consommation des services, par partie.
        let mut supply: BTreeMap<u32, u64> = BTreeMap::new();
        let mut service_parts: Vec<Option<u32>> = Vec::with_capacity(input.services.len());
        let mut outputs: Vec<u64> = Vec::with_capacity(input.services.len());
        let wind = wind_permille(input.hour_index);
        for service in input.services {
            let part = parts.part_of_service(roads, service, input.now);
            let output = u64::from(output_kw(service, input.hour, wind));
            if let Some(part) = part {
                *supply.entry(part).or_default() += output;
            }
            service_parts.push(part);
            outputs.push(output);
        }
        let building_parts: Vec<Option<u32>> = input
            .buildings
            .iter()
            .map(|(_, b)| if b.complete { input.lots.at(b.tile).and_then(|lot| parts.part_of_segment(roads, lot.segment, input.now)) } else { None })
            .collect();

        // Haute tension : ce que chaque partie reçoit (+) ou cède (−).
        let mut flow: BTreeMap<u32, i64> = BTreeMap::new();
        let mut injected = 0u64;
        // Quartiers qu'un transformateur relie à une source (ils peuvent
        // recevoir, même vides).
        let mut reachable: std::collections::BTreeSet<u32> = std::collections::BTreeSet::new();
        if let Some(networks) = input.transmission {
            let mut need: BTreeMap<u32, u64> = BTreeMap::new();
            for (service, part) in input.services.iter().zip(&service_parts) {
                if let Some(p) = part {
                    *need.entry(*p).or_default() += u64::from(service.kind.power_demand_kw());
                }
            }
            for ((_, b), part) in input.buildings.iter().zip(&building_parts) {
                if let Some(p) = part {
                    *need.entry(*p).or_default() += u64::from(building_demand_kw(b));
                }
            }
            let mut net: BTreeMap<u32, i64> = BTreeMap::new();
            for p in supply.keys().chain(need.keys()) {
                let v = supply.get(p).copied().unwrap_or(0) as i64 - need.get(p).copied().unwrap_or(0) as i64;
                net.insert(*p, v);
            }
            for network in networks {
                let fed = network.outside > 0
                    || network.services.iter().any(|&i| {
                        let kind = input.services.get(i).map(|s| s.kind);
                        outputs.get(i).copied().unwrap_or(0) > 0 || kind.is_some_and(|k| k.is_battery())
                    });
                if fed {
                    for &i in &network.services {
                        if let (Some(s), Some(Some(p))) = (input.services.get(i), service_parts.get(i)) {
                            if s.kind == ServiceKind::TransformerStation {
                                reachable.insert(*p);
                            }
                        }
                    }
                }
            }
            injected = self.balance(input, networks, &service_parts, &outputs, &mut net, &mut flow);
        } else {
            self.batteries.clear();
            (self.import_kw, self.export_kw, self.transfer_kw) = (0, 0, 0);
        }

        let mut left = supply.clone();
        for (p, f) in &flow {
            let room = left.entry(*p).or_default();
            *room = room.saturating_add_signed(*f);
        }
        // Règles 7 : un bâtiment vide n'est alimenté que si son quartier a
        // vraiment du courant (avant, un quartier sans production mais avec
        // un service comptait pour 0 kW disponible, et ses logements vides
        // passaient pour alimentés : on y emménageait, puis on en partait).
        let mut lit: std::collections::BTreeSet<u32> = left.iter().filter(|(_, v)| **v > 0).map(|(p, _)| *p).collect();
        lit.extend(reachable);
        let strict = input.transmission.is_some();

        // Consommateurs dans l'ordre : services, puis bâtiments par tuile.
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
            self.services_powered.push(ok || (need == 0 && part.is_some_and(|p| left.contains_key(&p))));
        }
        self.powered.clear();
        self.powered.resize(input.buildings.slot_len(), false);
        let (mut unpowered_buildings, mut unpowered_residents) = (0u32, 0u32);
        for ((id, b), part) in input.buildings.iter().zip(&building_parts) {
            if !b.complete {
                continue;
            }
            let need = u64::from(building_demand_kw(b));
            demand += need;
            let dark = strict && need == 0 && !part.is_some_and(|p| lit.contains(&p));
            let ok = !dark
                && part.and_then(|p| left.get_mut(&p)).is_some_and(|room| {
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
        self.supply_kw = clamp(supply.values().sum::<u64>() + injected);
        self.demand_kw = clamp(demand);
        self.served_kw = clamp(served);
        self.unpowered_buildings = unpowered_buildings;
        self.unpowered_residents = unpowered_residents;
        self.last_update = Some(input.now);
        self.dirty = false;
    }

    /// Batteries, haute tension et échanges. `net` : surplus (+) ou manque
    /// (−) de chaque partie, mis à jour ; `flow` : ce que chaque partie reçoit
    /// ou cède. Renvoie la production des centrales sans route, injectée
    /// directement dans les lignes.
    pub(crate) fn balance(
        &mut self,
        input: &PowerInputs<'_>,
        networks: &[HvNetwork],
        service_parts: &[Option<u32>],
        outputs: &[u64],
        net: &mut BTreeMap<u32, i64>,
        flow: &mut BTreeMap<u32, i64>,
    ) -> u64 {
        let tph = input.ticks_per_hour.max(1);
        let move_to = |flow: &mut BTreeMap<u32, i64>, net: &mut BTreeMap<u32, i64>, p: u32, kw: i64| {
            *flow.entry(p).or_default() += kw;
            *net.entry(p).or_default() += kw;
        };
        // Batteries présentes (les démolies s'oublient), puissance remise à
        // zéro avant décision.
        let mut batteries: BTreeMap<u32, (u64, i64, u64, u64)> = BTreeMap::new();
        for s in input.services.iter().filter(|s| s.kind.is_battery()) {
            let capacity = s.battery_capacity_kwh();
            batteries.insert(s.id, (self.batteries.get(&s.id).map_or(0, |b| b.0.min(capacity)), 0, capacity, s.battery_power_kw()));
        }
        self.batteries = batteries;
        let battery_parts: Vec<(u32, u32)> =
            input.services.iter().zip(service_parts).filter(|(s, _)| s.kind.is_battery()).filter_map(|(s, p)| p.map(|p| (s.id, p))).collect();

        // 1. Les batteries comblent le manque de leur quartier.
        for (id, p) in &battery_parts {
            let short = -net.get(p).copied().unwrap_or(0);
            let Some(battery) = self.batteries.get_mut(id) else { continue };
            let can = (battery.0 * tph / crate::power::UPDATE_TICKS).min(battery.3) as i64;
            let kw = short.min(can);
            if kw > 0 {
                battery.1 = -kw;
                move_to(flow, net, *p, kw);
            }
        }

        // 2. Réseaux haute tension : les quartiers en surplus aident ceux qui
        // manquent, puis l'extérieur.
        let (mut import, mut transfer, mut injected) = (0u64, 0u64, 0u64);
        let mut ports_of: Vec<BTreeMap<u32, u64>> = Vec::with_capacity(networks.len());
        let mut spare_of: Vec<u64> = Vec::with_capacity(networks.len());
        for network in networks {
            // Ce qu'un quartier peut recevoir (transformateurs) et céder
            // (transformateurs et centrales accrochées).
            let (mut ports_in, mut ports): (BTreeMap<u32, u64>, BTreeMap<u32, u64>) = (BTreeMap::new(), BTreeMap::new());
            let mut spare = 0u64;
            for &i in &network.services {
                let Some(service) = input.services.get(i) else { continue };
                let output = outputs.get(i).copied().unwrap_or(0);
                match service_parts.get(i).copied().flatten() {
                    Some(p) if service.kind == ServiceKind::TransformerStation => {
                        *ports_in.entry(p).or_default() += u64::from(TRANSFORMER_KW);
                        *ports.entry(p).or_default() += u64::from(TRANSFORMER_KW);
                    }
                    // Une centrale accrochée pousse sa production dans la ligne.
                    Some(p) => *ports.entry(p).or_default() += output,
                    None => spare += output,
                }
            }
            injected += spare;
            let mut outside = u64::from(network.outside) * u64::from(OUTSIDE_KW);
            let keys: Vec<u32> = ports.keys().copied().collect();
            for (&p, &port_in) in &ports_in {
                let short = -net.get(&p).copied().unwrap_or(0);
                if short <= 0 {
                    continue;
                }
                let want = (short as u64).min(port_in);
                let mut got = want.min(spare);
                spare -= got;
                // Puis les quartiers en surplus du même réseau.
                for &q in &keys {
                    if got >= want {
                        break;
                    }
                    if q == p {
                        continue;
                    }
                    let offer = (net.get(&q).copied().unwrap_or(0).max(0) as u64).min(ports[&q]);
                    let take = offer.min(want - got);
                    if take > 0 {
                        move_to(flow, net, q, -(take as i64));
                        *ports.entry(q).or_default() -= take;
                        transfer += take;
                        got += take;
                    }
                }
                let bought = (want - got).min(outside);
                outside -= bought;
                import += bought;
                got += bought;
                // Le transformateur sert dans les deux sens : moins de place
                // pour céder ensuite.
                let port = ports.entry(p).or_default();
                *port = port.saturating_sub(got);
                move_to(flow, net, p, got as i64);
            }
            ports_of.push(ports);
            spare_of.push(spare);
        }

        // 3. Le surplus restant charge les batteries de son quartier.
        for (id, p) in &battery_parts {
            let extra = net.get(p).copied().unwrap_or(0);
            let Some(battery) = self.batteries.get_mut(id) else { continue };
            let room = ((battery.2 - battery.0) * tph / crate::power::UPDATE_TICKS).min(battery.3) as i64;
            let kw = extra.min(room);
            if kw > 0 && battery.1 == 0 {
                battery.1 = kw;
                move_to(flow, net, *p, -kw);
            }
        }

        // 4. Ce qui reste encore se vend, si le réseau sort de la carte.
        let mut export = 0u64;
        for ((network, ports), spare) in networks.iter().zip(&ports_of).zip(spare_of) {
            let mut room = u64::from(network.outside) * u64::from(OUTSIDE_KW);
            if room == 0 {
                continue;
            }
            let sold = spare.min(room);
            room -= sold;
            export += sold;
            for (&p, port) in ports {
                let offer = (net.get(&p).copied().unwrap_or(0).max(0) as u64).min(*port).min(room);
                if offer > 0 {
                    move_to(flow, net, p, -(offer as i64));
                    room -= offer;
                    export += offer;
                }
            }
        }
        let clamp = |v: u64| v.min(u64::from(u32::MAX)) as u32;
        (self.import_kw, self.export_kw, self.transfer_kw) = (clamp(import), clamp(export), clamp(transfer));
        injected
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solar_sleeps_at_night_and_wind_varies() {
        let plant = |kind| crate::service::Service {
            id: 0,
            kind,
            plot: crate::service::Plot { center: Point::default(), front: Point::new(Fixed::ZERO, Fixed::ONE), half_width: Fixed::ONE, half_depth: Fixed::ONE },
            modules: crate::module::Modules::default(),
        };
        assert_eq!(output_kw(&plant(ServiceKind::SolarStation), 2, 500), 0);
        assert_eq!(output_kw(&plant(ServiceKind::SolarStation), 12, 500), ServiceKind::SolarStation.power_peak_kw());
        assert_eq!(output_kw(&plant(ServiceKind::CoalPlant), 2, 0), 80_000);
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

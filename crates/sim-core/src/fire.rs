//! Incendies et pompiers (étape 8, lot 9 ; étude : `docs/CS2_SERVICES.md`).
//!
//! - **Départs de feu** : chaque bâtiment livré peut prendre feu. Risque par
//!   jour selon son genre (logement, commerce, usine) et sa taille ; deux fois
//!   moins à portée d'une caserne (prévention) ; moitié moins sous la pluie,
//!   moitié plus par forte chaleur sèche.
//! - **Feu** : sans pompiers, un bâtiment brûle entièrement en
//!   [`BURN_TICKS`] ticks ; un feu avancé gagne les bâtiments voisins.
//! - **Intervention** : la caserne la plus proche par la route qui a un
//!   camion libre l'envoie (jusqu'à [`RESPONSE_RANGE_MS`] de route). Arrivé
//!   au bout de son temps de route, le camion éteint le feu en
//!   [`EXTINGUISH_TICKS`] ticks, puis rentre ; il reste occupé tout ce temps.
//! - Un bâtiment entièrement brûlé est détruit : ses habitants partent, la
//!   parcelle reste zonée et se reconstruit.
//!
//! Tirages entiers et reproductibles ([`crate::coverage::draw`]).

use std::collections::{BTreeMap, VecDeque};

use crate::building::{Building, BuildingKind, Buildings};
use crate::coverage::{Reach, draw};
use crate::fixed::Fixed;
use crate::heli::{self, SortieKind};
use crate::ids::{BuildingId, TileId};
use crate::lots::LotLayer;
use crate::road::RoadNetwork;
use crate::service::{Service, ServiceKind};
use crate::time::Tick;

/// Extinction par un hélicoptère seul (ticks).
pub const AIR_EXTINGUISH_TICKS: u64 = 2 * EXTINGUISH_TICKS;
/// Intervalle entre deux tournées (ticks : 4 min de jeu).
pub const ROUND_TICKS: u64 = 20;
/// Temps de route maximal d'un camion de pompiers (ms : 10 min).
pub const RESPONSE_RANGE_MS: u64 = 600_000;
/// Durée d'un feu qui brûle tout le bâtiment, sans pompiers (ticks).
pub const BURN_TICKS: u64 = 1_000;
/// Durée de l'extinction, camion arrivé (ticks).
pub const EXTINGUISH_TICKS: u64 = 150;
/// Dégâts (‰) à partir desquels un feu gagne les voisins.
pub const SPREAD_FROM_PERMILLE: u32 = 300;
/// Propagation à chaque voisin : 1 % par tournée de 20 ticks, à
/// 7 200 ticks par jour (dix-millièmes par jour).
const SPREAD_BP: u64 = 36_000;
/// Écart entre deux parcelles voisines au plus (m).
const NEIGHBOUR_GAP_M: i32 = 3;
/// Rayon de recherche des voisins (m) : au-delà, les parcelles ne se
/// touchent jamais.
const NEIGHBOUR_SEARCH_M: i32 = 48;
/// Départs de feu par jour, par bâtiment (dix-millièmes) : logement,
/// commerce, usine.
const IGNITION_BP: [u64; 3] = [8, 15, 40];
/// Journée de jeu (ms).
const DAY_MS: u64 = 86_400_000;

impl ServiceKind {
    /// Camions de pompiers.
    #[must_use]
    pub const fn fire_trucks(self) -> u32 {
        match self {
            Self::FireHouse => 2,
            Self::FireStation => 5,
            _ => 0,
        }
    }

    /// Entretien mensuel des casernes (centimes).
    #[must_use]
    pub const fn fire_upkeep_cents(self) -> i64 {
        match self {
            Self::FireHouse => 60_000,
            Self::FireStation => 180_000,
            _ => 0,
        }
    }
}

/// Départs de feu par jour d'un bâtiment (dix-millièmes), avant météo et
/// prévention : selon le genre, et jusqu'à 4 fois pour les grands.
#[must_use]
pub const fn ignition_bp(b: &Building) -> u64 {
    let base = match b.kind {
        BuildingKind::Household => IGNITION_BP[0],
        BuildingKind::Shop => IGNITION_BP[1],
        BuildingKind::Factory => IGNITION_BP[2],
    };
    let size = 1 + b.capacity as u64 / 50;
    base * if size > 4 { 4 } else { size }
}

/// Un feu en cours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blaze {
    pub started: Tick,
    /// Dégâts, en millièmes (1 000 : détruit).
    pub damage: u32,
    /// Caserne qui intervient (indice de service) et arrivée du camion.
    pub truck: Option<(usize, Tick)>,
    /// Hélicoptère qui largue de l'eau (règles 41) : base et arrivée.
    pub air: Option<(usize, Tick)>,
}

impl Blaze {
    /// Le camion est-il sur place ?
    #[must_use]
    pub fn fighting(&self, now: Tick) -> bool {
        self.truck.is_some_and(|(_, at)| now >= at)
    }

    /// L'hélicoptère largue-t-il de l'eau ?
    #[must_use]
    pub fn bombing(&self, now: Tick) -> bool {
        self.air.is_some_and(|(_, at)| now >= at)
    }
}

/// Ce que les pompiers ont besoin de savoir de la ville.
#[derive(Debug)]
pub struct FireInputs<'a> {
    pub roads: &'a RoadNetwork,
    pub lots: &'a LotLayer,
    pub buildings: &'a Buildings,
    pub services: &'a [Service],
    /// Largeur et hauteur de la carte (tuiles), pour les voisins.
    pub width: u32,
    pub height: u32,
    /// Côté d'une tuile (m).
    pub tile_size_m: i32,
    /// Météo : risque en millièmes (1 000 : normal).
    pub weather_permille: u64,
    pub ticks_per_day: u64,
    pub now: Tick,
    /// Hélicoptères bombardiers d'eau (règles 41).
    pub air: bool,
}

/// Ce qu'une tournée a changé dans la ville.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FireReport {
    /// Bâtiments qui viennent de prendre feu.
    pub ignited: Vec<BuildingId>,
    /// Bâtiments détruits par le feu (à retirer).
    pub destroyed: Vec<BuildingId>,
    /// Hélicoptères partis : base (indice de service), bâtiment, arrivée.
    pub sorties: Vec<(usize, BuildingId, Tick)>,
}

/// Incendies et casernes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fire {
    /// Feux en cours, par case du slab.
    blazes: BTreeMap<u32, Blaze>,
    reach: Reach,
    /// Par case : casernes à portée (temps de route, indice), plus proche
    /// d'abord.
    options: BTreeMap<u32, Vec<(u64, u32)>>,
    /// Par caserne : retour des camions partis.
    returns: Vec<Vec<Tick>>,
    /// Par caserne : feux éteints, au tick de l'extinction (dernier jour).
    put_out: Vec<VecDeque<Tick>>,
    /// Destructions du dernier jour.
    losses: VecDeque<Tick>,
    /// Départs de feu du dernier jour.
    starts: VecDeque<Tick>,
    /// Feux en cours.
    pub burning: u32,
    /// Feux partis depuis un jour.
    pub fires_today: u32,
    /// Bâtiments détruits depuis un jour.
    pub destroyed_today: u32,
    /// Camions de toutes les casernes, et ceux qui sont dehors.
    pub trucks: u32,
    pub trucks_out: u32,
    /// Bombardiers d'eau des bases, et ceux qui sont dehors.
    pub helicopters: u32,
    pub helicopters_out: u32,
    /// Par base : retour des hélicoptères partis.
    air_returns: Vec<Vec<Tick>>,
    last_round: Option<Tick>,
    dirty: bool,
    complete_seen: usize,
}

impl Fire {
    /// Envoie les bombardiers d'eau libres sur les feux qu'aucun camion
    /// n'atteint avant eux.
    fn dispatch_air(&mut self, input: &FireInputs<'_>, ms_per_tick: u64, report: &mut FireReport) {
        let now = input.now;
        let bases: Vec<(usize, u32)> = input
            .services
            .iter()
            .enumerate()
            .filter(|(_, s)| s.kind.air_mission() == Some(SortieKind::Fire))
            .map(|(i, s)| (i, s.helicopters()))
            .filter(|(_, n)| *n > 0)
            .collect();
        if bases.is_empty() {
            return;
        }
        let mut waiting: Vec<(Tick, u32)> = self.blazes.iter().filter(|(_, b)| b.air.is_none()).map(|(slot, b)| (b.started, *slot)).collect();
        waiting.sort_unstable();
        for (_, slot) in waiting {
            let id = BuildingId::new(slot);
            let Some(target) = input.buildings.get(id).and_then(|b| input.lots.at(b.tile)).map(|l| l.center) else { continue };
            let best = bases
                .iter()
                .filter(|(i, n)| (self.air_returns[*i].len() as u32) < *n)
                .map(|(i, _)| (heli::distance_m(heli::base_point(&input.services[*i]), target), *i))
                .filter(|(d, _)| *d <= heli::AIR_RANGE_M)
                .min();
            let Some((_, index)) = best else { continue };
            let flight = heli::flight_ms(heli::base_point(&input.services[index]), target).div_ceil(ms_per_tick);
            let arrives = Tick::new(now.raw() + flight);
            let Some(blaze) = self.blazes.get_mut(&slot) else { continue };
            if blaze.truck.is_some_and(|(_, at)| at <= arrives) {
                continue;
            }
            blaze.air = Some((index, arrives));
            self.air_returns[index].push(Tick::new(arrives.raw() + AIR_EXTINGUISH_TICKS + flight));
            report.sorties.push((index, id, arrives));
        }
    }
}

/// Bâtiments livrés dont la parcelle touche presque celle de `id` : centres
/// à moins de la somme des demi-côtés, plus [`NEIGHBOUR_GAP_M`].
fn neighbours(input: &FireInputs<'_>, id: BuildingId) -> Vec<BuildingId> {
    let Some(lot) = input.buildings.get(id).and_then(|b| input.lots.at(b.tile)) else { return Vec::new() };
    let half = |w: Fixed, d: Fixed| (w.max(d).raw() / 2) as i128;
    let (w, h) = (i64::from(input.width), i64::from(input.height));
    let (x, y) = (id.index() as i64 % w.max(1), id.index() as i64 / w.max(1));
    let k = i64::from(NEIGHBOUR_SEARCH_M / input.tile_size_m.max(1) + 1);
    let gap = i128::from(Fixed::from_int(NEIGHBOUR_GAP_M).raw());
    let mut out = Vec::new();
    for ny in (y - k).max(0)..=(y + k).min(h - 1) {
        for nx in (x - k).max(0)..=(x + k).min(w - 1) {
            let tile = TileId::new((ny * w + nx) as u32);
            let Some(other) = input.buildings.at(tile).filter(|o| *o != id) else { continue };
            if !input.buildings.get(other).is_some_and(|b| b.complete) {
                continue;
            }
            let Some(near) = input.lots.at(tile) else { continue };
            let (dx, dy) = (i128::from((near.center.x - lot.center.x).raw()), i128::from((near.center.y - lot.center.y).raw()));
            let reach = half(lot.width, lot.depth) + half(near.width, near.depth) + gap;
            if dx * dx + dy * dy <= reach * reach {
                out.push(other);
            }
        }
    }
    out
}

/// Retire de `queue` ce qui date de plus d'un jour.
fn trim(queue: &mut VecDeque<Tick>, now: Tick, per_day: u64) {
    while queue.front().is_some_and(|t| now.raw().saturating_sub(t.raw()) >= per_day) {
        queue.pop_front();
    }
}

impl Fire {
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    #[must_use]
    pub fn due(&self, now: Tick) -> bool {
        self.last_round.is_none_or(|last| now.raw().saturating_sub(last.raw()) >= ROUND_TICKS)
    }

    /// Le feu en cours à la case `slot`.
    #[must_use]
    pub fn blaze(&self, slot: usize) -> Option<&Blaze> {
        self.blazes.get(&(slot as u32))
    }

    /// Feux en cours : case et feu.
    pub fn blazes(&self) -> impl Iterator<Item = (usize, &Blaze)> {
        self.blazes.iter().map(|(slot, b)| (*slot as usize, b))
    }

    /// Temps de route (ms) depuis la caserne la plus proche.
    #[must_use]
    pub fn response_ms(&self, slot: usize) -> Option<u64> {
        self.reach.nearest_ms(slot)
    }

    /// Caserne la plus proche de la case `slot` (indice de service).
    #[must_use]
    pub fn station_of(&self, slot: usize) -> Option<usize> {
        self.reach.nearest(slot)
    }

    /// Bâtiments à portée de la caserne d'indice `index`.
    #[must_use]
    pub fn round_of(&self, index: usize) -> &[u32] {
        self.reach.round(index)
    }

    /// Camions dehors de la caserne d'indice `index`.
    #[must_use]
    pub fn out_of(&self, index: usize, now: Tick) -> u32 {
        self.returns.get(index).map_or(0, |r| r.iter().filter(|t| **t > now).count() as u32)
    }

    /// Feux éteints depuis un jour par la caserne d'indice `index`.
    #[must_use]
    pub fn put_out_today(&self, index: usize) -> u32 {
        self.put_out.get(index).map_or(0, |q| q.len() as u32)
    }

    /// Vue « Incendies » d'un bâtiment, `[0, 1]` : 1 s'il brûle ou si aucune
    /// caserne n'est à portée ; sinon le temps de route rapporté à la portée.
    #[must_use]
    pub fn level(&self, slot: usize) -> Fixed {
        if self.blazes.contains_key(&(slot as u32)) {
            return Fixed::ONE;
        }
        self.response_ms(slot).map_or(Fixed::ONE, |ms| Fixed::from_ratio((ms / 1_000) as i32, (RESPONSE_RANGE_MS / 1_000) as i32).clamp01())
    }

    /// Met le feu à la case `slot` (tests et visites guidées).
    pub fn ignite(&mut self, slot: usize, now: Tick) {
        if let std::collections::btree_map::Entry::Vacant(e) = self.blazes.entry(slot as u32) {
            e.insert(Blaze { started: now, damage: 0, truck: None, air: None });
            self.starts.push_back(now);
        }
    }

    /// Une tournée : départs de feu, propagation, camions, dégâts.
    pub fn update(&mut self, input: &FireInputs<'_>) -> FireReport {
        let mut report = FireReport::default();
        let per_day = input.ticks_per_day.max(1);
        let now = input.now;
        let tick = now.raw();
        let slots = input.buildings.slot_len();
        let complete = input.buildings.iter().filter(|(_, b)| b.complete).count();
        if self.dirty || complete != self.complete_seen || self.reach.rounds.len() != input.services.len() || self.reach.served_by.len() != slots {
            self.reach = Reach::compute(input.roads, input.lots, input.buildings, input.services, now, RESPONSE_RANGE_MS, |k| k.fire_trucks() > 0);
            self.options.clear();
            for (index, (round, costs)) in self.reach.rounds.iter().zip(&self.reach.costs).enumerate() {
                for (slot, cost) in round.iter().zip(costs) {
                    self.options.entry(*slot).or_default().push((*cost, index as u32));
                }
            }
            for list in self.options.values_mut() {
                list.sort_unstable();
            }
            self.dirty = false;
            self.complete_seen = complete;
        }
        if self.returns.len() != input.services.len() {
            self.returns = vec![Vec::new(); input.services.len()];
            self.put_out = vec![VecDeque::new(); input.services.len()];
        }
        if self.air_returns.len() != input.services.len() {
            self.air_returns = vec![Vec::new(); input.services.len()];
        }
        for r in self.returns.iter_mut().chain(self.air_returns.iter_mut()) {
            r.retain(|t| *t > now);
        }

        // --- bâtiments démolis entre-temps : leur feu s'arrête.
        self.blazes.retain(|slot, _| input.buildings.get(BuildingId::new(*slot)).is_some_and(|b| b.complete));

        // --- départs de feu.
        for (id, b) in input.buildings.iter() {
            let slot = id.index();
            if !b.complete || self.blazes.contains_key(&(slot as u32)) {
                continue;
            }
            let mut bp = ignition_bp(b) * input.weather_permille / 1_000;
            if self.reach.nearest(slot).is_some() {
                bp /= 2;
            }
            if draw(1, bp, ROUND_TICKS, per_day, (tick << 24) ^ ((slot as u64) << 3) ^ 0xF1) > 0 {
                self.blazes.insert(slot as u32, Blaze { started: now, damage: 0, truck: None, air: None });
                report.ignited.push(id);
            }
        }

        // --- propagation aux voisins (feux avancés, pompiers pas encore là).
        let mut spread = Vec::new();
        for (slot, blaze) in &self.blazes {
            if blaze.damage < SPREAD_FROM_PERMILLE || blaze.fighting(now) || blaze.bombing(now) {
                continue;
            }
            for id in neighbours(input, BuildingId::new(*slot)) {
                if draw(1, SPREAD_BP, ROUND_TICKS, per_day, (tick << 24) ^ (u64::from(*slot) << 20) ^ u64::from(id.raw()) ^ 0x5F) > 0 {
                    spread.push(id);
                }
            }
        }
        for id in spread {
            if let std::collections::btree_map::Entry::Vacant(e) = self.blazes.entry(id.raw()) {
                e.insert(Blaze { started: now, damage: 0, truck: None, air: None });
                report.ignited.push(id);
            }
        }

        // --- départ des camions : les feux les plus anciens d'abord.
        let ms_per_tick = (DAY_MS / per_day).max(1);
        let mut waiting: Vec<(Tick, u32)> = self.blazes.iter().filter(|(_, b)| b.truck.is_none()).map(|(slot, b)| (b.started, *slot)).collect();
        waiting.sort_unstable();
        for (_, slot) in waiting {
            let Some(options) = self.options.get(&slot) else { continue };
            for (cost, index) in options {
                let index = *index as usize;
                let trucks = input.services.get(index).map_or(0, Service::fire_trucks);
                if (self.returns[index].len() as u32) < trucks {
                    let drive = cost.div_ceil(ms_per_tick);
                    let arrives = Tick::new(tick + drive);
                    self.returns[index].push(Tick::new(tick + 2 * drive + EXTINGUISH_TICKS));
                    if let Some(b) = self.blazes.get_mut(&slot) {
                        b.truck = Some((index, arrives));
                    }
                    break;
                }
            }
        }

        // --- hélicoptères (règles 41) : un par feu, quand il y est avant le
        // camion ; la base libre la plus proche à vol d'oiseau.
        if input.air {
            self.dispatch_air(input, ms_per_tick, &mut report);
        }

        // --- dégâts, extinction, destruction.
        let burn = (1_000 * ROUND_TICKS / BURN_TICKS) as u32;
        let mut out = Vec::new();
        for (slot, blaze) in &mut self.blazes {
            match blaze.truck {
                Some((index, at)) if now >= at => {
                    // Un quart de la vitesse pendant l'extinction.
                    blaze.damage += burn / 4;
                    if tick >= at.raw() + EXTINGUISH_TICKS && blaze.damage < 1_000 {
                        out.push(*slot);
                        self.put_out[index].push_back(now);
                        continue;
                    }
                }
                _ => match blaze.air {
                    // Seul, le largage freine le feu de deux tiers et
                    // l'éteint en deux fois le temps d'un camion.
                    Some((index, at)) if now >= at => {
                        blaze.damage += burn / 3;
                        if tick >= at.raw() + AIR_EXTINGUISH_TICKS && blaze.damage < 1_000 {
                            out.push(*slot);
                            self.put_out[index].push_back(now);
                            continue;
                        }
                    }
                    _ => blaze.damage += burn,
                },
            }
            if blaze.damage >= 1_000 {
                out.push(*slot);
                report.destroyed.push(BuildingId::new(*slot));
                self.losses.push_back(now);
            }
        }
        for slot in out {
            self.blazes.remove(&slot);
        }
        self.starts.extend(report.ignited.iter().map(|_| now));

        // --- bilan.
        trim(&mut self.losses, now, per_day);
        trim(&mut self.starts, now, per_day);
        for q in &mut self.put_out {
            trim(q, now, per_day);
        }
        self.burning = self.blazes.len() as u32;
        self.fires_today = self.starts.len() as u32;
        self.destroyed_today = self.losses.len() as u32;
        self.trucks = input.services.iter().map(Service::fire_trucks).sum();
        self.trucks_out = self.returns.iter().map(|r| r.len() as u32).sum();
        self.helicopters =
            if input.air { input.services.iter().filter(|s| s.kind.air_mission() == Some(SortieKind::Fire)).map(Service::helicopters).sum() } else { 0 };
        self.helicopters_out = self.air_returns.iter().map(|r| r.len() as u32).sum();
        self.last_round = Some(now);
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stations_and_risks_are_sized() {
        assert!(ServiceKind::FireStation.fire_trucks() > ServiceKind::FireHouse.fire_trucks());
        assert_eq!(ServiceKind::FireHelicopterDepot.fire_trucks(), 0);
        let home = Building {
            kind: BuildingKind::Household,
            tile: TileId::new(0),
            level: 1,
            capacity: 4,
            occupants: 4,
            started_at: Tick::ZERO,
            ready_at: Tick::ZERO,
            complete: true,
            wealth: 1,
        };
        let tower = Building { capacity: 400, ..home };
        let factory = Building { kind: BuildingKind::Factory, ..home };
        assert!(ignition_bp(&home) < ignition_bp(&factory));
        assert_eq!(ignition_bp(&tower), 4 * ignition_bp(&home));
        // Plus vite brûlé qu'éteint loin : une caserne à 10 min arrive à temps.
        const { assert!(RESPONSE_RANGE_MS / (DAY_MS / 7_200) + EXTINGUISH_TICKS < BURN_TICKS) };
    }
}

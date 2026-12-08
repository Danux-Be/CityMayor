//! Écoles et niveau d'études (étape 8, lot 10 ; étude :
//! `docs/CS2_SERVICES.md`).
//!
//! - **Élèves** : chaque logement compte des enfants d'âge primaire
//!   ([`PUPIL_PERMILLE`] : 8 % des habitants), secondaire (5 %) et
//!   supérieur (5 %). Le reste de la division est arrondi une fois pour toutes
//!   par logement (hachage de sa case) : un petit logement a ses enfants, en
//!   moyenne.
//! - **Inscriptions** : école primaire, lycée, haute école et université
//!   accueillent les élèves de leur niveau, les plus proches par la route
//!   d'abord (toutes écoles confondues), jusqu'à [`SCHOOL_RANGE_MS`] de
//!   route et dans la limite de leurs places. Une école sans courant ne fait
//!   pas classe.
//! - **Sans école** : un logement dont un enfant de primaire ou de secondaire
//!   n'est pas inscrit est signalé ; ses habitants sont moins heureux.
//! - **Niveau d'études** : par niveau, la part des élèves inscrits, lissée
//!   sur une dizaine de jours (les élèves d'aujourd'hui sont les actifs de
//!   demain). Il donne des emplois qualifiés, donc plus d'impôts.
//!
//! Comptes entiers, ordre fixe : même état, mêmes inscriptions.

use crate::building::Buildings;
use crate::coverage::{Reach, mix};
use crate::fixed::Fixed;
use crate::lots::LotLayer;
use crate::road::RoadNetwork;
use crate::service::{Service, ServiceKind};
use crate::time::Tick;

/// Intervalle entre deux tournées (ticks).
pub const ROUND_TICKS: u64 = 300;
/// Temps de route maximal entre un logement et son école (ms : 15 min).
pub const SCHOOL_RANGE_MS: u64 = 900_000;
/// Niveaux : primaire, secondaire, supérieur.
pub const LEVELS: usize = 3;
/// Élèves de chaque niveau, en millièmes des habitants.
pub const PUPIL_PERMILLE: [u64; LEVELS] = [80, 50, 50];
/// Poids des niveaux dans le niveau d'études de la ville (‰).
const LEVEL_WEIGHT: [i64; LEVELS] = [400, 350, 250];
/// Lissage du niveau d'études : un millième de l'écart par jour et par
/// point de ce nombre (ici 10 % par jour).
const LEARN_PERMILLE_PER_DAY: i64 = 100;
/// Recettes en plus (emplois qualifiés), en millièmes des impôts, pour une
/// ville entièrement instruite.
pub const SKILLED_BONUS_PERMILLE: i64 = 250;

impl ServiceKind {
    /// Niveau enseigné (0 primaire, 1 secondaire, 2 supérieur).
    #[must_use]
    pub const fn school_level(self) -> Option<usize> {
        match self {
            Self::ElementarySchool => Some(0),
            Self::HighSchool => Some(1),
            Self::College | Self::University => Some(2),
            _ => None,
        }
    }

    /// Places d'élèves.
    #[must_use]
    pub const fn school_places(self) -> u32 {
        match self {
            Self::ElementarySchool => 1_200,
            Self::HighSchool => 1_800,
            Self::College => 2_500,
            Self::University => 6_000,
            _ => 0,
        }
    }

    /// Bus scolaires (primaire et secondaire).
    #[must_use]
    pub const fn school_buses(self) -> u32 {
        match self {
            Self::ElementarySchool => 4,
            Self::HighSchool => 6,
            _ => 0,
        }
    }

    /// Entretien mensuel des écoles (centimes).
    #[must_use]
    pub const fn education_upkeep_cents(self) -> i64 {
        match self {
            Self::ElementarySchool => 150_000,
            Self::HighSchool => 300_000,
            Self::College => 500_000,
            Self::University => 1_200_000,
            _ => 0,
        }
    }
}

/// Élèves d'un niveau dans un logement de `occupants` habitants, case `slot`.
#[must_use]
pub const fn pupils(occupants: u32, level: usize, slot: usize) -> u32 {
    let salt = mix(((slot as u64) << 2) ^ level as u64 ^ 0xED) % 1_000;
    ((occupants as u64 * PUPIL_PERMILLE[level] + salt) / 1_000) as u32
}

/// Ce que les écoles ont besoin de savoir de la ville.
#[derive(Debug)]
pub struct EducationInputs<'a> {
    pub roads: &'a RoadNetwork,
    pub lots: &'a LotLayer,
    pub buildings: &'a Buildings,
    pub services: &'a [Service],
    /// Alimenté en courant, par service (toujours vrai sans électricité).
    pub powered: &'a [bool],
    pub ticks_per_day: u64,
    pub now: Tick,
}

/// Écoles, élèves et niveau d'études.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Education {
    reach: Reach,
    /// Par case : élèves et inscrits, par niveau.
    pupils: Vec<[u32; LEVELS]>,
    enrolled: Vec<[u32; LEVELS]>,
    /// Par case : école de chaque niveau (indice de service + 1, 0 : aucune).
    school_of: Vec<[u32; LEVELS]>,
    /// Élèves inscrits, par service.
    students: Vec<u32>,
    /// Niveau d'études lissé, par niveau (`[0, 1]`).
    learned: [Fixed; LEVELS],
    /// Élèves et inscrits de la ville, par niveau.
    pub eligible: [u32; LEVELS],
    pub enrolled_total: [u32; LEVELS],
    /// Places des écoles en marche, par niveau.
    pub places: [u32; LEVELS],
    /// Habitants des logements dont un enfant (primaire ou secondaire) n'a
    /// pas d'école.
    pub unschooled_residents: u32,
    last_round: Option<Tick>,
    dirty: bool,
    complete_seen: usize,
    /// Places au plus par école (tests).
    #[cfg(test)]
    pub(crate) cap: Option<u32>,
}

impl Education {
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    #[must_use]
    pub fn due(&self, now: Tick) -> bool {
        self.last_round.is_none_or(|last| now.raw().saturating_sub(last.raw()) >= ROUND_TICKS)
    }

    /// Élèves du logement `slot`, par niveau.
    #[must_use]
    pub fn pupils_at(&self, slot: usize) -> [u32; LEVELS] {
        self.pupils.get(slot).copied().unwrap_or_default()
    }

    /// Inscrits du logement `slot`, par niveau.
    #[must_use]
    pub fn enrolled_at(&self, slot: usize) -> [u32; LEVELS] {
        self.enrolled.get(slot).copied().unwrap_or_default()
    }

    /// École de niveau `level` du logement `slot` (indice de service).
    #[must_use]
    pub fn school_of(&self, slot: usize, level: usize) -> Option<usize> {
        self.school_of.get(slot).and_then(|s| s[level].checked_sub(1)).map(|i| i as usize)
    }

    /// Un enfant de primaire ou de secondaire du logement `slot` n'a pas
    /// d'école.
    #[must_use]
    pub fn is_unschooled(&self, slot: usize) -> bool {
        let (p, e) = (self.pupils_at(slot), self.enrolled_at(slot));
        p[0] > e[0] || p[1] > e[1]
    }

    /// Élèves inscrits à l'école d'indice `index`.
    #[must_use]
    pub fn students(&self, index: usize) -> u32 {
        self.students.get(index).copied().unwrap_or(0)
    }

    /// Logements à portée de l'école d'indice `index`, du plus proche au
    /// plus loin.
    #[must_use]
    pub fn round_of(&self, index: usize) -> &[u32] {
        self.reach.round(index)
    }

    /// Niveau d'études lissé, par niveau.
    #[must_use]
    pub const fn learned(&self) -> [Fixed; LEVELS] {
        self.learned
    }

    /// Niveau d'études de la ville, `[0, 1]` (niveaux pondérés).
    #[must_use]
    pub fn level(&self) -> Fixed {
        let raw: i64 = self.learned.iter().zip(LEVEL_WEIGHT).map(|(l, w)| l.raw() * w).sum::<i64>() / 1_000;
        Fixed::from_raw(raw).clamp01()
    }

    /// Recettes en plus, en millièmes des impôts (emplois qualifiés).
    #[must_use]
    pub fn skilled_bonus_permille(&self) -> i64 {
        self.level().raw() * SKILLED_BONUS_PERMILLE / Fixed::ONE.raw()
    }

    /// Part des habitants sans école pour un enfant, `[0, 1]`.
    #[must_use]
    pub fn unschooled_share(&self, population: u32) -> Fixed {
        if population == 0 {
            return Fixed::ZERO;
        }
        Fixed::from_ratio(self.unschooled_residents.min(population) as i32, population as i32).clamp01()
    }

    /// Une tournée : élèves, inscriptions, niveau d'études.
    pub fn update(&mut self, input: &EducationInputs<'_>) {
        let slots = input.buildings.slot_len();
        let complete = input.buildings.iter().filter(|(_, b)| b.complete).count();
        if self.dirty || complete != self.complete_seen || self.reach.rounds.len() != input.services.len() || self.reach.served_by.len() != slots {
            self.reach =
                Reach::compute_along(input.roads, input.lots, input.buildings, input.services, input.now, SCHOOL_RANGE_MS, |k| k.school_level().is_some());
            self.dirty = false;
            self.complete_seen = complete;
        }

        // --- élèves, logement par logement.
        self.pupils = vec![[0; LEVELS]; slots];
        self.enrolled = vec![[0; LEVELS]; slots];
        self.school_of = vec![[0; LEVELS]; slots];
        self.eligible = [0; LEVELS];
        for (id, b) in input.buildings.iter().filter(|(_, b)| b.is_household() && b.complete) {
            for level in 0..LEVELS {
                let n = pupils(b.occupants, level, id.index());
                self.pupils[id.index()][level] = n;
                self.eligible[level] += n;
            }
        }

        // --- inscriptions : les plus proches d'abord, toutes écoles
        // confondues, dans la limite des places.
        self.students = vec![0; input.services.len()];
        self.places = [0; LEVELS];
        let mut room = vec![0u32; input.services.len()];
        let mut offers: [Vec<(u64, u32, u32)>; LEVELS] = Default::default();
        for (index, service) in input.services.iter().enumerate() {
            let Some(level) = service.kind.school_level() else { continue };
            if !input.powered.get(index).copied().unwrap_or(false) {
                continue;
            }
            room[index] = service.kind.school_places();
            #[cfg(test)]
            if let Some(cap) = self.cap {
                room[index] = room[index].min(cap);
            }
            self.places[level] += room[index];
            for (slot, cost) in self.reach.round(index).iter().zip(self.reach.costs.get(index).map_or(&[][..], Vec::as_slice)) {
                offers[level].push((*cost, *slot, index as u32));
            }
        }
        for (level, offers) in offers.iter_mut().enumerate() {
            offers.sort_unstable();
            for (_, slot, index) in offers.iter() {
                let (slot, index) = (*slot as usize, *index as usize);
                let waiting = self.pupils[slot][level] - self.enrolled[slot][level];
                let taken = waiting.min(room[index]);
                if taken == 0 {
                    continue;
                }
                room[index] -= taken;
                self.enrolled[slot][level] += taken;
                self.students[index] += taken;
                if self.school_of[slot][level] == 0 {
                    self.school_of[slot][level] = index as u32 + 1;
                }
            }
        }
        self.enrolled_total = [0; LEVELS];
        for e in &self.enrolled {
            for level in 0..LEVELS {
                self.enrolled_total[level] += e[level];
            }
        }

        // --- niveau d'études : vers la part des inscrits, lentement.
        let per_day = input.ticks_per_day.max(1) as i64;
        for level in 0..LEVELS {
            let target =
                if self.eligible[level] == 0 { self.learned[level] } else { Fixed::from_ratio(self.enrolled_total[level] as i32, self.eligible[level] as i32) };
            let gap = target.raw() - self.learned[level].raw();
            let step = gap * LEARN_PERMILLE_PER_DAY * ROUND_TICKS as i64 / (1_000 * per_day);
            // Au moins un cran vers la cible, pour l'atteindre un jour.
            let step = if step == 0 { gap.signum() } else { step };
            self.learned[level] = Fixed::from_raw(self.learned[level].raw() + step).clamp01();
        }

        self.unschooled_residents =
            input.buildings.iter().filter(|(id, b)| b.is_household() && b.complete && self.is_unschooled(id.index())).map(|(_, b)| b.occupants).sum();
        self.last_round = Some(input.now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_homes_have_children_on_average() {
        let total: u32 = (0..10_000).map(|slot| pupils(4, 0, slot)).sum();
        // 4 habitants × 8 % × 10 000 logements = 3 200, à 5 % près.
        assert!((3_040..=3_360).contains(&total), "{total} élèves");
        assert_eq!(pupils(4, 0, 7), pupils(4, 0, 7), "toujours le même arrondi");
        assert_eq!(pupils(0, 1, 3), 0);
    }

    #[test]
    fn schools_are_sized() {
        assert_eq!(ServiceKind::University.school_level(), Some(2));
        assert!(ServiceKind::University.school_places() > ServiceKind::College.school_places());
        assert_eq!(ServiceKind::College.school_buses(), 0);
        assert_eq!(ServiceKind::FireStation.school_level(), None);
    }
}

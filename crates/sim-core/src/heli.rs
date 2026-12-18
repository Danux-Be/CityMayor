//! Hélicoptères des services (lot A6b, règles 41 ; étude :
//! `docs/SERVICES_AGRANDISSEMENTS.md`).
//!
//! - **Appareils** : l'hôpital en a un (hélistation sur le toit), la base
//!   d'hélicoptères des pompiers deux ; le module Hélistation en donne un au
//!   commissariat, à l'hôtel de police et à la caserne.
//! - **Portée** : à vol d'oiseau, jusqu'à [`AIR_RANGE_M`] de l'hélistation.
//!   Le temps de vol compte une mise en route ([`AIR_START_MS`]) puis la
//!   distance à [`AIR_SPEED_MPS`].
//! - **Missions** : les pompiers larguent de l'eau sur un feu quand ils y
//!   sont avant les camions ; l'hôpital évacue les malades que ses
//!   ambulances n'atteignent pas par la route ; la police traite les
//!   affaires hors de portée des patrouilles. Chaque mission est notée
//!   ([`Sortie`]) : le rendu y envoie l'appareil.
//!
//! Distances et temps entiers, ordre fixe.

use std::collections::VecDeque;

use crate::building::Buildings;
use crate::coverage::Reach;
use crate::lots::LotLayer;
use crate::road::Point;
use crate::service::{Service, ServiceKind};
use crate::time::Tick;

/// Portée d'un hélicoptère (m, à vol d'oiseau).
pub const AIR_RANGE_M: i64 = 4_000;
/// Vitesse de croisière (m/s).
pub const AIR_SPEED_MPS: u64 = 42;
/// Mise en route, montée et posé (ms).
pub const AIR_START_MS: u64 = 60_000;
/// Patients évacués par jour et par appareil.
pub const AIR_PATIENTS_PER_DAY: u64 = 6;
/// Affaires traitées par jour et par appareil de police.
pub const AIR_CASES_PER_DAY: u64 = 12;
/// Sorties gardées pour le rendu.
const KEPT_SORTIES: usize = 64;
/// Sorties notées par service et par tournée, au plus.
pub const SORTIES_PER_ROUND: usize = 2;

impl ServiceKind {
    /// Hélicoptères du genre, sans module.
    #[must_use]
    pub const fn helicopters(self) -> u32 {
        match self {
            Self::Hospital => 1,
            Self::FireHelicopterDepot => 2,
            _ => 0,
        }
    }

    /// Ce que font ses hélicoptères (avec le module Hélistation pour la
    /// police et la caserne).
    #[must_use]
    pub const fn air_mission(self) -> Option<SortieKind> {
        match self {
            Self::Hospital => Some(SortieKind::Medical),
            Self::FireHelicopterDepot | Self::FireStation => Some(SortieKind::Fire),
            Self::PoliceStation | Self::PoliceHeadquarters => Some(SortieKind::Police),
            _ => None,
        }
    }
}

/// Ce qu'une sortie va faire.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SortieKind {
    Medical,
    Fire,
    Police,
}

/// Une sortie d'hélicoptère : service, but, départ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sortie {
    /// Numéro croissant (le rendu reprend après le dernier vu).
    pub seq: u64,
    pub service: u32,
    pub kind: SortieKind,
    pub target: Point,
    pub start: Tick,
    /// Arrivée sur place.
    pub arrive: Tick,
}

/// Journal des sorties récentes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sorties {
    next: u64,
    recent: VecDeque<Sortie>,
}

impl Sorties {
    pub fn push(&mut self, service: u32, kind: SortieKind, target: Point, start: Tick, arrive: Tick) {
        self.recent.push_back(Sortie { seq: self.next, service, kind, target, start, arrive });
        self.next += 1;
        while self.recent.len() > KEPT_SORTIES {
            self.recent.pop_front();
        }
    }

    /// Sorties récentes, de la plus ancienne à la plus récente.
    pub fn iter(&self) -> impl Iterator<Item = &Sortie> {
        self.recent.iter()
    }

    /// Sorties depuis le début de la partie.
    #[must_use]
    pub const fn total(&self) -> u64 {
        self.next
    }
}

/// Façade du service : là où ses appareils se posent (assez près pour la
/// portée).
#[must_use]
pub fn base_point(service: &Service) -> Point {
    service.plot.center
}

/// Distance à vol d'oiseau (m, arrondie vers le bas).
#[must_use]
pub fn distance_m(a: Point, b: Point) -> i64 {
    let dx = i128::from(a.x.raw() - b.x.raw());
    let dy = i128::from(a.y.raw() - b.y.raw());
    let d = isqrt((dx * dx + dy * dy) as u128) as i64;
    d >> crate::fixed::FRAC_BITS
}

fn isqrt(n: u128) -> u128 {
    if n < 2 {
        return n;
    }
    let mut x = (n as f64).sqrt() as u128;
    while x * x > n {
        x -= 1;
    }
    while (x + 1) * (x + 1) <= n {
        x += 1;
    }
    x
}

/// Temps de vol d'un hélicoptère (ms), mise en route comprise.
#[must_use]
pub fn flight_ms(a: Point, b: Point) -> u64 {
    AIR_START_MS + distance_m(a, b).max(0) as u64 * 1_000 / AIR_SPEED_MPS
}

/// Bâtiments à portée des hélicoptères de chaque service retenu, hors de
/// portée de route (`road` : aucun service ne les sert), du plus proche au
/// plus loin. Vide pour les autres services.
pub fn air_rounds(
    lots: &LotLayer,
    buildings: &Buildings,
    services: &[Service],
    road: &Reach,
    wants: impl Fn(&Service) -> bool,
    keep: impl Fn(&crate::building::Building) -> bool,
) -> Vec<Vec<u32>> {
    services
        .iter()
        .map(|s| {
            if !wants(s) || s.helicopters() == 0 {
                return Vec::new();
            }
            let base = base_point(s);
            let mut near: Vec<(i64, u32)> = buildings
                .iter()
                .filter(|(id, b)| b.complete && keep(b) && road.nearest(id.index()).is_none())
                .filter_map(|(id, b)| {
                    let lot = lots.at(b.tile)?;
                    let d = distance_m(base, lot.center);
                    (d <= AIR_RANGE_M).then_some((d, id.index() as u32))
                })
                .collect();
            near.sort_unstable();
            near.into_iter().map(|(_, slot)| slot).collect()
        })
        .collect()
}

/// Comme [`crate::coverage::sweep`], mais rend aussi les cases servies (au
/// plus `kept`), dans l'ordre.
pub fn sweep_slots(stock: &mut [u64], round: &[u32], budget: u64, kept: usize) -> (u64, Vec<u32>) {
    let mut left = budget;
    let mut served = Vec::new();
    for slot in round {
        if left == 0 {
            break;
        }
        if let Some(s) = stock.get_mut(*slot as usize) {
            let take = (*s).min(left);
            if take > 0 {
                *s -= take;
                left -= take;
                if served.len() < kept {
                    served.push(*slot);
                }
            }
        }
    }
    (budget - left, served)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixed::Fixed;

    #[test]
    fn flights_are_straight_and_quick() {
        let a = Point::new(Fixed::from_int(0), Fixed::from_int(0));
        let b = Point::new(Fixed::from_int(3_000), Fixed::from_int(4_000));
        assert_eq!(distance_m(a, b), 5_000);
        assert_eq!(flight_ms(a, b), AIR_START_MS + 5_000 * 1_000 / AIR_SPEED_MPS);
        assert_eq!(flight_ms(a, a), AIR_START_MS);
    }

    #[test]
    fn the_log_keeps_the_latest_sorties() {
        let mut log = Sorties::default();
        let p = Point::new(Fixed::ZERO, Fixed::ZERO);
        for k in 0..100 {
            log.push(k, SortieKind::Fire, p, Tick::new(u64::from(k)), Tick::new(u64::from(k) + 5));
        }
        assert_eq!(log.total(), 100);
        assert_eq!(log.iter().count(), KEPT_SORTIES);
        assert_eq!(log.iter().next().map(|s| s.seq), Some(100 - KEPT_SORTIES as u64));
    }

    #[test]
    fn only_rescue_services_fly() {
        assert_eq!(ServiceKind::Hospital.helicopters(), 1);
        assert_eq!(ServiceKind::FireHelicopterDepot.helicopters(), 2);
        assert_eq!(ServiceKind::MedicalClinic.air_mission(), None);
        assert_eq!(ServiceKind::FireStation.air_mission(), Some(SortieKind::Fire));
    }
}

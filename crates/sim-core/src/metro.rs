//! Métro, lot T5 (règles 19 et plus ; étude : `docs/CS2_TRANSPORTS.md`).
//!
//! Le métro roule sur un second réseau de voies ([`crate::rail::RailNetwork`],
//! `World::metro`), à part du train : en **tunnel** (il n'occupe rien en
//! surface, ni bâtiment ni zonage), au sol (sans croiser de route) ou en
//! **viaduc**. Un bout de voie posé sur une voie d'un autre niveau la
//! rejoint par une **rampe**.
//!
//! - **Stations** : une station de métro pose son quai sous elle, en
//!   tunnel, dans l'axe de sa rue ([`PLATFORM_HALF_M`] de chaque côté du
//!   centre) ; on s'y raccorde par les bouts. Chaque station apporte
//!   [`TRAINS_PER_STATION`] rames.
//! - **Lignes** : comme les lignes de train (demi-tour aux terminus), avec
//!   des rames plus courtes, plus fréquentes, au prix d'un billet de bus.

/// Coût de pose par mètre de double voie (centimes) : tunnel, sol, viaduc.
pub const TUNNEL_CENTS_PER_M: i64 = 25_000;
pub const GROUND_CENTS_PER_M: i64 = 5_000;
pub const VIADUCT_CENTS_PER_M: i64 = 15_000;
/// Entretien mensuel par km (centimes) : tunnel, sol, viaduc.
pub const TUNNEL_UPKEEP_CENTS_PER_KM: i64 = 200_000;
pub const GROUND_UPKEEP_CENTS_PER_KM: i64 = 40_000;
pub const VIADUCT_UPKEEP_CENTS_PER_KM: i64 = 120_000;
/// Demi-longueur du quai d'une station (m), depuis son centre.
pub const PLATFORM_HALF_M: i32 = 50;
/// Profondeur des tunnels sous le sol (m, rendu).
pub const TUNNEL_DEPTH_M: f32 = 14.0;
/// Rames apportées par une station.
pub const TRAINS_PER_STATION: u32 = 3;
/// Places d'une rame (quatre voitures).
pub const SEATS: u32 = 480;
/// Vitesse en ligne (km/h) et arrêt en station (ms).
pub const KPH: u64 = 70;
pub const DWELL_MS: u64 = 30_000;
/// Entretien mensuel d'une rame en service (centimes : 1 500 $).
pub const UPKEEP_CENTS: i64 = 150_000;

use crate::fixed::Fixed;
use crate::rail::RailNetwork;

/// Entretien mensuel des voies de métro (centimes).
#[must_use]
pub fn track_upkeep_cents(metro: &RailNetwork) -> i64 {
    let (ground, viaduct) = metro.track_m();
    let km = |m: Fixed, cents: i64| i64::from(m.floor_to_int().max(0)) * cents / 1_000;
    km(ground, GROUND_UPKEEP_CENTS_PER_KM) + km(viaduct, VIADUCT_UPKEEP_CENTS_PER_KM) + km(metro.tunnel_m(), TUNNEL_UPKEEP_CENTS_PER_KM)
}

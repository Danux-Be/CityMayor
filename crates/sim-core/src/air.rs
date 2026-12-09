//! Avions, lot T7 (règles 21 et plus ; étude : `docs/CS2_TRANSPORTS.md`).
//!
//! - **Aéroports** : trois tailles ([`AirportClass`]), posées comme les
//!   autres services le long d'une rue. La piste suit la rue (elle est
//!   orientée par la rue choisie) et occupe l'arrière de la parcelle ;
//!   l'aérogare donne sur la rue. L'aéroport international a deux pistes
//!   parallèles.
//! - **Zones d'approche** ([`ApproachZone`]) : dans l'axe de chaque bout de
//!   piste, un couloir qui s'évase ; les bâtiments qui y poussent restent
//!   bas près de la piste ([`HeightCap::Low`]), moyens plus loin
//!   ([`HeightCap::Mid`]). Les bâtiments déjà là restent.
//! - **Bruit** ([`noise_permille`]) : une ellipse autour des pistes, qui
//!   s'ajoute au bruit des routes et des usines.
//! - **Vols vers l'extérieur** ([`Airways`]) : comme les navires, des
//!   départs par heure et un billet réglables ; des habitants partent, des
//!   visiteurs arrivent et soutiennent le commerce.
//!
//! En entiers, dans l'ordre des services ; recalculé quand les aéroports ou
//! leurs réglages changent.

use crate::building::BuildingKind;
use crate::fixed::Fixed;
use crate::road::Point;
use crate::service::{Plot, ServiceKind};

/// Taille d'aéroport.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AirportClass {
    /// Aérodrome : piste en herbe, petits avions à hélice.
    Airfield,
    /// Aéroport régional : piste goudronnée, avions régionaux.
    Regional,
    /// Aéroport international : deux pistes, long-courriers.
    International,
}

/// Ce qui distingue les tailles d'aéroport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spec {
    /// Pistes : distance (m) de leur axe au milieu de la parcelle, vers
    /// l'avant (négatif : vers l'arrière).
    pub runways: &'static [i32],
    /// Demi-longueur, demi-largeur d'une piste (m).
    pub half_length_m: i32,
    pub half_width_m: i32,
    /// Longueur des zones d'approche (m), dont la partie basse.
    pub approach_m: i32,
    pub low_m: i32,
    /// Bruit au milieu des pistes (‰) ; portée au-delà des bouts de piste
    /// et de part et d'autre (m).
    pub noise_peak: u32,
    pub noise_along_m: i32,
    pub noise_across_m: i32,
    /// Places d'un avion, avions de l'aéroport, rotation d'un avion (ms :
    /// vol, escale dehors, retour, escale ici).
    pub seats: u32,
    pub fleet: u32,
    pub rotation_ms: u64,
    /// Départs par heure d'un aéroport neuf.
    pub default_departures: u8,
    /// Billet (centimes) : par défaut, au plus, pas de réglage.
    pub default_fare_cents: u16,
    pub max_fare_cents: u16,
    pub fare_step_cents: u16,
    /// Entretien mensuel (centimes) : l'aéroport, un avion en service.
    pub upkeep_cents: i64,
    pub plane_upkeep_cents: i64,
    /// Attrait (‰) : la demande de voyages qu'il fait naître.
    pub pull_permille: u64,
}

impl AirportClass {
    pub const ALL: [Self; 3] = [Self::Airfield, Self::Regional, Self::International];

    /// Taille d'un service, si c'est un aéroport.
    #[must_use]
    pub const fn of(kind: ServiceKind) -> Option<Self> {
        match kind {
            ServiceKind::Airfield => Some(Self::Airfield),
            ServiceKind::RegionalAirport => Some(Self::Regional),
            ServiceKind::InternationalAirport => Some(Self::International),
            _ => None,
        }
    }

    #[must_use]
    pub const fn kind(self) -> ServiceKind {
        match self {
            Self::Airfield => ServiceKind::Airfield,
            Self::Regional => ServiceKind::RegionalAirport,
            Self::International => ServiceKind::InternationalAirport,
        }
    }

    #[must_use]
    pub const fn spec(self) -> Spec {
        match self {
            Self::Airfield => Spec {
                runways: &[-22],
                half_length_m: 130,
                half_width_m: 9,
                approach_m: 500,
                low_m: 200,
                noise_peak: 350,
                noise_along_m: 150,
                noise_across_m: 90,
                seats: 6,
                fleet: 3,
                rotation_ms: 5_400_000,
                default_departures: 1,
                default_fare_cents: 4_000,
                max_fare_cents: 12_000,
                fare_step_cents: 500,
                upkeep_cents: 150_000,
                plane_upkeep_cents: 30_000,
                pull_permille: 250,
            },
            Self::Regional => Spec {
                runways: &[-40],
                half_length_m: 250,
                half_width_m: 15,
                approach_m: 1_200,
                low_m: 450,
                noise_peak: 700,
                noise_along_m: 400,
                noise_across_m: 180,
                seats: 70,
                fleet: 6,
                rotation_ms: 7_200_000,
                default_departures: 2,
                default_fare_cents: 9_000,
                max_fare_cents: 25_000,
                fare_step_cents: 1_000,
                upkeep_cents: 600_000,
                plane_upkeep_cents: 300_000,
                pull_permille: 1_000,
            },
            Self::International => Spec {
                runways: &[-130, -55],
                half_length_m: 400,
                half_width_m: 22,
                approach_m: 2_000,
                low_m: 700,
                noise_peak: 1_000,
                noise_along_m: 700,
                noise_across_m: 300,
                seats: 300,
                fleet: 12,
                rotation_ms: 10_800_000,
                default_departures: 2,
                default_fare_cents: 15_000,
                max_fare_cents: 40_000,
                fare_step_cents: 1_000,
                upkeep_cents: 1_500_000,
                plane_upkeep_cents: 900_000,
                pull_permille: 2_000,
            },
        }
    }

    /// Départs par heure au plus : ce que la flotte peut assurer.
    #[must_use]
    pub const fn max_departures(self) -> u8 {
        let s = self.spec();
        let most = s.fleet as u64 * 3_600_000 / s.rotation_ms;
        if most < 1 { 1 } else { most as u8 }
    }
}

/// Une piste : ses deux bouts, sa demi-largeur.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Runway {
    pub a: Point,
    pub b: Point,
    pub half_width: Fixed,
}

impl Runway {
    /// Unitaire de `a` vers `b`.
    #[must_use]
    pub fn axis(&self) -> Point {
        let len = self.a.distance(self.b);
        if len.is_zero() {
            return Point::new(Fixed::ONE, Fixed::ZERO);
        }
        Point::new((self.b.x - self.a.x).div(len), (self.b.y - self.a.y).div(len))
    }

    #[must_use]
    pub fn center(&self) -> Point {
        Point::new((self.a.x + self.b.x).mul(Fixed::HALF), (self.a.y + self.b.y).mul(Fixed::HALF))
    }
}

/// Pistes d'un aéroport posé sur `plot` : le long de la rue (à droite de la
/// façade), à l'arrière de la parcelle.
#[must_use]
pub fn runways(class: AirportClass, plot: &Plot) -> Vec<Runway> {
    let s = class.spec();
    let half = Fixed::from_int(s.half_length_m);
    s.runways
        .iter()
        .map(|&f| {
            let f = Fixed::from_int(f);
            Runway { a: plot.at(-half, f), b: plot.at(half, f), half_width: Fixed::from_int(s.half_width_m) }
        })
        .collect()
}

/// Hauteur permise sous une zone d'approche.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HeightCap {
    /// Plus loin de la piste : immeubles moyens.
    Mid,
    /// Près de la piste : maisons et petits commerces.
    Low,
}

impl HeightCap {
    /// Capacité au plus d'un bâtiment neuf sous cette limite (la capacité
    /// choisit le modèle, donc la hauteur).
    #[must_use]
    pub const fn max_capacity(self, kind: BuildingKind) -> u32 {
        match (self, kind) {
            (Self::Low, BuildingKind::Household) => 20,
            (Self::Low, BuildingKind::Shop) => 9,
            (Self::Low, BuildingKind::Factory) => 16,
            (Self::Mid, BuildingKind::Household) => 36,
            (Self::Mid, BuildingKind::Shop) => 23,
            (Self::Mid, BuildingKind::Factory) => u32::MAX,
        }
    }

    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::Low => "approach-cap-low",
            Self::Mid => "approach-cap-mid",
        }
    }
}

/// Évasement d'une zone d'approche : 15 cm de chaque côté par mètre.
const SPREAD_PERMILLE: i64 = 150;
/// Marge de chaque côté de la piste au bout de piste (m).
const APPROACH_MARGIN_M: i32 = 30;

/// Couloir d'approche au bout d'une piste.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ApproachZone {
    /// Bout de piste, et direction vers l'extérieur (unitaire).
    pub end: Point,
    pub dir: Point,
    /// Demi-largeur au bout de piste (m).
    pub half_width: Fixed,
    /// Longueur, et fin de la partie basse (m).
    pub length: Fixed,
    pub low_until: Fixed,
}

impl ApproachZone {
    fn half_width_at(&self, s: Fixed) -> Fixed {
        self.half_width + Fixed::from_raw(s.raw() * SPREAD_PERMILLE / 1000)
    }

    /// Limite de hauteur en `p`, s'il est dans la zone.
    #[must_use]
    pub fn cap_at(&self, p: Point) -> Option<HeightCap> {
        let (dx, dy) = (p.x - self.end.x, p.y - self.end.y);
        // Hors de portée : inutile de projeter.
        let reach = self.length + self.half_width_at(self.length);
        if dx.abs() > reach || dy.abs() > reach {
            return None;
        }
        let s = dx.mul(self.dir.x) + dy.mul(self.dir.y);
        if s <= Fixed::ZERO || s > self.length {
            return None;
        }
        let t = (dy.mul(self.dir.x) - dx.mul(self.dir.y)).abs();
        if t > self.half_width_at(s) {
            return None;
        }
        Some(if s <= self.low_until { HeightCap::Low } else { HeightCap::Mid })
    }

    /// Coins : au bout de piste (gauche, droite), au loin (droite, gauche) ;
    /// `until` borne la longueur (la partie basse, par exemple).
    #[must_use]
    pub fn corners(&self, until: Fixed) -> [Point; 4] {
        let side = Point::new(-self.dir.y, self.dir.x);
        let at = |s: Fixed, t: Fixed| Point::new(self.end.x + self.dir.x.mul(s) + side.x.mul(t), self.end.y + self.dir.y.mul(s) + side.y.mul(t));
        let (near, far) = (self.half_width, self.half_width_at(until));
        [at(Fixed::ZERO, near), at(Fixed::ZERO, -near), at(until, -far), at(until, far)]
    }
}

/// Zones d'approche d'un aéroport : deux par piste.
#[must_use]
pub fn approach_zones(class: AirportClass, plot: &Plot) -> Vec<ApproachZone> {
    let s = class.spec();
    runways(class, plot)
        .iter()
        .flat_map(|r| {
            let axis = r.axis();
            let half_width = r.half_width + Fixed::from_int(APPROACH_MARGIN_M);
            let zone =
                |end: Point, dir: Point| ApproachZone { end, dir, half_width, length: Fixed::from_int(s.approach_m), low_until: Fixed::from_int(s.low_m) };
            [zone(r.b, axis), zone(r.a, Point::new(-axis.x, -axis.y))]
        })
        .collect()
}

/// Limite la plus stricte en `p` parmi des zones.
#[must_use]
pub fn height_cap(zones: &[ApproachZone], p: Point) -> Option<HeightCap> {
    zones.iter().filter_map(|z| z.cap_at(p)).max()
}

/// Bruit d'un aéroport en `p` (‰) : nul hors d'une ellipse qui entoure les
/// pistes, plein au milieu.
#[must_use]
pub fn noise_permille(class: AirportClass, plot: &Plot, p: Point) -> u32 {
    let s = class.spec();
    let ways = runways(class, plot);
    let Some(first) = ways.first() else { return 0 };
    // Milieu des pistes, dans le repère de la parcelle.
    let mid_f = s.runways.iter().sum::<i32>() / s.runways.len() as i32;
    let spread = s.runways.iter().map(|f| (f - mid_f).abs()).max().unwrap_or(0);
    let axis = first.axis();
    let center = plot.at(Fixed::ZERO, Fixed::from_int(mid_f));
    let (dx, dy) = (p.x - center.x, p.y - center.y);
    let along = i64::from((dx.mul(axis.x) + dy.mul(axis.y)).floor_to_int());
    let across = i64::from((dy.mul(axis.x) - dx.mul(axis.y)).floor_to_int());
    let a = i64::from(s.half_length_m + s.noise_along_m);
    let b = i64::from(spread + s.noise_across_m);
    if along.abs() >= a || across.abs() >= b {
        return 0;
    }
    let d2 = along * along * 1000 / (a * a) + across * across * 1000 / (b * b);
    if d2 >= 1000 {
        return 0;
    }
    (u64::from(s.noise_peak) * (1000 - d2) as u64 / 1000) as u32
}

/// Réglages des vols d'un aéroport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlightSettings {
    /// Identifiant du service (aéroport).
    pub airport: u32,
    /// Départs par heure (0 : aucun).
    pub departures: u8,
    pub fare_cents: u16,
}

impl FlightSettings {
    /// Réglages d'un aéroport jamais réglé.
    #[must_use]
    pub const fn default_for(airport: u32, class: AirportClass) -> Self {
        let s = class.spec();
        Self { airport, departures: s.default_departures, fare_cents: s.default_fare_cents }
    }
}

/// Pourquoi les avions d'un aéroport ne partent pas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AirwayState {
    Running,
    /// Zéro départ demandé.
    Off,
}

impl AirwayState {
    pub const ALL: [Self; 2] = [Self::Running, Self::Off];

    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::Running => "airway-state-running",
            Self::Off => "airway-state-off",
        }
    }
}

/// Ce que font les avions d'un aéroport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AirwayStatus {
    pub airport: u32,
    pub class: AirportClass,
    pub state: AirwayState,
    /// Départs par heure assurés, avions en service, places par jour.
    pub departures: u32,
    pub planes: u32,
    pub seats_per_day: u32,
}

/// Voyageurs d'un aéroport par jour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FlightFlow {
    pub airport: u32,
    pub outbound: u32,
    pub visitors: u32,
}

/// Habitants qui partent en avion chaque jour (‰), visiteurs (‰ des
/// habitants, ‰ des emplois de commerce), pour un aéroport régional au
/// prix par défaut.
const OUTBOUND_PERMILLE: u64 = 3;
const VISITORS_PER_RESIDENT_PERMILLE: u64 = 2;
const VISITORS_PER_SHOP_JOB_PERMILLE: u64 = 15;

/// Vols vers l'extérieur de la ville.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Airways {
    settings: Vec<FlightSettings>,
    status: Vec<AirwayStatus>,
    /// Aéroports du dernier calcul (`None` : à refaire).
    key: Option<Vec<(u32, AirportClass)>>,
}

impl Airways {
    /// Réglages d'un aéroport (ceux par défaut s'il n'a jamais été réglé).
    #[must_use]
    pub fn settings(&self, airport: u32, class: AirportClass) -> FlightSettings {
        self.settings.iter().find(|s| s.airport == airport).copied().unwrap_or(FlightSettings::default_for(airport, class))
    }

    /// Change les réglages d'un aéroport (bornés).
    pub fn set(&mut self, class: AirportClass, settings: FlightSettings) {
        let s = FlightSettings {
            airport: settings.airport,
            departures: settings.departures.min(class.max_departures()),
            fare_cents: settings.fare_cents.min(class.spec().max_fare_cents),
        };
        match self.settings.iter_mut().find(|o| o.airport == s.airport) {
            Some(o) => *o = s,
            None => self.settings.push(s),
        }
        self.key = None;
    }

    /// Oublie les réglages d'un aéroport démoli.
    pub fn forget(&mut self, airport: u32) {
        self.settings.retain(|s| s.airport != airport);
        self.key = None;
    }

    #[must_use]
    pub fn status(&self) -> &[AirwayStatus] {
        &self.status
    }

    #[must_use]
    pub fn status_of(&self, airport: u32) -> Option<&AirwayStatus> {
        self.status.iter().find(|s| s.airport == airport)
    }

    /// Avions en service, tous aéroports confondus.
    #[must_use]
    pub fn running(&self) -> u32 {
        self.status.iter().map(|s| s.planes).sum()
    }

    /// Entretien des avions en service (centimes par mois).
    #[must_use]
    pub fn upkeep_cents(&self) -> i64 {
        self.status.iter().map(|s| i64::from(s.planes) * s.class.spec().plane_upkeep_cents).sum()
    }

    /// Refait l'état des vols des aéroports (identifiant, taille).
    pub fn refresh(&mut self, airports: &[(u32, AirportClass)]) {
        if self.key.as_deref() == Some(airports) {
            return;
        }
        self.key = Some(airports.to_vec());
        self.status = airports
            .iter()
            .map(|&(airport, class)| {
                let spec = class.spec();
                let settings = self.settings(airport, class);
                if settings.departures == 0 {
                    return AirwayStatus { airport, class, state: AirwayState::Off, departures: 0, planes: 0, seats_per_day: 0 };
                }
                let departures = u32::from(settings.departures.min(class.max_departures()));
                let planes = (u64::from(departures) * spec.rotation_ms).div_ceil(3_600_000).clamp(1, u64::from(spec.fleet)) as u32;
                AirwayStatus {
                    airport,
                    class,
                    state: AirwayState::Running,
                    departures,
                    planes,
                    seats_per_day: departures * crate::coach::SERVICE_HOURS * spec.seats,
                }
            })
            .collect();
    }

    /// Voyageurs par jour de chaque aéroport dont les avions partent : la
    /// demande (selon l'aéroport le plus attrayant), réduite par le billet,
    /// partagée selon les places et l'attrait.
    #[must_use]
    pub fn flows(&self, population: u32, shop_jobs: u32) -> Vec<FlightFlow> {
        let running: Vec<&AirwayStatus> = self.status.iter().filter(|s| s.state == AirwayState::Running).collect();
        let weight = |s: &AirwayStatus| u64::from(s.seats_per_day) * s.class.spec().pull_permille;
        let total: u64 = running.iter().map(|s| weight(s)).sum();
        if total == 0 {
            return Vec::new();
        }
        let pull = running.iter().map(|s| s.class.spec().pull_permille).max().unwrap_or(0);
        let outbound = u64::from(population) * OUTBOUND_PERMILLE * pull / 1_000_000;
        let visitors = (u64::from(population) * VISITORS_PER_RESIDENT_PERMILLE + u64::from(shop_jobs) * VISITORS_PER_SHOP_JOB_PERMILLE) * pull / 1_000_000;
        running
            .iter()
            .map(|s| {
                let spec = s.class.spec();
                let (default, fare) = (i64::from(spec.default_fare_cents), i64::from(self.settings(s.airport, s.class).fare_cents));
                // −100 % de voyageurs pour deux fois le prix par défaut en plus.
                let factor = (1000 + (default - fare) * 1000 / (2 * default).max(1)).clamp(0, 1500) as u64;
                let share = |demand: u64| (demand * factor / 1000 * weight(s) / total).min(u64::from(s.seats_per_day)) as u32;
                FlightFlow { airport: s.airport, outbound: share(outbound), visitors: share(visitors) }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: i32, y: i32) -> Point {
        Point::new(Fixed::from_int(x), Fixed::from_int(y))
    }

    /// Une parcelle d'aéroport régional, façade vers le sud (y négatif) sur
    /// une rue d'ouest en est : la piste suit la rue, au nord.
    fn plot(class: AirportClass) -> Plot {
        let (w, d) = class.kind().cells();
        Plot {
            center: at(0, 0),
            front: at(0, -1),
            half_width: Fixed::from_ratio(w * crate::service::CELL_M, 2),
            half_depth: Fixed::from_ratio(d * crate::service::CELL_M, 2),
        }
    }

    #[test]
    fn runways_follow_the_street_at_the_back_of_the_plot() {
        for class in AirportClass::ALL {
            let p = plot(class);
            let ways = runways(class, &p);
            assert_eq!(ways.len(), class.spec().runways.len());
            for r in &ways {
                // Parallèle à la rue, dans la parcelle, à l'arrière.
                assert_eq!(r.a.y, r.b.y);
                assert!(r.a.y > Fixed::ZERO, "{class:?}");
                assert!(p.contains(r.a, Fixed::ZERO) && p.contains(r.b, Fixed::ZERO), "{class:?}");
                let edge = p.half_depth - (r.a.y + r.half_width);
                assert!(edge >= Fixed::from_int(4), "{class:?} : {}", edge.to_f32());
            }
        }
    }

    #[test]
    fn approach_zones_cap_heights_in_line_with_the_runway() {
        let class = AirportClass::Regional;
        let p = plot(class);
        let zones = approach_zones(class, &p);
        assert_eq!(zones.len(), 2);
        let y = runways(class, &p)[0].a.y.floor_to_int();
        // Dans l'axe : bas près du bout de piste, moyen plus loin, rien au
        // bout de la zone.
        assert_eq!(height_cap(&zones, at(250 + 100, y)), Some(HeightCap::Low));
        assert_eq!(height_cap(&zones, at(-250 - 100, y)), Some(HeightCap::Low));
        assert_eq!(height_cap(&zones, at(250 + 800, y)), Some(HeightCap::Mid));
        assert_eq!(height_cap(&zones, at(250 + 1_300, y)), None);
        // Sur le côté : libre ; plus loin, le couloir s'est évasé.
        assert_eq!(height_cap(&zones, at(250 + 50, y + 120)), None);
        assert_eq!(height_cap(&zones, at(250 + 1_000, y + 120)), Some(HeightCap::Mid));
        // Le long de la piste : rien.
        assert_eq!(height_cap(&zones, at(0, y + 60)), None);
        assert!(HeightCap::Low.max_capacity(BuildingKind::Household) < HeightCap::Mid.max_capacity(BuildingKind::Household));
        // Les coins suivent l'évasement.
        let c = zones[0].corners(zones[0].length);
        assert!((c[0].distance(c[1]) - Fixed::from_int(2 * (15 + 30))).abs() < Fixed::ONE);
        assert!(c[2].distance(c[3]) > Fixed::from_int(2 * (15 + 30) + 300));
    }

    #[test]
    fn noise_is_loudest_on_the_runway_and_fades_away() {
        let class = AirportClass::International;
        let p = plot(class);
        let mid = p.at(Fixed::ZERO, Fixed::from_int(-92));
        let peak = noise_permille(class, &p, mid);
        assert!(peak >= 990, "{peak}");
        let side = noise_permille(class, &p, Point::new(mid.x, mid.y + Fixed::from_int(250)));
        assert!(side > 0 && side < peak / 2, "{side}");
        assert_eq!(noise_permille(class, &p, at(0, 2_000)), 0);
        assert_eq!(noise_permille(class, &p, at(1_200, 0)), 0);
        let small = noise_permille(AirportClass::Airfield, &plot(AirportClass::Airfield), at(0, 22));
        assert!(small < peak / 2);
    }

    #[test]
    fn flights_fill_by_fare_and_bigger_airports_draw_more() {
        let mut air = Airways::default();
        air.refresh(&[(3, AirportClass::Regional)]);
        let s = *air.status_of(3).unwrap();
        assert_eq!(s.state, AirwayState::Running);
        assert_eq!(s.departures, 2);
        assert_eq!(s.planes, 4);
        assert_eq!(s.seats_per_day, 2 * crate::coach::SERVICE_HOURS * 70);
        let flows = air.flows(50_000, 5_000);
        assert!(flows[0].outbound > 0 && flows[0].visitors > 0, "{flows:?}");
        // Plus cher : moins de voyageurs.
        air.set(AirportClass::Regional, FlightSettings { airport: 3, departures: 2, fare_cents: 25_000 });
        air.refresh(&[(3, AirportClass::Regional)]);
        assert!(air.flows(50_000, 5_000)[0].visitors < flows[0].visitors);
        // Bornes : pas plus de départs que la flotte n'en assure.
        air.set(AirportClass::Regional, FlightSettings { airport: 3, departures: 99, fare_cents: 60_000 });
        assert_eq!(air.settings(3, AirportClass::Regional).departures, AirportClass::Regional.max_departures());
        assert_eq!(air.settings(3, AirportClass::Regional).fare_cents, 25_000);
        // Un aéroport international attire plus de monde.
        let mut big = Airways::default();
        big.refresh(&[(4, AirportClass::International)]);
        assert!(big.flows(50_000, 5_000)[0].visitors > flows[0].visitors);
        // Aucun départ : ni voyageurs ni entretien des avions.
        air.set(AirportClass::Regional, FlightSettings { airport: 3, departures: 0, fare_cents: 0 });
        air.refresh(&[(3, AirportClass::Regional)]);
        assert_eq!(air.status_of(3).map(|s| s.state), Some(AirwayState::Off));
        assert!(air.flows(50_000, 5_000).is_empty() && air.upkeep_cents() == 0);
        // Un aérodrome : peu de places.
        let mut small = Airways::default();
        small.refresh(&[(5, AirportClass::Airfield)]);
        let f = small.flows(50_000, 5_000)[0];
        assert!(f.outbound + f.visitors <= 2 * small.status_of(5).unwrap().seats_per_day);
        assert!(AirportClass::ALL.iter().all(|c| c.max_departures() >= c.spec().default_departures));
    }
}

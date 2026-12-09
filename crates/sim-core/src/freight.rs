//! Fret (lot T8, règles 22 ; étude : `docs/CS2_TRANSPORTS.md`).
//!
//! Une petite économie des biens, en tonnes par jour et en entiers :
//!
//! - l'**industrie** produit des marchandises (par emploi) ;
//! - le **commerce** en vend (par emploi), les habitants en achètent un
//!   peu directement ;
//! - une part seulement de ce que la ville produit lui convient
//!   ([`LOCAL_PERMILLE`]) : le reste part à l'extérieur, et ce qui manque
//!   aux commerces vient de l'extérieur. Exportations et importations
//!   existent donc toujours, comme dans une vraie ville ;
//! - les **terminaux de fret** (gare de fret, port de fret, terminal de
//!   fret aérien) emportent et rapportent ces marchandises, chacun selon
//!   ses voyages par jour : l'avion prend d'abord une petite part de
//!   biens pressés ([`AIR_PERMILLE`]), puis le bateau, puis le train ;
//! - le **camion** prend le reste par la route, s'il y a une route vers le
//!   bord de la carte ; sinon les marchandises restent bloquées.
//!
//! Effets : l'industrie qui exporte par ses terminaux (moins chers que la
//! route) attire plus d'entreprises ; des exportations bloquées la
//! freinent, des importations bloquées freinent le commerce. Les
//! terminaux touchent des frais de manutention à la tonne et coûtent leur
//! entretien et celui de leurs véhicules.

use crate::fixed::Fixed;
use crate::road::Point;
use crate::service::ServiceKind;

/// Marchandises produites par emploi industriel (kg par jour).
pub const FACTORY_JOB_KG: u64 = 120;
/// Marchandises vendues par emploi de commerce (kg par jour).
pub const SHOP_JOB_KG: u64 = 150;
/// Marchandises achetées directement par habitant (kg par jour).
pub const RESIDENT_KG: u64 = 4;
/// Part de la production qui sert en ville (‰ du plus petit de la
/// production et de la consommation).
pub const LOCAL_PERMILLE: u64 = 600;
/// Part des échanges qui veut l'avion (biens pressés, ‰).
pub const AIR_PERMILLE: u64 = 50;
/// Charge d'un camion (t).
pub const TRUCK_T: u32 = 20;

/// Bonus de demande industrielle quand toutes les exportations partent
/// par les terminaux (‰).
pub const TERMINAL_BONUS_PERMILLE: i64 = 120;
/// Malus de demande quand tout est bloqué (‰).
pub const STUCK_MALUS_PERMILLE: i64 = 200;

/// Les trois sortes de terminaux.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TerminalKind {
    Rail,
    Port,
    Air,
}

/// Ce qui distingue les terminaux.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalSpec {
    /// Charge d'un voyage (t).
    pub trip_t: u32,
    pub default_trips: u8,
    pub max_trips: u8,
    /// Frais de manutention (centimes par tonne).
    pub fee_cents_per_t: i64,
    /// Entretien du terminal, et par voyage quotidien (centimes par mois).
    pub upkeep_cents: i64,
    pub trip_upkeep_cents: i64,
    /// Vitesse des trains et des navires (km/h ; 0 pour l'avion).
    pub kph: u32,
}

impl TerminalKind {
    pub const ALL: [Self; 3] = [Self::Rail, Self::Port, Self::Air];

    #[must_use]
    pub const fn of(kind: ServiceKind) -> Option<Self> {
        match kind {
            ServiceKind::CargoStation => Some(Self::Rail),
            ServiceKind::CargoPort => Some(Self::Port),
            ServiceKind::AirCargoTerminal => Some(Self::Air),
            _ => None,
        }
    }

    #[must_use]
    pub const fn kind(self) -> ServiceKind {
        match self {
            Self::Rail => ServiceKind::CargoStation,
            Self::Port => ServiceKind::CargoPort,
            Self::Air => ServiceKind::AirCargoTerminal,
        }
    }

    #[must_use]
    pub const fn spec(self) -> TerminalSpec {
        match self {
            Self::Rail => {
                TerminalSpec { trip_t: 1_000, default_trips: 2, max_trips: 6, fee_cents_per_t: 40, upkeep_cents: 300_000, trip_upkeep_cents: 250_000, kph: 80 }
            }
            Self::Port => {
                TerminalSpec { trip_t: 3_000, default_trips: 1, max_trips: 3, fee_cents_per_t: 30, upkeep_cents: 600_000, trip_upkeep_cents: 500_000, kph: 25 }
            }
            Self::Air => {
                TerminalSpec { trip_t: 80, default_trips: 2, max_trips: 6, fee_cents_per_t: 500, upkeep_cents: 200_000, trip_upkeep_cents: 150_000, kph: 0 }
            }
        }
    }

    /// Ordre de service : l'avion d'abord (sa petite part), puis le
    /// bateau, puis le train.
    const fn rank(self) -> u8 {
        match self {
            Self::Air => 0,
            Self::Port => 1,
            Self::Rail => 2,
        }
    }
}

/// Réglages d'un terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FreightSettings {
    /// Identifiant du service.
    pub terminal: u32,
    /// Voyages par jour (0 : aucun).
    pub trips: u8,
}

/// Pourquoi un terminal ne travaille pas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FreightState {
    Running,
    /// Zéro voyage demandé.
    Off,
    /// Pas de voie (ou d'eau) jusqu'au bord de la carte.
    NoExit,
    /// Terminal aérien sans aéroport régional ou international.
    NoAirport,
}

impl FreightState {
    pub const ALL: [Self; 4] = [Self::Running, Self::Off, Self::NoExit, Self::NoAirport];

    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::Running => "freight-state-running",
            Self::Off => "freight-state-off",
            Self::NoExit => "freight-state-no-exit",
            Self::NoAirport => "freight-state-no-airport",
        }
    }
}

/// Chemin des véhicules d'un terminal vers l'extérieur.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FreightRoute {
    /// Tronçons de voie (sens `a → b` ?), voie à quai comprise.
    Rail(Vec<(u32, bool)>),
    /// Du quai au bord de la carte, sur l'eau.
    Water(Vec<Point>),
    /// Par l'aéroport.
    Air,
}

/// Ce que fait un terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FreightStatus {
    pub terminal: u32,
    pub kind: TerminalKind,
    pub state: FreightState,
    pub route: Option<FreightRoute>,
    /// Trajet jusqu'au bord (m, ms ; 0 pour l'avion).
    pub length_m: Fixed,
    pub one_way_ms: u64,
    /// Voyages par jour assurés, capacité (t par jour).
    pub trips: u32,
    pub capacity_t: u32,
}

/// Un terminal à suivre : identifiant, sorte, chemin vers l'extérieur
/// (`None` : aucun).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalInput {
    pub terminal: u32,
    pub kind: TerminalKind,
    pub route: Option<(FreightRoute, Fixed)>,
}

/// Bilan des marchandises d'un jour (t).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Goods {
    pub production_t: u32,
    pub consumption_t: u32,
    pub local_t: u32,
    pub export_t: u32,
    pub import_t: u32,
    /// Tonnes emportées ou rapportées par chaque terminal (identifiant).
    pub by_terminal: Vec<(u32, u32)>,
    /// Par mode : avion, bateau, train, camion.
    pub air_t: u32,
    pub sea_t: u32,
    pub rail_t: u32,
    pub road_t: u32,
    /// Ce qui ne part pas, ce qui n'arrive pas.
    pub stuck_export_t: u32,
    pub stuck_import_t: u32,
}

impl Goods {
    /// Camions par jour sur les routes vers l'extérieur.
    #[must_use]
    pub const fn trucks(&self) -> u32 {
        self.road_t.div_ceil(TRUCK_T)
    }

    /// Effet sur la demande (‰) : industrielle, commerciale.
    #[must_use]
    pub fn demand_permille(&self) -> (i64, i64) {
        let share = |part: u32, whole: u32| if whole == 0 { 0 } else { i64::from(part) * 1000 / i64::from(whole) };
        let traded = self.export_t + self.import_t;
        let by_terminals = self.air_t + self.sea_t + self.rail_t;
        let industry = TERMINAL_BONUS_PERMILLE * share(by_terminals, traded) / 1000 - STUCK_MALUS_PERMILLE * share(self.stuck_export_t, self.export_t) / 1000;
        let commerce = -STUCK_MALUS_PERMILLE * share(self.stuck_import_t, self.import_t) / 1000;
        (industry, commerce)
    }
}

/// Marchandises produites et consommées par jour (t).
#[must_use]
pub fn daily_goods(factory_jobs: u32, shop_jobs: u32, population: u32) -> (u32, u32) {
    let production = u64::from(factory_jobs) * FACTORY_JOB_KG / 1000;
    let consumption = (u64::from(shop_jobs) * SHOP_JOB_KG + u64::from(population) * RESIDENT_KG) / 1000;
    (production as u32, consumption as u32)
}

/// Le fret de la ville.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Freight {
    settings: Vec<FreightSettings>,
    status: Vec<FreightStatus>,
    /// Entrées du dernier calcul (`None` : à refaire).
    key: Option<u64>,
}

impl Freight {
    /// Réglages d'un terminal (ceux par défaut s'il n'a jamais été réglé).
    #[must_use]
    pub fn settings(&self, terminal: u32, kind: TerminalKind) -> FreightSettings {
        self.settings.iter().find(|s| s.terminal == terminal).copied().unwrap_or(FreightSettings { terminal, trips: kind.spec().default_trips })
    }

    /// Change les réglages d'un terminal (bornés).
    pub fn set(&mut self, kind: TerminalKind, settings: FreightSettings) {
        let s = FreightSettings { terminal: settings.terminal, trips: settings.trips.min(kind.spec().max_trips) };
        match self.settings.iter_mut().find(|o| o.terminal == s.terminal) {
            Some(o) => *o = s,
            None => self.settings.push(s),
        }
        self.key = None;
    }

    /// Terminal démoli : ses réglages s'en vont.
    pub fn forget(&mut self, terminal: u32) {
        self.settings.retain(|s| s.terminal != terminal);
        self.key = None;
    }

    #[must_use]
    pub fn status(&self) -> &[FreightStatus] {
        &self.status
    }

    #[must_use]
    pub fn status_of(&self, terminal: u32) -> Option<&FreightStatus> {
        self.status.iter().find(|s| s.terminal == terminal)
    }

    /// Entretien des terminaux et de leurs voyages (centimes par mois).
    #[must_use]
    pub fn upkeep_cents(&self) -> i64 {
        self.status.iter().map(|s| s.kind.spec().upkeep_cents + i64::from(s.trips) * s.kind.spec().trip_upkeep_cents).sum()
    }

    /// Les entrées ont-elles changé depuis le dernier calcul ?
    #[must_use]
    pub fn stale(&self, key: u64) -> bool {
        self.key != Some(key)
    }

    /// Refait l'état des terminaux (`key` : réseau, eau, terminaux,
    /// aéroports ; `airport` : un aéroport régional ou international existe).
    pub fn refresh(&mut self, key: u64, terminals: &[TerminalInput], airport: bool) {
        self.key = Some(key);
        self.status = terminals
            .iter()
            .map(|t| {
                let spec = t.kind.spec();
                let settings = self.settings(t.terminal, t.kind);
                let mut status = FreightStatus {
                    terminal: t.terminal,
                    kind: t.kind,
                    state: FreightState::NoExit,
                    route: None,
                    length_m: Fixed::ZERO,
                    one_way_ms: 0,
                    trips: 0,
                    capacity_t: 0,
                };
                if t.kind == TerminalKind::Air {
                    if !airport {
                        status.state = FreightState::NoAirport;
                        return status;
                    }
                    status.route = Some(FreightRoute::Air);
                } else {
                    let Some((route, length)) = &t.route else { return status };
                    status.route = Some(route.clone());
                    status.length_m = *length;
                    // m → ms à `kph` : m × 3 600 / kph.
                    status.one_way_ms = (length.floor_to_int().max(0) as u64) * 3_600 / u64::from(spec.kph.max(1));
                }
                if settings.trips == 0 {
                    status.state = FreightState::Off;
                    return status;
                }
                status.state = FreightState::Running;
                status.trips = u32::from(settings.trips.min(spec.max_trips));
                status.capacity_t = status.trips * spec.trip_t;
                status
            })
            .collect();
    }

    /// Bilan du jour : production et consommation de la ville, terminaux
    /// qui travaillent, camions s'il y a une route vers l'extérieur.
    #[must_use]
    pub fn goods(&self, factory_jobs: u32, shop_jobs: u32, population: u32, road_exit: bool) -> Goods {
        let (production, consumption) = daily_goods(factory_jobs, shop_jobs, population);
        let local = (u64::from(production.min(consumption)) * LOCAL_PERMILLE / 1000) as u32;
        let mut g = Goods {
            production_t: production,
            consumption_t: consumption,
            local_t: local,
            export_t: production - local,
            import_t: consumption - local,
            ..Goods::default()
        };
        let traded = g.export_t + g.import_t;
        let mut left = traded;
        let mut running: Vec<&FreightStatus> = self.status.iter().filter(|s| s.state == FreightState::Running).collect();
        running.sort_by_key(|s| (s.kind.rank(), s.terminal));
        // Ni route vers l'extérieur ni terminal : la ville vit en autarcie,
        // comme avant les règles 22 ; rien n'est bloqué.
        let linked = road_exit || !running.is_empty();
        let air_wanted = (u64::from(traded) * AIR_PERMILLE / 1000) as u32;
        let mut air_left = air_wanted;
        for s in running {
            let want = if s.kind == TerminalKind::Air { air_left } else { left };
            let moved = want.min(s.capacity_t).min(left);
            if s.kind == TerminalKind::Air {
                air_left -= moved;
            }
            left -= moved;
            g.by_terminal.push((s.terminal, moved));
            match s.kind {
                TerminalKind::Air => g.air_t += moved,
                TerminalKind::Port => g.sea_t += moved,
                TerminalKind::Rail => g.rail_t += moved,
            }
        }
        if road_exit {
            g.road_t = left;
        } else if linked && traded > 0 {
            // Ce qui reste est bloqué, au prorata des deux sens.
            g.stuck_export_t = (u64::from(left) * u64::from(g.export_t) / u64::from(traded)) as u32;
            g.stuck_import_t = left - g.stuck_export_t;
        }
        g
    }

    /// Frais de manutention d'un jour (centimes).
    #[must_use]
    pub fn fees_cents(&self, goods: &Goods) -> i64 {
        goods.by_terminal.iter().filter_map(|(id, t)| self.status_of(*id).map(|s| i64::from(*t) * s.kind.spec().fee_cents_per_t)).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(terminal: u32, kind: TerminalKind, route: bool) -> TerminalInput {
        let r = match kind {
            TerminalKind::Rail => FreightRoute::Rail(vec![(1, true)]),
            TerminalKind::Port => FreightRoute::Water(vec![Point::new(Fixed::ZERO, Fixed::ZERO)]),
            TerminalKind::Air => FreightRoute::Air,
        };
        TerminalInput { terminal, kind, route: route.then_some((r, Fixed::from_int(4_000))) }
    }

    #[test]
    fn a_city_both_exports_and_imports() {
        let (p, c) = daily_goods(5_000, 3_000, 20_000);
        assert_eq!((p, c), (600, 530));
        let g = Freight::default().goods(5_000, 3_000, 20_000, true);
        assert_eq!(g.local_t, 318);
        assert_eq!((g.export_t, g.import_t), (282, 212));
        // Sans terminal, tout part en camion.
        assert_eq!(g.road_t, 494);
        assert_eq!(g.trucks(), 25);
        assert_eq!(g.demand_permille(), (0, 0));
        // Ni route ni terminal : la ville vit en autarcie, rien ne bloque.
        let g = Freight::default().goods(5_000, 3_000, 20_000, false);
        assert_eq!((g.road_t, g.stuck_export_t + g.stuck_import_t), (0, 0));
        assert_eq!(g.demand_permille(), (0, 0));
        // Un terminal aérien sans route : il prend sa part, le reste bloque.
        let mut f = Freight::default();
        f.refresh(1, &[input(2, TerminalKind::Air, true)], true);
        let g = f.goods(5_000, 3_000, 20_000, false);
        assert_eq!((g.air_t, g.stuck_export_t + g.stuck_import_t), (24, 470));
        let (industry, commerce) = g.demand_permille();
        assert!(industry < 0 && commerce < 0, "{industry} {commerce}");
    }

    #[test]
    fn terminals_take_goods_off_the_road_in_order() {
        let mut f = Freight::default();
        f.refresh(1, &[input(1, TerminalKind::Rail, true), input(2, TerminalKind::Air, false), input(3, TerminalKind::Port, false)], true);
        assert_eq!(f.status_of(1).unwrap().state, FreightState::Running);
        assert_eq!(f.status_of(2).unwrap().state, FreightState::Running);
        assert_eq!(f.status_of(3).unwrap().state, FreightState::NoExit);
        // 80 km/h sur 4 km : 3 minutes.
        assert_eq!(f.status_of(1).unwrap().one_way_ms, 180_000);
        let g = f.goods(5_000, 3_000, 20_000, true);
        // L'avion prend 5 % (24 t, il en porte 160), le train le reste.
        assert_eq!((g.air_t, g.rail_t, g.road_t), (24, 470, 0));
        assert_eq!(g.demand_permille(), (TERMINAL_BONUS_PERMILLE, 0));
        assert_eq!(f.fees_cents(&g), 24 * 500 + 470 * 40);
        // Un seul train par jour : 1 000 t, assez ; à 0, le camion reprend.
        f.set(TerminalKind::Rail, FreightSettings { terminal: 1, trips: 0 });
        f.refresh(2, &[input(1, TerminalKind::Rail, true), input(2, TerminalKind::Air, true)], true);
        assert_eq!(f.status_of(1).unwrap().state, FreightState::Off);
        let g = f.goods(5_000, 3_000, 20_000, true);
        assert_eq!((g.air_t, g.rail_t, g.road_t), (24, 0, 470));
        // Pas d'aéroport : le terminal aérien attend.
        f.refresh(3, &[input(2, TerminalKind::Air, true)], false);
        assert_eq!(f.status_of(2).unwrap().state, FreightState::NoAirport);
        // Bornes des réglages.
        f.set(TerminalKind::Port, FreightSettings { terminal: 9, trips: 50 });
        assert_eq!(f.settings(9, TerminalKind::Port).trips, TerminalKind::Port.spec().max_trips);
        f.forget(9);
        assert_eq!(f.settings(9, TerminalKind::Port).trips, TerminalKind::Port.spec().default_trips);
    }

    #[test]
    fn upkeep_counts_terminals_and_trips() {
        let mut f = Freight::default();
        f.refresh(1, &[input(1, TerminalKind::Rail, true), input(2, TerminalKind::Port, false)], false);
        let rail = TerminalKind::Rail.spec();
        assert_eq!(f.upkeep_cents(), rail.upkeep_cents + 2 * rail.trip_upkeep_cents + TerminalKind::Port.spec().upkeep_cents);
    }
}

//! Problèmes des bâtiments et alertes de la ville (étape 8, lot 5 ; étude :
//! `docs/CS2_SERVICES.md`).
//!
//! Rien n'est mémorisé ici : tout se lit sur l'état du monde (bilans
//! électrique et d'eau, pollution, budget). L'interface en tire les icônes
//! au-dessus des bâtiments et la liste des alertes.

use crate::fixed::Fixed;
use crate::ids::TileId;
use crate::metrics::Overlay;
use crate::service::ServiceGroup;
use crate::waterworks::Tap;
use crate::world::World;

/// Exposition à partir de laquelle un logement est signalé (millièmes).
pub const HEAVY_EXPOSURE_PERMILLE: u16 = 500;

/// Problème d'un bâtiment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Problem {
    /// Le bâtiment brûle.
    Burning,
    NoPower,
    NoWater,
    PollutedWater,
    NoSewage,
    /// Beaucoup de malades sans soins (au moins
    /// [`crate::health::SICK_FLAG_PERMILLE`] ‰ des habitants).
    Sick,
    /// Un défunt attend un corbillard depuis plus d'un jour.
    Mourning,
    /// Déchets qui débordent (pas ramassés depuis
    /// [`crate::garbage::PILE_DAYS`] jours).
    Garbage,
    /// Délits impunis (au moins [`crate::police::CASES_FLAG`] affaires
    /// ouvertes).
    Crime,
    /// Un enfant (primaire ou secondaire) n'a pas d'école.
    NoSchool,
    Pollution,
}

impl Problem {
    pub const ALL: [Self; 11] = [
        Self::Burning,
        Self::NoPower,
        Self::NoWater,
        Self::PollutedWater,
        Self::NoSewage,
        Self::Sick,
        Self::Mourning,
        Self::Garbage,
        Self::Crime,
        Self::NoSchool,
        Self::Pollution,
    ];

    const fn bit(self) -> u16 {
        1 << self as u16
    }

    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::Burning => "problem-burning",
            Self::NoPower => "problem-no-power",
            Self::NoWater => "problem-no-water",
            Self::PollutedWater => "problem-polluted-water",
            Self::NoSewage => "problem-no-sewage",
            Self::Sick => "problem-sick",
            Self::Mourning => "problem-mourning",
            Self::Garbage => "problem-garbage",
            Self::Crime => "problem-crime",
            Self::NoSchool => "problem-no-school",
            Self::Pollution => "problem-pollution",
        }
    }
}

/// Ensemble de problèmes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Problems(u16);

impl Problems {
    pub fn insert(&mut self, p: Problem) {
        self.0 |= p.bit();
    }

    #[must_use]
    pub const fn contains(self, p: Problem) -> bool {
        self.0 & p.bit() != 0
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Les problèmes, du plus grave au moins grave.
    pub fn iter(self) -> impl Iterator<Item = Problem> {
        Problem::ALL.into_iter().filter(move |p| self.contains(*p))
    }

    /// Le plus grave.
    #[must_use]
    pub fn worst(self) -> Option<Problem> {
        self.iter().next()
    }
}

/// Une alerte de la ville.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlertKind {
    /// Bâtiments touchés par un problème.
    Problem(Problem),
    /// La production ne couvre pas la demande (kW manquants).
    PowerShortage { missing_kw: u32 },
    /// Les captages ne couvrent pas la demande (litres par jour manquants).
    WaterShortage { missing_l: u64 },
    /// Les égouts débordent (litres par jour non traités).
    SewageOverflow { untreated_l: u64 },
    /// Décharges pleines : elles ne reçoivent plus rien.
    LandfillFull { count: u32 },
    /// Cimetières pleins : ils ne reçoivent plus personne.
    CemeteryFull { count: u32 },
    /// Prisons pleines, ou cellules des postes pleines sans prison.
    JailsFull { count: u32 },
    /// Le budget du mois est en déficit (centimes).
    Deficit { net_cents: i64 },
    /// Lignes de bus à l'arrêt (sans bus, arrêt hors route, tracé coupé).
    LinesDown { count: u32 },
    /// Lignes pleines : des voyageurs restent sur le quai (par heure).
    LinesFull { refused: u32 },
    /// Courses de taxi refusées faute de taxis libres (règles 16 et plus).
    TaxisShort { refused: u32 },
    /// Gares routières dont les cars ne trouvent pas de sortie.
    CoachesNoExit { count: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Alert {
    pub kind: AlertKind,
    /// Habitants touchés (problèmes des bâtiments).
    pub residents: u32,
    /// Bâtiments touchés (problèmes des bâtiments).
    pub buildings: u32,
    /// Où regarder : le bâtiment touché le plus peuplé.
    pub at: Option<TileId>,
}

impl Alert {
    #[must_use]
    pub const fn message_key(&self) -> &'static str {
        match self.kind {
            AlertKind::Problem(p) => p.message_key(),
            AlertKind::PowerShortage { .. } => "alert-power-shortage",
            AlertKind::WaterShortage { .. } => "alert-water-shortage",
            AlertKind::SewageOverflow { .. } => "alert-sewage-overflow",
            AlertKind::LandfillFull { .. } => "alert-landfill-full",
            AlertKind::CemeteryFull { .. } => "alert-cemetery-full",
            AlertKind::JailsFull { .. } => "alert-jails-full",
            AlertKind::Deficit { .. } => "alert-deficit",
            AlertKind::LinesDown { .. } => "alert-lines-down",
            AlertKind::LinesFull { .. } => "alert-lines-full",
            AlertKind::TaxisShort { .. } => "alert-taxis-short",
            AlertKind::CoachesNoExit { .. } => "alert-coaches-no-exit",
        }
    }
}

impl World {
    /// Exposition à la pollution sur une tuile, `[0, 1]` : air, plus la
    /// moitié du sol et du bruit (nulle quand la pollution ne compte pas).
    #[must_use]
    pub fn exposure_at(&self, tile: TileId) -> Fixed {
        if self.pollution().is_none() {
            return Fixed::ZERO;
        }
        let cell = |o| self.overlay_cell(o, tile).unwrap_or(Fixed::ZERO);
        (cell(Overlay::Pollution) + (cell(Overlay::GroundPollution) + cell(Overlay::Noise)).mul(Fixed::HALF)).clamp01()
    }

    /// Problèmes du bâtiment de cette tuile (un chantier n'en a pas).
    #[must_use]
    pub fn building_problems(&self, tile: TileId) -> Problems {
        let mut problems = Problems::default();
        let Some(b) = self.buildings().at(tile).and_then(|id| self.buildings().get(id)) else { return problems };
        if !b.complete {
            return problems;
        }
        if self.power().is_some_and(|p| !p.is_powered(tile.index())) {
            problems.insert(Problem::NoPower);
        }
        if let Some(water) = self.water() {
            match self.tap(tile) {
                Tap::Dry => problems.insert(Problem::NoWater),
                Tap::Polluted => problems.insert(Problem::PollutedWater),
                Tap::Clean => {}
            }
            if !water.is_drained(tile.index()) {
                problems.insert(Problem::NoSewage);
            }
        }
        if let Some(health) = self.health().filter(|_| b.is_household()) {
            if health.is_sick(tile.index(), b.occupants) {
                problems.insert(Problem::Sick);
            }
            if health.is_mourning(tile.index(), self.config().ticks_per_day) {
                problems.insert(Problem::Mourning);
            }
        }
        if self.garbage().is_some_and(|g| g.is_piled(tile.index(), b)) {
            problems.insert(Problem::Garbage);
        }
        if self.fire().is_some_and(|f| f.blaze(tile.index()).is_some()) {
            problems.insert(Problem::Burning);
        }
        if self.police().is_some_and(|p| p.is_unsafe(tile.index())) {
            problems.insert(Problem::Crime);
        }
        if b.is_household() && self.education().is_some_and(|e| e.is_unschooled(tile.index())) {
            problems.insert(Problem::NoSchool);
        }
        if b.is_household() && self.exposure_at(tile) >= Fixed::from_permille(HEAVY_EXPOSURE_PERMILLE) {
            problems.insert(Problem::Pollution);
        }
        problems
    }

    /// Problèmes du service d'indice `index` : sans courant (s'il en
    /// consomme).
    #[must_use]
    pub fn service_problems(&self, index: usize) -> Problems {
        let mut problems = Problems::default();
        let Some(service) = self.services().get(index) else { return problems };
        let kind = service.kind;
        let needs = kind.power_demand_kw() > 0
            || (kind.group() == ServiceGroup::Water && kind.water_needs_power())
            || kind.garbage_needs_power()
            || kind.health_needs_power();
        if needs && self.power().is_some_and(|p| !p.service_powered(index)) {
            problems.insert(Problem::NoPower);
        }
        problems
    }

    /// Bâtiments à problème : tuile et problèmes, dans l'ordre des tuiles.
    #[must_use]
    pub fn troubled_buildings(&self) -> Vec<(TileId, Problems)> {
        self.buildings()
            .iter()
            .filter_map(|(_, b)| {
                let problems = self.building_problems(b.tile);
                (!problems.is_empty()).then_some((b.tile, problems))
            })
            .collect()
    }

    /// Alertes de la ville, des plus graves aux moins graves.
    #[must_use]
    pub fn alerts(&self) -> Vec<Alert> {
        self.alerts_with(&self.troubled_buildings())
    }

    /// Alertes, à partir des bâtiments à problème déjà relevés
    /// ([`World::troubled_buildings`]).
    #[must_use]
    pub fn alerts_with(&self, troubled: &[(TileId, Problems)]) -> Vec<Alert> {
        let mut alerts = Vec::new();
        let mut tally = [(0u32, 0u32, None::<(u32, TileId)>); Problem::ALL.len()];
        for &(tile, problems) in troubled {
            let occupants = self.buildings().at(tile).and_then(|id| self.buildings().get(id)).map_or(0, |b| if b.is_household() { b.occupants } else { 0 });
            for p in problems.iter() {
                let t = &mut tally[p as usize];
                t.0 += occupants;
                t.1 += 1;
                if t.2.is_none_or(|(most, _)| occupants > most) {
                    t.2 = Some((occupants, tile));
                }
            }
        }
        let general = |kind| Alert { kind, residents: 0, buildings: 0, at: None };
        if let Some(power) = self.power() {
            if power.demand_kw > power.supply_kw.saturating_add(power.import_kw) {
                alerts.push(general(AlertKind::PowerShortage { missing_kw: power.demand_kw - power.supply_kw.saturating_add(power.import_kw) }));
            }
        }
        if let Some(water) = self.water() {
            if water.demand_l > water.supply_l {
                alerts.push(general(AlertKind::WaterShortage { missing_l: water.demand_l - water.supply_l }));
            }
            if water.untreated_l > 0 {
                alerts.push(general(AlertKind::SewageOverflow { untreated_l: water.untreated_l }));
            }
        }
        if let Some(garbage) = self.garbage().filter(|g| g.full_landfills > 0) {
            alerts.push(general(AlertKind::LandfillFull { count: garbage.full_landfills }));
        }
        if let Some(health) = self.health().filter(|h| h.full_cemeteries > 0) {
            alerts.push(general(AlertKind::CemeteryFull { count: health.full_cemeteries }));
        }
        if let Some(police) = self.police().filter(|p| p.full_prisons + p.full_stations > 0) {
            alerts.push(general(AlertKind::JailsFull { count: police.full_prisons + police.full_stations }));
        }
        if let Some(transit) = self.transit() {
            let down = (0..transit.lines().len()).filter(|i| transit.status(*i).is_some_and(|s| s.state != crate::transit::LineState::Running)).count();
            if down > 0 {
                alerts.push(general(AlertKind::LinesDown { count: down as u32 }));
            }
            let refused: u32 = (0..transit.lines().len()).map(|i| self.traffic().line_riders(i).1).sum();
            if refused > 0 {
                alerts.push(general(AlertKind::LinesFull { refused }));
            }
            if transit.taxis_on() {
                let (_, refused) = self.traffic().taxi_trips();
                if refused > 0 {
                    alerts.push(general(AlertKind::TaxisShort { refused }));
                }
                let lost = transit
                    .coaches()
                    .status()
                    .iter()
                    .filter(|s| matches!(s.state, crate::coach::CoachState::NoExit | crate::coach::CoachState::NoRoad))
                    .count();
                if lost > 0 {
                    alerts.push(general(AlertKind::CoachesNoExit { count: lost as u32 }));
                }
            }
        }
        for p in Problem::ALL {
            let (residents, buildings, at) = tally[p as usize];
            if buildings > 0 {
                alerts.push(Alert { kind: AlertKind::Problem(p), residents, buildings, at: at.map(|(_, t)| t) });
            }
        }
        let net_cents = self.budget_estimate().net_cents();
        if net_cents < 0 {
            alerts.push(general(AlertKind::Deficit { net_cents }));
        }
        alerts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn problems_are_a_small_ordered_set() {
        let mut p = Problems::default();
        assert!(p.is_empty() && p.worst().is_none());
        p.insert(Problem::Pollution);
        p.insert(Problem::NoWater);
        assert_eq!(p.iter().collect::<Vec<_>>(), vec![Problem::NoWater, Problem::Pollution]);
        assert_eq!(p.worst(), Some(Problem::NoWater));
        assert!(!p.contains(Problem::NoPower));
    }
}

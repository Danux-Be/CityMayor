//! Démographie et emploi — agrégats dérivés des bâtiments.
//!
//! # Modèle MVP (sans agents individuels)
//! Un logement porte des `occupants` (pas de citoyen-entité). L'emploi est
//! affecté **globalement** : `employés = min(population active, emplois)`.
//!
//! Limite assumée : impossible de savoir *qui* travaille *où*, donc pas encore
//! de trajet domicile-travail. C'est exactement ce que la couche agents
//! (`sim-transport`, itération 3) ajoutera : à ce moment-là, `Census` restera
//! l'agrégat de contrôle et les agents deviendront la source de vérité fine.
//!
//! # Boucles de rétroaction (anti "death wave")
//! - Les logements vides **n'appellent pas** de nouveaux logements : la vacance
//!   fait chuter la demande résidentielle (terme `vacancy` dans `demand`).
//! - Aucune démolition automatique : un logement vide reste vide. Les vagues de
//!   destruction ne peuvent donc venir que du joueur, jamais d'un système.
//! - Le bonheur est un **EMA** (lissage), pas un calcul instantané : pas de
//!   bascule binaire toutes les secondes.

use crate::building::{BuildingTotals, Buildings};
use crate::fixed::Fixed;

/// Agrégats de la ville pour un tick donné.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Census {
    /// Résidents effectifs.
    pub population: u32,
    /// Logements occupés.
    pub households: u32,
    /// Capacité résidentielle totale (occupée + vide).
    pub housing_capacity: u32,
    /// Emplois commerciaux (capacité).
    pub commercial_jobs: u32,
    /// Emplois industriels (capacité).
    pub industrial_jobs: u32,
    /// Emplois totaux.
    pub jobs: u32,
    /// Population active (population × taux de participation).
    pub labor_force: u32,
    /// Actifs ayant un emploi.
    pub employed: u32,
    /// Actifs sans emploi.
    pub unemployed: u32,
    /// Bonheur lissé, dans `[0, 1]`.
    pub happiness: Fixed,
    /// Part des habitants sans électricité, `[0, 1]` (règles 4 et plus).
    pub unpowered_share: Fixed,
    /// Part des habitants sans eau, `[0, 1]` (règles 5 et plus).
    pub dry_share: Fixed,
    /// Part des habitants sans égouts, `[0, 1]` (règles 5 et plus).
    pub undrained_share: Fixed,
    /// Part des habitants servis en eau polluée, `[0, 1]` (règles 5 et plus).
    pub polluted_share: Fixed,
    /// Exposition moyenne à la pollution, `[0, 1]` (règles 6 et plus).
    pub pollution_exposure: Fixed,
    /// Part des habitants dont le logement déborde de déchets.
    pub garbage_share: Fixed,
    /// Part des habitants des logements où les malades sont nombreux.
    pub sick_share: Fixed,
    /// Part des habitants des logements où un défunt attend.
    pub mourning_share: Fixed,
    /// Part des habitants des logements peu sûrs.
    pub crime_share: Fixed,
    /// Part des habitants dont un enfant n'a pas d'école.
    pub unschooled_share: Fixed,
}

/// Parts des habitants privés d'un service de réseau, `[0, 1]`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shortfalls {
    pub unpowered: Fixed,
    pub dry: Fixed,
    pub undrained: Fixed,
    pub polluted: Fixed,
    /// Exposition moyenne à la pollution (air, sol, bruit).
    pub exposure: Fixed,
    /// Habitants dont le logement déborde de déchets.
    pub garbage: Fixed,
    /// Habitants des logements où les malades sont nombreux.
    pub sick: Fixed,
    /// Habitants des logements où un défunt attend.
    pub mourning: Fixed,
    /// Habitants des logements où les délits restent impunis.
    pub crime: Fixed,
    /// Habitants des logements dont un enfant n'a pas d'école.
    pub unschooled: Fixed,
}

impl Default for Census {
    fn default() -> Self {
        Self {
            population: 0,
            households: 0,
            housing_capacity: 0,
            commercial_jobs: 0,
            industrial_jobs: 0,
            jobs: 0,
            labor_force: 0,
            employed: 0,
            unemployed: 0,
            happiness: Fixed::HALF,
            unpowered_share: Fixed::ZERO,
            dry_share: Fixed::ZERO,
            undrained_share: Fixed::ZERO,
            polluted_share: Fixed::ZERO,
            pollution_exposure: Fixed::ZERO,
            garbage_share: Fixed::ZERO,
            sick_share: Fixed::ZERO,
            mourning_share: Fixed::ZERO,
            crime_share: Fixed::ZERO,
            unschooled_share: Fixed::ZERO,
        }
    }
}

impl Census {
    /// Recalcule les agrégats. O(1) : lit les sommes que `Buildings` maintient
    /// incrémentalement (le coût du tick ne dépend plus du nombre de bâtiments).
    #[must_use]
    pub fn recompute(buildings: &Buildings, labor_participation: Fixed, previous_happiness: Fixed, happiness_smoothing: Fixed) -> Self {
        Self::recompute_with(buildings, labor_participation, previous_happiness, happiness_smoothing, Shortfalls::default())
    }

    /// [`Self::recompute`], avec les parts des habitants privés de courant,
    /// d'eau ou d'égouts.
    #[must_use]
    pub fn recompute_with(
        buildings: &Buildings,
        labor_participation: Fixed,
        previous_happiness: Fixed,
        happiness_smoothing: Fixed,
        shortfalls: Shortfalls,
    ) -> Self {
        let BuildingTotals { housing_capacity, population, occupied_households: households, commercial_jobs, industrial_jobs } = buildings.totals();

        let jobs = commercial_jobs.saturating_add(industrial_jobs);
        // Point fixe : population × participation, sans détour par f32.
        let labor_force = ((i64::from(population) * labor_participation.raw()) >> 16) as u32;
        let employed = labor_force.min(jobs);

        let mut census = Self {
            population,
            households,
            housing_capacity,
            commercial_jobs,
            industrial_jobs,
            jobs,
            labor_force,
            employed,
            unemployed: labor_force - employed,
            happiness: previous_happiness,
            unpowered_share: shortfalls.unpowered.clamp01(),
            dry_share: shortfalls.dry.clamp01(),
            undrained_share: shortfalls.undrained.clamp01(),
            polluted_share: shortfalls.polluted.clamp01(),
            pollution_exposure: shortfalls.exposure.clamp01(),
            garbage_share: shortfalls.garbage.clamp01(),
            sick_share: shortfalls.sick.clamp01(),
            mourning_share: shortfalls.mourning.clamp01(),
            crime_share: shortfalls.crime.clamp01(),
            unschooled_share: shortfalls.unschooled.clamp01(),
        };

        let target = census.happiness_target();
        census.happiness = Fixed::lerp(previous_happiness, target, happiness_smoothing).clamp01();
        census
    }

    /// Cible de bonheur avant lissage.
    ///
    /// `happiness = 0.30 + 0.40 * (1 - chômage) + 0.30 * logement_disponible`,
    /// borné dans `[0, 1]`.
    ///
    /// Trois propriétés voulues, chacune testée :
    /// 1. le plancher est **0.30**, jamais 0 : une ville sans emploi reste
    ///    vivable, elle n'entre pas en spirale de départ des habitants ;
    /// 2. une ville pleine emploi + logements disponibles approche 1.0 ;
    /// 3. les poids sont explicites, donc réglables sans deviner : les services
    ///    publics, la pollution, le bruit et les temps de trajet viendront
    ///    s'ajouter ici, un terme à la fois, chacun avec son test de causalité.
    #[must_use]
    pub fn happiness_target(&self) -> Fixed {
        let employment_term = Fixed::ONE - self.unemployment_ratio();
        let housing_term = (self.vacancy_ratio().mul(Fixed::from_int(2))).clamp01();
        let base = (Fixed::from_permille(300) + employment_term.mul(Fixed::from_permille(400)) + housing_term.mul(Fixed::from_permille(300))).clamp01();
        // Réseaux, sans descendre sous le plancher : électricité jusqu'à
        // −0,35, eau −0,30, égouts −0,15, eau polluée −0,20 ; pollution (air,
        // sol, bruit) jusqu'à −0,25 ; déchets qui débordent −0,15 ;
        // malades −0,20 ; défunts qui attendent −0,15 ; quartier peu sûr
        // −0,20 ; enfant sans école −0,15.
        let floor = Fixed::from_permille(300);
        let penalty = self.unpowered_share.mul(Fixed::from_permille(350))
            + self.dry_share.mul(Fixed::from_permille(300))
            + self.undrained_share.mul(Fixed::from_permille(150))
            + self.polluted_share.mul(Fixed::from_permille(200))
            + self.pollution_exposure.mul(Fixed::from_permille(250))
            + self.garbage_share.mul(Fixed::from_permille(150))
            + self.sick_share.mul(Fixed::from_permille(200))
            + self.mourning_share.mul(Fixed::from_permille(150))
            + self.crime_share.mul(Fixed::from_permille(200))
            + self.unschooled_share.mul(Fixed::from_permille(150));
        if penalty > Fixed::ZERO && base > floor { (base - penalty).max(floor) } else { base }
    }

    /// Part des actifs sans emploi, `[0, 1]`.
    #[must_use]
    pub fn unemployment_ratio(&self) -> Fixed {
        if self.labor_force == 0 {
            return Fixed::ZERO;
        }
        Fixed::from_ratio(self.unemployed as i32, self.labor_force as i32).clamp01()
    }

    /// Part de logements vacants, `[0, 1]`. Sans logement, la vacance est nulle
    /// (et la demande maximale) : c'est ce qui permet d'amorcer la ville.
    #[must_use]
    pub fn vacancy_ratio(&self) -> Fixed {
        if self.housing_capacity == 0 {
            return Fixed::ZERO;
        }
        let vacant = self.housing_capacity.saturating_sub(self.population);
        Fixed::from_ratio(vacant as i32, self.housing_capacity as i32).clamp01()
    }

    /// Emplois non pourvus rapportés à la population active.
    #[must_use]
    pub fn job_open_ratio(&self) -> Fixed {
        if self.labor_force == 0 {
            return Fixed::ZERO;
        }
        let open = self.jobs.saturating_sub(self.employed);
        Fixed::from_ratio(open as i32, self.labor_force as i32).clamp01()
    }
}

#[cfg(test)]
mod tests {
    use crate::building::BuildingKind;
    use crate::ids::TileId;

    use super::*;

    fn city() -> Buildings {
        let mut b = Buildings::new(16);
        b.spawn(TileId::new(0), BuildingKind::Household, 10).unwrap();
        b.spawn(TileId::new(1), BuildingKind::Household, 10).unwrap();
        b.spawn(TileId::new(2), BuildingKind::Shop, 4).unwrap();
        b.spawn(TileId::new(3), BuildingKind::Factory, 6).unwrap();
        b
    }

    #[test]
    fn a_city_without_power_is_unhappier_but_not_below_the_floor() {
        let mut b = Buildings::new(4);
        let id = b.spawn(TileId::new(0), BuildingKind::Household, 100).unwrap();
        b.set_occupants(id, 50);
        let with = |s: Shortfalls| Census::recompute_with(&b, Fixed::from_permille(500), Fixed::HALF, Fixed::ONE, s).happiness_target();
        let lit = with(Shortfalls::default());
        let dark = with(Shortfalls { unpowered: Fixed::ONE, ..Shortfalls::default() });
        assert!(dark < lit);
        assert!(dark >= Fixed::from_permille(300));
        assert_eq!(Census::recompute(&b, Fixed::from_permille(500), Fixed::HALF, Fixed::ONE).happiness_target(), lit);
    }

    #[test]
    fn dry_taps_hurt_more_than_dirty_water_and_drains_least() {
        let mut b = Buildings::new(4);
        let id = b.spawn(TileId::new(0), BuildingKind::Household, 100).unwrap();
        b.set_occupants(id, 50);
        let with = |s: Shortfalls| Census::recompute_with(&b, Fixed::from_permille(500), Fixed::HALF, Fixed::ONE, s).happiness_target();
        let all = Fixed::ONE;
        let fine = with(Shortfalls::default());
        let dry = with(Shortfalls { dry: all, ..Shortfalls::default() });
        let dirty = with(Shortfalls { polluted: all, ..Shortfalls::default() });
        let undrained = with(Shortfalls { undrained: all, ..Shortfalls::default() });
        assert!(dry < dirty && dirty < undrained && undrained < fine, "{dry:?} {dirty:?} {undrained:?} {fine:?}");
        let worst = with(Shortfalls {
            unpowered: all,
            dry: all,
            undrained: all,
            polluted: all,
            exposure: all,
            garbage: all,
            sick: all,
            mourning: all,
            crime: all,
            unschooled: all,
        });
        assert_eq!(worst, Fixed::from_permille(300), "jamais sous le plancher");
    }

    #[test]
    fn empty_city_has_no_jobs_and_max_demand_signal() {
        let census = Census::recompute(&Buildings::new(4), Fixed::from_permille(600), Fixed::HALF, Fixed::from_permille(20));
        assert_eq!(census.population, 0);
        assert_eq!(census.jobs, 0);
        assert_eq!(census.vacancy_ratio(), Fixed::ZERO);
        assert_eq!(census.unemployment_ratio(), Fixed::ZERO);
    }

    #[test]
    fn employment_and_vacancy_are_derived() {
        let mut b = city();
        let household = b.at(TileId::new(0)).unwrap();
        b.set_occupants(household, 7).unwrap();
        let census = Census::recompute(&b, Fixed::from_permille(500), Fixed::HALF, Fixed::from_permille(100));
        assert_eq!(census.housing_capacity, 20);
        assert_eq!(census.population, 7);
        assert_eq!(census.households, 1);
        assert_eq!(census.jobs, 10);
        assert_eq!(census.labor_force, 3); // 7 * 0.5 = 3.5 -> 3
        assert_eq!(census.employed, 3);
        assert_eq!(census.unemployed, 0);
        assert_eq!(census.vacancy_ratio(), Fixed::from_ratio(13, 20));
    }

    #[test]
    fn unemployment_is_counted_when_jobs_are_scarce() {
        let mut b = Buildings::new(4);
        b.spawn(TileId::new(0), BuildingKind::Household, 100).unwrap();
        let household = b.at(TileId::new(0)).unwrap();
        b.set_occupants(household, 40).unwrap();
        let census = Census::recompute(&b, Fixed::from_permille(500), Fixed::HALF, Fixed::from_permille(100));
        assert_eq!(census.labor_force, 20);
        assert_eq!(census.unemployed, 20);
        assert_eq!(census.unemployment_ratio(), Fixed::ONE);
        assert!(census.happiness_target() < Fixed::from_permille(800));
    }
}

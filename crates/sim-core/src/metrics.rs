//! Vues de données pour la présentation : snapshots et overlays.
//!
//! # Contrat
//! La couche de rendu / UI ne lit **que** `Snapshot` (agrégats scalaires) et les
//! *vues* immuables (`&Grid<T>`, `&[bool]`). Elle ne reçoit jamais `&mut World`
//! et n'appelle jamais un système de simulation. Inversement, `sim-core` ne
//! connaît ni couleur, ni mesh, ni police : un overlay est une valeur
//! normalisée `[0, 1]` que la palette décide d'afficher.
//!
//! # Overlays : ce qui existe, ce qui est prévu
//! Les overlays sont déclarés dès maintenant (l'énumération est le contrat
//! d'API) ; `is_implemented` dit lesquels produisent une donnée dans cette
//! itération. Les autres renvoient `None` — jamais une valeur factice : un
//! overlay qui ment est pire qu'un overlay absent.

use crate::demand::Demand;
use crate::fixed::Fixed;
use crate::resources::Resource;
use crate::time::Tick;

/// Vue agrégée d'un tick. `Copy`, `Eq` : comparable dans les tests de
/// déterminisme et transmissible sans allocation à l'UI.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub tick: Tick,
    pub day: u64,
    pub month: u64,
    pub hour: u8,

    pub population: u32,
    pub housing_capacity: u32,
    pub jobs: u32,
    /// Population active (population × taux de participation).
    pub labor_force: u32,
    pub employed: u32,
    pub unemployed: u32,
    pub unemployment: Fixed,
    pub vacancy: Fixed,
    pub happiness: Fixed,

    pub demand: Demand,

    pub buildings: u32,
    pub road_segments: u32,

    pub funds_cents: i64,
    pub average_land_value: Fixed,
}

impl Snapshot {
    /// Occupation des logements, `[0, 1]`.
    #[must_use]
    pub fn occupancy(&self) -> Fixed {
        if self.housing_capacity == 0 {
            return Fixed::ZERO;
        }
        Fixed::from_ratio(self.population as i32, self.housing_capacity as i32).clamp01()
    }
}

/// Cartes d'information affichables par-dessus la ville.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Overlay {
    Zone,
    LandValue,
    RoadAccess,
    Population,
    Traffic,
    /// Actifs à pied le long des rues, à l'heure de pointe.
    Pedestrians,
    Noise,
    /// Pollution de l'air.
    Pollution,
    /// Pollution du sol.
    GroundPollution,
    ServiceCoverage,
    Electricity,
    Water,
    /// Évacuation des eaux usées.
    Sewage,
    /// Déchets en attente de ramassage.
    Garbage,
    /// Malades et défunts qui attendent.
    Health,
    /// Délits restés impunis.
    Crime,
    /// Feux en cours et temps d'intervention des pompiers.
    Fire,
    /// Élèves sans école.
    Education,
    /// Desserte à pied par les lignes de bus.
    Transit,
    /// Profondeur à la pire crue possible.
    FloodRisk,
    FertileLand,
    Ore,
    Oil,
    Groundwater,
}

impl Overlay {
    pub const ALL: [Self; 24] = [
        Self::Zone,
        Self::LandValue,
        Self::RoadAccess,
        Self::Population,
        Self::Traffic,
        Self::Pedestrians,
        Self::Noise,
        Self::Pollution,
        Self::GroundPollution,
        Self::ServiceCoverage,
        Self::Electricity,
        Self::Water,
        Self::Sewage,
        Self::Garbage,
        Self::Health,
        Self::Crime,
        Self::Fire,
        Self::Education,
        Self::Transit,
        Self::FloodRisk,
        Self::FertileLand,
        Self::Ore,
        Self::Oil,
        Self::Groundwater,
    ];

    /// Overlays dont la donnée existe réellement dans cette itération.
    #[must_use]
    pub const fn is_implemented(self) -> bool {
        matches!(
            self,
            Self::Zone
                | Self::LandValue
                | Self::RoadAccess
                | Self::Traffic
                | Self::Pedestrians
                | Self::FloodRisk
                | Self::Electricity
                | Self::Water
                | Self::Sewage
                | Self::Garbage
                | Self::Health
                | Self::Crime
                | Self::Fire
                | Self::Education
                | Self::Transit
                | Self::Noise
                | Self::Pollution
                | Self::GroundPollution
        ) || self.resource().is_some()
    }

    /// Ressource naturelle que montre la vue.
    #[must_use]
    pub const fn resource(self) -> Option<Resource> {
        match self {
            Self::FertileLand => Some(Resource::Fertile),
            Self::Ore => Some(Resource::Ore),
            Self::Oil => Some(Resource::Oil),
            Self::Groundwater => Some(Resource::Groundwater),
            _ => None,
        }
    }

    /// Clé du nom affiché dans les fichiers de langue.
    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::Zone => "overlay-zone",
            Self::LandValue => "overlay-land-value",
            Self::RoadAccess => "overlay-road-access",
            Self::Population => "overlay-population",
            Self::Traffic => "overlay-traffic",
            Self::Pedestrians => "overlay-pedestrians",
            Self::Noise => "overlay-noise",
            Self::Pollution => "overlay-pollution",
            Self::GroundPollution => "overlay-ground-pollution",
            Self::ServiceCoverage => "overlay-service-coverage",
            Self::Electricity => "overlay-electricity",
            Self::Water => "overlay-water",
            Self::Sewage => "overlay-sewage",
            Self::Garbage => "overlay-garbage",
            Self::Health => "overlay-health",
            Self::Crime => "overlay-crime",
            Self::Fire => "overlay-fire",
            Self::Education => "overlay-education",
            Self::Transit => "overlay-transit",
            Self::FloodRisk => "overlay-flood-risk",
            Self::FertileLand => Resource::Fertile.message_key(),
            Self::Ore => Resource::Ore.message_key(),
            Self::Oil => Resource::Oil.message_key(),
            Self::Groundwater => Resource::Groundwater.message_key(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_real_overlays_are_implemented() {
        let implemented: Vec<_> = Overlay::ALL.into_iter().filter(|o| o.is_implemented()).collect();
        assert_eq!(
            implemented,
            vec![
                Overlay::Zone,
                Overlay::LandValue,
                Overlay::RoadAccess,
                Overlay::Traffic,
                Overlay::Pedestrians,
                Overlay::Noise,
                Overlay::Pollution,
                Overlay::GroundPollution,
                Overlay::Electricity,
                Overlay::Water,
                Overlay::Sewage,
                Overlay::Garbage,
                Overlay::Health,
                Overlay::Crime,
                Overlay::Fire,
                Overlay::Education,
                Overlay::Transit,
                Overlay::FloodRisk,
                Overlay::FertileLand,
                Overlay::Ore,
                Overlay::Oil,
                Overlay::Groundwater
            ]
        );
    }

    #[test]
    fn occupancy_never_divides_by_zero() {
        let s = Snapshot::default();
        assert_eq!(s.occupancy(), Fixed::ZERO);
    }
}

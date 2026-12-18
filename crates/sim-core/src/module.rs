//! Modules des services (règles 38 ; réseaux et transports : règles 39 ;
//! extensions de parcelle : règles 40).
//!
//! Un module s'achète sur un service déjà posé : une aile, un garage, des
//! cellules, un four. Il coûte une part du prix du service, ajoute une part de
//! son entretien et augmente une grandeur qui existe déjà (places, débit par
//! jour, véhicules, détention). Un service a au plus un exemplaire de chaque
//! module. Sans module, toutes les grandeurs restent celles du genre : les
//! parties anciennes se rejouent à l'identique.
//!
//! - **Prix et entretien** : 80 % de la part ajoutée. Une aile qui donne
//!   +50 % de places coûte 40 % du prix de l'école et ajoute 40 % de son
//!   entretien.
//! - **Garages** : ils ajoutent des véhicules, et le débit par jour suit au
//!   prorata de la flotte (deux ambulances de plus sur quatre : +50 % de
//!   patients).
//! - **Démolition** : une part du prix payé est rendue selon l'âge du module
//!   ([`refund_permille`]).
//! - **Extensions** (cimetière, décharge, champ solaire, prison) : le module
//!   agrandit la parcelle par une seconde emprise accolée au fond, sinon sur
//!   un côté ([`ServiceModule::extension_cells`]), avec les refus et la mise
//!   à plat de la pose d'un service.

use crate::service::{Plot, Service, ServiceKind};
use crate::time::Tick;

/// Modules qu'un service peut porter au plus.
pub const MAX_MODULES: usize = 4;
/// Prix et entretien d'un module, en millièmes de la part qu'il ajoute.
const PRICE_OF_GAIN_PERMILLE: u64 = 800;
/// Part d'une hélistation (prix et entretien), en millièmes du service.
const HELIPAD_SHARE_PERMILLE: u64 = 300;
/// Mois de jeu dans une année, pour le remboursement.
const MONTHS_PER_YEAR: u64 = 12;

/// Module de service.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ServiceModule {
    /// Aile de classes (école primaire, lycée) : places +50 %.
    ClassroomWing,
    /// Bâtiment d'enseignement (collège, université) : places +40 %.
    TeachingBuilding,
    /// Aile de consultations (dispensaire) : patients +50 %.
    ConsultationWing,
    /// Aile d'hospitalisation (hôpital) : patients +50 %.
    WardWing,
    /// Garage d'ambulances (dispensaire +2, hôpital +5).
    AmbulanceGarage,
    /// Four supplémentaire (crématorium) : défunts +50 %.
    CremationFurnace,
    /// Travée de garage (petite caserne +1 camion, caserne +2).
    FireBay,
    /// Garage de patrouille (commissariat +2 voitures, hôtel de police +5).
    PatrolGarage,
    /// Bloc de cellules (commissariat) : détention +50 %.
    CellBlock,
    /// Garage de bennes (décharge +2, incinérateur +4, recyclage +2).
    GarbageGarage,
    /// Pompe supplémentaire (station de pompage, puits) : débit +50 %.
    ExtraPump,
    /// Bassin supplémentaire (station d'épuration) : traitement +50 %.
    SettlingBasin,
    /// Seconde cuve (château d'eau) : débit +50 %.
    SecondTank,
    /// Rangée de conteneurs (batteries) : stockage et puissance +50 %.
    ContainerRow,
    /// Filtres (centrales à charbon et à gaz) : pollution de l'air −30 %.
    Filters,
    /// Remise supplémentaire (dépôts de bus, de taxis, de trams) : flotte +50 %.
    DepotHall,
    /// Garage d'engins (entretien des routes) : mètres réparés +50 %.
    MachineGarage,
    /// Nouveau carré (cimetière, extension) : tombes +100 %.
    NewSection,
    /// Nouvelle alvéole (décharge, extension) : contenance +100 %.
    NewCell,
    /// Champ supplémentaire (champ solaire, extension) : production +50 %.
    ExtraField,
    /// Aile de détention (prison, extension) : détention +50 %.
    DetentionWing,
    /// Hélistation (commissariat, hôtel de police, caserne ; règles 41) :
    /// un hélicoptère.
    Helipad,
}

/// Ce qu'un module change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gain {
    /// Places d'élèves, en millièmes de plus.
    Places(u64),
    /// Patients par jour, en millièmes de plus.
    Patients(u64),
    /// Défunts par jour, en millièmes de plus.
    Bodies(u64),
    /// Places de détention, en millièmes de plus.
    Jail(u64),
    /// Ambulances de plus (les patients suivent).
    Ambulances(u32),
    /// Camions de pompiers de plus.
    FireTrucks(u32),
    /// Voitures de patrouille de plus (les affaires suivent).
    PatrolCars(u32),
    /// Bennes de plus (le ramassage suit).
    GarbageTrucks(u32),
    /// Débit d'eau ou traitement des eaux usées, en millièmes de plus.
    Flow(u64),
    /// Stockage et puissance des batteries, en millièmes de plus.
    Storage(u64),
    /// Pollution de l'air retenue, en millièmes.
    Filters(u64),
    /// Véhicules logés par un dépôt, en millièmes de plus.
    Fleet(u64),
    /// Mètres de route réparés par jour, en millièmes de plus.
    Repair(u64),
    /// Tombes, en millièmes de plus.
    Graves(u64),
    /// Contenance d'une décharge, en millièmes de plus.
    Room(u64),
    /// Production d'une centrale, en millièmes de plus.
    Output(u64),
    /// Hélicoptères de plus.
    Helicopters(u32),
}

impl ServiceModule {
    pub const ALL: [Self; 22] = [
        Self::ClassroomWing,
        Self::TeachingBuilding,
        Self::ConsultationWing,
        Self::WardWing,
        Self::AmbulanceGarage,
        Self::CremationFurnace,
        Self::FireBay,
        Self::PatrolGarage,
        Self::CellBlock,
        Self::GarbageGarage,
        Self::ExtraPump,
        Self::SettlingBasin,
        Self::SecondTank,
        Self::ContainerRow,
        Self::Filters,
        Self::DepotHall,
        Self::MachineGarage,
        Self::NewSection,
        Self::NewCell,
        Self::ExtraField,
        Self::DetentionWing,
        Self::Helipad,
    ];

    /// Nom stable (sauvegardes).
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::ClassroomWing => "classroom_wing",
            Self::TeachingBuilding => "teaching_building",
            Self::ConsultationWing => "consultation_wing",
            Self::WardWing => "ward_wing",
            Self::AmbulanceGarage => "ambulance_garage",
            Self::CremationFurnace => "cremation_furnace",
            Self::FireBay => "fire_bay",
            Self::PatrolGarage => "patrol_garage",
            Self::CellBlock => "cell_block",
            Self::GarbageGarage => "garbage_garage",
            Self::ExtraPump => "extra_pump",
            Self::SettlingBasin => "settling_basin",
            Self::SecondTank => "second_tank",
            Self::ContainerRow => "container_row",
            Self::Filters => "filters",
            Self::DepotHall => "depot_hall",
            Self::MachineGarage => "machine_garage",
            Self::NewSection => "new_section",
            Self::NewCell => "new_cell",
            Self::ExtraField => "extra_field",
            Self::DetentionWing => "detention_wing",
            Self::Helipad => "helipad",
        }
    }

    #[must_use]
    pub fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.slug() == slug)
    }

    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::ClassroomWing => "module-classroom-wing",
            Self::TeachingBuilding => "module-teaching-building",
            Self::ConsultationWing => "module-consultation-wing",
            Self::WardWing => "module-ward-wing",
            Self::AmbulanceGarage => "module-ambulance-garage",
            Self::CremationFurnace => "module-cremation-furnace",
            Self::FireBay => "module-fire-bay",
            Self::PatrolGarage => "module-patrol-garage",
            Self::CellBlock => "module-cell-block",
            Self::GarbageGarage => "module-garbage-garage",
            Self::ExtraPump => "module-extra-pump",
            Self::SettlingBasin => "module-settling-basin",
            Self::SecondTank => "module-second-tank",
            Self::ContainerRow => "module-container-row",
            Self::Filters => "module-filters",
            Self::DepotHall => "module-depot-hall",
            Self::MachineGarage => "module-machine-garage",
            Self::NewSection => "module-new-section",
            Self::NewCell => "module-new-cell",
            Self::ExtraField => "module-extra-field",
            Self::DetentionWing => "module-detention-wing",
            Self::Helipad => "module-helipad",
        }
    }

    /// Premières règles où le module s'achète.
    #[must_use]
    pub const fn rules(self) -> u32 {
        match self {
            Self::ExtraPump | Self::SettlingBasin | Self::SecondTank | Self::ContainerRow | Self::Filters | Self::DepotHall | Self::MachineGarage => {
                crate::world::NETWORK_MODULE_RULES
            }
            Self::NewSection | Self::NewCell | Self::ExtraField | Self::DetentionWing => crate::world::EXTENSION_RULES,
            Self::Helipad => crate::world::HELICOPTER_RULES,
            _ => crate::world::MODULE_RULES,
        }
    }

    /// Le module agrandit-il la parcelle ?
    #[must_use]
    pub const fn is_extension(self) -> bool {
        matches!(self, Self::NewSection | Self::NewCell | Self::ExtraField | Self::DetentionWing)
    }

    /// Emprise d'une extension sur ce genre, en cases (le long de la rue,
    /// en profondeur), quand elle est accolée au fond : sa surface suit la
    /// part ajoutée (+100 % : la parcelle entière ; +50 % : sa moitié). Sur
    /// un côté, les deux nombres s'échangent leur rôle : toute la profondeur
    /// du service, une part de sa largeur. `None` : pas une extension.
    #[must_use]
    pub const fn extension_cells(self, kind: ServiceKind) -> Option<(i32, i32)> {
        if !self.is_extension() || !self.fits(kind) {
            return None;
        }
        let (w, d) = kind.cells();
        let half = self.share_permille(kind) < 1_000;
        Some((w, if half { (d + 1) / 2 } else { d }))
    }

    /// Ce que le module apporte à un service de ce genre (`None` : il ne
    /// s'y pose pas).
    #[must_use]
    pub const fn gain(self, kind: ServiceKind) -> Option<Gain> {
        use ServiceKind as K;
        Some(match (self, kind) {
            (Self::ClassroomWing, K::ElementarySchool | K::HighSchool) => Gain::Places(500),
            (Self::TeachingBuilding, K::College | K::University) => Gain::Places(400),
            (Self::ConsultationWing, K::MedicalClinic) | (Self::WardWing, K::Hospital) => Gain::Patients(500),
            (Self::AmbulanceGarage, K::MedicalClinic) => Gain::Ambulances(2),
            (Self::AmbulanceGarage, K::Hospital) => Gain::Ambulances(5),
            (Self::CremationFurnace, K::Crematorium) => Gain::Bodies(500),
            (Self::FireBay, K::FireHouse) => Gain::FireTrucks(1),
            (Self::FireBay, K::FireStation) => Gain::FireTrucks(2),
            (Self::PatrolGarage, K::PoliceStation) => Gain::PatrolCars(2),
            (Self::PatrolGarage, K::PoliceHeadquarters) => Gain::PatrolCars(5),
            (Self::CellBlock, K::PoliceStation) => Gain::Jail(500),
            (Self::GarbageGarage, K::Landfill | K::RecyclingCenter) => Gain::GarbageTrucks(2),
            (Self::GarbageGarage, K::IncinerationPlant) => Gain::GarbageTrucks(4),
            (Self::ExtraPump, K::GroundwaterPump | K::WaterPumpingStation) | (Self::SettlingBasin, K::WastewaterPlant) | (Self::SecondTank, K::WaterTower) => {
                Gain::Flow(500)
            }
            (Self::ContainerRow, K::BatteryStorage) => Gain::Storage(500),
            (Self::Filters, K::SmallCoalPlant | K::CoalPlant | K::GasPlant) => Gain::Filters(300),
            (Self::DepotHall, K::BusDepot | K::TaxiDepot | K::TramDepot) => Gain::Fleet(500),
            (Self::MachineGarage, K::RoadMaintenance) => Gain::Repair(500),
            (Self::NewSection, K::Cemetery) => Gain::Graves(1_000),
            (Self::NewCell, K::Landfill) => Gain::Room(1_000),
            (Self::ExtraField, K::SolarStation) => Gain::Output(500),
            (Self::DetentionWing, K::Prison) => Gain::Jail(500),
            (Self::Helipad, K::PoliceStation | K::PoliceHeadquarters | K::FireStation) => Gain::Helicopters(1),
            _ => return None,
        })
    }

    /// Palier qui débloque le module : deux après son service.
    #[must_use]
    pub const fn milestone(self, kind: ServiceKind) -> u8 {
        let m = kind.milestone() + 2;
        let last = (crate::progression::MILESTONES - 1) as u8;
        if m > last { last } else { m }
    }

    /// Le module se pose-t-il sur ce genre de service ?
    #[must_use]
    pub const fn fits(self, kind: ServiceKind) -> bool {
        self.gain(kind).is_some()
    }

    /// Modules possibles d'un genre, dans l'ordre de [`Self::ALL`].
    pub fn for_kind(kind: ServiceKind) -> impl Iterator<Item = Self> {
        Self::ALL.into_iter().filter(move |m| m.fits(kind))
    }

    /// Part ajoutée au service, en millièmes : base du prix et de
    /// l'entretien.
    #[must_use]
    pub const fn share_permille(self, kind: ServiceKind) -> u64 {
        match self.gain(kind) {
            Some(
                Gain::Places(p)
                | Gain::Patients(p)
                | Gain::Bodies(p)
                | Gain::Jail(p)
                | Gain::Flow(p)
                | Gain::Storage(p)
                | Gain::Filters(p)
                | Gain::Fleet(p)
                | Gain::Repair(p)
                | Gain::Graves(p)
                | Gain::Room(p)
                | Gain::Output(p),
            ) => p,
            Some(Gain::Ambulances(n)) => ratio(n, kind.ambulances()),
            Some(Gain::FireTrucks(n)) => ratio(n, kind.fire_trucks()),
            Some(Gain::PatrolCars(n)) => ratio(n, kind.patrol_cars()),
            Some(Gain::GarbageTrucks(n)) => ratio(n, kind.garbage_trucks()),
            // Un appareil et sa plate-forme : 30 % du service.
            Some(Gain::Helicopters(_)) => HELIPAD_SHARE_PERMILLE,
            None => 0,
        }
    }

    /// Prix du module sur un service de ce genre (centimes).
    #[must_use]
    pub const fn cost_cents(self, kind: ServiceKind) -> i64 {
        scale(kind.cost_cents(), self.share_permille(kind) * PRICE_OF_GAIN_PERMILLE / 1_000)
    }
}

/// Part de `added` véhicules sur une flotte de `base`, en millièmes.
const fn ratio(added: u32, base: u32) -> u64 {
    if base == 0 { 0 } else { added as u64 * 1_000 / base as u64 }
}

/// `value` × `permille` / 1000, arrondi vers zéro.
const fn scale(value: i64, permille: u64) -> i64 {
    value.saturating_mul(permille as i64) / 1_000
}

/// Part du prix rendue à la démolition d'un module (millièmes), selon son
/// âge : 90 % dans le mois de sa construction, 70 % dans l'année, puis dix
/// points de moins par année entière de plus.
#[must_use]
pub const fn refund_permille(age_ticks: u64, ticks_per_month: u64) -> u64 {
    let year = ticks_per_month * MONTHS_PER_YEAR;
    if age_ticks < ticks_per_month {
        900
    } else if age_ticks < year {
        700
    } else {
        700u64.saturating_sub(100 * (age_ticks / year))
    }
}

/// Un module construit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuiltModule {
    pub module: ServiceModule,
    /// Tick de la construction.
    pub built: Tick,
    /// Prix payé (centimes) : base du remboursement.
    pub paid_cents: i64,
    /// Emprise ajoutée par une extension (`None` pour un aménagement).
    pub plot: Option<Plot>,
}

/// Modules construits d'un service (liste fixe, copiable).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modules([Option<BuiltModule>; MAX_MODULES]);

impl Modules {
    pub fn iter(&self) -> impl Iterator<Item = &BuiltModule> {
        self.0.iter().flatten()
    }

    #[must_use]
    pub fn get(&self, module: ServiceModule) -> Option<&BuiltModule> {
        self.iter().find(|b| b.module == module)
    }

    #[must_use]
    pub fn has(&self, module: ServiceModule) -> bool {
        self.get(module).is_some()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.iter().next().is_none()
    }

    /// Ajoute un module ; faux s'il y est déjà ou si la liste est pleine.
    pub fn insert(&mut self, built: BuiltModule) -> bool {
        if self.has(built.module) {
            return false;
        }
        match self.0.iter_mut().find(|slot| slot.is_none()) {
            Some(slot) => {
                *slot = Some(built);
                true
            }
            None => false,
        }
    }

    /// Retire un module et le rend.
    pub fn remove(&mut self, module: ServiceModule) -> Option<BuiltModule> {
        self.0.iter_mut().find(|slot| slot.is_some_and(|b| b.module == module)).and_then(Option::take)
    }
}

impl Service {
    /// Emprises du service : sa parcelle, puis celles de ses extensions.
    pub fn plots(&self) -> impl Iterator<Item = Plot> + '_ {
        std::iter::once(self.plot).chain(self.modules.iter().filter_map(|b| b.plot))
    }

    /// Une de ses emprises contient-elle ce point (élargie de `margin`) ?
    #[must_use]
    pub fn covers(&self, p: crate::road::Point, margin: crate::fixed::Fixed) -> bool {
        self.plots().any(|plot| plot.contains(p, margin))
    }

    /// Une de ses emprises chevauche-t-elle ce rectangle ?
    #[must_use]
    pub fn overlaps(&self, other: &Plot) -> bool {
        self.plots().any(|plot| plot.overlaps(other))
    }

    /// Tombes du cimetière (0 pour un autre service).
    #[must_use]
    pub fn graves(&self) -> u64 {
        Self::grown(self.kind.graves(), self.added_permille(|_, g| if let Gain::Graves(p) = g { Some(p) } else { None }))
    }

    /// Contenance de la décharge (kg ; 0 pour un autre service).
    #[must_use]
    pub fn landfill_capacity_kg(&self) -> u64 {
        Self::grown(self.kind.landfill_capacity_kg(), self.added_permille(|_, g| if let Gain::Room(p) = g { Some(p) } else { None }))
    }

    /// Production maximale de la centrale (kW ; 0 pour un autre service).
    #[must_use]
    pub fn power_peak_kw(&self) -> u32 {
        Self::grown(u64::from(self.kind.power_peak_kw()), self.added_permille(|_, g| if let Gain::Output(p) = g { Some(p) } else { None })) as u32
    }

    /// Gains des modules construits sur ce service.
    fn gains(&self) -> impl Iterator<Item = (ServiceModule, Gain)> + '_ {
        self.modules.iter().filter_map(|b| b.module.gain(self.kind).map(|g| (b.module, g)))
    }

    /// Millièmes ajoutés à une grandeur par les modules retenus par `pick`.
    fn added_permille(&self, pick: impl Fn(ServiceModule, Gain) -> Option<u64>) -> u64 {
        self.gains().filter_map(|(m, g)| pick(m, g)).sum()
    }

    /// Entretien en plus des modules, pour un entretien de base de ce genre.
    /// Entretien que les modules ajoutent à un entretien de base (centimes) :
    /// dépôts de transport et d'entretien, comptés hors de leur famille.
    #[must_use]
    pub fn module_upkeep_cents(&self, base: i64) -> i64 {
        self.grown_upkeep(base) - base
    }

    /// Grandeur de base augmentée des millièmes `more`.
    const fn grown(base: u64, more: u64) -> u64 {
        base + base * more / 1_000
    }

    /// Débit d'eau de pointe (L par jour).
    #[must_use]
    pub fn water_peak_l(&self) -> u64 {
        Self::grown(self.kind.water_peak_l(), self.added_permille(|_, g| if let Gain::Flow(p) = g { Some(p) } else { None }))
    }

    /// Eaux usées traitées ou rejetées (L par jour).
    #[must_use]
    pub fn sewage_capacity_l(&self) -> u64 {
        Self::grown(self.kind.sewage_capacity_l(), self.added_permille(|_, g| if let Gain::Flow(p) = g { Some(p) } else { None }))
    }

    fn storage_permille(&self) -> u64 {
        self.added_permille(|_, g| if let Gain::Storage(p) = g { Some(p) } else { None })
    }

    /// Énergie que la batterie peut stocker (kWh).
    #[must_use]
    pub fn battery_capacity_kwh(&self) -> u64 {
        Self::grown(crate::transmission::BATTERY_KWH, self.storage_permille())
    }

    /// Puissance de charge et de décharge de la batterie (kW).
    #[must_use]
    pub fn battery_power_kw(&self) -> u64 {
        Self::grown(u64::from(crate::transmission::BATTERY_KW), self.storage_permille())
    }

    /// Émission dans l'air (millièmes à la source) et portée, filtres
    /// déduits.
    #[must_use]
    pub fn air_emission(&self) -> (u32, i32) {
        let (air, reach) = self.kind.air_emission();
        let kept = 1_000u64.saturating_sub(self.added_permille(|_, g| if let Gain::Filters(p) = g { Some(p) } else { None }));
        ((u64::from(air) * kept / 1_000) as u32, reach)
    }

    fn fleet(&self, base: u32) -> u32 {
        Self::grown(u64::from(base), self.added_permille(|_, g| if let Gain::Fleet(p) = g { Some(p) } else { None })) as u32
    }

    /// Bus logés (dépôt de bus, sinon 0).
    #[must_use]
    pub fn depot_buses(&self) -> u32 {
        if self.kind == ServiceKind::BusDepot { self.fleet(crate::transit::DEPOT_BUSES) } else { 0 }
    }

    /// Taxis logés (dépôt de taxis, sinon 0).
    #[must_use]
    pub fn depot_taxis(&self) -> u32 {
        if self.kind == ServiceKind::TaxiDepot { self.fleet(crate::transit::TAXIS_PER_DEPOT) } else { 0 }
    }

    /// Trams logés (dépôt de trams, sinon 0).
    #[must_use]
    pub fn depot_trams(&self) -> u32 {
        if self.kind == ServiceKind::TramDepot { self.fleet(crate::transit::TRAMS_PER_DEPOT) } else { 0 }
    }

    /// Mètres de route réparés par jour (dépôt d'entretien des routes).
    #[must_use]
    pub fn repair_m_per_day(&self) -> u64 {
        Self::grown(crate::wear::DEPOT_M_PER_DAY, self.added_permille(|_, g| if let Gain::Repair(p) = g { Some(p) } else { None }))
    }

    /// Entretien des installations électriques (centimes par mois).
    #[must_use]
    pub fn power_upkeep_cents(&self) -> i64 {
        self.grown_upkeep(self.kind.upkeep_cents())
    }

    /// Entretien d'un dépôt de transport ou d'entretien des routes, remise
    /// ou garage d'engins compris (centimes par mois ; 0 pour un autre
    /// service).
    #[must_use]
    pub fn depot_upkeep_cents(&self) -> i64 {
        let base = match self.kind {
            ServiceKind::BusDepot => crate::transit::DEPOT_UPKEEP_CENTS,
            ServiceKind::TaxiDepot => crate::transit::TAXI_DEPOT_UPKEEP_CENTS,
            ServiceKind::TramDepot => crate::transit::TRAM_DEPOT_UPKEEP_CENTS,
            ServiceKind::RoadMaintenance => crate::wear::DEPOT_UPKEEP_CENTS,
            _ => 0,
        };
        self.grown_upkeep(base)
    }

    /// Entretien de tout ce que porte le service, modules compris (fiche).
    #[must_use]
    pub fn total_upkeep_cents(&self) -> i64 {
        self.power_upkeep_cents()
            + self.water_upkeep_cents()
            + self.garbage_upkeep_cents()
            + self.health_upkeep_cents()
            + self.police_upkeep_cents()
            + self.fire_upkeep_cents()
            + self.education_upkeep_cents()
            + self.depot_upkeep_cents()
    }

    /// Entretien des installations d'eau (centimes par mois).
    #[must_use]
    pub fn water_upkeep_cents(&self) -> i64 {
        self.grown_upkeep(self.kind.water_upkeep_cents())
    }

    fn grown_upkeep(&self, base: i64) -> i64 {
        let share: u64 = self.modules.iter().map(|b| b.module.share_permille(self.kind)).sum();
        base + scale(base, share * PRICE_OF_GAIN_PERMILLE / 1_000)
    }

    /// Places d'élèves.
    #[must_use]
    pub fn school_places(&self) -> u32 {
        let base = self.kind.school_places();
        let more = self.added_permille(|_, g| if let Gain::Places(p) = g { Some(p) } else { None });
        base + (u64::from(base) * more / 1_000) as u32
    }

    /// Ambulances.
    #[must_use]
    pub fn ambulances(&self) -> u32 {
        self.kind.ambulances() + self.gains().map(|(_, g)| if let Gain::Ambulances(n) = g { n } else { 0 }).sum::<u32>()
    }

    /// Patients soignés au plus par jour : ailes, et flotte d'ambulances.
    #[must_use]
    pub fn patients_per_day(&self) -> u64 {
        let base = self.kind.patients_per_day();
        let more = self.added_permille(|m, g| match g {
            Gain::Patients(p) => Some(p),
            Gain::Ambulances(_) => Some(m.share_permille(self.kind)),
            _ => None,
        });
        base + base * more / 1_000
    }

    /// Défunts reçus au plus par jour.
    #[must_use]
    pub fn bodies_per_day(&self) -> u64 {
        let base = self.kind.bodies_per_day();
        base + base * self.added_permille(|_, g| if let Gain::Bodies(p) = g { Some(p) } else { None }) / 1_000
    }

    /// Camions de pompiers.
    #[must_use]
    pub fn fire_trucks(&self) -> u32 {
        self.kind.fire_trucks() + self.gains().map(|(_, g)| if let Gain::FireTrucks(n) = g { n } else { 0 }).sum::<u32>()
    }

    /// Hélicoptères (règles 41 : l'hôpital, la base des pompiers, les
    /// hélistations achetées).
    #[must_use]
    pub fn helicopters(&self) -> u32 {
        self.kind.helicopters() + self.gains().map(|(_, g)| if let Gain::Helicopters(n) = g { n } else { 0 }).sum::<u32>()
    }

    /// Voitures de patrouille.
    #[must_use]
    pub fn patrol_cars(&self) -> u32 {
        self.kind.patrol_cars() + self.gains().map(|(_, g)| if let Gain::PatrolCars(n) = g { n } else { 0 }).sum::<u32>()
    }

    /// Affaires traitées au plus par jour : la flotte de patrouille.
    #[must_use]
    pub fn cases_per_day(&self) -> u64 {
        let base = self.kind.cases_per_day();
        let more = self.added_permille(|m, g| if let Gain::PatrolCars(_) = g { Some(m.share_permille(self.kind)) } else { None });
        base + base * more / 1_000
    }

    /// Places de détention.
    #[must_use]
    pub fn jail_places(&self) -> u64 {
        let base = self.kind.jail_places();
        base + base * self.added_permille(|_, g| if let Gain::Jail(p) = g { Some(p) } else { None }) / 1_000
    }

    /// Bennes.
    #[must_use]
    pub fn garbage_trucks(&self) -> u32 {
        self.kind.garbage_trucks() + self.gains().map(|(_, g)| if let Gain::GarbageTrucks(n) = g { n } else { 0 }).sum::<u32>()
    }

    /// Ce que la flotte ramasse au plus (kg par jour).
    #[must_use]
    pub fn collect_kg_day(&self) -> u64 {
        u64::from(self.garbage_trucks()) * crate::garbage::TRUCK_KG_DAY
    }

    /// Entretien mensuel des écoles, modules compris (centimes).
    #[must_use]
    pub fn education_upkeep_cents(&self) -> i64 {
        self.grown_upkeep(self.kind.education_upkeep_cents())
    }

    /// Entretien mensuel de santé, modules compris (centimes).
    #[must_use]
    pub fn health_upkeep_cents(&self) -> i64 {
        self.grown_upkeep(self.kind.health_upkeep_cents())
    }

    /// Entretien mensuel de police, modules compris (centimes).
    #[must_use]
    pub fn police_upkeep_cents(&self) -> i64 {
        self.grown_upkeep(self.kind.police_upkeep_cents())
    }

    /// Entretien mensuel des casernes, modules compris (centimes).
    #[must_use]
    pub fn fire_upkeep_cents(&self) -> i64 {
        self.grown_upkeep(self.kind.fire_upkeep_cents())
    }

    /// Entretien mensuel des déchets, modules compris (centimes).
    #[must_use]
    pub fn garbage_upkeep_cents(&self) -> i64 {
        self.grown_upkeep(self.kind.garbage_upkeep_cents())
    }
}

/// Pourquoi un module est refusé.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModuleError {
    /// Pas encore dans ces règles (règles 38 et plus).
    Unavailable,
    /// Aucun service de ce numéro.
    NoService,
    /// Ce module ne se pose pas sur ce genre de service.
    NotForService,
    /// Déjà construit sur ce service.
    AlreadyBuilt,
    /// Pas construit sur ce service (démolition).
    NotBuilt,
    InsufficientFunds,
    /// Extension : ni le fond ni les côtés ne sont libres (route, bâtiment,
    /// autre service).
    NoRoom,
    /// Extension : hors du territoire ou de la carte.
    NotOwned,
    /// Extension : sur l'eau ou un barrage.
    Water,
    /// Extension : terrain trop pentu.
    TooSteep,
}

impl ModuleError {
    pub const ALL: [Self; 10] = [
        Self::Unavailable,
        Self::NoService,
        Self::NotForService,
        Self::AlreadyBuilt,
        Self::NotBuilt,
        Self::InsufficientFunds,
        Self::NoRoom,
        Self::NotOwned,
        Self::Water,
        Self::TooSteep,
    ];

    /// Refus d'une extension d'après celui de la pose d'un service.
    #[must_use]
    pub const fn of_ground(error: crate::service::ServiceError) -> Self {
        use crate::service::ServiceError as S;
        match error {
            S::NotOwned => Self::NotOwned,
            S::Water => Self::Water,
            S::TooSteep => Self::TooSteep,
            S::InsufficientFunds => Self::InsufficientFunds,
            _ => Self::NoRoom,
        }
    }

    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::Unavailable => "error-module-unavailable",
            Self::NoService => "error-module-no-service",
            Self::NotForService => "error-module-not-for-service",
            Self::AlreadyBuilt => "error-module-already-built",
            Self::NotBuilt => "error-module-not-built",
            Self::InsufficientFunds => "error-insufficient-funds",
            Self::NoRoom => "error-module-no-room",
            Self::NotOwned => crate::service::ServiceError::NotOwned.message_key(),
            Self::Water => crate::service::ServiceError::Water.message_key(),
            Self::TooSteep => crate::service::ServiceError::TooSteep.message_key(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixed::Fixed;
    use crate::road::Point;
    use crate::service::Plot;

    fn service(kind: ServiceKind) -> Service {
        let plot = Plot { center: Point::default(), front: Point::new(Fixed::ZERO, Fixed::ONE), half_width: Fixed::ONE, half_depth: Fixed::ONE };
        Service { id: 0, kind, plot, modules: Modules::default() }
    }

    fn with(kind: ServiceKind, modules: &[ServiceModule]) -> Service {
        let mut s = service(kind);
        for m in modules {
            assert!(s.modules.insert(BuiltModule { module: *m, built: Tick::ZERO, paid_cents: m.cost_cents(kind), plot: None }));
        }
        s
    }

    #[test]
    fn extensions_grow_their_figures_and_only_they_take_ground() {
        let landfill = with(ServiceKind::Landfill, &[ServiceModule::NewCell]);
        assert_eq!(landfill.landfill_capacity_kg(), ServiceKind::Landfill.landfill_capacity_kg() * 2);
        let prison = with(ServiceKind::Prison, &[ServiceModule::DetentionWing]);
        assert_eq!(prison.jail_places(), ServiceKind::Prison.jail_places() * 3 / 2);
        assert!(prison.police_upkeep_cents() > ServiceKind::Prison.police_upkeep_cents());
        for m in ServiceModule::ALL {
            let kinds = ServiceKind::ALL.iter().filter(|k| m.fits(**k)).count();
            assert!(kinds > 0, "{m:?} ne va nulle part");
            assert_eq!(m.rules() == crate::world::EXTENSION_RULES, m.is_extension(), "{m:?}");
            for kind in ServiceKind::ALL.iter().copied().filter(|k| m.fits(*k)) {
                assert_eq!(m.extension_cells(kind).is_some(), m.is_extension());
            }
        }
        // Surface suivant le gain : +100 % la parcelle entière, +50 % la moitié.
        assert_eq!(ServiceModule::NewSection.extension_cells(ServiceKind::Cemetery), Some(ServiceKind::Cemetery.cells()));
        assert_eq!(ServiceModule::ExtraField.extension_cells(ServiceKind::SolarStation), Some((8, 4)));
    }

    #[test]
    fn without_modules_a_service_keeps_its_kind_figures() {
        for kind in ServiceKind::ALL.iter().copied() {
            let s = service(kind);
            assert_eq!(s.school_places(), kind.school_places());
            assert_eq!(s.ambulances(), kind.ambulances());
            assert_eq!(s.patients_per_day(), kind.patients_per_day());
            assert_eq!(s.bodies_per_day(), kind.bodies_per_day());
            assert_eq!(s.fire_trucks(), kind.fire_trucks());
            assert_eq!(s.patrol_cars(), kind.patrol_cars());
            assert_eq!(s.graves(), kind.graves());
            assert_eq!(s.landfill_capacity_kg(), kind.landfill_capacity_kg());
            assert_eq!(s.power_peak_kw(), kind.power_peak_kw());
            assert_eq!(s.plots().count(), 1);
            assert_eq!(s.cases_per_day(), kind.cases_per_day());
            assert_eq!(s.jail_places(), kind.jail_places());
            assert_eq!(s.garbage_trucks(), kind.garbage_trucks());
            assert_eq!(s.collect_kg_day(), kind.collect_kg_day());
            assert_eq!(s.education_upkeep_cents(), kind.education_upkeep_cents());
            assert_eq!(s.health_upkeep_cents(), kind.health_upkeep_cents());
            assert_eq!(s.police_upkeep_cents(), kind.police_upkeep_cents());
            assert_eq!(s.fire_upkeep_cents(), kind.fire_upkeep_cents());
            assert_eq!(s.garbage_upkeep_cents(), kind.garbage_upkeep_cents());
            assert_eq!(s.water_peak_l(), kind.water_peak_l());
            assert_eq!(s.sewage_capacity_l(), kind.sewage_capacity_l());
            assert_eq!(s.air_emission(), kind.air_emission());
            assert_eq!(s.power_upkeep_cents(), kind.upkeep_cents());
            assert_eq!(s.water_upkeep_cents(), kind.water_upkeep_cents());
            assert_eq!(s.battery_capacity_kwh(), crate::transmission::BATTERY_KWH);
            assert_eq!(s.battery_power_kw(), u64::from(crate::transmission::BATTERY_KW));
            assert_eq!(s.repair_m_per_day(), crate::wear::DEPOT_M_PER_DAY);
            assert_eq!(s.module_upkeep_cents(250_000), 0);
            let fleet = |k: ServiceKind, n: u32| if kind == k { n } else { 0 };
            assert_eq!(s.depot_buses(), fleet(ServiceKind::BusDepot, crate::transit::DEPOT_BUSES));
            assert_eq!(s.depot_taxis(), fleet(ServiceKind::TaxiDepot, crate::transit::TAXIS_PER_DEPOT));
            assert_eq!(s.depot_trams(), fleet(ServiceKind::TramDepot, crate::transit::TRAMS_PER_DEPOT));
        }
    }

    #[test]
    fn network_modules_raise_flows_storage_fleets_and_cut_smoke() {
        use ServiceKind as K;
        use ServiceModule as M;
        let pump = with(K::GroundwaterPump, &[M::ExtraPump]);
        assert_eq!(pump.water_peak_l(), K::GroundwaterPump.water_peak_l() * 3 / 2);
        assert!(pump.water_upkeep_cents() > K::GroundwaterPump.water_upkeep_cents());
        let plant = with(K::WastewaterPlant, &[M::SettlingBasin]);
        assert_eq!(plant.sewage_capacity_l(), K::WastewaterPlant.sewage_capacity_l() * 3 / 2);
        let tower = with(K::WaterTower, &[M::SecondTank]);
        assert_eq!(tower.water_peak_l(), K::WaterTower.water_peak_l() * 3 / 2);
        let battery = with(K::BatteryStorage, &[M::ContainerRow]);
        assert_eq!((battery.battery_capacity_kwh(), battery.battery_power_kw()), (60_000, 15_000));
        assert!(battery.power_upkeep_cents() > K::BatteryStorage.upkeep_cents());
        let coal = with(K::CoalPlant, &[M::Filters]);
        assert_eq!(coal.air_emission(), (700, 8));
        let depots = [(K::BusDepot, 30), (K::TaxiDepot, 37), (K::TramDepot, 15)];
        for (kind, fleet) in depots {
            let d = with(kind, &[M::DepotHall]);
            assert_eq!(d.depot_buses() + d.depot_taxis() + d.depot_trams(), fleet, "{kind:?}");
            assert_eq!(d.module_upkeep_cents(250_000), 100_000);
        }
        assert_eq!(with(K::RoadMaintenance, &[M::MachineGarage]).repair_m_per_day(), 3_000);
        for m in [M::ExtraPump, M::SettlingBasin, M::SecondTank, M::ContainerRow, M::Filters, M::DepotHall, M::MachineGarage] {
            assert_eq!(m.rules(), crate::world::NETWORK_MODULE_RULES);
        }
        assert_eq!(M::ClassroomWing.rules(), crate::world::MODULE_RULES);
    }

    #[test]
    fn every_module_fits_a_service_and_no_service_overflows() {
        for m in ServiceModule::ALL {
            assert!(ServiceKind::ALL.iter().any(|k| m.fits(*k)), "{m:?} sans service");
            assert_eq!(ServiceModule::from_slug(m.slug()), Some(m));
        }
        for kind in ServiceKind::ALL.iter().copied() {
            let all: Vec<_> = ServiceModule::for_kind(kind).collect();
            assert!(all.len() <= MAX_MODULES, "{kind:?} : {} modules", all.len());
            // Chaque module a un effet réel et un prix.
            for m in &all {
                assert!(m.share_permille(kind) > 0 && m.cost_cents(kind) > 0, "{kind:?} {m:?}");
            }
        }
    }

    #[test]
    fn modules_raise_their_figures_and_upkeep() {
        let school = with(ServiceKind::ElementarySchool, &[ServiceModule::ClassroomWing]);
        assert_eq!(school.school_places(), 1_800);
        assert_eq!(ServiceModule::ClassroomWing.cost_cents(ServiceKind::ElementarySchool), 320_000);
        assert_eq!(school.education_upkeep_cents(), 150_000 + 60_000);
        // Deux ambulances de plus sur quatre : +50 % de patients.
        let clinic = with(ServiceKind::MedicalClinic, &[ServiceModule::AmbulanceGarage, ServiceModule::ConsultationWing]);
        assert_eq!(clinic.ambulances(), 6);
        assert_eq!(clinic.patients_per_day(), 200);
        let station = with(ServiceKind::PoliceStation, &[ServiceModule::PatrolGarage, ServiceModule::CellBlock]);
        assert_eq!((station.patrol_cars(), station.cases_per_day(), station.jail_places()), (6, 120, 90));
        let landfill = with(ServiceKind::Landfill, &[ServiceModule::GarbageGarage]);
        assert_eq!(landfill.collect_kg_day(), 80_000);
        assert_eq!(with(ServiceKind::FireStation, &[ServiceModule::FireBay]).fire_trucks(), 7);
    }

    #[test]
    fn a_service_holds_each_module_once() {
        let mut s = with(ServiceKind::Hospital, &[ServiceModule::WardWing]);
        let again = BuiltModule { module: ServiceModule::WardWing, built: Tick::ZERO, paid_cents: 0, plot: None };
        assert!(!s.modules.insert(again));
        assert!(s.modules.remove(ServiceModule::WardWing).is_some());
        assert!(s.modules.is_empty() && s.modules.remove(ServiceModule::WardWing).is_none());
    }

    #[test]
    fn modules_open_two_milestones_after_their_service() {
        let last = (crate::progression::MILESTONES - 1) as u8;
        for kind in ServiceKind::ALL.iter().copied() {
            for m in ServiceModule::for_kind(kind) {
                assert_eq!(m.milestone(kind), (kind.milestone() + 2).min(last));
            }
        }
    }

    #[test]
    fn refunds_shrink_with_age() {
        let month = 100;
        assert_eq!(refund_permille(0, month), 900);
        assert_eq!(refund_permille(99, month), 900);
        assert_eq!(refund_permille(100, month), 700);
        assert_eq!(refund_permille(1_199, month), 700);
        assert_eq!(refund_permille(1_200, month), 600);
        assert_eq!(refund_permille(2_400, month), 500);
        assert_eq!(refund_permille(1_200 * 7, month), 0);
        assert_eq!(refund_permille(1_200 * 30, month), 0);
    }
}

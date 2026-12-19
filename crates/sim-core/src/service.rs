//! Bâtiments de services posés par le joueur, le long d'une route.
//!
//! La simulation ne connaît d'un service que son genre et son emprise : la
//! façade borde le trottoir de la route la plus proche, la parcelle est mise à
//! plat à la pose. [`World::plan_service`] ne change rien : l'aperçu et la
//! commande partagent ce calcul. La couverture des services (élèves, malades,
//! courant…) viendra avec l'économie ; un service posé n'a pas encore d'effet.

use crate::fixed::Fixed;
use crate::history::HeightChange;
use crate::ids::TileId;
use crate::lots::{Lot, distance_to_chord};
use crate::road::{Point, RoadClass};
use crate::world::World;

/// Côté d'une case d'emprise (m).
pub const CELL_M: i32 = 8;
/// Distance d'accroche à une route, depuis le curseur (m).
const ROAD_REACH_M: i32 = 64;
/// Reculs essayés quand la route tourne devant la façade (m).
const SETBACKS_M: [i32; 5] = [0, 1, 2, 4, 6];
/// Jeu toléré entre une parcelle et l'emprise d'une route (25 cm) : les
/// cordes d'une rue courbe s'écartent un peu de son axe.
const ROAD_SLACK: Fixed = Fixed::from_raw(crate::fixed::ONE_RAW / 4);
/// Remblai ou déblai maximal sous la parcelle (cm).
const MAX_EARTHWORK_CM: i32 = 400;
/// Altitude minimale de la parcelle (cm).
const MIN_LEVEL_CM: i32 = 30;

macro_rules! services {
    ($($kind:ident, $slug:literal, $key:literal, $group:ident, $w:literal, $d:literal, $cost:literal;)*) => {
        /// Genre de service.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum ServiceKind {
            $($kind,)*
        }

        impl ServiceKind {
            pub const ALL: &'static [Self] = &[$(Self::$kind,)*];

            /// Nom stable (sauvegardes, modèles Blender).
            #[must_use]
            pub const fn slug(self) -> &'static str {
                match self { $(Self::$kind => $slug,)* }
            }

            #[must_use]
            pub const fn message_key(self) -> &'static str {
                match self { $(Self::$kind => $key,)* }
            }

            #[must_use]
            pub const fn group(self) -> ServiceGroup {
                match self { $(Self::$kind => ServiceGroup::$group,)* }
            }

            /// Emprise en cases : le long de la rue, puis en profondeur.
            #[must_use]
            pub const fn cells(self) -> (i32, i32) {
                match self { $(Self::$kind => ($w, $d),)* }
            }

            #[must_use]
            pub const fn cost_cents(self) -> i64 {
                match self { $(Self::$kind => $cost,)* }
            }
        }
    };
}

services! {
    ElementarySchool, "elementary_school", "service-elementary-school", Education, 6, 5, 800_000;
    HighSchool, "high_school", "service-high-school", Education, 8, 6, 1_600_000;
    College, "college", "service-college", Education, 8, 7, 2_400_000;
    University, "university", "service-university", Education, 12, 9, 6_000_000;
    MedicalClinic, "medical_clinic", "service-medical-clinic", Health, 4, 4, 700_000;
    Hospital, "hospital", "service-hospital", Health, 9, 7, 4_500_000;
    Cemetery, "cemetery", "service-cemetery", Health, 8, 7, 1_000_000;
    Crematorium, "crematorium", "service-crematorium", Health, 5, 4, 900_000;
    FireHouse, "fire_house", "service-fire-house", Fire, 3, 4, 600_000;
    FireStation, "fire_station", "service-fire-station", Fire, 6, 5, 1_800_000;
    FireHelicopterDepot, "fire_helicopter_depot", "service-fire-helicopter-depot", Fire, 6, 6, 3_500_000;
    FirewatchTower, "firewatch_tower", "service-firewatch-tower", Fire, 2, 2, 300_000;
    EmergencyShelter, "emergency_shelter", "service-emergency-shelter", Fire, 4, 4, 800_000;
    PoliceStation, "police_station", "service-police-station", Police, 4, 4, 800_000;
    PoliceHeadquarters, "police_headquarters", "service-police-headquarters", Police, 7, 6, 4_000_000;
    Prison, "prison", "service-prison", Police, 12, 9, 5_000_000;
    CityHall, "city_hall", "service-city-hall", Administration, 7, 6, 4_000_000;
    WelfareOffice, "welfare_office", "service-welfare-office", Administration, 4, 3, 1_200_000;
    CentralBank, "central_bank", "service-central-bank", Administration, 5, 5, 4_500_000;
    PostOffice, "post_office", "service-post-office", Communications, 4, 3, 500_000;
    PostSorting, "post_sorting", "service-post-sorting", Communications, 8, 6, 2_200_000;
    TelecomTower, "telecom_tower", "service-telecom-tower", Communications, 4, 4, 3_000_000;
    RadioMast, "radio_mast", "service-radio-mast", Communications, 2, 2, 600_000;
    SmallCoalPlant, "small_coal_plant", "service-small-coal-plant", Electricity, 7, 8, 2_500_000;
    CoalPlant, "coal_plant", "service-coal-plant", Electricity, 12, 9, 6_000_000;
    GasPlant, "gas_plant", "service-gas-plant", Electricity, 9, 7, 5_000_000;
    NuclearPlant, "nuclear_plant", "service-nuclear-plant", Electricity, 14, 12, 20_000_000;
    GeothermalPlant, "geothermal_plant", "service-geothermal-plant", Electricity, 7, 6, 4_500_000;
    SolarStation, "solar_station", "service-solar-station", Electricity, 8, 8, 3_000_000;
    WindTurbine, "wind_turbine", "service-wind-turbine", Electricity, 2, 2, 800_000;
    TransformerStation, "transformer_station", "service-transformer-station", Electricity, 4, 3, 600_000;
    BatteryStorage, "battery_storage", "service-battery-storage", Electricity, 4, 3, 1_500_000;
    WaterTower, "water_tower", "service-water-tower", Water, 2, 2, 500_000;
    GroundwaterPump, "groundwater_pump", "service-groundwater-pump", Water, 3, 3, 500_000;
    WaterPumpingStation, "water_pumping_station", "service-water-pumping-station", Water, 4, 3, 800_000;
    WastewaterPlant, "wastewater_plant", "service-wastewater-plant", Water, 9, 7, 3_000_000;
    SewageOutlet, "sewage_outlet", "service-sewage-outlet", Water, 3, 2, 400_000;
    Landfill, "landfill", "service-landfill", Garbage, 8, 8, 1_200_000;
    IncinerationPlant, "incineration_plant", "service-incineration-plant", Garbage, 8, 7, 4_500_000;
    RecyclingCenter, "recycling_center", "service-recycling-center", Garbage, 8, 6, 2_500_000;
    BusDepot, "bus_depot", "service-bus-depot", Transport, 7, 6, 1_800_000;
    BusStation, "bus_station", "service-bus-station", Transport, 6, 5, 1_200_000;
    TaxiDepot, "taxi_depot", "service-taxi-depot", Transport, 4, 4, 800_000;
    TramDepot, "tram_depot", "service-tram-depot", Transport, 8, 7, 3_000_000;
    SubwayStation, "subway_station", "service-subway-station", Transport, 3, 2, 1_500_000;
    TrainStation, "train_station", "service-train-station", Transport, 10, 5, 4_500_000;
    ParkingHall, "parking_hall", "service-parking-hall", Roads, 5, 4, 1_200_000;
    AutomatedParking, "automated_parking", "service-automated-parking", Roads, 2, 3, 1_000_000;
    RoadMaintenance, "road_maintenance", "service-road-maintenance", Roads, 5, 4, 1_000_000;
    ParkMaintenance, "park_maintenance", "service-park-maintenance", Parks, 4, 4, 700_000;
    SmallPark, "small_park", "service-small-park", Parks, 3, 3, 200_000;
    CityPark, "city_park", "service-city-park", Parks, 6, 6, 700_000;
    Playground, "playground", "service-playground", Parks, 3, 3, 200_000;
    DogPark, "dog_park", "service-dog-park", Parks, 4, 3, 200_000;
    SkatePark, "skate_park", "service-skate-park", Parks, 4, 3, 300_000;
    SportsPark, "sports_park", "service-sports-park", Parks, 8, 7, 1_400_000;
    FerryPort, "ferry_port", "service-ferry-port", Transport, 8, 5, 3_500_000;
    Marina, "marina", "service-marina", Parks, 6, 4, 1_400_000;
    Airfield, "airfield", "service-airfield", Transport, 40, 12, 2_500_000;
    RegionalAirport, "regional_airport", "service-regional-airport", Transport, 72, 20, 9_000_000;
    InternationalAirport, "international_airport", "service-international-airport", Transport, 110, 40, 25_000_000;
    CargoStation, "cargo_station", "service-cargo-station", Transport, 14, 6, 5_500_000;
    CargoPort, "cargo_port", "service-cargo-port", Transport, 12, 6, 12_000_000;
    AirCargoTerminal, "air_cargo_terminal", "service-air-cargo-terminal", Transport, 14, 7, 4_500_000;
}

impl ServiceKind {
    /// Port de voyageurs ou marina : au bord de l'eau navigable (règles 20
    /// et plus).
    #[must_use]
    pub const fn on_water(self) -> bool {
        matches!(self, Self::FerryPort | Self::Marina | Self::CargoPort)
    }

    /// Terminal de fret (règles 22 et plus).
    #[must_use]
    pub const fn is_freight(self) -> bool {
        matches!(self, Self::CargoStation | Self::CargoPort | Self::AirCargoTerminal)
    }

    /// Aérodrome ou aéroport (règles 21 et plus).
    #[must_use]
    pub const fn is_airport(self) -> bool {
        matches!(self, Self::Airfield | Self::RegionalAirport | Self::InternationalAirport)
    }

    #[must_use]
    pub fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|k| k.slug() == slug)
    }
}

/// Famille de services (un onglet du menu).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ServiceGroup {
    Education,
    Health,
    Fire,
    Police,
    Administration,
    Communications,
    Electricity,
    Water,
    Garbage,
    Transport,
    Roads,
    Parks,
}

impl ServiceGroup {
    pub const ALL: [Self; 12] = [
        Self::Education,
        Self::Health,
        Self::Fire,
        Self::Police,
        Self::Administration,
        Self::Communications,
        Self::Electricity,
        Self::Water,
        Self::Garbage,
        Self::Transport,
        Self::Roads,
        Self::Parks,
    ];

    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::Education => "service-group-education",
            Self::Health => "service-group-health",
            Self::Fire => "service-group-fire",
            Self::Police => "service-group-police",
            Self::Administration => "service-group-administration",
            Self::Communications => "service-group-communications",
            Self::Electricity => "service-group-electricity",
            Self::Water => "service-group-water",
            Self::Garbage => "service-group-garbage",
            Self::Transport => "service-group-transport",
            Self::Roads => "service-group-roads",
            Self::Parks => "service-group-parks",
        }
    }
}

/// Pourquoi un service est refusé.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceError {
    /// Aucune route à portée (les autoroutes ne desservent rien).
    NoRoad,
    /// Hors du territoire ou de la carte.
    NotOwned,
    /// Une route, un bâtiment ou un autre service occupe la place.
    Blocked,
    /// Sur l'eau ou un barrage.
    Water,
    TooSteep,
    InsufficientFunds,
    /// Une route passerait sur un service.
    UnderRoad,
    /// Station de pompage ou sortie d'égout loin de l'eau (règles 5 et plus).
    NoShore,
    /// Pas encore dans ces règles (port et marina : règles 20 et plus ;
    /// aéroports : règles 21 et plus ; fret : règles 22 et plus).
    Unavailable,
    /// Port ou marina sans eau navigable derrière lui.
    NoDock,
}

impl ServiceError {
    pub const ALL: [Self; 10] = [
        Self::NoRoad,
        Self::NotOwned,
        Self::Blocked,
        Self::Water,
        Self::TooSteep,
        Self::InsufficientFunds,
        Self::UnderRoad,
        Self::NoShore,
        Self::Unavailable,
        Self::NoDock,
    ];

    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::NoRoad => "error-service-no-road",
            Self::NotOwned => "error-land-not-owned",
            Self::Blocked => "error-service-blocked",
            Self::Water => "error-service-water",
            Self::TooSteep => "error-service-too-steep",
            Self::InsufficientFunds => "error-insufficient-funds",
            Self::UnderRoad => "error-service-under-road",
            Self::NoShore => "error-service-no-shore",
            Self::Unavailable => "error-service-unavailable",
            Self::NoDock => "error-service-no-dock",
        }
    }
}

/// Rectangle orienté : `front` (unitaire) va vers la rue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plot {
    pub center: Point,
    pub front: Point,
    pub half_width: Fixed,
    pub half_depth: Fixed,
}

impl Plot {
    #[must_use]
    pub fn right(&self) -> Point {
        Point::new(-self.front.y, self.front.x)
    }

    /// Point à `r` mètres à droite et `f` mètres devant le centre.
    #[must_use]
    pub fn at(&self, r: Fixed, f: Fixed) -> Point {
        let right = self.right();
        Point::new(self.center.x + right.x.mul(r) + self.front.x.mul(f), self.center.y + right.y.mul(r) + self.front.y.mul(f))
    }

    /// Coordonnées (droite, avant) d'un point.
    fn local(&self, p: Point) -> (Fixed, Fixed) {
        let (right, d) = (self.right(), Point::new(p.x - self.center.x, p.y - self.center.y));
        (d.x.mul(right.x) + d.y.mul(right.y), d.x.mul(self.front.x) + d.y.mul(self.front.y))
    }

    /// Le point est-il dans le rectangle élargi de `margin` ?
    #[must_use]
    pub fn contains(&self, p: Point, margin: Fixed) -> bool {
        // Hors du cercle circonscrit : inutile de projeter.
        let reach = self.half_width + self.half_depth + margin;
        if (p.x - self.center.x).abs() > reach || (p.y - self.center.y).abs() > reach {
            return false;
        }
        let (r, f) = self.local(p);
        r.abs() <= self.half_width + margin && f.abs() <= self.half_depth + margin
    }

    #[must_use]
    pub fn corners(&self) -> [Point; 4] {
        let (w, d) = (self.half_width, self.half_depth);
        [self.at(-w, d), self.at(w, d), self.at(w, -d), self.at(-w, -d)]
    }

    /// Les deux rectangles se chevauchent-ils (un contact ne compte pas) ?
    #[must_use]
    pub fn overlaps(&self, other: &Self) -> bool {
        let slack = Fixed::from_ratio(1, 4);
        let reach = self.half_width + self.half_depth + other.half_width + other.half_depth;
        if (self.center.x - other.center.x).abs() > reach || (self.center.y - other.center.y).abs() > reach {
            return false;
        }
        // Axes séparateurs : ceux des deux rectangles.
        let apart = |a: &Self, b: &Self| {
            let corners = b.corners().map(|c| a.local(c));
            let outside = |v: &dyn Fn(&(Fixed, Fixed)) -> Fixed, half: Fixed| {
                corners.iter().all(|c| v(c) >= half - slack) || corners.iter().all(|c| v(c) <= slack - half)
            };
            outside(&|c| c.0, a.half_width) || outside(&|c| c.1, a.half_depth)
        };
        !apart(self, other) && !apart(other, self)
    }

    /// Points d'une grille de 4 m au plus, bords compris.
    fn grid(&self) -> impl Iterator<Item = Point> + '_ {
        let steps = |half: Fixed| (half.ceil_to_int() / 2).max(1);
        let (nx, ny) = (steps(self.half_width), steps(self.half_depth));
        (0..=ny).flat_map(move |j| {
            (0..=nx).map(move |i| {
                let along = |half: Fixed, k: i32, n: i32| half.mul(Fixed::from_ratio(2 * k - n, n));
                self.at(along(self.half_width, i, nx), along(self.half_depth, j, ny))
            })
        })
    }
}

/// Un service construit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Service {
    pub id: u32,
    pub kind: ServiceKind,
    pub plot: Plot,
    /// Modules construits (règles 38 et plus, voir [`crate::module`]).
    pub modules: crate::module::Modules,
}

/// Ce que donnerait une pose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServicePlan {
    pub kind: ServiceKind,
    pub plot: Plot,
    /// Mise à plat de la parcelle.
    pub changes: Vec<HeightChange>,
    pub cost_cents: i64,
}

/// Refus d'une pose, avec l'emprise visée si une route est à portée.
pub type ServiceRefusal = (ServiceError, Option<Plot>);

/// Ce qui gêne une extension au fond de son service : routes et bâtiments
/// à démolir pour l'y poser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Obstacles {
    /// Emprise visée, au fond.
    pub plot: Plot,
    pub roads: Vec<crate::ids::SegmentId>,
    /// Tuiles des bâtiments.
    pub buildings: Vec<TileId>,
}

/// Places possibles d'une extension, dans l'ordre d'essai : au fond, à
/// gauche, à droite ; `None` si le module n'en est pas une.
fn extension_places(service: &Service, module: crate::module::ServiceModule) -> Option<[Plot; 3]> {
    let (w, d) = module.extension_cells(service.kind)?;
    let p = service.plot;
    let half = |cells: i32| Fixed::from_ratio(cells * CELL_M, 2);
    let back = Plot { center: p.at(Fixed::ZERO, -(p.half_depth + half(d))), half_depth: half(d), ..p };
    // Sur un côté : toute la profondeur, la même surface.
    let side_w = half(w * d / service.kind.cells().1.max(1));
    let side = |sign: i32| Plot { center: p.at(Fixed::from_int(sign).mul(p.half_width + side_w), Fixed::ZERO), half_width: side_w, ..p };
    Some([back, side(-1), side(1)])
}

impl World {
    /// Service sous un point.
    #[must_use]
    pub fn service_at(&self, p: Point) -> Option<&Service> {
        self.services().iter().find(|s| s.covers(p, Fixed::ZERO))
    }

    /// Une route d'emprise `reach` passant par ces points couvrirait-elle un
    /// service ?
    #[must_use]
    pub fn service_in_the_way(&self, points: &[Point], reach: Fixed) -> bool {
        // Même tolérance d'arrondi qu'à la pose (`plot_clear_of_roads`) ;
        // les règles 1 toléraient 1 m.
        let margin = reach - if self.rules() < 2 { Fixed::ONE } else { ROAD_SLACK };
        self.services().iter().any(|s| points.iter().any(|p| s.covers(*p, margin)))
    }

    /// Extensions (service, module) qu'une route d'emprise `reach` passant
    /// par ces points couvrirait, quand elle ne touche aucune parcelle
    /// d'origine : la route se fera si on les démolit (lot A5c).
    #[must_use]
    pub fn extensions_in_the_way(&self, points: &[Point], reach: Fixed) -> Vec<(u32, crate::module::ServiceModule)> {
        let margin = reach - if self.rules() < 2 { Fixed::ONE } else { ROAD_SLACK };
        if self.services().iter().any(|s| points.iter().any(|p| s.plot.contains(*p, margin))) {
            return Vec::new();
        }
        let mut hit = Vec::new();
        for s in self.services() {
            for b in s.modules.iter() {
                if b.plot.is_some_and(|plot| points.iter().any(|p| plot.contains(*p, margin))) {
                    hit.push((s.id, b.module));
                }
            }
        }
        hit
    }

    /// Cette parcelle à bâtir mord-elle sur un service ?
    pub(crate) fn lot_under_service(&self, lot: &Lot) -> bool {
        let plot = lot.plot();
        self.services().iter().any(|s| s.overlaps(&plot))
    }

    /// Emprise d'un service posé au curseur : façade au bord de la route la
    /// plus proche, du côté du curseur.
    fn service_plot(&self, kind: ServiceKind, cursor: Point, setback: Fixed) -> Option<Plot> {
        // Une autoroute ne dessert rien : la rue derrière elle compte (les
        // règles 1 renonçaient si l'autoroute était la plus proche).
        let reach = Fixed::from_int(ROAD_REACH_M);
        let found = if self.rules() < 2 {
            self.roads().nearest_on_road(cursor, reach)
        } else {
            self.roads().nearest_on_road_where(cursor, reach, |s| s.spec.class != RoadClass::Highway)
        };
        let (segment, t, _) = found?;
        let seg = self.roads().segment(segment)?;
        if seg.spec.class == RoadClass::Highway {
            return None;
        }
        let (p, d) = (seg.curve.eval(t), seg.curve.derivative(t));
        let length = d.distance(Point::default());
        if length.is_zero() {
            return None;
        }
        let dir = Point::new(d.x.div(length), d.y.div(length));
        let normal = Point::new(-dir.y, dir.x);
        let side = (cursor.x - p.x).mul(normal.x) + (cursor.y - p.y).mul(normal.y);
        let away = if side < Fixed::ZERO { Point::new(-normal.x, -normal.y) } else { normal };
        let (w, d) = kind.cells();
        let (half_width, half_depth) = (Fixed::from_ratio(w * CELL_M, 2), Fixed::from_ratio(d * CELL_M, 2));
        let offset = seg.spec.reach_m() + Fixed::from_ratio(1, 20) + setback + half_depth;
        let center = Point::new(p.x + away.x.mul(offset), p.y + away.y.mul(offset));
        Some(Plot { center, front: Point::new(-away.x, -away.y), half_width, half_depth })
    }

    /// L'emprise est-elle dégagée de toutes les routes ?
    fn plot_clear_of_roads(&self, plot: &Plot) -> bool {
        let reach = plot.half_width + plot.half_depth;
        let points: Vec<Point> = plot.grid().collect();
        let mut line = Vec::new();
        self.roads().segments().all(|(_, seg)| {
            let gap = seg.spec.reach_m() - ROAD_SLACK;
            seg.curve.sample_into(seg.curve.suggested_steps().max(2), &mut line);
            line.windows(2).all(|w| distance_to_chord(plot.center, w[0], w[1]) > reach + gap || points.iter().all(|p| distance_to_chord(*p, w[0], w[1]) >= gap))
        })
    }

    /// Ce que donnerait un service posé au curseur, sans le construire.
    ///
    /// # Errors
    /// Voir [`ServiceError`] ; l'emprise visée accompagne le refus.
    pub fn plan_service(&self, kind: ServiceKind, cursor: Point) -> Result<ServicePlan, ServiceRefusal> {
        if (kind.on_water() && self.rules() < crate::FERRY_RULES)
            || (kind.is_airport() && self.rules() < crate::AIR_RULES)
            || (kind.is_freight() && self.rules() < crate::FREIGHT_RULES)
        {
            return Err((ServiceError::Unavailable, None));
        }
        let mut first = None;
        let mut clear = None;
        for setback in SETBACKS_M {
            let Some(plot) = self.service_plot(kind, cursor, Fixed::from_int(setback)) else { return Err((ServiceError::NoRoad, None)) };
            first.get_or_insert(plot);
            if self.plot_clear_of_roads(&plot) {
                clear = Some(plot);
                break;
            }
        }
        let Some(plot) = clear else { return Err((ServiceError::Blocked, first)) };
        let refuse = |error| Err((error, Some(plot)));
        // Station de pompage, sortie d'égout : au bord de l'eau.
        if kind.needs_shore() && self.rules() >= crate::WATER_RULES && self.shore_level_cm(&plot).is_none() {
            return refuse(ServiceError::NoShore);
        }
        // Port et marina : de l'eau navigable derrière eux.
        if kind.on_water() && self.dock_of(&plot).is_none() {
            return refuse(ServiceError::NoDock);
        }
        let changes = match self.plan_ground(&plot, None, false) {
            Ok(changes) => changes,
            Err(error) => return refuse(error),
        };
        let cost_cents = kind.cost_cents();
        if cost_cents > self.treasury().funds_cents {
            return refuse(ServiceError::InsufficientFunds);
        }
        Ok(ServicePlan { kind, plot, changes, cost_cents })
    }

    /// Terrain d'une emprise à bâtir : dans le territoire, hors de l'eau,
    /// libre de bâtiments et de services, mise à plat au niveau `level`
    /// (sinon celui de la rue devant la façade) sans trop de terrassement.
    ///
    /// # Errors
    /// `NotOwned`, `Water`, `Blocked` ou `TooSteep`.
    fn plan_ground(&self, plot: &Plot, level: Option<i32>, skip_buildings: bool) -> Result<Vec<HeightChange>, ServiceError> {
        let size = self.config().tile_size_m;
        let heights = self.terrain().heights();
        let tile_at = |p: Point| {
            let (x, y) = (p.x.floor_to_int().div_euclid(size), p.y.floor_to_int().div_euclid(size));
            heights.tile_at(u32::try_from(x).ok()?, u32::try_from(y).ok()?)
        };
        for p in plot.grid() {
            let Some(tile) = tile_at(p) else { return Err(ServiceError::NotOwned) };
            if !self.owns_point(p) {
                return Err(ServiceError::NotOwned);
            }
            if self.terrain().water_level_cm(tile).is_some() || self.dam_at(tile).is_some() {
                return Err(ServiceError::Water);
            }
        }
        // Bâtiment sans parcelle (route disparue) : sa tuile.
        let taken = |tile: TileId| !skip_buildings && self.building_on(plot, tile);
        if self.buildings().iter().any(|(_, b)| taken(b.tile)) || self.services().iter().any(|s| s.overlaps(plot)) {
            return Err(ServiceError::Blocked);
        }
        // Parcelle à plat, au niveau de la rue devant la façade (une
        // extension : au niveau de son service).
        let front: Vec<i64> = (-4..=4)
            .map(|k| (self.altitude_at(plot.at(plot.half_width.mul(Fixed::from_ratio(k, 4)), plot.half_depth)).raw() * 100) >> crate::fixed::FRAC_BITS)
            .collect();
        let level = level.unwrap_or((front.iter().sum::<i64>() / front.len() as i64) as i32);
        if level < MIN_LEVEL_CM {
            return Err(ServiceError::Water);
        }
        let mut changes = Vec::new();
        for tile in self.tiles_near(plot, Fixed::from_int(size)) {
            let before = self.terrain().altitude_cm(tile).unwrap_or(level);
            if (before - level).abs() > MAX_EARTHWORK_CM {
                return Err(ServiceError::TooSteep);
            }
            if before != level {
                changes.push(HeightChange { tile, before, after: level });
            }
        }
        // Le sol sous un bâtiment voisin et sa rue ne bouge pas.
        self.retain_unlocked(&mut changes);
        Ok(changes)
    }

    /// Emprise et terrassement de l'extension `module` d'un service : au
    /// fond de la parcelle, sinon à gauche, sinon à droite.
    ///
    /// # Errors
    /// Le refus de l'emprise du fond quand aucune ne convient.
    pub fn plan_extension(&self, service: &Service, module: crate::module::ServiceModule) -> Result<(Plot, Vec<HeightChange>), ServiceError> {
        let Some(places) = extension_places(service, module) else { return Err(ServiceError::Unavailable) };
        let level = self.service_level_cm(service);
        let mut first = None;
        for plot in places {
            if !self.plot_clear_of_roads(&plot) {
                first.get_or_insert(ServiceError::Blocked);
                continue;
            }
            match self.plan_ground(&plot, Some(level), false) {
                Ok(changes) => return Ok((plot, changes)),
                Err(error) => {
                    first.get_or_insert(error);
                }
            }
        }
        Err(first.unwrap_or(ServiceError::Blocked))
    }

    /// Niveau du sol d'un service posé (cm).
    fn service_level_cm(&self, service: &Service) -> i32 {
        ((self.altitude_at(service.plot.center).raw() * 100) >> crate::fixed::FRAC_BITS) as i32
    }

    /// Ce qui empêche l'extension de se poser au fond, quand seules des
    /// routes et des bâtiments la gênent (le terrain s'y prête, aucun autre
    /// service) : on peut les démolir pour l'y poser (lot A5c). `None` si
    /// l'extension se pose déjà, ou si le fond est refusé pour une autre
    /// raison.
    #[must_use]
    pub fn extension_obstacles(&self, service: &Service, module: crate::module::ServiceModule) -> Option<Obstacles> {
        if self.plan_extension(service, module).is_ok() {
            return None;
        }
        let [plot, ..] = extension_places(service, module)?;
        if self.services().iter().any(|s| s.id != service.id && s.overlaps(&plot))
            || self.plan_ground(&plot, Some(self.service_level_cm(service)), true).is_err()
        {
            return None;
        }
        let mut line = Vec::new();
        let roads: Vec<crate::ids::SegmentId> = self
            .roads()
            .segments()
            .filter(|(_, seg)| {
                let gap = seg.spec.reach_m() - ROAD_SLACK;
                seg.curve.sample_into(seg.curve.suggested_steps().max(2), &mut line);
                line.iter().any(|p| plot.contains(*p, gap))
            })
            .map(|(id, _)| id)
            .collect();
        let buildings: Vec<TileId> = self.buildings().iter().filter(|(_, b)| self.building_on(&plot, b.tile)).map(|(_, b)| b.tile).collect();
        (!roads.is_empty() || !buildings.is_empty()).then_some(Obstacles { plot, roads, buildings })
    }

    /// Le bâtiment de cette tuile (sa parcelle, sinon sa tuile) mord-il sur
    /// l'emprise ?
    fn building_on(&self, plot: &Plot, tile: TileId) -> bool {
        let size = self.config().tile_size_m;
        match self.lots().at(tile) {
            Some(lot) => lot.plot().overlaps(plot),
            None => self.terrain().heights().xy(tile).is_some_and(|(x, y)| {
                plot.contains(Point::new(crate::tile_center_in(x as i32, size), crate::tile_center_in(y as i32, size)), Fixed::from_ratio(size, 2))
            }),
        }
    }

    /// Tuiles dont le centre est dans l'emprise élargie, dans l'ordre.
    pub(crate) fn tiles_near(&self, plot: &Plot, margin: Fixed) -> Vec<TileId> {
        let size = self.config().tile_size_m;
        let heights = self.terrain().heights();
        let reach = plot.half_width + plot.half_depth + margin;
        let range = |c: Fixed, n: u32| {
            let at = |v: Fixed| v.floor_to_int().div_euclid(size).clamp(0, n as i32 - 1);
            at(c - reach)..=at(c + reach)
        };
        let mut tiles = Vec::new();
        for y in range(plot.center.y, heights.height()) {
            for x in range(plot.center.x, heights.width()) {
                if plot.contains(Point::new(crate::tile_center_in(x, size), crate::tile_center_in(y, size)), margin) {
                    tiles.extend(heights.tile_at(x as u32, y as u32));
                }
            }
        }
        tiles
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{Command, CommandError, Rect};
    use crate::road::RoadSpec;
    use crate::terrain::Terrain;
    use crate::world::{SimConfig, SimEvent};
    use crate::zoning::ZoneType;

    fn at(x: i32, y: i32) -> Point {
        Point::new(Fixed::from_int(x), Fixed::from_int(y))
    }

    /// Une rue droite d'ouest en est, à y = 256.
    fn world() -> World {
        // Ni l'eau ni le courant ne sont le sujet ici (voir
        // `tests/vertical_slice.rs`).
        let config = SimConfig {
            road_construction: false,
            building_construction: false,
            road_access_radius_tiles: 3,
            water_required: false,
            power_required: false,
            ..SimConfig::default()
        };
        let mut w = World::new(config, 3, Terrain::at_altitude(64, 64, 500));
        w.queue(Command::BuildRoad { from: at(40, 256), to: at(470, 256), spec: RoadSpec::TWO_WAY });
        w.tick();
        w
    }

    fn errors(w: &mut World, command: Command) -> Vec<CommandError> {
        w.queue(command);
        w.tick().rejects().cloned().collect()
    }

    /// Fonds pour les gros services et leurs extensions.
    fn rich() -> World {
        let mut config = SimConfig {
            road_construction: false,
            building_construction: false,
            road_access_radius_tiles: 3,
            water_required: false,
            power_required: false,
            ..SimConfig::default()
        };
        config.budget.start_funds_cents = 1_000_000_000;
        let mut w = World::new(config, 3, Terrain::at_altitude(64, 64, 500));
        w.queue(Command::BuildRoad { from: at(40, 256), to: at(470, 256), spec: RoadSpec::TWO_WAY });
        w.tick();
        w
    }

    fn extend(w: &mut World, kind: ServiceKind, module: crate::module::ServiceModule) -> Vec<CommandError> {
        w.queue(Command::BuildService { kind, at: at(250, 300) });
        w.tick();
        let id = w.services()[0].id;
        errors(w, Command::BuildModule { service: id, module })
    }

    #[test]
    fn an_extension_grows_the_plot_behind_and_keeps_roads_off() {
        use crate::module::{ModuleError, ServiceModule};
        let mut w = rich();
        assert_eq!(extend(&mut w, ServiceKind::Cemetery, ServiceModule::NewSection), []);
        let s = w.services()[0];
        let ext = s.modules.get(ServiceModule::NewSection).and_then(|b| b.plot).expect("emprise ajoutée");
        // Au fond : même façade, collée derrière la parcelle.
        assert_eq!((ext.front, ext.half_width, ext.half_depth), (s.plot.front, s.plot.half_width, s.plot.half_depth));
        assert_eq!(ext.center, s.plot.at(Fixed::ZERO, -(s.plot.half_depth + s.plot.half_depth)));
        assert_eq!(s.graves(), ServiceKind::Cemetery.graves() * 2);
        assert!(w.service_at(ext.center).is_some_and(|f| f.id == s.id));
        // Une route ne passe pas sur l'extension.
        let y = ext.center.y.floor_to_int();
        assert_eq!(
            errors(&mut w, Command::BuildRoad { from: at(150, y), to: at(350, y), spec: RoadSpec::TWO_WAY }),
            [CommandError::Service(ServiceError::UnderRoad)]
        );
        // Démolie : la place se libère.
        assert_eq!(errors(&mut w, Command::RemoveModule { service: s.id, module: ServiceModule::NewSection }), []);
        assert!(w.service_at(ext.center).is_none());
        assert_eq!(errors(&mut w, Command::BuildRoad { from: at(150, y), to: at(350, y), spec: RoadSpec::TWO_WAY }), []);
        // Le fond pris par cette route : l'extension passe sur un côté, de
        // même surface.
        assert_eq!(errors(&mut w, Command::BuildModule { service: s.id, module: ServiceModule::NewSection }), []);
        let side = w.services()[0].modules.get(ServiceModule::NewSection).and_then(|b| b.plot).expect("sur le côté");
        assert_eq!(side.half_depth, s.plot.half_depth);
        assert_eq!(side.half_width.mul(side.half_depth), s.plot.half_width.mul(s.plot.half_depth));
        assert_eq!(side.center, s.plot.at(-(s.plot.half_width + s.plot.half_width), Fixed::ZERO));
        // Avant les règles 40 : refusée.
        let mut old = rich();
        old.set_rules(crate::world::EXTENSION_RULES - 1);
        assert_eq!(extend(&mut old, ServiceKind::Prison, ServiceModule::DetentionWing), [CommandError::Module(ModuleError::Unavailable)]);
    }

    /// Lot A5c : une route sur une extension se fait une fois l'extension
    /// démolie ; une extension sans place se fait une fois démolie la rue
    /// qui occupe le fond.
    #[test]
    fn conflicts_resolve_by_demolishing_what_is_in_the_way() {
        use crate::module::{ModuleError, ServiceModule};
        let mut w = rich();
        assert_eq!(extend(&mut w, ServiceKind::Cemetery, ServiceModule::NewSection), []);
        let s = w.services()[0];
        let ext = s.modules.get(ServiceModule::NewSection).and_then(|b| b.plot).unwrap();
        let y = ext.center.y.floor_to_int();
        let line = [at(150, y), at(350, y)];
        let reach = RoadSpec::TWO_WAY.reach_m();
        let along = |y: i32| (150..=350).step_by(4).map(|x| at(x, y)).collect::<Vec<_>>();
        assert_eq!(w.extensions_in_the_way(&along(y), reach), [(s.id, ServiceModule::NewSection)]);
        // Sur la parcelle d'origine : rien à proposer.
        assert!(w.extensions_in_the_way(&along(s.plot.center.y.floor_to_int()), reach).is_empty());
        w.queue(Command::RemoveModule { service: s.id, module: ServiceModule::NewSection });
        assert_eq!(errors(&mut w, Command::BuildRoad { from: line[0], to: line[1], spec: RoadSpec::TWO_WAY }), []);
        // Sens inverse : une rue derrière et des deux côtés, l'extension n'a plus
        // de place ; démolir la rue du fond la lui rend.
        let (lx, rx) = (
            s.plot.at(-(s.plot.half_width + Fixed::from_int(12)), Fixed::ZERO).x.floor_to_int(),
            s.plot.at(s.plot.half_width + Fixed::from_int(12), Fixed::ZERO).x.floor_to_int(),
        );
        for (from, to) in [(at(lx, 262), at(lx, 470)), (at(rx, 262), at(rx, 470))] {
            assert_eq!(errors(&mut w, Command::BuildRoad { from, to, spec: RoadSpec::TWO_WAY }), []);
        }
        assert_eq!(errors(&mut w, Command::BuildModule { service: s.id, module: ServiceModule::NewSection }), [CommandError::Module(ModuleError::NoRoom)]);
        let s = w.services()[0];
        let obstacles = w.extension_obstacles(&s, ServiceModule::NewSection).expect("la rue du fond gêne");
        assert!(!obstacles.roads.is_empty() && obstacles.buildings.is_empty());
        for segment in obstacles.roads {
            w.queue(Command::BulldozeRoad { segment });
        }
        assert_eq!(errors(&mut w, Command::BuildModule { service: s.id, module: ServiceModule::NewSection }), []);
        assert_eq!(w.services()[0].modules.get(ServiceModule::NewSection).and_then(|b| b.plot), Some(ext));
        // Posée : plus rien à démolir.
        assert_eq!(w.extension_obstacles(&w.services()[0], ServiceModule::NewSection), None);
    }

    #[test]
    fn an_extension_needs_free_ground() {
        use crate::module::{ModuleError, ServiceModule};
        // Champ solaire : +50 %, la moitié de la profondeur au fond.
        let mut w = rich();
        assert_eq!(extend(&mut w, ServiceKind::SolarStation, ServiceModule::ExtraField), []);
        let s = w.services()[0];
        let ext = s.modules.get(ServiceModule::ExtraField).and_then(|b| b.plot).unwrap();
        assert_eq!(ext.half_depth + ext.half_depth, s.plot.half_depth);
        assert_eq!(s.power_peak_kw(), ServiceKind::SolarStation.power_peak_kw() * 3 / 2);
        // Décharge serrée entre des rues : ni fond ni côtés.
        let mut w = rich();
        w.queue(Command::BuildService { kind: ServiceKind::Landfill, at: at(250, 300) });
        w.tick();
        let s = w.services()[0];
        let behind = s.plot.at(Fixed::ZERO, -(s.plot.half_depth + Fixed::from_int(12)));
        let (lx, rx) = (
            s.plot.at(-(s.plot.half_width + Fixed::from_int(12)), Fixed::ZERO).x.floor_to_int(),
            s.plot.at(s.plot.half_width + Fixed::from_int(12), Fixed::ZERO).x.floor_to_int(),
        );
        for (from, to) in [(at(40, behind.y.floor_to_int()), at(470, behind.y.floor_to_int())), (at(lx, 262), at(lx, 470)), (at(rx, 262), at(rx, 470))] {
            assert_eq!(errors(&mut w, Command::BuildRoad { from, to, spec: RoadSpec::TWO_WAY }), []);
        }
        assert_eq!(errors(&mut w, Command::BuildModule { service: s.id, module: ServiceModule::NewCell }), [CommandError::Module(ModuleError::NoRoom)]);
        assert!(w.services()[0].modules.is_empty());
    }

    #[test]
    fn slugs_are_unique_and_parse_back() {
        for kind in ServiceKind::ALL {
            assert_eq!(ServiceKind::from_slug(kind.slug()), Some(*kind));
            assert!(ServiceGroup::ALL.contains(&kind.group()));
        }
    }

    #[test]
    fn a_service_faces_the_road_and_costs_money() {
        let mut w = world();
        let funds = w.treasury().funds_cents;
        w.queue(Command::BuildService { kind: ServiceKind::FireHouse, at: at(200, 290) });
        let report = w.tick();
        assert!(report.events.contains(&SimEvent::ServiceBuilt { kind: ServiceKind::FireHouse, cost_cents: ServiceKind::FireHouse.cost_cents() }));
        let s = w.services()[0];
        assert_eq!(w.treasury().funds_cents, funds - ServiceKind::FireHouse.cost_cents());
        // Façade au ras du trottoir, tournée vers la rue.
        assert_eq!(s.plot.front, at(0, -1));
        let front = s.plot.at(Fixed::ZERO, s.plot.half_depth);
        let gap = (front.y - Fixed::from_int(256) - RoadSpec::TWO_WAY.reach_m()).to_f32();
        assert!((0.0..0.2).contains(&gap), "{gap}");
        assert!(w.service_at(at(200, 275)).is_some() && w.service_at(at(200, 240)).is_none());
        w.queue(Command::RemoveService { id: s.id });
        assert!(w.tick().events.contains(&SimEvent::ServiceRemoved { kind: ServiceKind::FireHouse }));
        assert!(w.services().is_empty());
    }

    #[test]
    fn refusals_say_why() {
        let mut w = world();
        let refused = |w: &World, kind, p| w.plan_service(kind, p).unwrap_err().0;
        assert_eq!(refused(&w, ServiceKind::Playground, at(200, 400)), ServiceError::NoRoad);
        assert_eq!(refused(&w, ServiceKind::NuclearPlant, at(250, 290)), ServiceError::InsufficientFunds);
        w.queue(Command::BuildService { kind: ServiceKind::Playground, at: at(200, 270) });
        w.tick();
        assert_eq!(refused(&w, ServiceKind::SmallPark, at(210, 270)), ServiceError::Blocked);
        assert!(w.plan_service(ServiceKind::SmallPark, at(224, 270)).is_ok(), "côte à côte");
        // Pas de route par-dessus ; une rue voisine reste possible.
        let road = |y| Command::BuildRoad { from: at(150, y), to: at(260, y), spec: RoadSpec::TWO_WAY };
        assert_eq!(errors(&mut w, road(275)), vec![CommandError::Service(ServiceError::UnderRoad)]);
        assert!(errors(&mut w, road(310)).is_empty());
    }

    #[test]
    fn a_street_is_found_past_a_closer_highway() {
        let mut w = world();
        w.queue(Command::BuildRoad { from: at(40, 320), to: at(470, 320), spec: RoadSpec::HIGHWAY });
        w.tick();
        // L'autoroute (axe à y = 320) est plus proche que la rue (y = 256).
        let cursor = at(200, 290);
        assert_eq!(
            w.roads().nearest_on_road(cursor, Fixed::from_int(ROAD_REACH_M)).and_then(|(id, ..)| w.roads().segment(id)).map(|s| s.spec),
            Some(RoadSpec::HIGHWAY)
        );
        let plan = w.plan_service(ServiceKind::Playground, cursor).expect("la rue est à portée");
        assert_eq!(plan.plot.front, at(0, -1));
        // Une autoroute seule ne dessert rien.
        assert_eq!(w.plan_service(ServiceKind::Playground, at(200, 360)).unwrap_err().0, ServiceError::NoRoad);
    }

    #[test]
    fn rules_1_keep_the_old_behaviour_for_old_saves() {
        let mut w = world();
        w.set_rules(1);
        w.queue(Command::BuildRoad { from: at(40, 320), to: at(470, 320), spec: RoadSpec::HIGHWAY });
        w.queue(Command::BuildService { kind: ServiceKind::Playground, at: at(200, 270) });
        w.tick();
        assert_eq!(w.plan_service(ServiceKind::Playground, at(200, 290)).unwrap_err().0, ServiceError::NoRoad);
        // Une route qui mord d'un demi-mètre passait.
        let back = w.services()[0].plot.at(Fixed::ZERO, -w.services()[0].plot.half_depth).y;
        let y = back + RoadSpec::TWO_WAY.reach_m() - Fixed::HALF;
        let (from, to) = (Point::new(Fixed::from_int(150), y), Point::new(Fixed::from_int(260), y));
        assert!(errors(&mut w, Command::BuildRoad { from, to, spec: RoadSpec::TWO_WAY }).is_empty());
    }

    #[test]
    fn new_roads_stay_clear_of_the_whole_plot() {
        // Distance entre l'arrière de la parcelle et le bord de la nouvelle
        // voirie (dm) : un demi-mètre dans la parcelle, puis au ras.
        for (gap_dm, refused) in [(-5, true), (1, false)] {
            let gap = Fixed::from_ratio(gap_dm, 10);
            let mut w = world();
            w.queue(Command::BuildService { kind: ServiceKind::Playground, at: at(200, 270) });
            w.tick();
            let back = w.services()[0].plot.at(Fixed::ZERO, -w.services()[0].plot.half_depth).y;
            let expected = if refused { vec![CommandError::Service(ServiceError::UnderRoad)] } else { vec![] };
            let y = back + RoadSpec::TWO_WAY.reach_m() + gap;
            let (from, to) = (Point::new(Fixed::from_int(150), y), Point::new(Fixed::from_int(260), y));
            assert_eq!(errors(&mut w, Command::BuildRoad { from, to, spec: RoadSpec::TWO_WAY }), expected, "route à {gap_dm} dm");
            let mut w = world();
            w.queue(Command::BuildService { kind: ServiceKind::Playground, at: at(200, 270) });
            w.tick();
            let radius_m = Fixed::from_int(24);
            let center = Point::new(Fixed::from_int(200), back + radius_m + RoadSpec::TWO_WAY.reach_m() + gap);
            assert_eq!(
                errors(&mut w, Command::BuildRoundabout { center, radius_m, spec: RoadSpec::TWO_WAY, island: crate::road::RoundaboutIsland::Lawn }),
                expected,
                "rond-point à {gap_dm} dm"
            );
        }
    }

    #[test]
    fn nothing_grows_on_a_service() {
        let mut w = world();
        w.queue(Command::BuildService { kind: ServiceKind::SmallPark, at: at(200, 270) });
        w.tick();
        w.queue(Command::ZoneRect { rect: Rect::new(5, 33, 58, 38), zone: ZoneType::Residential });
        w.queue(Command::ZoneRect { rect: Rect::new(5, 28, 58, 31), zone: ZoneType::Industrial });
        for _ in 0..3_000 {
            w.tick();
        }
        assert!(w.buildings().live_count() > 5, "{} bâtiments", w.buildings().live_count());
        let plot = w.services()[0].plot;
        for (_, b) in w.buildings().iter() {
            assert!(!w.lots().at(b.tile).unwrap().plot().overlaps(&plot));
        }
        for tile in w.tiles_near(&plot, Fixed::ZERO) {
            assert_eq!(w.zoning().get(tile), Some(ZoneType::Unzoned));
        }
    }

    #[test]
    fn the_plot_is_levelled_with_its_street() {
        let mut heights = vec![500; 64 * 64];
        for (i, h) in heights.iter_mut().enumerate() {
            *h += (i / 64) as i32 * 20;
        }
        let config = SimConfig { road_construction: false, ..SimConfig::default() };
        let mut w = World::new(config, 3, Terrain::from_heights(64, 64, heights).unwrap());
        w.queue(Command::BuildRoad { from: at(40, 256), to: at(470, 256), spec: RoadSpec::TWO_WAY });
        w.queue(Command::BuildService { kind: ServiceKind::ElementarySchool, at: at(250, 270) });
        w.tick();
        let plot = w.services()[0].plot;
        let levels: Vec<i32> = plot.grid().map(|p| (w.altitude_at(p).to_f32() * 100.0).round() as i32).collect();
        assert!(levels.iter().all(|l| (l - levels[0]).abs() <= 1), "{levels:?}");
        // Et il n'est plus terrassable.
        assert!(w.tiles_near(&plot, Fixed::ZERO).iter().all(|t| w.terrain_locked(*t)));
    }
}

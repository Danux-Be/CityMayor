//! Bâtiments de services procéduraux (`docs/SERVICES_PROCEDURAUX.md`).
//!
//! Comme les immeubles de `massing.rs`, un bâtiment civique se compose de
//! blocs dans le repère de sa parcelle, et prend sa peau dans le quartier :
//! deux mairies de deux quartiers diffèrent, mais restent des mairies.
//!
//! Lot S1 : les halls civiques (mairie, aide sociale, banque centrale,
//! poste). Corps sur rue, avant-corps central, portique à colonnes et
//! fronton dans les quartiers anciens, marquise dans le moderne ; ailes
//! arrière, beffroi de la mairie, parvis, mâts et pelouses.
//!
//! Lot S2 : les écoles. Ailes en U autour d'une cour goudronnée, préau,
//! terrain de basket ; gymnase et terrain de sport avec sa piste pour le
//! lycée et le collège ; campus de quatre corps autour d'une pelouse pour
//! l'université.
//!
//! Lot S3 : soins et secours. Hôpital à socle et barre haute, hélistation
//! sur le toit, auvent des urgences ; casernes à remise aux portes rouges et
//! tour de séchage ; base d'hélicoptères (hangar et aires) ; commissariats
//! à bandeau bleu et parking ; prison dans son enceinte à miradors ; abri
//! d'urgence et sa sirène.
//!
//! Lot S4 : dépôts et halles. Bureaux en tête sur rue, halle à sheds, à
//! voûte ou à deux pans selon le quartier, portes et quais, cour peinte et
//! véhicules garés ; parkings à niveaux et automatique, édicule du métro.
//!
//! Lot S5 : les petits ouvrages. Château d'eau, station de pompage et son
//! réservoir, puits de captage, poste de transformation, batteries, sortie
//! d'égout : un local technique à la peau du quartier, les équipements, une
//! clôture et son portail. Les grandes centrales restent au catalogue.
//!
//! # Déterminisme
//! Tout se tire du genre et de la parcelle (son centre) : rien à
//! sauvegarder, et le fantôme montre le bâtiment qui sera posé.

use sim_core::{ServiceKind, ServiceModule, World};

use crate::kit::{Kit, Spot, place};
use crate::massing::{District, STONE_TINT, bay_m, deep_wall, extrude, fitted_wall};
use crate::urban::{
    Dice, FLOOR_M, Footprint, LAWN_TINT, Layer, Lot, PLASTER_TINTS, UrbanMesh, WHITE, cuboid, flat_roof, front_door, ground_patch, hash, pitched_roof, plinth,
    service_floor, tube,
};

/// Pavés du parvis.
const PAVING: (Layer, [f32; 3]) = (Layer::Sidewalk, [0.93, 0.92, 0.89]);
/// Bardage des halles modernes.
const SANDWICH: (Layer, [f32; 3]) = (Layer::Sandwich, [0.88, 0.89, 0.9]);
/// Cour de service (poste).
const YARD: (Layer, [f32; 3]) = (Layer::Concrete, [0.82, 0.82, 0.8]);

/// Cases de la planche des pictogrammes de services (`ServiceSigns`).
const SHIELD: u32 = 0;
const FLAME: u32 = 1;
const CROSS: u32 = 2;
const CAP: u32 = 3;
const MAIL: u32 = 4;
const BOLT: u32 = 5;
const DROP: u32 = 6;
const CYCLE: u32 = 7;
const BUS: u32 = 8;
const TRAIN: u32 = 9;
const CAR: u32 = 10;
const TREE: u32 = 13;
const CONE: u32 = 14;
const TEMPLE: u32 = 11;
const SHELTER: u32 = 15;

/// Famille de bâtiments procéduraux.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Program {
    /// Mairie, aide sociale, banque centrale, poste.
    Hall,
    /// École, lycée, collège, université.
    School,
    /// Cabinet médical, hôpital.
    Care,
    /// Casernes, base d'hélicoptères, police, prison, abri d'urgence.
    Rescue,
    /// Dépôts, halles, parkings, édicule du métro.
    Depot,
    /// Petits ouvrages : eau, électricité, égout.
    Works,
}

impl Program {
    /// Famille d'un service ; `None` : il garde son modèle du catalogue.
    #[must_use]
    pub const fn of(kind: ServiceKind) -> Option<Self> {
        match kind {
            ServiceKind::CityHall | ServiceKind::WelfareOffice | ServiceKind::CentralBank | ServiceKind::PostOffice => Some(Self::Hall),
            ServiceKind::ElementarySchool | ServiceKind::HighSchool | ServiceKind::College | ServiceKind::University => Some(Self::School),
            ServiceKind::MedicalClinic | ServiceKind::Hospital => Some(Self::Care),
            ServiceKind::FireHouse
            | ServiceKind::FireStation
            | ServiceKind::FireHelicopterDepot
            | ServiceKind::PoliceStation
            | ServiceKind::PoliceHeadquarters
            | ServiceKind::Prison
            | ServiceKind::EmergencyShelter => Some(Self::Rescue),
            ServiceKind::BusDepot
            | ServiceKind::TaxiDepot
            | ServiceKind::TramDepot
            | ServiceKind::RoadMaintenance
            | ServiceKind::ParkMaintenance
            | ServiceKind::PostSorting
            | ServiceKind::RecyclingCenter
            | ServiceKind::ParkingHall
            | ServiceKind::AutomatedParking
            | ServiceKind::BusStation
            | ServiceKind::SubwayStation => Some(Self::Depot),
            ServiceKind::WaterTower
            | ServiceKind::WaterPumpingStation
            | ServiceKind::GroundwaterPump
            | ServiceKind::TransformerStation
            | ServiceKind::BatteryStorage
            | ServiceKind::SewageOutlet => Some(Self::Works),
            _ => None,
        }
    }
}

/// Matière et teinte.
type Skin = (Layer, [f32; 3]);

/// Portique à colonnes devant l'avant-corps.
#[derive(Clone, Copy, Debug)]
struct Portico {
    fp: Footprint,
    /// Hauteur des colonnes au-dessus du plancher.
    height: f32,
    columns: u32,
}

/// Abords d'une école (repère de la parcelle).
#[derive(Clone, Copy, Debug, Default)]
struct Grounds {
    /// Cour goudronnée, avec un terrain de basket.
    playground: Option<Footprint>,
    /// Préau : toit sur poteaux contre le corps sur rue.
    porch: Option<Footprint>,
    /// Terrain de sport (la piste l'entoure).
    field: Option<Footprint>,
    /// Gymnase et sa hauteur.
    gym: Option<(Footprint, f32)>,
    /// Pelouse du campus, traversée d'allées.
    quad: Option<Footprint>,
}

/// Remise ou hangar : grandes portes sur sa face avant (`f1`).
#[derive(Clone, Copy, Debug)]
struct Garage {
    fp: Footprint,
    height: f32,
    doors: u32,
    tint: [f32; 3],
    cladding: Skin,
    roof: HallRoof,
    /// Portes ouvertes : des baies sombres.
    open: bool,
    door_height: f32,
}

impl Garage {
    fn new(fp: Footprint, height: f32, doors: u32, tint: [f32; 3], cladding: Skin) -> Self {
        let door_height = (height - 1.4).min(if height > 8.0 { 6.5 } else { 4.4 });
        Self { fp, height, doors, tint, cladding, roof: HallRoof::Flat, open: false, door_height }
    }
}

/// Toit d'une halle.
#[derive(Clone, Copy, Debug, PartialEq)]
enum HallRoof {
    Flat,
    /// Deux pans, du toit du quartier.
    Gable(Skin),
    /// Sheds : dents de scie vitrées tournées vers la rue.
    Sheds,
    /// Voûte en berceau dans la profondeur.
    Vault,
}

/// Véhicule garé : centre, dans la profondeur ou en travers, longueur,
/// largeur, hauteur, teinte.
#[derive(Clone, Copy, Debug)]
struct Vehicle {
    at: [f32; 2],
    along: bool,
    size: [f32; 3],
    tint: [f32; 3],
}

impl Vehicle {
    const fn bus(at: [f32; 2], tint: [f32; 3]) -> Self {
        Self { at, along: true, size: [12.0, 2.55, 3.1], tint }
    }
    const fn car(at: [f32; 2], tint: [f32; 3]) -> Self {
        Self { at, along: true, size: [4.4, 1.8, 1.5], tint }
    }
    const fn truck(at: [f32; 2], tint: [f32; 3]) -> Self {
        Self { at, along: true, size: [8.0, 2.5, 3.3], tint }
    }
    const fn van(at: [f32; 2], tint: [f32; 3]) -> Self {
        Self { at, along: true, size: [5.8, 2.1, 2.6], tint }
    }
}

/// Hélistation : centre, rayon ; sur un toit, la hauteur de sa dalle
/// au-dessus du plancher.
#[derive(Clone, Copy, Debug)]
struct Pad {
    at: [f32; 2],
    radius: f32,
    roof: Option<f32>,
}

/// Équipements d'un petit ouvrage (repère de la parcelle).
#[derive(Clone, Debug)]
enum Works {
    /// Fût et cuve : centre, rayons du fût et de la cuve, bas et haut de la cuve.
    WaterTower { at: [f32; 2], shaft: f32, tank: f32, low: f32, high: f32 },
    /// Réservoir enterré sous un tertre : centre, rayon.
    Reservoir { at: [f32; 2], radius: f32 },
    /// Têtes de puits.
    Wells(Vec<[f32; 2]>),
    /// Transformateurs et portique d'arrivée des lignes.
    Transformers { units: Vec<[f32; 2]>, gantry: (f32, f32, f32) },
    /// Conteneurs de batteries.
    Batteries(Vec<Footprint>),
    /// Canal de rejet.
    Outlet { channel: Footprint },
}

/// Cour d'un petit ouvrage : gravier mêlé de terre, tassé par les
/// passages, quelques herbes folles.
#[derive(Clone, Debug)]
struct Yard {
    /// Teinte du gravier (gris plus ou moins chaud).
    gravel: [f32; 3],
    /// Piste du portail : axe (droite) et bout côté fond.
    lane: (f32, f32),
    /// Tronçons d'ornières et de bande herbeuse du milieu.
    ruts: Vec<Footprint>,
    ridge: Vec<Footprint>,
    /// Plaques de terre tassée : centre, rayon, contour irrégulier.
    worn: Vec<([f32; 2], f32, [f32; 12])>,
    /// Touffes d'herbes : pied, hauteur, graine.
    weeds: Vec<([f32; 2], f32, u64)>,
}

/// Place réservée d'un module (règles 38) : son emprise et son dessin.
/// Calculée avec le bâtiment, qu'il soit construit ou non : un achat ajoute
/// un volume sans rien déplacer.
#[derive(Clone, Debug)]
struct Reserve {
    module: ServiceModule,
    fp: Footprint,
    extra: Extra,
}

impl Reserve {
    /// Tout ce que le module occupe : volume, galerie, aire.
    fn areas(&self) -> Vec<Footprint> {
        let mut all = vec![self.fp];
        match &self.extra {
            Extra::Detached { gallery, .. } => all.push(*gallery),
            Extra::Garage { apron: Some(a), .. } => all.push(*a),
            _ => {}
        }
        all
    }
}

/// Dessin d'un module.
#[derive(Clone, Debug)]
enum Extra {
    /// Aile accolée, peau du quartier, toit plat ; `cells` : murs aveugles
    /// percés de fentes (cellules).
    Wing { height: f32, cells: bool },
    /// Corps détaché relié par une galerie vitrée, au sol ou à l'étage.
    Detached { height: f32, gallery: Footprint, raised: bool },
    /// Garage, son aire bétonnée jusqu'à la rue ou la cour, ses véhicules,
    /// les voies de tram devant ses portes (droite de chaque voie).
    Garage { garage: Garage, apron: Option<Footprint>, vehicles: Vec<Vehicle>, rails: Vec<f32> },
    /// Carport sur poteaux, sol enrobé, véhicules dessous.
    Carport { height: f32, vehicles: Vec<Vehicle> },
    /// Second local technique, et sa conduite bleue jusqu'au local
    /// (deux points au sol).
    Hut { height: f32, pipe: ([f32; 2], [f32; 2]) },
    /// Cuve cylindrique au sol : centre, rayon, hauteur.
    Tank { at: [f32; 2], radius: f32, height: f32 },
    /// Conteneurs de batteries.
    Containers(Vec<Footprint>),
    /// Hélistation sur le toit : socle depuis l'égout, plate-forme, « H ».
    Pad(Pad),
}

/// Soins et secours (repère de la parcelle).
#[derive(Clone, Debug, Default)]
struct Annex {
    /// Places des modules possibles.
    reserves: Vec<Reserve>,
    /// Barre haute de l'hôpital, au fond du socle, et sa hauteur.
    slab: Option<(Footprint, f32)>,
    pads: Vec<Pad>,
    garage: Option<Garage>,
    /// Tour de séchage des tuyaux et sa hauteur.
    hose: Option<(Footprint, f32)>,
    /// Aires bétonnées : devant les portes, autour des hélistations.
    aprons: Vec<Footprint>,
    /// Parking aux places peintes.
    parking: Option<Footprint>,
    /// Enceinte de la prison et hauteur du mur ; miradors aux coins.
    enclosure: Option<(Footprint, f32)>,
    /// Cours de promenade goudronnées.
    yards: Vec<Footprint>,
    /// Bandeau de couleur au-dessus du rez-de-chaussée.
    stripe: Option<[f32; 3]>,
    /// Auvent des urgences ; une allée goudronnée le relie à la rue.
    emergency: Option<Footprint>,
    /// Mât sur le toit (antenne, sirène) : position et hauteur.
    mast: Option<([f32; 2], f32)>,
    /// Véhicules garés (de près).
    vehicles: Vec<Vehicle>,
    /// Places peintes pour les bus : emprise, pas, longueur.
    bays: Option<(Footprint, f32, f32)>,
    /// Abri sur poteaux (carport, quais de la gare routière) et sa hauteur.
    shelter: Option<(Footprint, f32)>,
    /// Quais surélevés sous l'abri.
    islands: Vec<Footprint>,
    /// Voies de tram au sol : axe (droite), de `f0` à `f1`.
    rails: Vec<(f32, f32, f32)>,
    /// Parking à niveaux : le corps est la pile, avec ce nombre d'étages.
    stack: Option<u32>,
    /// Dôme à sel : centre et rayon.
    dome: Option<([f32; 2], f32)>,
    /// Serre.
    greenhouse: Option<Footprint>,
    /// Cases à matériaux (mur du fond à droite) et leurs tas.
    heaps: Vec<(Footprint, [f32; 3])>,
    /// Édicule du métro : escalier à ciel ouvert et totem.
    kiosk: Option<Footprint>,
    /// Sol entièrement pavé.
    plaza: bool,
    /// Emprises à garder libres d'arbres.
    taken: Vec<Footprint>,
    /// Petit ouvrage : ses équipements.
    works: Option<Works>,
    /// Clôture (portail sur rue, à l'axe du local).
    fence: Option<Footprint>,
    /// Cour de gravier dans la clôture.
    yard: Option<Yard>,
}

/// Un bâtiment civique entièrement décrit.
#[derive(Clone, Debug)]
pub struct Civic {
    pub kind: ServiceKind,
    pub district: District,
    seed: u64,
    facade: Skin,
    blind: Skin,
    /// Avant-corps, portique, corniches.
    accent: Skin,
    /// Toit en croupe et son angle, ou toit plat (moderne).
    roof: Option<(Skin, f32)>,
    body: Footprint,
    /// Hauteur à l'égout, au-dessus du plancher surélevé.
    height: f32,
    /// Perron : le plancher monte d'autant.
    raise: f32,
    centre: Footprint,
    centre_height: f32,
    portico: Option<Portico>,
    /// Marquise sur l'entrée, par couleur.
    canopy: Option<[f32; 3]>,
    /// Ailes arrière (toit plat), hauteur à l'égout.
    wings: Vec<(Footprint, f32)>,
    /// Beffroi de la mairie, et sa hauteur.
    tower: Option<(Footprint, f32)>,
    /// Cour de service derrière (poste) plutôt qu'un jardin.
    yard: bool,
    flags: u32,
    icon: u32,
    grounds: Grounds,
    /// Axe de l'entrée (droite, m).
    axis: f32,
    annex: Annex,
    /// Pas de corps de bureaux : la pile du parking, l'édicule du métro.
    bare: bool,
}

impl Civic {
    /// Bâtiment d'un service sur sa parcelle ; `None` hors des familles
    /// procédurales.
    #[must_use]
    pub fn of(kind: ServiceKind, lot: &Lot) -> Option<Self> {
        let program = Program::of(kind)?;
        let school = program == Program::School;
        let university = kind == ServiceKind::University;
        let seed = hash(
            u64::from((lot.center[0] * 4.0).round() as i32 as u32) << 32
                ^ u64::from((lot.center[1] * 4.0).round() as i32 as u32)
                ^ kind.slug().bytes().fold(0u64, |h, b| h.wrapping_mul(131).wrapping_add(u64::from(b))),
        );
        let mut dice = Dice(seed);
        let (district, _) = District::at(lot.center);
        let classic = district != District::Modern;
        let grand = matches!(kind, ServiceKind::CityHall | ServiceKind::CentralBank | ServiceKind::University | ServiceKind::PoliceHeadquarters);
        let aid = matches!(program, Program::Care | Program::Rescue);
        let depot = program == Program::Depot;
        let works = program == Program::Works;
        let bare = works || matches!(kind, ServiceKind::ParkingHall | ServiceKind::SubwayStation);
        // Dépôts : bureaux en tête, la halle prend le reste.
        let office = depot && !bare && kind != ServiceKind::AutomatedParking;
        // Grands volumes à toit plat, quel que soit le quartier.
        let flat = matches!(
            kind,
            ServiceKind::Hospital
                | ServiceKind::PoliceHeadquarters
                | ServiceKind::Prison
                | ServiceKind::FireHelicopterDepot
                | ServiceKind::EmergencyShelter
                | ServiceKind::AutomatedParking
                | ServiceKind::ParkingHall
                | ServiceKind::SubwayStation
        );
        let doors = match kind {
            ServiceKind::FireHouse => 2,
            ServiceKind::FireStation => 4,
            _ => 0,
        };
        // Peau : celle du quartier, avec un avant-corps de pierre ou de verre.
        let (facade, blind, accent) = match district {
            District::Brick => {
                if dice.chance(0.5) {
                    ((Layer::BrickWindows, WHITE), (Layer::Brick, WHITE), (Layer::Ashlar, STONE_TINT))
                } else {
                    ((Layer::LightBrick, WHITE), (Layer::Plaster, [1.0, 0.9, 0.78]), (Layer::Ashlar, STONE_TINT))
                }
            }
            District::Stone => ((Layer::Ashlar, WHITE), (Layer::Plaster, STONE_TINT), (Layer::Ashlar, [1.04, 1.0, 0.93])),
            District::Plaster => {
                let tint = dice.pick(&PLASTER_TINTS);
                let accent = if dice.chance(0.5) { (Layer::Villa, STONE_TINT) } else { (Layer::Ashlar, STONE_TINT) };
                ((Layer::PlasterWindows, tint), (Layer::Plaster, tint), accent)
            }
            District::Modern => {
                let facade = dice.pick(&[(Layer::ConcreteGrid, WHITE), (Layer::Fins, WHITE), (Layer::Office, WHITE)]);
                (facade, (Layer::Concrete, [0.9, 0.9, 0.88]), (Layer::CurtainWall, [0.85, 0.87, 0.9]))
            }
        };
        // Bardage des halles : brique industrielle, enduit ou panneaux.
        let cladding = match district {
            District::Brick => (Layer::BrickWorks, WHITE),
            District::Modern => SANDWICH,
            _ => blind,
        };
        // Parking automatique : une tour bardée, fente vitrée au milieu.
        let (facade, blind, accent) =
            if kind == ServiceKind::AutomatedParking { (cladding, cladding, (Layer::CurtainWall, [0.8, 0.84, 0.9])) } else { (facade, blind, accent) };
        let roof = (classic && !flat).then(|| {
            let (layer, tint) = district.roofing(seed);
            let tint = if layer == Layer::Slate { [0.5, 0.54, 0.62] } else { tint };
            ((layer, tint), dice.range(0.42, 0.58))
        });
        let floors = match kind {
            ServiceKind::CityHall | ServiceKind::CentralBank => 3,
            ServiceKind::WelfareOffice => 2 + u32::from(dice.chance(0.5)),
            ServiceKind::HighSchool | ServiceKind::College => 3,
            ServiceKind::University => 3 + u32::from(dice.chance(0.4)),
            ServiceKind::PoliceStation => 2 + u32::from(dice.chance(0.5)),
            ServiceKind::PoliceHeadquarters => 4,
            ServiceKind::AutomatedParking => 7,
            ServiceKind::SubwayStation
            | ServiceKind::WaterTower
            | ServiceKind::GroundwaterPump
            | ServiceKind::TransformerStation
            | ServiceKind::BatteryStorage
            | ServiceKind::SewageOutlet => 1,
            _ => 2,
        };
        let height = floors as f32 * FLOOR_M;
        let raise = if classic && grand { 1.2 } else { 0.0 };
        let (hw, depth) = (lot.half_width, lot.depth());
        let setback = if doors > 0 {
            // Les camions sortent sur une aire devant les portes.
            (depth * 0.25).clamp(8.0, 12.0)
        } else if kind == ServiceKind::Hospital {
            (depth * 0.16).clamp(7.0, 10.0)
        } else if depot {
            (depth * 0.15).clamp(6.0, 8.0)
        } else if grand {
            (depth * 0.22).clamp(5.0, 10.0)
        } else if school {
            (depth * 0.15).clamp(5.0, 8.0)
        } else {
            (depth * 0.18).clamp(4.0, 7.0)
        };
        let margin = (hw * 0.14).clamp(2.5, 6.0);
        let front = lot.ahead - setback;
        let body_depth = match kind {
            _ if school => (depth * 0.25).clamp(10.0, 14.0),
            ServiceKind::Hospital => (depth * 0.4).clamp(16.0, 24.0),
            ServiceKind::Prison | ServiceKind::FireHouse => 12.0,
            ServiceKind::FireStation => 14.0,
            ServiceKind::FireHelicopterDepot => 10.0,
            ServiceKind::ParkingHall => depth - setback - 2.0,
            ServiceKind::SubwayStation => 6.0,
            _ if office => 10.0,
            _ => ((depth - setback) * 0.55).clamp(10.0, 18.0),
        };
        let mut body = Footprint { r0: -hw + margin, r1: hw - margin, f0: front - body_depth, f1: front };
        // Garage de module sur rue, à droite du corps (règles 38).
        match kind {
            ServiceKind::MedicalClinic | ServiceKind::PoliceStation => body.r1 = hw - 10.5,
            ServiceKind::Hospital => body.r1 = hw - 17.0,
            ServiceKind::FireHouse => (body.r0, body.r1) = (-hw + 1.0, hw - 1.5),
            _ => {}
        }
        // Lycée, collège : le terrain de sport prend la droite de la parcelle.
        let sporty = matches!(kind, ServiceKind::HighSchool | ServiceKind::College);
        if sporty {
            body.r1 = body.r0 + body.width() * 0.62;
        }
        // Casernes : la remise à gauche, les bureaux à droite.
        let mut annex = Annex::default();
        if doors > 0 {
            // Travée de module à gauche de la remise, mêmes portes.
            let pitch = if kind == ServiceKind::FireHouse { 4.0 } else { 4.4 };
            let extra = match ServiceModule::FireBay.gain(kind) {
                Some(sim_core::module::Gain::FireTrucks(n)) => n,
                _ => 0,
            };
            let (f0, f1) = (front - body_depth - 4.0, front);
            let bay = Footprint { r0: body.r0, r1: body.r0 + extra as f32 * (pitch + 0.2) + 0.6, f0, f1 };
            let fp = Footprint { r0: bay.r1, r1: bay.r1 + doors as f32 * pitch + 1.0, f0, f1 };
            body.r0 = fp.r1;
            annex.garage = Some(Garage::new(fp, 6.4, doors, [0.8, 0.14, 0.12], blind));
            if extra > 0 {
                let garage = Garage::new(bay, 6.4, extra, [0.8, 0.14, 0.12], blind);
                let apron = Footprint { r0: bay.r0, r1: bay.r1, f0: bay.f1, f1: lot.ahead };
                annex.reserves.push(Reserve {
                    module: ServiceModule::FireBay,
                    fp: bay,
                    extra: Extra::Garage { garage, apron: Some(apron), vehicles: Vec::new(), rails: Vec::new() },
                });
            }
        }
        match kind {
            ServiceKind::FireHelicopterDepot => body.r1 = body.r0 + body.width() * 0.45,
            ServiceKind::EmergencyShelter => body.r1 = body.r0 + body.width() * 0.5,
            ServiceKind::Prison => (body.r0, body.r1) = (-hw * 0.3, hw * 0.3),
            ServiceKind::ParkingHall => (body.r0, body.r1) = (-hw + 2.0, hw - 2.0),
            ServiceKind::SubwayStation => body = Footprint { r0: -hw + 3.0, r1: -1.0, f0: -3.0, f1: 3.0 },
            _ if office => body.r1 = body.r0 + (body.width() * 0.3).clamp(12.0, 16.0),
            _ if works => body = Self::works_hut(kind, lot),
            _ => {}
        }
        let axis = (body.r0 + body.r1) * 0.5;
        // Avant-corps : un nombre entier de travées de sa façade.
        let bay = bay_m(accent.0).max(3.0);
        let width = ((body.width() * dice.range(0.3, 0.38) / bay).round().max(2.0) * bay).min(body.width() - 6.0).max(body.width() * 0.45);
        let jut = if classic { 2.0 } else { 1.2 };
        let centre = Footprint { r0: axis - width * 0.5, r1: axis + width * 0.5, f0: body.f0 + 1.0, f1: front + jut };
        let centre_height = height + if classic { 1.2 } else { FLOOR_M * 0.5 };
        // Portique : il faut la place des colonnes et des marches.
        let portico = (classic && grand && lot.ahead - centre.f1 >= 6.5).then(|| Portico {
            fp: Footprint { r0: centre.r0 + 0.6, r1: centre.r1 - 0.6, f0: centre.f1, f1: centre.f1 + 3.2 },
            height: 2.0 * FLOOR_M + 0.6,
            columns: ((width - 1.2) / 2.6).round().max(4.0) as u32,
        });
        let canopy = match kind {
            ServiceKind::MedicalClinic => Some([0.18, 0.6, 0.55]),
            ServiceKind::Hospital => Some([0.92, 0.93, 0.95]),
            ServiceKind::FireHouse | ServiceKind::FireStation | ServiceKind::FireHelicopterDepot => Some([0.8, 0.16, 0.14]),
            ServiceKind::PoliceStation => Some([0.16, 0.24, 0.52]),
            ServiceKind::EmergencyShelter | ServiceKind::RoadMaintenance => Some([0.95, 0.55, 0.15]),
            ServiceKind::BusDepot | ServiceKind::BusStation => Some([0.2, 0.45, 0.8]),
            ServiceKind::TramDepot => Some([0.15, 0.55, 0.5]),
            ServiceKind::TaxiDepot => Some([0.95, 0.78, 0.15]),
            ServiceKind::ParkMaintenance | ServiceKind::RecyclingCenter => Some([0.3, 0.6, 0.32]),
            ServiceKind::PostSorting => Some([0.95, 0.74, 0.12]),
            ServiceKind::PostOffice => Some([0.95, 0.74, 0.12]),
            ServiceKind::WelfareOffice => Some([0.92, 0.5, 0.2]),
            ServiceKind::ElementarySchool => Some([0.25, 0.58, 0.86]),
            ServiceKind::HighSchool => Some([0.32, 0.68, 0.4]),
            ServiceKind::College => Some([0.84, 0.36, 0.3]),
            _ if portico.is_none() => Some([0.3, 0.33, 0.38]),
            _ => None,
        };
        // Ailes arrière (U de la mairie, aile centrale de la banque).
        let mut wings = Vec::new();
        let rear = -lot.back + 3.0;
        let mut grounds = Grounds::default();
        let mut tower_at = None;
        if university {
            // Campus : pavillons latéraux détachés, bibliothèque au fond,
            // pelouse au milieu.
            let w = (body.width() * 0.16).clamp(9.0, 13.0);
            let library = Footprint { r0: -body.width() * 0.3, r1: body.width() * 0.3, f0: rear, f1: rear + 14.0 };
            let (f0, f1) = (library.f1 + 5.0, body.f0 - 5.0);
            if f1 - f0 > 10.0 {
                wings.push((Footprint { r0: body.r0, r1: body.r0 + w, f0, f1 }, height - FLOOR_M));
                wings.push((Footprint { r0: body.r1 - w, r1: body.r1, f0, f1 }, height - FLOOR_M));
            }
            wings.push((library, height));
            let fp = Footprint { r0: library.r1 + 4.0, r1: body.r1, f0: rear, f1: library.f1 + 2.0 };
            let mid = (library.f0 + library.f1) * 0.5;
            let gallery = Footprint { r0: library.r1 - 0.5, r1: fp.r0 + 0.5, f0: mid - 1.6, f1: mid + 1.6 };
            annex.reserves.push(Reserve {
                module: ServiceModule::TeachingBuilding,
                fp,
                extra: Extra::Detached { height: height - FLOOR_M, gallery, raised: false },
            });
            grounds.quad = Some(Footprint { r0: body.r0 + w + 3.0, r1: body.r1 - w - 3.0, f0: library.f1 + 3.0, f1: body.f0 - 3.0 });
            let side = 5.0;
            let mid = (library.f0 + library.f1) * 0.5;
            tower_at = Some((Footprint { r0: -side * 0.5, r1: side * 0.5, f0: mid - side * 0.5, f1: mid + side * 0.5 }, height + dice.range(8.0, 11.0)));
        } else if school {
            // Ailes autour de la cour, préau contre le corps sur rue. Lycée et
            // collège : gymnase au fond de la cour, terrain à droite.
            let w = (body.width() * 0.16).clamp(8.0, 10.0);
            let wing_height = (height - FLOOR_M).max(FLOOR_M);
            let mut court_end = rear.max(body.f0 - 24.0);
            if sporty && body.f0 - rear > 22.0 {
                let gym = Footprint { r0: body.r0, r1: (body.r0 + 22.0).min(body.r1), f0: rear, f1: rear + 14.0 };
                grounds.gym = Some((gym, 8.0));
                court_end = court_end.max(gym.f1 + 2.0);
            }
            wings.push((Footprint { r0: body.r0, r1: body.r0 + w, f0: court_end, f1: body.f0 + 0.5 }, wing_height));
            if !sporty {
                wings.push((Footprint { r0: body.r1 - w, r1: body.r1, f0: court_end, f1: body.f0 + 0.5 }, wing_height));
            }
            let right = if sporty { body.r1 } else { body.r1 - w };
            let play = Footprint { r0: body.r0 + w, r1: right, f0: court_end, f1: body.f0 };
            // Modules : derrière la cour, à côté du gymnase s'il y en a un ;
            // sinon le fond de la cour, entre les deux ailes.
            let module = if kind == ServiceKind::College { ServiceModule::TeachingBuilding } else { ServiceModule::ClassroomWing };
            if module.fits(kind) {
                let fp = match grounds.gym {
                    Some((gym, _)) => Footprint { r0: gym.r1 + 3.0, r1: body.r1, f0: rear, f1: court_end - 2.0 },
                    None => Footprint { r0: play.r0, r1: play.r1, f0: court_end, f1: court_end + 8.0 },
                };
                let extra = if module == ServiceModule::TeachingBuilding {
                    let r = (fp.r0 + fp.r1) * 0.5;
                    Extra::Detached { height, gallery: Footprint { r0: r - 1.5, r1: r + 1.5, f0: fp.f1 - 0.5, f1: body.f0 + 0.5 }, raised: true }
                } else {
                    Extra::Wing { height: wing_height, cells: false }
                };
                annex.reserves.push(Reserve { module, fp, extra });
            }
            grounds.playground = Some(play);
            grounds.porch = Some(Footprint { r0: (axis - 6.0).max(play.r0), r1: (axis + 6.0).min(play.r1), f0: body.f0 - 5.0, f1: body.f0 });
            if sporty {
                grounds.field = Some(Footprint { r0: body.r1 + 4.0, r1: hw - 2.5, f0: -lot.back + 2.5, f1: lot.ahead - 3.0 });
            }
        } else if aid {
            Self::aid_layout(kind, lot, &body, height, classic, &mut dice, &mut wings, &mut annex);
            // Hélistation (règles 41) : plate-forme sur le toit du corps,
            // vers la gauche (le mât est à droite), au-dessus du faîte.
            if matches!(kind, ServiceKind::PoliceStation | ServiceKind::PoliceHeadquarters | ServiceKind::FireStation) {
                let radius = (body.width().min(body.depth()) * 0.42).clamp(3.5, 5.5);
                let r = if body.width() > 2.0 * radius + 8.0 { body.r0 + radius + 1.0 } else { (body.r0 + body.r1) * 0.5 };
                let f = (body.f0 + body.f1) * 0.5;
                let rise = roof.map_or(0.0, |(_, pitch)| body.depth() * 0.5 * pitch.tan());
                let pad = Pad { at: [r, f], radius, roof: Some(height + rise) };
                let fp = Footprint { r0: r - radius, r1: r + radius, f0: f - radius, f1: f + radius };
                annex.reserves.push(Reserve { module: ServiceModule::Helipad, fp, extra: Extra::Pad(pad) });
            }
        } else if works {
            Self::works_layout(kind, lot, &body, &mut dice, &mut annex);
        } else if depot {
            let gable = roof.map(|r| r.0);
            Self::depot_layout(kind, lot, &body, district, cladding, gable, &mut dice, &mut annex);
        } else if grand && body.f0 - rear > 8.0 {
            let wing_height = height - FLOOR_M;
            let w = (body.width() * 0.2).clamp(7.0, 11.0);
            if kind == ServiceKind::CityHall {
                wings.push((Footprint { r0: body.r0, r1: body.r0 + w, f0: rear, f1: body.f0 + 0.5 }, wing_height));
                wings.push((Footprint { r0: body.r1 - w, r1: body.r1, f0: rear, f1: body.f0 + 0.5 }, wing_height));
            } else {
                wings.push((Footprint { r0: -w * 0.6, r1: w * 0.6, f0: rear.max(body.f0 - 14.0), f1: body.f0 + 0.5 }, wing_height));
            }
        }
        let tower = tower_at.or_else(|| {
            (kind == ServiceKind::CityHall).then(|| {
                let side = if classic { 5.2 } else { 4.4 };
                let mid = (body.f0 + body.f1) * 0.5;
                let fp = Footprint { r0: -side * 0.5, r1: side * 0.5, f0: mid - side * 0.5, f1: mid + side * 0.5 };
                (fp, height + dice.range(9.0, 12.0) + if classic { 0.0 } else { 6.0 })
            })
        });
        let flags = match kind {
            ServiceKind::CityHall | ServiceKind::University => 3,
            ServiceKind::ElementarySchool | ServiceKind::HighSchool | ServiceKind::College => 1,
            ServiceKind::CentralBank | ServiceKind::WelfareOffice => 1,
            ServiceKind::PoliceStation | ServiceKind::Prison | ServiceKind::FireStation => 1,
            ServiceKind::PoliceHeadquarters => 2,
            _ => 0,
        };
        let icon = match kind {
            ServiceKind::PostOffice => MAIL,
            ServiceKind::WelfareOffice | ServiceKind::EmergencyShelter => SHELTER,
            ServiceKind::MedicalClinic | ServiceKind::Hospital => CROSS,
            ServiceKind::FireHouse | ServiceKind::FireStation | ServiceKind::FireHelicopterDepot => FLAME,
            ServiceKind::PoliceStation | ServiceKind::PoliceHeadquarters | ServiceKind::Prison => SHIELD,
            ServiceKind::BusDepot | ServiceKind::BusStation => BUS,
            ServiceKind::TramDepot | ServiceKind::SubwayStation => TRAIN,
            ServiceKind::TaxiDepot | ServiceKind::ParkingHall | ServiceKind::AutomatedParking => CAR,
            ServiceKind::RoadMaintenance => CONE,
            ServiceKind::ParkMaintenance => TREE,
            ServiceKind::PostSorting => MAIL,
            ServiceKind::RecyclingCenter => CYCLE,
            ServiceKind::TransformerStation | ServiceKind::BatteryStorage => BOLT,
            _ if works => DROP,
            _ if school => CAP,
            _ => TEMPLE,
        };
        Some(Self {
            kind,
            district,
            seed,
            facade,
            blind,
            accent,
            roof,
            body,
            height,
            raise,
            centre,
            centre_height,
            portico,
            canopy,
            wings,
            tower,
            yard: kind == ServiceKind::PostOffice || depot || (aid && !matches!(kind, ServiceKind::MedicalClinic | ServiceKind::Hospital)),
            flags,
            icon,
            grounds,
            axis,
            annex,
            bare,
        })
    }

    /// Local technique d'un petit ouvrage, face à la rue.
    fn works_hut(kind: ServiceKind, lot: &Lot) -> Footprint {
        let (hw, ahead) = (lot.half_width, lot.ahead);
        match kind {
            ServiceKind::WaterTower => Footprint { r0: -2.2, r1: 2.2, f0: -1.0, f1: 3.4 },
            ServiceKind::WaterPumpingStation => Footprint { r0: -hw + 3.0, r1: 1.0, f0: ahead - 12.0, f1: ahead - 3.5 },
            ServiceKind::GroundwaterPump => Footprint { r0: -4.0, r1: 4.0, f0: ahead - 10.0, f1: ahead - 4.0 },
            ServiceKind::SewageOutlet => Footprint { r0: -hw + 2.5, r1: -hw + 9.5, f0: ahead - 9.0, f1: ahead - 3.5 },
            _ => Footprint { r0: -hw + 2.5, r1: -hw + 10.0, f0: ahead - 9.5, f1: ahead - 3.5 },
        }
    }

    /// Petits ouvrages : équipements, clôture.
    fn works_layout(kind: ServiceKind, lot: &Lot, hut: &Footprint, dice: &mut Dice, annex: &mut Annex) {
        let (hw, back) = (lot.half_width, lot.back);
        let fence = Footprint { r0: -hw + 0.4, r1: hw - 0.4, f0: -back + 0.4, f1: lot.ahead - 0.6 };
        annex.fence = Some(fence);
        let works = match kind {
            ServiceKind::WaterTower => Works::WaterTower { at: [0.0, -2.0], shaft: 1.8, tank: 5.2, low: dice.range(19.0, 22.0), high: dice.range(25.0, 27.0) },
            ServiceKind::WaterPumpingStation => {
                let radius = ((hw - hut.r1 - 3.0) * 0.5).min(back + hut.f0 - 1.0).min(7.0);
                Works::Reservoir { at: [hut.r1 + 1.5 + radius, -back + radius + 2.0], radius }
            }
            ServiceKind::GroundwaterPump => {
                let f = -back + 4.0;
                Works::Wells(vec![[-hw + 4.0, f], [0.0, f - 1.0], [hw - 4.0, f]])
            }
            ServiceKind::TransformerStation => {
                let (r0, r1) = (hut.r1 + 3.0, hw - 3.0);
                let n = ((r1 - r0) / 6.5).floor().max(1.0) as u32;
                let units = (0..n).map(|k| [r0 + (r1 - r0) * (k as f32 + 0.5) / n as f32, lot.ahead - 9.0]).collect();
                Works::Transformers { units, gantry: (r0 - 1.0, r1 + 1.0, -back + 3.0) }
            }
            ServiceKind::BatteryStorage => {
                let (r0, r1) = (hut.r1 + 4.2, hw - 2.0);
                let n = ((r1 - r0 + 0.8) / 6.8).floor().max(1.0) as u32;
                let mut units = Vec::new();
                let mut f = lot.ahead - 4.0;
                while f - 2.5 > -back + 1.5 {
                    for k in 0..n {
                        let r = r0 + 6.8 * k as f32;
                        units.push(Footprint { r0: r, r1: r + 6.0, f0: f - 2.5, f1: f });
                    }
                    f -= 5.0;
                }
                Works::Batteries(units)
            }
            _ => {
                let channel = Footprint { r0: hut.r1 + 3.0, r1: hut.r1 + 7.0, f0: -back + 0.4, f1: hut.f1 - 1.0 };
                Works::Outlet { channel }
            }
        };
        // Modules des ouvrages (règles 39).
        let mid = |fp: &Footprint| [(fp.r0 + fp.r1) * 0.5, (fp.f0 + fp.f1) * 0.5];
        match kind {
            ServiceKind::GroundwaterPump => {
                let fp = Footprint { r0: -hw + 1.5, r1: -hw + 6.5, f0: hut.f0 - 1.0, f1: hut.f0 + 3.0 };
                let pipe = ([fp.r1, mid(&fp)[1]], [hut.r0, mid(&fp)[1]]);
                annex.reserves.push(Reserve { module: ServiceModule::ExtraPump, fp, extra: Extra::Hut { height: 2.6, pipe } });
            }
            ServiceKind::WaterPumpingStation => {
                let fp = Footprint { r0: hut.r0 + 1.0, r1: hut.r0 + 8.0, f0: -back + 1.5, f1: -back + 8.0 };
                let pipe = ([mid(&fp)[0], fp.f1], [mid(&fp)[0], hut.f0]);
                annex.reserves.push(Reserve { module: ServiceModule::ExtraPump, fp, extra: Extra::Hut { height: 3.2, pipe } });
            }
            ServiceKind::WaterTower => {
                let (radius, at) = (1.9, [hw - 2.6, -back + 2.6]);
                let fp = Footprint { r0: at[0] - radius, r1: at[0] + radius, f0: at[1] - radius, f1: at[1] + radius };
                annex.reserves.push(Reserve { module: ServiceModule::SecondTank, fp, extra: Extra::Tank { at, radius, height: 7.0 } });
            }
            ServiceKind::BatteryStorage => {
                // Quatre conteneurs en long, derrière le local.
                let units: Vec<Footprint> = [(-hw + 2.8, -4.5), (-hw + 6.0, -4.5), (-hw + 2.8, -11.0), (-hw + 6.0, -11.0)]
                    .iter()
                    .map(|&(r0, f0)| Footprint { r0, r1: r0 + 2.5, f0, f1: f0 + 6.0 })
                    .collect();
                let fp = units.iter().fold(units[0], |a, u| Footprint { r0: a.r0.min(u.r0), r1: a.r1.max(u.r1), f0: a.f0.min(u.f0), f1: a.f1.max(u.f1) });
                annex.reserves.push(Reserve { module: ServiceModule::ContainerRow, fp, extra: Extra::Containers(units) });
            }
            _ => {}
        }
        annex.yard = Some(Self::works_yard(kind, lot, hut, &fence, &works, dice));
        annex.taken.push(Footprint { r0: -hw, r1: hw, f0: -back, f1: lot.ahead });
        annex.works = Some(works);
    }

    /// Cour d'un petit ouvrage : piste du portail (au local, ou le long du
    /// local quand il borde la rue), plaques de terre là où l'on manœuvre,
    /// herbes au pied de la clôture, du local et entre les ornières.
    fn works_yard(kind: ServiceKind, lot: &Lot, hut: &Footprint, fence: &Footprint, works: &Works, dice: &mut Dice) -> Yard {
        let axis = (hut.r0 + hut.r1) * 0.5;
        let gravel = dice.pick(&[[1.0, 1.45, 1.9], [1.05, 1.45, 1.8], [0.95, 1.42, 1.9]]);
        let lane = match kind {
            ServiceKind::WaterTower | ServiceKind::SewageOutlet => (axis, hut.f1),
            ServiceKind::WaterPumpingStation => (hut.r1 + 2.0, hut.f0 + 2.0),
            _ => (hut.r1 + 2.0, hut.f0 - 2.0),
        };
        let (f0, f1) = (lane.1, lot.ahead);
        // Ornières et bande herbeuse : des tronçons de largeur inégale.
        let mut ruts = Vec::new();
        let mut ridge = Vec::new();
        for side in [-0.8f32, 0.8] {
            let mut f = f0;
            while f < f1 {
                let next = (f + dice.range(1.5, 3.5)).min(f1);
                let (half, shift) = (dice.range(0.18, 0.28), dice.range(-0.06, 0.06));
                let r = lane.0 + side + shift;
                ruts.push(Footprint { r0: r - half, r1: r + half, f0: f, f1: next });
                f = next;
            }
        }
        let mut f = f0 + dice.range(0.3, 1.5);
        while f < f1 - 0.5 {
            let next = (f + dice.range(1.0, 4.0)).min(f1);
            let half = dice.range(0.15, 0.3);
            ridge.push(Footprint { r0: lane.0 - half, r1: lane.0 + half, f0: f, f1: next });
            f = next + dice.range(0.4, 2.0);
        }
        let shape = |dice: &mut Dice| std::array::from_fn(|_| dice.range(0.55, 1.0));
        // Terre tassée : au bout de la piste (demi-tour), à l'entrée, et
        // quelques plaques çà et là.
        let inner = grow(fence, -0.8);
        let mut worn = Vec::new();
        let mut spot = |dice: &mut Dice, c: [f32; 2], rad: f32| {
            let rad = rad.min(inner.width() * 0.5).min(inner.depth() * 0.5);
            let c = [c[0].clamp(inner.r0 + rad, inner.r1 - rad), c[1].clamp(inner.f0 + rad, inner.f1 - rad)];
            worn.push((c, rad, shape(dice)));
        };
        spot(dice, [lane.0, f0 + 0.8], 3.0);
        let r = lane.0 + dice.range(-0.5, 0.5);
        spot(dice, [r, lot.ahead], 2.0);
        for _ in 0..dice.range(3.0, 6.0) as u32 {
            let rad = dice.range(1.0, 2.4);
            let c = [dice.range(inner.r0, inner.r1), dice.range(inner.f0, inner.f1)];
            spot(dice, c, rad);
        }
        // Herbes : au pied de la clôture (hors portail et canal), du local,
        // et sur la bande du milieu entre les ornières ; par petits groupes.
        let channel = match works {
            Works::Outlet { channel } => Some((channel.r0 - 0.8, channel.r1 + 0.8)),
            _ => None,
        };
        let mut weeds = Vec::new();
        let mut weed = |dice: &mut Dice, at: [f32; 2], spread: f32| {
            for k in 0..1 + dice.next() % 3 {
                let a = dice.range(0.0, std::f32::consts::TAU);
                let d = if k == 0 { 0.0 } else { dice.range(0.25, 0.6) * spread };
                let height = dice.range(0.35, 0.75);
                let seed = dice.next();
                weeds.push(([at[0] + d * a.cos(), at[1] + d * a.sin()], height, seed));
            }
        };
        let edges = [
            ((fence.r0, fence.f0 + 0.35), (fence.r1, fence.f0 + 0.35)),
            ((fence.r0 + 0.35, fence.f0), (fence.r0 + 0.35, fence.f1)),
            ((fence.r1 - 0.35, fence.f0), (fence.r1 - 0.35, fence.f1)),
            ((fence.r0, fence.f1 - 0.35), (fence.r1, fence.f1 - 0.35)),
        ];
        for (k, ((ra, fa), (rb, fb))) in edges.into_iter().enumerate() {
            let len = (rb - ra).hypot(fb - fa);
            let mut t = dice.range(1.0, 5.0);
            while t < len - 1.0 {
                let at = [ra + (rb - ra) * t / len, fa + (fb - fa) * t / len];
                let gate = k == 3 && (at[0] - lane.0).abs() < 3.2;
                let canal = k == 0 && channel.is_some_and(|(a, b)| (a..b).contains(&at[0]));
                if !gate && !canal && dice.chance(0.6) {
                    weed(dice, at, 0.5);
                }
                t += dice.range(3.0, 7.0);
            }
        }
        for at in [[hut.r0 - 0.35, hut.f0 + 1.0], [hut.r0 - 0.35, hut.f1 - 1.2], [axis + dice.range(-2.0, 2.0), hut.f0 - 0.35]] {
            if dice.chance(0.6) && (fence.r0..fence.r1).contains(&at[0]) && (fence.f0..fence.f1).contains(&at[1]) {
                weed(dice, at, 0.4);
            }
        }
        for band in &ridge {
            if dice.chance(0.7) {
                let f = dice.range(band.f0, band.f1).min(fence.f1 - 1.2);
                weed(dice, [lane.0, f], 0.2);
            }
        }
        weeds.truncate(36);
        Yard { gravel, lane, ruts, ridge, worn, weeds }
    }

    /// Dépôts et halles : halle, cour, véhicules, annexes.
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    fn depot_layout(
        kind: ServiceKind,
        lot: &Lot,
        body: &Footprint,
        district: District,
        cladding: Skin,
        gable: Option<Skin>,
        dice: &mut Dice,
        annex: &mut Annex,
    ) {
        let hw = lot.half_width;
        let (rear, ahead) = (-lot.back + 2.5, lot.ahead);
        // Toit de halle du quartier : sheds en brique, deux pans en pierre et
        // en enduit, plat dans le moderne.
        let roof = match (district, gable) {
            (District::Modern, _) | (_, None) => HallRoof::Flat,
            (District::Brick, _) => HallRoof::Sheds,
            (_, Some(skin)) => HallRoof::Gable(skin),
        };
        // La halle occupe la droite du bureau, du fond jusqu'à `f1`.
        let hall = |f1: f32| Footprint { r0: body.r1 + 2.5, r1: hw - 2.5, f0: rear, f1 };
        let paint = |dice: &mut Dice, choices: &[[f32; 3]]| dice.pick(choices);
        match kind {
            ServiceKind::BusDepot => {
                // Remise supplémentaire (règles 39) : deux travées à droite.
                let mut fp = hall(body.f1 - 9.0);
                let more = Footprint { r0: fp.r1 - 13.6, ..fp };
                fp.r1 = more.r0;
                let doors = ((fp.width() / 6.5).floor() as u32).max(2);
                let mut g = Garage::new(fp, 8.0, doors, [0.82, 0.83, 0.85], cladding);
                (g.roof, g.open, g.door_height) = (roof, true, 4.6);
                annex.garage = Some(g);
                annex.aprons.push(Footprint { r0: fp.r0, r1: fp.r1, f0: fp.f1, f1: ahead });
                let colour = paint(dice, &[[0.2, 0.45, 0.8], [0.85, 0.2, 0.18], [0.25, 0.6, 0.35]]);
                // Deux bus sortent de la halle.
                let pitch = (fp.width() - 0.6) / doors as f32;
                for k in [0, doors - 1] {
                    let r = fp.r0 + 0.3 + pitch * (k as f32 + 0.5);
                    annex.vehicles.push(Vehicle::bus([r, fp.f1 + 3.0], colour));
                }
                let hall = Garage { fp: more, doors: 2, ..g };
                let apron = Footprint { f0: more.f1, f1: ahead, ..more };
                let vehicles = vec![Vehicle::bus([more.r0 + 0.3 + (more.width() - 0.6) * 0.75, more.f1 + 3.0], colour)];
                annex.reserves.push(Reserve {
                    module: ServiceModule::DepotHall,
                    fp: more,
                    extra: Extra::Garage { garage: hall, apron: Some(apron), vehicles, rails: Vec::new() },
                });
                // Remisage derrière le bureau.
                let bays = Footprint { r0: body.r0, r1: body.r1, f0: rear, f1: body.f0 - 2.0 };
                if bays.depth() >= 13.0 {
                    annex.bays = Some((bays, 3.6, 13.0));
                    annex.aprons.push(bays);
                    let n = ((bays.width() - 0.6) / 3.6).floor() as u32;
                    for k in 0..n {
                        annex.vehicles.push(Vehicle::bus([bays.r0 + 0.3 + 3.6 * (k as f32 + 0.5), bays.f0 + 6.8], colour));
                    }
                }
            }
            ServiceKind::TramDepot => {
                // Remise supplémentaire (règles 39) : deux voies à droite.
                let mut fp = hall(body.f1 - 6.0);
                let more = Footprint { r0: fp.r1 - 16.6, ..fp };
                fp.r1 = more.r0;
                let doors = ((fp.width() / 8.0).floor() as u32).max(2);
                let mut g = Garage::new(fp, 9.0, doors, [0.2, 0.2, 0.22], cladding);
                (g.roof, g.open, g.door_height) = (HallRoof::Vault, true, 5.2);
                annex.garage = Some(g);
                annex.aprons.push(Footprint { r0: fp.r0, r1: fp.r1, f0: fp.f1, f1: ahead });
                let pitch = (fp.width() - 0.6) / doors as f32;
                let colour = paint(dice, &[[0.15, 0.55, 0.5], [0.85, 0.75, 0.2], [0.8, 0.2, 0.2]]);
                for k in 0..doors {
                    let r = fp.r0 + 0.3 + pitch * (k as f32 + 0.5);
                    annex.rails.push((r, fp.f1, ahead));
                    if k % 2 == 0 {
                        annex.vehicles.push(Vehicle { at: [r, fp.f1 + 1.0], along: true, size: [20.0, 2.4, 3.4], tint: colour });
                    }
                }
                let hall = Garage { fp: more, doors: 2, ..g };
                let apron = Footprint { f0: more.f1, f1: ahead, ..more };
                let step = (more.width() - 0.6) / 2.0;
                let rails: Vec<f32> = (0..2).map(|k| more.r0 + 0.3 + step * (k as f32 + 0.5)).collect();
                let vehicles = vec![Vehicle { at: [rails[1], more.f1 + 1.0], along: true, size: [20.0, 2.4, 3.4], tint: colour }];
                annex.reserves.push(Reserve {
                    module: ServiceModule::DepotHall,
                    fp: more,
                    extra: Extra::Garage { garage: hall, apron: Some(apron), vehicles, rails },
                });
            }
            ServiceKind::BusStation => {
                // Quais couverts à droite du bâtiment voyageurs.
                let zone = Footprint { r0: body.r1 + 2.5, r1: hw - 1.5, f0: rear, f1: ahead };
                annex.aprons.push(zone);
                let roof = Footprint { r0: zone.r0 + 1.0, r1: zone.r1 - 1.0, f0: rear + 3.0, f1: body.f1 };
                annex.shelter = Some((roof, 5.5));
                let n = ((roof.width() / 7.0).floor() as u32).max(1);
                let pitch = roof.width() / n as f32;
                let colour = paint(dice, &[[0.95, 0.95, 0.95], [0.25, 0.6, 0.35], [0.2, 0.45, 0.8]]);
                for k in 0..n {
                    let r = roof.r0 + pitch * k as f32;
                    annex.islands.push(Footprint { r0: r + 0.3, r1: r + 2.3, f0: roof.f0 + 1.0, f1: roof.f1 - 1.0 });
                    annex.vehicles.push(Vehicle::bus([r + 2.3 + 2.2, roof.f1 - 8.0], colour));
                }
            }
            ServiceKind::TaxiDepot => {
                // Carport à droite, deux rangées de taxis.
                let zone = Footprint { r0: body.r1 + 2.0, r1: hw - 2.0, f0: rear, f1: body.f1 };
                annex.aprons.push(Footprint { f1: ahead, ..zone });
                annex.shelter = Some((zone, 3.2));
                let n = ((zone.width() - 0.6) / 2.6).floor() as u32;
                for (k, f) in (0..n).flat_map(|k| [(k, zone.f0 + 2.8), (k, zone.f1 - 2.8)]) {
                    if dice.chance(0.8) {
                        annex.vehicles.push(Vehicle::car([zone.r0 + 0.3 + 2.6 * (k as f32 + 0.5), f], [0.95, 0.78, 0.15]));
                    }
                }
                annex.bays = Some((zone, 2.6, 5.0));
                // Remise supplémentaire (règles 39) : carport derrière les bureaux.
                let fp = Footprint { r0: body.r0, r1: body.r1, f0: rear, f1: body.f0 - 2.0 };
                let n = ((fp.width() - 0.6) / 2.6).floor() as u32;
                let vehicles = (0..n).map(|k| Vehicle::car([fp.r0 + 0.3 + 2.6 * (k as f32 + 0.5), fp.f0 + 2.8], [0.95, 0.78, 0.15])).collect();
                annex.reserves.push(Reserve { module: ServiceModule::DepotHall, fp, extra: Extra::Carport { height: 3.2, vehicles } });
            }
            ServiceKind::RoadMaintenance | ServiceKind::ParkMaintenance => {
                let road = kind == ServiceKind::RoadMaintenance;
                // Garage d'engins (règles 39) : une travée à droite.
                let mut fp = hall(body.f1 - 8.0);
                let more = Footprint { r0: fp.r1 - 8.0, ..fp };
                if road {
                    fp.r1 = more.r0;
                }
                let doors = ((fp.width() / 6.0).floor() as u32).clamp(2, 3);
                let tint = if road { [0.95, 0.5, 0.1] } else { [0.3, 0.55, 0.3] };
                let mut g = Garage::new(fp, 7.0, doors, tint, cladding);
                g.roof = roof;
                annex.garage = Some(g);
                annex.aprons.push(Footprint { r0: fp.r0, r1: fp.r1, f0: fp.f1, f1: ahead });
                annex
                    .vehicles
                    .push(Vehicle::truck([fp.r0 + fp.width() / doors as f32 * 0.5, fp.f1 + 5.0], if road { [0.95, 0.55, 0.12] } else { [0.35, 0.6, 0.32] }));
                if road {
                    let garage = Garage { fp: more, doors: 1, ..g };
                    let apron = Footprint { f0: more.f1, f1: ahead, ..more };
                    let vehicles = vec![Vehicle::truck([(more.r0 + more.r1) * 0.5, more.f1 + 5.0], [0.95, 0.55, 0.12])];
                    annex.reserves.push(Reserve {
                        module: ServiceModule::MachineGarage,
                        fp: more,
                        extra: Extra::Garage { garage, apron: Some(apron), vehicles, rails: Vec::new() },
                    });
                }
                // Derrière le bureau : dôme à sel, ou serre.
                let back = Footprint { r0: body.r0, r1: body.r1, f0: rear, f1: body.f0 - 2.0 };
                if road {
                    let radius = (back.width().min(back.depth()) * 0.5 - 0.5).min(6.5);
                    if radius > 3.0 {
                        annex.dome = Some(([(back.r0 + back.r1) * 0.5, (back.f0 + back.f1) * 0.5], radius));
                    }
                } else if back.depth() > 5.0 {
                    annex.greenhouse = Some(grow(&back, -0.5));
                }
                annex.taken.push(back);
            }
            ServiceKind::PostSorting => {
                let fp = hall(body.f1 - 9.0);
                let doors = ((fp.width() / 4.5).floor() as u32).max(3);
                let mut g = Garage::new(fp, 9.0, doors, [0.95, 0.78, 0.2], cladding);
                g.door_height = 3.6;
                annex.garage = Some(g);
                annex.aprons.push(Footprint { r0: fp.r0, r1: fp.r1, f0: fp.f1, f1: ahead });
                let pitch = (fp.width() - 0.6) / doors as f32;
                for k in (0..doors).filter(|k| k % 2 == 1) {
                    annex.vehicles.push(Vehicle::truck([fp.r0 + 0.3 + pitch * (k as f32 + 0.5), fp.f1 + 4.2], [0.95, 0.78, 0.2]));
                }
            }
            ServiceKind::RecyclingCenter => {
                // Halle au milieu, cases à matériaux à droite.
                let bins = Footprint { r0: hw - 15.0, r1: hw - 2.0, f0: rear, f1: body.f1 - 2.0 };
                let fp = Footprint { r0: body.r1 + 2.5, r1: bins.r0 - 3.0, f0: rear, f1: body.f1 - 8.0 };
                let mut g = Garage::new(fp, 9.0, 2, [0.2, 0.2, 0.22], cladding);
                (g.roof, g.open) = (roof, true);
                annex.garage = Some(g);
                annex.aprons.push(Footprint { r0: fp.r0, r1: hw - 2.0, f0: rear, f1: ahead });
                annex.vehicles.push(Vehicle::truck([fp.r0 + fp.width() * 0.25, fp.f1 + 5.0], [0.3, 0.6, 0.32]));
                let colours = [[0.42, 0.62, 0.45], [0.78, 0.74, 0.6], [0.55, 0.56, 0.6], [0.88, 0.7, 0.3]];
                let n = ((bins.depth() / 7.0).floor() as u32).clamp(1, 4);
                let step = bins.depth() / n as f32;
                for k in 0..n {
                    let f0 = bins.f0 + step * k as f32;
                    annex.heaps.push((Footprint { r0: bins.r0, r1: bins.r1, f0, f1: f0 + step }, colours[k as usize % colours.len()]));
                }
                annex.taken.push(bins);
                // Module : garage de bennes derrière les bureaux, aire vers
                // la cour.
                let fp = Footprint { r0: body.r0, r1: (body.r0 + 14.0).min(body.r1), f0: rear, f1: rear + 12.0 };
                let garage = Garage::new(fp, 6.0, 3, [0.25, 0.55, 0.3], cladding);
                let apron = Footprint { r0: fp.r0, r1: fp.r1 + 2.5, f0: fp.f1, f1: body.f0 - 1.0 };
                let vehicles = vec![Vehicle::truck([fp.r0 + fp.width() * 0.25, fp.f1 + 5.0], [0.25, 0.55, 0.3])];
                annex.reserves.push(Reserve {
                    module: ServiceModule::GarbageGarage,
                    fp,
                    extra: Extra::Garage { garage, apron: Some(apron), vehicles, rails: Vec::new() },
                });
            }
            ServiceKind::ParkingHall => {
                annex.stack = Some(4);
                annex.aprons.push(Footprint { r0: -hw, r1: hw, f0: body.f1, f1: ahead });
                for k in 0..6 {
                    if dice.chance(0.7) {
                        let r = body.r0 + 4.0 + (body.width() - 8.0) * k as f32 / 5.0;
                        let tint = paint(dice, &[[0.8, 0.2, 0.18], [0.2, 0.3, 0.6], [0.9, 0.9, 0.9], [0.2, 0.2, 0.22]]);
                        annex.vehicles.push(Vehicle::car([r, body.f0 + 5.0], tint));
                    }
                }
            }
            ServiceKind::SubwayStation => {
                annex.plaza = true;
                annex.kiosk = Some(Footprint { r0: body.r1 + 2.0, r1: body.r1 + 6.0, f0: body.f0 - 1.0, f1: body.f1 });
            }
            _ => {}
        }
        if let Some(g) = annex.garage {
            annex.taken.push(g.fp);
        }
        if let Some((fp, _)) = annex.shelter {
            annex.taken.push(fp);
        }
        let parked = annex.vehicles.iter().map(|v| {
            let (hr, hf) = if v.along { (v.size[1], v.size[0]) } else { (v.size[0], v.size[1]) };
            Footprint { r0: v.at[0] - hr * 0.5, r1: v.at[0] + hr * 0.5, f0: v.at[1] - hf * 0.5, f1: v.at[1] + hf * 0.5 }
        });
        annex.taken.extend(parked.collect::<Vec<_>>());
        if annex.plaza {
            annex.taken.push(Footprint { r0: -hw, r1: hw, f0: -lot.back, f1: ahead });
        }
    }

    /// Soins et secours : ce qui s'ajoute au corps sur rue.
    #[allow(clippy::too_many_arguments)]
    fn aid_layout(
        kind: ServiceKind,
        lot: &Lot,
        body: &Footprint,
        height: f32,
        classic: bool,
        dice: &mut Dice,
        wings: &mut Vec<(Footprint, f32)>,
        annex: &mut Annex,
    ) {
        let hw = lot.half_width;
        let rear = -lot.back + 3.0;
        // Parking derrière, s'il y a la place d'une rangée.
        let parking = |r0: f32, r1: f32| {
            let fp = Footprint { r0, r1, f0: -lot.back + 2.0, f1: body.f0 - 2.0 };
            (fp.depth() >= 5.5 && fp.width() >= 8.0).then_some(fp)
        };
        match kind {
            ServiceKind::Hospital => {
                // Barre haute au fond du socle, hélistation sur son toit.
                let slab = Footprint { r0: -hw * 0.5, r1: hw * 0.5, f0: body.f0, f1: body.f0 + (body.depth() * 0.6).min(14.0) };
                let top = FLOOR_M * (6.0 + dice.range(0.0, 2.99).floor());
                annex.slab = Some((slab, top));
                annex.pads.push(Pad { at: [0.0, (slab.f0 + slab.f1) * 0.5], radius: (slab.depth() * 0.42).min(5.5), roof: Some(top) });
                // Aile de soins derrière, parking à côté.
                if body.f0 - rear > 10.0 {
                    wings.push((Footprint { r0: hw * 0.15, r1: body.r1, f0: rear, f1: body.f0 + 0.5 }, height + FLOOR_M));
                }
                // Modules : seconde barre de chambres derrière à gauche ;
                // garage d'ambulances sur rue, à côté des urgences.
                let ward = Footprint { r0: body.r0, r1: body.r0 + 20.0, f0: body.f0 - 14.5, f1: body.f0 + 0.5 };
                annex.reserves.push(Reserve { module: ServiceModule::WardWing, fp: ward, extra: Extra::Wing { height: FLOOR_M * 5.0, cells: false } });
                annex.parking = parking(ward.r1 + 2.0, hw * 0.15 - 3.0);
                Self::street_garage(ServiceModule::AmbulanceGarage, lot, body, 3, annex);
                // Urgences : auvent au bout de la façade.
                let depth = (lot.ahead - body.f1 - 1.0).min(6.0);
                annex.emergency = Some(Footprint { r0: body.r1 - 11.0, r1: body.r1 - 1.0, f0: body.f1, f1: body.f1 + depth });
            }
            ServiceKind::EmergencyShelter => {
                // Halle de stockage à côté des bureaux, sirène sur le toit.
                let fp = Footprint { r0: body.r1 + 1.5, r1: hw - 2.5, f0: body.f0 + 1.0, f1: body.f1 - 2.0 };
                annex.garage = Some(Garage::new(fp, 6.5, 2, [0.95, 0.55, 0.15], SANDWICH));
                annex.aprons.push(Footprint { r0: fp.r0, r1: fp.r1, f0: fp.f1, f1: lot.ahead });
                annex.parking = parking(-hw + 2.0, hw - 2.0);
                annex.mast = Some(([body.r0 + 2.5, body.f0 + 2.5], 5.0));
            }
            ServiceKind::MedicalClinic | ServiceKind::PoliceStation => {
                // Modules : aile basse derrière à gauche (consultations ou
                // cellules), garage sur rue à droite du corps.
                let (module, garage, extra) = if kind == ServiceKind::MedicalClinic {
                    (ServiceModule::ConsultationWing, ServiceModule::AmbulanceGarage, Extra::Wing { height: FLOOR_M, cells: false })
                } else {
                    (ServiceModule::CellBlock, ServiceModule::PatrolGarage, Extra::Wing { height: FLOOR_M * 2.0, cells: true })
                };
                let wing = Footprint { r0: body.r0, r1: body.r0 + 10.0, f0: -lot.back + 2.0, f1: body.f0 + 0.5 };
                annex.reserves.push(Reserve { module, fp: wing, extra });
                Self::street_garage(garage, lot, body, 2, annex);
                annex.parking = parking(wing.r1 + 2.0, hw - 2.0);
                if kind == ServiceKind::PoliceStation {
                    annex.stripe = Some([0.16, 0.24, 0.52]);
                    annex.mast = Some(([body.r1 - 2.0, body.f0 + 2.0], 7.0));
                }
            }
            ServiceKind::PoliceHeadquarters => {
                // Ailes en U, parking dans la cour.
                let w = (body.width() * 0.2).clamp(7.0, 11.0);
                if body.f0 - rear > 8.0 {
                    let wing = height - FLOOR_M;
                    wings.push((Footprint { r0: body.r0, r1: body.r0 + w, f0: rear, f1: body.f0 + 0.5 }, wing));
                    wings.push((Footprint { r0: body.r1 - w, r1: body.r1, f0: rear, f1: body.f0 + 0.5 }, wing));
                }
                annex.parking = parking(body.r0 + w + 2.0, body.r1 - w - 2.0);
                // Garage de patrouille au fond de la cour, portes vers le
                // parking, qui recule d'autant.
                if let Some(mut p) = annex.parking {
                    let fp = Footprint { r0: p.r0, r1: p.r1, f0: p.f0, f1: p.f0 + 8.0 };
                    p.f0 = fp.f1 + 1.0;
                    annex.parking = (p.depth() >= 5.5).then_some(p);
                    let garage = Garage::new(fp, 4.6, 4, [0.16, 0.24, 0.52], SANDWICH);
                    let vehicles = vec![Vehicle::car([fp.r0 + fp.width() * 0.3, fp.f1 + 2.0], [0.92, 0.93, 0.95])];
                    annex.reserves.push(Reserve {
                        module: ServiceModule::PatrolGarage,
                        fp,
                        extra: Extra::Garage { garage, apron: None, vehicles, rails: Vec::new() },
                    });
                }
                annex.stripe = Some([0.16, 0.24, 0.52]);
                annex.mast = Some(([body.r1 - 3.0, (body.f0 + body.f1) * 0.5], 12.0));
            }
            ServiceKind::FireHouse | ServiceKind::FireStation => {
                let Some(garage) = annex.garage else { return };
                // Aire devant les portes, tour de séchage derrière les bureaux.
                annex.aprons.push(Footprint { r0: garage.fp.r0, r1: garage.fp.r1, f0: garage.fp.f1, f1: lot.ahead });
                let side = if kind == ServiceKind::FireHouse { 3.6 } else { 4.2 };
                let fp = Footprint { r0: body.r1 - side, r1: body.r1, f0: body.f0 - side, f1: body.f0 };
                if fp.f0 > -lot.back + 1.5 {
                    annex.hose = Some((fp, height + dice.range(7.0, 10.0)));
                }
            }
            ServiceKind::FireHelicopterDepot => {
                // Hangar au fond à gauche, deux aires à droite.
                let fp = Footprint { r0: body.r0, r1: 2.0, f0: rear, f1: (rear + 18.0).min(body.f0 - 8.0) };
                annex.garage = Some(Garage::new(fp, 9.0, 2, [0.8, 0.14, 0.12], SANDWICH));
                annex.aprons.push(Footprint { r0: fp.r0, r1: fp.r1, f0: fp.f1, f1: body.f0 - 1.0 });
                let zone = Footprint { r0: 3.0, r1: hw - 2.0, f0: -lot.back + 2.0, f1: lot.ahead - 3.0 };
                annex.aprons.push(zone);
                let radius = (zone.width() * 0.42).min(7.0);
                let r = (zone.r0 + zone.r1) * 0.5;
                for f in [zone.f1 - radius - 1.0, zone.f0 + radius + 1.0] {
                    annex.pads.push(Pad { at: [r, f], radius, roof: None });
                }
            }
            ServiceKind::Prison => {
                // Enceinte derrière le bâtiment d'accueil ; bâtiments de
                // cellules en T, cours de promenade de part et d'autre.
                let wall = Footprint { r0: -hw + 3.0, r1: hw - 3.0, f0: -lot.back + 3.0, f1: body.f0 };
                annex.enclosure = Some((wall, 6.0));
                let inner = grow(&wall, -6.0);
                let cells = FLOOR_M * if classic { 3.0 } else { 4.0 };
                let bar = Footprint { r0: inner.r0 + 4.0, r1: inner.r1 - 4.0, f0: inner.f0, f1: inner.f0 + 12.0 };
                let stem = Footprint { r0: -6.0, r1: 6.0, f0: bar.f1 - 0.5, f1: (bar.f1 + 18.0).min(inner.f1 - 4.0) };
                wings.push((bar, cells));
                wings.push((stem, cells));
                for (r0, r1) in [(inner.r0, stem.r0 - 4.0), (stem.r1 + 4.0, inner.r1)] {
                    annex.yards.push(Footprint { r0, r1, f0: bar.f1 + 4.0, f1: inner.f1 });
                }
            }
            _ => {}
        }
    }

    /// Garage de module sur rue, à droite du corps, aire jusqu'au trottoir
    /// et un véhicule garé devant.
    fn street_garage(module: ServiceModule, lot: &Lot, body: &Footprint, doors: u32, annex: &mut Annex) {
        let fp = Footprint { r0: body.r1 + 1.5, r1: lot.half_width - 2.0, f0: body.f1 - 14.0, f1: body.f1 - 2.0 };
        let fp = Footprint { f0: fp.f0.max(body.f0), ..fp };
        let (doors_tint, van) = match module {
            ServiceModule::PatrolGarage => ([0.16, 0.24, 0.52], [0.92, 0.93, 0.95]),
            _ => ([0.92, 0.93, 0.95], [0.95, 0.95, 0.9]),
        };
        let garage = Garage::new(fp, 5.0, doors, doors_tint, SANDWICH);
        let apron = Footprint { r0: fp.r0, r1: fp.r1, f0: fp.f1, f1: lot.ahead };
        let r = fp.r0 + (fp.width() - 0.6) / doors as f32 * 0.5 + 0.3;
        let vehicles = vec![Vehicle::van([r, fp.f1 + 3.4], van)];
        annex.reserves.push(Reserve { module, fp, extra: Extra::Garage { garage, apron: Some(apron), vehicles, rails: Vec::new() } });
    }

    /// Arbres plantés sur la parcelle : droite et avant depuis le bord de la
    /// rue (m), comme `ServiceDesign::trees`.
    #[must_use]
    pub fn trees(&self, lot: &Lot) -> Vec<[f32; 2]> {
        let hw = lot.half_width;
        let mut spots = Vec::new();
        // Pelouses latérales : un arbre devant, un derrière.
        for (lawn, r) in [(self.body.r0 + hw, (-hw + self.body.r0) * 0.5), (hw - self.body.r1, (self.body.r1 + hw) * 0.5)] {
            if lawn >= 2.8 {
                spots.push([r, self.body.f1 - 2.0]);
                if !self.yard {
                    spots.push([r, self.body.f0 + 3.0]);
                }
            }
        }
        // Jardin derrière : une rangée, si la place le permet.
        let rear = self.wings.iter().map(|w| w.0.f0).fold(self.body.f0, f32::min);
        if !self.yard && rear + lot.back > 9.0 {
            let f = (-lot.back + rear) * 0.5;
            let n = (self.body.width() / 12.0).floor().max(1.0) as u32;
            for k in 0..n {
                spots.push([self.body.r0 + self.body.width() * (k as f32 + 0.5) / n as f32, f]);
            }
        }
        // Campus : un arbre à chaque coin de la pelouse.
        if let Some(q) = self.grounds.quad {
            for (r, f) in [(q.r0 + 3.0, q.f0 + 3.0), (q.r1 - 3.0, q.f0 + 3.0), (q.r0 + 3.0, q.f1 - 3.0), (q.r1 - 3.0, q.f1 - 3.0)] {
                spots.push([r, f]);
            }
        }
        // Rien sur la cour, le terrain, ni dans un bâtiment.
        let g = &self.grounds;
        let a = &self.annex;
        let emergency = a.emergency.map(|e| Footprint { f1: lot.ahead, ..e });
        let taken: Vec<Footprint> = [Some(self.body), Some(self.centre), g.playground, g.field, g.gym.map(|x| x.0), g.porch]
            .into_iter()
            .chain([a.garage.map(|x| x.fp), a.slab.map(|x| x.0), a.hose.map(|x| x.0), a.parking, a.enclosure.map(|x| x.0), emergency])
            .flatten()
            .chain(self.wings.iter().map(|w| w.0))
            .chain(a.aprons.iter().copied())
            .chain(a.taken.iter().copied())
            .chain(a.reserves.iter().flat_map(Reserve::areas))
            .map(|fp| grow(&fp, 1.5))
            .collect();
        spots
            .into_iter()
            .filter(|[r, f]| r.abs() < hw - 1.0 && *f > -lot.back + 1.0 && !taken.iter().any(|t| t.r0 < *r && *r < t.r1 && t.f0 < *f && *f < t.f1))
            .map(|[r, f]| [r, f - lot.ahead])
            .collect()
    }

    /// Dessine le bâtiment et le sol de sa parcelle, modules construits
    /// compris.
    pub fn push(&self, world: &World, mesh: &mut UrbanMesh, lot: &Lot, modules: &sim_core::Modules) {
        self.ground(world, mesh, lot);
        for r in self.built(modules) {
            self.module_ground(world, mesh, lot, r);
        }
        self.push_building(world, mesh, lot);
        self.push_modules(world, mesh, lot, modules);
    }

    /// Le bâtiment seul (fantôme, vignettes, cible de démolition).
    /// Hélistations (lot A6a) : centre du marquage (monde, hauteur de
    /// l'aire), comme les dessine `aid_buildings`.
    #[must_use]
    pub fn helipads(&self, world: &World, lot: &Lot, modules: &sim_core::Modules) -> Vec<[f32; 3]> {
        let floor = service_floor(world, lot);
        let level = floor + self.raise;
        let bought = self.built(modules).filter_map(|r| if let Extra::Pad(pad) = &r.extra { Some(pad) } else { None });
        self.annex
            .pads
            .iter()
            .chain(bought)
            .map(|pad| {
                let c = lot.at(pad.at[0], pad.at[1]);
                let y = match pad.roof {
                    Some(h) => level + h + 1.1,
                    None => crate::nature::ground_altitude_m(world, c[0], c[1]).max(floor - 0.3) + 0.16,
                };
                [c[0], y + 0.03, c[1]]
            })
            .collect()
    }

    pub fn push_building(&self, world: &World, mesh: &mut UrbanMesh, lot: &Lot) {
        let near = !lot.far;
        let mut dice = Dice(self.seed ^ 0xC1C1);
        let floor = service_floor(world, lot);
        let level = floor + self.raise;
        if self.bare {
            self.aid_buildings(world, mesh, lot, floor, level, near);
            self.depot_buildings(mesh, lot, floor, near);
            self.works_buildings(world, mesh, lot, floor, near);
            return;
        }
        // Socle (perron compris).
        for fp in [self.body, self.centre].iter().chain(self.wings.iter().map(|w| &w.0)) {
            plinth(world, mesh, lot, fp, level);
        }
        // Ailes : murs percés, toit plat.
        for (fp, h) in &self.wings {
            self.block(mesh, lot, fp, (level, level + h), level, self.facade, None, false);
            // Aile parallèle à la rue (bibliothèque du campus) : le toit du
            // quartier ; les autres, en retour, un toit plat.
            match self.roof.filter(|_| fp.width() > fp.depth() * 1.5) {
                Some(((layer, tint), pitch)) => pitched_roof(mesh, lot, fp, level + h, pitch, true, layer, tint, self.blind.0, self.blind.1, level),
                None => flat_roof(mesh, lot, fp, level + h, near.then_some(&mut dice)),
            }
        }
        // Corps sur rue, façade coupée par l'avant-corps.
        let eave = level + self.height;
        self.block(mesh, lot, &self.body, (level, eave), level, self.facade, Some((self.centre.r0, self.centre.r1)), near);
        match self.roof {
            Some(((layer, tint), pitch)) => {
                pitched_roof(mesh, lot, &self.body, eave, pitch, true, layer, tint, self.blind.0, self.blind.1, level);
                if near {
                    // Corniche sous le toit.
                    let c = grow(&self.body, 0.25);
                    cuboid(mesh, lot, &c, eave - 0.4, eave, self.accent.0, self.accent.0, self.accent.1);
                }
            }
            None => flat_roof(mesh, lot, &self.body, eave, near.then_some(&mut dice)),
        }
        // Avant-corps.
        let top = level + self.centre_height;
        self.block(mesh, lot, &self.centre, (level, top), level, self.accent, None, near);
        let cap = grow(&self.centre, 0.3);
        cuboid(mesh, lot, &cap, top, top + 0.5, Layer::Concrete, Layer::FlatRoof, [0.92, 0.91, 0.88]);
        if self.roof.is_some() && self.portico.is_none() {
            pediment(mesh, lot, (self.centre.r0 - 0.2, self.centre.r1 + 0.2), self.centre.f1 + 0.2, 2.0, top + 0.5, self.accent, self.roof_skin());
        }
        if let Some(p) = self.portico {
            self.portico(mesh, lot, &p, floor, level, near);
        }
        if let Some((fp, h)) = self.tower {
            self.tower(mesh, lot, &fp, (eave, level + h), level, near, true);
        }
        self.school_buildings(world, mesh, lot, floor, near);
        self.aid_buildings(world, mesh, lot, floor, level, near);
        self.depot_buildings(mesh, lot, floor, near);
        if !near {
            return;
        }
        // Entrée : portes, pictogramme, marquise, marches.
        let door_f = self.centre.f1;
        let x = self.axis;
        for r in [x - 0.8, x + 0.8] {
            front_door(mesh, lot, r, door_f, level);
        }
        match self.portico {
            Some(p) => badge(mesh, lot, x, p.fp.f1 + 0.25, level + p.height + 0.1, 0.75, self.icon),
            None => badge(mesh, lot, x, door_f + 0.12, level + 3.9, 1.2, self.icon),
        }
        if let Some(tint) = self.canopy {
            let fp = Footprint { r0: x - 3.2, r1: x + 3.2, f0: door_f, f1: door_f + 2.6 };
            cuboid(mesh, lot, &fp, level + 3.2, level + 3.45, Layer::Plaster, Layer::Plaster, tint);
            let under: Vec<[f32; 3]> = fp.corners(lot).iter().map(|p| [p[0], level + 3.2, p[1]]).collect();
            mesh.surface(&under, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], Layer::Plaster, [0.9, 0.9, 0.9], [0.0, -1.0, 0.0]);
            for r in [x - 2.9, x + 2.9] {
                let p = lot.at(r, door_f + 2.3);
                tube(mesh, [p[0], level, p[1]], [p[0], level + 3.2, p[1]], 0.07, Layer::Concrete, [0.3, 0.32, 0.35]);
            }
        }
        let landing = self.portico.map_or(door_f, |p| p.fp.f1);
        steps(mesh, lot, (x - 3.6, x + 3.6), landing, floor, self.raise);
        self.flags(world, mesh, lot, floor);
        // Bancs et jardinières sur le parvis.
        let kit = Kit::get();
        let spare = lot.ahead - landing - self.raise / 0.4 * 0.45;
        if spare > 3.5 && self.annex.garage.is_none() && self.annex.emergency.is_none() && (x.abs() + 8.0) < lot.half_width {
            let f = landing + self.raise / 0.4 * 0.45 + spare * 0.45;
            for s in [-1.0f32, 1.0] {
                place(mesh, lot, kit.part("sol.bac"), &Spot::ground([x + s * 5.5, f], [0.0, 1.0], floor - 0.3), None);
                place(mesh, lot, kit.part("sol.banc"), &Spot::ground([x + s * 7.5, f], [0.0, 1.0], floor - 0.3), None);
            }
        }
    }

    fn roof_skin(&self) -> Skin {
        self.roof.map_or((Layer::Zinc, [0.86, 0.9, 0.96]), |r| r.0)
    }

    /// Sol de la parcelle : parvis pavé devant, pelouses (ou cour de service).
    fn ground(&self, world: &World, mesh: &mut UrbanMesh, lot: &Lot) {
        let hw = lot.half_width;
        let front = self.body.f1;
        let lawn = (Layer::Lawn, LAWN_TINT);
        let back = if self.yard { YARD } else { lawn };
        let band = self.centre.width() * 0.5 + 2.5;
        let (b0, b1) = ((self.axis - band).max(-hw), (self.axis + band).min(hw));
        patch(world, mesh, lot, Footprint { r0: b0, r1: b1, f0: front, f1: lot.ahead }, PAVING, 0.09);
        for (r0, r1) in [(-hw, b0), (b1, hw)] {
            patch(world, mesh, lot, Footprint { r0, r1, f0: front, f1: lot.ahead }, lawn, 0.09);
        }
        patch(world, mesh, lot, Footprint { r0: -hw, r1: hw, f0: -lot.back, f1: front }, back, 0.09);
        if self.annex.plaza {
            patch(world, mesh, lot, Footprint { r0: -hw, r1: hw, f0: -lot.back, f1: lot.ahead }, PAVING, 0.11);
        }
        if let (Some(fence), Some(yard)) = (self.annex.fence, &self.annex.yard) {
            self.yard_ground(world, mesh, lot, &fence, yard);
        }
        self.school_grounds(world, mesh, lot);
        self.aid_grounds(world, mesh, lot);
    }

    /// Cour d'un petit ouvrage : gravier gris, plaques de terre, piste du
    /// portail au local creusée de deux ornières, bande herbeuse au milieu.
    fn yard_ground(&self, world: &World, mesh: &mut UrbanMesh, lot: &Lot, fence: &Footprint, yard: &Yard) {
        patch(world, mesh, lot, *fence, (Layer::Gravel, yard.gravel), 0.11);
        let (r, f0) = yard.lane;
        let band = Footprint { r0: r - 1.3, r1: r + 1.3, f0, f1: lot.ahead };
        patch(world, mesh, lot, band, (Layer::Works, [1.3, 1.85, 2.2]), 0.15);
        if lot.far {
            return;
        }
        for (c, radius, shape) in &yard.worn {
            blotch(world, mesh, lot, *c, radius * 1.25, shape, (Layer::Works, [1.45, 2.05, 2.4]), 0.12);
            blotch(world, mesh, lot, *c, *radius, shape, (Layer::Works, [1.1, 1.6, 1.9]), 0.13);
        }
        for rut in &yard.ruts {
            patch(world, mesh, lot, *rut, (Layer::Works, [0.75, 1.05, 1.25]), 0.17);
        }
        for strip in &yard.ridge {
            patch(world, mesh, lot, *strip, (Layer::Lawn, [0.5, 0.6, 0.42]), 0.17);
        }
    }

    /// Murs d'un bloc ; `gap` : morceau de la façade avant caché par
    /// l'avant-corps.
    #[allow(clippy::too_many_arguments)]
    fn block(&self, mesh: &mut UrbanMesh, lot: &Lot, fp: &Footprint, (y0, y1): (f32, f32), base: f32, skin: Skin, gap: Option<(f32, f32)>, deep: bool) {
        let mut front = vec![(fp.r0, fp.r1)];
        if let Some((a, b)) = gap {
            front = vec![(fp.r0, a), (b, fp.r1)];
        }
        for (a, b) in front {
            self.wall(mesh, lot, [a, fp.f1], [b, fp.f1], (y0, y1), base, [0.0, 1.0], skin, deep);
        }
        self.wall(mesh, lot, [fp.r0, fp.f0], [fp.r1, fp.f0], (y0, y1), base, [0.0, -1.0], skin, false);
        self.wall(mesh, lot, [fp.r1, fp.f0], [fp.r1, fp.f1], (y0, y1), base, [1.0, 0.0], skin, false);
        self.wall(mesh, lot, [fp.r0, fp.f0], [fp.r0, fp.f1], (y0, y1), base, [-1.0, 0.0], skin, false);
    }

    /// Un mur : fenêtres en travées entières, creusées de près sur rue ;
    /// mur plein s'il est trop court.
    #[allow(clippy::too_many_arguments)]
    fn wall(&self, mesh: &mut UrbanMesh, lot: &Lot, a: [f32; 2], b: [f32; 2], (y0, y1): (f32, f32), base: f32, out: [f32; 2], skin: Skin, deep: bool) {
        let (p, q) = (lot.at(a[0], a[1]), lot.at(b[0], b[1]));
        let o = [lot.right[0] * out[0] + lot.front[0] * out[1], lot.right[1] * out[0] + lot.front[1] * out[1]];
        let length = (p[0] - q[0]).hypot(p[1] - q[1]);
        let plain = if skin.0 == self.accent.0 { self.blind_of_accent() } else { self.blind };
        if length < bay_m(skin.0) * 0.55 || y1 - y0 < 1.5 {
            mesh.wall(p, q, y0, y1, base, plain.0, plain.1, o);
        } else if deep {
            deep_wall(mesh, p, q, (y0, y1), base, skin.0, skin.1, o, plain);
        } else {
            fitted_wall(mesh, p, q, y0, y1, base, skin.0, skin.1, o);
        }
    }

    fn blind_of_accent(&self) -> Skin {
        match self.accent.0 {
            Layer::CurtainWall => (Layer::Concrete, [0.9, 0.9, 0.88]),
            _ => (Layer::Plaster, STONE_TINT),
        }
    }

    /// Colonnes, entablement et fronton devant l'avant-corps.
    fn portico(&self, mesh: &mut UrbanMesh, lot: &Lot, p: &Portico, floor: f32, level: f32, near: bool) {
        let fp = p.fp;
        let stone = self.blind_of_accent();
        // Estrade du portique, au niveau du perron.
        cuboid(mesh, lot, &fp, floor - 0.3, level, Layer::Concrete, Layer::Sidewalk, [0.88, 0.87, 0.84]);
        let top = level + p.height;
        let beam = Footprint { r0: fp.r0 - 0.2, r1: fp.r1 + 0.2, f0: fp.f0, f1: fp.f1 + 0.2 };
        cuboid(mesh, lot, &beam, top, top + 1.0, stone.0, stone.0, stone.1);
        let under: Vec<[f32; 3]> = beam.corners(lot).iter().map(|q| [q[0], top, q[1]]).collect();
        mesh.surface(&under, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], stone.0, stone.1, [0.0, -1.0, 0.0]);
        pediment(mesh, lot, (beam.r0, beam.r1), beam.f1, fp.depth() + 0.4, top + 1.0, stone, self.roof_skin());
        if !near {
            return;
        }
        let f = fp.f1 - 0.6;
        for k in 0..p.columns {
            let r = fp.r0 + 0.5 + (fp.width() - 1.0) * k as f32 / (p.columns - 1) as f32;
            let c = lot.at(r, f);
            let base = Footprint { r0: r - 0.45, r1: r + 0.45, f0: f - 0.45, f1: f + 0.45 };
            cuboid(mesh, lot, &base, level, level + 0.3, stone.0, stone.0, stone.1);
            tube(mesh, [c[0], level + 0.3, c[1]], [c[0], top - 0.3, c[1]], 0.34, stone.0, stone.1);
            cuboid(mesh, lot, &base, top - 0.3, top, stone.0, stone.0, stone.1);
        }
    }

    /// Beffroi : fût, horloges, toit en pavillon (ou plat, moderne).
    #[allow(clippy::too_many_arguments)]
    fn tower(&self, mesh: &mut UrbanMesh, lot: &Lot, fp: &Footprint, (y0, y1): (f32, f32), base: f32, near: bool, clocks: bool) {
        let stone = self.blind_of_accent();
        self.block(mesh, lot, fp, (y0, y1), base, stone, None, false);
        let cap = grow(fp, 0.3);
        cuboid(mesh, lot, &cap, y1, y1 + 0.5, stone.0, stone.0, stone.1);
        match self.roof {
            Some(((layer, tint), _)) => pitched_roof(mesh, lot, &grow(fp, 0.1), y1 + 0.5, 1.05, true, layer, tint, stone.0, stone.1, base),
            None => flat_roof(mesh, lot, fp, y1 + 0.5, None),
        }
        if !near || !clocks {
            return;
        }
        // Une horloge par face, sous la corniche.
        let mid = [(fp.r0 + fp.r1) * 0.5, (fp.f0 + fp.f1) * 0.5];
        let half = fp.width() * 0.5 + 0.06;
        for out in [[0.0f32, 1.0], [0.0, -1.0], [1.0, 0.0], [-1.0, 0.0]] {
            clock(mesh, lot, [mid[0] + out[0] * half, mid[1] + out[1] * half], out, y1 - 2.2, 1.3);
        }
    }

    /// Cour, terrain et pelouse du campus (sol, au-dessus du sol de base).
    fn school_grounds(&self, world: &World, mesh: &mut UrbanMesh, lot: &Lot) {
        let g = &self.grounds;
        if let Some(play) = g.playground {
            patch(world, mesh, lot, play, (Layer::Asphalt, [0.82, 0.82, 0.84]), 0.12);
            if !lot.far && play.width() > 18.0 && play.depth() > 11.0 {
                // Terrain de basket peint au milieu de la cour.
                let (cr, cf) = ((play.r0 + play.r1) * 0.5, (play.f0 + play.f1) * 0.5 - 1.0);
                let court = Footprint { r0: cr - 7.5, r1: cr + 7.5, f0: cf - 4.0, f1: cf + 4.0 };
                lines(world, mesh, lot, &court, 0.15);
            }
        }
        if let Some(field) = g.field {
            patch(world, mesh, lot, field, (Layer::Plaster, [0.72, 0.36, 0.3]), 0.12);
            let grass = grow(&field, -2.5);
            patch(world, mesh, lot, grass, (Layer::Lawn, [0.5, 0.8, 0.42]), 0.14);
            if !lot.far {
                lines(world, mesh, lot, &grow(&grass, -1.0), 0.16);
            }
        }
        if let Some(quad) = g.quad {
            patch(world, mesh, lot, quad, (Layer::Lawn, [0.52, 0.78, 0.46]), 0.12);
            // Allées en croix.
            let (cr, cf) = ((quad.r0 + quad.r1) * 0.5, (quad.f0 + quad.f1) * 0.5);
            patch(world, mesh, lot, Footprint { r0: cr - 1.5, r1: cr + 1.5, f0: quad.f0 - 3.0, f1: quad.f1 + 3.0 }, PAVING, 0.15);
            patch(world, mesh, lot, Footprint { r0: quad.r0 - 3.0, r1: quad.r1 + 3.0, f0: cf - 1.5, f1: cf + 1.5 }, PAVING, 0.15);
        }
    }

    /// Gymnase, préau, paniers et buts.
    fn school_buildings(&self, world: &World, mesh: &mut UrbanMesh, lot: &Lot, floor: f32, near: bool) {
        let g = &self.grounds;
        if let Some((fp, h)) = g.gym {
            // Halle : soubassement du quartier, bardage au-dessus, toit plat.
            plinth(world, mesh, lot, &fp, floor);
            let cladding = if self.district == District::Modern { (Layer::Sandwich, [0.86, 0.88, 0.9]) } else { (Layer::BrickWorks, WHITE) };
            self.block(mesh, lot, &fp, (floor, floor + h), floor, cladding, None, false);
            flat_roof(mesh, lot, &fp, floor + h, None);
            if near {
                // Bandeau vitré en haut des longs côtés.
                for (f, out) in [(fp.f1 + 0.02, 1.0f32), (fp.f0 - 0.02, -1.0)] {
                    let (a, b) = (lot.at(fp.r0 + 1.0, f), lot.at(fp.r1 - 1.0, f));
                    mesh.wall(a, b, floor + h - 2.2, floor + h - 0.8, floor, Layer::CurtainWall, [0.8, 0.84, 0.9], [lot.front[0] * out, lot.front[1] * out]);
                }
            }
        }
        if !near {
            return;
        }
        let post = [0.32, 0.34, 0.37];
        if let Some(fp) = g.porch {
            let roof = Footprint { r0: fp.r0, r1: fp.r1, f0: fp.f0, f1: fp.f1 - 0.1 };
            cuboid(mesh, lot, &roof, floor + 3.2, floor + 3.45, Layer::Concrete, Layer::MetalRoof, [0.86, 0.87, 0.88]);
            let under: Vec<[f32; 3]> = roof.corners(lot).iter().map(|p| [p[0], floor + 3.2, p[1]]).collect();
            mesh.surface(&under, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], Layer::Plaster, [0.9, 0.9, 0.9], [0.0, -1.0, 0.0]);
            let n = (fp.width() / 4.0).round().max(1.0) as u32;
            for k in 0..=n {
                let p = lot.at(fp.r0 + 0.3 + (fp.width() - 0.6) * k as f32 / n as f32, fp.f0 + 0.3);
                tube(mesh, [p[0], floor, p[1]], [p[0], floor + 3.2, p[1]], 0.1, Layer::Concrete, post);
            }
        }
        if let Some(play) = g.playground.filter(|p| p.width() > 18.0 && p.depth() > 11.0) {
            let (cr, cf) = ((play.r0 + play.r1) * 0.5, (play.f0 + play.f1) * 0.5 - 1.0);
            for s in [-1.0f32, 1.0] {
                let r = cr + s * 7.9;
                let p = lot.at(r, cf);
                tube(mesh, [p[0], floor, p[1]], [p[0], floor + 3.3, p[1]], 0.07, Layer::Concrete, post);
                let board = Footprint { r0: r - s * 0.35 - 0.04, r1: r - s * 0.35 + 0.04, f0: cf - 0.9, f1: cf + 0.9 };
                cuboid(mesh, lot, &board, floor + 2.9, floor + 3.95, Layer::Plaster, Layer::Plaster, WHITE);
            }
        }
        if let Some(field) = g.field {
            // Buts aux deux bouts, dans la longueur du terrain.
            let grass = grow(&field, -3.5);
            let long = grass.depth() > grass.width();
            let cr = (grass.r0 + grass.r1) * 0.5;
            let cf = (grass.f0 + grass.f1) * 0.5;
            for end in [-1.0f32, 1.0] {
                let ends = |t: f32| {
                    if long { lot.at(cr + t, if end < 0.0 { grass.f0 } else { grass.f1 }) } else { lot.at(if end < 0.0 { grass.r0 } else { grass.r1 }, cf + t) }
                };
                let (a, b) = (ends(-2.5), ends(2.5));
                let y = crate::nature::ground_altitude_m(world, a[0], a[1]).max(floor - 0.3);
                tube(mesh, [a[0], y, a[1]], [a[0], y + 2.3, a[1]], 0.06, Layer::Plaster, WHITE);
                tube(mesh, [b[0], y, b[1]], [b[0], y + 2.3, b[1]], 0.06, Layer::Plaster, WHITE);
                tube(mesh, [a[0], y + 2.3, a[1]], [b[0], y + 2.3, b[1]], 0.06, Layer::Plaster, WHITE);
            }
        }
    }

    /// Aires, parking, allée des urgences, hélistations au sol, cours de
    /// promenade.
    fn aid_grounds(&self, world: &World, mesh: &mut UrbanMesh, lot: &Lot) {
        let a = &self.annex;
        let near = !lot.far;
        for fp in &a.aprons {
            patch(world, mesh, lot, *fp, (Layer::Concrete, [0.78, 0.78, 0.76]), 0.12);
        }
        if let Some(fp) = a.parking {
            patch(world, mesh, lot, fp, (Layer::Asphalt, [0.74, 0.74, 0.76]), 0.12);
            if near {
                stalls(world, mesh, lot, &fp);
            }
        }
        if let Some(e) = a.emergency {
            patch(world, mesh, lot, Footprint { r0: e.r0, r1: e.r1, f0: e.f0, f1: lot.ahead }, (Layer::Asphalt, [0.74, 0.74, 0.76]), 0.12);
        }
        if let (Some((fp, pitch, length)), true) = (a.bays, near) {
            bays(world, mesh, lot, &fp, pitch, length);
        }
        for &(r, f0, f1) in &a.rails {
            // Plateforme du tram, deux rails.
            ground_patch(world, mesh, lot, &Footprint { r0: r - 1.3, r1: r + 1.3, f0, f1 }, Layer::Concrete, [0.6, 0.6, 0.6], 0.14);
            if near {
                for s in [-0.72f32, 0.72] {
                    ground_patch(world, mesh, lot, &Footprint { r0: r + s - 0.05, r1: r + s + 0.05, f0, f1 }, Layer::Concrete, [0.35, 0.33, 0.32], 0.16);
                }
            }
        }
        for y in &a.yards {
            patch(world, mesh, lot, *y, (Layer::Asphalt, [0.8, 0.8, 0.82]), 0.12);
            if near && y.width() > 17.0 && y.depth() > 10.0 {
                let (cr, cf) = ((y.r0 + y.r1) * 0.5, (y.f0 + y.f1) * 0.5);
                lines(world, mesh, lot, &Footprint { r0: cr - 7.5, r1: cr + 7.5, f0: cf - 4.0, f1: cf + 4.0 }, 0.15);
            }
        }
        for pad in a.pads.iter().filter(|p| p.roof.is_none()) {
            let c = lot.at(pad.at[0], pad.at[1]);
            let y = crate::nature::ground_altitude_m(world, c[0], c[1]).max(service_floor(world, lot) - 0.3) + 0.16;
            helipad(mesh, lot, pad, y, near);
        }
    }

    /// Remise : volume bardé, toit de halle, portes sectionnelles.
    fn garage(&self, world: &World, mesh: &mut UrbanMesh, lot: &Lot, g: &Garage, floor: f32, near: bool) {
        plinth(world, mesh, lot, &g.fp, floor);
        let eave = floor + g.height;
        self.block(mesh, lot, &g.fp, (floor, eave), floor, g.cladding, None, false);
        match g.roof {
            HallRoof::Flat => flat_roof(mesh, lot, &g.fp, eave, None),
            HallRoof::Gable((layer, tint)) => pitched_roof(mesh, lot, &g.fp, eave, 0.3, false, layer, tint, g.cladding.0, g.cladding.1, floor),
            HallRoof::Sheds => sheds(mesh, lot, &g.fp, eave, g.cladding),
            HallRoof::Vault => vault(mesh, lot, &g.fp, eave, g.cladding),
        }
        if near {
            // Portes sectionnelles (ou baies ouvertes), linteau sombre au-dessus.
            let pitch = (g.fp.width() - 0.6) / g.doors as f32;
            let high = g.door_height;
            for k in 0..g.doors {
                let r0 = g.fp.r0 + 0.3 + pitch * k as f32 + 0.35;
                let door = Footprint { r0, r1: r0 + pitch - 0.7, f0: g.fp.f1, f1: g.fp.f1 + 0.06 };
                let (layer, tint) = if g.open { (Layer::Plaster, [0.12, 0.12, 0.13]) } else { (Layer::Siding, g.tint) };
                cuboid(mesh, lot, &door, floor, floor + high, layer, layer, tint);
            }
            let lintel = Footprint { r0: g.fp.r0, r1: g.fp.r1, f0: g.fp.f1, f1: g.fp.f1 + 0.1 };
            cuboid(mesh, lot, &lintel, floor + high + 0.3, floor + high + 0.75, Layer::Plaster, Layer::Plaster, [0.3, 0.32, 0.35]);
        }
    }

    /// Modules construits : leur sol d'abord (aires), puis leurs volumes.
    fn built<'a>(&'a self, modules: &'a sim_core::Modules) -> impl Iterator<Item = &'a Reserve> + 'a {
        self.annex.reserves.iter().filter(|r| modules.has(r.module))
    }

    /// Volumes des modules construits (sans leur sol).
    pub fn push_modules(&self, world: &World, mesh: &mut UrbanMesh, lot: &Lot, modules: &sim_core::Modules) {
        for r in self.built(modules) {
            self.module_building(world, mesh, lot, r);
        }
    }

    /// Un module seul, son aire comprise (fantôme de la fiche) ; `false` s'il
    /// n'a pas de place sur ce service.
    pub fn push_module(&self, world: &World, mesh: &mut UrbanMesh, lot: &Lot, module: ServiceModule) -> bool {
        let Some(r) = self.annex.reserves.iter().find(|r| r.module == module) else { return false };
        self.module_ground(world, mesh, lot, r);
        self.module_building(world, mesh, lot, r);
        true
    }

    fn module_ground(&self, world: &World, mesh: &mut UrbanMesh, lot: &Lot, r: &Reserve) {
        match &r.extra {
            Extra::Garage { apron: Some(apron), rails, .. } => {
                patch(world, mesh, lot, *apron, (Layer::Concrete, [0.78, 0.78, 0.76]), 0.13);
                for &x in rails {
                    let (f0, f1) = (r.fp.f1, lot.ahead);
                    ground_patch(world, mesh, lot, &Footprint { r0: x - 1.3, r1: x + 1.3, f0, f1 }, Layer::Concrete, [0.6, 0.6, 0.6], 0.14);
                    if !lot.far {
                        for side in [-0.72f32, 0.72] {
                            ground_patch(
                                world,
                                mesh,
                                lot,
                                &Footprint { r0: x + side - 0.05, r1: x + side + 0.05, f0, f1 },
                                Layer::Concrete,
                                [0.35, 0.33, 0.32],
                                0.16,
                            );
                        }
                    }
                }
            }
            Extra::Carport { .. } => patch(world, mesh, lot, r.fp, (Layer::Asphalt, [0.74, 0.74, 0.76]), 0.13),
            _ => {}
        }
    }

    /// Volume d'un module, dans la peau du bâtiment.
    fn module_building(&self, world: &World, mesh: &mut UrbanMesh, lot: &Lot, r: &Reserve) {
        let near = !lot.far;
        let floor = service_floor(world, lot);
        let level = floor + self.raise;
        let fp = &r.fp;
        // De loin, un module n'est qu'un volume et son toit.
        if !near {
            if let Extra::Wing { height, .. } | Extra::Detached { height, .. } = &r.extra {
                let skin = if matches!(r.extra, Extra::Wing { cells: true, .. }) { self.blind } else { self.facade };
                cuboid(mesh, lot, fp, level, level + height, skin.0, Layer::FlatRoof, skin.1);
            }
            match &r.extra {
                Extra::Garage { garage: g, .. } => cuboid(mesh, lot, fp, floor, floor + g.height, g.cladding.0, Layer::FlatRoof, g.cladding.1),
                Extra::Carport { height, .. } => {
                    cuboid(mesh, lot, fp, floor + height, floor + height + 0.35, Layer::Concrete, Layer::MetalRoof, [0.86, 0.87, 0.88])
                }
                Extra::Hut { height, .. } => cuboid(mesh, lot, fp, floor - 0.3, floor + height, self.blind.0, Layer::FlatRoof, self.blind.1),
                Extra::Tank { at, radius, height } => {
                    drum(mesh, lot, *at, (*radius, *radius), (floor - 0.3, floor + height), 8, (Layer::Concrete, [0.9, 0.9, 0.88]))
                }
                Extra::Containers(units) => {
                    for u in units {
                        cuboid(mesh, lot, u, floor - 0.3, floor + 2.6, Layer::Concrete, Layer::FlatRoof, [0.92, 0.92, 0.9]);
                    }
                }
                Extra::Pad(pad) => self.roof_pad(mesh, lot, pad, level, false),
                _ => {}
            }
            return;
        }
        match &r.extra {
            Extra::Wing { height, cells } => {
                plinth(world, mesh, lot, fp, level);
                let top = level + height;
                let skin = if *cells { self.blind } else { self.facade };
                self.block(mesh, lot, fp, (level, top), level, skin, None, false);
                flat_roof(mesh, lot, fp, top, None);
                if *cells && near {
                    // Fentes des cellules, à chaque niveau, sur les faces libres.
                    let dark = [0.12, 0.12, 0.14];
                    let levels = (height / FLOOR_M).round().max(1.0) as u32;
                    for k in 0..levels {
                        let (y0, y1) = (level + k as f32 * FLOOR_M + 1.0, level + k as f32 * FLOOR_M + 2.2);
                        let n = (fp.width() / 2.4).floor().max(1.0) as u32;
                        for i in 0..n {
                            let x = fp.r0 + fp.width() * (i as f32 + 0.5) / n as f32;
                            let slit = Footprint { r0: x - 0.15, r1: x + 0.15, f0: fp.f0 - 0.06, f1: fp.f0 + 0.02 };
                            cuboid(mesh, lot, &slit, y0, y1, Layer::Plaster, Layer::Plaster, dark);
                        }
                        let n = ((fp.depth() - 1.0) / 2.4).floor().max(1.0) as u32;
                        for i in 0..n {
                            let f = fp.f0 + (fp.depth() - 1.0) * (i as f32 + 0.5) / n as f32;
                            for (a, b) in [(fp.r0 - 0.06, fp.r0 + 0.02), (fp.r1 - 0.02, fp.r1 + 0.06)] {
                                let slit = Footprint { r0: a, r1: b, f0: f - 0.15, f1: f + 0.15 };
                                cuboid(mesh, lot, &slit, y0, y1, Layer::Plaster, Layer::Plaster, dark);
                            }
                        }
                    }
                }
            }
            Extra::Detached { height, gallery, raised } => {
                plinth(world, mesh, lot, fp, level);
                let top = level + height;
                self.block(mesh, lot, fp, (level, top), level, self.facade, None, false);
                match self.roof.filter(|_| fp.width() > fp.depth() * 1.5) {
                    Some(((layer, tint), pitch)) => pitched_roof(mesh, lot, fp, top, pitch, true, layer, tint, self.blind.0, self.blind.1, level),
                    None => flat_roof(mesh, lot, fp, top, None),
                }
                // Galerie vitrée ; à l'étage, sur poteaux, au-dessus de la cour.
                let (y0, y1) = if *raised { (level + FLOOR_M, level + 2.0 * FLOOR_M - 0.2) } else { (level, level + 3.4) };
                cuboid(mesh, lot, gallery, y0, y1, Layer::CurtainWall, Layer::FlatRoof, [0.85, 0.87, 0.9]);
                if *raised {
                    let n = (gallery.depth() / 6.0).floor().max(1.0) as u32;
                    for k in 1..n {
                        let f = gallery.f0 + gallery.depth() * k as f32 / n as f32;
                        for x in [gallery.r0 + 0.3, gallery.r1 - 0.3] {
                            let p = lot.at(x, f);
                            tube(mesh, [p[0], floor - 0.3, p[1]], [p[0], y0, p[1]], 0.15, Layer::Concrete, [0.75, 0.76, 0.78]);
                        }
                    }
                }
            }
            Extra::Garage { garage, vehicles, .. } => {
                self.garage(world, mesh, lot, garage, floor, near);
                for v in vehicles {
                    vehicle(mesh, lot, v, floor - 0.3);
                }
            }
            Extra::Carport { height, vehicles } => {
                carport(mesh, lot, fp, *height, floor, near);
                for v in vehicles {
                    vehicle(mesh, lot, v, floor - 0.3);
                }
            }
            Extra::Hut { height, pipe } => {
                plinth(world, mesh, lot, fp, floor);
                self.block(mesh, lot, fp, (floor, floor + height), floor, self.blind, None, false);
                flat_roof(mesh, lot, fp, floor + height, None);
                let at = |p: [f32; 2]| {
                    let q = lot.at(p[0], p[1]);
                    [q[0], floor + 0.6, q[1]]
                };
                tube(mesh, at(pipe.0), at(pipe.1), 0.3, Layer::Plaster, [0.25, 0.45, 0.72]);
                let door = (fp.r0 + fp.r1) * 0.5;
                front_door(mesh, lot, door, fp.f1, floor);
            }
            Extra::Tank { at, radius, height } => {
                let n = 14;
                drum(mesh, lot, *at, (*radius, *radius), (floor - 0.3, floor + height), n, (Layer::Concrete, [0.9, 0.9, 0.88]));
                disc(mesh, lot, *at, *radius, floor + height, n, (Layer::Concrete, [0.7, 0.72, 0.75]));
                drum(mesh, lot, *at, (radius + 0.03, radius + 0.03), (floor + height - 1.0, floor + height - 0.6), n, (Layer::Plaster, [0.25, 0.3, 0.4]));
                let (p, q) = (lot.at(at[0] - radius, at[1]), lot.at(at[0] - radius - 2.5, at[1]));
                tube(mesh, [p[0], floor + 0.6, p[1]], [q[0], floor + 0.6, q[1]], 0.25, Layer::Plaster, [0.25, 0.45, 0.72]);
            }
            Extra::Containers(units) => {
                for u in units {
                    cuboid(mesh, lot, u, floor - 0.3, floor + 2.6, Layer::Concrete, Layer::FlatRoof, [0.92, 0.92, 0.9]);
                    walls_only(mesh, lot, &grow(u, 0.02), floor + 1.7, floor + 2.2, [0.3, 0.32, 0.36]);
                }
            }
            Extra::Pad(pad) => self.roof_pad(mesh, lot, pad, level, true),
        }
    }

    /// Hélistation de toit : socle de béton depuis l'égout (il traverse un
    /// toit en pente), plate-forme, garde-corps, marquage.
    fn roof_pad(&self, mesh: &mut UrbanMesh, lot: &Lot, pad: &Pad, level: f32, near: bool) {
        // Même hauteur que `helipads` : 1,1 m au-dessus de `roof`.
        let top = level + pad.roof.unwrap_or(self.height) + 1.1;
        let r = pad.radius;
        let deck = Footprint { r0: pad.at[0] - r, r1: pad.at[0] + r, f0: pad.at[1] - r, f1: pad.at[1] + r };
        let core = grow(&deck, -r * 0.45);
        cuboid(mesh, lot, &core, level + self.height - 0.5, top - 0.3, Layer::Concrete, Layer::Concrete, [0.7, 0.71, 0.72]);
        cuboid(mesh, lot, &deck, top - 0.3, top, Layer::Concrete, Layer::Concrete, [0.62, 0.63, 0.64]);
        if near {
            walls_only(mesh, lot, &grow(&deck, 0.05), top, top + 0.25, [0.85, 0.75, 0.2]);
        }
        helipad(mesh, lot, pad, top, near);
    }

    /// Remise, barre de l'hôpital, tour de séchage, hélistation du toit,
    /// enceinte et miradors, bandeau, urgences, mât.
    #[allow(clippy::too_many_lines)]
    fn aid_buildings(&self, world: &World, mesh: &mut UrbanMesh, lot: &Lot, floor: f32, level: f32, near: bool) {
        let a = &self.annex;
        if let Some(g) = a.garage {
            self.garage(world, mesh, lot, &g, floor, near);
        }
        if let Some((fp, h)) = a.slab {
            self.block(mesh, lot, &fp, (level, level + h), level, self.facade, None, near);
            flat_roof(mesh, lot, &fp, level + h, None);
            if near {
                badge(mesh, lot, (fp.r0 + fp.r1) * 0.5 + fp.width() * 0.3, fp.f1 + 0.12, level + h - 3.6, 2.6, CROSS);
            }
        }
        for pad in &a.pads {
            let Some(h) = pad.roof else { continue };
            // Plateforme au-dessus de l'acrotère.
            let r = pad.radius;
            let deck = Footprint { r0: pad.at[0] - r, r1: pad.at[0] + r, f0: pad.at[1] - r, f1: pad.at[1] + r };
            cuboid(mesh, lot, &deck, level + h, level + h + 1.1, Layer::Concrete, Layer::Concrete, [0.62, 0.63, 0.64]);
            helipad(mesh, lot, pad, level + h + 1.1, near);
        }
        if let Some((fp, h)) = a.hose {
            plinth(world, mesh, lot, &fp, floor);
            self.tower(mesh, lot, &fp, (floor, floor + h), floor, near, false);
        }
        if let Some((wall, h)) = a.enclosure {
            self.enclosure(mesh, lot, &wall, h, floor, near);
        }
        if !near {
            return;
        }
        if let Some(tint) = a.stripe {
            // Bandeau au-dessus du rez-de-chaussée, de part et d'autre de l'avant-corps.
            for (r0, r1) in [(self.body.r0, self.centre.r0), (self.centre.r1, self.body.r1)] {
                let band = Footprint { r0, r1, f0: self.body.f1, f1: self.body.f1 + 0.08 };
                cuboid(mesh, lot, &band, level + FLOOR_M - 0.2, level + FLOOR_M + 0.25, Layer::Plaster, Layer::Plaster, tint);
            }
        }
        if let Some(e) = a.emergency {
            let roof = Footprint { r0: e.r0, r1: e.r1, f0: e.f0, f1: e.f1 };
            cuboid(mesh, lot, &roof, level + 4.0, level + 4.5, Layer::Plaster, Layer::FlatRoof, [0.8, 0.16, 0.14]);
            let under: Vec<[f32; 3]> = roof.corners(lot).iter().map(|p| [p[0], level + 4.0, p[1]]).collect();
            mesh.surface(&under, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], Layer::Plaster, [0.9, 0.9, 0.9], [0.0, -1.0, 0.0]);
            for r in [e.r0 + 0.4, e.r1 - 0.4] {
                let p = lot.at(r, e.f1 - 0.4);
                tube(mesh, [p[0], floor - 0.3, p[1]], [p[0], level + 4.0, p[1]], 0.12, Layer::Concrete, [0.85, 0.86, 0.88]);
            }
            badge(mesh, lot, (e.r0 + e.r1) * 0.5, e.f1 + 0.17, level + 4.55, 1.1, CROSS);
            for r in [(e.r0 + e.r1) * 0.5 - 1.2, (e.r0 + e.r1) * 0.5 + 1.2] {
                front_door(mesh, lot, r, self.body.f1, level);
            }
        }
        if let Some((at, h)) = a.mast {
            let top = self.roof.map_or(level + self.height + 0.7, |_| level + self.height + 2.0);
            let p = lot.at(at[0], at[1]);
            let grey = [0.7, 0.72, 0.75];
            tube(mesh, [p[0], level + self.height, p[1]], [p[0], top + h, p[1]], 0.09, Layer::Concrete, grey);
            if self.kind == ServiceKind::EmergencyShelter {
                // Sirène : deux pavillons sur une tête.
                let head = Footprint { r0: at[0] - 0.35, r1: at[0] + 0.35, f0: at[1] - 0.35, f1: at[1] + 0.35 };
                cuboid(mesh, lot, &head, top + h, top + h + 0.6, Layer::Concrete, Layer::Concrete, [0.9, 0.9, 0.88]);
                for s in [-1.0f32, 1.0] {
                    let horn = Footprint { r0: at[0] - 0.25, r1: at[0] + 0.25, f0: at[1] + s * 0.35 - 0.25, f1: at[1] + s * 0.35 + 0.25 };
                    cuboid(mesh, lot, &horn, top + h + 0.05, top + h + 0.55, Layer::Concrete, Layer::Concrete, [0.85, 0.85, 0.82]);
                }
            } else {
                // Antenne : deux barres et une parabole.
                for (y, w) in [(top + h * 0.6, 1.2f32), (top + h * 0.85, 0.8)] {
                    let (q0, q1) = (lot.at(at[0] - w, at[1]), lot.at(at[0] + w, at[1]));
                    tube(mesh, [q0[0], y, q0[1]], [q1[0], y, q1[1]], 0.05, Layer::Concrete, grey);
                }
                let dish = Footprint { r0: at[0] - 0.6, r1: at[0] + 0.6, f0: at[1] + 0.1, f1: at[1] + 0.25 };
                cuboid(mesh, lot, &dish, top + h * 0.4, top + h * 0.4 + 1.2, Layer::Plaster, Layer::Plaster, [0.92, 0.92, 0.9]);
            }
        }
    }

    /// Abri, quais, parking à niveaux, édicule, dôme, serre, cases et
    /// véhicules garés.
    #[allow(clippy::too_many_lines)]
    fn depot_buildings(&self, mesh: &mut UrbanMesh, lot: &Lot, floor: f32, near: bool) {
        let a = &self.annex;
        let steel = [0.36, 0.38, 0.42];
        if let Some((fp, h)) = a.shelter {
            carport(mesh, lot, &fp, h, floor, near);
        }
        for island in &a.islands {
            cuboid(mesh, lot, island, floor - 0.3, floor + 0.05, Layer::Concrete, Layer::Sidewalk, [0.9, 0.89, 0.86]);
        }
        if let Some(levels) = a.stack {
            // Parking à niveaux : cœur sombre, dalles en bandeau, toit
            // terrasse, cage d'escalier vitrée dans un coin.
            let fp = self.body;
            let top = floor + levels as f32 * 3.0;
            cuboid(mesh, lot, &grow(&fp, -0.6), floor - 0.3, top, Layer::Concrete, Layer::Concrete, [0.22, 0.22, 0.24]);
            for k in 1..levels {
                let y = floor + k as f32 * 3.0;
                cuboid(mesh, lot, &fp, y - 0.15, y + 0.95, Layer::Concrete, Layer::Concrete, [0.86, 0.86, 0.84]);
            }
            flat_roof(mesh, lot, &fp, top, None);
            let core = Footprint { r0: fp.r1 - 5.0, r1: fp.r1 - 0.5, f0: fp.f1 - 5.0, f1: fp.f1 - 0.5 };
            cuboid(mesh, lot, &core, floor - 0.3, top + 3.2, Layer::CurtainWall, Layer::FlatRoof, [0.78, 0.82, 0.88]);
            if near {
                let x = (fp.r0 + fp.r1) * 0.5;
                badge(mesh, lot, x, fp.f1 + 0.12, floor + 3.5, 1.6, self.icon);
                for v in &a.vehicles {
                    vehicle(mesh, lot, v, top);
                }
            }
        }
        if let Some(stair) = a.kiosk {
            // Édicule vitré, escalier à ciel ouvert bordé de garde-corps, totem.
            let pavilion = self.body;
            cuboid(mesh, lot, &pavilion, floor - 0.3, floor + 3.2, Layer::CurtainWall, Layer::FlatRoof, [0.78, 0.84, 0.9]);
            let roof = Footprint { r0: pavilion.r0 - 0.8, r1: stair.r1 + 0.8, f0: pavilion.f0 - 0.8, f1: pavilion.f1 + 1.2 };
            cuboid(mesh, lot, &roof, floor + 3.2, floor + 3.6, Layer::Concrete, Layer::FlatRoof, [0.9, 0.9, 0.9]);
            let pit: Vec<[f32; 3]> = stair.corners(lot).iter().map(|p| [p[0], floor - 0.17, p[1]]).collect();
            mesh.surface(&pit, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], Layer::Plaster, [0.12, 0.12, 0.13], [0.0, 1.0, 0.0]);
            if near {
                for rail in [
                    Footprint { r0: stair.r0 - 0.05, r1: stair.r0 + 0.05, f0: stair.f0, f1: stair.f1 },
                    Footprint { r0: stair.r1 - 0.05, r1: stair.r1 + 0.05, f0: stair.f0, f1: stair.f1 },
                    Footprint { r0: stair.r0, r1: stair.r1, f0: stair.f0 - 0.05, f1: stair.f0 + 0.05 },
                ] {
                    cuboid(mesh, lot, &rail, floor - 0.3, floor + 0.8, Layer::CurtainWall, Layer::Concrete, [0.8, 0.85, 0.9]);
                }
                badge(mesh, lot, (pavilion.r0 + pavilion.r1) * 0.5, roof.f1 + 0.17, floor + 3.65, 1.0, self.icon);
            }
            let r = lot.half_width - 2.0;
            let totem = Footprint { r0: r - 0.3, r1: r + 0.3, f0: lot.ahead - 2.3, f1: lot.ahead - 1.7 };
            cuboid(mesh, lot, &totem, floor - 0.3, floor + 3.6, Layer::Concrete, Layer::Concrete, steel);
            if near {
                badge(mesh, lot, r, totem.f1 + 0.17, floor + 3.6, 1.0, self.icon);
            }
        }
        if let Some((c, radius)) = a.dome {
            dome(mesh, lot, c, radius, floor - 0.3, if near { 10 } else { 6 });
        }
        if let Some(fp) = a.greenhouse {
            cuboid(mesh, lot, &fp, floor - 0.3, floor + 2.6, Layer::CurtainWall, Layer::CurtainWall, [0.82, 0.9, 0.86]);
            pitched_roof(mesh, lot, &fp, floor + 2.6, 0.5, false, Layer::CurtainWall, [0.82, 0.9, 0.86], Layer::CurtainWall, [0.82, 0.9, 0.86], floor);
        }
        for (k, (fp, tint)) in a.heaps.iter().enumerate() {
            // Mur du fond et murets de séparation, tas en croupe.
            let grey = [0.78, 0.77, 0.74];
            cuboid(
                mesh,
                lot,
                &Footprint { r0: fp.r1 - 0.4, r1: fp.r1, f0: fp.f0, f1: fp.f1 },
                floor - 0.3,
                floor + 2.2,
                Layer::Concrete,
                Layer::Concrete,
                grey,
            );
            if k == 0 || near {
                cuboid(
                    mesh,
                    lot,
                    &Footprint { r0: fp.r0 + 2.0, r1: fp.r1, f0: fp.f0, f1: fp.f0 + 0.4 },
                    floor - 0.3,
                    floor + 2.2,
                    Layer::Concrete,
                    Layer::Concrete,
                    grey,
                );
            }
            let heap = Footprint { r0: fp.r0 + 3.0, r1: fp.r1 - 1.0, f0: fp.f0 + 1.0, f1: fp.f1 - 0.6 };
            pitched_roof(mesh, lot, &heap, floor - 0.3, 0.55, true, Layer::Gravel, *tint, Layer::Gravel, *tint, floor);
        }
        if near && a.stack.is_none() {
            for v in &a.vehicles {
                vehicle(mesh, lot, v, floor - 0.3);
            }
        }
    }

    /// Petit ouvrage : local technique, équipements, clôture.
    #[allow(clippy::too_many_lines)]
    fn works_buildings(&self, world: &World, mesh: &mut UrbanMesh, lot: &Lot, floor: f32, near: bool) {
        let Some(works) = &self.annex.works else { return };
        // Local à la peau du quartier.
        let hut = self.body;
        let eave = floor + self.height;
        plinth(world, mesh, lot, &hut, floor);
        self.block(mesh, lot, &hut, (floor, eave), floor, self.facade, None, near);
        match self.roof {
            Some(((layer, tint), pitch)) => pitched_roof(mesh, lot, &hut, eave, pitch.min(0.5), false, layer, tint, self.blind.0, self.blind.1, floor),
            None => flat_roof(mesh, lot, &hut, eave, None),
        }
        if near {
            front_door(mesh, lot, self.axis, hut.f1, floor);
            badge(mesh, lot, self.axis, hut.f1 + 0.12, floor + 2.5, 0.7, self.icon);
        }
        let steel = [0.55, 0.57, 0.6];
        let blue = [0.25, 0.45, 0.72];
        let at = |r: f32, f: f32, y: f32| {
            let q = lot.at(r, f);
            [q[0], y, q[1]]
        };
        match works {
            Works::WaterTower { at: c, shaft, tank, low, high } => {
                let skin = self.blind_of_accent();
                let n = if near { 16 } else { 8 };
                let base = floor - 0.3;
                // Fût, évasement sous la cuve, cuve, toit conique.
                drum(mesh, lot, *c, (*shaft, *shaft), (base, floor + low - 3.0), n, skin);
                drum(mesh, lot, *c, (*shaft, *tank), (floor + low - 3.0, floor + low), n, skin);
                drum(mesh, lot, *c, (*tank, *tank), (floor + low, floor + high), n, (Layer::Concrete, [0.9, 0.9, 0.88]));
                let roof = self.roof.map_or((Layer::Concrete, [0.7, 0.72, 0.75]), |r| r.0);
                drum(mesh, lot, *c, (*tank + 0.3, 0.4), (floor + high, floor + high + tank * 0.45), n, roof);
                if near {
                    // Bandeau sombre en haut de la cuve, et le pictogramme.
                    drum(mesh, lot, *c, (*tank + 0.03, *tank + 0.03), (floor + high - 1.2, floor + high - 0.7), n, (Layer::Plaster, [0.25, 0.3, 0.4]));
                    badge(mesh, lot, c[0], c[1] + tank + 0.1, floor + low + 1.2, 2.0, self.icon);
                }
            }
            Works::Reservoir { at: c, radius } => {
                // Tertre gazonné, regard et cheminées d'aération, conduites.
                let n = if near { 14 } else { 8 };
                drum(mesh, lot, *c, (*radius, radius * 0.75), (floor - 0.3, floor + 2.2), n, (Layer::Lawn, LAWN_TINT));
                disc(mesh, lot, *c, radius * 0.75, floor + 2.2, n, (Layer::Lawn, LAWN_TINT));
                if near {
                    for k in [-1.0f32, 1.0] {
                        let v = at(c[0] + k * radius * 0.35, c[1], floor + 2.2);
                        tube(mesh, v, [v[0], v[1] + 1.4, v[2]], 0.25, Layer::Concrete, steel);
                    }
                    for d in [-1.2f32, 1.2] {
                        let a = at(hut.r1, (hut.f0 + hut.f1) * 0.5 + d, floor + 0.6);
                        let b = at(c[0] - radius, c[1] + d, floor + 0.6);
                        let mid = at(c[0] - radius, (hut.f0 + hut.f1) * 0.5 + d, floor + 0.6);
                        tube(mesh, a, mid, 0.3, Layer::Plaster, blue);
                        tube(mesh, mid, b, 0.3, Layer::Plaster, blue);
                    }
                }
            }
            Works::Wells(wells) => {
                for w in wells {
                    let box_ = Footprint { r0: w[0] - 1.0, r1: w[0] + 1.0, f0: w[1] - 1.0, f1: w[1] + 1.0 };
                    cuboid(mesh, lot, &box_, floor - 0.3, floor + 0.7, Layer::Concrete, Layer::Concrete, [0.8, 0.8, 0.78]);
                    if near {
                        let top = at(w[0], w[1], floor + 0.7);
                        tube(mesh, top, [top[0], top[1] + 1.2, top[2]], 0.18, Layer::Plaster, blue);
                        let (p, q) = (at(w[0], w[1], floor + 1.6), at(w[0], hut.f0, floor + 1.6));
                        tube(mesh, [top[0], top[1] + 0.9, top[2]], p, 0.12, Layer::Plaster, blue);
                        tube(mesh, p, q, 0.12, Layer::Plaster, blue);
                    }
                }
            }
            Works::Transformers { units, gantry } => {
                let grey = [0.58, 0.62, 0.6];
                for u in units {
                    let tank = Footprint { r0: u[0] - 1.6, r1: u[0] + 1.6, f0: u[1] - 1.2, f1: u[1] + 1.2 };
                    cuboid(mesh, lot, &tank, floor - 0.3, floor + 2.8, Layer::Concrete, Layer::Concrete, grey);
                    if near {
                        // Radiateurs sur les côtés, traversées sur le dessus.
                        for s in [-1.0f32, 1.0] {
                            let fins = Footprint { r0: u[0] - 1.2, r1: u[0] + 1.2, f0: u[1] + s * 1.2 - 0.3, f1: u[1] + s * 1.2 + 0.3 };
                            cuboid(mesh, lot, &grow(&fins, 0.0), floor + 0.3, floor + 2.4, Layer::Concrete, Layer::Concrete, [0.5, 0.54, 0.52]);
                        }
                        for d in [-0.9f32, 0.0, 0.9] {
                            let b = at(u[0] + d, u[1], floor + 2.8);
                            tube(mesh, b, [b[0], b[1] + 1.4, b[2]], 0.1, Layer::Plaster, [0.72, 0.5, 0.35]);
                            // Câble vers le portique.
                            let g = at(u[0] + d, gantry.2, floor + 8.2);
                            tube(mesh, [b[0], b[1] + 1.4, b[2]], g, 0.03, Layer::Plaster, [0.2, 0.2, 0.22]);
                        }
                    }
                }
                // Portique : poteaux et traverse.
                let (r0, r1, f) = *gantry;
                let n = ((r1 - r0) / 6.0).round().max(1.0) as u32;
                for k in 0..=n {
                    let p = at(r0 + (r1 - r0) * k as f32 / n as f32, f, floor - 0.3);
                    tube(mesh, p, [p[0], floor + 8.5, p[2]], 0.18, Layer::Concrete, steel);
                }
                tube(mesh, at(r0, f, floor + 8.5), at(r1, f, floor + 8.5), 0.18, Layer::Concrete, steel);
            }
            Works::Batteries(units) => {
                for u in units {
                    cuboid(mesh, lot, u, floor - 0.3, floor + 2.6, Layer::Concrete, Layer::FlatRoof, [0.92, 0.92, 0.9]);
                    if near {
                        walls_only(mesh, lot, &grow(u, 0.02), floor + 1.7, floor + 2.2, [0.3, 0.32, 0.36]);
                    }
                }
            }
            Works::Outlet { channel } => {
                // Canal bétonné, eau sombre, tête de rejet et sa conduite.
                let wall = [0.78, 0.77, 0.74];
                for side in [Footprint { r1: channel.r0 + 0.4, ..*channel }, Footprint { r0: channel.r1 - 0.4, ..*channel }] {
                    cuboid(mesh, lot, &side, floor - 1.2, floor + 0.4, Layer::Concrete, Layer::Concrete, wall);
                }
                let head = Footprint { r0: channel.r0 - 0.6, r1: channel.r1 + 0.6, f0: channel.f1 - 0.6, f1: channel.f1 };
                cuboid(mesh, lot, &head, floor - 1.2, floor + 1.4, Layer::Concrete, Layer::Concrete, wall);
                let water = Footprint { r0: channel.r0 + 0.4, r1: channel.r1 - 0.4, f0: channel.f0, f1: channel.f1 - 0.6 };
                let pts: Vec<[f32; 3]> = water.corners(lot).iter().map(|q| [q[0], floor - 0.6, q[1]]).collect();
                mesh.surface(&pts, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], Layer::Plaster, [0.26, 0.32, 0.3], [0.0, 1.0, 0.0]);
                if near {
                    let mid = (channel.r0 + channel.r1) * 0.5;
                    tube(mesh, at(hut.r1, hut.f0 + 1.5, floor + 0.4), at(mid, hut.f0 + 1.5, floor + 0.4), 0.35, Layer::Concrete, [0.5, 0.5, 0.48]);
                    tube(mesh, at(mid, hut.f0 + 1.5, floor + 0.4), at(mid, channel.f1, floor + 0.4), 0.35, Layer::Concrete, [0.5, 0.5, 0.48]);
                }
            }
        }
        if let (Some(fence), true) = (self.annex.fence, near) {
            let gate = self.annex.yard.as_ref().map_or(self.axis, |y| y.lane.0);
            fence_with_gate(mesh, lot, &fence, gate, floor - 0.3);
            for (at, height, seed) in self.annex.yard.iter().flat_map(|y| &y.weeds) {
                tuft(world, mesh, lot, *at, *height, *seed);
            }
        }
    }

    /// Mur d'enceinte (ouvert derrière le bâtiment d'accueil) et miradors.
    #[allow(clippy::too_many_arguments)]
    fn enclosure(&self, mesh: &mut UrbanMesh, lot: &Lot, wall: &Footprint, h: f32, floor: f32, near: bool) {
        let t = 0.5;
        let grey = [0.8, 0.79, 0.76];
        let sides = [
            Footprint { r0: wall.r0, r1: wall.r1, f0: wall.f0, f1: wall.f0 + t },
            Footprint { r0: wall.r0, r1: wall.r0 + t, f0: wall.f0, f1: wall.f1 },
            Footprint { r0: wall.r1 - t, r1: wall.r1, f0: wall.f0, f1: wall.f1 },
            Footprint { r0: wall.r0, r1: self.body.r0, f0: wall.f1 - t, f1: wall.f1 },
            Footprint { r0: self.body.r1, r1: wall.r1, f0: wall.f1 - t, f1: wall.f1 },
        ];
        // Sol de service plat : pas de socle sous les murs.
        for side in &sides {
            cuboid(mesh, lot, side, floor - 0.3, floor + h, Layer::Concrete, Layer::Concrete, grey);
        }
        for (r, f) in [(wall.r0, wall.f0), (wall.r1, wall.f0), (wall.r0, wall.f1), (wall.r1, wall.f1)] {
            let shaft = Footprint { r0: r - 1.3, r1: r + 1.3, f0: f - 1.3, f1: f + 1.3 };
            let cabin = h + 4.0;
            cuboid(mesh, lot, &shaft, floor, floor + cabin, Layer::Concrete, Layer::Concrete, grey);
            if near {
                let glass = grow(&shaft, 0.6);
                cuboid(mesh, lot, &glass, floor + cabin, floor + cabin + 2.2, Layer::CurtainWall, Layer::Concrete, [0.75, 0.8, 0.86]);
                cuboid(mesh, lot, &grow(&glass, 0.3), floor + cabin + 2.2, floor + cabin + 2.55, Layer::Concrete, Layer::FlatRoof, [0.4, 0.42, 0.45]);
            }
        }
    }

    /// Mâts à drapeaux en bord de parvis.
    fn flags(&self, world: &World, mesh: &mut UrbanMesh, lot: &Lot, floor: f32) {
        if self.flags == 0 {
            return;
        }
        let colours = [[0.18, 0.32, 0.72], [0.92, 0.78, 0.2], [0.78, 0.18, 0.2]];
        let f = lot.ahead - 1.6;
        for k in 0..self.flags {
            let r = (k as f32 - (self.flags - 1) as f32 * 0.5) * 2.2 + self.centre.r1 + 3.5;
            let p = lot.at(r, f);
            let ground = crate::nature::ground_altitude_m(world, p[0], p[1]).max(floor - 0.3);
            tube(mesh, [p[0], ground, p[1]], [p[0], ground + 8.5, p[1]], 0.05, Layer::Concrete, [0.85, 0.86, 0.88]);
            let cloth = Footprint { r0: r + 0.06, r1: r + 1.7, f0: f - 0.02, f1: f + 0.02 };
            cuboid(mesh, lot, &cloth, ground + 7.3, ground + 8.3, Layer::Plaster, Layer::Plaster, colours[k as usize % colours.len()]);
        }
    }
}

/// Plaque de sol irrégulière (étoile, un rayon par valeur de `shape`) qui
/// épouse le terrain.
#[allow(clippy::too_many_arguments)]
fn blotch(world: &World, mesh: &mut UrbanMesh, lot: &Lot, c: [f32; 2], radius: f32, shape: &[f32], (layer, tint): Skin, lift: f32) {
    let point = |r: f32, f: f32| {
        let q = lot.at(r, f);
        [q[0], crate::nature::ground_altitude_m(world, q[0], q[1]) + lift, q[1]]
    };
    let mut ring = vec![point(c[0], c[1])];
    let n = shape.len();
    for k in 0..=n {
        let t = std::f32::consts::TAU * (k % n) as f32 / n as f32;
        let rad = radius * shape[k % n];
        ring.push(point(c[0] + rad * t.cos(), c[1] + rad * t.sin()));
    }
    mesh.surface(&ring, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], layer, tint, [0.0, 1.0, 0.0]);
}

/// Touffe de mauvaises herbes : une tache verte et quelques pointes
/// inclinées.
fn tuft(world: &World, mesh: &mut UrbanMesh, lot: &Lot, at: [f32; 2], height: f32, seed: u64) {
    use std::f32::consts::TAU;
    let mut dice = Dice(seed);
    let tint = dice.pick(&[[0.5, 0.78, 0.36], [0.62, 0.82, 0.4], [0.74, 0.76, 0.42]]);
    let shape: [f32; 6] = std::array::from_fn(|_| dice.range(0.5, 1.0));
    blotch(world, mesh, lot, at, height * 0.6, &shape, (Layer::Lawn, tint), 0.18);
    let q = lot.at(at[0], at[1]);
    let y = crate::nature::ground_altitude_m(world, q[0], q[1]) + 0.08;
    for _ in 0..3 + dice.next() % 2 {
        let a = dice.range(0.0, TAU);
        let foot = [q[0] + 0.08 * a.cos(), y, q[1] + 0.08 * a.sin()];
        let lean = height * dice.range(0.2, 0.5);
        let tip = [foot[0] + lean * a.cos(), y + height * dice.range(0.55, 1.0), foot[2] + lean * a.sin()];
        let base: [[f32; 3]; 3] = std::array::from_fn(|k| {
            let t = a + TAU * k as f32 / 3.0;
            [foot[0] + 0.07 * t.cos(), y, foot[2] + 0.07 * t.sin()]
        });
        for k in 0..3 {
            let (p, r) = (base[k], base[(k + 1) % 3]);
            let out = [(p[0] + r[0]) * 0.5 - foot[0], 0.0, (p[2] + r[2]) * 0.5 - foot[2]];
            mesh.surface(&[p, r, tip], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], Layer::Lawn, tint, out);
        }
    }
}

/// Emprise agrandie de `d` de chaque côté.
fn grow(fp: &Footprint, d: f32) -> Footprint {
    Footprint { r0: fp.r0 - d, r1: fp.r1 + d, f0: fp.f0 - d, f1: fp.f1 + d }
}

/// Sol d'une zone, en carreaux de 8 m qui épousent le terrain.
fn patch(world: &World, mesh: &mut UrbanMesh, lot: &Lot, area: Footprint, (layer, tint): Skin, lift: f32) {
    if area.width() < 0.05 || area.depth() < 0.05 {
        return;
    }
    let step = if lot.far { 16.0 } else { 8.0 };
    let (columns, rows) = ((area.width() / step).ceil(), (area.depth() / step).ceil());
    let (w, d) = (area.width() / columns, area.depth() / rows);
    for i in 0..columns as u32 {
        for j in 0..rows as u32 {
            let (r0, f0) = (area.r0 + w * i as f32, area.f0 + d * j as f32);
            ground_patch(world, mesh, lot, &Footprint { r0, r1: r0 + w, f0, f1: f0 + d }, layer, tint, lift);
        }
    }
}

/// Lignes blanches peintes au sol : contour et ligne médiane (dans la
/// longueur la plus courte).
fn lines(world: &World, mesh: &mut UrbanMesh, lot: &Lot, fp: &Footprint, lift: f32) {
    let t = 0.12;
    let white = (Layer::Plaster, [1.0, 1.0, 1.0]);
    let strips = [
        Footprint { r0: fp.r0, r1: fp.r1, f0: fp.f0, f1: fp.f0 + t },
        Footprint { r0: fp.r0, r1: fp.r1, f0: fp.f1 - t, f1: fp.f1 },
        Footprint { r0: fp.r0, r1: fp.r0 + t, f0: fp.f0, f1: fp.f1 },
        Footprint { r0: fp.r1 - t, r1: fp.r1, f0: fp.f0, f1: fp.f1 },
        if fp.depth() > fp.width() {
            let m = (fp.f0 + fp.f1) * 0.5;
            Footprint { r0: fp.r0, r1: fp.r1, f0: m - t * 0.5, f1: m + t * 0.5 }
        } else {
            let m = (fp.r0 + fp.r1) * 0.5;
            Footprint { r0: m - t * 0.5, r1: m + t * 0.5, f0: fp.f0, f1: fp.f1 }
        },
    ];
    for strip in strips {
        ground_patch(world, mesh, lot, &strip, white.0, white.1, lift);
    }
}

/// Une rangée de places peintes depuis le bord `f0` : pas et longueur.
fn bays(world: &World, mesh: &mut UrbanMesh, lot: &Lot, fp: &Footprint, pitch: f32, length: f32) {
    let n = ((fp.width() - 0.6) / pitch).floor() as u32;
    for k in 0..=n {
        let r = fp.r0 + 0.3 + pitch * k as f32;
        ground_patch(
            world,
            mesh,
            lot,
            &Footprint { r0: r - 0.06, r1: r + 0.06, f0: fp.f0 + 0.3, f1: (fp.f0 + length).min(fp.f1) },
            Layer::Plaster,
            [0.95, 0.95, 0.95],
            0.15,
        );
    }
}

/// Véhicule garé : caisse, bas de caisse sombre, bandeau vitré.
fn vehicle(mesh: &mut UrbanMesh, lot: &Lot, v: &Vehicle, ground: f32) {
    let [l, w, h] = v.size;
    let (hr, hf) = if v.along { (w * 0.5, l * 0.5) } else { (l * 0.5, w * 0.5) };
    let fp = Footprint { r0: v.at[0] - hr, r1: v.at[0] + hr, f0: v.at[1] - hf, f1: v.at[1] + hf };
    cuboid(mesh, lot, &grow(&fp, -0.15), ground, ground + 0.5, Layer::Plaster, Layer::Plaster, [0.1, 0.1, 0.11]);
    cuboid(mesh, lot, &fp, ground + 0.4, ground + h, Layer::Plaster, Layer::Plaster, v.tint);
    let glass = grow(&fp, 0.02);
    walls_only(mesh, lot, &glass, ground + h * 0.58, ground + h * 0.88, [0.16, 0.2, 0.26]);
}

/// Place d'une annexe de module sur un service du catalogue : droite
/// `r0..r1` et profondeur depuis la rue `d0..d1` (m), là où le modèle
/// Blender laisse le sol libre (vérifié par un test).
const fn catalog_place(kind: ServiceKind, module: ServiceModule) -> Option<[f32; 4]> {
    use ServiceKind as K;
    use ServiceModule as M;
    Some(match (kind, module) {
        (K::Crematorium, M::CremationFurnace) => [14.5, 18.0, 6.0, 13.0],
        (K::Landfill, M::GarbageGarage) => [14.0, 28.0, 2.5, 12.0],
        (K::IncinerationPlant, M::GarbageGarage) => [5.0, 18.0, 1.5, 10.5],
        (K::WastewaterPlant, M::SettlingBasin) => [-7.5, -2.5, 2.5, 21.0],
        (K::SmallCoalPlant, M::Filters) => [10.0, 24.0, 16.5, 23.5],
        (K::CoalPlant, M::Filters) => [20.0, 40.0, 16.5, 25.5],
        (K::GasPlant, M::Filters) => [13.0, 24.0, 14.5, 19.0],
        _ => return None,
    })
}

/// Emprise d'une annexe du catalogue sur sa parcelle.
#[must_use]
pub(crate) fn catalog_reserve(kind: ServiceKind, module: ServiceModule, lot: &Lot) -> Option<Footprint> {
    let [r0, r1, d0, d1] = catalog_place(kind, module)?;
    Some(Footprint { r0, r1, f0: lot.ahead - d1, f1: lot.ahead - d0 })
}

/// Annexes des modules d'un service du catalogue : garage de bennes, four,
/// bassin, filtres. `ground` : l'aire bétonnée du garage aussi.
pub(crate) fn push_catalog_modules(world: &World, mesh: &mut UrbanMesh, lot: &Lot, kind: ServiceKind, modules: &[ServiceModule], ground: bool) {
    let floor = service_floor(world, lot);
    let near = !lot.far;
    for &module in modules {
        let Some(fp) = catalog_reserve(kind, module, lot) else { continue };
        match module {
            ServiceModule::GarbageGarage => {
                if ground {
                    patch(world, mesh, lot, Footprint { f0: fp.f1, f1: lot.ahead, ..fp }, (Layer::Concrete, [0.78, 0.78, 0.76]), 0.13);
                }
                cuboid(mesh, lot, &fp, floor - 0.3, floor + 5.5, SANDWICH.0, Layer::FlatRoof, SANDWICH.1);
                if near {
                    let doors = ((fp.width() / 4.5).floor() as u32).max(1);
                    let pitch = (fp.width() - 0.6) / doors as f32;
                    for k in 0..doors {
                        let r0 = fp.r0 + 0.3 + pitch * k as f32 + 0.35;
                        let door = Footprint { r0, r1: r0 + pitch - 0.7, f0: fp.f1, f1: fp.f1 + 0.06 };
                        cuboid(mesh, lot, &door, floor, floor + 4.2, Layer::Siding, Layer::Siding, [0.25, 0.55, 0.3]);
                    }
                    let truck = Vehicle::truck([fp.r0 + pitch * 0.5 + 0.3, (fp.f1 + 4.2).min(lot.ahead - 4.2)], [0.25, 0.55, 0.3]);
                    vehicle(mesh, lot, &truck, floor - 0.3);
                }
            }
            ServiceModule::CremationFurnace => {
                let hall = Footprint { f1: fp.f1 - 2.0, ..fp };
                cuboid(mesh, lot, &hall, floor - 0.3, floor + 4.5, Layer::BrickWorks, Layer::FlatRoof, WHITE);
                let c = lot.at((fp.r0 + fp.r1) * 0.5, fp.f0 + 1.4);
                let n = if near { 0.7 } else { 0.9 };
                tube(mesh, [c[0], floor + 4.5, c[1]], [c[0], floor + 16.0, c[1]], n, Layer::Brick, WHITE);
            }
            ServiceModule::SettlingBasin => {
                let wall = [0.78, 0.77, 0.74];
                let rims = [
                    Footprint { f1: fp.f0 + 0.4, ..fp },
                    Footprint { f0: fp.f1 - 0.4, ..fp },
                    Footprint { r1: fp.r0 + 0.4, ..fp },
                    Footprint { r0: fp.r1 - 0.4, ..fp },
                ];
                for rim in &rims {
                    cuboid(mesh, lot, rim, floor - 0.3, floor + 0.9, Layer::Concrete, Layer::Concrete, wall);
                }
                let water = grow(&fp, -0.4);
                let pts: Vec<[f32; 3]> = water.corners(lot).iter().map(|q| [q[0], floor + 0.6, q[1]]).collect();
                mesh.surface(&pts, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], Layer::Plaster, [0.3, 0.36, 0.3], [0.0, 1.0, 0.0]);
                if near {
                    // Pont racleur en travers, à mi-longueur.
                    let f = (fp.f0 + fp.f1) * 0.5;
                    let bridge = Footprint { r0: fp.r0, r1: fp.r1, f0: f - 0.5, f1: f + 0.5 };
                    cuboid(mesh, lot, &bridge, floor + 1.3, floor + 1.7, Layer::Concrete, Layer::Concrete, [0.55, 0.57, 0.6]);
                }
            }
            ServiceModule::Filters => {
                cuboid(mesh, lot, &fp, floor - 0.3, floor + 11.0, SANDWICH.0, Layer::FlatRoof, SANDWICH.1);
                if near {
                    // Trémies sous le bâtiment, gaines sur le toit.
                    let n = ((fp.width() / 5.0).floor() as u32).max(1);
                    for k in 0..n {
                        let r = fp.r0 + fp.width() * (k as f32 + 0.5) / n as f32;
                        let p = lot.at(r, fp.f0 + 1.5);
                        let q = lot.at(r, fp.f1 - 1.5);
                        tube(mesh, [p[0], floor + 11.8, p[1]], [q[0], floor + 11.8, q[1]], 0.6, Layer::Concrete, [0.6, 0.62, 0.64]);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Côté par où une extension touche son service.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Joint {
    Back,
    Left,
    Right,
}

/// Emprise d'une extension dans le repère de la parcelle de son service
/// (droite, avant depuis le centre).
#[must_use]
pub(crate) fn extension_area(service: &sim_core::Plot, ext: &sim_core::Plot) -> Footprint {
    let d = [ext.center.x.to_f32() - service.center.x.to_f32(), ext.center.y.to_f32() - service.center.y.to_f32()];
    let (right, front) = (service.right(), service.front);
    let r = d[0] * right.x.to_f32() + d[1] * right.y.to_f32();
    let f = d[0] * front.x.to_f32() + d[1] * front.y.to_f32();
    let (hw, hd) = (ext.half_width.to_f32(), ext.half_depth.to_f32());
    Footprint { r0: r - hw, r1: r + hw, f0: f - hd, f1: f + hd }
}

fn joint(area: &Footprint, lot: &Lot) -> Joint {
    if area.f1 <= -lot.back + 0.5 {
        Joint::Back
    } else if area.r1 <= -lot.half_width + 0.5 {
        Joint::Left
    } else {
        Joint::Right
    }
}

/// Les trois côtés libres d'une extension (le quatrième touche le service),
/// en segments (droite, avant).
fn outer_runs(a: &Footprint, joint: Joint) -> [([f32; 2], [f32; 2]); 3] {
    let (bl, br, fl, fr) = ([a.r0, a.f0], [a.r1, a.f0], [a.r0, a.f1], [a.r1, a.f1]);
    match joint {
        Joint::Back => [(bl, br), (bl, fl), (br, fr)],
        Joint::Left => [(bl, br), (fl, fr), (bl, fl)],
        Joint::Right => [(bl, br), (fl, fr), (br, fr)],
    }
}

/// Murs de ces segments, d'épaisseur `t` vers l'intérieur de `a`.
fn run_walls(a: &Footprint, runs: &[([f32; 2], [f32; 2])], t: f32) -> Vec<Footprint> {
    runs.iter()
        .map(|(p, q)| {
            if (p[1] - q[1]).abs() < 0.01 {
                // Le long de la rue : au fond ou devant.
                let f = p[1];
                let (f0, f1) = if (f - a.f0).abs() < 0.01 { (f, f + t) } else { (f - t, f) };
                Footprint { r0: p[0].min(q[0]), r1: p[0].max(q[0]), f0, f1 }
            } else {
                let r = p[0];
                let (r0, r1) = if (r - a.r0).abs() < 0.01 { (r, r + t) } else { (r - t, r) };
                Footprint { r0, r1, f0: p[1].min(q[1]), f1: p[1].max(q[1]) }
            }
        })
        .collect()
}

/// Grillage sur poteaux le long de segments.
fn fence_runs(mesh: &mut UrbanMesh, lot: &Lot, runs: &[([f32; 2], [f32; 2])], ground: f32) {
    let tint = [0.32, 0.38, 0.34];
    let at = |r: f32, f: f32, y: f32| {
        let q = lot.at(r, f);
        [q[0], y, q[1]]
    };
    for &([ra, fa], [rb, fb]) in runs {
        let len = (rb - ra).hypot(fb - fa);
        if len < 0.5 {
            continue;
        }
        let n = (len / 3.0).ceil() as u32;
        for k in 0..=n {
            let t = k as f32 / n as f32;
            let p = at(ra + (rb - ra) * t, fa + (fb - fa) * t, ground);
            tube(mesh, p, [p[0], ground + 2.1, p[2]], 0.05, Layer::Plaster, tint);
        }
        for y in [0.3f32, 1.15, 2.0] {
            tube(mesh, at(ra, fa, ground + y), at(rb, fb, ground + y), 0.025, Layer::Plaster, tint);
        }
    }
}

/// Arbres d'une extension (droite, avant depuis le centre de la parcelle
/// du service).
#[must_use]
pub(crate) fn extension_trees(service: &sim_core::Service) -> Vec<[f32; 2]> {
    let mut spots = Vec::new();
    for b in service.modules.iter() {
        let Some(plot) = b.plot else { continue };
        if b.module != ServiceModule::NewSection {
            continue;
        }
        // Cimetière : aux quatre coins du carrefour des allées.
        let a = extension_area(&service.plot, &plot);
        let c = [(a.r0 + a.r1) * 0.5, (a.f0 + a.f1) * 0.5];
        for (dr, df) in [(-1.0f32, -1.0f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            spots.push([c[0] + dr * 4.5, c[1] + df * 4.5]);
        }
    }
    spots
}

/// Une extension (lot A5) sur la parcelle `lot` de son service : sol (si
/// `ground`), clôtures ou murs, contenu.
#[allow(clippy::too_many_arguments)]
pub(crate) fn push_extension(
    world: &World,
    mesh: &mut UrbanMesh,
    lot: &Lot,
    service: &sim_core::Service,
    module: ServiceModule,
    plot: &sim_core::Plot,
    ground: bool,
) {
    let area = extension_area(&service.plot, plot);
    let joint = joint(&area, lot);
    let floor = service_floor(world, lot);
    let near = !lot.far;
    let runs = outer_runs(&area, joint);
    match module {
        ServiceModule::NewSection => {
            if ground {
                patch(world, mesh, lot, area, (Layer::Lawn, LAWN_TINT), 0.09);
            }
            for w in run_walls(&area, &runs, 0.45) {
                cuboid(mesh, lot, &w, floor - 0.3, floor + 1.4, Layer::Stone, Layer::Stone, STONE_TINT);
            }
            if near {
                graves(world, mesh, lot, &area, joint, floor);
            }
        }
        ServiceModule::NewCell => {
            if ground {
                patch(world, mesh, lot, area, (Layer::Gravel, [0.66, 0.58, 0.47]), 0.09);
            }
            landfill_cell(mesh, lot, &area, joint, floor, near);
            if near {
                fence_runs(mesh, lot, &runs, floor - 0.3);
            }
        }
        ServiceModule::ExtraField => {
            if ground {
                patch(world, mesh, lot, area, (Layer::Lawn, [0.86, 0.9, 0.72]), 0.09);
            }
            solar_rows(mesh, lot, &area, joint, floor, near);
            if near {
                fence_runs(mesh, lot, &runs, floor - 0.3);
            }
        }
        ServiceModule::DetentionWing => {
            if let Some(civic) = Civic::of(service.kind, lot) {
                civic.detention_wing(world, mesh, lot, &area, joint, ground);
            }
        }
        _ => {}
    }
}

/// Allées en croix et rangées de tombes d'un nouveau carré.
fn graves(world: &World, mesh: &mut UrbanMesh, lot: &Lot, area: &Footprint, joint: Joint, floor: f32) {
    let c = [(area.r0 + area.r1) * 0.5, (area.f0 + area.f1) * 0.5];
    let inner = grow(area, -2.5);
    // Allée principale depuis le service, allée en travers au milieu.
    let (main, cross) = match joint {
        Joint::Back => (Footprint { r0: c[0] - 1.5, r1: c[0] + 1.5, f0: inner.f0, f1: area.f1 }, Footprint { f0: c[1] - 1.2, f1: c[1] + 1.2, ..inner }),
        Joint::Left => (Footprint { f0: c[1] - 1.5, f1: c[1] + 1.5, r0: inner.r0, r1: area.r1 }, Footprint { r0: c[0] - 1.2, r1: c[0] + 1.2, ..inner }),
        Joint::Right => (Footprint { f0: c[1] - 1.5, f1: c[1] + 1.5, r0: area.r0, r1: inner.r1 }, Footprint { r0: c[0] - 1.2, r1: c[0] + 1.2, ..inner }),
    };
    for path in [main, cross] {
        patch(world, mesh, lot, path, (Layer::Gravel, [0.9, 0.87, 0.8]), 0.12);
    }
    // Quatre quartiers entre les allées.
    let (rm, fm) = (c[0], c[1]);
    let quarters = [
        Footprint { r0: inner.r0, r1: rm - 3.0, f0: inner.f0, f1: fm - 2.7 },
        Footprint { r0: rm + 3.0, r1: inner.r1, f0: inner.f0, f1: fm - 2.7 },
        Footprint { r0: inner.r0, r1: rm - 3.0, f0: fm + 2.7, f1: inner.f1 },
        Footprint { r0: rm + 3.0, r1: inner.r1, f0: fm + 2.7, f1: inner.f1 },
    ];
    // Au plus ~160 tombes : le pas s'élargit sur les grands carrés.
    let room: f32 = quarters.iter().map(|q| q.width().max(0.0) * q.depth().max(0.0)).sum();
    let scale = (room / (160.0 * 2.4 * 3.4)).sqrt().max(1.0);
    let (pr, pf) = (2.4 * scale, 3.4 * scale);
    let mut dice = Dice(hash(0x7037 ^ (area.r0.to_bits() as u64) ^ (u64::from(area.f0.to_bits()) << 20)));
    let up = [0.0, 1.0, 0.0];
    for q in &quarters {
        let (nr, nf) = ((q.width() / pr).floor() as i32, (q.depth() / pf).floor() as i32);
        for i in 0..nr.max(0) {
            for j in 0..nf.max(0) {
                let r = q.r0 + pr * (i as f32 + 0.5);
                let f = q.f0 + pf * (j as f32 + 0.5);
                let grey = dice.range(0.55, 0.9);
                let tint = [grey, grey * 0.98, grey * 0.95];
                let slab = Footprint { r0: r - 0.45, r1: r + 0.45, f0: f - 1.0, f1: f + 0.9 };
                let top: Vec<[f32; 3]> = slab.corners(lot).iter().map(|p| [p[0], floor + 0.2, p[1]]).collect();
                mesh.surface(&top, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], Layer::Concrete, tint, up);
                let stone = Footprint { r0: r - 0.4, r1: r + 0.4, f0: f + 0.9, f1: f + 1.1 };
                cuboid(mesh, lot, &stone, floor - 0.1, floor + dice.range(0.7, 1.0), Layer::Stone, Layer::Stone, tint);
            }
        }
    }
}

/// Nouvelle alvéole : talus, fosse bâchée, déchets en cours de dépôt,
/// piste.
fn landfill_cell(mesh: &mut UrbanMesh, lot: &Lot, area: &Footprint, joint: Joint, floor: f32, near: bool) {
    let cell = grow(area, -5.0);
    let up = [0.0, 1.0, 0.0];
    // Talus enherbés autour de la fosse.
    let berm = 2.6;
    let berms = [
        Footprint { f1: cell.f0 + berm, ..cell },
        Footprint { f0: cell.f1 - berm, ..cell },
        Footprint { r1: cell.r0 + berm, ..cell },
        Footprint { r0: cell.r1 - berm, ..cell },
    ];
    for b in &berms {
        cuboid(mesh, lot, b, floor - 0.3, floor + 1.6, Layer::Lawn, Layer::Lawn, [0.62, 0.72, 0.42]);
    }
    // Bâche sombre sur le fond.
    let pit = grow(&cell, -berm);
    let top: Vec<[f32; 3]> = pit.corners(lot).iter().map(|p| [p[0], floor + 0.35, p[1]]).collect();
    mesh.surface(&top, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], Layer::Plaster, [0.15, 0.18, 0.17], up);
    if !near {
        return;
    }
    // Déchets déjà déposés, côté service.
    let dump = match joint {
        Joint::Back => Footprint { f0: pit.f1 - pit.depth() * 0.35, ..pit },
        Joint::Left => Footprint { r0: pit.r1 - pit.width() * 0.35, ..pit },
        Joint::Right => Footprint { r1: pit.r0 + pit.width() * 0.35, ..pit },
    };
    let mut dice = Dice(hash(0xA1E0 ^ u64::from(area.r0.to_bits()) ^ (u64::from(area.f0.to_bits()) << 16)));
    let colours = [[0.52, 0.44, 0.36], [0.35, 0.42, 0.55], [0.7, 0.68, 0.62], [0.62, 0.36, 0.3], [0.4, 0.5, 0.38]];
    for _ in 0..28 {
        let (r, f) = (dice.range(dump.r0 + 1.0, dump.r1 - 1.0), dice.range(dump.f0 + 1.0, dump.f1 - 1.0));
        let (w, d) = (dice.range(0.6, 1.6), dice.range(0.6, 1.6));
        let fp = Footprint { r0: r - w * 0.5, r1: r + w * 0.5, f0: f - d * 0.5, f1: f + d * 0.5 };
        cuboid(mesh, lot, &fp, floor + 0.3, floor + 0.35 + dice.range(0.4, 1.1), Layer::Plaster, Layer::Plaster, dice.pick(&colours));
    }
    // Compacteur au travail.
    let c = [(dump.r0 + dump.r1) * 0.5, (dump.f0 + dump.f1) * 0.5];
    let body = Footprint { r0: c[0] - 1.4, r1: c[0] + 1.4, f0: c[1] - 2.4, f1: c[1] + 2.4 };
    cuboid(mesh, lot, &body, floor + 0.4, floor + 2.4, Layer::Plaster, Layer::Plaster, [0.92, 0.72, 0.16]);
    let cab = Footprint { r0: c[0] - 1.0, r1: c[0] + 1.0, f0: c[1] - 1.6, f1: c[1] + 0.2 };
    cuboid(mesh, lot, &cab, floor + 2.4, floor + 3.6, Layer::CurtainWall, Layer::FlatRoof, [0.7, 0.75, 0.8]);
}

/// Champ supplémentaire : rangées de panneaux inclinés, onduleur.
fn solar_rows(mesh: &mut UrbanMesh, lot: &Lot, area: &Footprint, joint: Joint, floor: f32, near: bool) {
    let inner = grow(area, -4.0);
    let (depth, pitch) = (3.2, 6.0);
    let rows = ((inner.depth() + pitch - depth) / pitch).floor().max(1.0) as u32;
    let segment = 18.0;
    let pieces = (inner.width() / (segment + 1.0)).ceil().max(1.0) as u32;
    let len = (inner.width() - (pieces - 1) as f32) / pieces as f32;
    for j in 0..rows {
        let f0 = inner.f0 + pitch * j as f32;
        let f1 = f0 + depth;
        for k in 0..pieces {
            let r0 = inner.r0 + (len + 1.0) * k as f32;
            let r1 = r0 + len;
            extrude(mesh, lot, true, (r0, r1), &[(f0, floor + 2.1), (f1, floor + 0.7)], &[Layer::Solar], WHITE);
            if near {
                for r in [r0 + 0.6, r1 - 0.6] {
                    let leg = Footprint { r0: r - 0.08, r1: r + 0.08, f0: f0 + 0.5, f1: f0 + 0.66 };
                    cuboid(mesh, lot, &leg, floor - 0.3, floor + 1.9, Layer::Concrete, Layer::Concrete, [0.6, 0.62, 0.64]);
                }
            }
        }
    }
    // Onduleur au coin le plus proche du service.
    let (r, f) = match joint {
        Joint::Back => (area.r1 - 3.5, area.f1 - 2.2),
        Joint::Left => (area.r1 - 2.2, area.f1 - 3.5),
        Joint::Right => (area.r0 + 2.2, area.f1 - 3.5),
    };
    let cabin = Footprint { r0: r - 1.2, r1: r + 1.2, f0: f - 1.0, f1: f + 1.0 };
    cuboid(mesh, lot, &cabin, floor - 0.3, floor + 2.5, Layer::Concrete, Layer::FlatRoof, [0.9, 0.9, 0.88]);
}

impl Civic {
    /// Aile de détention de la prison : enceinte prolongée, miradors aux
    /// coins, bâtiment de cellules et cour.
    fn detention_wing(&self, world: &World, mesh: &mut UrbanMesh, lot: &Lot, area: &Footprint, joint: Joint, ground: bool) {
        let Some((main, h)) = self.annex.enclosure else { return };
        let near = !lot.far;
        let floor = service_floor(world, lot);
        let wall = match joint {
            Joint::Back => Footprint { f0: area.f0 + 3.0, f1: main.f0, ..main },
            Joint::Left => Footprint { r0: area.r0 + 3.0, r1: main.r0, ..main },
            Joint::Right => Footprint { r0: main.r1, r1: area.r1 - 3.0, ..main },
        };
        if ground {
            patch(world, mesh, lot, *area, (Layer::Lawn, LAWN_TINT), 0.09);
            if near {
                patch(world, mesh, lot, grow(&wall, -0.5), (Layer::Gravel, [0.78, 0.76, 0.72]), 0.11);
            }
        }
        let inner = grow(&wall, -5.0);
        let (bar, yard) = match joint {
            Joint::Back => {
                let bar = Footprint { r0: inner.r0 + 4.0, r1: inner.r1 - 4.0, f0: inner.f0, f1: inner.f0 + 12.0 };
                (bar, Footprint { f0: bar.f1 + 4.0, ..inner })
            }
            Joint::Left => {
                let bar = Footprint { r0: inner.r0, r1: inner.r0 + 12.0, f0: inner.f0 + 4.0, f1: inner.f1 - 4.0 };
                (bar, Footprint { r0: bar.r1 + 4.0, ..inner })
            }
            Joint::Right => {
                let bar = Footprint { r0: inner.r1 - 12.0, r1: inner.r1, f0: inner.f0 + 4.0, f1: inner.f1 - 4.0 };
                (bar, Footprint { r1: bar.r0 - 4.0, ..inner })
            }
        };
        if ground && near && yard.width() > 2.0 && yard.depth() > 2.0 {
            patch(world, mesh, lot, yard, (Layer::Asphalt, [0.7, 0.7, 0.7]), 0.13);
        }
        // Murs des trois côtés neufs ; le quatrième est l'ancien mur du fond.
        let runs = outer_runs(&wall, joint);
        let grey = [0.8, 0.79, 0.76];
        for side in run_walls(&wall, &runs, 0.5) {
            cuboid(mesh, lot, &side, floor - 0.3, floor + h, Layer::Concrete, Layer::Concrete, grey);
        }
        let corners = match joint {
            Joint::Back => [(wall.r0, wall.f0), (wall.r1, wall.f0)],
            Joint::Left => [(wall.r0, wall.f0), (wall.r0, wall.f1)],
            Joint::Right => [(wall.r1, wall.f0), (wall.r1, wall.f1)],
        };
        for (r, f) in corners {
            let shaft = Footprint { r0: r - 1.3, r1: r + 1.3, f0: f - 1.3, f1: f + 1.3 };
            let cabin = h + 4.0;
            cuboid(mesh, lot, &shaft, floor, floor + cabin, Layer::Concrete, Layer::Concrete, grey);
            if near {
                let glass = grow(&shaft, 0.6);
                cuboid(mesh, lot, &glass, floor + cabin, floor + cabin + 2.2, Layer::CurtainWall, Layer::Concrete, [0.75, 0.8, 0.86]);
                cuboid(mesh, lot, &grow(&glass, 0.3), floor + cabin + 2.2, floor + cabin + 2.55, Layer::Concrete, Layer::FlatRoof, [0.4, 0.42, 0.45]);
            }
        }
        let cells = Reserve { module: ServiceModule::DetentionWing, fp: bar, extra: Extra::Wing { height: FLOOR_M * 3.0, cells: true } };
        self.module_building(world, mesh, lot, &cells);
    }
}

/// Toit sur poteaux (quais, carports).
fn carport(mesh: &mut UrbanMesh, lot: &Lot, fp: &Footprint, h: f32, floor: f32, near: bool) {
    let steel = [0.36, 0.38, 0.42];
    cuboid(mesh, lot, fp, floor + h, floor + h + 0.35, Layer::Concrete, Layer::MetalRoof, [0.86, 0.87, 0.88]);
    if near {
        let under: Vec<[f32; 3]> = fp.corners(lot).iter().map(|p| [p[0], floor + h, p[1]]).collect();
        mesh.surface(&under, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], Layer::Plaster, [0.9, 0.9, 0.9], [0.0, -1.0, 0.0]);
        let (nr, nf) = (((fp.width() / 8.0).round() as u32).max(1), ((fp.depth() / 8.0).round() as u32).max(1));
        for i in 0..=nr {
            for j in [0, nf] {
                let p = lot.at(fp.r0 + 0.3 + (fp.width() - 0.6) * i as f32 / nr as f32, fp.f0 + 0.3 + (fp.depth() - 0.6) * j as f32 / nf as f32);
                tube(mesh, [p[0], floor - 0.3, p[1]], [p[0], floor + h, p[1]], 0.12, Layer::Concrete, steel);
            }
        }
    }
}

/// Quatre faces verticales d'une emprise (sans dessus).
fn walls_only(mesh: &mut UrbanMesh, lot: &Lot, fp: &Footprint, y0: f32, y1: f32, tint: [f32; 3]) {
    let c = fp.corners(lot);
    let mid = fp.center(lot);
    for i in 0..4 {
        let (a, b) = (c[i], c[(i + 1) % 4]);
        let out = [(a[0] + b[0]) * 0.5 - mid[0], (a[1] + b[1]) * 0.5 - mid[1]];
        mesh.wall(a, b, y0, y1, y0, Layer::Plaster, tint, out);
    }
}

/// Toit à sheds : dents de scie dans la profondeur, vitrage vers la rue.
fn sheds(mesh: &mut UrbanMesh, lot: &Lot, fp: &Footprint, eave: f32, (gable, tint): Skin) {
    let n = ((fp.depth() / 7.0).round() as u32).max(2);
    let step = fp.depth() / n as f32;
    let rise = (step * 0.45).min(3.2);
    let p = |r: f32, f: f32, y: f32| {
        let q = lot.at(r, f);
        [q[0], y, q[1]]
    };
    let ahead = [lot.front[0], 0.0, lot.front[1]];
    let along = [lot.right[0], 0.0, lot.right[1]];
    for k in 0..n {
        let (fa, fb) = (fp.f0 + step * k as f32, fp.f0 + step * (k + 1) as f32);
        let slope = [-lot.front[0] * rise, step, -lot.front[1] * rise];
        mesh.surface(
            &[p(fp.r0, fa, eave), p(fp.r1, fa, eave), p(fp.r1, fb, eave + rise), p(fp.r0, fb, eave + rise)],
            along,
            ahead,
            Layer::MetalRoof,
            [0.7, 0.72, 0.75],
            slope,
        );
        mesh.polygon(
            &[p(fp.r0, fb, eave), p(fp.r1, fb, eave), p(fp.r1, fb, eave + rise), p(fp.r0, fb, eave + rise)],
            &[[0.0, 1.0], [fp.width() / 4.0, 1.0], [fp.width() / 4.0, 0.0], [0.0, 0.0]],
            Layer::CurtainWall,
            [0.75, 0.8, 0.86],
            ahead,
        );
        for (r, sign) in [(fp.r0, -1.0f32), (fp.r1, 1.0)] {
            let out = [lot.right[0] * sign, 0.0, lot.right[1] * sign];
            mesh.surface(&[p(r, fa, eave), p(r, fb, eave), p(r, fb, eave + rise)], ahead, [0.0, -1.0, 0.0], gable, tint, out);
        }
    }
}

/// Voûte en berceau dans la profondeur, lunettes vitrées aux deux bouts.
fn vault(mesh: &mut UrbanMesh, lot: &Lot, fp: &Footprint, eave: f32, _: Skin) {
    let n = 8;
    let a = fp.width() * 0.5;
    let rise = (a * 0.45).min(6.0);
    let c = (fp.r0 + fp.r1) * 0.5;
    let arc: Vec<(f32, f32)> = (0..=n)
        .map(|k| {
            let t = std::f32::consts::PI * k as f32 / n as f32;
            (c - a * t.cos(), eave + rise * t.sin())
        })
        .collect();
    let p = |r: f32, f: f32, y: f32| {
        let q = lot.at(r, f);
        [q[0], y, q[1]]
    };
    let ahead = [lot.front[0], 0.0, lot.front[1]];
    for k in 0..n {
        let ((r0, y0), (r1, y1)) = (arc[k], arc[k + 1]);
        let t = std::f32::consts::PI * (k as f32 + 0.5) / n as f32;
        let (nr, ny) = (-t.cos() / a, t.sin() / rise);
        let facing = [lot.right[0] * nr, ny, lot.right[1] * nr];
        let across = [lot.right[0], 0.0, lot.right[1]];
        mesh.surface(&[p(r0, fp.f0, y0), p(r1, fp.f0, y1), p(r1, fp.f1, y1), p(r0, fp.f1, y0)], ahead, across, Layer::MetalRoof, [0.66, 0.7, 0.74], facing);
    }
    for (f, sign) in [(fp.f0, -1.0f32), (fp.f1, 1.0)] {
        let pts: Vec<[f32; 3]> = arc.iter().map(|&(r, y)| p(r, f, y)).collect();
        mesh.surface(&pts, [lot.right[0], 0.0, lot.right[1]], [0.0, -1.0, 0.0], Layer::CurtainWall, [0.75, 0.8, 0.86], [ahead[0] * sign, 0.0, ahead[2] * sign]);
    }
}

/// Tronc de cône vertical : rayons bas et haut, hauteurs, `n` côtés.
fn drum(mesh: &mut UrbanMesh, lot: &Lot, c: [f32; 2], (ra, rb): (f32, f32), (y0, y1): (f32, f32), n: u32, (layer, tint): Skin) {
    let point = |rad: f32, k: u32, y: f32| {
        let t = std::f32::consts::TAU * k as f32 / n as f32;
        let q = lot.at(c[0] + rad * t.cos(), c[1] + rad * t.sin());
        [q[0], y, q[1]]
    };
    let centre = lot.at(c[0], c[1]);
    let [um, vm] = layer.size_m();
    let side = std::f32::consts::TAU * ra.max(rb) / n as f32;
    for k in 0..n {
        let t = std::f32::consts::TAU * (k as f32 + 0.5) / n as f32;
        let d = lot.at(c[0] + t.cos(), c[1] + t.sin());
        let up = (ra - rb) / (y1 - y0).max(0.01);
        let facing = [d[0] - centre[0], up, d[1] - centre[1]];
        let (u1, v) = (side / um, (y1 - y0) / vm);
        mesh.polygon(
            &[point(ra, k, y0), point(ra, k + 1, y0), point(rb, k + 1, y1), point(rb, k, y1)],
            &[[0.0, v], [u1, v], [u1, 0.0], [0.0, 0.0]],
            layer,
            tint,
            facing,
        );
    }
}

/// Disque horizontal tourné vers le haut.
fn disc(mesh: &mut UrbanMesh, lot: &Lot, c: [f32; 2], radius: f32, y: f32, n: u32, (layer, tint): Skin) {
    let pts: Vec<[f32; 3]> = (0..n)
        .map(|k| {
            let t = std::f32::consts::TAU * k as f32 / n as f32;
            let q = lot.at(c[0] + radius * t.cos(), c[1] + radius * t.sin());
            [q[0], y, q[1]]
        })
        .collect();
    mesh.surface(&pts, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], layer, tint, [0.0, 1.0, 0.0]);
}

/// Clôture à poteaux et trois lisses, portail ouvert de 5 m sur la rue à
/// l'axe `gate`.
fn fence_with_gate(mesh: &mut UrbanMesh, lot: &Lot, fp: &Footprint, gate: f32, ground: f32) {
    let tint = [0.32, 0.38, 0.34];
    let at = |r: f32, f: f32, y: f32| {
        let q = lot.at(r, f);
        [q[0], y, q[1]]
    };
    let (g0, g1) = (gate - 2.5, gate + 2.5);
    let runs = [
        ((fp.r0, fp.f0), (fp.r1, fp.f0)),
        ((fp.r0, fp.f0), (fp.r0, fp.f1)),
        ((fp.r1, fp.f0), (fp.r1, fp.f1)),
        ((fp.r0, fp.f1), (g0, fp.f1)),
        ((g1, fp.f1), (fp.r1, fp.f1)),
    ];
    for ((ra, fa), (rb, fb)) in runs {
        let len = (rb - ra).hypot(fb - fa);
        if len < 0.5 {
            continue;
        }
        let n = (len / 3.0).ceil() as u32;
        for k in 0..=n {
            let t = k as f32 / n as f32;
            let p = at(ra + (rb - ra) * t, fa + (fb - fa) * t, ground);
            tube(mesh, p, [p[0], ground + 2.1, p[2]], 0.05, Layer::Plaster, tint);
        }
        for y in [0.3f32, 1.15, 2.0] {
            tube(mesh, at(ra, fa, ground + y), at(rb, fb, ground + y), 0.025, Layer::Plaster, tint);
        }
    }
}

/// Dôme à sel : un cône bombé en deux anneaux.
fn dome(mesh: &mut UrbanMesh, lot: &Lot, c: [f32; 2], radius: f32, y: f32, n: u32) {
    let tint = [0.86, 0.85, 0.82];
    let ring = |rad: f32, h: f32, k: u32| {
        let t = std::f32::consts::TAU * k as f32 / n as f32;
        let q = lot.at(c[0] + rad * t.cos(), c[1] + rad * t.sin());
        [q[0], y + h, q[1]]
    };
    let height = radius * 0.9;
    let top = {
        let q = lot.at(c[0], c[1]);
        [q[0], y + height, q[1]]
    };
    for k in 0..n {
        let t = std::f32::consts::TAU * (k as f32 + 0.5) / n as f32;
        let dir = lot.at(c[0] + t.cos(), c[1] + t.sin());
        let centre = lot.at(c[0], c[1]);
        let o = [dir[0] - centre[0], dir[1] - centre[1]];
        let low = [o[0], 0.5, o[1]];
        let high = [o[0], 1.6, o[1]];
        mesh.polygon(
            &[ring(radius, 0.0, k), ring(radius, 0.0, k + 1), ring(radius * 0.7, height * 0.65, k + 1), ring(radius * 0.7, height * 0.65, k)],
            &[[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
            Layer::Concrete,
            tint,
            low,
        );
        mesh.polygon(
            &[ring(radius * 0.7, height * 0.65, k), ring(radius * 0.7, height * 0.65, k + 1), top],
            &[[0.0, 1.0], [1.0, 1.0], [0.5, 0.0]],
            Layer::Concrete,
            tint,
            high,
        );
    }
}

/// Places de parking peintes le long des deux grands bords.
fn stalls(world: &World, mesh: &mut UrbanMesh, lot: &Lot, fp: &Footprint) {
    let white = [0.95, 0.95, 0.95];
    let rows: &[(f32, f32)] = if fp.depth() >= 12.0 { &[(fp.f0 + 0.3, fp.f0 + 5.0), (fp.f1 - 5.0, fp.f1 - 0.3)] } else { &[(fp.f1 - 5.0, fp.f1 - 0.3)] };
    let n = ((fp.width() - 1.0) / 2.6).floor() as u32;
    for &(f0, f1) in rows {
        for k in 0..=n {
            let r = fp.r0 + 0.5 + 2.6 * k as f32;
            ground_patch(world, mesh, lot, &Footprint { r0: r - 0.06, r1: r + 0.06, f0, f1 }, Layer::Plaster, white, 0.15);
        }
    }
}

/// Hélistation : anneau jaune, disque sombre, « H » blanc, à la hauteur `y`.
fn helipad(mesh: &mut UrbanMesh, lot: &Lot, pad: &Pad, y: f32, near: bool) {
    let up = [0.0, 1.0, 0.0];
    let disc = |radius: f32, lift: f32| -> Vec<[f32; 3]> {
        (0..12)
            .map(|k| {
                let a = std::f32::consts::TAU * k as f32 / 12.0;
                let q = lot.at(pad.at[0] + radius * a.cos(), pad.at[1] + radius * a.sin());
                [q[0], y + lift, q[1]]
            })
            .collect()
    };
    let r = pad.radius;
    mesh.polygon(&disc(r * 0.95, 0.01), &[[0.5, 0.5]; 12], Layer::Plaster, [0.95, 0.78, 0.15], up);
    mesh.polygon(&disc(r * 0.85, 0.02), &[[0.5, 0.5]; 12], Layer::Plaster, [0.3, 0.32, 0.34], up);
    if !near {
        return;
    }
    let (cr, cf) = (pad.at[0], pad.at[1]);
    let (w, hh) = (r * 0.12, r * 0.42);
    let bars = [
        Footprint { r0: cr - hh * 0.7 - w, r1: cr - hh * 0.7, f0: cf - hh, f1: cf + hh },
        Footprint { r0: cr + hh * 0.7, r1: cr + hh * 0.7 + w, f0: cf - hh, f1: cf + hh },
        Footprint { r0: cr - hh * 0.7, r1: cr + hh * 0.7, f0: cf - w * 0.5, f1: cf + w * 0.5 },
    ];
    for b in bars {
        let pts: Vec<[f32; 3]> = b.corners(lot).iter().map(|q| [q[0], y + 0.03, q[1]]).collect();
        mesh.polygon(&pts, &[[0.5, 0.5]; 4], Layer::Plaster, WHITE, up);
    }
}

/// Fronton : triangle sur la façade `front`, deux rampants jusqu'à `depth`
/// en arrière.
#[allow(clippy::too_many_arguments)]
fn pediment(mesh: &mut UrbanMesh, lot: &Lot, (r0, r1): (f32, f32), front: f32, depth: f32, y: f32, wall: Skin, cover: Skin) {
    let rise = (r1 - r0) * 0.17;
    let mid = (r0 + r1) * 0.5;
    let p = |r: f32, f: f32, y: f32| {
        let q = lot.at(r, f);
        [q[0], y, q[1]]
    };
    let along = [lot.right[0], 0.0, lot.right[1]];
    let ahead = [lot.front[0], 0.0, lot.front[1]];
    mesh.surface(&[p(r0, front, y), p(r1, front, y), p(mid, front, y + rise)], along, [0.0, -1.0, 0.0], wall.0, wall.1, ahead);
    let back = front - depth;
    let slope = rise / ((r1 - r0) * 0.5);
    for (edge, sign) in [(r0 - 0.25, -1.0f32), (r1 + 0.25, 1.0)] {
        let low = y - 0.25 * slope;
        let pts = [p(edge, front + 0.25, low), p(mid, front + 0.25, y + rise), p(mid, back, y + rise), p(edge, back, low)];
        let facing = [lot.right[0] * sign * slope, 1.0, lot.right[1] * sign * slope];
        mesh.surface(&pts, ahead, along, cover.0, cover.1, facing);
    }
}

/// Marches du perron, de la rue (`floor - 0.3`) au plancher surélevé.
fn steps(mesh: &mut UrbanMesh, lot: &Lot, (r0, r1): (f32, f32), landing: f32, floor: f32, raise: f32) {
    let n = (raise / 0.4).round() as u32;
    for k in 0..n {
        let f1 = landing + 0.45 * (n - k) as f32;
        let fp = Footprint { r0: r0 - 0.3 * (n - k) as f32, r1: r1 + 0.3 * (n - k) as f32, f0: landing - 0.5, f1 };
        cuboid(mesh, lot, &fp, floor - 0.3, floor + 0.4 * (k + 1) as f32, Layer::Concrete, Layer::Sidewalk, [0.88, 0.87, 0.84]);
    }
}

/// Pictogramme de service sur un caisson, face à la rue.
fn badge(mesh: &mut UrbanMesh, lot: &Lot, r: f32, f: f32, y: f32, size: f32, icon: u32) {
    let back = Footprint { r0: r - size * 0.5 - 0.08, r1: r + size * 0.5 + 0.08, f0: f - 0.16, f1: f };
    cuboid(mesh, lot, &back, y - 0.08, y + size + 0.08, Layer::Plaster, Layer::Plaster, [0.86, 0.87, 0.88]);
    let (u0, v0) = ((icon % 4) as f32 / 4.0, 1.0 - (icon / 4 + 1) as f32 / 4.0);
    let e = 0.004;
    // De gauche à droite pour qui regarde la façade depuis la rue.
    let (a, b) = (lot.at(r + size * 0.5, f + 0.01), lot.at(r - size * 0.5, f + 0.01));
    mesh.polygon(
        &[[a[0], y, a[1]], [b[0], y, b[1]], [b[0], y + size, b[1]], [a[0], y + size, a[1]]],
        &[[u0 + e, v0 + 0.25 - e], [u0 + 0.25 - e, v0 + 0.25 - e], [u0 + 0.25 - e, v0 + e], [u0 + e, v0 + e]],
        Layer::ServiceSigns,
        WHITE,
        [lot.front[0], 0.0, lot.front[1]],
    );
}

/// Cadran d'horloge (octogone, deux aiguilles) plaqué en `at`, tourné vers
/// `out` (repère de la parcelle).
fn clock(mesh: &mut UrbanMesh, lot: &Lot, at: [f32; 2], out: [f32; 2], y: f32, radius: f32) {
    let side = [out[1], -out[0]];
    let point = |s: f32, h: f32, lift: f32| {
        let q = lot.at(at[0] + side[0] * s + out[0] * lift, at[1] + side[1] * s + out[1] * lift);
        [q[0], y + h, q[1]]
    };
    let facing = {
        let o = [lot.right[0] * out[0] + lot.front[0] * out[1], lot.right[1] * out[0] + lot.front[1] * out[1]];
        [o[0], 0.0, o[1]]
    };
    let disc = |r: f32, lift: f32| -> Vec<[f32; 3]> {
        (0..8)
            .map(|k| {
                let a = std::f32::consts::TAU * (k as f32 + 0.5) / 8.0;
                point(r * a.cos(), r * a.sin(), lift)
            })
            .collect()
    };
    let dark = [0.12, 0.12, 0.14];
    // Anneau sombre, puis le cadran clair.
    mesh.polygon(&disc(radius * 1.15, 0.0), &[[0.5, 0.5]; 8], Layer::Plaster, dark, facing);
    mesh.polygon(&disc(radius, 0.01), &[[0.5, 0.5]; 8], Layer::Plaster, [1.0, 0.99, 0.95], facing);
    // Petite aiguille sur dix heures, grande sur deux heures.
    for (angle, len, w) in [(2.6f32, 0.55, 0.07), (0.5, 0.85, 0.05)] {
        let (c, s) = (angle.cos(), angle.sin());
        let (nx, ny) = (-s * w, c * w);
        let hand = [
            point(nx, ny, 0.03),
            point(c * radius * len + nx, s * radius * len + ny, 0.03),
            point(c * radius * len - nx, s * radius * len - ny, 0.03),
            point(-nx, -ny, 0.03),
        ];
        mesh.polygon(&hand, &[[0.5, 0.5]; 4], Layer::Plaster, dark, facing);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::urban::service_lot;

    fn world() -> World {
        World::new(sim_core::SimConfig::default(), 1, sim_core::Terrain::at_altitude(64, 64, 500))
    }

    /// Parcelle d'un service, face au sud, centrée en `(x, z)`.
    fn lot(kind: ServiceKind, x: f32, z: f32, far: bool) -> Lot {
        let (w, d) = kind.cells();
        let fixed = |v: i32| sim_core::Fixed::from_int(v);
        let plot = sim_core::Plot {
            center: sim_core::Point::new(fixed(x as i32), fixed(z as i32)),
            front: sim_core::Point::new(fixed(0), fixed(1)),
            half_width: fixed(w * 4),
            half_depth: fixed(d * 4),
        };
        service_lot(&plot, far)
    }

    /// Chaque extension se dessine dans son emprise, au fond comme sur les
    /// côtés, dans le budget de sommets.
    #[test]
    fn extensions_stay_on_their_plot_and_budget() {
        let world = world();
        let fixed = |v: i32| sim_core::Fixed::from_int(v);
        for module in ServiceModule::ALL.into_iter().filter(|m| m.is_extension()) {
            let kind = ServiceKind::ALL.iter().copied().find(|k| module.fits(*k)).unwrap();
            let (w, d) = kind.cells();
            let plot = sim_core::Plot {
                center: sim_core::Point::new(fixed(250), fixed(250)),
                front: sim_core::Point::new(fixed(0), fixed(1)),
                half_width: fixed(w * 4),
                half_depth: fixed(d * 4),
            };
            let (ew, ed) = module.extension_cells(kind).unwrap();
            let side_w = w * ed / d;
            let exts = [
                sim_core::Plot { center: plot.at(fixed(0), -(plot.half_depth + fixed(ed * 4))), half_depth: fixed(ed * 4), half_width: fixed(ew * 4), ..plot },
                sim_core::Plot { center: plot.at(-(plot.half_width + fixed(side_w * 4)), fixed(0)), half_width: fixed(side_w * 4), ..plot },
                sim_core::Plot { center: plot.at(plot.half_width + fixed(side_w * 4), fixed(0)), half_width: fixed(side_w * 4), ..plot },
            ];
            for (n, ext) in exts.iter().enumerate() {
                let mut modules = sim_core::Modules::default();
                modules.insert(sim_core::BuiltModule { module, built: sim_core::Tick::new(0), paid_cents: 1, plot: Some(*ext) });
                let service = sim_core::Service { id: 1, kind, plot, modules };
                for far in [false, true] {
                    let lot = service_lot(&plot, far);
                    let mut mesh = UrbanMesh::default();
                    push_extension(&world, &mut mesh, &lot, &service, module, ext, true);
                    let budget = if far { 600 } else { 5_000 };
                    assert!(!mesh.positions.is_empty(), "{module:?} {n} : rien de dessiné");
                    assert!(mesh.positions.len() <= budget, "{module:?} {n} far={far} : {} sommets", mesh.positions.len());
                    for p in &mesh.positions {
                        let q = sim_core::Point::new(
                            sim_core::Fixed::from_ratio((p[0] * 100.0) as i32, 100),
                            sim_core::Fixed::from_ratio((p[2] * 100.0) as i32, 100),
                        );
                        // L'enceinte de la prison rejoint son ancien mur, sur la parcelle.
                        let margin = sim_core::Fixed::from_ratio(3, 2);
                        assert!(ext.contains(q, margin) || plot.contains(q, margin), "{module:?} {n} : sommet hors de l'emprise {p:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn civic_buildings_fit_their_parcel_and_budget_in_every_district() {
        let world = world();
        let mut seen = std::collections::BTreeSet::new();
        for kind in ServiceKind::ALL.iter().copied().filter(|k| Program::of(*k).is_some()) {
            for k in 0..40 {
                let (x, z) = (130.0 + 97.0 * k as f32, 150.0 + 61.0 * (k % 7) as f32);
                let near = lot(kind, x, z, false);
                let civic = Civic::of(kind, &near).expect("procédural");
                seen.insert(format!("{:?}", civic.district));
                let mut mesh = UrbanMesh::default();
                civic.push_building(&world, &mut mesh, &near);
                assert!(mesh.positions.len() <= 5_000, "{kind:?} : {} sommets", mesh.positions.len());
                let mut far = UrbanMesh::default();
                civic.push_building(&world, &mut far, &lot(kind, x, z, true));
                assert!(far.positions.len() <= 400, "{kind:?} au loin : {} sommets", far.positions.len());
                // Rien hors de la parcelle (mâts et marches compris).
                let [cx, cz] = near.center;
                for p in &mesh.positions {
                    let (dx, dz) = (p[0] - cx, p[2] - cz);
                    let r = dx * near.right[0] + dz * near.right[1];
                    let f = dx * near.front[0] + dz * near.front[1];
                    assert!(r.abs() <= near.half_width + 0.5 && f <= near.ahead + 0.3 && f >= -near.back - 0.5, "{kind:?} déborde : r {r} f {f}");
                }
                for t in civic.trees(&near) {
                    assert!(t[0].abs() < near.half_width && t[1] < 0.0 && t[1] > -near.depth(), "{kind:?} : arbre {t:?}");
                }
            }
        }
        assert_eq!(seen.len(), 4, "quartiers vus : {seen:?}");
    }

    /// Chaque module d'un service procédural a sa place : dans la parcelle,
    /// hors du bâtiment et des autres réserves ; toutes les combinaisons
    /// tiennent dans la parcelle et dans les budgets.
    #[test]
    fn civic_modules_have_a_place_and_fit_in_every_combination() {
        let world = world();
        let overlap = |a: &Footprint, b: &Footprint| a.r0 < b.r1 - 0.6 && b.r0 < a.r1 - 0.6 && a.f0 < b.f1 - 0.6 && b.f0 < a.f1 - 0.6;
        let mut drawn = 0;
        for kind in ServiceKind::ALL.iter().copied().filter(|k| Program::of(*k).is_some()) {
            let possible: Vec<ServiceModule> = ServiceModule::for_kind(kind).filter(|m| !m.is_extension()).collect();
            if possible.is_empty() {
                continue;
            }
            for k in 0..16 {
                let (x, z) = (130.0 + 97.0 * k as f32, 150.0 + 61.0 * (k % 7) as f32);
                let near = lot(kind, x, z, false);
                let civic = Civic::of(kind, &near).expect("procédural");
                let a = &civic.annex;
                let base: Vec<Footprint> = [Some(civic.body), Some(civic.centre)]
                    .into_iter()
                    .chain([a.garage.map(|g| g.fp), a.slab.map(|x| x.0), a.hose.map(|x| x.0), a.parking, a.emergency, a.enclosure.map(|x| x.0)])
                    .chain([civic.grounds.gym.map(|x| x.0), civic.grounds.field, civic.grounds.quad])
                    .flatten()
                    .chain(civic.wings.iter().map(|w| w.0))
                    .chain(a.aprons.iter().copied())
                    // Ouvrages : `taken` couvre toute la parcelle (pas d'arbre).
                    .chain(a.taken.iter().copied().filter(|t| t.width() < near.half_width * 2.0 - 0.1))
                    .chain(a.shelter.map(|x| x.0))
                    .chain(a.dome.map(|(c, r)| Footprint { r0: c[0] - r, r1: c[0] + r, f0: c[1] - r, f1: c[1] + r }))
                    .chain(a.yard.as_ref().map(|y| Footprint { r0: y.lane.0 - 1.3, r1: y.lane.0 + 1.3, f0: y.lane.1, f1: near.ahead }))
                    .chain(works_areas(a.works.as_ref()))
                    .collect();
                for (i, m) in possible.iter().enumerate() {
                    let r = a.reserves.iter().find(|r| r.module == *m).unwrap_or_else(|| panic!("{kind:?} : pas de place pour {m:?}"));
                    for fp in r.areas() {
                        assert!(
                            fp.r0 >= -near.half_width - 0.01 && fp.r1 <= near.half_width + 0.01 && fp.f0 >= -near.back - 0.01 && fp.f1 <= near.ahead + 0.01,
                            "{kind:?} : {m:?} hors de la parcelle {fp:?}"
                        );
                        assert!(fp.width() > 2.5 && fp.depth() > 2.5, "{kind:?} : {m:?} trop petit {fp:?}");
                        // Hélistation de toit : au-dessus du corps, par construction.
                        if matches!(r.extra, Extra::Pad(_)) {
                            assert!(
                                base.iter().any(|b| b.r0 <= fp.r0 + 0.01 && fp.r1 <= b.r1 + 0.01 && b.f0 <= fp.f0 + 0.01 && fp.f1 <= b.f1 + 0.01),
                                "{kind:?} : hélistation hors du toit"
                            );
                            continue;
                        }
                        for b in &base {
                            assert!(!overlap(&fp, b), "{kind:?} : {m:?} {fp:?} chevauche {b:?}");
                        }
                    }
                    for other in &possible[i + 1..] {
                        let o = a.reserves.iter().find(|r| r.module == *other).expect("place");
                        for (p, q) in r.areas().iter().flat_map(|p| o.areas().into_iter().map(move |q| (*p, q))) {
                            assert!(!overlap(&p, &q), "{kind:?} : {m:?} et {other:?} se chevauchent");
                        }
                    }
                }
                let far_lot = lot(kind, x, z, true);
                let far_civic = Civic::of(kind, &far_lot).expect("procédural");
                for mask in 0..1u32 << possible.len() {
                    let mut modules = sim_core::Modules::default();
                    for (i, m) in possible.iter().enumerate().filter(|(i, _)| mask & 1 << i != 0) {
                        modules.insert(sim_core::BuiltModule { module: *m, built: sim_core::Tick::new(i as u64), paid_cents: 1, plot: None });
                    }
                    let mut mesh = UrbanMesh::default();
                    civic.push_building(&world, &mut mesh, &near);
                    civic.push_modules(&world, &mut mesh, &near, &modules);
                    assert!(mesh.positions.len() <= 5_000, "{kind:?} {mask:b} : {} sommets", mesh.positions.len());
                    let [cx, cz] = near.center;
                    for p in &mesh.positions {
                        let (dx, dz) = (p[0] - cx, p[2] - cz);
                        let r = dx * near.right[0] + dz * near.right[1];
                        let f = dx * near.front[0] + dz * near.front[1];
                        assert!(r.abs() <= near.half_width + 0.5 && f <= near.ahead + 0.3 && f >= -near.back - 0.5, "{kind:?} {mask:b} déborde : r {r} f {f}");
                    }
                    let mut far = UrbanMesh::default();
                    far_civic.push_building(&world, &mut far, &far_lot);
                    far_civic.push_modules(&world, &mut far, &far_lot, &modules);
                    assert!(far.positions.len() <= 400, "{kind:?} {mask:b} au loin : {} sommets", far.positions.len());
                    drawn += 1;
                }
            }
        }
        assert!(drawn > 100);
    }

    /// Les annexes du catalogue tombent là où le modèle Blender laisse le
    /// sol libre, et chaque module du catalogue en a une.
    #[test]
    fn catalog_annexes_sit_on_free_ground() {
        for kind in ServiceKind::ALL.iter().copied().filter(|k| Program::of(*k).is_none()) {
            for module in ServiceModule::for_kind(kind).filter(|m| !m.is_extension()) {
                let near = lot(kind, 400.0, 400.0, false);
                let fp = catalog_reserve(kind, module, &near).unwrap_or_else(|| panic!("{kind:?} : pas de place pour {module:?}"));
                assert!(fp.r0 >= -near.half_width && fp.r1 <= near.half_width && fp.f0 >= -near.back && fp.f1 <= near.ahead, "{kind:?} {fp:?}");
                let part = &crate::catalog::ServiceDesign::of(kind).near;
                for t in part.indices.chunks_exact(3) {
                    let ps: Vec<[f32; 3]> = t.iter().map(|i| part.positions[*i as usize]).collect();
                    if ps.iter().all(|p| p[1] < 0.4) {
                        continue;
                    }
                    let (r0, r1) = (ps.iter().map(|p| p[0]).fold(f32::MAX, f32::min), ps.iter().map(|p| p[0]).fold(f32::MIN, f32::max));
                    let (f0, f1) =
                        (ps.iter().map(|p| near.ahead + p[2]).fold(f32::MAX, f32::min), ps.iter().map(|p| near.ahead + p[2]).fold(f32::MIN, f32::max));
                    let hit = r0 < fp.r1 && fp.r0 < r1 && f0 < fp.f1 && fp.f0 < f1;
                    assert!(!hit, "{kind:?} {module:?} : le modèle occupe [{r0}..{r1}] × [{f0}..{f1}]");
                }
            }
        }
    }

    /// Emprises au sol des équipements d'un ouvrage.
    fn works_areas(works: Option<&Works>) -> Vec<Footprint> {
        let square = |c: [f32; 2], r: f32| Footprint { r0: c[0] - r, r1: c[0] + r, f0: c[1] - r, f1: c[1] + r };
        match works {
            Some(Works::WaterTower { at, shaft, .. }) => vec![square(*at, *shaft)],
            Some(Works::Reservoir { at, radius }) => vec![square(*at, *radius)],
            Some(Works::Wells(w)) => w.iter().map(|c| square(*c, 1.0)).collect(),
            Some(Works::Batteries(u)) => u.clone(),
            Some(Works::Transformers { units, .. }) => units.iter().map(|c| square(*c, 1.6)).collect(),
            Some(Works::Outlet { channel }) => vec![*channel],
            None => Vec::new(),
        }
    }

    #[test]
    fn civic_care_rescue_and_depots_are_procedural() {
        let procedural: Vec<_> = ServiceKind::ALL.iter().filter(|k| Program::of(**k).is_some()).collect();
        assert_eq!(procedural.len(), 34);
    }
}

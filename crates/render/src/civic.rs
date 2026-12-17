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
//! # Déterminisme
//! Tout se tire du genre et de la parcelle (son centre) : rien à
//! sauvegarder, et le fantôme montre le bâtiment qui sera posé.

use sim_core::{ServiceKind, World};

use crate::kit::{Kit, Spot, place};
use crate::massing::{District, STONE_TINT, bay_m, deep_wall, fitted_wall};
use crate::urban::{
    Dice, FLOOR_M, Footprint, LAWN_TINT, Layer, Lot, PLASTER_TINTS, UrbanMesh, WHITE, cuboid, flat_roof, front_door, ground_patch, hash, pitched_roof, plinth,
    service_floor, tube,
};

/// Pavés du parvis.
const PAVING: (Layer, [f32; 3]) = (Layer::Sidewalk, [0.93, 0.92, 0.89]);
/// Cour de service (poste).
const YARD: (Layer, [f32; 3]) = (Layer::Concrete, [0.82, 0.82, 0.8]);

/// Cases de la planche des pictogrammes de services (`ServiceSigns`).
const CAP: u32 = 3;
const MAIL: u32 = 4;
const TEMPLE: u32 = 11;
const SHELTER: u32 = 15;

/// Famille de bâtiments procéduraux.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Program {
    /// Mairie, aide sociale, banque centrale, poste.
    Hall,
    /// École, lycée, collège, université.
    School,
}

impl Program {
    /// Famille d'un service ; `None` : il garde son modèle du catalogue.
    #[must_use]
    pub const fn of(kind: ServiceKind) -> Option<Self> {
        match kind {
            ServiceKind::CityHall | ServiceKind::WelfareOffice | ServiceKind::CentralBank | ServiceKind::PostOffice => Some(Self::Hall),
            ServiceKind::ElementarySchool | ServiceKind::HighSchool | ServiceKind::College | ServiceKind::University => Some(Self::School),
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
        let grand = matches!(kind, ServiceKind::CityHall | ServiceKind::CentralBank | ServiceKind::University);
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
        let roof = classic.then(|| {
            let (layer, tint) = district.roofing(seed);
            let tint = if layer == Layer::Slate { [0.5, 0.54, 0.62] } else { tint };
            ((layer, tint), dice.range(0.42, 0.58))
        });
        let floors = match kind {
            ServiceKind::CityHall | ServiceKind::CentralBank => 3,
            ServiceKind::WelfareOffice => 2 + u32::from(dice.chance(0.5)),
            ServiceKind::HighSchool | ServiceKind::College => 3,
            ServiceKind::University => 3 + u32::from(dice.chance(0.4)),
            _ => 2,
        };
        let height = floors as f32 * FLOOR_M;
        let raise = if classic && grand { 1.2 } else { 0.0 };
        let (hw, depth) = (lot.half_width, lot.depth());
        let setback = if grand {
            (depth * 0.22).clamp(5.0, 10.0)
        } else if school {
            (depth * 0.15).clamp(5.0, 8.0)
        } else {
            (depth * 0.18).clamp(4.0, 7.0)
        };
        let margin = (hw * 0.14).clamp(2.5, 6.0);
        let front = lot.ahead - setback;
        let body_depth = if school { (depth * 0.25).clamp(10.0, 14.0) } else { ((depth - setback) * 0.55).clamp(10.0, 18.0) };
        let mut body = Footprint { r0: -hw + margin, r1: hw - margin, f0: front - body_depth, f1: front };
        // Lycée, collège : le terrain de sport prend la droite de la parcelle.
        let sporty = matches!(kind, ServiceKind::HighSchool | ServiceKind::College);
        if sporty {
            body.r1 = body.r0 + body.width() * 0.62;
        }
        let axis = (body.r0 + body.r1) * 0.5;
        // Avant-corps : un nombre entier de travées de sa façade.
        let bay = bay_m(accent.0).max(3.0);
        let width = ((body.width() * dice.range(0.3, 0.38) / bay).round().max(2.0) * bay).min(body.width() - 6.0);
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
            grounds.playground = Some(play);
            grounds.porch = Some(Footprint { r0: (axis - 6.0).max(play.r0), r1: (axis + 6.0).min(play.r1), f0: body.f0 - 5.0, f1: body.f0 });
            if sporty {
                grounds.field = Some(Footprint { r0: body.r1 + 4.0, r1: hw - 2.5, f0: -lot.back + 2.5, f1: lot.ahead - 3.0 });
            }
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
            _ => 0,
        };
        let icon = match kind {
            ServiceKind::PostOffice => MAIL,
            ServiceKind::WelfareOffice => SHELTER,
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
            yard: kind == ServiceKind::PostOffice,
            flags,
            icon,
            grounds,
            axis,
        })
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
        let taken: Vec<Footprint> = [Some(self.body), Some(self.centre), g.playground, g.field, g.gym.map(|x| x.0), g.porch]
            .into_iter()
            .flatten()
            .chain(self.wings.iter().map(|w| w.0))
            .map(|fp| grow(&fp, 1.5))
            .collect();
        spots
            .into_iter()
            .filter(|[r, f]| r.abs() < hw - 1.0 && *f > -lot.back + 1.0 && !taken.iter().any(|t| t.r0 < *r && *r < t.r1 && t.f0 < *f && *f < t.f1))
            .map(|[r, f]| [r, f - lot.ahead])
            .collect()
    }

    /// Dessine le bâtiment et le sol de sa parcelle.
    pub fn push(&self, world: &World, mesh: &mut UrbanMesh, lot: &Lot) {
        self.ground(world, mesh, lot);
        self.push_building(world, mesh, lot);
    }

    /// Le bâtiment seul (fantôme, vignettes, cible de démolition).
    pub fn push_building(&self, world: &World, mesh: &mut UrbanMesh, lot: &Lot) {
        let near = !lot.far;
        let mut dice = Dice(self.seed ^ 0xC1C1);
        let floor = service_floor(world, lot);
        let level = floor + self.raise;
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
            self.tower(mesh, lot, &fp, (eave, level + h), level, near);
        }
        self.school_buildings(world, mesh, lot, floor, near);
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
        if spare > 3.5 {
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
        self.school_grounds(world, mesh, lot);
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
    fn tower(&self, mesh: &mut UrbanMesh, lot: &Lot, fp: &Footprint, (y0, y1): (f32, f32), base: f32, near: bool) {
        let stone = self.blind_of_accent();
        self.block(mesh, lot, fp, (y0, y1), base, stone, None, false);
        let cap = grow(fp, 0.3);
        cuboid(mesh, lot, &cap, y1, y1 + 0.5, stone.0, stone.0, stone.1);
        match self.roof {
            Some(((layer, tint), _)) => pitched_roof(mesh, lot, &grow(fp, 0.1), y1 + 0.5, 1.05, true, layer, tint, stone.0, stone.1, base),
            None => flat_roof(mesh, lot, fp, y1 + 0.5, None),
        }
        if !near {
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

    #[test]
    fn halls_and_schools_are_procedural_for_now() {
        let procedural: Vec<_> = ServiceKind::ALL.iter().filter(|k| Program::of(**k).is_some()).collect();
        assert_eq!(procedural.len(), 8);
    }
}

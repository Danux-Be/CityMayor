//! Immeubles procéduraux : des volumes et des toits qui épousent la parcelle.
//!
//! # Principe
//! Un immeuble est une **composition** de blocs rectangulaires dans le repère
//! de sa parcelle : corps sur rue, ailes, fond de cour, attique en retrait,
//! tour sur socle. Les murs, les toits, les corniches et la cour s'en
//! déduisent. Les façades prennent leurs fenêtres dans les textures de
//! `urban.rs`, en nombre entier de travées.
//!
//! Le style est européen et mitoyen : façade au trottoir, murs aveugles sur
//! les limites de parcelle, cour ou jardin derrière.
//!
//! # Quartiers
//! La ville se partage en quartiers d'environ 240 m aux contours irréguliers
//! (cellules de Voronoï). Chacun a un caractère, `District`, qui choisit les
//! matériaux, les toits et les détails ; la richesse choisit dans sa palette.
//!
//! # Déterminisme
//! Tout se tire de la tuile, de la rue, de la richesse et de la densité :
//! rien à sauvegarder, et un immeuble ne change pas quand la ville pousse.

use sim_core::{BuildingKind, ConstructionStage, World};

use crate::kit::{Kit, Spot, Swap, place};
use crate::nature::ground_altitude_m;
use crate::urban::{
    Archetype, Dice, FLOOR_M, Footprint, Layer, Lot, PLASTER_TINTS, SHOP_FLOOR_M, UrbanMesh, WHITE, archetype, cuboid, flat_roof, floor_level, front_door,
    hash, parcel_ground, plinth, scaffolding, tile_hash, walls,
};

/// Part des immeubles qui gardent un modèle du catalogue (sur 100).
const CATALOG_SHARE: u64 = 20;
/// Sommets au plus pour l'habillage d'une façade, et pour tout un immeuble.
const FACADE_BUDGET: usize = 2_600;
/// Au-delà (sommets depuis le début de l'immeuble), les murs hors rue restent plats.
const DEEP_UNTIL: usize = 2_600;
const BUILDING_BUDGET: usize = 5_000;
/// Les jardins s'arrêtent là (sommets depuis le début de l'immeuble).
const GARDEN_LIMIT: usize = 5_950;
/// Écart laissé par `lot_for` de chaque côté : un immeuble mitoyen le comble.
const PARTY_GAP_M: f32 = 0.14;

/// Disposition des volumes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    /// Un seul corps sur rue.
    Bar,
    /// Corps sur rue et une aile le long d'un mitoyen.
    L,
    /// Corps sur rue et une aile au milieu.
    T,
    /// Deux ailes autour d'une cour ouverte au fond.
    U,
    /// Cour fermée sur ses quatre côtés.
    Court,
    /// Tour en retrait sur un socle qui couvre la parcelle.
    Podium,
    /// Barre isolée dans son jardin, fenêtres sur quatre côtés.
    Slab,
}

/// Couverture d'un bloc.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Roof {
    Flat,
    /// Deux pans ; `true` : faîtage parallèle à la rue.
    Gable(Layer, bool),
    /// Brisis raide et terrasson, avec lucarnes.
    Mansard(Layer),
    /// Un pan, haut du côté `+1` (droite) ou `−1` (gauche).
    Lean(Layer, f32),
}

/// Bloc rectangulaire ; hauteurs au-dessus du plancher.
#[derive(Clone, Copy, Debug)]
struct Block {
    fp: Footprint,
    y0: f32,
    y1: f32,
    roof: Roof,
}

/// Habillage.
#[derive(Clone, Copy, Debug)]
struct Skin {
    /// Façade à fenêtres et mur aveugle assorti, avec leurs teintes.
    facade: Layer,
    tint: [f32; 3],
    blind: Layer,
    blind_tint: [f32; 3],
    /// Toits plats seulement (immeubles modernes).
    modern: bool,
}

/// Un immeuble entièrement décrit.
#[derive(Clone, Debug)]
pub struct Massing {
    pub shape: Shape,
    pub district: District,
    blocks: Vec<Block>,
    skin: Skin,
    /// Vitrine du rez-de-chaussée.
    shop: Option<Layer>,
    /// Sol de la cour.
    yard: (Layer, [f32; 3]),
    /// Murets autour du fond de parcelle.
    walled: bool,
    roof_tint: [f32; 3],
    /// Habillage de près (B2).
    dress: Dress,
}

/// Ce que le kit ajoute de près.
#[derive(Clone, Copy, Debug, Default)]
struct Dress {
    /// Marquise des vitrines, par couleur.
    marquee: Option<&'static str>,
    /// Bande devant la façade reculée : parvis, pelouse ou jardinet.
    forecourt: Option<(Layer, [f32; 3])>,
    /// Jardinet de maison de ville : porche, buis, fleurs.
    front_garden: bool,
    /// Porte de garage au rez-de-chaussée.
    garage: bool,
    /// Bow-windows sur deux travées.
    bow: bool,
    /// Escalier de secours sur la façade arrière.
    escape: bool,
    /// Balconnets aux étages (pierre de taille, villa).
    balconies: bool,
    wealth: u8,
}

pub(crate) const STONE_TINT: [f32; 3] = [1.0, 0.95, 0.86];
const TRIM_TINT: [f32; 3] = [0.98, 0.96, 0.9];
const GARDEN: (Layer, [f32; 3]) = (Layer::Lawn, [0.6, 0.76, 0.56]);

const fn skin(facade: Layer, blind: Layer, blind_tint: [f32; 3]) -> Skin {
    Skin { facade, tint: WHITE, blind, blind_tint, modern: false }
}

const fn modern(facade: Layer, blind: Layer, blind_tint: [f32; 3]) -> Skin {
    Skin { facade, tint: WHITE, blind, blind_tint, modern: true }
}

/// Caractère d'un quartier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum District {
    /// Faubourg de brique : tuiles, escaliers de secours, lofts.
    Brick,
    /// Pierre de taille : mansardes, balcons de fer, corniches alignées.
    Stone,
    /// Enduits clairs et tuiles : maisons de ville, jardinets, bow-windows.
    Plaster,
    /// Quartier moderne : béton, toits plats, balcons, retraits.
    Modern,
}

/// Côté d'une cellule de quartier (m).
const DISTRICT_M: f32 = 240.0;

impl District {
    pub const ALL: [Self; 4] = [Self::Brick, Self::Stone, Self::Plaster, Self::Modern];

    /// Quartier du point `(x, z)` : graine de la cellule de Voronoï la plus
    /// proche (une graine par carré de `DISTRICT_M`, placée au hasard).
    #[must_use]
    pub fn at(p: [f32; 2]) -> (Self, u64) {
        let (cx, cz) = ((p[0] / DISTRICT_M).floor() as i64, (p[1] / DISTRICT_M).floor() as i64);
        let mut best = (f32::MAX, 0u64);
        for dx in -1..=1 {
            for dz in -1..=1 {
                let (x, z) = (cx + dx, cz + dz);
                let h = hash((x as u64).wrapping_mul(0x1F1F_1F1F) ^ (z as u64).wrapping_mul(0x9E37_79B9) ^ 0xD157_0000);
                let jitter = |k: u32| ((h >> k) & 0xFFFF) as f32 / 65_535.0 * 0.8 + 0.1;
                let seed = [(x as f32 + jitter(0)) * DISTRICT_M, (z as f32 + jitter(16)) * DISTRICT_M];
                let d = (seed[0] - p[0]).powi(2) + (seed[1] - p[1]).powi(2);
                if d < best.0 {
                    best = (d, h);
                }
            }
        }
        let h = best.1;
        // Brique et enduits sont les plus courants ; le moderne, le plus rare.
        let district = match (h >> 40) % 20 {
            0..=5 => Self::Brick,
            6..=9 => Self::Stone,
            10..=15 => Self::Plaster,
            _ => Self::Modern,
        };
        (district, h)
    }

    /// Logements et commerces à étages : habillages par richesse.
    fn homes(self, wealth: u8) -> &'static [Skin] {
        const BRICK: [&[Skin]; 3] = [
            &[
                skin(Layer::BrickWindows, Layer::Brick, WHITE),
                skin(Layer::BrickWindows, Layer::Brick, WHITE),
                skin(Layer::LightBrick, Layer::Plaster, [1.0, 0.9, 0.78]),
            ],
            &[skin(Layer::LightBrick, Layer::Plaster, [1.0, 0.9, 0.78]), skin(Layer::BrickWindows, Layer::Brick, WHITE)],
            &[skin(Layer::LightBrick, Layer::Plaster, [1.0, 0.9, 0.78]), skin(Layer::Ashlar, Layer::Plaster, STONE_TINT)],
        ];
        const STONE: [&[Skin]; 3] = [
            &[skin(Layer::PlasterWindows, Layer::Plaster, WHITE), skin(Layer::Hotel, Layer::Plaster, WHITE)],
            &[skin(Layer::Ashlar, Layer::Plaster, STONE_TINT), skin(Layer::Hotel, Layer::Plaster, WHITE), skin(Layer::Ashlar, Layer::Plaster, STONE_TINT)],
            &[skin(Layer::Ashlar, Layer::Plaster, STONE_TINT), skin(Layer::Ashlar, Layer::Plaster, STONE_TINT), skin(Layer::Villa, Layer::Plaster, STONE_TINT)],
        ];
        const PLASTER: [&[Skin]; 3] = [
            &[
                skin(Layer::PlasterWindows, Layer::Plaster, WHITE),
                skin(Layer::PlasterWindows, Layer::Plaster, WHITE),
                skin(Layer::BrickWindows, Layer::Brick, WHITE),
            ],
            &[
                skin(Layer::PlasterWindows, Layer::Plaster, WHITE),
                skin(Layer::Hotel, Layer::Plaster, WHITE),
                skin(Layer::LightBrick, Layer::Plaster, [1.0, 0.9, 0.78]),
            ],
            &[skin(Layer::Villa, Layer::Plaster, STONE_TINT), skin(Layer::PlasterWindows, Layer::Plaster, WHITE)],
        ];
        const MODERN: [&[Skin]; 3] = [
            &[
                modern(Layer::Prefab, Layer::Concrete, [0.92, 0.92, 0.9]),
                modern(Layer::Prefab, Layer::Concrete, [0.92, 0.92, 0.9]),
                modern(Layer::Apartment, Layer::Concrete, [0.95, 0.94, 0.9]),
            ],
            &[modern(Layer::Apartment, Layer::Concrete, [0.95, 0.94, 0.9]), modern(Layer::Prefab, Layer::Concrete, [0.92, 0.92, 0.9])],
            &[modern(Layer::Modern, Layer::Cedar, [0.52, 0.5, 0.48]), modern(Layer::Apartment, Layer::Concrete, [0.95, 0.94, 0.9])],
        ];
        let table = match self {
            Self::Brick => BRICK,
            Self::Stone => STONE,
            Self::Plaster => PLASTER,
            Self::Modern => MODERN,
        };
        table[usize::from(wealth.min(2))]
    }

    fn offices(self) -> &'static [Skin] {
        const BRICK: &[Skin] =
            &[skin(Layer::Loft, Layer::Brick, WHITE), skin(Layer::Loft, Layer::Brick, WHITE), modern(Layer::ConcreteGrid, Layer::Concrete, [0.9, 0.88, 0.82])];
        const STONE: &[Skin] = &[
            skin(Layer::Ashlar, Layer::Plaster, STONE_TINT),
            modern(Layer::Office, Layer::Concrete, [0.75, 0.75, 0.75]),
            modern(Layer::CurtainWall, Layer::Concrete, [0.85, 0.87, 0.9]),
        ];
        const PLASTER: &[Skin] = &[
            modern(Layer::Office, Layer::Concrete, [0.75, 0.75, 0.75]),
            modern(Layer::ConcreteGrid, Layer::Concrete, [0.9, 0.88, 0.82]),
            skin(Layer::Loft, Layer::Brick, WHITE),
        ];
        const MODERN: &[Skin] = &[
            modern(Layer::CurtainWall, Layer::Concrete, [0.85, 0.87, 0.9]),
            modern(Layer::Fins, Layer::Concrete, WHITE),
            modern(Layer::Office, Layer::Concrete, [0.75, 0.75, 0.75]),
        ];
        match self {
            Self::Brick => BRICK,
            Self::Stone => STONE,
            Self::Plaster => PLASTER,
            Self::Modern => MODERN,
        }
    }

    /// Tuiles ou ardoise, et teinte des toits du quartier.
    pub(crate) fn roofing(self, h: u64) -> (Layer, [f32; 3]) {
        let tints = [WHITE, [0.88, 0.8, 0.78], [1.05, 0.95, 0.85], [0.92, 0.94, 0.98]];
        let tint = tints[(h >> 8) as usize % tints.len()];
        match self {
            Self::Stone => (Layer::Slate, tint),
            Self::Brick if (h >> 12) % 4 == 0 => (Layer::Slate, tint),
            _ => (Layer::ClayTiles, tint),
        }
    }

    /// Part des immeubles de quatre étages et plus coiffés d'une mansarde.
    fn mansards(self, wealth: u8) -> f32 {
        match self {
            Self::Stone => 0.9,
            Self::Brick => 0.15,
            Self::Plaster if wealth == 2 => 0.5,
            Self::Plaster => 0.25,
            Self::Modern => 0.0,
        }
    }
}

/// Couches dont la teinte varie d'un immeuble à l'autre.
fn tintable(layer: Layer) -> bool {
    matches!(layer, Layer::PlasterWindows | Layer::Apartment | Layer::Hotel)
}

impl Massing {
    /// Immeuble de cette parcelle ; `None` pour les pavillons, les petits
    /// commerces, les usines et les angles, qui restent au catalogue.
    #[must_use]
    pub fn of(lot: &Lot, kind: BuildingKind, capacity: u32) -> Option<Self> {
        let (arch, floors) = archetype(kind, capacity);
        let suited = match arch {
            Archetype::Townhouse | Archetype::Apartments | Archetype::Offices => true,
            Archetype::Shop => floors > 0,
            Archetype::House | Archetype::Factory => false,
        };
        if !suited || lot.rows > 0 || lot.depth() < 7.0 || lot.half_width < 2.6 {
            return None;
        }
        // Un modèle du catalogue sur cinq, s'il s'accorde au quartier (B4) :
        // sinon l'immeuble procédural prend le caractère du quartier.
        if tile_hash(lot.tile, 0xCA7A_10C5) % 100 < CATALOG_SHARE
            && crate::catalog::design_for(lot, kind, capacity).is_some_and(|d| d.style.is_none_or(|s| s == District::at(lot.center).0))
        {
            return None;
        }
        Some(Self::compose(lot, arch, floors))
    }

    fn compose(lot: &Lot, arch: Archetype, floors: u32) -> Self {
        let mut dice = Dice(tile_hash(lot.tile, 0xB10C_5EED));
        let offices = arch == Archetype::Offices;
        let shop = matches!(arch, Archetype::Shop | Archetype::Offices);
        // Le quartier donne le caractère, la rue le précise, avec des écarts.
        let (district, quarter) = District::at(lot.center);
        let odd = dice.next();
        let seed = if odd % 100 < 30 { odd / 100 } else { lot.street };
        let skins = if offices { district.offices() } else { district.homes(lot.wealth) };
        let mut skin = skins[(seed % skins.len() as u64) as usize];
        if tintable(skin.facade) {
            skin.tint = dice.pick(&PLASTER_TINTS);
            if skin.blind == Layer::Plaster {
                skin.blind_tint = skin.tint;
            }
        }
        let shop = shop.then(|| if skin.modern { Layer::ModernShopfront } else { dice.pick(&[Layer::Shopfront, Layer::WoodShopfront, Layer::WoodShopfront]) });

        // Habillage de près : il décide aussi du recul de la façade, car rien
        // ne doit avancer de plus d'un demi-mètre sur le trottoir.
        let mut dress = Dress { wealth: lot.wealth, ..Dress::default() };
        let marquees = ["facade.marquise_rouge", "facade.marquise_vert", "facade.marquise_bleu", "facade.marquise_ocre"];
        dress.marquee = (shop.is_some() && !offices && dice.chance(0.6)).then(|| dice.pick(&marquees));
        let garden_odds = match district {
            District::Plaster => 0.85,
            District::Stone => 0.4,
            _ => 0.65,
        };
        dress.front_garden = arch == Archetype::Townhouse && lot.depth() > 14.0 && dice.chance(garden_odds);
        let setback = match skin.facade {
            _ if dress.front_garden => dice.range(2.6, 3.4),
            Layer::Apartment => 1.35,
            Layer::Modern => 1.7,
            _ if dress.marquee.is_some() => 1.1,
            _ => 0.0,
        };
        if setback > 0.0 {
            dress.forecourt = Some(if shop.is_some() { (Layer::Sidewalk, [0.94, 0.92, 0.88]) } else { GARDEN });
        }
        let (w, depth) = (lot.half_width + PARTY_GAP_M, lot.depth() - setback);
        let width = w * 2.0;
        let front = lot.ahead - setback - dice.range(0.05, 0.2);
        // Rues d'Europe : les corniches ne s'alignent pas tout à fait.
        let floors = if floors >= 3 && dice.chance(0.35) { floors + 1 } else { floors };
        let ground = if shop.is_some() { SHOP_FLOOR_M } else { 0.0 };
        let at = |n: u32| ground + n as f32 * FLOOR_M;

        let (tile, district_tint) = district.roofing(quarter);
        let tile = if dice.chance(0.12) { dice.pick(&[Layer::ClayTiles, Layer::Slate]) } else { tile };
        let mansard = !skin.modern && floors >= 4 && dice.chance(district.mansards(lot.wealth));
        let mansard_layer = dice.pick(&[Layer::Zinc, Layer::Slate]);
        let deep = dice.range(10.0, 12.5);
        // Un fond trop court pour une cour : le corps prend toute la place.
        let bar = if depth - deep < 2.5 { (depth - 0.5).min(13.5) } else { deep };
        let rest = depth - bar;
        let (body_top, main_roof) = if skin.modern {
            (at(floors), Roof::Flat)
        } else if mansard {
            (at(floors - 1), Roof::Mansard(mansard_layer))
        } else if floors >= 5 && dice.chance(0.5) {
            (at(floors), Roof::Flat)
        } else {
            (at(floors), Roof::Gable(tile, true))
        };

        let wide = width >= 19.0;
        let shape = if offices && floors >= 5 && width >= 14.0 && depth >= 14.0 && skin.modern {
            Shape::Podium
        } else if !shop.is_some() && skin.modern && width >= 22.0 && dice.chance(0.6) {
            Shape::Slab
        } else if rest < 5.0 {
            Shape::Bar
        } else if wide && rest >= 14.0 {
            dice.pick(&[Shape::Court, Shape::Court, Shape::U, Shape::L])
        } else if wide {
            dice.pick(&[Shape::U, Shape::U, Shape::T, Shape::L, Shape::Bar])
        } else if width >= 11.0 {
            dice.pick(&[Shape::L, Shape::L, Shape::Bar])
        } else {
            dice.pick(&[Shape::L, Shape::Bar, Shape::Bar])
        };

        let mut blocks = Vec::new();
        let rear = -lot.back + 0.3;
        let body = Footprint { r0: -w, r1: w, f0: front - bar, f1: front };
        // Les ailes sont plus basses : la cour prend le jour.
        let wing_floors = if floors > 3 { floors - dice.pick(&[1, 2]) } else { floors.saturating_sub(1).max(1) };
        let wing_top = at(wing_floors).min(body_top - 0.5);
        let wing_w = dice.range(5.2, 6.6).min(width * 0.45);
        let lean = |side: f32| if skin.modern { Roof::Flat } else { Roof::Lean(if mansard { Layer::Zinc } else { tile }, side) };
        let wing = |side: f32, f0: f32| {
            let fp = if side > 0.0 { Footprint { r0: w - wing_w, r1: w, f0, f1: body.f0 } } else { Footprint { r0: -w, r1: wing_w - w, f0, f1: body.f0 } };
            Block { fp, y0: 0.0, y1: wing_top, roof: lean(side) }
        };
        match shape {
            Shape::Slab => {
                let side = dice.range(1.8, 3.2);
                let setback = (depth - bar - 1.0).clamp(0.0, 3.0);
                let fp = Footprint { r0: -w + side, r1: w - side, f0: front - setback - bar.min(11.5), f1: front - setback };
                blocks.push(Block { fp, y0: 0.0, y1: at(floors), roof: Roof::Flat });
            }
            Shape::Podium => {
                let podium = at(dice.pick(&[0, 1]));
                blocks.push(Block { fp: Footprint { f0: rear.max(front - 24.0), ..body }, y0: 0.0, y1: podium, roof: Roof::Flat });
                let side = if width > 20.0 { dice.range(2.5, 4.0) } else { 1.2 };
                let back = (front - 2.0 - dice.range(13.0, 16.0)).max(rear + 1.0);
                // Plus étroite que la parcelle : plus haute d'autant.
                blocks.push(Block {
                    fp: Footprint { r0: -w + side, r1: w - side, f0: back, f1: front - 2.0 },
                    y0: podium,
                    y1: at(floors + 2),
                    roof: Roof::Flat,
                });
            }
            _ => {
                // Attique : dernier étage en retrait des immeubles à toit plat.
                if main_roof == Roof::Flat && floors >= 4 && bar > 9.0 && dice.chance(0.55) {
                    blocks.push(Block { fp: body, y0: 0.0, y1: at(floors - 1), roof: Roof::Flat });
                    blocks.push(Block { fp: Footprint { f0: body.f0 + 1.5, f1: body.f1 - 2.2, ..body }, y0: at(floors - 1), y1: at(floors), roof: Roof::Flat });
                } else {
                    blocks.push(Block { fp: body, y0: 0.0, y1: body_top, roof: main_roof });
                }
                let end = (body.f0 - dice.range(6.0, 12.0)).max(rear);
                match shape {
                    Shape::L => blocks.push(wing(dice.pick(&[1.0, -1.0]), end)),
                    Shape::T => {
                        let half = wing_w * 0.6;
                        let roof = if skin.modern { Roof::Flat } else { Roof::Gable(tile, false) };
                        blocks.push(Block { fp: Footprint { r0: -half, r1: half, f0: end, f1: body.f0 }, y0: 0.0, y1: (wing_top - 1.5).max(FLOOR_M), roof });
                    }
                    Shape::U => blocks.extend([wing(-1.0, end), wing(1.0, end)]),
                    Shape::Court => {
                        let back = dice.range(7.0, 8.5);
                        let fp = Footprint { f0: rear, f1: rear + back, ..body };
                        let roof = if skin.modern { Roof::Flat } else { Roof::Gable(tile, true) };
                        blocks.extend([wing(-1.0, fp.f1), wing(1.0, fp.f1)]);
                        blocks.push(Block { fp, y0: 0.0, y1: wing_top, roof });
                    }
                    _ => {}
                }
            }
        }
        let yard = match shape {
            Shape::Court | Shape::Podium => (Layer::Sidewalk, [0.94, 0.92, 0.88]),
            Shape::Slab => GARDEN,
            _ if shop.is_some() => dice.pick(&[(Layer::Sidewalk, [0.94, 0.92, 0.88]), (Layer::Gravel, WHITE)]),
            _ => dice.pick(&[GARDEN, GARDEN, (Layer::Gravel, WHITE)]),
        };
        let roof_tint = if dice.chance(0.25) { dice.pick(&[WHITE, [0.88, 0.8, 0.78], [1.05, 0.95, 0.85], [0.92, 0.94, 0.98]]) } else { district_tint };
        let bays = bay_count(width, skin.facade);
        let storeys = ((blocks[0].y1 - ground) / FLOOR_M + 0.01) as u32;
        let bowed = matches!(skin.facade, Layer::BrickWindows | Layer::LightBrick | Layer::PlasterWindows | Layer::Hotel);
        let bow_odds = if district == District::Plaster { 0.6 } else { 0.3 };
        dress.bow = bowed && lot.wealth >= 1 && bays >= 4 && storeys >= 3 && shape != Shape::Slab && dice.chance(bow_odds);
        let escape_odds = if district == District::Brick { 0.65 } else { 0.3 };
        dress.escape = skin.facade == Layer::BrickWindows && lot.wealth == 0 && storeys >= 3 && dice.chance(escape_odds);
        dress.balconies = dice.chance(if district == District::Stone { 0.85 } else { 0.5 });
        dress.garage = arch == Archetype::Townhouse && bays >= 3 && dice.chance(0.4);
        Self { shape, district, blocks, skin, shop, yard, walled: shape != Shape::Slab && rest > 3.0, roof_tint, dress }
    }

    /// Particularité à photographier (`CITYMAYOR_SHAPES`).
    #[must_use]
    pub fn feature(&self) -> Option<&'static str> {
        if self.dress.bow {
            Some("bow")
        } else if self.dress.escape {
            Some("secours")
        } else if matches!(self.skin.facade, Layer::Ashlar | Layer::Villa) && self.shop.is_none() {
            Some("pierre")
        } else {
            None
        }
    }

    /// Emprise du volume principal et hauteur du gros œuvre (chantier).
    pub(crate) fn main_volume(&self) -> (Footprint, f32) {
        let top = self.blocks.iter().map(|b| b.y1).fold(0.0, f32::max);
        (self.blocks[0].fp, top)
    }

    /// Plancher : au-dessus du terrain sous tous les blocs posés au sol.
    pub(crate) fn floor(&self, world: &World, lot: &Lot) -> f32 {
        // Le terrain du fond ne doit pas percher la façade : au-delà de 1,2 m
        // au-dessus du corps sur rue, le fond s'encastre dans la pente.
        let front = floor_level(world, lot, &self.blocks[0].fp);
        self.blocks.iter().filter(|b| b.y0 <= 0.0).map(|b| floor_level(world, lot, &b.fp)).fold(front, f32::max).min(front + 1.2)
    }

    /// Dessine l'immeuble et sa parcelle.
    pub(crate) fn push(&self, world: &World, mesh: &mut UrbanMesh, lot: &Lot) {
        self.push_with(world, mesh, lot, None);
    }

    /// Chantier (B3b) : les vrais volumes montent. Fondations : dalle sous
    /// chaque bloc au sol, coulée depuis le fond. Gros œuvre : murs, dalles
    /// et poteaux de chaque bloc jusqu'à sa hauteur, échafaudages. Finitions :
    /// l'immeuble nu (sans balcons, marquises ni jardins), habillé à mi-
    /// parcours ; les échafaudages tombent à la fin. Le sol, la palissade, les
    /// engins et la grue restent à `urban::construction_site`.
    pub(crate) fn push_site(&self, world: &World, mesh: &mut UrbanMesh, lot: &Lot, stage: ConstructionStage, within: f32) {
        let floor = self.floor(world, lot);
        let concrete = [0.8, 0.79, 0.76];
        let ground_blocks = || self.blocks.iter().filter(|b| b.y0 <= 0.0);
        match stage {
            ConstructionStage::Foundations => {
                for b in ground_blocks() {
                    let fp = b.fp;
                    let poured = Footprint { f1: fp.f0 + (fp.f1 - fp.f0) * within.max(0.15), ..fp };
                    cuboid(mesh, lot, &poured, floor - 0.8, floor, Layer::Concrete, Layer::Concrete, [0.78, 0.77, 0.74]);
                    let form = Footprint { r0: fp.r0 - 0.1, r1: fp.r1 + 0.1, f0: fp.f0 - 0.1, f1: fp.f1 + 0.1 };
                    walls(mesh, lot, &form, floor - 0.8, floor + 0.25, floor, Layer::Siding, Layer::Siding, [0.85, 0.65, 0.4]);
                }
            }
            ConstructionStage::Structure => {
                let top = self.blocks.iter().map(|b| b.y1).fold(0.0, f32::max);
                let built = top * within.clamp(0.05, 1.0);
                // Brique sous l'enduit, béton ailleurs.
                let masonry = if self.skin.modern { (Layer::Concrete, [0.86, 0.85, 0.82]) } else { (Layer::Brick, [0.95, 0.9, 0.85]) };
                for b in ground_blocks() {
                    cuboid(mesh, lot, &b.fp, floor - 0.8, floor, Layer::Concrete, Layer::Concrete, [0.78, 0.77, 0.74]);
                }
                for b in self.blocks.iter().filter(|b| built > b.y0 + 0.3) {
                    let (fp, base) = (b.fp, floor + b.y0);
                    let reached = floor + b.y1.min(built);
                    let walls_to = reached - FLOOR_M;
                    if walls_to > base + 0.5 {
                        walls(mesh, lot, &fp, base, walls_to, base, masonry.0, masonry.0, masonry.1);
                    }
                    // Dalles des niveaux atteints ; au loin, la dernière seulement.
                    let first = if self.shop.is_some() && b.y0 <= 0.0 { SHOP_FLOOR_M } else { FLOOR_M };
                    let mut y = base + first;
                    while y <= reached + 0.01 {
                        if !lot.far || y + FLOOR_M > reached + 0.01 {
                            cuboid(mesh, lot, &fp, y - 0.25, y, Layer::Concrete, Layer::Concrete, concrete);
                        }
                        y += FLOOR_M;
                    }
                    if !lot.far {
                        let mid = (fp.r0 + fp.r1) * 0.5;
                        for (r, f) in [(fp.r0, fp.f0), (fp.r1, fp.f0), (fp.r1, fp.f1), (fp.r0, fp.f1), (mid, fp.f0), (mid, fp.f1)] {
                            let col = Footprint { r0: (r - 0.18).max(fp.r0), r1: (r + 0.18).min(fp.r1), f0: (f - 0.18).max(fp.f0), f1: (f + 0.18).min(fp.f1) };
                            cuboid(mesh, lot, &col, base, reached, Layer::Concrete, Layer::Concrete, concrete);
                        }
                    }
                    scaffolding(mesh, lot, &fp, base, reached - base);
                }
            }
            _ => {
                self.push_with(world, mesh, lot, Some(within >= 0.5));
                // Les échafaudages descendent à mesure que les façades sont finies.
                if within < 0.75 {
                    for b in &self.blocks {
                        scaffolding(mesh, lot, &b.fp, floor + b.y0, b.y1 - b.y0);
                    }
                }
            }
        }
    }

    /// Échafaudages autour de chaque bloc (surélévation, règles 27).
    pub(crate) fn scaffold(&self, world: &World, mesh: &mut UrbanMesh, lot: &Lot) {
        let floor = self.floor(world, lot);
        for b in &self.blocks {
            scaffolding(mesh, lot, &b.fp, floor + b.y0, b.y1 - b.y0);
        }
    }

    /// `site` : en chantier de finitions (le sol est à `urban`), habillé ou non.
    fn push_with(&self, world: &World, mesh: &mut UrbanMesh, lot: &Lot, site: Option<bool>) {
        let start = mesh.vertex_count();
        let floor = self.floor(world, lot);
        // Au loin, rien ne se voit sous un corps qui va d'un mitoyen à l'autre.
        let body = self.blocks[0].fp;
        let hidden = lot.far && body.width() >= lot.half_width * 2.0;
        let split = match self.dress.forecourt {
            Some((layer, tint)) if self.shape != Shape::Slab => {
                // Au loin, le terrain sous la bande suffit ; sur un chantier,
                // la terre retournée.
                if !lot.far && site.is_none() {
                    parcel_ground(world, mesh, lot, body.f1, lot.ahead, layer, tint);
                }
                body.f1
            }
            _ => lot.ahead,
        };
        let front = if hidden { body.f0 } else { split };
        if front + lot.back > 0.05 && site.is_none() {
            parcel_ground(world, mesh, lot, -lot.back, front, self.yard.0, self.yard.1);
        }
        for b in self.blocks.iter().filter(|b| b.y0 <= 0.0) {
            plinth(world, mesh, lot, &b.fp, floor);
        }
        if self.walled && !lot.far && site.is_none() {
            self.yard_walls(world, mesh, lot);
        }
        for i in 0..self.blocks.len() {
            self.block_walls(mesh, lot, i, floor, start + DEEP_UNTIL);
            self.block_roof(mesh, lot, i, floor);
        }
        if !lot.far && site != Some(false) {
            self.trims(mesh, lot, floor);
            self.entrance(mesh, lot, floor);
            // Le détail des façades s'adapte : un immeuble reste sous ~6 000 sommets.
            let budget = FACADE_BUDGET.min((BUILDING_BUDGET + start).saturating_sub(mesh.vertex_count()));
            self.dressed_facade(mesh, lot, floor, budget);
        }
        if !lot.far && site.is_none() {
            let limit = start + GARDEN_LIMIT;
            self.front_garden(world, mesh, lot, floor, limit);
            self.garden(world, mesh, lot, limit);
        }
    }

    /// Ardoise sombre et bleutée, zinc clair, tuiles à la teinte de l'immeuble.
    fn cover_tint(&self, layer: Layer) -> [f32; 3] {
        match layer {
            Layer::Slate => [0.5, 0.54, 0.62],
            Layer::Zinc => [0.86, 0.9, 0.96],
            _ => self.roof_tint,
        }
    }

    /// Le mur en `r` est-il sur la limite de parcelle (mitoyen, aveugle) ?
    fn party(lot: &Lot, r: f32) -> bool {
        r.abs() > lot.half_width - 0.3 && lot.party[usize::from(r > 0.0)]
    }

    /// Murs d'un bloc, sans ce que cachent les blocs voisins.
    fn block_walls(&self, mesh: &mut UrbanMesh, lot: &Lot, index: usize, floor: f32, deep_until: usize) {
        let b = self.blocks[index];
        let fp = b.fp;
        // (côté fixe, début, fin, façade avant ou arrière ?, sens sortant)
        let sides =
            [(fp.f1, fp.r0, fp.r1, true, 1.0f32), (fp.f0, fp.r0, fp.r1, true, -1.0), (fp.r1, fp.f0, fp.f1, false, 1.0), (fp.r0, fp.f0, fp.f1, false, -1.0)];
        for (fixed, a, z, across, sign) in sides {
            let probe = fixed + sign * 0.05;
            // Blocs collés à ce côté : (début, fin, sommet).
            let covers: Vec<(f32, f32, f32)> = self
                .blocks
                .iter()
                .enumerate()
                .filter(|(j, o)| *j != index && o.y0 <= b.y0 + 0.01)
                .filter_map(|(_, o)| {
                    let (lo, hi, from, to) = if across { (o.fp.f0, o.fp.f1, o.fp.r0, o.fp.r1) } else { (o.fp.r0, o.fp.r1, o.fp.f0, o.fp.f1) };
                    (lo < probe && probe < hi && from < z - 0.01 && to > a + 0.01).then_some((from.max(a), to.min(z), o.y1))
                })
                .collect();
            let mut cuts = vec![a, z];
            cuts.extend(covers.iter().flat_map(|c| [c.0, c.1]));
            cuts.sort_by(f32::total_cmp);
            cuts.dedup_by(|p, q| (*p - *q).abs() < 0.02);
            for w in cuts.windows(2) {
                let mid = (w[0] + w[1]) * 0.5;
                let y0 = covers.iter().filter(|c| c.0 < mid && mid < c.1).map(|c| c.2).fold(b.y0, f32::max);
                if y0 >= b.y1 - 0.05 {
                    continue;
                }
                let (p, q, out) = if across {
                    (lot.at(w[0], fixed), lot.at(w[1], fixed), [lot.front[0] * sign, lot.front[1] * sign])
                } else {
                    (lot.at(fixed, w[0]), lot.at(fixed, w[1]), [lot.right[0] * sign, lot.right[1] * sign])
                };
                let blind = !across && Self::party(lot, fixed);
                let street = across && sign > 0.0 && index == 0;
                // Fenêtres creusées de près : toujours sur rue, ailleurs (cours,
                // ailes, pignons percés) tant que l'immeuble reste léger.
                let cost = ((w[1] - w[0]) / 3.0 * (b.y1 - y0) / FLOOR_M * 28.0) as usize;
                let deep = !lot.far && (street || mesh.vertex_count() + cost < deep_until);
                self.wall(mesh, p, q, (y0, b.y1), floor, out, blind, street, deep);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn wall(&self, mesh: &mut UrbanMesh, p: [f32; 2], q: [f32; 2], (y0, y1): (f32, f32), floor: f32, out: [f32; 2], blind: bool, street: bool, deep: bool) {
        let length = (p[0] - q[0]).hypot(p[1] - q[1]);
        let mut from = y0;
        if self.shop.is_some() && y0 < SHOP_FLOOR_M {
            let top = y1.min(SHOP_FLOOR_M);
            match self.shop.filter(|_| street) {
                Some(layer) => fitted_wall(mesh, p, q, floor + y0, floor + top, floor, layer, WHITE, out),
                None => {
                    // Côté cour : un étage de fenêtres, puis un bandeau plein
                    // (le rez-de-chaussée commercial est plus haut).
                    let windows = if blind || y0 > 0.1 || length < bay_m(self.skin.facade) * 0.55 { y0 } else { FLOOR_M.min(top) };
                    if windows > y0 {
                        fitted_wall(mesh, p, q, floor + y0, floor + windows, floor, self.skin.facade, self.skin.tint, out);
                    }
                    mesh.wall(p, q, floor + windows, floor + top, floor, self.skin.blind, self.skin.blind_tint, out);
                }
            }
            from = top;
        }
        if y1 - from < 0.05 {
            return;
        }
        let base = if self.shop.is_some() { floor + SHOP_FLOOR_M } else { floor };
        if blind || length < bay_m(self.skin.facade) * 0.55 || y1 - from < 1.5 {
            mesh.wall(p, q, floor + from, floor + y1, base, self.skin.blind, self.skin.blind_tint, out);
        } else if deep {
            deep_wall(mesh, p, q, (floor + from, floor + y1), base, self.skin.facade, self.skin.tint, out, (self.skin.blind, self.skin.blind_tint));
        } else {
            fitted_wall(mesh, p, q, floor + from, floor + y1, base, self.skin.facade, self.skin.tint, out);
        }
    }

    fn block_roof(&self, mesh: &mut UrbanMesh, lot: &Lot, index: usize, floor: f32) {
        let b = self.blocks[index];
        let (fp, eave) = (b.fp, floor + b.y1);
        let ends = [Self::party(lot, fp.r0), Self::party(lot, fp.r1)];
        let caps = Caps { layer: self.skin.blind, tint: self.skin.blind_tint, base: floor };
        match b.roof {
            Roof::Flat => {
                let mut dice = Dice(tile_hash(lot.tile, 0x0F_1A_77 + index as u64));
                // Sous un autre bloc, seul le bord de la terrasse se voit.
                let covered = self.blocks.iter().any(|o| o.y0 > 0.0 && (o.y0 - b.y1).abs() < 0.01);
                flat_roof(mesh, lot, &fp, eave, None);
                if !lot.far && !covered {
                    rooftop(mesh, lot, &fp, eave, self.skin.modern, &mut dice);
                }
            }
            Roof::Gable(layer, along) => {
                let (t0, t1) = if along { (fp.f0, fp.f1) } else { (fp.r0, fp.r1) };
                let half = (t1 - t0) * 0.5;
                let slope = 0.78f32.min(4.6 / half);
                let (mid, ridge, over) = ((t0 + t1) * 0.5, eave + half * slope, 0.35);
                let profile = [(t0 - over, eave - over * slope), (mid, ridge), (t1 + over, eave - over * slope)];
                let range = if along { (fp.r0 - if ends[0] { 0.0 } else { 0.3 }, fp.r1 + if ends[1] { 0.0 } else { 0.3 }) } else { (fp.f0 - 0.3, fp.f1 + 1.0) };
                extrude(mesh, lot, along, range, &profile, &[layer; 2], self.cover_tint(layer));
                let walls = if along { (fp.r0, fp.r1) } else { (fp.f0, fp.f1) };
                cap(mesh, lot, along, walls, &[(t0, eave), (mid, ridge), (t1, eave)], &caps);
                if along && !lot.far {
                    self.chimneys(mesh, lot, &fp, ridge, ends);
                }
            }
            Roof::Mansard(layer) => {
                let (lower, top) = (2.5, 3.3);
                let inset = 0.85f32.min(fp.depth() * 0.2);
                let mid = (fp.f0 + fp.f1) * 0.5;
                let profile = [(fp.f0, eave), (fp.f0 + inset, eave + lower), (mid, eave + top), (fp.f1 - inset, eave + lower), (fp.f1, eave)];
                extrude(mesh, lot, true, (fp.r0, fp.r1), &profile, &[layer, Layer::Zinc, Layer::Zinc, layer], self.cover_tint(layer));
                cap(mesh, lot, true, (fp.r0, fp.r1), &profile, &caps);
                if !lot.far {
                    for (edge, sign) in [(fp.f1, 1.0), (fp.f0, -1.0)] {
                        dormers(mesh, lot, (fp.r0, fp.r1), edge, sign, eave);
                    }
                    self.chimneys(mesh, lot, &fp, eave + top, ends);
                }
            }
            Roof::Lean(layer, high) => {
                let rise = (fp.width() * 0.4).min(2.2);
                let over = 0.3;
                let slope = rise / fp.width();
                let (profile, wall) = if high > 0.0 {
                    ([(fp.r0 - over, eave - over * slope), (fp.r1, eave + rise)], [(fp.r0, eave), (fp.r1, eave + rise), (fp.r1, eave)])
                } else {
                    ([(fp.r0, eave + rise), (fp.r1 + over, eave - over * slope)], [(fp.r0, eave), (fp.r0, eave + rise), (fp.r1, eave)])
                };
                extrude(mesh, lot, false, (fp.f0, fp.f1), &profile, &[layer], self.cover_tint(layer));
                cap(mesh, lot, false, (fp.f0, fp.f1), &wall, &caps);
                // Le mitoyen monte jusqu'au haut du pan.
                let r = if high > 0.0 { fp.r1 } else { fp.r0 };
                let out = [lot.right[0] * high, lot.right[1] * high];
                mesh.wall(lot.at(r, fp.f0), lot.at(r, fp.f1), eave, eave + rise, floor, caps.layer, caps.tint, out);
            }
        }
    }

    /// Souches de cheminée sur les murs mitoyens, avec leurs mitrons.
    fn chimneys(&self, mesh: &mut UrbanMesh, lot: &Lot, fp: &Footprint, ridge: f32, ends: [bool; 2]) {
        let mut dice = Dice(tile_hash(lot.tile, 0xC411));
        for (r, inward) in [(fp.r0, 1.0f32), (fp.r1, -1.0)].into_iter().zip(ends).filter(|(_, party)| *party).map(|(e, _)| e) {
            if !dice.chance(0.65) {
                continue;
            }
            let long = dice.range(1.2, 2.6);
            let f = dice.range(fp.f0 + 1.5, (fp.f1 - 1.5 - long).max(fp.f0 + 1.6));
            let (a, b) = (r, r + inward * 0.55);
            let stack = Footprint { r0: a.min(b), r1: a.max(b), f0: f, f1: f + long };
            solid(mesh, lot, &stack, ridge - 4.0, ridge + 0.9, Layer::Brick, [1.0, 0.9, 0.82], false);
            let pots = (long / 0.5) as u32;
            for k in 0..pots {
                let c = f + long * (k as f32 + 0.5) / pots as f32;
                let m = (a + b) * 0.5;
                let pot = Footprint { r0: m - 0.11, r1: m + 0.11, f0: c - 0.11, f1: c + 0.11 };
                solid(mesh, lot, &pot, ridge + 0.9, ridge + 1.35, Layer::Plaster, [0.95, 0.55, 0.4], false);
            }
        }
    }

    /// Corniche et bandeaux de la façade sur rue.
    fn trims(&self, mesh: &mut UrbanMesh, lot: &Lot, floor: f32) {
        let b = self.blocks[0];
        if self.skin.modern {
            return;
        }
        let mut band = |y: f32, height: f32, out: f32| {
            let fp = Footprint { f0: b.fp.f1 - 0.02, f1: b.fp.f1 + out, ..b.fp };
            solid(mesh, lot, &fp, floor + y - height, floor + y, Layer::Plaster, TRIM_TINT, true);
        };
        // Sous une pente de tuiles, l'avant-toit suffit.
        if matches!(b.roof, Roof::Mansard(_) | Roof::Flat) {
            band(b.y1 + 0.05, 0.4, 0.35);
        }
        if self.shop.is_some() {
            band(SHOP_FLOOR_M + 0.1, 0.25, 0.2);
        } else if b.y1 > 8.0 {
            band(FLOOR_M + 0.08, 0.2, 0.14);
        }
    }

    /// Porte sur rue, dans un encadrement qui prend la place d'une travée.
    fn entrance(&self, mesh: &mut UrbanMesh, lot: &Lot, floor: f32) {
        if self.shop.is_some() {
            return;
        }
        let fp = self.blocks[0].fp;
        let bays = bay_count(fp.width(), self.skin.facade);
        let bay = fp.width() / bays as f32;
        let k = if bays < 3 { 0 } else { bays / 2 };
        // Textures à grande travée : deux ouvertures par motif.
        let step = if bay_m(self.skin.facade) > 4.0 { 0.75 } else { 0.5 };
        let r = fp.r0 + bay * (k as f32 + step);
        let half = (bay * 0.5).min(1.25);
        let frame = Footprint { r0: r - half, r1: r + half, f0: fp.f1 - 0.02, f1: fp.f1 + 0.06 };
        solid(mesh, lot, &frame, floor - 0.2, floor + FLOOR_M, self.skin.blind, self.skin.blind_tint, false);
        front_door(mesh, lot, r, fp.f1 + 0.06, floor);
    }

    /// Murets du fond de parcelle, en pas d'escalier sur le terrain.
    fn yard_walls(&self, world: &World, mesh: &mut UrbanMesh, lot: &Lot) {
        let w = lot.half_width;
        let back = -lot.back + 0.1;
        let free = |r: f32, f: f32| !self.blocks.iter().any(|b| r > b.fp.r0 - 0.3 && r < b.fp.r1 + 0.3 && f > b.fp.f0 - 0.5 && f < b.fp.f1 + 0.1);
        let start = self.blocks[0].fp.f0;
        let mut piece = |fp: Footprint| {
            let mid = [(fp.r0 + fp.r1) * 0.5, (fp.f0 + fp.f1) * 0.5];
            if !free(mid[0], mid[1]) {
                return;
            }
            let ground = fp.corners(lot).map(|c| ground_altitude_m(world, c[0], c[1]));
            let (low, high) = ground.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(l, h), g| (l.min(*g), h.max(*g)));
            solid(mesh, lot, &fp, low - 0.3, high + 1.7, self.skin.blind, self.skin.blind_tint, false);
        };
        let steps = ((start - back) / 4.0).ceil().max(1.0) as u32;
        for k in 0..steps {
            let (f0, f1) = (back + (start - back) * k as f32 / steps as f32, back + (start - back) * (k + 1) as f32 / steps as f32);
            piece(Footprint { r0: -w, r1: -w + 0.18, f0, f1 });
            piece(Footprint { r0: w - 0.18, r1: w, f0, f1 });
        }
        let steps = (w * 2.0 / 4.0).ceil() as u32;
        for k in 0..steps {
            let at = |k: u32| -w + w * 2.0 * k as f32 / steps as f32;
            piece(Footprint { r0: at(k), r1: at(k + 1), f0: back, f1: back + 0.18 });
        }
    }
}

// ------------------------------------------------------------ habillage (B2)

impl Massing {
    fn swap(&self) -> Swap {
        Swap { facade: (self.skin.facade, self.skin.tint), blind: (self.skin.blind, self.skin.blind_tint) }
    }

    /// Travées de la façade sur rue : (nombre, largeur, abscisse du centre
    /// de la travée `k` comptée depuis le début du motif).
    fn street_bays(&self, lot: &Lot) -> (u32, f32, impl Fn(f32) -> f32) {
        let fp = self.blocks[0].fp;
        let bays = bay_count(fp.width(), self.skin.facade);
        let bw = fp.width() / bays as f32;
        // Même sens que `fitted_wall` : le motif part de la gauche de qui regarde.
        let (p, q, out) = (lot.at(fp.r0, fp.f1), lot.at(fp.r1, fp.f1), lot.front);
        let left_first = (q[0] - p[0]) * -out[1] + (q[1] - p[1]) * out[0] < 0.0;
        (bays, bw, move |u: f32| if left_first { fp.r0 + u } else { fp.r1 - u })
    }

    /// Travée de la porte d'entrée, comptée comme `street_bays`.
    fn door_bay(&self, lot: &Lot) -> Option<u32> {
        if self.shop.is_some() {
            return None;
        }
        let (bays, bw, at) = self.street_bays(lot);
        let k = if bays < 3 { 0 } else { bays / 2 };
        let step = if bay_m(self.skin.facade) > 4.0 { 0.75 } else { 0.5 };
        let r = self.blocks[0].fp.r0 + bw * (k as f32 + step);
        (0..bays).find(|j| (at(bw * (*j as f32 + 0.5)) - r).abs() < bw * 0.5 + 0.01)
    }

    /// La façade la plus riche qui tient dans `budget` sommets.
    fn dressed_facade(&self, mesh: &mut UrbanMesh, lot: &Lot, floor: f32, budget: usize) {
        for detail in (0..=3).rev() {
            let mut scratch = UrbanMesh::default();
            self.facade(&mut scratch, lot, floor, detail);
            if scratch.vertex_count() <= budget || detail == 0 {
                mesh.append(&scratch);
                return;
            }
        }
    }

    /// Appuis, linteaux, encadrements, balcons, bow-windows, marquises,
    /// porte de garage et escalier de secours. `detail` : 3 tout ; 2 sans
    /// balconnets ni escalier ; 1 de simples appuis ; 0 seulement les
    /// marquises, le garage, les bow-windows et le balcon de l'étage noble.
    fn facade(&self, mesh: &mut UrbanMesh, lot: &Lot, floor: f32, detail: u8) {
        let kit = Kit::get();
        let swap = self.swap();
        let b = self.blocks[0];
        let fp = b.fp;
        let ground = if self.shop.is_some() { SHOP_FLOOR_M } else { 0.0 };
        let storeys = ((b.y1 - ground) / FLOOR_M + 0.01) as u32;
        let (bays, bw, at) = self.street_bays(lot);
        let door = self.door_bay(lot);
        let upper = u32::from(self.shop.is_none());
        let layer = self.skin.facade;
        let mut put = |name: &str, r: f32, storey_y: f32, stretch: f32| {
            let spot = Spot { at: [r, fp.f1], out: [0.0, 1.0], y: floor + storey_y, stretch };
            place(mesh, lot, kit.part(name), &spot, Some(&swap));
        };
        if let Some(marquee) = self.dress.marquee {
            let shop = self.shop.unwrap_or(Layer::Shopfront);
            let n = bay_count(fp.width(), shop);
            let w6 = fp.width() / n as f32;
            for k in 0..n {
                put(marquee, at(w6 * (k as f32 + 0.5)), 0.0, w6 / 6.0);
            }
        }
        let garage = self.dress.garage.then(|| if door == Some(0) { bays - 1 } else { 0 });
        let bows: Vec<u32> = if self.dress.bow { vec![1, bays - 2] } else { Vec::new() };
        let stretch = bw / bay_m(layer).max(1.0);
        for s in 0..storeys {
            let y = ground + s as f32 * FLOOR_M;
            let top = s + 1 == storeys;
            let noble = s == upper && storeys >= 3;
            for k in 0..bays {
                let r = at(bw * (k as f32 + 0.5));
                if s == 0 && upper == 1 {
                    if Some(k) == door {
                        continue;
                    }
                    if Some(k) == garage {
                        put("facade.garage", r, y, 1.0);
                        continue;
                    }
                }
                if bows.contains(&k) && s >= upper.max(1) && !top {
                    if s == upper.max(1) {
                        put("facade.bow_socle", r, y - FLOOR_M, 1.0);
                    }
                    put("facade.bow", r, y, 1.0);
                    continue;
                }
                let piece = match layer {
                    _ if detail == 0 => (noble && matches!(layer, Layer::Ashlar | Layer::Villa)).then_some("facade.filant"),
                    Layer::Ashlar | Layer::Villa if detail == 1 => {
                        if noble {
                            Some("facade.filant")
                        } else {
                            Some("facade.appui")
                        }
                    }
                    _ if detail == 1 => (!matches!(layer, Layer::Apartment | Layer::Modern) && bay_m(layer) >= 3.0).then_some("facade.appui"),
                    Layer::BrickWindows | Layer::LightBrick => Some("facade.linteau"),
                    Layer::PlasterWindows | Layer::Prefab | Layer::Hotel | Layer::SidingWindows | Layer::HalfTimber | Layer::Loft => Some("facade.appui"),
                    Layer::Ashlar | Layer::Villa => {
                        put("facade.encadrement", r, y, stretch.min(1.15));
                        if s >= upper && (noble || (top && storeys >= 5)) {
                            Some("facade.filant")
                        } else if s >= upper && self.dress.balconies && detail == 3 {
                            Some("facade.balconnet")
                        } else {
                            None
                        }
                    }
                    // Le balcon peint est dans la première moitié du motif de 6 m.
                    Layer::Apartment if s >= upper && k % 2 == 0 => Some("facade.balcon_beton"),
                    _ => None,
                };
                match piece {
                    Some("facade.filant") => put("facade.filant", r, y, stretch),
                    Some(name) => put(name, r, y, stretch.min(1.15)),
                    None => {}
                }
            }
            if layer == Layer::Modern && s >= upper && detail >= 1 {
                for k in 0..bays {
                    put("facade.balcon_verre", at(bw * k as f32 + 1.8 * bw / 6.0), y, 1.0);
                }
            }
        }
        if self.dress.escape && detail == 3 {
            self.escape(mesh, lot, floor, storeys, ground);
        }
    }

    /// Escalier de secours sur la façade arrière du corps sur rue, là où
    /// aucune aile ne la cache.
    fn escape(&self, mesh: &mut UrbanMesh, lot: &Lot, floor: f32, storeys: u32, ground: f32) {
        let fp = self.blocks[0].fp;
        let bays = bay_count(fp.width(), self.skin.facade);
        let bw = fp.width() / bays as f32;
        let free = |r: f32| !self.blocks[1..].iter().any(|o| (o.fp.f1 - fp.f0).abs() < 0.05 && o.fp.r0 - 1.6 < r && r < o.fp.r1 + 1.6);
        let Some(k) = (0..bays).map(|k| (k + bays / 2) % bays).find(|k| free(fp.r0 + bw * (*k as f32 + 0.5))) else { return };
        let r = fp.r0 + bw * (k as f32 + 0.5);
        let kit = Kit::get();
        for s in 1..storeys.saturating_sub(1) {
            let spot = Spot { at: [r, fp.f0], out: [0.0, -1.0], y: floor + ground + s as f32 * FLOOR_M, stretch: 1.0 };
            place(mesh, lot, kit.part("facade.secours"), &spot, None);
        }
    }

    /// Jardinet d'une maison de ville : porche, bordure de buis, fleurs,
    /// entrée de garage.
    fn front_garden(&self, world: &World, mesh: &mut UrbanMesh, lot: &Lot, floor: f32, limit: usize) {
        if !self.dress.front_garden {
            return;
        }
        let kit = Kit::get();
        let fp = self.blocks[0].fp;
        let mut dice = Dice(tile_hash(lot.tile, 0xF207));
        let (bays, bw, at) = self.street_bays(lot);
        let ground_at = |r: f32, f: f32| {
            let p = lot.at(r, f);
            ground_altitude_m(world, p[0], p[1])
        };
        let roof = if self.dress.wealth == 0 { "sol.porche_bardeaux" } else { "sol.porche_tuiles" };
        let door = self.door_bay(lot);
        let mut gaps = Vec::new();
        if let Some(k) = door.filter(|_| mesh.vertex_count() + kit.part(roof).positions.len() < limit) {
            let r = at(bw * (k as f32 + 0.5));
            place(mesh, lot, kit.part(roof), &Spot::ground([r, fp.f1], [0.0, 1.0], floor - 0.3), Some(&self.swap()));
            gaps.push((r - 1.0, r + 1.0));
            // Allée jusqu'au trottoir.
            let path = Footprint { r0: r - 0.7, r1: r + 0.7, f0: fp.f1 + 2.0, f1: lot.ahead };
            crate::urban::ground_patch(world, mesh, lot, &path, Layer::Sidewalk, [0.9, 0.88, 0.84], 0.12);
        }
        if self.dress.garage {
            let k = if door == Some(0) { bays - 1 } else { 0 };
            let r = at(bw * (k as f32 + 0.5));
            let drive = Footprint { r0: r - 1.4, r1: r + 1.4, f0: fp.f1, f1: lot.ahead };
            crate::urban::ground_patch(world, mesh, lot, &drive, Layer::Concrete, [0.85, 0.85, 0.83], 0.12);
            gaps.push((r - 1.5, r + 1.5));
        }
        // Buis le long du trottoir, interrompu devant l'allée et le garage.
        let edge = lot.ahead - 0.3;
        let mut r = -lot.half_width + 0.5;
        while r + 0.5 < lot.half_width {
            if !gaps.iter().any(|g| r + 0.5 > g.0 && r - 0.5 < g.1) && mesh.vertex_count() + 24 < limit {
                place(mesh, lot, kit.part("sol.buis"), &Spot::ground([r, edge], [0.0, 1.0], ground_at(r, edge)), None);
            }
            r += 1.0;
        }
        // Un massif contre la façade, de part et d'autre de la porte.
        let mid = (fp.f1 + edge) * 0.5;
        for side in [-1.0f32, 1.0] {
            let r = side * lot.half_width * 0.55;
            if gaps.iter().any(|g| r + 1.5 > g.0 && r - 1.5 < g.1) || !dice.chance(0.8) || mesh.vertex_count() + 150 > limit {
                continue;
            }
            let name = dice.pick(&["sol.massif_0", "sol.massif_1", "sol.massif_2", "sol.arbuste_00", "sol.arbuste_11"]);
            place(mesh, lot, kit.part(name), &Spot::ground([r, mid], [0.0, 1.0], ground_at(r, mid)), None);
        }
    }

    /// Cour ou jardin derrière : arbustes, massifs, bacs, abri, banc.
    fn garden(&self, world: &World, mesh: &mut UrbanMesh, lot: &Lot, limit: usize) {
        let kit = Kit::get();
        let mut dice = Dice(tile_hash(lot.tile, 0x6A2D));
        let lawn = self.yard.0 == Layer::Lawn;
        let w = lot.half_width - 0.4;
        let (f0, f1) = if self.shape == Shape::Slab { (-lot.back + 0.4, lot.ahead - 1.0) } else { (-lot.back + 0.4, self.blocks[0].fp.f0 - 0.2) };
        if f1 - f0 < 2.0 {
            return;
        }
        let mut taken: Vec<Footprint> = self
            .blocks
            .iter()
            .filter(|b| b.y0 <= 0.0)
            .map(|b| Footprint { r0: b.fp.r0 - 0.3, r1: b.fp.r1 + 0.3, f0: b.fp.f0 - 0.3, f1: b.fp.f1 + 0.3 })
            .collect();
        let items: &[(&str, f32, f32)] = if lawn {
            &[
                ("sol.arbuste_10", 0.8, 0.8),
                ("sol.arbuste_21", 1.1, 1.1),
                ("sol.massif_0", 1.4, 0.5),
                ("sol.arbuste_02", 0.55, 0.55),
                ("sol.abri", 1.2, 1.4),
                ("sol.massif_2", 1.4, 0.5),
                ("sol.banc", 0.9, 0.25),
                ("sol.arbuste_12", 0.8, 0.8),
                ("sol.arbuste_01", 0.55, 0.55),
            ]
        } else {
            &[("sol.bac", 0.6, 0.3), ("sol.banc", 0.9, 0.25), ("sol.bac", 0.6, 0.3), ("sol.arbuste_11", 0.8, 0.8), ("sol.bac", 0.6, 0.3)]
        };
        let area = (w * 2.0) * (f1 - f0);
        let count = ((area / 30.0) as usize).clamp(1, items.len());
        for &(name, hr, hf) in &items[..count] {
            if mesh.vertex_count() + kit.part(name).positions.len() > limit {
                continue;
            }
            for _ in 0..12 {
                // Contre un mur de clôture ou en pleine cour, tourné vers le milieu.
                let r = dice.range(-w + hr, w - hr);
                let f = dice.range(f0 + hf.max(hr), f1 - hf.max(hr));
                let out = if r.abs() > w * 0.5 && hf < hr { [-r.signum(), 0.0] } else { [0.0, if f > (f0 + f1) * 0.5 { -1.0 } else { 1.0 }] };
                let (er, ef) = if out[0] == 0.0 { (hr, hf) } else { (hf, hr) };
                let fp = Footprint { r0: r - er, r1: r + er, f0: f - ef, f1: f + ef };
                if taken.iter().any(|t| fp.r0 < t.r1 && t.r0 < fp.r1 && fp.f0 < t.f1 && t.f0 < fp.f1) {
                    continue;
                }
                taken.push(Footprint { r0: fp.r0 - 0.3, r1: fp.r1 + 0.3, f0: fp.f0 - 0.3, f1: fp.f1 + 0.3 });
                let p = lot.at(r, f);
                place(mesh, lot, kit.part(name), &Spot::ground([r, f], out, ground_altitude_m(world, p[0], p[1])), Some(&self.swap()));
                break;
            }
        }
    }
}

/// Ouvertures peintes dans un motif de 6 m de texture : (u0, u1, z0, z1),
/// en mètres depuis le début du motif et depuis le plancher de l'étage.
/// Mesurées sur les images de `assets/urban` ; `None` : façade sans
/// fenêtres à creuser (bureaux, vitrines, murs pleins).
fn openings(layer: Layer) -> Option<&'static [[f32; 4]]> {
    Some(match layer {
        Layer::BrickWindows => &[[0.89, 2.15, 0.9, 2.34], [3.89, 5.15, 0.9, 2.34]],
        Layer::PlasterWindows => &[[0.88, 2.1, 0.92, 2.34], [3.88, 5.1, 0.92, 2.34]],
        Layer::SidingWindows => &[[0.86, 2.09, 0.92, 2.34], [3.86, 5.09, 0.92, 2.34]],
        // Un balcon peint sous la première fenêtre du motif.
        Layer::Apartment => &[[0.62, 2.33, 1.19, 2.44], [3.75, 5.3, 0.9, 2.44]],
        Layer::Villa => &[[0.98, 2.1, 0.24, 2.47], [3.98, 5.1, 0.24, 2.47]],
        Layer::Prefab => &[[0.88, 2.1, 1.05, 2.21], [3.88, 5.1, 1.05, 2.21]],
        Layer::LightBrick => &[[0.9, 2.0, 0.79, 2.49], [3.9, 5.0, 0.79, 2.49]],
        Layer::Loft => &[[0.38, 2.55, 0.59, 2.62], [3.38, 5.55, 0.59, 2.62]],
        Layer::HalfTimber => &[[0.98, 1.99, 0.98, 2.36], [3.98, 4.99, 0.98, 2.36]],
        Layer::Ashlar => &[[0.88, 2.1, 0.26, 2.51], [3.88, 5.1, 0.26, 2.51]],
        Layer::Hotel => &[[0.62, 2.31, 0.56, 2.4], [3.62, 5.31, 0.56, 2.4]],
        // Grande baie au-dessus d'un balcon peint, puis une fente.
        Layer::Modern => &[[0.3, 3.25, 1.07, 2.67], [4.35, 4.95, 0.58, 2.67]],
        _ => return None,
    })
}

/// Profondeur des fenêtres creusées (m).
const REVEAL_M: f32 = 0.2;

/// Mur à fenêtres creusées : le même motif que `fitted_wall`, mais le mur
/// s'arrête au bord de chaque ouverture peinte, la vitre recule de
/// `REVEAL_M`, et les tableaux prennent la matière du mur plein (`reveal`).
/// Seules les ouvertures entières entre `y0` et `y1` sont creusées.
#[allow(clippy::too_many_arguments)]
pub(crate) fn deep_wall(
    mesh: &mut UrbanMesh,
    a: [f32; 2],
    b: [f32; 2],
    (y0, y1): (f32, f32),
    base: f32,
    layer: Layer,
    tint: [f32; 3],
    out: [f32; 2],
    reveal: (Layer, [f32; 3]),
) {
    let Some(holes) = openings(layer) else {
        fitted_wall(mesh, a, b, y0, y1, base, layer, tint, out);
        return;
    };
    let [um, vm] = layer.size_m();
    let length = (a[0] - b[0]).hypot(a[1] - b[1]);
    // Mètres de texture par mètre de mur (nombre entier de travées).
    let scale = bay_count(length, layer) as f32 * bay_m(layer) / length;
    let left_first = (b[0] - a[0]) * -out[1] + (b[1] - a[1]) * out[0] < 0.0;
    // Abscisse de texture (m) → point du mur.
    let point = |w: f32| {
        let t = if left_first { w / scale } else { length - w / scale };
        let k = t / length;
        [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k]
    };
    let total = length * scale;
    // Ouvertures entières du mur : (w0, w1, z0, z1), z absolu.
    let mut cut: Vec<[f32; 4]> = Vec::new();
    let first = ((y0 - base) / FLOOR_M).floor() as i32;
    let last = ((y1 - base) / FLOOR_M).ceil() as i32;
    for storey in first..last {
        let z = base + storey as f32 * FLOOR_M;
        let mut start = 0.0;
        while start < total - 0.01 {
            for h in holes {
                let (w0, w1, z0, z1) = (start + h[0], start + h[1], z + h[2], z + h[3]);
                if w1 <= total + 0.01 && z0 >= y0 - 0.01 && z1 <= y1 + 0.01 {
                    cut.push([w0, w1, z0, z1]);
                }
            }
            start += 6.0;
        }
    }
    if cut.is_empty() {
        fitted_wall(mesh, a, b, y0, y1, base, layer, tint, out);
        return;
    }
    let normal = [out[0], 0.0, out[1]];
    let uv = |w: f32, y: f32| [w / um, -(y - base) / vm];
    let quad = |mesh: &mut UrbanMesh, w0: f32, w1: f32, z0: f32, z1: f32, inset: f32| {
        let (p, q) = (point(w0), point(w1));
        let back = |v: [f32; 2]| [v[0] - out[0] * inset, v[1] - out[1] * inset];
        let (p, q) = (back(p), back(q));
        mesh.polygon(
            &[[p[0], z0, p[1]], [q[0], z0, q[1]], [q[0], z1, q[1]], [p[0], z1, p[1]]],
            &[uv(w0, z0), uv(w1, z0), uv(w1, z1), uv(w0, z1)],
            layer,
            tint,
            normal,
        );
    };
    // Bandes horizontales entre les bords d'ouvertures ; dans chacune, le
    // mur occupe ce qu'aucune ouverture ne couvre.
    let mut zs = vec![y0, y1];
    zs.extend(cut.iter().flat_map(|c| [c[2], c[3]]));
    zs.sort_by(f32::total_cmp);
    zs.dedup_by(|p, q| (*p - *q).abs() < 0.005);
    for band in zs.windows(2) {
        let (z0, z1) = (band[0], band[1]);
        if z1 - z0 < 0.005 {
            continue;
        }
        let mid = (z0 + z1) * 0.5;
        let mut spans: Vec<(f32, f32)> = cut.iter().filter(|c| c[2] < mid && mid < c[3]).map(|c| (c[0], c[1])).collect();
        spans.sort_by(|p, q| p.0.total_cmp(&q.0));
        let mut w = 0.0;
        for (s0, s1) in spans.iter().copied().chain([(total, total)]) {
            if s0 > w + 0.005 {
                quad(mesh, w, s0, z0, z1, 0.0);
            }
            w = w.max(s1);
        }
    }
    // Vitres au fond, et les quatre tableaux de chaque ouverture.
    let [rm, rv] = reveal.0.size_m();
    for c in &cut {
        let [w0, w1, z0, z1] = *c;
        quad(mesh, w0, w1, z0, z1, REVEAL_M);
        let (p, q) = (point(w0), point(w1));
        let inner = |v: [f32; 2]| [v[0] - out[0] * REVEAL_M, v[1] - out[1] * REVEAL_M];
        let (pi, qi) = (inner(p), inner(q));
        let len = (q[0] - p[0]).hypot(q[1] - p[1]).max(1e-6);
        let along = [(q[0] - p[0]) / len, (q[1] - p[1]) / len];
        let side_uv = |h: f32, y: f32| [h / rm, -y / rv];
        let (h0, h1) = (0.0, REVEAL_M);
        // Tableaux gauche et droit (vers le milieu de l'ouverture).
        mesh.polygon(
            &[[p[0], z0, p[1]], [pi[0], z0, pi[1]], [pi[0], z1, pi[1]], [p[0], z1, p[1]]],
            &[side_uv(h0, z0), side_uv(h1, z0), side_uv(h1, z1), side_uv(h0, z1)],
            reveal.0,
            reveal.1,
            [along[0], 0.0, along[1]],
        );
        mesh.polygon(
            &[[q[0], z0, q[1]], [qi[0], z0, qi[1]], [qi[0], z1, qi[1]], [q[0], z1, q[1]]],
            &[side_uv(h0, z0), side_uv(h1, z0), side_uv(h1, z1), side_uv(h0, z1)],
            reveal.0,
            reveal.1,
            [-along[0], 0.0, -along[1]],
        );
        // Appui (vers le haut) et linteau (vers le bas), un peu plus sombre.
        let shade = [reveal.1[0] * 0.8, reveal.1[1] * 0.8, reveal.1[2] * 0.8];
        mesh.polygon(
            &[[p[0], z0, p[1]], [q[0], z0, q[1]], [qi[0], z0, qi[1]], [pi[0], z0, pi[1]]],
            &[[0.0, 0.0], [len / rm, 0.0], [len / rm, REVEAL_M / rv], [0.0, REVEAL_M / rv]],
            reveal.0,
            reveal.1,
            [0.0, 1.0, 0.0],
        );
        mesh.polygon(
            &[[p[0], z1, p[1]], [q[0], z1, q[1]], [qi[0], z1, qi[1]], [pi[0], z1, pi[1]]],
            &[[0.0, 0.0], [len / rm, 0.0], [len / rm, REVEAL_M / rv], [0.0, REVEAL_M / rv]],
            reveal.0,
            shade,
            [0.0, -1.0, 0.0],
        );
    }
}

/// Largeur d'une travée de la texture (m).
pub(crate) fn bay_m(layer: Layer) -> f32 {
    match layer {
        Layer::Modern | Layer::Shopfront | Layer::ModernShopfront | Layer::WoodShopfront => 6.0,
        Layer::Office | Layer::CurtainWall | Layer::ConcreteGrid => 1.5,
        Layer::Fins => 0.75,
        _ => 3.0,
    }
}

fn bay_count(length: f32, layer: Layer) -> u32 {
    ((length / bay_m(layer)).round() as u32).max(1)
}

/// Mur dont la texture compte un nombre entier de travées.
#[allow(clippy::too_many_arguments)]
pub(crate) fn fitted_wall(mesh: &mut UrbanMesh, a: [f32; 2], b: [f32; 2], y0: f32, y1: f32, base: f32, layer: Layer, tint: [f32; 3], out: [f32; 2]) {
    let [um, vm] = layer.size_m();
    let length = (a[0] - b[0]).hypot(a[1] - b[1]);
    let u1 = bay_count(length, layer) as f32 * bay_m(layer) / um;
    let v = |y: f32| -(y - base) / vm;
    // De gauche à droite pour qui regarde la façade (enseignes lisibles).
    let left_first = (b[0] - a[0]) * -out[1] + (b[1] - a[1]) * out[0] < 0.0;
    let (ua, ub) = if left_first { (0.0, u1) } else { (u1, 0.0) };
    mesh.polygon(
        &[[a[0], y0, a[1]], [b[0], y0, b[1]], [b[0], y1, b[1]], [a[0], y1, a[1]]],
        &[[ua, v(y0)], [ub, v(y0)], [ub, v(y1)], [ua, v(y1)]],
        layer,
        tint,
        [out[0], 0.0, out[1]],
    );
}

/// Pavé ; `below` : avec son dessous (corniches vues de la rue).
#[allow(clippy::too_many_arguments)]
fn solid(mesh: &mut UrbanMesh, lot: &Lot, fp: &Footprint, y0: f32, y1: f32, layer: Layer, tint: [f32; 3], below: bool) {
    crate::urban::cuboid(mesh, lot, fp, y0, y1, layer, layer, tint);
    if below {
        let face: Vec<[f32; 3]> = fp.corners(lot).iter().map(|p| [p[0], y0, p[1]]).collect();
        mesh.surface(&face, [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], layer, tint, [0.0, -1.0, 0.0]);
    }
}

/// Mur des bouts de toit.
struct Caps {
    layer: Layer,
    tint: [f32; 3],
    base: f32,
}

/// Point du profil : `along` → le profil court d'avant en arrière.
fn profile_point(lot: &Lot, along: bool, s: f32, t: f32, y: f32) -> [f32; 3] {
    let q = if along { lot.at(s, t) } else { lot.at(t, s) };
    [q[0], y, q[1]]
}

/// Pans d'un toit : un profil (abscisse croissante, altitude) tiré en
/// longueur. Une couche par pan.
pub(crate) fn extrude(mesh: &mut UrbanMesh, lot: &Lot, along: bool, (s0, s1): (f32, f32), profile: &[(f32, f32)], layers: &[Layer], tint: [f32; 3]) {
    let axis = if along { lot.front } else { lot.right };
    for (w, layer) in profile.windows(2).zip(layers) {
        let ((t0, y0), (t1, y1)) = (w[0], w[1]);
        let slope = (t1 - t0).hypot(y1 - y0);
        let [um, vm] = layer.size_m();
        let points = [
            profile_point(lot, along, s0, t0, y0),
            profile_point(lot, along, s1, t0, y0),
            profile_point(lot, along, s1, t1, y1),
            profile_point(lot, along, s0, t1, y1),
        ];
        // Les rangs de tuiles descendent vers l'égout.
        let (v0, v1) = if y1 >= y0 { (slope / vm, 0.0) } else { (0.0, slope / vm) };
        let uvs = [[s0 / um, v0], [s1 / um, v0], [s1 / um, v1], [s0 / um, v1]];
        let (ny, nt) = (t1 - t0, y0 - y1);
        mesh.polygon(&points, &uvs, *layer, tint, [axis[0] * nt, ny, axis[1] * nt]);
    }
}

/// Bouts d'un toit (pignons) : le profil fermé par le bas, convexe.
fn cap(mesh: &mut UrbanMesh, lot: &Lot, along: bool, (s0, s1): (f32, f32), profile: &[(f32, f32)], caps: &Caps) {
    let [um, vm] = caps.layer.size_m();
    let axis = if along { lot.right } else { lot.front };
    for (s, sign) in [(s0, -1.0f32), (s1, 1.0)] {
        let points: Vec<[f32; 3]> = profile.iter().map(|(t, y)| profile_point(lot, along, s, *t, *y)).collect();
        let uvs: Vec<[f32; 2]> = profile.iter().map(|(t, y)| [t / um, -(y - caps.base) / vm]).collect();
        mesh.polygon(&points, &uvs, caps.layer, caps.tint, [axis[0] * sign, 0.0, axis[1] * sign]);
    }
}

/// Lucarnes d'un brisis, une travée sur deux ou toutes selon la largeur.
fn dormers(mesh: &mut UrbanMesh, lot: &Lot, (r0, r1): (f32, f32), edge: f32, sign: f32, eave: f32) {
    let bays = bay_count(r1 - r0, Layer::Ashlar);
    let bay = (r1 - r0) / bays as f32;
    let out = [lot.front[0] * sign, 0.0, lot.front[1] * sign];
    for k in 0..bays {
        let r = r0 + bay * (k as f32 + 0.5);
        let (w, y0, y1) = (0.65, eave + 0.25, eave + 2.15);
        let (face, back) = (edge - sign * 0.12, edge - sign * 1.1);
        let fp = Footprint { r0: r - w, r1: r + w, f0: face.min(back), f1: face.max(back) };
        // Joues et dessus en zinc, puis la fenêtre devant.
        solid(mesh, lot, &fp, y0, y1, Layer::Zinc, [0.9, 0.92, 0.95], false);
        let lid = Footprint { r0: fp.r0 - 0.12, r1: fp.r1 + 0.12, f0: fp.f0 - 0.1, f1: fp.f1 + 0.1 };
        solid(mesh, lot, &lid, y1, y1 + 0.12, Layer::Zinc, [0.8, 0.82, 0.86], true);
        let (a, b) = (lot.at(fp.r0, face + sign * 0.02), lot.at(fp.r1, face + sign * 0.02));
        // Une fenêtre de la texture de pierre de taille.
        mesh.polygon(
            &[[a[0], y0, a[1]], [b[0], y0, b[1]], [b[0], y1, b[1]], [a[0], y1, a[1]]],
            &[[0.135, 0.46], [0.375, 0.46], [0.375, 0.035], [0.135, 0.035]],
            Layer::Ashlar,
            WHITE,
            out,
        );
    }
}

/// Ce qui encombre un toit plat : édicule, climatiseurs, panneaux solaires.
fn rooftop(mesh: &mut UrbanMesh, lot: &Lot, fp: &Footprint, top: f32, modern: bool, dice: &mut Dice) {
    let (w, d) = (fp.width(), fp.depth());
    if w < 5.0 || d < 6.0 {
        return;
    }
    let spot = |dice: &mut Dice, w0: f32, d0: f32| {
        let r = dice.range(fp.r0 + 0.8, (fp.r1 - 0.8 - w0).max(fp.r0 + 0.81));
        let f = dice.range(fp.f0 + 0.8, (fp.f1 - 1.5 - d0).max(fp.f0 + 0.81));
        Footprint { r0: r, r1: (r + w0).min(fp.r1 - 0.4), f0: f, f1: (f + d0).min(fp.f1 - 0.4) }
    };
    // Cage d'escalier et machinerie, au milieu du toit.
    let (cw, cd) = (dice.range(2.2, 3.4).min(w * 0.4), dice.range(2.4, 4.0).min(d * 0.45));
    let (cr, cf) = ((fp.r0 + fp.r1) * 0.5 + dice.range(-0.2, 0.2) * (w - cw - 1.5).max(0.0), (fp.f0 + fp.f1) * 0.5);
    let core = Footprint { r0: cr - cw * 0.5, r1: cr + cw * 0.5, f0: cf - cd * 0.5, f1: cf + cd * 0.5 };
    crate::urban::cuboid(mesh, lot, &core, top, top + dice.range(2.2, 2.9), Layer::Concrete, Layer::FlatRoof, [0.94, 0.93, 0.9]);
    let hits = |a: &Footprint| a.r0 < core.r1 + 0.3 && a.r1 > core.r0 - 0.3 && a.f0 < core.f1 + 0.3 && a.f1 > core.f0 - 0.3;
    for _ in 0..(w * d / 45.0).min(6.0) as u32 {
        let unit = spot(dice, 1.1, 0.9);
        let height = dice.range(0.7, 1.2);
        if !hits(&unit) {
            solid(mesh, lot, &unit, top, top + height, Layer::Zinc, [0.95, 0.96, 0.98], false);
        }
    }
    if dice.chance(if modern { 0.4 } else { 0.15 }) {
        // Rangées de panneaux inclinés vers l'avant.
        for k in 0..((d - 3.0) / 2.2) as u32 {
            let f = fp.f0 + 1.2 + k as f32 * 2.2;
            let row = Footprint { r0: fp.r0 + 1.0, r1: core.r0 - 0.5, f0: f, f1: f + 1.4 };
            if row.width() > 2.0 {
                extrude(mesh, lot, true, (row.r0, row.r1), &[(row.f0, top + 0.9), (row.f1, top + 0.25)], &[Layer::Solar], WHITE);
                extrude(mesh, lot, true, (row.r0, row.r1), &[(row.f0 - 0.01, top), (row.f0, top + 0.9)], &[Layer::Concrete], [0.6, 0.6, 0.62]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::scene;
    use crate::urban::{RoadIndex, site_for};

    fn parcel(cells: u32, depth: f32, wealth: u8, tile: u32) -> Lot {
        Lot {
            tile: sim_core::TileId::new(tile),
            // Un quartier différent toutes les douze parcelles environ.
            center: [100.0 + (tile / 12 % 17) as f32 * 230.0, 100.0 + (tile / 12 / 17) as f32 * 230.0],
            front: [0.0, 1.0],
            right: [1.0, 0.0],
            back: depth - 4.0,
            ahead: 4.0,
            half_width: cells as f32 * 4.0 - 0.15,
            wealth,
            far: false,
            cells,
            rows: 0,
            corner: 0.0,
            street: u64::from(tile / 6),
            party: [tile % 3 != 0, tile % 5 != 0],
        }
    }

    #[test]
    fn every_shape_fits_its_parcel() {
        let world = scene::blank_map();
        let mut shapes: HashMap<Shape, u32> = HashMap::new();
        for tile in 0..600u32 {
            let lot = parcel(tile % 4 + 1, 8.0 + (tile / 4 % 13) as f32 * 2.0, (tile % 3) as u8, tile);
            for (kind, capacity) in [(BuildingKind::Household, 32), (BuildingKind::Household, 48), (BuildingKind::Shop, 16), (BuildingKind::Shop, 30)] {
                let Some(m) = Massing::of(&lot, kind, capacity) else { continue };
                *shapes.entry(m.shape).or_default() += 1;
                for (i, b) in m.blocks.iter().enumerate() {
                    assert!(b.fp.width() > 1.5 && b.fp.depth() > 1.5 && b.y1 > b.y0 + 2.0, "{:?} : {b:?}", m.shape);
                    let inside = b.fp.r0 >= -lot.half_width - 0.2 && b.fp.r1 <= lot.half_width + 0.2 && b.fp.f0 >= -lot.back && b.fp.f1 <= lot.ahead;
                    assert!(inside, "{:?} déborde : {b:?} sur {lot:?}", m.shape);
                    // Deux volumes au sol ne se traversent pas.
                    for o in m.blocks[..i].iter().filter(|o| o.y0 < b.y1 && b.y0 < o.y1) {
                        let apart = b.fp.r0 >= o.fp.r1 - 0.01 || o.fp.r0 >= b.fp.r1 - 0.01 || b.fp.f0 >= o.fp.f1 - 0.01 || o.fp.f0 >= b.fp.f1 - 0.01;
                        assert!(apart, "{:?} : {b:?} traverse {o:?}", m.shape);
                    }
                }
                let mut mesh = UrbanMesh::default();
                m.push(&world, &mut mesh, &lot);
                assert!(mesh.is_sane() && mesh.vertex_count() < 6_000, "{:?} : {} sommets", m.shape, mesh.vertex_count());
                let mut far = UrbanMesh::default();
                m.push(&world, &mut far, &Lot { far: true, ..lot });
                assert!(far.vertex_count() < 260 + 60 * lot.cells as usize, "{:?} au loin : {} sommets", m.shape, far.vertex_count());
            }
        }
        eprintln!("{shapes:?}");
        for shape in [Shape::Bar, Shape::L, Shape::T, Shape::U, Shape::Court, Shape::Podium, Shape::Slab] {
            assert!(shapes.get(&shape).is_some_and(|n| *n > 10), "{shape:?} trop rare : {shapes:?}");
        }
    }

    #[test]
    fn every_shape_rises_on_its_site() {
        let world = scene::blank_map();
        let mut seen = std::collections::HashSet::new();
        for tile in 0..600u32 {
            let lot = parcel(tile % 4 + 1, 8.0 + (tile / 4 % 13) as f32 * 2.0, (tile % 3) as u8, tile);
            let Some(m) = Massing::of(&lot, BuildingKind::Household, 48).or_else(|| Massing::of(&lot, BuildingKind::Shop, 30)) else { continue };
            if !seen.insert(m.shape) {
                continue;
            }
            let floor = m.floor(&world, &lot);
            let top = m.blocks.iter().map(|b| b.y1).fold(0.0, f32::max);
            let height = |mesh: &UrbanMesh| mesh.positions.iter().map(|p| p[1] - floor).fold(f32::MIN, f32::max);
            let mut done = UrbanMesh::default();
            m.push(&world, &mut done, &lot);
            let mut previous = -1.0;
            for (stage, within) in [
                (ConstructionStage::Foundations, 0.5),
                (ConstructionStage::Structure, 0.1),
                (ConstructionStage::Structure, 0.5),
                (ConstructionStage::Structure, 1.0),
                (ConstructionStage::Finishing, 0.2),
                (ConstructionStage::Finishing, 0.9),
            ] {
                for far in [false, true] {
                    let lot = Lot { far, ..lot };
                    let mut mesh = UrbanMesh::default();
                    m.push_site(&world, &mut mesh, &lot, stage, within);
                    assert!(mesh.is_sane() && !mesh.is_empty(), "{:?} {stage:?} {within}", m.shape);
                    assert!(mesh.vertex_count() < 40_000, "{:?} {stage:?} : {} sommets", m.shape, mesh.vertex_count());
                    if far {
                        continue;
                    }
                    let h = height(&mesh);
                    if stage == ConstructionStage::Structure {
                        // La structure monte jusqu'au plus haut bloc (échafaudage compris).
                        assert!(h >= previous - 0.01, "{:?} {within} : {h} < {previous}", m.shape);
                        previous = h;
                        if within >= 1.0 {
                            assert!(h > top - 0.5 && h < top + 2.5, "{:?} : structure à {h}, immeuble à {top}", m.shape);
                        }
                    }
                    if stage == ConstructionStage::Foundations {
                        // Une dalle sous chaque bloc au sol, ailes comprises.
                        for b in m.blocks.iter().filter(|b| b.y0 <= 0.0) {
                            let near = mesh.positions.iter().any(|p| {
                                let (x, z) = (p[0] - lot.center[0], p[2] - lot.center[1]);
                                let (r, f) = (x * lot.right[0] + z * lot.right[1], x * lot.front[0] + z * lot.front[1]);
                                (p[1] - floor).abs() < 0.9 && r > b.fp.r0 - 0.2 && r < b.fp.r1 + 0.2 && f > b.fp.f0 - 0.2 && f < b.fp.f0 + 1.0
                            });
                            assert!(near, "{:?} : pas de dalle sous {b:?}", m.shape);
                        }
                    }
                }
            }
            // Nu, l'immeuble est plus léger qu'habillé.
            let mut bare = UrbanMesh::default();
            m.push_site(&world, &mut bare, &Lot { far: false, ..lot }, ConstructionStage::Finishing, 0.9);
            let mut naked = UrbanMesh::default();
            m.push_with(&world, &mut naked, &lot, Some(false));
            assert!(naked.vertex_count() < done.vertex_count(), "{:?}", m.shape);
        }
        assert!(seen.len() >= 6, "{seen:?}");
    }

    #[test]
    fn the_demo_city_is_mostly_procedural() {
        let mut world = scene::demo_city();
        for _ in 0..3_000 {
            world.tick();
        }
        let roads = RoadIndex::new(&scene::roads(&world));
        let (mut built, mut catalog) = (0, 0);
        let mut shapes: HashMap<Shape, u32> = HashMap::new();
        let mut districts: HashMap<District, u32> = HashMap::new();
        for (_, b) in world.buildings().iter() {
            let Some(site) = site_for(&world, &roads, b.tile).filter(|s| s.lot.rows == 0 && b.kind != BuildingKind::Factory) else { continue };
            match Massing::of(&site.lot, site.kind, site.capacity) {
                Some(m) => {
                    built += 1;
                    *shapes.entry(m.shape).or_default() += 1;
                    *districts.entry(m.district).or_default() += 1;
                }
                None => catalog += 1,
            }
        }
        eprintln!("{built} procéduraux, {catalog} du catalogue, {shapes:?}, {districts:?}");
        assert!(built > catalog, "{built} contre {catalog}");
        assert!(shapes.len() >= 5, "{shapes:?}");
        assert!(districts.len() >= 3, "{districts:?}");
    }

    #[test]
    fn catalogue_buildings_follow_their_district() {
        let mut world = scene::demo_city();
        for _ in 0..3_000 {
            world.tick();
        }
        let roads = RoadIndex::new(&scene::roads(&world));
        let (mut alike, mut other, mut neutral) = (0, 0, 0);
        for (_, b) in world.buildings().iter() {
            let Some(site) = site_for(&world, &roads, b.tile) else { continue };
            if Massing::of(&site.lot, site.kind, site.capacity).is_some() {
                continue;
            }
            let Some(design) = crate::catalog::design_for(&site.lot, site.kind, site.capacity) else { continue };
            match design.style {
                Some(s) if s == District::at(site.lot.center).0 => alike += 1,
                Some(_) => other += 1,
                None => neutral += 1,
            }
        }
        eprintln!("catalogue : {alike} au caractère du quartier, {other} d'un autre, {neutral} sans");
        assert!(alike > other * 2, "{alike} contre {other}");
    }

    #[test]
    fn districts_are_large_and_varied() {
        // Sur 4 km de côté, échantillonné tous les 20 m.
        let mut count: HashMap<District, u32> = HashMap::new();
        let mut cells = std::collections::HashSet::new();
        let (mut same, mut pairs) = (0, 0);
        for i in 0..200 {
            for j in 0..200 {
                let p = [i as f32 * 20.0, j as f32 * 20.0];
                let (d, h) = District::at(p);
                assert_eq!((d, h), District::at(p), "stable");
                *count.entry(d).or_default() += 1;
                cells.insert(h);
                // Un voisin à 40 m est presque toujours du même quartier.
                pairs += 1;
                same += u32::from(District::at([p[0] + 40.0, p[1]]).1 == h);
            }
        }
        eprintln!("{count:?}, {} quartiers, {same}/{pairs}", cells.len());
        assert_eq!(count.len(), 4, "{count:?}");
        assert!(count.values().all(|&n| n > 200 * 200 / 12), "{count:?}");
        assert!((200..=380).contains(&cells.len()), "{} quartiers", cells.len());
        assert!(same * 100 > pairs * 75, "{same}/{pairs}");
    }
}

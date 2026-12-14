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
//! # Déterminisme
//! Tout se tire de la tuile, de la rue, de la richesse et de la densité :
//! rien à sauvegarder, et un immeuble ne change pas quand la ville pousse.

use sim_core::{BuildingKind, World};

use crate::nature::ground_altitude_m;
use crate::urban::{
    Archetype, Dice, FLOOR_M, Footprint, Layer, Lot, PLASTER_TINTS, SHOP_FLOOR_M, UrbanMesh, WHITE, archetype, flat_roof, floor_level, front_door,
    parcel_ground, plinth, tile_hash,
};

/// Part des immeubles qui gardent un modèle du catalogue (sur 100).
const CATALOG_SHARE: u64 = 20;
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
    blocks: Vec<Block>,
    skin: Skin,
    /// Vitrine du rez-de-chaussée.
    shop: Option<Layer>,
    /// Sol de la cour.
    yard: (Layer, [f32; 3]),
    /// Murets autour du fond de parcelle.
    walled: bool,
    roof_tint: [f32; 3],
}

const STONE_TINT: [f32; 3] = [1.0, 0.95, 0.86];
const TRIM_TINT: [f32; 3] = [0.98, 0.96, 0.9];
const GARDEN: (Layer, [f32; 3]) = (Layer::Lawn, [0.6, 0.76, 0.56]);

const fn skin(facade: Layer, blind: Layer, blind_tint: [f32; 3]) -> Skin {
    Skin { facade, tint: WHITE, blind, blind_tint, modern: false }
}

const fn modern(facade: Layer, blind: Layer, blind_tint: [f32; 3]) -> Skin {
    Skin { facade, tint: WHITE, blind, blind_tint, modern: true }
}

/// Habillages possibles : logements et commerces à étages, par richesse.
const HOMES: [&[Skin]; 3] = [
    &[
        skin(Layer::BrickWindows, Layer::Brick, WHITE),
        skin(Layer::PlasterWindows, Layer::Plaster, WHITE),
        modern(Layer::Prefab, Layer::Concrete, [0.92, 0.92, 0.9]),
    ],
    &[
        skin(Layer::LightBrick, Layer::Plaster, [1.0, 0.9, 0.78]),
        skin(Layer::PlasterWindows, Layer::Plaster, WHITE),
        skin(Layer::BrickWindows, Layer::Brick, WHITE),
        skin(Layer::Hotel, Layer::Plaster, WHITE),
        modern(Layer::Apartment, Layer::Concrete, [0.95, 0.94, 0.9]),
    ],
    &[
        skin(Layer::Ashlar, Layer::Plaster, STONE_TINT),
        skin(Layer::Villa, Layer::Plaster, STONE_TINT),
        skin(Layer::Ashlar, Layer::Plaster, STONE_TINT),
        modern(Layer::Modern, Layer::Cedar, [0.52, 0.5, 0.48]),
    ],
];

const OFFICES: &[Skin] = &[
    modern(Layer::Office, Layer::Concrete, [0.75, 0.75, 0.75]),
    modern(Layer::CurtainWall, Layer::Concrete, [0.85, 0.87, 0.9]),
    modern(Layer::Fins, Layer::Concrete, WHITE),
    modern(Layer::ConcreteGrid, Layer::Concrete, [0.9, 0.88, 0.82]),
    skin(Layer::Loft, Layer::Brick, WHITE),
    skin(Layer::Ashlar, Layer::Plaster, STONE_TINT),
];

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
        if tile_hash(lot.tile, 0xCA7A_10C5) % 100 < CATALOG_SHARE && crate::catalog::design_for(lot, kind, capacity).is_some() {
            return None;
        }
        Some(Self::compose(lot, arch, floors))
    }

    fn compose(lot: &Lot, arch: Archetype, floors: u32) -> Self {
        let mut dice = Dice(tile_hash(lot.tile, 0xB10C_5EED));
        let offices = arch == Archetype::Offices;
        let shop = matches!(arch, Archetype::Shop | Archetype::Offices);
        // La rue a son caractère, avec des écarts.
        let odd = dice.next();
        let seed = if odd % 100 < 45 { odd / 100 } else { lot.street };
        let skins = if offices { OFFICES } else { HOMES[lot.wealth.min(2) as usize] };
        let mut skin = skins[(seed % skins.len() as u64) as usize];
        if tintable(skin.facade) {
            skin.tint = dice.pick(&PLASTER_TINTS);
            if skin.blind == Layer::Plaster {
                skin.blind_tint = skin.tint;
            }
        }
        let shop = shop.then(|| if skin.modern { Layer::ModernShopfront } else { dice.pick(&[Layer::Shopfront, Layer::WoodShopfront, Layer::WoodShopfront]) });

        let (w, depth) = (lot.half_width + PARTY_GAP_M, lot.depth());
        let width = w * 2.0;
        let front = lot.ahead - dice.range(0.05, 0.2);
        // Rues d'Europe : les corniches ne s'alignent pas tout à fait.
        let floors = if floors >= 3 && dice.chance(0.35) { floors + 1 } else { floors };
        let ground = if shop.is_some() { SHOP_FLOOR_M } else { 0.0 };
        let at = |n: u32| ground + n as f32 * FLOOR_M;

        let tile = dice.pick(&[Layer::ClayTiles, Layer::ClayTiles, Layer::Slate]);
        let mansard = !skin.modern && floors >= 4 && dice.chance(if lot.wealth == 2 { 0.85 } else { 0.45 });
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
        let roof_tint = dice.pick(&[WHITE, [0.88, 0.8, 0.78], [1.05, 0.95, 0.85], [0.92, 0.94, 0.98]]);
        Self { shape, blocks, skin, shop, yard, walled: shape != Shape::Slab && rest > 3.0, roof_tint }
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
        let floor = self.floor(world, lot);
        // Au loin, rien ne se voit sous un corps qui va d'un mitoyen à l'autre.
        let body = self.blocks[0].fp;
        let hidden = lot.far && body.width() >= lot.half_width * 2.0;
        let front = if hidden { body.f0 } else { lot.ahead };
        if front + lot.back > 0.05 {
            parcel_ground(world, mesh, lot, -lot.back, front, self.yard.0, self.yard.1);
        }
        for b in self.blocks.iter().filter(|b| b.y0 <= 0.0) {
            plinth(world, mesh, lot, &b.fp, floor);
        }
        if self.walled && !lot.far {
            self.yard_walls(world, mesh, lot);
        }
        for i in 0..self.blocks.len() {
            self.block_walls(mesh, lot, i, floor);
            self.block_roof(mesh, lot, i, floor);
        }
        if !lot.far {
            self.trims(mesh, lot, floor);
            self.entrance(mesh, lot, floor);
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
    fn block_walls(&self, mesh: &mut UrbanMesh, lot: &Lot, index: usize, floor: f32) {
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
                self.wall(mesh, p, q, (y0, b.y1), floor, out, blind, street);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn wall(&self, mesh: &mut UrbanMesh, p: [f32; 2], q: [f32; 2], (y0, y1): (f32, f32), floor: f32, out: [f32; 2], blind: bool, street: bool) {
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

/// Largeur d'une travée de la texture (m).
fn bay_m(layer: Layer) -> f32 {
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
fn fitted_wall(mesh: &mut UrbanMesh, a: [f32; 2], b: [f32; 2], y0: f32, y1: f32, base: f32, layer: Layer, tint: [f32; 3], out: [f32; 2]) {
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
fn extrude(mesh: &mut UrbanMesh, lot: &Lot, along: bool, (s0, s1): (f32, f32), profile: &[(f32, f32)], layers: &[Layer], tint: [f32; 3]) {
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
            center: [100.0, 100.0],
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
    fn the_demo_city_is_mostly_procedural() {
        let mut world = scene::demo_city();
        for _ in 0..3_000 {
            world.tick();
        }
        let roads = RoadIndex::new(&scene::roads(&world));
        let (mut built, mut catalog) = (0, 0);
        let mut shapes: HashMap<Shape, u32> = HashMap::new();
        for (_, b) in world.buildings().iter() {
            let Some(site) = site_for(&world, &roads, b.tile).filter(|s| s.lot.rows == 0 && b.kind != BuildingKind::Factory) else { continue };
            match Massing::of(&site.lot, site.kind, site.capacity) {
                Some(m) => {
                    built += 1;
                    *shapes.entry(m.shape).or_default() += 1;
                }
                None => catalog += 1,
            }
        }
        eprintln!("{built} procéduraux, {catalog} du catalogue, {shapes:?}");
        assert!(built > catalog, "{built} contre {catalog}");
        assert!(shapes.len() >= 5, "{shapes:?}");
    }
}

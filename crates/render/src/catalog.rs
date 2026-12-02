//! Catalogue de bâtiments modelés dans Blender (`tools/blender/make_catalog.py`).
//!
//! Chaque bâtiment a deux maillages (de près, au loin) dont les sommets
//! portent déjà leur couche du tableau de textures urbaines : ils se fondent
//! dans le maillage de la ville, sans matériau ni appel de dessin de plus.
//!
//! Le choix est déterministe : la famille vient de la rue (une rue garde son
//! caractère), le bâtiment et sa teinte viennent de la tuile.

use std::sync::OnceLock;

use sim_core::BuildingKind;

use crate::urban::{Layer, Lot, UrbanMesh, LAYER_COUNT, LAYER_ENCODING};

/// Largeur d'une case de parcelle dans les modèles (m).
pub const CELL_M: f32 = 8.0;

/// Déformation en largeur admise pour remplir exactement la parcelle.
const STRETCH: std::ops::RangeInclusive<f32> = 0.82..=1.15;

/// Famille de bâtiments (premier champ du nom dans Blender).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    RowHouse,
    House,
    Apartments,
    Tower,
    Mixed,
    Shop,
    Store,
    Office,
    OfficeTower,
    Factory,
    Warehouse,
    Storage,
}

impl Family {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "rang" => Self::RowHouse,
            "maison" => Self::House,
            "immeuble" => Self::Apartments,
            "tour" => Self::Tower,
            "mixte" => Self::Mixed,
            "commerce" => Self::Shop,
            "magasin" => Self::Store,
            "bureau" => Self::Office,
            "tour_bureau" => Self::OfficeTower,
            "usine" => Self::Factory,
            "entrepot" => Self::Warehouse,
            "stockage" => Self::Storage,
            _ => return None,
        })
    }

    /// Jardin planté autour du bâtiment (arbres admis derrière).
    #[must_use]
    pub const fn has_garden(self) -> bool {
        matches!(self, Self::RowHouse | Self::House)
    }
}

/// Maillage en repère parcelle : droite (m, 0 = axe), hauteur au-dessus du
/// plancher, avant (m, 0 = bord du trottoir, négatif vers le fond).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub colors: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
}

/// Un bâtiment du catalogue.
#[derive(Clone, Debug, PartialEq)]
pub struct Design {
    pub name: String,
    pub family: Family,
    /// Largeur de parcelle, en cases.
    pub cells: u32,
    /// Richesses admises.
    pub levels: [bool; 3],
    /// Sol de la parcelle.
    pub ground: Layer,
    pub near: Part,
    pub far: Part,
    /// Emprise bâtie (au-dessus de 2 m) : droite et avant, min et max.
    pub body: [f32; 4],
    /// Profondeur de parcelle occupée (m).
    pub depth: f32,
    /// Hauteur (m).
    pub height: f32,
}

fn read_part(mesh: &gltf::Mesh<'_>, blob: Option<&[u8]>) -> Result<Part, String> {
    let primitive = mesh.primitives().next().ok_or("aucune primitive")?;
    let reader = primitive.reader(|buffer| match buffer.source() {
        gltf::buffer::Source::Bin => blob,
        gltf::buffer::Source::Uri(_) => None,
    });
    // glTF : X droite, Y haut, −Z avant.
    let flip = |p: [f32; 3]| [p[0], p[1], -p[2]];
    let part = Part {
        positions: reader.read_positions().ok_or("positions absentes")?.map(flip).collect(),
        normals: reader.read_normals().ok_or("normales absentes")?.map(flip).collect(),
        uvs: reader.read_tex_coords(0).ok_or("UV absentes")?.into_f32().collect(),
        colors: reader
            .read_colors(0)
            .ok_or("couleurs absentes")?
            .into_rgba_f32()
            // L'export arrondit sur 16 bits : on recale l'indice de couche.
            .map(|c| [c[0], c[1], c[2], (c[3] * LAYER_ENCODING).round() / LAYER_ENCODING])
            .collect(),
        indices: reader.read_indices().ok_or("indices absents")?.into_u32().collect(),
    };
    let n = part.positions.len();
    if [part.normals.len(), part.uvs.len(), part.colors.len()] != [n; 3] {
        return Err("attributs de longueurs différentes".into());
    }
    if part.colors.iter().any(|c| (c[3] * LAYER_ENCODING) as usize >= LAYER_COUNT) {
        return Err("couche inconnue".into());
    }
    Ok(part)
}

/// Tous les bâtiments, dans l'ordre alphabétique (ordre stable : il décide
/// des tirages).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Catalog {
    pub designs: Vec<Design>,
}

impl Catalog {
    /// Catalogue embarqué, chargé une fois.
    ///
    /// # Panics
    /// Si le `.glb` embarqué est illisible (erreur de build).
    #[must_use]
    pub fn get() -> &'static Self {
        static CATALOG: OnceLock<Catalog> = OnceLock::new();
        CATALOG.get_or_init(|| {
            Self::from_glb(include_bytes!("../assets/buildings/catalogue.glb")).unwrap_or_else(|e| panic!("catalogue : {e}"))
        })
    }

    /// Lit le catalogue exporté par Blender.
    ///
    /// # Errors
    /// Fichier invalide, nom mal formé ou niveau lointain absent.
    pub fn from_glb(bytes: &[u8]) -> Result<Self, String> {
        let gltf = gltf::Gltf::from_slice(bytes).map_err(|e| e.to_string())?;
        let blob = gltf.blob.as_deref();
        let mut parts = std::collections::BTreeMap::new();
        for mesh in gltf.meshes() {
            let name = mesh.name().ok_or("maillage sans nom")?.to_owned();
            let part = read_part(&mesh, blob).map_err(|e| format!("{name} : {e}"))?;
            parts.insert(name, part);
        }
        let mut designs = Vec::new();
        for (name, near) in &parts {
            if name.ends_with(".loin") {
                continue;
            }
            let bad = || format!("nom mal formé : {name}");
            let [family, _style, cells, levels, ground] = name.split('.').collect::<Vec<_>>().try_into().map_err(|_| bad())?;
            let far = parts.get(&format!("{name}.loin")).ok_or_else(|| format!("{name} : niveau lointain absent"))?;
            let (mut body, mut depth, mut height) = ([f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::NEG_INFINITY], 0.0f32, 0.0f32);
            for p in &far.positions {
                if p[1] > 2.0 {
                    body = [body[0].min(p[0]), body[1].max(p[0]), body[2].min(p[2]), body[3].max(p[2])];
                }
                height = height.max(p[1]);
            }
            for p in &near.positions {
                depth = depth.max(-p[2]);
            }
            designs.push(Design {
                name: name.clone(),
                family: Family::parse(family).ok_or_else(bad)?,
                cells: cells.parse().map_err(|_| bad())?,
                levels: ["0", "1", "2"].map(|l| levels.contains(l)),
                ground: match ground {
                    "l" => Layer::Lawn,
                    "p" => Layer::Sidewalk,
                    "b" => Layer::Concrete,
                    "a" => Layer::Asphalt,
                    "g" => Layer::Gravel,
                    _ => return Err(bad()),
                },
                near: near.clone(),
                far: far.clone(),
                body,
                depth,
                height,
            });
        }
        Ok(Self { designs })
    }
}

/// Familles possibles et leur poids, selon le type et la capacité moyenne
/// par case (densité).
fn families(kind: BuildingKind, capacity: u32) -> &'static [(Family, u32)] {
    use Family::{Apartments, Factory, House, Mixed, Office, OfficeTower, RowHouse, Shop, Storage, Store, Tower, Warehouse};
    match kind {
        BuildingKind::Household if capacity <= 26 => &[(House, 5), (RowHouse, 2)],
        BuildingKind::Household if capacity <= 36 => &[(House, 3), (RowHouse, 4), (Apartments, 3)],
        BuildingKind::Household => &[(Apartments, 5), (Tower, 3), (RowHouse, 1)],
        BuildingKind::Shop if capacity <= 9 => &[(Shop, 5), (Mixed, 2)],
        BuildingKind::Shop if capacity <= 23 => &[(Shop, 3), (Mixed, 5), (Store, 3), (Office, 3)],
        BuildingKind::Shop => &[(Mixed, 1), (Store, 3), (Office, 4), (OfficeTower, 4)],
        BuildingKind::Factory => &[(Factory, 4), (Warehouse, 2), (Storage, 2)],
    }
}

/// Découpages possibles d'une suite de six cases.
#[must_use]
pub fn partitions(kind: BuildingKind) -> &'static [&'static [u32]] {
    match kind {
        BuildingKind::Household => &[&[1, 1, 1, 1, 1, 1], &[2, 2, 2], &[1, 1, 2, 1, 1], &[3, 3], &[2, 1, 1, 2], &[4, 2], &[1, 2, 3]],
        BuildingKind::Shop => &[&[1, 2, 1, 2], &[2, 2, 2], &[1, 1, 1, 1, 2], &[3, 3], &[4, 2], &[1, 1, 1, 3], &[2, 1, 3]],
        BuildingKind::Factory => &[&[2, 2, 2], &[3, 3], &[4, 2], &[1, 2, 3], &[2, 4], &[3, 1, 2]],
    }
}

/// Bâtiment du catalogue pour cette parcelle ; `None` si rien ne convient
/// (parcelle trop étroite ou trop courte : bâtiment d'un assemblage simple).
#[must_use]
pub fn design_for(lot: &Lot, kind: BuildingKind, capacity: u32) -> Option<&'static Design> {
    let designs = &Catalog::get().designs;
    let stretch = lot.half_width * 2.0 / (CELL_M * lot.cells as f32);
    if !STRETCH.contains(&stretch) {
        return None;
    }
    let fits = |d: &Design, family: Family, strict: bool| {
        d.family == family && d.cells == lot.cells && d.depth <= lot.depth() - 0.2 && (!strict || d.levels[lot.wealth.min(2) as usize])
    };
    // À défaut du bon niveau de richesse, n'importe lequel.
    for strict in [true, false] {
        // Une famille pauvre en modèles à cette taille est plus rare.
        let available: Vec<(Family, u32)> = families(kind, capacity)
            .iter()
            .map(|(f, w)| (*f, w * designs.iter().filter(|d| fits(d, *f, strict)).count().min(4) as u32))
            .filter(|(_, w)| *w > 0)
            .collect();
        let total: u32 = available.iter().map(|(_, w)| w).sum();
        if total == 0 {
            continue;
        }
        // La rue a son caractère, avec des écarts.
        let odd = crate::urban::tile_hash(lot.tile, 0x0DD5);
        let seed = if odd % 100 < 40 { odd / 100 } else { lot.street };
        let mut roll = (seed % u64::from(total)) as u32;
        let family = available
            .iter()
            .find(|(_, w)| {
                let hit = roll < *w;
                roll = roll.saturating_sub(*w);
                hit
            })
            .map(|(f, _)| *f)?;
        let choices: Vec<&Design> = designs.iter().filter(|d| fits(d, family, strict)).collect();
        return Some(choices[(crate::urban::tile_hash(lot.tile, 0xCA7A) % choices.len() as u64) as usize]);
    }
    None
}

/// Teintes d'enduit et de bardage : chaque bâtiment a la sienne, comme un
/// masque de couleur.
const WALL_TINTS: [[f32; 3]; 9] = [
    [1.0, 1.0, 1.0],
    [1.0, 1.0, 1.0],
    [1.0, 0.93, 0.8],
    [0.98, 0.86, 0.74],
    [0.86, 0.92, 0.98],
    [0.88, 0.96, 0.86],
    [0.97, 0.85, 0.82],
    [0.84, 0.82, 0.8],
    [1.0, 0.96, 0.86],
];

fn tintable(layer: usize) -> bool {
    [Layer::Plaster, Layer::PlasterWindows, Layer::Siding, Layer::SidingWindows, Layer::Apartment, Layer::Hotel, Layer::Sandwich]
        .iter()
        .any(|l| l.index() == layer)
}

/// Pose un bâtiment sur sa parcelle, plancher à l'altitude `floor`.
pub fn push_design(mesh: &mut UrbanMesh, lot: &Lot, design: &Design, floor: f32) {
    let part = if lot.far { &design.far } else { &design.near };
    let stretch = lot.half_width * 2.0 / (CELL_M * design.cells as f32);
    let tint = WALL_TINTS[(crate::urban::tile_hash(lot.tile, 0x7147) % WALL_TINTS.len() as u64) as usize];
    let base = mesh.positions.len() as u32;
    for p in &part.positions {
        let q = lot.at(p[0] * stretch, lot.ahead + p[2]);
        mesh.positions.push([q[0], floor + p[1], q[1]]);
    }
    for n in &part.normals {
        // Normale d'un plan étiré en largeur.
        let (r, u, f) = (n[0] / stretch, n[1], n[2]);
        let l = (r * r + u * u + f * f).sqrt().max(1e-6);
        let (r, u, f) = (r / l, u / l, f / l);
        mesh.normals.push([lot.right[0] * r + lot.front[0] * f, u, lot.right[1] * r + lot.front[1] * f]);
    }
    mesh.uvs.extend_from_slice(&part.uvs);
    mesh.colors.extend(part.colors.iter().map(|c| {
        if tintable((c[3] * LAYER_ENCODING).round() as usize) {
            [c[0] * tint[0], c[1] * tint[1], c[2] * tint[2], c[3]]
        } else {
            *c
        }
    }));
    mesh.indices.extend(part.indices.iter().map(|i| i + base));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_loads_within_budget() {
        let designs = &Catalog::get().designs;
        assert!(designs.len() >= 150, "{} bâtiments", designs.len());
        let mut total = 0;
        for d in designs {
            let (near, far) = (d.near.positions.len(), d.far.positions.len());
            total += near;
            assert!(near <= 5_000, "{} : {near} sommets", d.name);
            assert!(far < near && far <= 400, "{} : {far} sommets au loin pour {near}", d.name);
            assert!((1..=4).contains(&d.cells), "{}", d.name);
            assert!(d.levels.contains(&true), "{}", d.name);
            assert!(d.height > 2.0 && d.height < 75.0, "{} : {} m", d.name, d.height);
            // Le bâtiment tient dans sa parcelle : largeur, et rien de bâti
            // au-dessus du trottoir (petits balcons et auvents exceptés).
            let half = CELL_M * d.cells as f32 * 0.5;
            assert!(d.body[0] >= -half - 0.6 && d.body[1] <= half + 0.6, "{} : {:?}", d.name, d.body);
            assert!(d.body[3] <= 0.3, "{} : {:?}", d.name, d.body);
            assert!(d.depth < 32.0, "{} : {} m", d.name, d.depth);
            for p in &d.near.positions {
                // Les arbres d'alignement sont à 0,75 m de la façade.
                let limit = if p[1] > 2.0 { 0.27 } else { 0.65 };
                assert!(p[2] < limit && p.iter().all(|v| v.is_finite()), "{} : {p:?}", d.name);
            }
        }
        assert!(total / designs.len() < 1_500, "{} sommets en moyenne", total / designs.len());
    }

    /// Chaque type de bâtiment a de quoi remplir toutes les largeurs et
    /// toutes les richesses, avec une vraie variété.
    #[test]
    fn every_kind_has_variety() {
        let designs = &Catalog::get().designs;
        for (kind, capacity) in [
            (BuildingKind::Household, 12),
            (BuildingKind::Household, 32),
            (BuildingKind::Household, 46),
            (BuildingKind::Shop, 8),
            (BuildingKind::Shop, 20),
            (BuildingKind::Shop, 27),
            (BuildingKind::Factory, 20),
        ] {
            for wealth in 0..3 {
                let count = designs.iter().filter(|d| d.levels[wealth] && families(kind, capacity).iter().any(|(f, _)| *f == d.family)).count();
                assert!(count >= 10, "{kind:?} {capacity}, richesse {wealth} : {count}");
            }
        }
        for kind in BuildingKind::ALL {
            for p in partitions(kind) {
                assert_eq!(p.iter().sum::<u32>(), 6);
            }
        }
    }

    /// Les faces regardent dehors : normale et ordre des sommets d'accord
    /// (le culling les cacherait sinon).
    #[test]
    fn windings_match_normals() {
        for d in &Catalog::get().designs {
            for part in [&d.near, &d.far] {
                for t in part.indices.chunks(3) {
                    let [a, b, c] = [t[0], t[1], t[2]].map(|i| part.positions[i as usize]);
                    let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
                    let cross = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
                    let n = part.normals[t[0] as usize];
                    let dot = cross[0] * n[0] + cross[1] * n[1] + cross[2] * n[2];
                    let area = (cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]).sqrt();
                    // Repère miroir (droite, haut, avant) : le signe s'inverse,
                    // puis la pose le rétablit (`front` et `right` sont indirects).
                    assert!(area < 1e-4 || dot < 0.0, "{}", d.name);
                }
            }
        }
    }
}

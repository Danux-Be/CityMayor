//! Catalogue de bâtiments modelés dans Blender (`tools/blender/make_catalog.py`).
//!
//! Chaque bâtiment a deux maillages (de près, au loin) dont les sommets
//! portent déjà leur couche du tableau de textures urbaines : ils se fondent
//! dans le maillage de la ville, sans matériau ni appel de dessin de plus.
//!
//! Le choix est déterministe : la famille vient de la rue (une rue garde son
//! caractère), le bâtiment et sa teinte viennent de la tuile.

use std::sync::OnceLock;

use sim_core::{BuildingKind, ServiceKind};

use crate::massing::District;
use crate::urban::{LAYER_COUNT, LAYER_ENCODING, Layer, Lot, UrbanMesh};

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
    /// Profondeur d'un bâtiment d'angle, en cases (0 : pas un angle).
    pub rows: u32,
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
    /// Caractère de quartier de ses matériaux, s'il en a un net (B4).
    pub style: Option<District>,
}

/// Caractère qu'un matériau donne à un bâtiment, et son poids (les toits
/// comptent moitié moins que les murs).
const STYLE_LAYERS: [(Layer, District, f32); 27] = [
    (Layer::BrickWindows, District::Brick, 1.0),
    (Layer::Brick, District::Brick, 1.0),
    (Layer::LightBrick, District::Brick, 1.0),
    (Layer::Loft, District::Brick, 1.0),
    (Layer::BrickWorks, District::Brick, 1.0),
    (Layer::Ashlar, District::Stone, 1.0),
    (Layer::Villa, District::Stone, 1.0),
    (Layer::Stone, District::Stone, 1.0),
    (Layer::Slate, District::Stone, 0.5),
    (Layer::Zinc, District::Stone, 0.5),
    (Layer::PlasterWindows, District::Plaster, 1.0),
    (Layer::Plaster, District::Plaster, 1.0),
    (Layer::SidingWindows, District::Plaster, 1.0),
    (Layer::Siding, District::Plaster, 1.0),
    (Layer::HalfTimber, District::Plaster, 1.0),
    (Layer::Hotel, District::Plaster, 1.0),
    (Layer::ClayTiles, District::Plaster, 0.5),
    (Layer::Shingles, District::Plaster, 0.5),
    (Layer::Apartment, District::Modern, 1.0),
    (Layer::Prefab, District::Modern, 1.0),
    (Layer::Modern, District::Modern, 1.0),
    (Layer::CurtainWall, District::Modern, 1.0),
    (Layer::Fins, District::Modern, 1.0),
    (Layer::ConcreteGrid, District::Modern, 1.0),
    (Layer::Office, District::Modern, 1.0),
    (Layer::Cedar, District::Modern, 1.0),
    (Layer::FlatRoof, District::Modern, 0.5),
];

/// Caractère net d'un modèle : plus de la moitié de la surface qui en porte un.
fn style_of(part: &Part) -> Option<District> {
    let mut score = [0.0f32; 4];
    for tri in part.indices.chunks_exact(3) {
        let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| part.positions[i as usize]);
        let layer = (part.colors[tri[0] as usize][3] * LAYER_ENCODING).round() as usize;
        let Some((_, district, weight)) = STYLE_LAYERS.iter().find(|(l, _, _)| l.index() == layer) else { continue };
        let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        score[*district as usize] += weight * 0.5 * (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    }
    let total: f32 = score.iter().sum();
    let (best, top) = score.iter().enumerate().fold((0, 0.0f32), |m, (i, &v)| if v > m.1 { (i, v) } else { m });
    (total > 0.0 && top > total * 0.5).then(|| District::ALL[best])
}

pub(crate) fn read_part(mesh: &gltf::Mesh<'_>, blob: Option<&[u8]>) -> Result<Part, String> {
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

/// Sol de la parcelle (dernier champ du nom dans Blender).
fn ground_layer(code: &str) -> Option<Layer> {
    Some(match code {
        "l" => Layer::Lawn,
        "p" => Layer::Sidewalk,
        "b" => Layer::Concrete,
        "a" => Layer::Asphalt,
        "g" => Layer::Gravel,
        _ => return None,
    })
}

/// Un bâtiment de service (`tools/blender/make_services.py`).
#[derive(Clone, Debug, PartialEq)]
pub struct ServiceDesign {
    pub kind: ServiceKind,
    pub ground: Layer,
    pub near: Part,
    pub far: Part,
    /// Arbres du jeu plantés sur la parcelle : droite et avant (m).
    pub trees: Vec<[f32; 2]>,
}

impl ServiceDesign {
    /// Modèle d'un service.
    ///
    /// # Panics
    /// Si le `.glb` embarqué est illisible ou incomplet (erreur de build).
    #[must_use]
    pub fn of(kind: ServiceKind) -> &'static Self {
        static DESIGNS: OnceLock<Vec<ServiceDesign>> = OnceLock::new();
        let designs = DESIGNS.get_or_init(|| Self::from_glb(include_bytes!("../assets/buildings/services.glb")).unwrap_or_else(|e| panic!("services : {e}")));
        &designs[kind as usize]
    }

    /// Lit les services exportés par Blender, dans l'ordre de `ServiceKind::ALL`.
    fn from_glb(bytes: &[u8]) -> Result<Vec<Self>, String> {
        let gltf = gltf::Gltf::from_slice(bytes).map_err(|e| e.to_string())?;
        let blob = gltf.blob.as_deref();
        let mut parts = std::collections::BTreeMap::new();
        let mut trees = std::collections::BTreeMap::new();
        for mesh in gltf.meshes() {
            let name = mesh.name().ok_or("maillage sans nom")?.to_owned();
            if let Some(name) = name.strip_suffix(".arbres") {
                trees.insert(name.to_owned(), tree_marks(&mesh, blob).ok_or_else(|| format!("{name} : arbres illisibles"))?);
            } else {
                let part = read_part(&mesh, blob).map_err(|e| format!("{name} : {e}"))?;
                parts.insert(name, part);
            }
        }
        ServiceKind::ALL
            .iter()
            .map(|kind| {
                let (w, d) = kind.cells();
                let prefix = format!("service.{}.{w}.{d}.", kind.slug());
                let (name, near) = parts.iter().find(|(n, _)| n.starts_with(&prefix) && !n.ends_with(".loin")).ok_or_else(|| format!("{prefix} absent"))?;
                Ok(Self {
                    kind: *kind,
                    ground: ground_layer(&name[prefix.len()..]).ok_or_else(|| format!("nom mal formé : {name}"))?,
                    near: near.clone(),
                    far: parts.get(&format!("{name}.loin")).ok_or_else(|| format!("{name} : niveau lointain absent"))?.clone(),
                    trees: trees.remove(name).unwrap_or_default(),
                })
            })
            .collect()
    }
}

/// Pylône haute tension (`tools/blender/make_services.py`), près et loin :
/// centré sur l'origine, la ligne selon X, les bras selon Z.
///
/// # Panics
/// Si le `.glb` embarqué n'a pas le pylône (erreur de build).
#[must_use]
pub fn pylon() -> &'static (Part, Part) {
    static PYLON: OnceLock<(Part, Part)> = OnceLock::new();
    PYLON.get_or_init(|| {
        let gltf = gltf::Gltf::from_slice(include_bytes!("../assets/buildings/services.glb")).unwrap_or_else(|e| panic!("services : {e}"));
        let blob = gltf.blob.as_deref();
        let find = |name: &str| {
            let mesh = gltf.meshes().find(|m| m.name() == Some(name)).unwrap_or_else(|| panic!("{name} absent"));
            read_part(&mesh, blob).unwrap_or_else(|e| panic!("{name} : {e}"))
        };
        (find("pylon.high_voltage"), find("pylon.high_voltage.loin"))
    })
}

/// Mobilier d'arrêt de bus (`tools/blender/make_services.py`) : poteau,
/// abribus. Repère : X le long de la rue (sens des bus), Z vers le trottoir
/// depuis le bord de la chaussée, sol du trottoir à 0.
///
/// # Panics
/// Si le `.glb` embarqué n'a pas ces modèles (erreur de build).
#[must_use]
pub fn bus_stop() -> &'static (Part, Part) {
    static STOP: OnceLock<(Part, Part)> = OnceLock::new();
    STOP.get_or_init(|| {
        let gltf = gltf::Gltf::from_slice(include_bytes!("../assets/buildings/services.glb")).unwrap_or_else(|e| panic!("services : {e}"));
        let blob = gltf.blob.as_deref();
        let find = |name: &str| {
            let mesh = gltf.meshes().find(|m| m.name() == Some(name)).unwrap_or_else(|| panic!("{name} absent"));
            read_part(&mesh, blob).unwrap_or_else(|e| panic!("{name} : {e}"))
        };
        (find("stop.bus_pole"), find("stop.bus_shelter"))
    })
}

/// Station de taxis (`tools/blender/make_services.py`) : mât, lanterne,
/// banc, emplacement peint sur la chaussée (sous le sol du trottoir). Même
/// repère que [`bus_stop`].
///
/// # Panics
/// Si le `.glb` embarqué n'a pas ce modèle (erreur de build).
#[must_use]
pub fn taxi_stand() -> &'static Part {
    static STAND: OnceLock<Part> = OnceLock::new();
    STAND.get_or_init(|| {
        let gltf = gltf::Gltf::from_slice(include_bytes!("../assets/buildings/services.glb")).unwrap_or_else(|e| panic!("services : {e}"));
        let mesh = gltf.meshes().find(|m| m.name() == Some("stop.taxi_stand")).unwrap_or_else(|| panic!("stop.taxi_stand absent"));
        read_part(&mesh, gltf.blob.as_deref()).unwrap_or_else(|e| panic!("stop.taxi_stand : {e}"))
    })
}

/// Mobilier d'un arrêt de tram (`stop.tram_stop`) : quai, abribus, totem.
#[must_use]
pub fn tram_stop() -> &'static Part {
    static TRAM_STOP: OnceLock<Part> = OnceLock::new();
    TRAM_STOP.get_or_init(|| {
        let gltf = gltf::Gltf::from_slice(include_bytes!("../assets/buildings/services.glb")).unwrap_or_else(|e| panic!("services : {e}"));
        let mesh = gltf.meshes().find(|m| m.name() == Some("stop.tram_stop")).unwrap_or_else(|| panic!("stop.tram_stop absent"));
        read_part(&mesh, gltf.blob.as_deref()).unwrap_or_else(|e| panic!("stop.tram_stop : {e}"))
    })
}

/// Embarcadère (`stop.ferry_pier`) : ponton flottant, abri, mât à drapeau.
/// Repère : X le long de la rive, Y vers la rive depuis le bord où accoste
/// le ferry, pont du ponton à Y = 0.
#[must_use]
pub fn ferry_pier() -> &'static Part {
    static PIER: OnceLock<Part> = OnceLock::new();
    PIER.get_or_init(|| {
        let gltf = gltf::Gltf::from_slice(include_bytes!("../assets/buildings/services.glb")).unwrap_or_else(|e| panic!("services : {e}"));
        let mesh = gltf.meshes().find(|m| m.name() == Some("stop.ferry_pier")).unwrap_or_else(|| panic!("stop.ferry_pier absent"));
        read_part(&mesh, gltf.blob.as_deref()).unwrap_or_else(|e| panic!("stop.ferry_pier : {e}"))
    })
}

/// Pose une pièce debout en `at` (m, plan de la carte ; `floor` : altitude),
/// son axe X selon `along` (unitaire).
pub fn push_upright(mesh: &mut UrbanMesh, part: &Part, at: [f32; 2], floor: f32, along: [f32; 2]) {
    let base = mesh.positions.len() as u32;
    let side = [-along[1], along[0]];
    let turn = |x: f32, z: f32| [along[0] * x + side[0] * z, along[1] * x + side[1] * z];
    for p in &part.positions {
        let q = turn(p[0], p[2]);
        mesh.positions.push([at[0] + q[0], floor + p[1], at[1] + q[1]]);
    }
    for n in &part.normals {
        let q = turn(n[0], n[2]);
        mesh.normals.push([q[0], n[1], q[1]]);
    }
    mesh.uvs.extend_from_slice(&part.uvs);
    mesh.colors.extend_from_slice(&part.colors);
    mesh.indices.extend(part.indices.iter().map(|i| i + base));
}

/// Emplacements d'arbres : le coin de chaque petit triangle.
fn tree_marks(mesh: &gltf::Mesh<'_>, blob: Option<&[u8]>) -> Option<Vec<[f32; 2]>> {
    let primitive = mesh.primitives().next()?;
    let reader = primitive.reader(|buffer| match buffer.source() {
        gltf::buffer::Source::Bin => blob,
        gltf::buffer::Source::Uri(_) => None,
    });
    let positions: Vec<[f32; 3]> = reader.read_positions()?.collect();
    let indices: Vec<u32> = reader.read_indices()?.into_u32().collect();
    let corner = |t: &[u32]| t.iter().map(|i| positions[*i as usize]).fold([f32::INFINITY; 2], |m, p| [m[0].min(p[0]), m[1].min(-p[2])]);
    Some(indices.chunks_exact(3).map(corner).collect())
}

/// Tous les bâtiments, dans l'ordre alphabétique (ordre stable : il décide
/// des tirages).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Catalog {
    pub designs: Vec<Design>,
    /// Bâtiments d'angle (`tools/blender/make_corners.py`).
    pub corners: Vec<Design>,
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
            let read = |bytes| Self::designs(bytes).unwrap_or_else(|e| panic!("catalogue : {e}"));
            Self { designs: read(include_bytes!("../assets/buildings/catalogue.glb")), corners: read(include_bytes!("../assets/buildings/angles.glb")) }
        })
    }

    /// Lit un fichier de bâtiments exporté par Blender.
    ///
    /// # Errors
    /// Fichier invalide, nom mal formé ou niveau lointain absent.
    pub fn designs(bytes: &[u8]) -> Result<Vec<Design>, String> {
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
            // `3` : trois cases ; `3x2` : un angle de trois cases sur deux.
            let (cells, rows) = cells.split_once('x').unwrap_or((cells, "0"));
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
                rows: rows.parse().map_err(|_| bad())?,
                levels: ["0", "1", "2"].map(|l| levels.contains(l)),
                ground: ground_layer(ground).ok_or_else(bad)?,
                near: near.clone(),
                far: far.clone(),
                body,
                depth,
                height,
                style: style_of(near),
            });
        }
        Ok(designs)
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
    let angle = lot.rows > 0;
    let designs = if angle { &Catalog::get().corners } else { &Catalog::get().designs };
    let stretch = lot.half_width * 2.0 / (CELL_M * lot.cells as f32);
    // Un angle est déjà à la bonne taille (`corners`).
    if !angle && !STRETCH.contains(&stretch) {
        return None;
    }
    let fits = |d: &Design, family: Family, strict: bool| {
        d.family == family
            && d.cells == lot.cells
            && d.rows == lot.rows
            && (angle || d.depth <= lot.depth() - 0.2)
            && (!strict || d.levels[lot.wealth.min(2) as usize])
    };
    let (district, _) = District::at(lot.center);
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
        // Le quartier choisit les modèles qui lui ressemblent, trois fois sur
        // quatre ; les autres restent possibles (B4).
        let alike: Vec<&Design> = choices.iter().copied().filter(|d| d.style == Some(district)).collect();
        let neutral: Vec<&Design> = choices.iter().copied().filter(|d| d.style.is_none()).collect();
        let pick = crate::urban::tile_hash(lot.tile, 0xCA7A);
        let pool = if !alike.is_empty() && pick % 4 != 0 {
            alike
        } else if !neutral.is_empty() && pick % 4 != 0 {
            neutral
        } else {
            choices
        };
        return Some(pool[((pick / 4) % pool.len() as u64) as usize]);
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

/// Passage du repère d'un modèle à celui de sa parcelle.
#[derive(Clone, Copy, Debug)]
pub struct Placement {
    /// Étirement en largeur et en profondeur.
    wide: f32,
    pub deep: f32,
    /// −1 : modèle retourné (angle gauche).
    mirror: f32,
    shift: f32,
}

impl Placement {
    #[must_use]
    pub fn of(lot: &Lot, design: &Design) -> Self {
        let wide = lot.half_width * 2.0 / (CELL_M * design.cells as f32);
        if design.rows == 0 {
            return Self { wide, deep: 1.0, mirror: 1.0, shift: 0.0 };
        }
        // Calé sur les deux trottoirs ; ce qui reste est à l'intérieur.
        let limit = crate::corners::CORNER_STRETCH.1;
        let wide = wide.min(limit);
        let deep = (lot.depth() / (CELL_M * design.rows as f32)).min(limit);
        Self { wide, deep, mirror: lot.corner, shift: lot.corner * (lot.half_width - design.cells as f32 * CELL_M * 0.5 * wide) }
    }

    /// Abscisse dans la parcelle d'une abscisse du modèle.
    #[must_use]
    pub fn right(&self, x: f32) -> f32 {
        self.shift + self.mirror * x * self.wide
    }
}

/// Pose un bâtiment sur sa parcelle, plancher à l'altitude `floor`.
pub fn push_design(mesh: &mut UrbanMesh, lot: &Lot, design: &Design, floor: f32) {
    let part = if lot.far { &design.far } else { &design.near };
    let place = Placement::of(lot, design);
    let tint = WALL_TINTS[(crate::urban::tile_hash(lot.tile, 0x7147) % WALL_TINTS.len() as u64) as usize];
    push_part(mesh, lot, part, place, tint, floor);
}

/// Pose un service sur sa parcelle.
pub fn push_service(mesh: &mut UrbanMesh, lot: &Lot, design: &ServiceDesign, floor: f32) {
    push_part(mesh, lot, if lot.far { &design.far } else { &design.near }, Placement { wide: 1.0, deep: 1.0, mirror: 1.0, shift: 0.0 }, [1.0; 3], floor);
}

fn push_part(mesh: &mut UrbanMesh, lot: &Lot, part: &Part, place: Placement, tint: [f32; 3], floor: f32) {
    let base = mesh.positions.len() as u32;
    for p in &part.positions {
        let q = lot.at(place.right(p[0]), lot.ahead + p[2] * place.deep);
        mesh.positions.push([q[0], floor + p[1], q[1]]);
    }
    for n in &part.normals {
        // Normale d'un plan étiré.
        let (r, u, f) = (place.mirror * n[0] / place.wide, n[1], n[2] / place.deep);
        let l = (r * r + u * u + f * f).sqrt().max(1e-6);
        let (r, u, f) = (r / l, u / l, f / l);
        mesh.normals.push([lot.right[0] * r + lot.front[0] * f, u, lot.right[1] * r + lot.front[1] * f]);
    }
    let signs = [Layer::ShopSigns.index(), Layer::ServiceSigns.index()];
    mesh.uvs.extend(part.uvs.iter().zip(&part.colors).map(|(uv, c)| {
        // Pictogramme d'un modèle retourné : remis à l'endroit dans sa case.
        if place.mirror < 0.0 && signs.contains(&((c[3] * LAYER_ENCODING).round() as usize)) {
            [((uv[0] * 4.0).floor() * 2.0 + 1.0) / 4.0 - uv[0], uv[1]]
        } else {
            *uv
        }
    }));
    mesh.colors.extend(
        part.colors.iter().map(
            |c| {
                if tintable((c[3] * LAYER_ENCODING).round() as usize) { [c[0] * tint[0], c[1] * tint[1], c[2] * tint[2], c[3]] } else { *c }
            },
        ),
    );
    if place.mirror < 0.0 {
        mesh.indices.extend(part.indices.chunks_exact(3).flat_map(|t| [t[0] + base, t[2] + base, t[1] + base]));
    } else {
        mesh.indices.extend(part.indices.iter().map(|i| i + base));
    }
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

    #[test]
    fn designs_have_a_district_style() {
        let catalog = Catalog::get();
        let mut count = std::collections::HashMap::new();
        for d in catalog.designs.iter().chain(&catalog.corners) {
            *count.entry(d.style).or_insert(0u32) += 1;
        }
        eprintln!("{count:?}");
        for district in District::ALL {
            assert!(count.get(&Some(district)).is_some_and(|n| *n >= 10), "{district:?} : {count:?}");
        }
    }

    #[test]
    fn corners_fill_their_plot_on_both_streets() {
        let corners = &Catalog::get().corners;
        assert!(corners.len() >= 60, "{} angles", corners.len());
        for d in corners {
            assert!((1..=3).contains(&d.rows) && d.rows <= d.cells && d.cells <= 3, "{}", d.name);
            assert!(d.near.positions.len() <= 5_000 && d.far.positions.len() <= 450, "{} : {} / {}", d.name, d.near.positions.len(), d.far.positions.len());
            let (half, depth) = (d.cells as f32 * CELL_M * 0.5, d.rows as f32 * CELL_M);
            for p in &d.near.positions {
                // Rien au-dessus des deux trottoirs.
                let limit = if p[1] > 2.0 { 0.3 } else { 0.65 };
                assert!(p[0] < half + limit && p[2] < limit && p[0] > -half - 0.65 && p[2] > -depth - 0.65, "{} : {p:?}", d.name);
            }
        }
        // Chaque taille a de quoi loger et commercer, pauvre ou riche (les
        // plus grandes, 3 × 3, sont réservées aux quartiers plus aisés).
        for (cells, rows) in [(1, 1), (2, 1), (2, 2), (3, 2)] {
            for (kind, capacity) in [(BuildingKind::Household, 46), (BuildingKind::Shop, 20)] {
                for wealth in 0..3 {
                    let found = corners
                        .iter()
                        .any(|d| (d.cells, d.rows) == (cells, rows) && d.levels[wealth] && families(kind, capacity).iter().any(|(f, _)| *f == d.family));
                    assert!(found, "{cells}x{rows} {kind:?} richesse {wealth}");
                }
            }
        }
    }

    #[test]
    fn every_service_has_a_model() {
        let mut total = 0;
        for kind in ServiceKind::ALL {
            let d = ServiceDesign::of(*kind);
            let name = kind.slug();
            assert_eq!(d.kind, *kind);
            let (near, far) = (d.near.positions.len(), d.far.positions.len());
            total += near;
            assert!(near <= 25_000 && far <= 3_300 && far < near, "{name} : {near} sommets, {far} au loin");
            // Le modèle reste sur sa parcelle.
            let (w, depth) = kind.cells();
            let (half, depth) = (w as f32 * CELL_M * 0.5, depth as f32 * CELL_M);
            for p in &d.near.positions {
                assert!(p.iter().all(|v| v.is_finite()));
                // Les pales d'une éolienne passent au-dessus des voisins.
                // Et les flèches des grues de quai, au-dessus de l'eau.
                // (et le conteneur qu'elles tiennent).
                let aloft = (*kind == ServiceKind::WindTurbine && p[1] > 20.0) || (*kind == ServiceKind::CargoPort && p[1] > 10.0);
                assert!(aloft || p[0].abs() < half + 0.7 && p[2] > -depth - 0.7 && p[2] < 0.7, "{name} : {p:?}");
            }
            for t in &d.trees {
                assert!(t[0].abs() <= half && t[1] <= 0.0 && t[1] >= -depth, "{name} : arbre {t:?}");
            }
        }
        assert!(total / ServiceKind::ALL.len() < 5_000, "{total} sommets");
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
        let zoned = Catalog::get().designs.iter().chain(&Catalog::get().corners).map(|d| (d.name.as_str(), &d.near, &d.far));
        let services = ServiceKind::ALL.iter().map(|k| ServiceDesign::of(*k)).map(|d| (d.kind.slug(), &d.near, &d.far));
        for (name, near, far) in zoned.chain(services) {
            for part in [near, far] {
                for t in part.indices.chunks(3) {
                    let [a, b, c] = [t[0], t[1], t[2]].map(|i| part.positions[i as usize]);
                    let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
                    let cross = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
                    let n = part.normals[t[0] as usize];
                    let dot = cross[0] * n[0] + cross[1] * n[1] + cross[2] * n[2];
                    let area = (cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]).sqrt();
                    // Repère miroir (droite, haut, avant) : le signe s'inverse,
                    // puis la pose le rétablit (`front` et `right` sont indirects).
                    assert!(area < 1e-4 || dot < 0.0, "{name}");
                }
            }
        }
    }
}

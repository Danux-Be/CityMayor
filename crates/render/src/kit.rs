//! Kit de pièces des immeubles procéduraux (`tools/blender/make_facade_kit.py`) :
//! appuis, encadrements, balcons, bow-windows, marquises, escaliers de
//! secours, porches, garages, arbustes, massifs, abris et bancs.
//!
//! Les pièces portent leur couche du tableau de textures, comme le catalogue ;
//! deux teintes réservées les habillent comme leur immeuble : magenta sur
//! l'enduit à fenêtres → la façade, cyan sur l'enduit → le mur plein.
//! De près seulement.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::catalog::Part;
use crate::urban::{LAYER_ENCODING, Layer, Lot, UrbanMesh};

/// Toutes les pièces, par nom (`facade.appui`, `sol.arbuste_10`…).
#[derive(Debug)]
pub struct Kit {
    parts: HashMap<String, Part>,
}

impl Kit {
    /// Kit embarqué, chargé une fois.
    ///
    /// # Panics
    /// Si le `.glb` embarqué est illisible (erreur de build).
    #[must_use]
    pub fn get() -> &'static Self {
        static KIT: OnceLock<Kit> = OnceLock::new();
        KIT.get_or_init(|| Self::read(include_bytes!("../assets/buildings/kit.glb")).unwrap_or_else(|e| panic!("kit : {e}")))
    }

    fn read(bytes: &[u8]) -> Result<Self, String> {
        let gltf = gltf::Gltf::from_slice(bytes).map_err(|e| e.to_string())?;
        let blob = gltf.blob.as_deref();
        let mut parts = HashMap::new();
        for mesh in gltf.meshes() {
            let name = mesh.name().ok_or("maillage sans nom")?.to_owned();
            let part = crate::catalog::read_part(&mesh, blob).map_err(|e| format!("{name} : {e}"))?;
            parts.insert(name, part);
        }
        Ok(Self { parts })
    }

    /// Une pièce du kit.
    ///
    /// # Panics
    /// Si le kit n'a pas cette pièce (erreur de build).
    #[must_use]
    pub fn part(&self, name: &str) -> &Part {
        self.parts.get(name).unwrap_or_else(|| panic!("kit : pièce {name} absente"))
    }

    /// Nombre de pièces.
    #[must_use]
    pub fn len(&self) -> usize {
        self.parts.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }
}

/// Habillage qui remplace les teintes réservées.
#[derive(Clone, Copy, Debug)]
pub struct Swap {
    pub facade: (Layer, [f32; 3]),
    pub blind: (Layer, [f32; 3]),
}

/// Où poser une pièce, dans le repère de la parcelle.
#[derive(Clone, Copy, Debug)]
pub struct Spot {
    /// Origine de la pièce : (droite, avant).
    pub at: [f32; 2],
    /// Direction de son Y (dehors pour une façade), unitaire : (droite, avant).
    pub out: [f32; 2],
    /// Altitude de son Z = 0.
    pub y: f32,
    /// Étirement le long de son X (travée plus large ou plus étroite que 3 m).
    pub stretch: f32,
}

impl Spot {
    /// Une pièce posée au sol, tournée vers `out`.
    #[must_use]
    pub const fn ground(at: [f32; 2], out: [f32; 2], y: f32) -> Self {
        Self { at, out, y, stretch: 1.0 }
    }

    /// Axe X de la pièce dans la parcelle : même rotation que du devant vers la droite.
    const fn along(&self) -> [f32; 2] {
        [self.out[1], -self.out[0]]
    }

    /// Point de la parcelle sous un point de la pièce.
    #[must_use]
    pub fn local(&self, x: f32, y: f32) -> [f32; 2] {
        let a = self.along();
        let x = x * self.stretch;
        [self.at[0] + a[0] * x + self.out[0] * y, self.at[1] + a[1] * x + self.out[1] * y]
    }
}

fn reserved(c: &[f32; 4], rgb: [f32; 3]) -> bool {
    (c[0] - rgb[0]).abs() < 0.02 && (c[1] - rgb[1]).abs() < 0.02 && (c[2] - rgb[2]).abs() < 0.02
}

/// Pose une pièce.
pub fn place(mesh: &mut UrbanMesh, lot: &Lot, part: &Part, spot: &Spot, swap: Option<&Swap>) {
    let base = mesh.positions.len() as u32;
    let a = spot.along();
    let o = spot.out;
    for p in &part.positions {
        let q = spot.local(p[0], p[2]);
        let w = lot.at(q[0], q[1]);
        mesh.positions.push([w[0], spot.y + p[1], w[1]]);
    }
    for n in &part.normals {
        let (x, u, y) = (n[0] / spot.stretch, n[1], n[2]);
        let l = (x * x + u * u + y * y).sqrt().max(1e-6);
        let (r, f) = ((a[0] * x + o[0] * y) / l, (a[1] * x + o[1] * y) / l);
        mesh.normals.push([lot.right[0] * r + lot.front[0] * f, u / l, lot.right[1] * r + lot.front[1] * f]);
    }
    let facade = |c: &[f32; 4]| (c[3] * LAYER_ENCODING).round() as usize == Layer::PlasterWindows.index() && reserved(c, [1.0, 0.0, 1.0]);
    let blind = |c: &[f32; 4]| (c[3] * LAYER_ENCODING).round() as usize == Layer::Plaster.index() && reserved(c, [0.0, 1.0, 1.0]);
    for ((uv, c), p) in part.uvs.iter().zip(&part.colors).zip(&part.positions) {
        let swapped = swap.and_then(|s| {
            if facade(c) {
                Some(s.facade)
            } else if blind(c) {
                Some(s.blind)
            } else {
                None
            }
        });
        match swapped {
            Some((layer, tint)) => {
                // Fenêtre centrée sur X = 0 (milieu de la travée), étages de 3 m.
                let [um, vm] = layer.size_m();
                mesh.uvs.push([(p[0] * spot.stretch + 1.5) / um, -p[1] / vm]);
                mesh.colors.push([tint[0], tint[1], tint[2], layer.index() as f32 / LAYER_ENCODING]);
            }
            None => {
                mesh.uvs.push(*uv);
                mesh.colors.push(*c);
            }
        }
    }
    mesh.indices.extend(part.indices.iter().map(|i| i + base));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kit_has_every_piece_and_stays_light() {
        let kit = Kit::get();
        assert!(kit.len() >= 38, "{} pièces", kit.len());
        for name in [
            "facade.appui",
            "facade.linteau",
            "facade.encadrement",
            "facade.balconnet",
            "facade.filant",
            "facade.bow",
            "facade.secours",
            "sol.porche_tuiles",
            "sol.garage_brique",
            "sol.massif_0",
            "sol.arbuste_21",
            "sol.abri",
        ] {
            let part = kit.part(name);
            assert!(!part.indices.is_empty() && part.positions.len() < 600, "{name} : {} sommets", part.positions.len());
        }
        // Façade : rien derrière le nu du mur, rien de plus large qu'une travée et demie.
        for (name, part) in kit.parts.iter().filter(|(n, _)| n.starts_with("facade.") && !n.contains("marquise") && !n.contains("verre")) {
            assert!(part.positions.iter().all(|p| p[2] > -0.01 && p[0].abs() < 2.2), "{name} déborde");
        }
    }

    #[test]
    fn a_piece_turns_with_its_wall() {
        let lot = Lot {
            tile: sim_core::TileId::new(0),
            center: [0.0, 0.0],
            front: [0.0, 1.0],
            right: [1.0, 0.0],
            back: 10.0,
            ahead: 5.0,
            half_width: 6.0,
            wealth: 1,
            far: false,
            cells: 1,
            rows: 0,
            corner: 0.0,
            street: 0,
            party: [true; 2],
        };
        let part = Kit::get().part("facade.appui");
        for out in [[0.0, 1.0], [0.0, -1.0], [1.0, 0.0], [-1.0, 0.0]] {
            let mut mesh = UrbanMesh::default();
            place(&mut mesh, &lot, part, &Spot::ground([0.0, 0.0], out, 0.0), None);
            // La pièce dépasse du côté de `out`, jamais derrière.
            let reach = mesh.positions.iter().map(|p| p[0] * out[0] + p[2] * out[1]).fold(f32::NEG_INFINITY, f32::max);
            let behind = mesh.positions.iter().map(|p| p[0] * out[0] + p[2] * out[1]).fold(f32::INFINITY, f32::min);
            assert!(reach > 0.1 && behind > -0.01, "{out:?} : {behind}..{reach}");
            // Les faces tournées vers le dehors ont leur normale dehors.
            assert!(mesh.normals.iter().any(|n| n[0] * out[0] + n[2] * out[1] > 0.9));
        }
    }
}

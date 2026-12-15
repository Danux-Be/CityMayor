//! Jardins des maisons du catalogue : arbustes, massifs de fleurs, banc et
//! parfois un garage avec son allée, posés là où le modèle laisse l'herbe
//! libre (`kit.rs`).
//!
//! Chaque modèle a sa grille d'occupation (cases de 0,5 m couvertes par ses
//! triangles au-dessus du sol), calculée une fois. Rien ne sort de
//! l'emprise du modèle : derrière, les arbres de la ville ont leur place.

use std::collections::HashMap;
use std::sync::OnceLock;

use sim_core::World;

use crate::catalog::{Catalog, Design, Placement};
use crate::kit::{Kit, Spot, place};
use crate::nature::ground_altitude_m;
use crate::urban::{Dice, Lot, UrbanMesh, tile_hash};

const CELL: f32 = 0.5;
/// Au-dessus de cette hauteur (m, depuis le plancher), un triangle occupe le sol.
const SOLID_M: f32 = 0.05;

/// Cases occupées d'un modèle, dans son repère (X droite, Y avant).
#[derive(Debug)]
struct Grid {
    x0: f32,
    y0: f32,
    nx: usize,
    ny: usize,
    used: Vec<bool>,
}

impl Grid {
    fn of(design: &Design) -> Self {
        let part = &design.near;
        let (mut x0, mut x1, mut y0, mut y1) = (f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::NEG_INFINITY);
        for p in &part.positions {
            (x0, x1, y0, y1) = (x0.min(p[0]), x1.max(p[0]), y0.min(p[2]), y1.max(p[2]));
        }
        let (nx, ny) = (((x1 - x0) / CELL).ceil() as usize + 1, ((y1 - y0) / CELL).ceil() as usize + 1);
        let mut used = vec![false; nx * ny];
        for t in part.indices.chunks_exact(3) {
            let ps = [t[0], t[1], t[2]].map(|i| part.positions[i as usize]);
            if ps.iter().all(|p| p[1] < SOLID_M) {
                continue;
            }
            let (a0, a1) = (ps.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min), ps.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max));
            let (b0, b1) = (ps.iter().map(|p| p[2]).fold(f32::INFINITY, f32::min), ps.iter().map(|p| p[2]).fold(f32::NEG_INFINITY, f32::max));
            for i in ((a0 - x0) / CELL) as usize..=(((a1 - x0) / CELL) as usize).min(nx - 1) {
                for j in ((b0 - y0) / CELL) as usize..=(((b1 - y0) / CELL) as usize).min(ny - 1) {
                    used[j * nx + i] = true;
                }
            }
        }
        Self { x0, y0, nx, ny, used }
    }

    /// Le rectangle (repère du modèle) est-il dans l'emprise et libre ?
    fn free(&self, x0: f32, x1: f32, y0: f32, y1: f32) -> bool {
        let cell = |v: f32, o: f32| ((v - o) / CELL).floor();
        let (i0, i1, j0, j1) = (cell(x0, self.x0), cell(x1, self.x0), cell(y0, self.y0), cell(y1, self.y0));
        if i0 < 0.0 || j0 < 0.0 || i1 >= self.nx as f32 || j1 >= self.ny as f32 {
            return false;
        }
        (j0 as usize..=j1 as usize).all(|j| (i0 as usize..=i1 as usize).all(|i| !self.used[j * self.nx + i]))
    }

    #[cfg(test)]
    fn share_used(&self) -> f32 {
        self.used.iter().filter(|u| **u).count() as f32 / self.used.len() as f32
    }
}

fn grids() -> &'static HashMap<String, Grid> {
    static GRIDS: OnceLock<HashMap<String, Grid>> = OnceLock::new();
    GRIDS.get_or_init(|| Catalog::get().designs.iter().filter(|d| d.family.has_garden()).map(|d| (d.name.clone(), Grid::of(d))).collect())
}

/// Habille le jardin d'une maison du catalogue (de près seulement).
pub fn dress_house(world: &World, mesh: &mut UrbanMesh, lot: &Lot, design: &Design) {
    if lot.far || lot.rows > 0 {
        return;
    }
    let Some(grid) = grids().get(&design.name) else { return };
    let place_of = Placement::of(lot, design);
    // Parcelle → modèle (sans retournement : pas d'angle ici).
    let wide = place_of.right(1.0) - place_of.right(0.0);
    let model = |r: f32, f: f32| ((r - place_of.right(0.0)) / wide, (f - lot.ahead) / place_of.deep);
    let mut dice = Dice(tile_hash(lot.tile, 0x9A2D));
    let kit = Kit::get();
    let mut taken: Vec<[f32; 4]> = Vec::new();
    let ground = |r: f32, f: f32| {
        let p = lot.at(r, f);
        ground_altitude_m(world, p[0], p[1])
    };
    let back = lot.ahead - design.depth * place_of.deep;
    let front = lot.ahead - 1.2;
    // Garage sur le côté, porte vers la rue, allée jusqu'au trottoir.
    if dice.chance(0.4) {
        let name = dice.pick(&["sol.garage_brique", "sol.garage_enduit", "sol.garage_bois"]);
        for side in [1.0f32, -1.0] {
            let r = side * (lot.half_width - 2.1);
            let door = lot.ahead - 3.2;
            let rect = [r - 1.9, r + 1.9, door - 6.3, lot.ahead];
            let (a, b) = (model(rect[0], rect[2]), model(rect[1], rect[3]));
            if door - 6.3 > back && grid.free(a.0.min(b.0), a.0.max(b.0), a.1.min(b.1), a.1.max(b.1)) {
                taken.push(rect);
                place(mesh, lot, kit.part(name), &Spot::ground([r, door], [0.0, 1.0], ground(r, door) + 0.1), None);
                let drive = crate::urban::Footprint { r0: r - 1.4, r1: r + 1.4, f0: door + 3.0, f1: lot.ahead };
                crate::urban::ground_patch(world, mesh, lot, &drive, crate::urban::Layer::Concrete, [0.82, 0.82, 0.8], 0.11);
                break;
            }
        }
    }
    let mut try_put = |dice: &mut Dice, name: &str, half: [f32; 2], f_range: (f32, f32), out: [f32; 2], margin: f32| {
        for _ in 0..14 {
            let r = dice.range(-lot.half_width + half[0] + 0.4, lot.half_width - half[0] - 0.4);
            let f = dice.range(f_range.0 + half[1], f_range.1 - half[1]);
            let (er, ef) = if out[0] == 0.0 { (half[0], half[1]) } else { (half[1], half[0]) };
            let rect = [r - er - margin, r + er + margin, f - ef - margin, f + ef + margin];
            let (a, b) = (model(rect[0], rect[2]), model(rect[1], rect[3]));
            if !grid.free(a.0.min(b.0), a.0.max(b.0), a.1.min(b.1), a.1.max(b.1)) {
                continue;
            }
            if taken.iter().any(|t| rect[0] < t[1] && t[0] < rect[1] && rect[2] < t[3] && t[2] < rect[3]) {
                continue;
            }
            taken.push(rect);
            place(mesh, lot, kit.part(name), &Spot::ground([r, f], out, ground(r, f)), None);
            return Some((r, f));
        }
        None
    };
    // Massifs devant, arbustes partout, un banc derrière.
    let shrubs = ["sol.arbuste_00", "sol.arbuste_01", "sol.arbuste_02", "sol.arbuste_10", "sol.arbuste_11", "sol.arbuste_12", "sol.arbuste_21"];
    let beds = ["sol.massif_0", "sol.massif_1", "sol.massif_2"];
    for _ in 0..dice.pick(&[1, 2, 2]) {
        let name = dice.pick(&beds);
        try_put(&mut dice, name, [1.4, 0.5], (back, front), [0.0, 1.0], 0.3);
    }
    for _ in 0..dice.pick(&[2, 3, 4]) {
        let name = dice.pick(&shrubs);
        let size = match name.as_bytes()[11] {
            b'0' => 0.55,
            b'1' => 0.8,
            _ => 1.1,
        };
        try_put(&mut dice, name, [size, size], (back, front), [0.0, 1.0], 0.2);
    }
    if dice.chance(0.4) {
        try_put(&mut dice, "sol.banc", [0.9, 0.25], (back, lot.ahead - 4.0), [0.0, 1.0], 0.4);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn houses_leave_room_for_a_garden() {
        let grids = grids();
        assert!(grids.len() > 20, "{} maisons", grids.len());
        // Le sol du modèle ne compte pas : il reste de la place autour.
        let roomy = grids.values().filter(|g| g.share_used() < 0.75).count();
        assert!(roomy * 10 > grids.len() * 8, "{roomy} sur {}", grids.len());
    }

    #[test]
    fn most_demo_gardens_get_plants() {
        let mut world = crate::scene::demo_city();
        for _ in 0..3_000 {
            world.tick();
        }
        let roads = crate::urban::RoadIndex::new(&crate::scene::roads(&world));
        let (mut houses, mut dressed) = (0, 0);
        for (_, b) in world.buildings().iter() {
            let Some(site) = crate::urban::site_for(&world, &roads, b.tile) else { continue };
            if crate::massing::Massing::of(&site.lot, site.kind, site.capacity).is_some() {
                continue;
            }
            let Some(design) = crate::catalog::design_for(&site.lot, site.kind, site.capacity).filter(|d| d.family.has_garden() && site.lot.rows == 0) else {
                continue;
            };
            let mut mesh = UrbanMesh::default();
            dress_house(&world, &mut mesh, &site.lot, design);
            houses += 1;
            dressed += usize::from(mesh.vertex_count() > 0);
            assert!(mesh.is_sane() && mesh.vertex_count() < 1_500, "{} : {} sommets", design.name, mesh.vertex_count());
        }
        eprintln!("{dressed} jardins habillés sur {houses}");
        // Depuis B4, les maisons de ville du catalogue qui ne s'accordent pas
        // à leur quartier deviennent procédurales (avec leur jardinet) :
        // une trentaine de jardins du catalogue dans la démo.
        assert!(houses > 25 && dressed * 10 > houses * 7, "{dressed} sur {houses}");
    }
}

//! Transports en commun dessinés (règles 15 et plus) : le mobilier des
//! arrêts de bus et les rubans colorés des lignes. Présentation seulement :
//! tout vient de `sim_core::transit`.

use sim_core::World;

use crate::catalog;
use crate::nature::ground_altitude_m;
use crate::roads::{CURB_M, Profile};
use crate::urban::UrbanMesh;

/// Trottoir assez large pour un abribus (m) : avenues et boulevards.
pub const SHELTER_SIDEWALK_M: f32 = 2.4;

/// Où et comment poser un arrêt : point du bord de chaussée, direction des
/// bus, côté trottoir (unitaires), largeur du trottoir.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StopSpot {
    pub edge: [f32; 2],
    pub along: [f32; 2],
    pub outward: [f32; 2],
    pub sidewalk: f32,
}

/// Emplacement de l'arrêt d'indice `index` (`None` : hors route).
#[must_use]
pub fn stop_spot(world: &World, index: usize) -> Option<StopSpot> {
    let transit = world.transit()?;
    let place = transit.place(index)?;
    // Gare : son quai est sur une voie ferrée, pas au bord d'une rue.
    // Quai de ferry : sur l'eau (`boats::harbour`).
    if place.rail || place.water {
        return None;
    }
    let segment = world.roads().segment(place.segment)?;
    let profile = Profile::of(segment.spec);
    let (p, c) = ([place.point.x.to_f32(), place.point.y.to_f32()], [place.curb.x.to_f32(), place.curb.y.to_f32()]);
    let (dx, dz) = (c[0] - p[0], c[1] - p[1]);
    let len = (dx * dx + dz * dz).sqrt();
    if len < 1e-3 {
        return None;
    }
    let outward = [dx / len, dz / len];
    // Bus à droite : le trottoir est à droite du sens de marche.
    let along = [outward[1], -outward[0]];
    let edge = [p[0] + outward[0] * profile.half_width(), p[1] + outward[1] * profile.half_width()];
    Some(StopSpot { edge, along, outward, sidewalk: profile.sidewalk })
}

/// Poteaux (rues) et abribus (avenues, boulevards) de tous les arrêts,
/// stations de taxis.
#[must_use]
pub fn stop_props(world: &World) -> UrbanMesh {
    let mut mesh = UrbanMesh::default();
    let Some(transit) = world.transit() else { return mesh };
    let (pole, shelter) = catalog::bus_stop();
    for index in 0..transit.stops().len() {
        let Some(spot) = stop_spot(world, index) else { continue };
        let kind = transit.stops()[index].kind;
        let part = if kind == sim_core::transit::StopKind::Taxi {
            catalog::taxi_stand()
        } else if kind == sim_core::transit::StopKind::Tram {
            catalog::tram_stop()
        } else if spot.sidewalk >= SHELTER_SIDEWALK_M {
            shelter
        } else {
            pole
        };
        // Sans trottoir (chemin) : au bord, à même le sol.
        let at = if spot.sidewalk > 0.0 { spot.edge } else { [spot.edge[0] + spot.outward[0] * 0.3, spot.edge[1] + spot.outward[1] * 0.3] };
        // Sur le trottoir, qui suit la chaussée : relevée au-dessus du sol de
        // son axe (le marquage d'une station de taxis y est peint).
        let road = transit.place(index).map_or_else(
            || ground_altitude_m(world, at[0], at[1]),
            |place| ground_altitude_m(world, place.point.x.to_f32(), place.point.y.to_f32()).max(0.0) + crate::scene::ROAD_LIFT_M,
        );
        let floor = road + if spot.sidewalk > 0.0 { CURB_M } else { 0.0 };
        catalog::push_upright(&mut mesh, part, at, floor, spot.along);
    }
    mesh
}

/// Rubans des lignes de bus sur leur tracé (dans la voie du bord), à la
/// couleur de chaque ligne ; `focus` : ligne mise en avant (plus large,
/// plus vive), les autres s'effacent un peu.
#[must_use]
pub fn line_ribbons(world: &World, focus: Option<u32>) -> UrbanMesh {
    let mut mesh = UrbanMesh::default();
    let Some(transit) = world.transit() else { return mesh };
    // Lignes qui partagent un tronçon : côte à côte vers l'axe.
    let mut shared: std::collections::HashMap<(u32, bool), f32> = std::collections::HashMap::new();
    for (index, line) in transit.lines().iter().enumerate() {
        let Some(route) = transit.status(index).and_then(|s| s.route.as_ref()) else { continue };
        let rgb = line.rgb().map(|c| f32::from(c) / 255.0);
        let (width, alpha) = match focus {
            Some(id) if id == line.id => (2.2, 0.95),
            Some(_) => (0.9, 0.45),
            None => (1.3, 0.85),
        };
        let color = [rgb[0], rgb[1], rgb[2], alpha];
        // Ferry : le tracé sur l'eau, redécoupé tous les 10 m (la surface
        // suit les biefs).
        if line.ferry {
            let mut flat: Vec<[f32; 2]> = Vec::new();
            for pair in route.water.windows(2) {
                let (a, b) = ([pair[0].x.to_f32(), pair[0].y.to_f32()], [pair[1].x.to_f32(), pair[1].y.to_f32()]);
                let n = ((b[0] - a[0]).hypot(b[1] - a[1]) / 10.0).ceil().max(1.0) as usize;
                flat.extend((0..n).map(|k| {
                    let t = k as f32 / n as f32;
                    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
                }));
            }
            if let Some(last) = route.water.last() {
                flat.push([last.x.to_f32(), last.y.to_f32()]);
            }
            ribbon_on(world, &flat, 0.0, width * 2.0, color, &mut mesh, true);
            continue;
        }
        for (segment, forward) in &route.route[..route.route.len().saturating_sub(1)] {
            let Some(seg) = world.roads().segment(*segment) else { continue };
            let Some(mut points) = world.roads().segment_polyline(*segment, 12) else { continue };
            if !forward {
                points.reverse();
            }
            let profile = Profile::of(seg.spec);
            let slot = shared.entry((segment.raw(), *forward)).or_insert(0.0);
            let lat = (profile.half_width() - profile.lane * 0.5 - *slot).max(0.6);
            *slot += 1.4;
            let flat: Vec<[f32; 2]> = points.iter().map(|q| [q.x.to_f32(), q.y.to_f32()]).collect();
            ribbon(world, &flat, lat, width, color, &mut mesh);
        }
    }
    mesh.normals = vec![[0.0, 1.0, 0.0]; mesh.positions.len()];
    mesh.uvs = vec![[0.0, 0.0]; mesh.positions.len()];
    mesh
}

/// Bande de largeur `width` décalée de `lat` à droite d'une polyligne.
fn ribbon(world: &World, points: &[[f32; 2]], lat: f32, width: f32, color: [f32; 4], mesh: &mut UrbanMesh) {
    ribbon_on(world, points, lat, width, color, mesh, false);
}

/// [`ribbon`], sur l'eau si `water` (lignes de ferry).
fn ribbon_on(world: &World, points: &[[f32; 2]], lat: f32, width: f32, color: [f32; 4], mesh: &mut UrbanMesh, water: bool) {
    if points.len() < 2 {
        return;
    }
    let base = mesh.positions.len() as u32;
    for (i, p) in points.iter().enumerate() {
        let (a, b) = (points[i.saturating_sub(1)], points[(i + 1).min(points.len() - 1)]);
        let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
        let len = (dx * dx + dz * dz).sqrt().max(1e-3);
        // Droite du sens de marche (Y vers le haut) : (−dz, dx).
        let right = [-dz / len, dx / len];
        for off in [lat - width * 0.5, lat + width * 0.5] {
            let (x, z) = (p[0] + right[0] * off, p[1] + right[1] * off);
            let y = if water { crate::nature::surface_altitude_m(world, x, z) } else { ground_altitude_m(world, x, z) };
            mesh.positions.push([x, y + 0.35, z]);
            mesh.colors.push(color);
        }
    }
    for i in 0..points.len() as u32 - 1 {
        let (a, b, c, d) = (base + 2 * i, base + 2 * i + 1, base + 2 * i + 2, base + 2 * i + 3);
        mesh.indices.extend_from_slice(&[a, c, b, b, c, d]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bus_stop_models_stand_on_the_sidewalk_beside_the_road() {
        let (pole, shelter) = catalog::bus_stop();
        for part in [pole, shelter] {
            assert!(!part.positions.is_empty());
            // Rien sur la chaussée (Z < 0), rien de plus haut qu'un abribus.
            let min_z = part.positions.iter().map(|p| p[2]).fold(f32::MAX, f32::min);
            let top = part.positions.iter().map(|p| p[1]).fold(f32::MIN, f32::max);
            assert!(min_z > -0.05, "{min_z}");
            assert!((2.5..3.5).contains(&top), "{top}");
        }
        // L'abribus tient sur un trottoir d'avenue.
        let depth = shelter.positions.iter().map(|p| p[2]).fold(f32::MIN, f32::max);
        assert!(depth <= SHELTER_SIDEWALK_M + 0.1, "{depth}");
    }

    #[test]
    fn the_taxi_stand_has_its_bay_painted_on_the_road() {
        let stand = catalog::taxi_stand();
        assert!(!stand.positions.is_empty());
        // Le mât et la lanterne côté trottoir ; le marquage seul sur la
        // chaussée (0,15 m plus bas), juste au-dessus de sa peinture.
        let top = stand.positions.iter().map(|p| p[1]).fold(f32::MIN, f32::max);
        assert!((3.0..3.6).contains(&top), "{top}");
        for p in stand.positions.iter().filter(|p| p[2] < -0.05) {
            assert!((-0.13..-0.09).contains(&p[1]), "marquage à {p:?}");
        }
        let bay = stand.positions.iter().filter(|p| p[2] < -0.05).map(|p| p[0]).fold(f32::MAX, f32::min);
        assert!(bay < -8.0, "l'emplacement tient un taxi ({bay})");
    }
}

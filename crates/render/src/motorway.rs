//! Autoroute de bord à bord des grandes cartes (règles 24).
//!
//! **Tracé.** Une colonne de contrôle toutes les [`COLUMN_TILES`] tuiles,
//! d'ouest en est ; la rangée de chaque colonne est choisie par
//! programmation dynamique : pentes, eau (ponts), terrain trop raide, et
//! virages (au plus [`MAX_SHIFT_TILES`] tuiles de décalage par colonne).
//! Les échangeurs imposent une section droite de quatre colonnes et
//! cherchent un site sec et plat. Le tracé passe ensuite par des courbes
//! de Catmull-Rom (tangentes continues).
//!
//! **Chaussées.** Deux chaussées à sens unique de trois voies, de part et
//! d'autre de l'axe ([`CARRIAGEWAY_OFFSET_M`]) : l'est à droite (au sud),
//! l'ouest au nord. Elles sortent de la carte aux deux bords, ce qui fait
//! deux sorties vers le reste du pays.
//!
//! **Échangeurs.** Une avenue croise l'autoroute par-dessous :
//! - en **trèfle** à l'entrée de la ville : quatre boucles (tourne-à-gauche,
//!   270°) et quatre bretelles directes (tourne-à-droite) ;
//! - en **losange** plus loin : quatre bretelles en S jusqu'à deux carrefours
//!   sur l'avenue.
//!
//! Les géométries ne demandent ni sinus ni cosinus (rejeu identique d'une
//! machine à l'autre) : les sections d'échangeur sont parallèles à l'axe X.

use sim_core::{Command, Fixed, Point, RoadSpec, World};

/// Écart entre deux colonnes de contrôle (tuiles).
pub const COLUMN_TILES: u32 = 16;
/// Décalage latéral maximal d'une colonne à la suivante (tuiles).
const MAX_SHIFT_TILES: i32 = 4;
/// Pas des rangées candidates (tuiles).
const ROW_STEP: u32 = 2;
/// Marge au nord et au sud du tracé (tuiles) : place pour les avenues.
const MARGIN_TILES: u32 = 48;
/// Axe → milieu de chaque chaussée (m).
pub const CARRIAGEWAY_OFFSET_M: f64 = 10.5;
/// Départ des bretelles : 15° vers l'extérieur (cos, sin).
const DIVERGE: (f64, f64) = (0.966, 0.259);
/// Poignée d'un quart de cercle de rayon 1 (Bézier).
/// Tracé candidat : rangée par colonne, coût, échangeurs (colonne, type).
type Candidate = (Vec<u32>, f64, Vec<(u32, Kind)>);

const KAPPA: f64 = 0.5523;

/// Échangeur sur le tracé.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Cloverleaf,
    Diamond,
}

impl Kind {
    /// Demi-longueur le long de l'autoroute et demi-largeur de l'avenue
    /// (m) occupées par l'échangeur.
    const fn extent_m(self) -> (f64, f64) {
        match self {
            Self::Cloverleaf => (210.0, 300.0),
            Self::Diamond => (190.0, 220.0),
        }
    }
}

/// Échangeur placé : centre (m) et rangée (tuiles).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Interchange {
    pub kind: Kind,
    pub center: [f64; 2],
    pub row: u32,
}

/// Commandes de l'autoroute et de ses échangeurs, dans l'ordre de pose.
#[derive(Clone, Debug)]
pub struct Plan {
    pub commands: Vec<Command>,
    pub interchanges: Vec<Interchange>,
    /// Rangées (tuiles) de chaque colonne de contrôle.
    pub rows: Vec<u32>,
}

impl Plan {
    /// L'échangeur d'entrée de la ville (le premier).
    #[must_use]
    pub fn main(&self) -> Interchange {
        self.interchanges[0]
    }
}

/// Terrain vu par le tracé.
struct Land<'a> {
    world: &'a World,
    width: u32,
    height: u32,
    max_slope: i32,
}

impl Land<'_> {
    fn wet(&self, x: i64, y: i64) -> bool {
        self.world.water_at_tile(x, y).is_some()
    }

    fn inside(&self, x: i64, y: i64) -> bool {
        x >= 0 && y >= 0 && x < i64::from(self.width) && y < i64::from(self.height)
    }

    fn buildable(&self, x: i64, y: i64) -> bool {
        let grid = self.world.zoning().grid();
        self.inside(x, y) && grid.tile_at(x as u32, y as u32).is_some_and(|t| self.world.terrain().is_buildable(t, self.max_slope))
    }

    fn height_m(&self, x: i64, y: i64) -> f64 {
        let (x, y) = (x.clamp(0, i64::from(self.width) - 1), y.clamp(0, i64::from(self.height) - 1));
        f64::from(self.world.terrain().heights().get_xy(x as u32, y as u32).copied().unwrap_or(0)) / 100.0
    }

    /// Coût d'un tronçon entre deux colonnes (tuiles).
    fn edge_cost(&self, x0: u32, y0: u32, x1: u32, y1: u32) -> f64 {
        const SAMPLES: i64 = 16;
        let mut cost = 0.0;
        let mut last: Option<f64> = None;
        for k in 0..=SAMPLES {
            let x = i64::from(x0) + (i64::from(x1) - i64::from(x0)) * k / SAMPLES;
            let y = i64::from(y0) + (i64::from(y1) - i64::from(y0)) * k / SAMPLES;
            let x = x.min(i64::from(self.width) - 1);
            if self.wet(x, y) {
                // Pont : cher, mais possible.
                cost += 30.0;
                last = None;
                continue;
            }
            if !self.buildable(x, y) {
                cost += 4.0;
            }
            let h = self.height_m(x, y);
            if let Some(prev) = last {
                cost += (h - prev).abs() * 1.5;
            }
            last = Some(h);
        }
        cost + f64::from(y0.abs_diff(y1)) * 3.0
    }

    /// Coût du site d'un échangeur centré en `(x, y)` (tuiles).
    fn site_cost(&self, kind: Kind, x: u32, y: u32) -> f64 {
        let tile = f64::from(self.world.config().tile_size_m);
        let (half_u, half_v) = kind.extent_m();
        let (ru, rv) = ((half_u / tile) as i64, (half_v / tile) as i64);
        let mut cost = 0.0;
        for dv in (-rv..=rv).step_by(2) {
            for du in (-ru..=ru).step_by(2) {
                let (tx, ty) = (i64::from(x) + du, i64::from(y) + dv);
                if !self.inside(tx, ty) {
                    cost += 100.0;
                } else if self.wet(tx, ty) {
                    cost += 25.0;
                } else if !self.buildable(tx, ty) {
                    cost += 3.0;
                }
            }
        }
        cost
    }
}

/// Colonnes des échangeurs d'une carte de `columns` colonnes : candidats
/// du trèfle d'entrée (dans le premier bloc de 2 km), puis losanges.
fn interchange_columns(columns: u32) -> (Vec<u32>, Vec<u32>) {
    if columns >= 48 { (vec![7, 9, 11], vec![columns * 15 / 32, columns * 3 / 4]) } else { (vec![columns / 2 - 2, columns / 2, columns / 2 + 2], Vec::new()) }
}

/// Tracé : rangée de chaque colonne, et coût total.
fn route(land: &Land, columns: u32, sites: &[(u32, Kind)]) -> Option<(Vec<u32>, f64)> {
    let rows: Vec<u32> = (MARGIN_TILES..land.height.saturating_sub(MARGIN_TILES)).step_by(ROW_STEP as usize).collect();
    if rows.is_empty() {
        return None;
    }
    let x_of = |c: u32| (c * COLUMN_TILES).min(land.width - 1);
    let middle = land.height / 2;
    let node_cost = |c: u32, y: u32| -> f64 {
        let mut cost = f64::from(y.abs_diff(middle)) * 0.05;
        for (site, kind) in sites {
            if *site == c {
                cost += land.site_cost(*kind, x_of(c), y);
            }
        }
        cost
    };
    // Section droite autour de chaque échangeur : deux colonnes de part et d'autre.
    let straight = |c: u32| sites.iter().any(|(s, _)| c + 2 >= *s && c < s + 2);
    let n = rows.len();
    let mut cost: Vec<f64> = rows.iter().map(|&y| node_cost(0, y)).collect();
    let mut back: Vec<Vec<usize>> = Vec::with_capacity(columns as usize);
    for c in 0..columns {
        let mut next = vec![f64::INFINITY; n];
        let mut from = vec![usize::MAX; n];
        let shift = if straight(c) { 0 } else { MAX_SHIFT_TILES / ROW_STEP as i32 };
        for (j, &y1) in rows.iter().enumerate() {
            let here = node_cost(c + 1, y1);
            for d in -shift..=shift {
                let i = j as i64 + i64::from(d);
                if i < 0 || i >= n as i64 {
                    continue;
                }
                let i = i as usize;
                if !cost[i].is_finite() {
                    continue;
                }
                let total = cost[i] + land.edge_cost(x_of(c), rows[i], x_of(c + 1), y1) + here;
                if total < next[j] {
                    next[j] = total;
                    from[j] = i;
                }
            }
        }
        back.push(from);
        cost = next;
    }
    let (mut j, best) = cost.iter().copied().enumerate().min_by(|a, b| a.1.total_cmp(&b.1))?;
    if !best.is_finite() {
        return None;
    }
    let mut path = vec![rows[j]];
    for from in back.iter().rev() {
        j = from[j];
        path.push(rows[j]);
    }
    path.reverse();
    Some((path, best))
}

/// Point de passage : position (m) et direction (unitaire).
#[derive(Clone, Copy, Debug)]
struct Way {
    p: (f64, f64),
    d: (f64, f64),
    /// Longueur des poignées (m) ; `None` : tiers de la corde.
    handle: Option<f64>,
}

fn way(p: (f64, f64), d: (f64, f64)) -> Way {
    Way { p, d, handle: None }
}

fn fixed(v: f64) -> Fixed {
    Fixed::from_ratio((v * 100.0).round() as i32, 100)
}

fn point(p: (f64, f64)) -> Point {
    Point::new(fixed(p.0), fixed(p.1))
}

/// Courbes d'un chemin, une commande par intervalle.
fn path(ways: &[Way], spec: RoadSpec, out: &mut Vec<Command>) {
    for w in ways.windows(2) {
        let (a, b) = (w[0], w[1]);
        let chord = ((b.p.0 - a.p.0).powi(2) + (b.p.1 - a.p.1).powi(2)).sqrt();
        let len = b.handle.or(a.handle).unwrap_or(chord / 3.0);
        out.push(Command::BuildCurve {
            from: point(a.p),
            to: point(b.p),
            from_handle: point((a.d.0 * len, a.d.1 * len)),
            to_handle: point((b.d.0 * len, b.d.1 * len)),
            spec,
        });
    }
}

/// Repère local d'un échangeur : `u` vers l'est, `v` vers le sud.
#[derive(Clone, Copy)]
struct Frame {
    x: f64,
    y: f64,
}

impl Frame {
    fn at(self, u: f64, v: f64) -> (f64, f64) {
        (self.x + u, self.y + v)
    }

    /// Chemin local (u, v, du, dv, poignée) → points de passage.
    fn ways(self, local: &[Local]) -> Vec<Way> {
        local.iter().map(|l| Way { p: self.at(l.u, l.v), d: (l.du, l.dv), handle: l.handle }).collect()
    }
}

#[derive(Clone, Copy, Debug)]
struct Local {
    u: f64,
    v: f64,
    du: f64,
    dv: f64,
    handle: Option<f64>,
}

const fn local(u: f64, v: f64, du: f64, dv: f64) -> Local {
    Local { u, v, du, dv, handle: None }
}

const fn round(u: f64, v: f64, du: f64, dv: f64, radius: f64) -> Local {
    Local { u, v, du, dv, handle: Some(radius * KAPPA) }
}

/// Symétrique par rapport à l'avenue, parcouru à l'envers.
fn mirror_reverse(path: &[Local]) -> Vec<Local> {
    path.iter().rev().map(|l| Local { u: -l.u, v: l.v, du: l.du, dv: -l.dv, handle: l.handle }).collect()
}

/// Demi-tour autour du centre de l'échangeur (côté nord ↔ côté sud).
fn rotate(path: &[Local]) -> Vec<Local> {
    path.iter().map(|l| Local { u: -l.u, v: -l.v, du: -l.du, dv: -l.dv, handle: l.handle }).collect()
}

/// Échangeur en trèfle : bretelles (chemins locaux) et nœuds de l'avenue (v).
fn cloverleaf() -> (Vec<Vec<Local>>, Vec<f64>) {
    let d = CARRIAGEWAY_OFFSET_M;
    let (r, u0, v_loop, l, v_direct) = (45.0, 75.0, 34.0, 200.0, 135.0);
    // Boucle sud-est : chaussée est → avenue vers le nord (270° à droite).
    let east_to_north = vec![
        local(u0, d, DIVERGE.0, DIVERGE.1),
        round(u0 + r, d + r, 0.0, 1.0, r),
        round(u0, d + 2.0 * r, -1.0, 0.0, r),
        round(u0 - r, d + r, 0.0, -1.0, r),
        // Arrivée perpendiculaire à l'avenue (pas d'angle aigu au carrefour).
        round(0.0, v_loop, -1.0, 0.0, u0 - r),
    ];
    // Bretelle directe sud-ouest : chaussée est → avenue vers le sud, par
    // l'extérieur de la boucle.
    let east_to_south = vec![
        local(-l, d, DIVERGE.0, DIVERGE.1),
        local(-u0 - r - 35.0, d + r, 0.0, 1.0),
        local(-u0 - r + 10.0, v_direct, 1.0, 0.0),
        local(0.0, v_direct, 1.0, 0.0),
    ];
    let south_to_east = mirror_reverse(&east_to_north); // boucle sud-ouest
    let north_to_east = mirror_reverse(&east_to_south); // directe sud-est
    let ramps = vec![
        east_to_south.clone(),
        south_to_east.clone(),
        east_to_north.clone(),
        north_to_east.clone(),
        rotate(&east_to_south),
        rotate(&south_to_east),
        rotate(&east_to_north),
        rotate(&north_to_east),
    ];
    (ramps, vec![v_loop, v_direct])
}

/// Échangeur en losange : quatre bretelles en S, deux carrefours.
fn diamond() -> (Vec<Vec<Local>>, Vec<f64>) {
    let d = CARRIAGEWAY_OFFSET_M;
    let (l, v) = (180.0, 45.0);
    let off = vec![local(-l, d, DIVERGE.0, DIVERGE.1), local(-60.0, v, 1.0, 0.0), local(0.0, v, 1.0, 0.0)];
    let on = mirror_reverse(&off);
    let ramps = vec![off.clone(), on.clone(), rotate(&off), rotate(&on)];
    (ramps, vec![v])
}

/// Nœuds (u) des bretelles sur la chaussée est (au sud, `v > 0`).
fn ramp_nodes(ramps: &[Vec<Local>]) -> (Vec<f64>, Vec<f64>) {
    let d = CARRIAGEWAY_OFFSET_M;
    let mut east = Vec::new();
    let mut west = Vec::new();
    for ramp in ramps {
        for end in [ramp[0], ramp[ramp.len() - 1]] {
            if (end.v - d).abs() < 0.01 {
                east.push(end.u);
            } else if (end.v + d).abs() < 0.01 {
                west.push(end.u);
            }
        }
    }
    (east, west)
}

/// Avenue : du nord au sud tant qu'elle reste au sec, au moins jusqu'aux
/// bretelles ; le tronçon sous l'autoroute d'abord.
fn avenue(land: &Land, frame: Frame, stops: &[f64], reach: f64, out: &mut Vec<Command>) {
    let tile = f64::from(land.world.config().tile_size_m);
    let last = stops.iter().copied().fold(0.0, f64::max);
    let dry = |v: f64| {
        let (x, y) = frame.at(0.0, v);
        let (tx, ty) = ((x / tile).floor() as i64, (y / tile).floor() as i64);
        land.inside(tx, ty) && !land.wet(tx, ty)
    };
    let end = |sign: f64| {
        let mut v = last + 40.0;
        while v + 8.0 <= reach && dry(sign * (v + 8.0)) {
            v += 8.0;
        }
        sign * v
    };
    let mut south = vec![stops[0]];
    south.extend(stops.iter().skip(1));
    south.push(end(1.0));
    let north: Vec<f64> = south.iter().map(|v| -v).collect();
    let north_end = end(-1.0);
    let mut north = north;
    *north.last_mut().expect("bout nord") = north_end;
    let spec = RoadSpec::AVENUE;
    let piece = |a: f64, b: f64, out: &mut Vec<Command>| {
        out.push(Command::BuildRoad { from: point(frame.at(0.0, a)), to: point(frame.at(0.0, b)), spec });
    };
    piece(-stops[0], stops[0], out);
    for w in south.windows(2) {
        piece(w[0], w[1], out);
    }
    for w in north.windows(2) {
        piece(w[0], w[1], out);
    }
}

/// Plan de l'autoroute d'une carte générée, ou `None` si aucun tracé
/// n'est possible (carte trop petite).
#[must_use]
pub fn plan(world: &World) -> Option<Plan> {
    let grid = world.zoning().grid();
    let land = Land { world, width: grid.width(), height: grid.height(), max_slope: world.config().max_slope_cm };
    let tile = f64::from(world.config().tile_size_m);
    let columns = land.width / COLUMN_TILES;
    if columns < 12 {
        return None;
    }
    let (mains, diamonds) = interchange_columns(columns);
    let mut best: Option<Candidate> = None;
    for main in mains {
        let mut sites = vec![(main, Kind::Cloverleaf)];
        sites.extend(diamonds.iter().map(|c| (*c, Kind::Diamond)));
        if let Some((rows, cost)) = route(&land, columns, &sites) {
            if best.as_ref().is_none_or(|(_, b, _)| cost < *b) {
                best = Some((rows, cost, sites));
            }
        }
    }
    let (rows, _, sites) = best?;
    let width_m = f64::from(land.width) * tile;
    let x_of = |c: u32| if c == columns { width_m } else { f64::from(c * COLUMN_TILES) * tile };
    let centers: Vec<(f64, f64)> = rows.iter().enumerate().map(|(c, &y)| (x_of(c as u32), (f64::from(y) + 0.5) * tile)).collect();
    let last = centers.len() - 1;
    let tangents: Vec<(f64, f64)> = (0..=last)
        .map(|c| {
            // Aux bords, perpendiculaire au bord : les chaussées y sortent
            // côte à côte, sans dépasser la carte.
            if c == 0 || c == last {
                return (1.0, 0.0);
            }
            let (a, b) = (centers[c - 1], centers[c + 1]);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let n = (dx * dx + dy * dy).sqrt();
            (dx / n, dy / n)
        })
        .collect();

    // Échangeurs : repères, bretelles, nœuds sur les chaussées.
    let mut interchanges = Vec::new();
    let mut extra_east: Vec<(f64, f64)> = Vec::new(); // (x, y) sur l'axe
    let mut extra_west: Vec<(f64, f64)> = Vec::new();
    let mut ramp_paths: Vec<Vec<Way>> = Vec::new();
    let mut avenues: Vec<(Frame, Vec<f64>, f64)> = Vec::new();
    for (column, kind) in &sites {
        let (x, y) = centers[*column as usize];
        let frame = Frame { x, y };
        let (ramps, stops) = match kind {
            Kind::Cloverleaf => cloverleaf(),
            Kind::Diamond => diamond(),
        };
        let (east, west) = ramp_nodes(&ramps);
        extra_east.extend(east.iter().map(|u| (x + u, y)));
        extra_west.extend(west.iter().map(|u| (x + u, y)));
        ramp_paths.extend(ramps.iter().map(|r| frame.ways(r)));
        avenues.push((frame, stops, kind.extent_m().1));
        interchanges.push(Interchange { kind: *kind, center: [x, y], row: rows[*column as usize] });
    }

    let mut commands = Vec::new();
    // Chaussées : points de contrôle décalés, plus les nœuds des bretelles
    // (sur les sections droites).
    let d = CARRIAGEWAY_OFFSET_M;
    for (sign, extra) in [(1.0, &extra_east), (-1.0, &extra_west)] {
        let mut ways: Vec<Way> = centers
            .iter()
            .zip(&tangents)
            .map(|(p, t)| {
                let normal = (-t.1, t.0);
                way((p.0 + sign * d * normal.0, p.1 + sign * d * normal.1), (sign * t.0, sign * t.1))
            })
            .collect();
        // Pas de nœud au-dessus de l'avenue : le croisement doit tomber au
        // milieu d'un tronçon pour que l'autoroute passe par-dessus.
        ways.retain(|w| interchanges.iter().all(|i| (w.p.0 - i.center[0]).abs() > 1.0));
        ways.extend(extra.iter().map(|&(x, y)| way((x, y + sign * d), (sign, 0.0))));
        // Dans le sens de la marche : vers l'est au sud, vers l'ouest au nord.
        ways.sort_by(|a, b| (sign * a.p.0).total_cmp(&(sign * b.p.0)));
        ways.dedup_by(|a, b| (a.p.0 - b.p.0).abs() < 1.0);
        path(&ways, RoadSpec::HIGHWAY_ONE_WAY, &mut commands);
    }
    for (frame, stops, reach) in &avenues {
        avenue(&land, *frame, stops, *reach, &mut commands);
    }
    for ramp in &ramp_paths {
        path(ramp, RoadSpec::HIGHWAY_RAMP, &mut commands);
    }
    Some(Plan { commands, interchanges, rows })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashSet, VecDeque};

    use sim_core::{MapType, NodeId, RoadClass};

    /// Nœuds atteignables depuis `start` en respectant les sens uniques.
    fn reachable(world: &World, start: NodeId) -> HashSet<NodeId> {
        let roads = world.roads();
        let mut seen = HashSet::from([start]);
        let mut queue = VecDeque::from([start]);
        while let Some(node) = queue.pop_front() {
            for edge in roads.neighbors(node) {
                let Some(segment) = roads.segment(edge.segment) else { continue };
                let allowed = if edge.from == segment.a { segment.spec.forward_lanes > 0 } else { segment.spec.backward_lanes > 0 };
                if allowed && seen.insert(edge.to) {
                    queue.push_back(edge.to);
                }
            }
        }
        seen
    }

    fn edge_nodes(world: &World, west: bool) -> Vec<NodeId> {
        let size = f64::from(world.zoning().width() as i32 * world.config().tile_size_m);
        world.roads().nodes().filter(|(_, n)| if west { n.pos.x.to_f64() <= 1.0 } else { n.pos.x.to_f64() >= size - 1.0 }).map(|(id, _)| id).collect()
    }

    #[test]
    fn the_motorway_crosses_the_map_and_every_interchange_works() {
        for map in [MapType::Valley, MapType::Coast] {
            let mut world = crate::scene::bare_large_map(map, 1);
            let plan = plan(&world).expect("tracé");
            for command in &plan.commands {
                world.queue(command.clone());
            }
            let report = world.tick();
            let rejects: Vec<_> = report.rejects().collect();
            assert!(rejects.is_empty(), "{map:?} : commandes refusées {rejects:?}");
            assert_eq!(plan.interchanges.len(), 3, "{map:?} : un trèfle et deux losanges");
            let roads = world.roads();
            let ramps = roads.segments().filter(|(_, s)| s.spec == RoadSpec::HIGHWAY_RAMP).count();
            assert!(ramps >= 16, "{map:?} : {ramps} morceaux de bretelles");
            let (west, east) = (edge_nodes(&world, true), edge_nodes(&world, false));
            assert_eq!((west.len(), east.len()), (2, 2), "{map:?} : deux chaussées à chaque bord");
            // D'un bord à l'autre, dans les deux sens.
            let from_west: HashSet<NodeId> = west.iter().flat_map(|n| reachable(&world, *n)).collect();
            assert!(east.iter().any(|n| from_west.contains(n)), "{map:?} : ouest → est");
            let from_east: HashSet<NodeId> = east.iter().flat_map(|n| reachable(&world, *n)).collect();
            assert!(west.iter().any(|n| from_east.contains(n)), "{map:?} : est → ouest");
            // Chaque avenue d'échangeur : on en part vers l'est et l'ouest, on y arrive des deux.
            for interchange in &plan.interchanges {
                let [x, y] = interchange.center;
                let avenue_node = roads
                    .nodes()
                    .filter(|(id, n)| {
                        (n.pos.x.to_f64() - x).abs() < 1.0
                            && (n.pos.y.to_f64() - y).abs() < 160.0
                            && roads.neighbors(*id).iter().any(|e| roads.segment(e.segment).is_some_and(|s| s.spec.class == RoadClass::Avenue))
                    })
                    .map(|(id, _)| id)
                    .next()
                    .expect("avenue");
                let out = reachable(&world, avenue_node);
                for side in [&west, &east] {
                    assert!(side.iter().any(|n| out.contains(n)), "{map:?} {interchange:?} : sorties de carte depuis l'avenue");
                    assert!(side.iter().any(|n| reachable(&world, *n).contains(&avenue_node)), "{map:?} {interchange:?} : accès à l'avenue");
                }
            }
        }
    }

    #[test]
    fn the_plan_is_the_same_every_time() {
        let a = plan(&crate::scene::bare_large_map(MapType::Valley, 2)).expect("tracé");
        let b = plan(&crate::scene::bare_large_map(MapType::Valley, 2)).expect("tracé");
        assert_eq!(a.commands, b.commands);
        assert!(a.rows.windows(2).all(|w| w[0].abs_diff(w[1]) <= MAX_SHIFT_TILES as u32));
    }
}

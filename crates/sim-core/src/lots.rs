//! Parcelles alignées sur les routes.
//!
//! Le zonage reste peint sur la grille de tuiles, mais les bâtiments ne
//! poussent plus « une par tuile » : chaque côté de chaque route est découpé
//! en parcelles de [`LOT_FRONTAGE_M`] de façade sur [`LOT_ROWS`] rangs de
//! [`LOT_DEPTH_M`], orientées comme la route (y compris dans les courbes).
//! Une parcelle est rattachée à la tuile qui contient son centre : c'est
//! cette tuile qui porte zone, desserte, valeur foncière et bâtiment. Une
//! tuile porte au plus une parcelle.
//!
//! Les parcelles qui empiètent sur une route (la leur ou une voisine) ou
//! sur une parcelle déjà retenue sont écartées. L'ordre de construction
//! (segments par identifiant, puis abscisse, côté, rang) est déterministe.
//!
//! Tout est en virgule fixe : la couche se reconstruit à l'identique au
//! rechargement d'une partie.

use std::collections::HashMap;

use crate::fixed::Fixed;
use crate::ids::{SegmentId, TileId};
use crate::road::{Point, RoadClass, RoadNetwork};

/// Façade d'une parcelle (m, approximative : ajustée pour remplir le côté).
pub const LOT_FRONTAGE_M: i32 = 8;
/// Profondeur d'un rang de parcelles (m).
pub const LOT_DEPTH_M: i32 = 8;
/// Rangs de parcelles de chaque côté d'une route : un seul, en bord de
/// route. Un zonage plus profond agrandit la parcelle (jardin, bâtiment
/// plus profond), il ne crée pas de rang sans accès à la rue.
pub const LOT_ROWS: i32 = 1;
/// Recul aux bouts d'un segment qui aboutit à un carrefour (m) : l'angle
/// appartient au bras voisin.
const JUNCTION_MARGIN_M: i32 = 3;
/// Recul au bout d'une impasse (m).
const DEAD_END_MARGIN_M: i32 = 3;

/// Une parcelle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lot {
    /// Route qui la dessert.
    pub segment: SegmentId,
    /// Centre (m).
    pub center: Point,
    /// Direction unitaire vers la route (la façade).
    pub front: Point,
    /// Façade et profondeur (m).
    pub width: Fixed,
    pub depth: Fixed,
    /// Rang depuis la route (0 = en bord de route).
    pub row: u8,
    /// Rang le long de la rue, croissant vers la droite de qui regarde depuis
    /// la parcelle vers la route : `0, 1…` à gauche de la route, `-1, -2…` à
    /// sa droite (les deux côtés ne se confondent pas).
    pub slot: i32,
    /// Tuile porteuse.
    pub tile: TileId,
}

/// Toutes les parcelles, indexées par tuile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LotLayer {
    lots: Vec<Lot>,
    by_tile: HashMap<u32, u32>,
}

/// Échantillons d'un segment : points et abscisses curvilignes cumulées.
struct Sampled {
    points: Vec<Point>,
    arc: Vec<Fixed>,
}

impl Sampled {
    fn new(network: &RoadNetwork, id: SegmentId) -> Option<Self> {
        let seg = network.segment(id)?;
        let points = network.segment_polyline(id, seg.curve.suggested_steps().max(2))?;
        let mut arc = Vec::with_capacity(points.len());
        let mut s = Fixed::ZERO;
        for (i, p) in points.iter().enumerate() {
            if i > 0 {
                s += points[i - 1].distance(*p);
            }
            arc.push(s);
        }
        Some(Self { points, arc })
    }

    fn length(&self) -> Fixed {
        *self.arc.last().unwrap_or(&Fixed::ZERO)
    }

    /// Point et tangente unitaire à l'abscisse `s`.
    fn at(&self, s: Fixed) -> (Point, Point) {
        let n = self.points.len();
        let i = self.arc.partition_point(|a| *a < s).clamp(1, n - 1);
        let (a, b) = (self.points[i - 1], self.points[i]);
        let span = self.arc[i] - self.arc[i - 1];
        let t = if span.is_zero() { Fixed::ZERO } else { (s - self.arc[i - 1]).div(span).clamp01() };
        let len = a.distance(b);
        let dir = if len.is_zero() { Point::new(Fixed::ONE, Fixed::ZERO) } else { Point::new((b.x - a.x).div(len), (b.y - a.y).div(len)) };
        (a.lerp(b, t), dir)
    }
}

/// Distance d'un point à un segment de droite.
pub(crate) fn distance_to_chord(p: Point, a: Point, b: Point) -> Fixed {
    let (abx, aby) = (i128::from((b.x - a.x).raw()), i128::from((b.y - a.y).raw()));
    let (apx, apy) = (i128::from((p.x - a.x).raw()), i128::from((p.y - a.y).raw()));
    let len2 = abx * abx + aby * aby;
    let one = i128::from(crate::fixed::ONE_RAW);
    let t = if len2 == 0 { 0 } else { ((apx * abx + apy * aby) * one / len2).clamp(0, one) };
    let q = a.lerp(b, Fixed::from_raw(t as i64));
    q.distance(p)
}

/// Taille des cases de l'index spatial (m).
const BUCKET_M: i32 = 32;

fn bucket(p: Point) -> (i32, i32) {
    (p.x.floor_to_int().div_euclid(BUCKET_M), p.y.floor_to_int().div_euclid(BUCKET_M))
}

impl LotLayer {
    /// Découpe les côtés de toutes les routes (hors autoroutes et anneaux de
    /// rond-point) en parcelles, sur une carte de `width × height` tuiles.
    #[must_use]
    pub fn build(network: &RoadNetwork, width: u32, height: u32, tile_size_m: i32) -> Self {
        Self::build_with(network, &[], width, height, tile_size_m)
    }

    /// Comme [`Self::build`], les parcelles évitant aussi ces cordes
    /// (`a`, `b`, emprise) : les voies ferrées.
    #[must_use]
    pub fn build_with(network: &RoadNetwork, obstacles: &[(Point, Point, Fixed)], width: u32, height: u32, tile_size_m: i32) -> Self {
        let mut ids: Vec<SegmentId> = network.segments().map(|(id, _)| id).collect();
        ids.sort_by_key(|id| id.raw());
        // Degré des nœuds (carrefour ou impasse).
        let mut degree: HashMap<u32, u32> = HashMap::new();
        for (_, seg) in network.segments() {
            *degree.entry(seg.a.raw()).or_default() += 1;
            *degree.entry(seg.b.raw()).or_default() += 1;
        }
        // Index des cordes de toutes les routes, avec leur emprise.
        let sampled: HashMap<u32, Sampled> = ids.iter().filter_map(|id| Sampled::new(network, *id).map(|s| (id.raw(), s))).collect();
        let mut chords: Vec<(Point, Point, Fixed)> = Vec::new();
        let mut chord_buckets: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
        for id in &ids {
            let (Some(seg), Some(s)) = (network.segment(*id), sampled.get(&id.raw())) else { continue };
            let reach = seg.spec.reach_m();
            for w in s.points.windows(2) {
                let index = chords.len() as u32;
                chords.push((w[0], w[1], reach));
                let (b0, b1) = (bucket(w[0]), bucket(w[1]));
                for bx in b0.0.min(b1.0) - 1..=b0.0.max(b1.0) + 1 {
                    for by in b0.1.min(b1.1) - 1..=b0.1.max(b1.1) + 1 {
                        chord_buckets.entry((bx, by)).or_default().push(index);
                    }
                }
            }
        }
        for &(a, b, reach) in obstacles {
            let index = chords.len() as u32;
            chords.push((a, b, reach));
            let (b0, b1) = (bucket(a), bucket(b));
            for bx in b0.0.min(b1.0) - 1..=b0.0.max(b1.0) + 1 {
                for by in b0.1.min(b1.1) - 1..=b0.1.max(b1.1) + 1 {
                    chord_buckets.entry((bx, by)).or_default().push(index);
                }
            }
        }
        let clear_of_roads = |p: Point, margin: Fixed| {
            chord_buckets.get(&bucket(p)).is_none_or(|list| {
                list.iter().all(|&i| {
                    let (a, b, reach) = chords[i as usize];
                    let limit = reach + margin;
                    // Rejet rapide : la boîte de la corde est déjà assez loin
                    // (avec une marge qui couvre les arrondis du calcul exact,
                    // le résultat ne change pas).
                    let dx = (a.x.min(b.x) - p.x).max(p.x - a.x.max(b.x));
                    let dy = (a.y.min(b.y) - p.y).max(p.y - a.y.max(b.y));
                    if dx.max(dy) >= limit + Fixed::from_ratio(1, 16) {
                        return true;
                    }
                    distance_to_chord(p, a, b) >= limit
                })
            })
        };

        let mut layer = Self::default();
        let mut taken: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
        let (frontage, depth) = (Fixed::from_int(LOT_FRONTAGE_M), Fixed::from_int(LOT_DEPTH_M));
        let half = Fixed::HALF;
        let map_w = Fixed::from_int(width as i32 * tile_size_m);
        let map_h = Fixed::from_int(height as i32 * tile_size_m);
        for id in &ids {
            let Some(seg) = network.segment(*id) else { continue };
            if seg.spec.class == RoadClass::Highway || network.is_ring_segment(*id) {
                continue;
            }
            let Some(sampled) = sampled.get(&id.raw()) else { continue };
            let margin = |node: crate::ids::NodeId| {
                Fixed::from_int(if degree.get(&node.raw()).copied().unwrap_or(0) >= 2 { JUNCTION_MARGIN_M } else { DEAD_END_MARGIN_M })
            };
            let (m0, m1) = (margin(seg.a), margin(seg.b));
            let usable = sampled.length() - m0 - m1;
            let slots = usable.div(frontage).floor_to_int();
            if slots < 1 {
                continue;
            }
            let width_m = usable.div(Fixed::from_int(slots));
            let reach = seg.spec.reach_m();
            for k in 0..slots {
                let s = m0 + width_m.mul(Fixed::from_int(k) + half);
                let (p, dir) = sampled.at(s);
                // Normale à gauche (+) et à droite (−) du sens de la route.
                let normal = Point::new(-dir.y, dir.x);
                for side in [Fixed::ONE, -Fixed::ONE] {
                    for row in 0..LOT_ROWS {
                        // Au ras du trottoir : les façades le bordent.
                        let offset = reach + Fixed::from_ratio(1, 20) + depth.mul(Fixed::from_int(row) + half);
                        let n = Point::new(normal.x.mul(side), normal.y.mul(side));
                        let center = Point::new(p.x + n.x.mul(offset), p.y + n.y.mul(offset));
                        if center.x < Fixed::ZERO || center.y < Fixed::ZERO || center.x >= map_w || center.y >= map_h {
                            continue;
                        }
                        let tx = center.x.floor_to_int() / tile_size_m;
                        let ty = center.y.floor_to_int() / tile_size_m;
                        let tile = TileId::new(ty as u32 * width + tx as u32);
                        if layer.by_tile.contains_key(&tile.raw()) {
                            continue;
                        }
                        // Coins de la parcelle hors de toute emprise routière.
                        let (hw, hd) = (width_m.mul(half), depth.mul(half));
                        let right = Point::new(-n.y, n.x);
                        let corners = [(hw, hd), (-hw, hd), (hw, -hd), (-hw, -hd)]
                            .map(|(r, f)| Point::new(center.x + right.x.mul(r) + n.x.mul(f), center.y + right.y.mul(r) + n.y.mul(f)));
                        if !corners.iter().all(|c| clear_of_roads(*c, Fixed::from_ratio(-1, 4))) {
                            continue;
                        }
                        // Pas de chevauchement avec une parcelle retenue.
                        let min_gap = width_m.min(depth).mul(Fixed::from_permille(880));
                        let key = bucket(center);
                        let clash = (key.0 - 1..=key.0 + 1).any(|bx| {
                            (key.1 - 1..=key.1 + 1).any(|by| {
                                taken.get(&(bx, by)).is_some_and(|list| list.iter().any(|&j| layer.lots[j as usize].center.distance(center) < min_gap))
                            })
                        });
                        if clash {
                            continue;
                        }
                        let index = layer.lots.len() as u32;
                        layer.lots.push(Lot {
                            segment: *id,
                            center,
                            front: Point::new(-n.x, -n.y),
                            width: width_m,
                            depth,
                            row: row as u8,
                            slot: if side > Fixed::ZERO { k } else { -1 - k },
                            tile,
                        });
                        layer.by_tile.insert(tile.raw(), index);
                        taken.entry(key).or_default().push(index);
                    }
                }
            }
        }
        layer
    }

    /// Parcelle portée par une tuile.
    #[must_use]
    pub fn at(&self, tile: TileId) -> Option<&Lot> {
        self.by_tile.get(&tile.raw()).map(|&i| &self.lots[i as usize])
    }

    pub fn iter(&self) -> impl Iterator<Item = &Lot> + '_ {
        self.lots.iter()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.lots.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lots.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::road::{RoadNetwork, RoadSpec};

    fn curved_network() -> RoadNetwork {
        let mut net = RoadNetwork::new();
        let a = net.add_node(Point::new(Fixed::from_int(60), Fixed::from_int(300)));
        let b = net.add_node(Point::new(Fixed::from_int(700), Fixed::from_int(300)));
        net.set_node_handle(a, Point::new(Fixed::from_int(200), Fixed::from_int(-260))).unwrap();
        net.set_node_handle(b, Point::new(Fixed::from_int(200), Fixed::from_int(260))).unwrap();
        net.connect(a, b, RoadSpec::TWO_WAY).unwrap();
        net
    }

    #[test]
    fn lots_line_up_along_a_curved_road_without_overlap() {
        let net = curved_network();
        let layer = LotLayer::build(&net, 100, 100, 8);
        assert!(layer.len() > 60, "{} parcelles", layer.len());
        assert_eq!(layer, LotLayer::build(&net, 100, 100, 8), "déterministe");
        let reach = RoadSpec::TWO_WAY.reach_m();
        let mut tiles = std::collections::HashSet::new();
        let lots: Vec<&Lot> = layer.iter().collect();
        for (i, lot) in lots.iter().enumerate() {
            assert!(tiles.insert(lot.tile), "une parcelle par tuile");
            // Façade vers la route : le rang 0 est juste derrière le trottoir.
            if lot.row == 0 {
                let front = Point::new(lot.center.x + lot.front.x.mul(Fixed::from_int(4)), lot.center.y + lot.front.y.mul(Fixed::from_int(4)));
                let mut pts = Vec::new();
                net.segments().next().unwrap().1.curve.sample_into(256, &mut pts);
                let d = pts.iter().map(|p| p.distance(front)).min().unwrap();
                assert!(d >= reach - Fixed::from_int(1) && d <= reach + Fixed::from_int(2), "façade à {} m de l'axe", d.to_f32());
            }
            for other in &lots[i + 1..] {
                assert!(lot.center.distance(other.center) >= Fixed::from_int(6), "parcelles qui se chevauchent");
            }
        }
    }
}

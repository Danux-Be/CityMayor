//! Voies ferrées, lot T4 (règles 18 et plus ; étude :
//! `docs/CS2_TRANSPORTS.md`).
//!
//! - **Réseau** : un graphe à part des routes (nœuds, tronçons en courbes
//!   de Bézier), chaque tronçon étant une **double voie** (un sens par
//!   voie), au sol ou en **viaduc**. Deux tronçons au même niveau qui se
//!   croisent sont coupés et partagent un nœud (aiguillage ou croisement) ;
//!   à des niveaux différents, ils s'ignorent.
//! - **Aiguillages** : un train passe d'un tronçon à l'autre à un nœud si
//!   la voie ne tourne pas trop ([`MAX_TURN_COS`]) ; il ne fait demi-tour
//!   qu'en gare.
//! - **Passages à niveau** : une voie au sol qui croise une route (hors
//!   autoroute, toujours dénivelée) ; les voitures y attendent les trains.
//! - **Gares** : une gare de train pose sa voie à quai, qui traverse son
//!   emprise et dépasse de chaque côté ([`STATION_STUB_M`]) ; on s'y
//!   raccorde par les bouts.
//! - **Sorties** : un bout de voie au bord de la carte continue hors de la
//!   ville. Les **trains de l'extérieur** d'une gare y vont et en
//!   reviennent, comme les cars d'une gare routière.
//!
//! - **Métro** (lot T5, règles 19) : un second réseau du même genre
//!   (`World::metro`), dont les tronçons peuvent aussi être **souterrains**
//!   ([`TrackLevel::Underground`]). Un nœud peut joindre des niveaux
//!   différents : c'est une rampe (le tunnel remonte vers la surface).
//!
//! Tout est en entiers et en virgule fixe, dans l'ordre des identifiants.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::fixed::{FRAC_BITS, Fixed};
use crate::ids::SegmentId;
use crate::road::{Point, RoadClass, RoadNetwork};
use crate::spline::BezierCubic;

/// Demi-emprise d'une double voie, ballast compris (m).
pub const TRACK_REACH_M: i32 = 6;
/// Entraxe des deux voies d'un tronçon (m).
pub const TRACK_SPACING_M: f32 = 4.5;
/// Entraxe des deux voies à quai, dans une gare (m).
pub const STATION_SPACING_M: f32 = 8.5;
/// Pose d'une voie au sol, d'un viaduc (centimes par mètre : 60 $, 200 $).
pub const TRACK_CENTS_PER_M: i64 = 6_000;
pub const VIADUCT_CENTS_PER_M: i64 = 20_000;
/// Entretien mensuel par km (centimes : 500 $ au sol, 1 500 $ en viaduc).
pub const TRACK_UPKEEP_CENTS_PER_KM: i64 = 50_000;
pub const VIADUCT_UPKEEP_CENTS_PER_KM: i64 = 150_000;
/// Hauteur du rail sur un viaduc (m, pour le rendu).
pub const VIADUCT_HEIGHT_M: f32 = 9.0;
/// Voie à quai d'une gare : distance à la façade, et longueur qui dépasse
/// de chaque côté de l'emprise (m).
pub const STATION_TRACK_DEPTH_M: i32 = 31;
pub const STATION_STUB_M: i32 = 14;
/// Rayon de clic : accroche à un bout de voie, à une voie (m).
pub const SNAP_M: i32 = 12;
/// Tronçon le plus court posé (m).
pub const MIN_TRACK_M: i32 = 16;
/// Un train change de tronçon si le cosinus de l'angle entre les deux voies
/// est au moins celui-ci (≈ 50°).
pub const MAX_TURN_COS: Fixed = Fixed::from_ratio(64, 100);
/// Trains de ville logés par une gare, places d'un train (4 voitures).
pub const TRAINS_PER_STATION: u32 = 4;
pub const TRAIN_SEATS: u32 = 400;
/// Vitesse d'un train de ville (km/h) et arrêt en gare (ms).
pub const TRAIN_KPH: u64 = 100;
pub const TRAIN_DWELL_MS: u64 = 45_000;
/// Entretien mensuel d'un train de ville en service (centimes : 3 000 $).
pub const TRAIN_UPKEEP_CENTS: i64 = 300_000;
/// Trains de l'extérieur : rames par gare, places (6 voitures), vitesse.
pub const INTERCITY_TRAINS: u32 = 3;
pub const INTERCITY_SEATS: u32 = 600;
const INTERCITY_KPH: u64 = 120;
/// Départs par heure d'une gare neuve, et au plus.
pub const DEFAULT_TRAIN_DEPARTURES: u8 = 1;
pub const MAX_TRAIN_DEPARTURES: u8 = 6;
/// Billet (centimes) : par défaut, au plus, pas de réglage.
pub const DEFAULT_TRAIN_FARE_CENTS: u16 = 3_000;
pub const MAX_TRAIN_FARE_CENTS: u16 = 10_000;
pub const TRAIN_FARE_STEP_CENTS: u16 = 500;
/// Entretien mensuel d'une rame de l'extérieur en service (centimes).
pub const INTERCITY_UPKEEP_CENTS: i64 = 500_000;
/// Pause au bout de la ligne, avant le retour (ms).
const LAYOVER_MS: u64 = 1_200_000;
/// Habitants qui partent en train chaque jour (‰), au prix par défaut.
const OUTBOUND_PERMILLE: u64 = 8;
/// Visiteurs par jour (‰ des habitants, ‰ des emplois de commerce).
const VISITORS_PER_RESIDENT_PERMILLE: u64 = 4;
const VISITORS_PER_SHOP_JOB_PERMILLE: u64 = 25;
/// Le billet pèse : −100 % de voyageurs pour 60 $ de plus que le prix par
/// défaut (+50 % au plus s'il est moins cher).
const FARE_SPAN_CENTS: i64 = 6_000;

/// Pose ou retrait de voie refusés.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RailError {
    /// Règles d'avant le train.
    Unavailable,
    /// Hors de la carte ou du territoire.
    NotOwned,
    /// Un service est sur le tracé.
    ServiceInTheWay,
    /// Une voie au sol ne croise pas une autoroute (viaduc).
    Highway,
    /// Trop court.
    TooShort,
    InsufficientFunds,
    /// Une voie de métro au sol ne croise pas de route (tunnel ou viaduc).
    Road,
    /// Pas de voie à portée (retrait).
    NoTrack,
    /// La voie à quai d'une gare ne se retire qu'avec la gare.
    StationTrack,
}

impl RailError {
    pub const ALL: [Self; 9] = [
        Self::Unavailable,
        Self::NotOwned,
        Self::ServiceInTheWay,
        Self::Highway,
        Self::Road,
        Self::TooShort,
        Self::InsufficientFunds,
        Self::NoTrack,
        Self::StationTrack,
    ];

    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::Unavailable => "error-rail-unavailable",
            Self::NotOwned => "error-land-not-owned",
            Self::ServiceInTheWay => "error-rail-service",
            Self::Highway => "error-rail-highway",
            Self::Road => "error-metro-road",
            Self::TooShort => "error-rail-too-short",
            Self::InsufficientFunds => "error-insufficient-funds",
            Self::NoTrack => "error-rail-no-track",
            Self::StationTrack => "error-rail-station-track",
        }
    }

    /// Clé du message pour le métro (règles et quais propres au métro).
    #[must_use]
    pub const fn metro_message_key(self) -> &'static str {
        match self {
            Self::Unavailable => "error-metro-unavailable",
            Self::StationTrack => "error-metro-station-track",
            other => other.message_key(),
        }
    }
}

/// Niveau d'un tronçon.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TrackLevel {
    Ground,
    Elevated,
    /// En tunnel (métro, règles 19 et plus).
    Underground,
}

impl TrackLevel {
    pub const ALL: [Self; 3] = [Self::Ground, Self::Elevated, Self::Underground];

    /// Code du journal.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Ground => 0,
            Self::Elevated => 1,
            Self::Underground => 2,
        }
    }

    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Ground),
            1 => Some(Self::Elevated),
            2 => Some(Self::Underground),
            _ => None,
        }
    }

    #[must_use]
    pub const fn of(elevated: bool) -> Self {
        if elevated { Self::Elevated } else { Self::Ground }
    }
}

/// Un nœud du réseau ferré.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RailNode {
    pub pos: Point,
}

/// Un tronçon de double voie.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RailSegment {
    pub a: u32,
    pub b: u32,
    pub curve: BezierCubic,
    pub length_m: Fixed,
    /// En viaduc (sinon au sol, ou en tunnel si `underground`).
    pub elevated: bool,
    /// En tunnel (métro).
    pub underground: bool,
    /// Voie à quai de la gare (identifiant du service).
    pub station: Option<u32>,
}

impl RailSegment {
    #[must_use]
    pub const fn level(&self) -> TrackLevel {
        if self.underground { TrackLevel::Underground } else { TrackLevel::of(self.elevated) }
    }
}

/// Un passage à niveau : une voie au sol croise une route.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LevelCrossing {
    pub rail: u32,
    pub road: SegmentId,
    /// Paramètres sur la voie et sur la route.
    pub rail_t: Fixed,
    pub road_t: Fixed,
    pub at: Point,
}

/// Le réseau ferré.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RailNetwork {
    nodes: Vec<RailNode>,
    segments: Vec<Option<RailSegment>>,
    /// Par nœud : (tronçon, le nœud en est-il le bout `a` ?).
    adjacency: Vec<Vec<(u32, bool)>>,
    /// Change à chaque modification.
    revision: u32,
}

/// Vecteur unitaire (nul si `v` l'est).
fn unit(v: Point) -> Point {
    let l = v.distance(Point::default());
    if l.is_zero() { Point::default() } else { Point::new(v.x.div(l), v.y.div(l)) }
}

impl RailNetwork {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn node(&self, id: u32) -> Option<&RailNode> {
        self.nodes.get(id as usize)
    }

    #[must_use]
    pub fn segment(&self, id: u32) -> Option<&RailSegment> {
        self.segments.get(id as usize).and_then(Option::as_ref)
    }

    /// Tronçons vivants, dans l'ordre des identifiants.
    pub fn segments(&self) -> impl Iterator<Item = (u32, &RailSegment)> + '_ {
        self.segments.iter().enumerate().filter_map(|(i, s)| s.as_ref().map(|s| (i as u32, s)))
    }

    #[must_use]
    pub fn segment_slots(&self) -> usize {
        self.segments.len()
    }

    #[must_use]
    pub const fn revision(&self) -> u32 {
        self.revision
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.segments().next().is_none()
    }

    /// Tronçons qui touchent le nœud `node` : (tronçon, `node` est son bout
    /// `a` ?).
    #[must_use]
    pub fn neighbors(&self, node: u32) -> &[(u32, bool)] {
        self.adjacency.get(node as usize).map_or(&[], Vec::as_slice)
    }

    pub fn add_node(&mut self, pos: Point) -> u32 {
        self.nodes.push(RailNode { pos });
        self.adjacency.push(Vec::new());
        self.revision = self.revision.wrapping_add(1);
        (self.nodes.len() - 1) as u32
    }

    /// Relie deux nœuds par `curve` (ses bouts sont ramenés sur les nœuds).
    pub fn connect(&mut self, a: u32, b: u32, curve: BezierCubic, elevated: bool, station: Option<u32>) -> u32 {
        self.connect_at(a, b, curve, TrackLevel::of(elevated), station)
    }

    /// Comme [`Self::connect`], à un niveau quelconque.
    pub fn connect_at(&mut self, a: u32, b: u32, curve: BezierCubic, level: TrackLevel, station: Option<u32>) -> u32 {
        let (elevated, underground) = (level == TrackLevel::Elevated, level == TrackLevel::Underground);
        let (pa, pb) = (self.nodes[a as usize].pos, self.nodes[b as usize].pos);
        let (d0, d1) = (Point::new(pa.x - curve.p0.x, pa.y - curve.p0.y), Point::new(pb.x - curve.p1.x, pb.y - curve.p1.y));
        let curve = BezierCubic { p0: pa, c0: Point::new(curve.c0.x + d0.x, curve.c0.y + d0.y), c1: Point::new(curve.c1.x + d1.x, curve.c1.y + d1.y), p1: pb };
        let id = self.segments.len() as u32;
        self.segments.push(Some(RailSegment { a, b, curve, length_m: curve.length(), elevated, underground, station }));
        self.adjacency[a as usize].push((id, true));
        self.adjacency[b as usize].push((id, false));
        self.revision = self.revision.wrapping_add(1);
        id
    }

    /// Retire un tronçon.
    pub fn remove(&mut self, id: u32) -> Option<RailSegment> {
        let seg = self.segments.get_mut(id as usize)?.take()?;
        for node in [seg.a, seg.b] {
            self.adjacency[node as usize].retain(|(s, _)| *s != id);
        }
        self.revision = self.revision.wrapping_add(1);
        Some(seg)
    }

    /// Coupe un tronçon au paramètre `t` : nouveau nœud au point de coupe.
    pub fn split(&mut self, id: u32, t: Fixed) -> Option<u32> {
        let seg = *self.segment(id)?;
        let t = t.clamp(Fixed::from_ratio(1, 100), Fixed::from_ratio(99, 100));
        let (head, tail) = seg.curve.split(t);
        self.remove(id);
        let node = self.add_node(head.p1);
        self.connect_at(seg.a, node, head, seg.level(), seg.station);
        self.connect_at(node, seg.b, tail, seg.level(), seg.station);
        Some(node)
    }

    /// Nœud à moins de `max` de `p` (le plus proche), parmi ceux qui ont une
    /// voie et que `keep` retient.
    #[must_use]
    pub fn nearest_node(&self, p: Point, max: Fixed, keep: impl Fn(u32) -> bool) -> Option<u32> {
        let mut best: Option<(u32, Fixed)> = None;
        for (i, node) in self.nodes.iter().enumerate() {
            let i = i as u32;
            if self.neighbors(i).is_empty() || !keep(i) {
                continue;
            }
            let d = node.pos.distance(p);
            if d <= max && best.is_none_or(|(_, bd)| d < bd) {
                best = Some((i, d));
            }
        }
        best.map(|(i, _)| i)
    }

    /// Point de voie le plus proche de `p` à moins de `max` : `(tronçon,
    /// paramètre, distance)`, parmi ceux que `keep` retient.
    #[must_use]
    pub fn nearest(&self, p: Point, max: Fixed, keep: impl Fn(&RailSegment) -> bool) -> Option<(u32, Fixed, Fixed)> {
        let mut best: Option<(u32, Fixed, Fixed)> = None;
        let mut samples = Vec::new();
        for (id, seg) in self.segments() {
            if !keep(seg) {
                continue;
            }
            let steps = seg.curve.suggested_steps().max(1);
            seg.curve.sample_into(steps, &mut samples);
            for (k, w) in samples.windows(2).enumerate() {
                let (along, q) = crate::road::project(p, w[0], w[1]);
                let d = q.distance(p);
                if d <= max && best.is_none_or(|(_, _, bd)| d < bd) {
                    let t = Fixed::from_raw((i64::from(k as u32) * crate::fixed::ONE_RAW + along.raw()) / i64::from(steps));
                    best = Some((id, t, d));
                }
            }
        }
        best
    }

    /// Croisements de `curve` avec les voies du même niveau (hors tronçons
    /// qui touchent `ignore`) : `(tronçon, paramètre sur lui, paramètre sur
    /// la courbe)`.
    #[must_use]
    pub fn crossings(&self, curve: BezierCubic, level: TrackLevel, ignore: &[u32]) -> Vec<(u32, Fixed, Fixed)> {
        let steps_new = curve.suggested_steps().max(1);
        let mut new_pts = Vec::new();
        curve.sample_into(steps_new, &mut new_pts);
        let mut out = Vec::new();
        let mut samples = Vec::new();
        for (id, seg) in self.segments() {
            if seg.level() != level || ignore.contains(&seg.a) || ignore.contains(&seg.b) {
                continue;
            }
            let steps = seg.curve.suggested_steps().max(1);
            seg.curve.sample_into(steps, &mut samples);
            'chords: for (k, w) in samples.windows(2).enumerate() {
                for (j, v) in new_pts.windows(2).enumerate() {
                    if let Some((ts, tn)) = crate::road::chord_intersection(w[0], w[1], v[0], v[1]) {
                        let t_seg = Fixed::from_raw((i64::from(k as u32) * crate::fixed::ONE_RAW + ts.raw()) / i64::from(steps));
                        let t_new = Fixed::from_raw((i64::from(j as u32) * crate::fixed::ONE_RAW + tn.raw()) / i64::from(steps_new));
                        out.push((id, t_seg, t_new));
                        break 'chords;
                    }
                }
            }
        }
        out
    }

    /// Longueur de voie (m) : au sol, en viaduc (hors tunnels :
    /// [`Self::tunnel_m`]). Les voies à quai des gares n'y sont pas
    /// (comptées avec la gare).
    #[must_use]
    pub fn track_m(&self) -> (Fixed, Fixed) {
        self.segments()
            .filter(|(_, s)| s.station.is_none() && !s.underground)
            .fold((Fixed::ZERO, Fixed::ZERO), |(g, v), (_, s)| if s.elevated { (g, v + s.length_m) } else { (g + s.length_m, v) })
    }

    /// Longueur de tunnel (m), quais des stations exclus.
    #[must_use]
    pub fn tunnel_m(&self) -> Fixed {
        self.segments().filter(|(_, s)| s.station.is_none() && s.underground).fold(Fixed::ZERO, |a, (_, s)| a + s.length_m)
    }

    /// Entretien mensuel des voies (centimes).
    #[must_use]
    pub fn upkeep_cents(&self) -> i64 {
        let (ground, viaduct) = self.track_m();
        let km = |m: Fixed, cents: i64| i64::from(m.floor_to_int().max(0)) * cents / 1_000;
        km(ground, TRACK_UPKEEP_CENTS_PER_KM) + km(viaduct, VIADUCT_UPKEEP_CENTS_PER_KM)
    }

    /// Voie à quai de la gare `station`.
    #[must_use]
    pub fn station_track(&self, station: u32) -> Option<u32> {
        self.segments().find(|(_, s)| s.station == Some(station)).map(|(id, _)| id)
    }

    /// Sorties : bouts de voie (un seul tronçon) au bord de la carte (`size`
    /// en m). Dans l'ordre des nœuds.
    #[must_use]
    pub fn exits(&self, size: (Fixed, Fixed)) -> Vec<u32> {
        (0..self.nodes.len() as u32).filter(|n| self.neighbors(*n).len() == 1 && crate::transmission::on_edge(self.nodes[*n as usize].pos, size)).collect()
    }

    /// Passages à niveau avec les routes (hors autoroutes et viaducs), dans
    /// l'ordre des tronçons de voie puis des routes.
    #[must_use]
    pub fn level_crossings(&self, roads: &RoadNetwork) -> Vec<LevelCrossing> {
        let mut out = Vec::new();
        let (mut rail_pts, mut road_pts) = (Vec::new(), Vec::new());
        for (id, seg) in self.segments().filter(|(_, s)| !s.elevated && !s.underground) {
            let steps = seg.curve.suggested_steps().max(1);
            seg.curve.sample_into(steps, &mut rail_pts);
            // Rejet rapide : les courbes restent dans les boîtes de leurs
            // points de contrôle ; des boîtes disjointes (marge pour les
            // arrondis) ne se croisent pas.
            let eps = Fixed::from_ratio(1, 16);
            let (ax0, ay0, ax1, ay1) = seg.curve.control_bounds();
            for (road, r) in roads.segments() {
                if r.spec.class == RoadClass::Highway {
                    continue;
                }
                let (bx0, by0, bx1, by1) = r.curve.control_bounds();
                if bx0 > ax1 + eps || ax0 > bx1 + eps || by0 > ay1 + eps || ay0 > by1 + eps {
                    continue;
                }
                let road_steps = r.curve.suggested_steps().max(1);
                r.curve.sample_into(road_steps, &mut road_pts);
                'chords: for (k, w) in rail_pts.windows(2).enumerate() {
                    for (j, v) in road_pts.windows(2).enumerate() {
                        if let Some((ts, tn)) = crate::road::chord_intersection(w[0], w[1], v[0], v[1]) {
                            let rail_t = Fixed::from_raw((i64::from(k as u32) * crate::fixed::ONE_RAW + ts.raw()) / i64::from(steps));
                            let road_t = Fixed::from_raw((i64::from(j as u32) * crate::fixed::ONE_RAW + tn.raw()) / i64::from(road_steps));
                            out.push(LevelCrossing { rail: id, road, rail_t, road_t, at: seg.curve.eval(rail_t) });
                            break 'chords;
                        }
                    }
                }
            }
        }
        out
    }

    /// Direction de marche (unitaire) d'un tronçon parcouru dans le sens
    /// `forward`, à son entrée (`end` faux) ou à sa sortie.
    fn heading(&self, seg: u32, forward: bool, end: bool) -> Point {
        let Some(s) = self.segment(seg) else { return Point::default() };
        let c = s.curve;
        // Tangente au bout : vers le premier point de contrôle distinct (la
        // dérivée est nulle au bout d'une courbe droite).
        let toward = |from: Point, pts: [Point; 3]| pts.into_iter().find(|p| *p != from).map_or(Point::default(), |p| Point::new(p.x - from.x, p.y - from.y));
        let d = unit(if forward == end {
            let v = toward(c.p1, [c.c1, c.c0, c.p0]);
            Point::new(-v.x, -v.y)
        } else {
            toward(c.p0, [c.c0, c.c1, c.p1])
        });
        if forward { d } else { Point::new(-d.x, -d.y) }
    }

    /// Nœud de sortie d'un tronçon parcouru dans le sens `forward`.
    pub fn end_node(&self, seg: u32, forward: bool) -> Option<u32> {
        self.segment(seg).map(|s| if forward { s.b } else { s.a })
    }

    /// Plus court chemin (en temps, à `kph`) d'un tronçon orienté à un
    /// autre, sans demi-tour et par des aiguillages qui ne tournent pas
    /// trop : tronçons parcourus, `from` et `to` compris. Dijkstra en
    /// entiers ; à coût égal, le plus petit état d'abord.
    #[must_use]
    pub fn shortest(&self, from: (u32, bool), to: impl Fn((u32, bool)) -> bool, kph: u64) -> Option<(Vec<(u32, bool)>, u64)> {
        let slots = self.segments.len();
        let state = |(s, f): (u32, bool)| s as usize * 2 + usize::from(f);
        let mut dist = vec![u64::MAX; slots * 2];
        let mut came = vec![u32::MAX; slots * 2];
        let mut open: BinaryHeap<Reverse<(u64, u32)>> = BinaryHeap::new();
        self.segment(from.0)?;
        dist[state(from)] = 0;
        open.push(Reverse((0, state(from) as u32)));
        let mut expanded = 0u32;
        while let Some(Reverse((g, k))) = open.pop() {
            let k = k as usize;
            if g > dist[k] {
                continue;
            }
            let at = ((k / 2) as u32, k % 2 == 1);
            if to(at) {
                let mut path = vec![at];
                let mut j = k;
                while came[j] != u32::MAX {
                    j = came[j] as usize;
                    path.push(((j / 2) as u32, j % 2 == 1));
                    if path.len() > slots * 2 {
                        return None;
                    }
                }
                path.reverse();
                return Some((path, g));
            }
            expanded += 1;
            if expanded > 200_000 {
                return None;
            }
            let Some(node) = self.end_node(at.0, at.1) else { continue };
            let out = self.heading(at.0, at.1, true);
            for &(seg, is_a) in self.neighbors(node) {
                if seg == at.0 {
                    continue;
                }
                let next = (seg, is_a);
                let dir = self.heading(seg, is_a, false);
                if out.x.mul(dir.x) + out.y.mul(dir.y) < MAX_TURN_COS {
                    continue;
                }
                let cost = g + self.ms(seg, kph);
                let n = state(next);
                if cost < dist[n] {
                    dist[n] = cost;
                    came[n] = k as u32;
                    open.push(Reverse((cost, n as u32)));
                }
            }
        }
        None
    }

    /// Temps de parcours d'un tronçon entier (ms) à `kph`.
    #[must_use]
    pub fn ms(&self, seg: u32, kph: u64) -> u64 {
        self.segment(seg).map_or(u64::MAX / 4, |s| meters_ms(s.length_m, kph))
    }
}

/// Temps pour parcourir `meters` à `kph` (ms).
#[must_use]
pub fn meters_ms(meters: Fixed, kph: u64) -> u64 {
    let millimeters = (meters.raw().max(0) as u64 * 1000) >> FRAC_BITS;
    millimeters * 36 / (10 * kph.max(1))
}

// ------------------------------------------------------- trains de l'extérieur

/// Réglages des trains de l'extérieur d'une gare.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrainSettings {
    /// Identifiant du service (gare de train).
    pub station: u32,
    /// Départs par heure (0 : pas de trains).
    pub departures: u8,
    pub fare_cents: u16,
}

impl TrainSettings {
    /// Réglages d'une gare jamais réglée.
    #[must_use]
    pub const fn default_for(station: u32) -> Self {
        Self { station, departures: DEFAULT_TRAIN_DEPARTURES, fare_cents: DEFAULT_TRAIN_FARE_CENTS }
    }
}

/// Pourquoi les trains de l'extérieur d'une gare ne roulent pas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntercityState {
    Running,
    /// Zéro départ demandé.
    Off,
    /// Aucune voie de la gare vers le bord de la carte.
    NoExit,
}

impl IntercityState {
    pub const ALL: [Self; 3] = [Self::Running, Self::Off, Self::NoExit];

    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::Running => "intercity-state-running",
            Self::Off => "intercity-state-off",
            Self::NoExit => "intercity-state-no-exit",
        }
    }
}

/// Ce que font les trains de l'extérieur d'une gare.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IntercityStatus {
    pub station: u32,
    pub state: IntercityState,
    /// De la gare à la sortie (tronçons, sens `a → b` ?), quai compris.
    pub route: Vec<(u32, bool)>,
    /// Trajet de la gare à la sortie (ms, m).
    pub one_way_ms: u64,
    pub length_m: Fixed,
    /// Départs par heure assurés, rames en service, places par jour.
    pub departures: u32,
    pub trains: u32,
    pub seats_per_day: u32,
}

/// Voyageurs d'une gare par jour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TrainFlow {
    pub station: u32,
    pub outbound: u32,
    pub visitors: u32,
}

/// Trains de l'extérieur de la ville.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Intercity {
    settings: Vec<TrainSettings>,
    status: Vec<IntercityStatus>,
    /// Réseau et gares du dernier calcul (`None` : à refaire).
    key: Option<(u32, Vec<u32>)>,
}

impl Intercity {
    /// Réglages d'une gare (ceux par défaut si elle n'a jamais été réglée).
    #[must_use]
    pub fn settings(&self, station: u32) -> TrainSettings {
        self.settings.iter().find(|s| s.station == station).copied().unwrap_or(TrainSettings::default_for(station))
    }

    /// Change les réglages d'une gare (bornés).
    pub fn set(&mut self, settings: TrainSettings) {
        let s = TrainSettings {
            station: settings.station,
            departures: settings.departures.min(MAX_TRAIN_DEPARTURES),
            fare_cents: settings.fare_cents.min(MAX_TRAIN_FARE_CENTS),
        };
        match self.settings.iter_mut().find(|o| o.station == s.station) {
            Some(o) => *o = s,
            None => self.settings.push(s),
        }
        self.key = None;
    }

    #[must_use]
    pub fn status(&self) -> &[IntercityStatus] {
        &self.status
    }

    #[must_use]
    pub fn status_of(&self, station: u32) -> Option<&IntercityStatus> {
        self.status.iter().find(|s| s.station == station)
    }

    /// Rames en service, toutes gares confondues.
    #[must_use]
    pub fn running(&self) -> u32 {
        self.status.iter().map(|s| s.trains).sum()
    }

    #[must_use]
    pub fn upkeep_cents(&self) -> i64 {
        i64::from(self.running()) * INTERCITY_UPKEEP_CENTS
    }

    /// Trace les trains de chaque gare (`stations` : identifiants, dans
    /// l'ordre des services) jusqu'à la sortie la plus proche.
    pub fn refresh(&mut self, rails: &RailNetwork, stations: &[u32], size: (Fixed, Fixed)) {
        let key = (rails.revision(), stations.to_vec());
        if self.key.as_ref() == Some(&key) {
            return;
        }
        self.key = Some(key);
        let exits = rails.exits(size);
        self.status = stations
            .iter()
            .map(|&station| {
                let settings = self.settings(station);
                let mut status = IntercityStatus {
                    station,
                    state: IntercityState::NoExit,
                    route: Vec::new(),
                    one_way_ms: 0,
                    length_m: Fixed::ZERO,
                    departures: 0,
                    trains: 0,
                    seats_per_day: 0,
                };
                let Some(track) = rails.station_track(station) else { return status };
                let found = [false, true]
                    .into_iter()
                    .filter_map(|f| rails.shortest((track, f), |(s, d)| rails.end_node(s, d).is_some_and(|n| exits.contains(&n)), INTERCITY_KPH))
                    .min_by_key(|(p, ms)| (*ms, p.len()));
                let Some((route, ms)) = found else { return status };
                status.length_m = route.iter().map(|(s, _)| rails.segment(*s).map_or(Fixed::ZERO, |g| g.length_m)).fold(Fixed::ZERO, |a, b| a + b);
                (status.route, status.one_way_ms) = (route, ms);
                if settings.departures == 0 {
                    status.state = IntercityState::Off;
                    return status;
                }
                status.state = IntercityState::Running;
                let round = 2 * (ms + LAYOVER_MS);
                let most = u64::from(INTERCITY_TRAINS) * 3_600_000 / round.max(1);
                let departures = u64::from(settings.departures).min(most.max(1));
                status.departures = departures as u32;
                status.trains = (departures * round).div_ceil(3_600_000).clamp(1, u64::from(INTERCITY_TRAINS)) as u32;
                status.seats_per_day = status.departures * crate::coach::SERVICE_HOURS * INTERCITY_SEATS;
                status
            })
            .collect();
    }

    /// Voyageurs par jour de chaque gare dont les trains roulent : la
    /// demande, réduite par le billet, partagée selon les places.
    #[must_use]
    pub fn flows(&self, population: u32, shop_jobs: u32) -> Vec<TrainFlow> {
        let running: Vec<&IntercityStatus> = self.status.iter().filter(|s| s.state == IntercityState::Running).collect();
        let seats: u64 = running.iter().map(|s| u64::from(s.seats_per_day)).sum();
        if seats == 0 {
            return Vec::new();
        }
        let outbound = u64::from(population) * OUTBOUND_PERMILLE / 1000;
        let visitors = (u64::from(population) * VISITORS_PER_RESIDENT_PERMILLE + u64::from(shop_jobs) * VISITORS_PER_SHOP_JOB_PERMILLE) / 1000;
        running
            .iter()
            .map(|s| {
                let fare = i64::from(self.settings(s.station).fare_cents);
                let factor = (1000 + (i64::from(DEFAULT_TRAIN_FARE_CENTS) - fare) * 1000 / FARE_SPAN_CENTS).clamp(0, 1500) as u64;
                let share = |demand: u64| (demand * factor / 1000 * u64::from(s.seats_per_day) / seats).min(u64::from(s.seats_per_day)) as u32;
                TrainFlow { station: s.station, outbound: share(outbound), visitors: share(visitors) }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: i32, y: i32) -> Point {
        Point::new(Fixed::from_int(x), Fixed::from_int(y))
    }

    /// Une voie droite de (0, 500) à (1 000, 500), une branche qui part en
    /// biais du milieu, une voie en travers à angle droit.
    fn network() -> (RailNetwork, [u32; 3]) {
        let mut n = RailNetwork::new();
        let [a, m, b] = [at(0, 500), at(500, 500), at(1_000, 500)].map(|p| n.add_node(p));
        let west = n.connect(a, m, BezierCubic::straight(at(0, 500), at(500, 500)), false, None);
        let east = n.connect(m, b, BezierCubic::straight(at(500, 500), at(1_000, 500)), false, None);
        let c = n.add_node(at(900, 800));
        let branch = n.connect(m, c, BezierCubic::straight(at(500, 500), at(900, 800)), false, None);
        (n, [west, east, branch])
    }

    #[test]
    fn trains_take_gentle_switches_only() {
        let (n, [west, east, branch]) = network();
        let (path, ms) = n.shortest((west, true), |s| s.0 == east, 100).expect("tout droit");
        assert_eq!(path, vec![(west, true), (east, true)]);
        assert_eq!(ms, n.ms(east, 100));
        // La branche part à ≈ 37° : permise depuis l'ouest.
        assert!(n.shortest((west, true), |s| s.0 == branch, 100).is_some());
        // De l'est vers la branche, il faudrait tourner de ≈ 143° : non.
        assert!(n.shortest((east, false), |s| s.0 == branch, 100).is_none());
        // Pas de demi-tour sur place.
        assert!(n.shortest((west, true), |s| s == (west, false), 100).is_none());
    }

    #[test]
    fn crossings_split_at_the_same_level_only() {
        let (mut n, [west, ..]) = network();
        let cross = BezierCubic::straight(at(250, 200), at(250, 800));
        assert_eq!(n.crossings(cross, TrackLevel::Ground, &[]).len(), 1);
        assert!(n.crossings(cross, TrackLevel::Elevated, &[]).is_empty(), "un viaduc passe au-dessus");
        let node = n.split(west, Fixed::HALF).expect("coupe");
        assert_eq!(n.node(node).map(|p| p.pos), Some(at(250, 500)));
        assert_eq!(n.neighbors(node).len(), 2);
        assert_eq!(n.segments().count(), 4);
        let (ground, viaduct) = n.track_m();
        assert!((ground.to_f32() - 1_500.0).abs() < 1.0 && viaduct.is_zero(), "{ground:?}");
    }

    #[test]
    fn exits_and_level_crossings() {
        let (n, _) = network();
        let size = (Fixed::from_int(1_000), Fixed::from_int(1_000));
        // (0, 500) et (1 000, 500) touchent le bord ; (900, 800) non.
        assert_eq!(n.exits(size), vec![0, 2]);
        let mut roads = RoadNetwork::new();
        let (p, q) = (roads.add_node(at(700, 0)), roads.add_node(at(700, 1_000)));
        roads.connect(p, q, crate::road::RoadSpec::TWO_WAY).expect("rue");
        let (r, s) = (roads.add_node(at(300, 0)), roads.add_node(at(300, 1_000)));
        roads.connect(r, s, crate::road::RoadSpec::HIGHWAY).expect("autoroute");
        roads.ensure_topology();
        let crossings = n.level_crossings(&roads);
        // La rue croise la voie est et la branche ; l'autoroute, rien.
        assert_eq!(crossings.len(), 2);
        assert!(crossings.iter().all(|c| (c.at.x.to_f32() - 700.0).abs() < 1.0));
    }

    #[test]
    fn intercity_trains_run_to_the_edge_and_fill_by_fare() {
        let (mut n, [west, ..]) = network();
        // Gare 7 sur la voie ouest.
        let seg = *n.segment(west).unwrap();
        n.remove(west);
        n.connect(seg.a, seg.b, seg.curve, false, Some(7));
        let size = (Fixed::from_int(1_000), Fixed::from_int(1_000));
        let mut t = Intercity::default();
        t.refresh(&n, &[7, 8], size);
        let s = t.status_of(7).unwrap();
        assert_eq!(s.state, IntercityState::Running);
        assert_eq!((s.departures, s.trains), (1, 1));
        assert_eq!(t.status_of(8).map(|s| s.state), Some(IntercityState::NoExit));
        // 10 000 habitants, 2 000 emplois de commerce : 80 départs, 90 visiteurs.
        let flow = t.flows(10_000, 2_000)[0];
        assert_eq!((flow.outbound, flow.visitors), (80, 90));
        t.set(TrainSettings { station: 7, departures: 0, fare_cents: 60_000 });
        assert_eq!(t.settings(7).fare_cents, MAX_TRAIN_FARE_CENTS);
        t.refresh(&n, &[7], size);
        assert_eq!(t.status_of(7).map(|s| s.state), Some(IntercityState::Off));
        assert!(t.flows(10_000, 2_000).is_empty());
        assert_eq!(t.upkeep_cents(), 0);
    }
}

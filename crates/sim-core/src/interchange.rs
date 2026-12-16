//! Échangeurs d'autoroute : géométrie des bretelles et de l'avenue qui
//! passe sous l'autoroute.
//!
//! Utilisée par la génération des grandes cartes (règles 24) et par l'outil
//! d'échangeur (règles 30). Ce module ne fait que **produire des
//! commandes** (points arrondis au centième de mètre) : les calculs en
//! flottants n'entrent jamais dans le pas de simulation, et le journal
//! garde les points eux-mêmes. Ni sinus ni cosinus : le repère tourne avec
//! un vecteur d'axe donné.
//!
//! Repère local : `u` le long de l'autoroute, `v` en travers. La chaussée
//! qui roule vers les `u` croissants est à `v = +offset`, l'autre à
//! `v = −offset` ; l'avenue suit l'axe `u = 0`.

use crate::command::{Command, RoadPiece};
use crate::fixed::Fixed;
use crate::road::{Point, RoadSpec};

/// Axe → milieu de chaque chaussée (m) de l'autoroute des grandes cartes.
pub const CARRIAGEWAY_OFFSET_M: f64 = 10.5;
/// Départ des bretelles : 15° vers l'extérieur (cos, sin).
pub const DIVERGE: (f64, f64) = (0.966, 0.259);
/// Poignée d'un quart de cercle de rayon 1 (Bézier).
const KAPPA: f64 = 0.5523;
/// L'avenue dépasse la dernière bretelle de tant (m) de chaque côté.
pub const AVENUE_MARGIN_M: f64 = 40.0;

/// Modèle d'échangeur.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InterchangeKind {
    /// Quatre boucles (tourne-à-gauche) et quatre bretelles directes.
    Cloverleaf,
    /// Quatre bretelles en S jusqu'à deux carrefours sur l'avenue.
    Diamond,
    /// Demi-trèfle : deux boucles et deux bretelles directes, dans deux
    /// quarts opposés.
    Parclo,
}

impl InterchangeKind {
    pub const ALL: [Self; 3] = [Self::Cloverleaf, Self::Diamond, Self::Parclo];

    /// Clé du nom (`locales/*/roads.ftl`).
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Cloverleaf => "interchange-cloverleaf",
            Self::Diamond => "interchange-diamond",
            Self::Parclo => "interchange-parclo",
        }
    }

    /// Demi-longueur le long de l'autoroute et demi-largeur de l'avenue
    /// (m) occupées par l'échangeur.
    #[must_use]
    pub const fn extent_m(self) -> (f64, f64) {
        match self {
            Self::Cloverleaf | Self::Parclo => (210.0, 300.0),
            Self::Diamond => (190.0, 220.0),
        }
    }

    /// Bretelles (chemins locaux) et nœuds de l'avenue (`v > 0`, côté sud ;
    /// le côté nord est leur symétrique).
    #[must_use]
    pub fn layout(self) -> (Vec<Vec<Local>>, Vec<f64>) {
        match self {
            Self::Cloverleaf => cloverleaf(),
            Self::Diamond => diamond(),
            Self::Parclo => parclo(),
        }
    }
}

/// Point d'un chemin local : position, direction et longueur de poignée
/// (`None` : tiers de la corde).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Local {
    pub u: f64,
    pub v: f64,
    pub du: f64,
    pub dv: f64,
    pub handle: Option<f64>,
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

/// Boucle sud-est (chaussée `+u` → avenue vers le nord, 270° à droite) et
/// bretelle directe sud-ouest (chaussée `+u` → avenue vers le sud).
fn quarter_paths() -> (Vec<Local>, Vec<Local>, [f64; 2]) {
    let d = CARRIAGEWAY_OFFSET_M;
    let (r, u0, v_loop, l, v_direct) = (45.0, 75.0, 34.0, 200.0, 135.0);
    let loop_off = vec![
        local(u0, d, DIVERGE.0, DIVERGE.1),
        round(u0 + r, d + r, 0.0, 1.0, r),
        round(u0, d + 2.0 * r, -1.0, 0.0, r),
        round(u0 - r, d + r, 0.0, -1.0, r),
        // Arrivée perpendiculaire à l'avenue (pas d'angle aigu au carrefour).
        round(0.0, v_loop, -1.0, 0.0, u0 - r),
    ];
    // Par l'extérieur de la boucle.
    let direct_off = vec![
        local(-l, d, DIVERGE.0, DIVERGE.1),
        local(-u0 - r - 35.0, d + r, 0.0, 1.0),
        local(-u0 - r + 10.0, v_direct, 1.0, 0.0),
        local(0.0, v_direct, 1.0, 0.0),
    ];
    (loop_off, direct_off, [v_loop, v_direct])
}

/// Trèfle : quatre boucles et quatre bretelles directes.
fn cloverleaf() -> (Vec<Vec<Local>>, Vec<f64>) {
    let (east_to_north, east_to_south, stops) = quarter_paths();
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
    (ramps, stops.to_vec())
}

/// Losange : quatre bretelles en S, deux carrefours.
fn diamond() -> (Vec<Vec<Local>>, Vec<f64>) {
    let d = CARRIAGEWAY_OFFSET_M;
    let (l, v) = (180.0, 45.0);
    let off = vec![local(-l, d, DIVERGE.0, DIVERGE.1), local(-60.0, v, 1.0, 0.0), local(0.0, v, 1.0, 0.0)];
    let on = mirror_reverse(&off);
    let ramps = vec![off.clone(), on.clone(), rotate(&off), rotate(&on)];
    (ramps, vec![v])
}

/// Demi-trèfle : dans le quart sud-est, la boucle de sortie et la bretelle
/// directe d'entrée ; leur symétrique dans le quart nord-ouest.
fn parclo() -> (Vec<Vec<Local>>, Vec<f64>) {
    let (loop_off, direct_off, stops) = quarter_paths();
    let direct_on = mirror_reverse(&direct_off);
    let ramps = vec![loop_off.clone(), direct_on.clone(), rotate(&loop_off), rotate(&direct_on)];
    (ramps, stops.to_vec())
}

/// Bouts des bretelles sur les chaussées : `u` sur la chaussée `+u`
/// (`v = +offset`), puis sur l'autre.
#[must_use]
pub fn ramp_nodes(ramps: &[Vec<Local>]) -> (Vec<f64>, Vec<f64>) {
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

/// Repère d'un échangeur posé : centre (m), axe unitaire le long de
/// l'autoroute (sens de la chaussée `+u`), côté de cette chaussée (`+1`
/// à droite de l'axe, circulation à droite ; `−1` à gauche) et demi-écart
/// entre les chaussées (m).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub center: [f64; 2],
    pub axis: [f64; 2],
    pub side: f64,
    pub offset: f64,
}

impl Frame {
    /// Repère des grandes cartes : axe vers l'est, chaussées à 10,5 m.
    #[must_use]
    pub const fn east(x: f64, y: f64) -> Self {
        Self { center: [x, y], axis: [1.0, 0.0], side: 1.0, offset: CARRIAGEWAY_OFFSET_M }
    }

    fn normal(self) -> [f64; 2] {
        [-self.axis[1] * self.side, self.axis[0] * self.side]
    }

    /// `v` réel d'un `v` local : les bouts sur les chaussées suivent l'écart
    /// réel, le reste se décale d'autant.
    fn stretch(self, v: f64) -> f64 {
        let shift = self.offset - CARRIAGEWAY_OFFSET_M;
        if v > 0.0 {
            v + shift
        } else if v < 0.0 {
            v - shift
        } else {
            v
        }
    }

    /// Point du repère (m).
    #[must_use]
    pub fn at(self, u: f64, v: f64) -> (f64, f64) {
        let n = self.normal();
        (self.center[0] + u * self.axis[0] + v * n[0], self.center[1] + u * self.axis[1] + v * n[1])
    }

    /// Direction du repère.
    fn dir(self, du: f64, dv: f64) -> (f64, f64) {
        let n = self.normal();
        (du * self.axis[0] + dv * n[0], du * self.axis[1] + dv * n[1])
    }

    /// Chemin local → points de passage.
    #[must_use]
    pub fn ways(self, local: &[Local]) -> Vec<Way> {
        local.iter().map(|l| Way { p: self.at(l.u, self.stretch(l.v)), d: self.dir(l.du, l.dv), handle: l.handle }).collect()
    }
}

/// Point de passage : position (m) et direction (unitaire).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Way {
    pub p: (f64, f64),
    pub d: (f64, f64),
    /// Longueur des poignées (m) ; `None` : tiers de la corde.
    pub handle: Option<f64>,
}

/// Point de passage sans poignée imposée.
#[must_use]
pub const fn way(p: (f64, f64), d: (f64, f64)) -> Way {
    Way { p, d, handle: None }
}

/// Mètres → `Fixed`, au centième.
#[must_use]
pub fn fixed(v: f64) -> Fixed {
    Fixed::from_ratio((v * 100.0).round() as i32, 100)
}

/// Point (m) → `Point`, au centième.
#[must_use]
pub fn point(p: (f64, f64)) -> Point {
    Point::new(fixed(p.0), fixed(p.1))
}

/// Courbes d'un chemin, un morceau par intervalle.
#[must_use]
pub fn path(ways: &[Way], spec: RoadSpec) -> Vec<RoadPiece> {
    ways.windows(2)
        .map(|w| {
            let (a, b) = (w[0], w[1]);
            let chord = ((b.p.0 - a.p.0).powi(2) + (b.p.1 - a.p.1).powi(2)).sqrt();
            let len = b.handle.or(a.handle).unwrap_or(chord / 3.0);
            RoadPiece { from: point(a.p), to: point(b.p), from_handle: point((a.d.0 * len, a.d.1 * len)), to_handle: point((b.d.0 * len, b.d.1 * len)), spec }
        })
        .collect()
}

/// Avenue d'un échangeur : le tronçon sous l'autoroute, puis de nœud en
/// nœud de chaque côté jusqu'à `ends` (m, nord négatif puis sud positif).
#[must_use]
pub fn avenue(frame: Frame, stops: &[f64], ends: [f64; 2]) -> Vec<RoadPiece> {
    let spec = RoadSpec::AVENUE;
    let stretched: Vec<f64> = stops.iter().map(|v| frame.stretch(*v)).collect();
    let piece = |a: f64, b: f64| RoadPiece {
        from: point(frame.at(0.0, a)),
        to: point(frame.at(0.0, b)),
        from_handle: Point::default(),
        to_handle: Point::default(),
        spec,
    };
    let mut south = stretched.clone();
    south.push(ends[1]);
    let mut north: Vec<f64> = stretched.iter().map(|v| -v).collect();
    north.push(ends[0]);
    let mut out = vec![piece(-stretched[0], stretched[0])];
    out.extend(south.windows(2).map(|w| piece(w[0], w[1])));
    out.extend(north.windows(2).map(|w| piece(w[0], w[1])));
    out
}

/// Tout l'échangeur posé sur une autoroute existante : l'avenue (jusqu'à
/// [`AVENUE_MARGIN_M`] au-delà du dernier nœud), puis les bretelles, dont
/// les bouts tombent sur les chaussées.
#[must_use]
pub fn pieces(kind: InterchangeKind, frame: Frame) -> Vec<RoadPiece> {
    let (ramps, stops) = kind.layout();
    let last = frame.stretch(stops.iter().copied().fold(0.0, f64::max)) + AVENUE_MARGIN_M;
    let mut out = avenue(frame, &stops, [-last, last]);
    for ramp in &ramps {
        out.extend(path(&frame.ways(ramp), RoadSpec::HIGHWAY_RAMP));
    }
    out
}

/// Étendue le long de l'autoroute (m) des bouts de bretelles : la section
/// droite que demande l'échangeur.
#[must_use]
pub fn ramp_span_m(kind: InterchangeKind) -> f64 {
    let (ramps, _) = kind.layout();
    let (east, west) = ramp_nodes(&ramps);
    east.iter().chain(&west).fold(0.0, |m: f64, u| m.max(u.abs()))
}

/// Commande d'un morceau seul (génération des cartes).
#[must_use]
pub fn curve(piece: &RoadPiece) -> Command {
    Command::BuildCurve { from: piece.from, to: piece.to, from_handle: piece.from_handle, to_handle: piece.to_handle, spec: piece.spec }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_reaches_both_carriageways_from_the_avenue() {
        for kind in InterchangeKind::ALL {
            let (ramps, stops) = kind.layout();
            let (east, west) = ramp_nodes(&ramps);
            // Une sortie et une entrée sur chaque chaussée, au moins.
            assert!(east.len() >= 2 && west.len() >= 2, "{kind:?}");
            // Chaque bretelle a un bout sur une chaussée et l'autre sur l'avenue.
            for ramp in &ramps {
                let ends = [ramp[0], ramp[ramp.len() - 1]];
                assert!(ends.iter().any(|e| e.u.abs() < 1e-9 && stops.iter().any(|s| (e.v.abs() - s).abs() < 1e-9)), "{kind:?} : bout sur l'avenue");
                assert!(ends.iter().any(|e| (e.v.abs() - CARRIAGEWAY_OFFSET_M).abs() < 1e-9), "{kind:?} : bout sur une chaussée");
            }
        }
    }

    #[test]
    fn a_turned_frame_turns_the_whole_interchange() {
        let east = pieces(InterchangeKind::Diamond, Frame::east(1000.0, 1000.0));
        // Autoroute nord-sud, chaussée « +u » vers le sud, à l'ouest de l'axe
        // (à droite quand on roule vers le sud).
        let south = pieces(InterchangeKind::Diamond, Frame { center: [1000.0, 1000.0], axis: [0.0, 1.0], side: 1.0, offset: CARRIAGEWAY_OFFSET_M });
        assert_eq!(east.len(), south.len());
        for (a, b) in east.iter().zip(&south) {
            // Quart de tour : (x, y) − c → (−(y − c), x − c).
            let turn = |p: Point| (Fixed::from_int(2000) - p.y, p.x);
            let (x, y) = turn(a.from);
            assert!((x - b.from.x).abs() <= Fixed::from_ratio(1, 50) && (y - b.from.y).abs() <= Fixed::from_ratio(1, 50), "{a:?} / {b:?}");
        }
    }

    #[test]
    fn wider_carriageways_move_the_ramp_ends() {
        let frame = Frame { offset: 14.0, ..Frame::east(500.0, 500.0) };
        let (ramps, _) = InterchangeKind::Parclo.layout();
        for ramp in &ramps {
            let ways = frame.ways(ramp);
            let on_carriageway = [ways[0], ways[ways.len() - 1]].iter().any(|w| ((w.p.1 - 500.0).abs() - 14.0).abs() < 1e-9);
            assert!(on_carriageway, "{ways:?}");
        }
    }
}

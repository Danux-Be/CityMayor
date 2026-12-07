//! Haute tension, batteries et échanges avec l'extérieur (étape 8, lot 4 ;
//! étude : `docs/CS2_SERVICES.md`).
//!
//! Le courant circule toujours par les routes à l'intérieur d'un quartier
//! (une partie connexe du réseau routier, voir [`crate::power`]). Les lignes
//! haute tension relient des quartiers que les routes ne relient pas, ou une
//! centrale éloignée, ou le bord de la carte :
//!
//! - une ligne est un tronçon droit entre deux pylônes d'extrémité ; ses
//!   extrémités s'accrochent à une installation électrique (centrale, poste
//!   de transformation, batterie) quand elles tombent dessus ou tout près,
//!   au bord de la carte (raccordement extérieur), ou au bout d'une autre
//!   ligne (elles sont alors soudées à la pose) ;
//! - les lignes reliées forment un **réseau haute tension** ;
//! - un poste de transformation fait passer au plus [`TRANSFORMER_KW`] entre
//!   ce réseau et les routes de son quartier, dans un sens ou dans l'autre :
//!   c'est la capacité des câbles sous les routes ;
//! - une centrale accrochée injecte toute sa production dans le réseau, même
//!   sans transformateur ;
//! - une batterie se charge sur le surplus de son quartier et le rend quand
//!   il manque ;
//! - un raccordement extérieur achète ce qui manque et vend ce qui reste, au
//!   plus [`OUTSIDE_KW`] par ligne qui sort de la carte.
//!
//! Tout est en entiers ; l'ordre des quartiers et des services décide qui est
//! servi d'abord (déterminisme).

use crate::fixed::Fixed;
use crate::road::Point;
use crate::service::{Service, ServiceGroup, ServiceKind};

/// Longueur minimale d'une ligne (m).
pub const MIN_LINE_M: i32 = 16;
/// Longueur maximale d'une ligne (m) : au-delà, poser un pylône d'angle.
pub const MAX_LINE_M: i32 = 2_000;
/// Distance d'accroche au bout d'une autre ligne (m).
pub const LINE_SNAP_M: i32 = 12;
/// Distance d'accroche à une installation électrique, depuis son emprise (m).
pub const LINE_REACH_M: i32 = 12;
/// Distance au bord de la carte en deçà de laquelle une extrémité sort de la
/// carte (m).
pub const EDGE_REACH_M: i32 = 32;
/// Écart entre deux pylônes (m).
pub const PYLON_SPACING_M: i32 = 60;
/// Coût de pose (centimes par mètre).
pub const LINE_COST_CENTS_PER_M: i64 = 400;
/// Entretien mensuel (centimes par mètre).
pub const LINE_UPKEEP_CENTS_PER_M: i64 = 8;

/// Puissance qu'un poste de transformation fait passer (kW).
pub const TRANSFORMER_KW: u32 = 60_000;
/// Puissance échangée par une ligne qui sort de la carte (kW).
pub const OUTSIDE_KW: u32 = 100_000;
/// Énergie stockée par une batterie pleine (kWh).
pub const BATTERY_KWH: u64 = 40_000;
/// Puissance de charge et de décharge d'une batterie (kW).
pub const BATTERY_KW: u32 = 10_000;
/// Prix d'achat à l'extérieur (centimes par MW tenu un mois entier) : plus
/// cher que produire soi-même (une centrale au gaz revient à 7 500).
pub const IMPORT_CENTS_PER_MW_MONTH: i64 = 15_000;
/// Prix de vente du surplus (centimes par MW tenu un mois entier).
pub const EXPORT_CENTS_PER_MW_MONTH: i64 = 5_000;

/// Ligne haute tension posée.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PowerLine {
    pub id: u32,
    pub from: Point,
    pub to: Point,
    pub cost_cents: i64,
}

impl PowerLine {
    /// Longueur (m, arrondie).
    #[must_use]
    pub fn length_m(&self) -> i32 {
        (self.from.distance(self.to) + Fixed::HALF).floor_to_int()
    }

    #[must_use]
    pub fn upkeep_cents(&self) -> i64 {
        i64::from(self.length_m()) * LINE_UPKEEP_CENTS_PER_M
    }

    /// Pylônes, extrémités comprises, à [`PYLON_SPACING_M`] au plus.
    #[must_use]
    pub fn pylons(&self) -> Vec<Point> {
        let n = (self.length_m() + PYLON_SPACING_M - 1) / PYLON_SPACING_M;
        let n = n.max(1);
        (0..=n)
            .map(|k| {
                let t = Fixed::from_ratio(k, n);
                Point::new(self.from.x + (self.to.x - self.from.x).mul(t), self.from.y + (self.to.y - self.from.y).mul(t))
            })
            .collect()
    }
}

/// Pourquoi une ligne est refusée.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineError {
    /// Hors de la carte.
    OutOfBounds,
    /// Trop courte ou trop longue.
    Length,
    InsufficientFunds,
}

impl LineError {
    pub const ALL: [Self; 3] = [Self::OutOfBounds, Self::Length, Self::InsufficientFunds];

    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::OutOfBounds => "error-out-of-bounds",
            Self::Length => "error-line-length",
            Self::InsufficientFunds => "error-insufficient-funds",
        }
    }
}

impl std::fmt::Display for LineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = match self {
            Self::OutOfBounds => "hors de la carte",
            Self::Length => "longueur hors limites",
            Self::InsufficientFunds => "fonds insuffisants",
        };
        f.write_str(text)
    }
}

/// À quoi s'accroche une extrémité de ligne.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineEnd {
    /// À rien (pylône isolé, ou bout soudé à une autre ligne seulement).
    Free,
    /// À l'installation électrique d'indice donné dans `World::services`.
    Service(usize),
    /// Au bord de la carte : raccordement extérieur.
    Outside,
}

/// L'installation électrique sous une extrémité, s'il y en a une.
#[must_use]
pub fn service_under(services: &[Service], p: Point) -> Option<usize> {
    let reach = Fixed::from_int(LINE_REACH_M);
    services.iter().position(|s| s.kind.group() == ServiceGroup::Electricity && s.plot.contains(p, reach))
}

/// L'extrémité est-elle au bord de la carte (`size` : largeur et hauteur, m) ?
#[must_use]
pub fn on_edge(p: Point, size: (Fixed, Fixed)) -> bool {
    let one = Fixed::ONE;
    p.x <= one || p.y <= one || p.x >= size.0 - one || p.y >= size.1 - one
}

/// Ramène une extrémité proche du bord sur le bord.
#[must_use]
pub fn to_edge(p: Point, size: (Fixed, Fixed)) -> Point {
    let reach = Fixed::from_int(EDGE_REACH_M);
    let gaps = [(p.x, 0), (p.y, 1), (size.0 - p.x, 2), (size.1 - p.y, 3)];
    let Some((gap, side)) = gaps.into_iter().min_by_key(|g| g.0) else { return p };
    if gap > reach {
        return p;
    }
    match side {
        0 => Point::new(Fixed::ZERO, p.y),
        1 => Point::new(p.x, Fixed::ZERO),
        2 => Point::new(size.0, p.y),
        _ => Point::new(p.x, size.1),
    }
}

/// Un réseau haute tension : lignes reliées entre elles.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HvNetwork {
    /// Installations électriques accrochées (indices dans `World::services`),
    /// triées, sans doublon.
    pub services: Vec<usize>,
    /// Lignes qui sortent de la carte.
    pub outside: u32,
}

/// Réseaux haute tension des lignes posées (seuls ceux qui accrochent
/// quelque chose), dans l'ordre de leur première ligne.
#[must_use]
pub fn networks(lines: &[PowerLine], services: &[Service], size: (Fixed, Fixed)) -> Vec<HvNetwork> {
    let n = lines.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    let ends: Vec<[LineEnd; 2]> = lines
        .iter()
        .map(|l| [l.from, l.to].map(|p| if on_edge(p, size) { LineEnd::Outside } else { service_under(services, p).map_or(LineEnd::Free, LineEnd::Service) }))
        .collect();
    for i in 0..n {
        for j in i + 1..n {
            let (a, b) = (&lines[i], &lines[j]);
            let shared = [a.from, a.to].iter().any(|p| *p == b.from || *p == b.to);
            let same_service = ends[i].iter().any(|e| matches!(e, LineEnd::Service(_)) && ends[j].contains(e));
            if shared || same_service {
                let (ri, rj) = (find(&mut parent, i), find(&mut parent, j));
                let (lo, hi) = if ri < rj { (ri, rj) } else { (rj, ri) };
                parent[hi] = lo;
            }
        }
    }
    let mut by_root: std::collections::BTreeMap<usize, HvNetwork> = std::collections::BTreeMap::new();
    for (i, line_ends) in ends.iter().enumerate() {
        let root = find(&mut parent, i);
        let net = by_root.entry(root).or_default();
        for end in line_ends {
            match end {
                LineEnd::Service(s) => net.services.push(*s),
                LineEnd::Outside => net.outside += 1,
                LineEnd::Free => {}
            }
        }
    }
    by_root
        .into_values()
        .map(|mut net| {
            net.services.sort_unstable();
            net.services.dedup();
            net
        })
        .filter(|net| !net.services.is_empty() || net.outside > 0)
        .collect()
}

impl ServiceKind {
    /// Batterie ?
    #[must_use]
    pub const fn is_battery(self) -> bool {
        matches!(self, Self::BatteryStorage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(id: u32, a: (i32, i32), b: (i32, i32)) -> PowerLine {
        PowerLine {
            id,
            from: Point::new(Fixed::from_int(a.0), Fixed::from_int(a.1)),
            to: Point::new(Fixed::from_int(b.0), Fixed::from_int(b.1)),
            cost_cents: 0,
        }
    }

    #[test]
    fn pylons_are_evenly_spaced_and_include_both_ends() {
        let l = line(0, (0, 0), (130, 0));
        let p = l.pylons();
        assert_eq!(p.len(), 4);
        assert_eq!(p[0], l.from);
        assert_eq!(p[3], l.to);
        assert_eq!(line(0, (0, 0), (20, 0)).pylons().len(), 2);
    }

    #[test]
    fn lines_meeting_end_to_end_make_one_network_and_reach_outside() {
        let size = (Fixed::from_int(512), Fixed::from_int(512));
        let lines = [line(0, (0, 100), (200, 100)), line(1, (200, 100), (300, 300)), line(2, (400, 400), (450, 400))];
        let nets = networks(&lines, &[], size);
        // La troisième n'accroche rien : pas de réseau.
        assert_eq!(nets, vec![HvNetwork { services: vec![], outside: 1 }]);
        assert_eq!(to_edge(Point::new(Fixed::from_int(20), Fixed::from_int(300)), size), Point::new(Fixed::from_int(0), Fixed::from_int(300)));
        assert_eq!(to_edge(Point::new(Fixed::from_int(200), Fixed::from_int(490)), size), Point::new(Fixed::from_int(200), Fixed::from_int(512)));
        assert_eq!(to_edge(Point::new(Fixed::from_int(200), Fixed::from_int(300)), size), Point::new(Fixed::from_int(200), Fixed::from_int(300)));
    }
}

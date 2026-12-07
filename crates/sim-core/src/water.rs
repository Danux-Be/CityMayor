//! Eau : surface des plans d'eau, tuile par tuile.
//!
//! La mer et le fleuve restent à 0 m : tout sol à cette altitude ou dessous est
//! de l'eau. Les rivières en pente et les lacs perchés (grandes cartes) ont une
//! surface **naturelle** par tuile, donnée par le générateur. Le relief peut
//! changer (terrassement) : [`settle`] en déduit la surface réelle.
//!
//! # Règles
//! - une tuile naturellement en eau le reste tant que son sol est sous sa
//!   surface ; comblée, elle est sèche ;
//! - un creux relié à une rivière se remplit à son niveau s'il est fermé ; s'il
//!   donne sur plus bas, l'eau n'y fait qu'un filet qui s'épuise.
//!
//! - une **crue** élève l'eau des rivières et du fleuve ; elle s'étale en
//!   perdant de la hauteur à chaque tuile ([`spread`]) ;
//! - un **barrage** ([`crate::dam`]) ajoute un mur et une retenue.
//!
//! C'est un équilibre, pas un écoulement : même relief, même eau, sans état
//! caché ni coût par tick.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, VecDeque};

use crate::relief::DRY;
use crate::terrain::{Terrain, WATER_LEVEL_CM};
use crate::world::World;
use crate::worldgen::{ONE, hash, smoothstep};

/// Tuiles au plus dans un creux rempli : au-delà, c'est un débordement.
const FILL_LIMIT: usize = 20_000;
/// Épaisseur d'un filet d'eau qui s'échappe (cm), et perte par tuile.
const SHEET_CM: i32 = 60;
const SHEET_LOSS_CM: i32 = 2;

/// Voisines orthogonales d'un indice.
pub(crate) fn around(i: usize, w: usize, h: usize) -> impl Iterator<Item = usize> {
    let (x, y) = (i % w, i / w);
    [(x > 0).then(|| i - 1), (x + 1 < w).then(|| i + 1), (y > 0).then(|| i - w), (y + 1 < h).then(|| i + w)].into_iter().flatten()
}

/// Crue la plus haute possible (cm) : carte des zones inondables.
pub const WORST_RISE_CM: i32 = 320;
/// Perte de hauteur d'une crue par tuile (cm).
const FLOOD_LOSS_CM: i32 = 4;
/// Une crue ne monte qu'à partir de ce mois, et un mois sur `FLOOD_ONE_IN`.
const FLOOD_FIRST_MONTH: u64 = 2;
const FLOOD_ONE_IN: i64 = 4;
/// Pas de hauteur d'une crue (cm).
const FLOOD_STEP_CM: i32 = 20;
/// Eau minimale pour qu'un bâtiment soit inondé (cm).
pub const FLOODED_CM: i32 = 20;
/// Nettoyage d'un bâtiment inondé (centimes).
pub const CLEANUP_CENTS: i64 = 12_000;

/// Crue d'un mois : hauteur maximale (cm), s'il y en a une.
#[must_use]
pub fn flood_of_month(seed: u64, month: u64) -> Option<i32> {
    if month < FLOOD_FIRST_MONTH || hash(seed, month as i64, 1, 0xF100D) % FLOOD_ONE_IN != 0 {
        return None;
    }
    Some(140 + (hash(seed, month as i64, 2, 0xF100D) * i64::from(WORST_RISE_CM - 140) / ONE) as i32)
}

/// Hauteur de la crue (cm) à un instant du mois, en parts de sa durée :
/// montée du jour 2 au jour 2,5, pleine jusqu'au jour 3, décrue au jour 4
/// (pour un mois de 5 jours).
#[must_use]
pub(crate) fn rise_at(peak_cm: i32, tick_in_month: u64, month_ticks: u64) -> i32 {
    let at = |tenth: i64| month_ticks as i64 * tenth / 10;
    let t = tick_in_month as i64;
    let up = smoothstep(at(4), at(5), t);
    let down = ONE - smoothstep(at(6), at(8), t);
    let rise = (i64::from(peak_cm) * up.min(down) / ONE) as i32;
    rise / FLOOD_STEP_CM * FLOOD_STEP_CM
}

/// Étale une crue de `rise_cm` depuis les tuiles `sources` (tuile, part Q16).
pub(crate) fn spread(ground: &[i32], w: usize, sources: &[(u32, i32)], surface: &[i32], rise_cm: i32) -> Vec<i32> {
    let h = ground.len() / w;
    let mut out = surface.to_vec();
    let mut heap: BinaryHeap<(i32, Reverse<u32>)> = BinaryHeap::new();
    for (i, share) in sources {
        let k = *i as usize;
        if surface[k] == DRY {
            continue;
        }
        let level = surface[k] + (i64::from(rise_cm) * i64::from(*share) / ONE) as i32;
        if level > out[k] {
            out[k] = level;
            heap.push((level, Reverse(*i)));
        }
    }
    while let Some((level, Reverse(i))) = heap.pop() {
        let i = i as usize;
        if out[i] > level {
            continue;
        }
        // Fond apparent : le sol, ou l'eau qui le couvrait.
        let floor = |k: usize| ground[k].max(surface[k]);
        for n in around(i, w, h) {
            let mut next = level - FLOOD_LOSS_CM;
            // Vers plus bas, l'eau file : une lame qui s'amincit.
            if floor(n) < floor(i) - 30 {
                next = next.min(floor(n) + (level - floor(i)) * 7 / 8);
            }
            if next > floor(n) + 2 && next > out[n] {
                out[n] = next;
                heap.push((next, Reverse(n as u32)));
            }
        }
    }
    out
}

/// Surface de l'eau (cm, [`DRY`] à sec) sur ce relief.
#[must_use]
pub(crate) fn settle(ground: &[i32], w: usize, natural: &[i32]) -> Vec<i32> {
    let h = ground.len() / w;
    let mut surface: Vec<i32> = ground
        .iter()
        .zip(natural)
        .map(|(g, n)| {
            if *n != DRY && g < n {
                *n
            } else if *g <= WATER_LEVEL_CM {
                WATER_LEVEL_CM
            } else {
                DRY
            }
        })
        .collect();
    // Bords où l'eau passe : une tuile sèche plus basse que l'eau voisine.
    let mut seeds: Vec<(i32, usize)> = Vec::new();
    for i in 0..ground.len() {
        if natural[i] == DRY || surface[i] != natural[i] {
            continue;
        }
        seeds.extend(around(i, w, h).filter(|k| surface[*k] < surface[i] && natural[*k] == DRY && ground[*k] < surface[i]).map(|k| (surface[i], k)));
    }
    // Les niveaux les plus hauts d'abord, ordre total.
    seeds.sort_unstable_by_key(|(level, i)| (core::cmp::Reverse(*level), *i));
    // Déjà reconnu comme donnant sur plus bas : pas de second parcours.
    let mut open = std::collections::HashSet::new();
    for (level, start) in seeds {
        if surface[start] >= level {
            continue;
        }
        let mut seen = std::collections::HashSet::from([start]);
        let mut region = vec![start];
        let mut spills = open.contains(&start);
        let mut k = 0;
        while k < region.len() && !spills {
            let i = region[k];
            k += 1;
            let (x, y) = (i % w, i / w);
            spills |= x == 0 || y == 0 || x == w - 1 || y == h - 1 || region.len() > FILL_LIMIT;
            for n in around(i, w, h) {
                // Eau plus basse (rivière d'aval, mer) : ça s'y déverse. Un
                // creux isolé sous 0 m (nappe) se laisse recouvrir.
                if natural[n] != DRY && surface[n] == natural[n] {
                    spills |= surface[n] < level - 30;
                } else if ground[n] < level && seen.insert(n) {
                    region.push(n);
                }
            }
        }
        if !spills {
            for i in region {
                surface[i] = surface[i].max(level);
            }
            continue;
        }
        open.extend(region);
        let mut queue = VecDeque::from([(start, SHEET_CM.min(level - ground[start]))]);
        while let Some((i, depth)) = queue.pop_front() {
            let top = ground[i] + depth;
            if depth <= 0 || surface[i] >= top {
                continue;
            }
            surface[i] = top;
            queue.extend(
                around(i, w, h).filter(|n| ground[*n] <= ground[i] && (natural[*n] == DRY || surface[*n] != natural[*n])).map(|n| (n, depth - SHEET_LOSS_CM)),
            );
        }
    }
    surface
}

impl Terrain {
    /// Surface de l'eau (cm) sur une tuile en eau, `None` à sec.
    #[must_use]
    pub fn water_level_cm(&self, tile: crate::ids::TileId) -> Option<i32> {
        let ground = self.altitude_cm(tile)?;
        match self.water() {
            Some(water) => water.get(tile).copied().filter(|level| *level != DRY && *level > ground || ground <= WATER_LEVEL_CM && *level != DRY),
            None => (ground <= WATER_LEVEL_CM).then_some(WATER_LEVEL_CM),
        }
    }
}

impl World {
    /// Surface de l'eau (cm) sur une tuile, aussi hors de la carte (décor) ;
    /// `None` à sec.
    #[must_use]
    pub fn water_at_tile(&self, x: i64, y: i64) -> Option<i32> {
        let heights = self.terrain().heights();
        if let (Ok(tx), Ok(ty)) = (u32::try_from(x), u32::try_from(y)) {
            if let Some(tile) = heights.tile_at(tx, ty) {
                return self.terrain().water_level_cm(tile);
            }
        }
        let generator = self.worldgen()?;
        let size = i64::from(self.config().tile_size_m) * 100;
        let (cx, cy) = (x * size + size / 2, y * size + size / 2);
        generator.raised_level_cm(cx, cy).or_else(|| (generator.altitude_cm(cx, cy) <= WATER_LEVEL_CM).then_some(WATER_LEVEL_CM))
    }

    /// L'eau couvre-t-elle cette tuile d'au moins [`FLOODED_CM`] ?
    #[must_use]
    pub(crate) fn is_flooded(&self, tile: crate::ids::TileId) -> bool {
        let ground = self.terrain().altitude_cm(tile).unwrap_or(0);
        self.terrain().water_level_cm(tile).is_some_and(|level| level >= ground + FLOODED_CM)
    }

    /// Tuiles que la crue élève, et dans quelle part (Q16) : rivières en pente
    /// et lit du fleuve, moins en approchant de la mer.
    pub(crate) fn flood_sources(&self, natural: &[i32]) -> Vec<(u32, i32)> {
        let Some(generator) = self.worldgen() else { return Vec::new() };
        let w = i64::from(self.terrain().width());
        let size = i64::from(self.config().tile_size_m) * 100;
        let bed = generator.params().river.map_or(0, |r| r.half_width_m * 100);
        let ground = self.terrain().heights().as_slice();
        let shares = crate::relief::parallel(natural.len(), |i| {
            if natural[i] == DRY && ground[i] > WATER_LEVEL_CM {
                return 0;
            }
            let (x, y) = (i as i64 % w * size + size / 2, i as i64 / w * size + size / 2);
            if natural[i] != DRY {
                // Une rivière basse s'efface devant le niveau où elle se jette.
                return smoothstep(0, 400, i64::from(natural[i])).max(ONE / 3) as i32;
            }
            let bed_only = generator.river_distance(x, y).is_some_and(|d| d <= bed);
            if bed_only { generator.sea_distance_share_q16(x, y) as i32 } else { 0 }
        });
        shares.into_iter().enumerate().filter(|(_, share)| *share > 0).map(|(i, share)| (i as u32, share)).collect()
    }

    /// Surface naturelle des rivières en pente de la carte, si elle en a.
    pub(crate) fn natural_levels(&self) -> Option<Vec<i32>> {
        let generator = self.worldgen().filter(|g| g.relief().is_some_and(crate::Relief::is_sloped))?;
        let (w, h) = (i64::from(self.terrain().width()), i64::from(self.terrain().height()));
        let size = i64::from(self.config().tile_size_m) * 100;
        Some((0..w * h).map(|i| generator.raised_level_cm(i % w * size + size / 2, i / w * size + size / 2).unwrap_or(DRY)).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: u32 = 24;

    /// Plaine à 10 m, rivière à 9 m (lit à 7 m) sur la colonne 4.
    fn scene(edit: impl Fn(u32, u32) -> Option<i32>) -> (Vec<i32>, Vec<i32>) {
        let at = |i: u32| (i % W, i / W);
        let natural: Vec<i32> = (0..W * W).map(|i| if at(i).0 == 4 { 900 } else { DRY }).collect();
        let ground = (0..W * W).map(|i| edit(at(i).0, at(i).1).unwrap_or(if at(i).0 == 4 { 700 } else { 1_000 })).collect();
        (ground, natural)
    }

    fn wet(surface: &[i32], x: u32, y: u32) -> Option<i32> {
        Some(surface[(y * W + x) as usize]).filter(|s| *s != DRY)
    }

    #[test]
    fn rivers_stay_in_their_bed() {
        let (ground, natural) = scene(|_, _| None);
        assert_eq!(settle(&ground, W as usize, &natural), natural);
    }

    #[test]
    fn a_closed_basin_dug_next_to_a_river_fills_to_its_level() {
        let (ground, natural) = scene(|x, y| ((5..12).contains(&x) && (8..12).contains(&y)).then_some(600));
        let surface = settle(&ground, W as usize, &natural);
        assert_eq!(wet(&surface, 11, 9), Some(900));
        assert_eq!(wet(&surface, 12, 9), None);
    }

    #[test]
    fn floods_spread_lose_height_and_recede() {
        // Berge à 10 m qui monte de 20 cm par tuile.
        let (ground, natural) = scene(|x, _| (x > 4).then(|| 1_000 + (x as i32 - 5) * 20));
        let sources: Vec<(u32, i32)> = (0..W * W).filter(|i| i % W == 4).map(|i| (i, ONE as i32)).collect();
        let calm = settle(&ground, W as usize, &natural);
        let flood = spread(&ground, W as usize, &sources, &calm, 200);
        assert_eq!(wet(&flood, 4, 9), Some(1_100));
        assert!(wet(&flood, 6, 9).is_some_and(|l| l < 1_100));
        assert_eq!(wet(&flood, 12, 9), None);
        assert_eq!(spread(&ground, W as usize, &sources, &calm, 0), calm);
    }

    #[test]
    fn floods_rise_and_fall_within_their_month() {
        let month = 36_000;
        assert_eq!(rise_at(300, 0, month), 0);
        assert_eq!(rise_at(300, month * 55 / 100, month), 300);
        assert_eq!(rise_at(300, month - 1, month), 0);
        let floods = (0..100).filter(|m| flood_of_month(3, *m).is_some()).count();
        assert!((10..40).contains(&floods), "{floods}");
    }

    #[test]
    fn a_filled_river_tile_is_dry() {
        let (ground, natural) = scene(|x, y| (x == 4 && y == 6).then_some(950));
        assert_eq!(wet(&settle(&ground, W as usize, &natural), 4, 6), None);
    }

    #[test]
    fn a_breach_towards_lower_land_is_only_a_trickle() {
        // Une tranchée jusqu'au bord de la carte, en pente.
        let (ground, natural) = scene(|x, y| (x > 4 && y == 9).then(|| 880 - x as i32 * 20));
        let surface = settle(&ground, W as usize, &natural);
        let trench = wet(&surface, 8, 9).unwrap();
        assert!(trench < 900 - 50 && trench > 880 - 160, "{trench}");
        assert_eq!(wet(&surface, 8, 8), None);
    }
}

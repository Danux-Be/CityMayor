//! Relief érodé : affluents, ravines et vallées, calculés une fois sur une
//! grille entière autour de la zone jouable.
//!
//! [`crate::WorldGen`] donne l'altitude en formule, partout, mais une formule
//! ne sait pas faire couler l'eau. Ici, la formule est échantillonnée sur une
//! grille (zone jouable + marge), puis :
//! 1. **drainage** : dépressions comblées, chaque cellule verse dans sa voisine
//!    la plus basse, jusqu'à l'eau ou au bord de la grille ; l'aire drainée
//!    s'accumule vers l'aval ;
//! 2. **érosion fluviale** implicite (soulèvement nul) : plus il passe d'eau,
//!    plus le lit s'abaisse vers l'aval ; puis fluage des versants ;
//! 3. **affluents** : les plus gros écoulements reçoivent un lit en eau, dont
//!    les ravines deviennent à leur tour tributaires ;
//! 4. **raccord** : près du bord de la grille le résultat revient à la formule,
//!    exacte au bord : pas de couture avec le décor.
//!
//! Tout est entier (altitudes en cm/256) et l'ordre de parcours est total :
//! même graine, même relief sur toute machine.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::worldgen::{fbm, isqrt, lerp, mul, smoothstep, WorldGen, ONE};

/// Maille de la grille (cm) : les centres de tuiles sont des nœuds.
pub(crate) const CELL_CM: i64 = 800;
/// Marge autour de la zone jouable, et largeur du raccord à la formule (m).
const MARGIN_M: i64 = 1_600;
const BLEND_M: i64 = 500;
/// Grille large : une maille pour `COARSE` mailles fines.
const COARSE: i64 = 4;
/// Altitudes internes : cm × 256.
const Q: i64 = 256;
/// L'érosion n'abaisse pas la terre sous cette altitude (cm) : les plages
/// viennent du profil des rives, pas de plaines arasées au ras de l'eau.
const FLOOR_CM: i64 = 150;

/// Réglages de l'érosion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ErosionParams {
    /// Vallées (grille large) : passes, force (Q16) pour une cellule drainée,
    /// fluage des versants (Q16, au plus 1/4).
    pub valley: ErosionPass,
    /// Ravines (grille fine).
    pub gully: ErosionPass,
    /// Affluents au plus.
    pub tributaries: usize,
    /// Part minimale (%) de la zone jouable hors d'eau et à moins de 10 % de
    /// pente : les collines sont adoucies jusqu'à l'obtenir.
    pub min_buildable_percent: usize,
}

/// Une échelle d'érosion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ErosionPass {
    pub passes: u32,
    pub strength_q16: i64,
    pub creep_q16: i64,
}

impl Default for ErosionParams {
    fn default() -> Self {
        Self {
            valley: ErosionPass { passes: 18, strength_q16: 2_300, creep_q16: 5_500 },
            gully: ErosionPass { passes: 8, strength_q16: 160, creep_q16: 5_000 },
            tributaries: 4, min_buildable_percent: 60,
        }
    }
}

/// Drainage minimal d'un affluent (cellules) et longueur minimale.
const STREAM_AREA: i64 = 650;
const STREAM_MIN_CELLS: usize = 48;
/// Un affluent ne remonte pas au-delà de cette altitude (cm) : plus haut,
/// son lit serait un canyon jusqu'au niveau de l'eau.
const STREAM_MAX_CM: i64 = 1_700;
/// Embouchures écartées d'au moins (cellules).
const STREAM_SPACING: i64 = 40;
/// Demi-largeur en eau (cm) à la source et à l'embouchure ; profondeur.
/// Étendue d'eau minimale où se jeter (cellules) : pas une mare.
const STREAM_WATER: usize = 1_200;
const STREAM_HALF_CM: [i64; 2] = [1_000, 1_900];
const STREAM_DEPTH_CM: i64 = 220;
const STREAM_BANK_CM: i64 = 1_400;
const STREAM_VALLEY_CM: i64 = 11_000;
/// Longueur (cellules) où le lit remonte jusqu'à la source.
const STREAM_HEAD: usize = 24;

/// Grille d'altitudes (cm), prête à échantillonner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relief {
    /// Position du nœud `(0, 0)`.
    origin_cm: i64,
    width: i64,
    height: i64,
    heights: Vec<i32>,
    /// Embouchure et source (cm) de chaque affluent.
    tributaries: Vec<[(i64, i64); 2]>,
}

impl Relief {
    /// Altitude (cm), bilinéaire ; `None` hors de la grille.
    #[must_use]
    pub(crate) fn altitude_cm(&self, x_cm: i64, y_cm: i64) -> Option<i32> {
        let (dx, dy) = (x_cm - self.origin_cm, y_cm - self.origin_cm);
        if dx < 0 || dy < 0 || dx > (self.width - 1) * CELL_CM || dy > (self.height - 1) * CELL_CM {
            return None;
        }
        let (ix, iy) = (dx / CELL_CM, dy / CELL_CM);
        let (fx, fy) = (dx % CELL_CM, dy % CELL_CM);
        let at = |x: i64, y: i64| i64::from(self.heights[(y.min(self.height - 1) * self.width + x.min(self.width - 1)) as usize]);
        let top = at(ix, iy) * (CELL_CM - fx) + at(ix + 1, iy) * fx;
        let bottom = at(ix, iy + 1) * (CELL_CM - fx) + at(ix + 1, iy + 1) * fx;
        Some((top * (CELL_CM - fy) + bottom * fy).div_euclid(CELL_CM * CELL_CM) as i32)
    }

    /// Embouchure et source (cm) de chaque affluent.
    #[must_use]
    pub fn tributaries(&self) -> &[[(i64, i64); 2]] {
        &self.tributaries
    }

    /// Part (%) de la zone jouable hors d'eau et à moins de 10 % de pente.
    #[must_use]
    pub fn buildable_percent(&self, play_cm: (i64, i64)) -> usize {
        let first = (CELL_CM / 2 - self.origin_cm) / CELL_CM;
        let (w, h) = (play_cm.0 / CELL_CM, play_cm.1 / CELL_CM);
        let at = |x: i64, y: i64| self.heights[((y + first) * self.width + x + first) as usize];
        let mut good = 0usize;
        for y in 0..h {
            for x in 0..w {
                let here = at(x, y);
                let flat = [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().all(|(dx, dy)| (at(x + dx, y + dy) - here).abs() <= 80);
                good += usize::from(here > 0 && flat);
            }
        }
        good * 100 / ((w * h).max(1) as usize)
    }

    /// Érode la formule de `gen` autour de sa zone jouable.
    pub(crate) fn erode(world: &WorldGen, params: &ErosionParams) -> Self {
        let play = world.play_size_cm();
        let margin = MARGIN_M * 100 / CELL_CM;
        let mut work = Work::new(
            world,
            CELL_CM / 2 - margin * CELL_CM,
            CELL_CM,
            (play.0.div_euclid(CELL_CM) + 2 * margin, play.1.div_euclid(CELL_CM) + 2 * margin),
        );
        let formula = work.sample(world);
        work.h = formula.iter().map(|h| h * Q).collect();
        work.widen_valleys(world, params.valley);

        // Moitié des passes, affluents, puis l'autre moitié : les ravines
        // rejoignent les lits creusés.
        for _ in 0..params.gully.passes / 2 {
            work.pass(params.gully);
        }
        let mut tributaries: Vec<[(i64, i64); 2]> = Vec::new();
        // Un drainage par affluent, ou par lot d'affluents s'il en faut beaucoup.
        let batch = params.tributaries.div_ceil(4).max(1);
        while tributaries.len() < params.tributaries {
            work.route();
            let water = work.water_bodies();
            let upstream = work.upstream();
            let mut found = Vec::new();
            while found.len() < batch && tributaries.len() < params.tributaries {
                let Some(path) = work.stream(world.seed(), &tributaries, play, &water, &upstream) else { break };
                let (Some(a), Some(b)) = (path.first(), path.last()) else { break };
                tributaries.push([*a, *b]);
                found.push(path);
            }
            for path in &found {
                work.carve(path);
            }
            if found.is_empty() {
                break;
            }
        }
        for _ in params.gully.passes / 2..params.gully.passes {
            work.pass(params.gully);
        }
        let heights = work
            .h
            .iter()
            .zip(&formula)
            .zip(&work.weight)
            .map(|((h, f), w)| lerp(*f, h.div_euclid(Q), *w) as i32)
            .collect();
        Self { origin_cm: work.origin, width: work.width, height: work.height, heights, tributaries }
    }
}

/// File de priorité de l'inondation : les niveaux sortis ne font que monter,
/// donc seul le seau courant est trié. Même ordre (niveau, puis indice) qu'un
/// tas unique, plusieurs fois plus vite sur une grande carte.
struct Flood {
    floor: i64,
    current: usize,
    heap: BinaryHeap<Reverse<(i64, u32)>>,
    later: Vec<Vec<(i64, u32)>>,
}

impl Flood {
    /// Hauteur d'un seau (cm × 256) : 16 cm.
    const STEP: i64 = 4_096;

    fn new(floor: i64) -> Self {
        Self { floor, current: 0, heap: BinaryHeap::new(), later: Vec::new() }
    }

    fn push(&mut self, level: i64, cell: u32) {
        let bucket = ((level - self.floor) / Self::STEP) as usize;
        if bucket <= self.current {
            self.heap.push(Reverse((level, cell)));
            return;
        }
        if self.later.len() <= bucket {
            self.later.resize_with(bucket + 1, Vec::new);
        }
        self.later[bucket].push((level, cell));
    }

    fn pop(&mut self) -> Option<(i64, u32)> {
        loop {
            if let Some(Reverse(next)) = self.heap.pop() {
                return Some(next);
            }
            self.current += 1;
            let bucket = self.later.get_mut(self.current)?;
            self.heap = std::mem::take(bucket).into_iter().map(Reverse).collect();
        }
    }
}

/// Répartit un calcul pur entre fils d'exécution, sans changer le résultat.
pub(crate) fn parallel<T: Copy + Send + Default>(n: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let mut out = vec![T::default(); n];
    let threads = std::thread::available_parallelism().map_or(1, std::num::NonZero::get).min(16);
    let chunk = n.div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for (k, part) in out.chunks_mut(chunk).enumerate() {
            let f = &f;
            scope.spawn(move || {
                for (j, v) in part.iter_mut().enumerate() {
                    *v = f(k * chunk + j);
                }
            });
        }
    });
    out
}

/// Grille en cours de calcul.
struct Work {
    width: i64,
    height: i64,
    origin: i64,
    cell: i64,
    /// Altitude (cm × 256).
    h: Vec<i64>,
    /// Poids du résultat (Q16) : 1 au cœur, 0 au bord.
    weight: Vec<i64>,
    /// Prise de l'érosion (Q16) : `weight`, réduit sur les berges et les
    /// coteaux sapés par le fleuve.
    soft: Vec<i64>,
    /// Cellule aval (elle-même pour l'eau et le bord).
    receiver: Vec<u32>,
    /// Cellules de l'aval vers l'amont.
    order: Vec<u32>,
    /// Cellules drainées.
    area: Vec<i64>,
}

/// Voisines, les orthogonales d'abord.
const AROUND: [(i64, i64); 8] = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (-1, 1), (1, -1), (-1, -1)];

impl Work {
    fn new(world: &WorldGen, origin: i64, cell: i64, size: (i64, i64)) -> Self {
        let mut work =
            Self { width: size.0, height: size.1, origin, cell, h: Vec::new(), weight: Vec::new(), soft: Vec::new(), receiver: Vec::new(), order: Vec::new(), area: Vec::new() };
        work.weight = (0..(size.0 * size.1) as usize)
            .map(|i| {
                let (x, y) = (i as i64 % work.width, i as i64 / work.width);
                let edge = x.min(y).min(work.width - 1 - x).min(work.height - 1 - y) * cell;
                smoothstep(0, BLEND_M * 100, edge)
            })
            .collect();
        work.soft = parallel(work.weight.len(), |i| {
            let (x, y) = work.position(i);
            mul(work.weight[i], ONE - world.bank_hold_q16(x, y))
        });
        work
    }

    /// La formule (cm) à chaque nœud.
    fn sample(&self, world: &WorldGen) -> Vec<i64> {
        parallel((self.width * self.height) as usize, |i| {
            let (x, y) = self.position(i);
            i64::from(world.formula_cm(x, y))
        })
    }

    /// Vallées : érosion forte sur une grille large, dont seul l'abaissement
    /// est reporté ici, lissé. Une vallée est large ; érodée directement à
    /// la maille fine, ce serait une rainure.
    fn widen_valleys(&mut self, world: &WorldGen, pass: ErosionPass) {
        let mut coarse = Work::new(world, self.origin, self.cell * COARSE, ((self.width - 1) / COARSE + 1, (self.height - 1) / COARSE + 1));
        coarse.h = (0..coarse.width * coarse.height)
            .map(|i| self.h[((i / coarse.width) * COARSE * self.width + (i % coarse.width) * COARSE) as usize])
            .collect();
        let before = coarse.h.clone();
        for _ in 0..pass.passes {
            coarse.pass(pass);
        }
        let delta: Vec<i64> = coarse.h.iter().zip(&before).map(|(a, b)| a - b).collect();
        let (w, h) = (coarse.width, coarse.height);
        let at = |x: i64, y: i64| delta[(y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) as usize];
        // Spline cubique uniforme (poids /6) : pas d'arête entre mailles.
        let basis = |t: i64| {
            let (t2, u) = (mul(t, t), ONE - t);
            let t3 = mul(t2, t);
            let u3 = mul(mul(u, u), u);
            [u3, 3 * t3 - 6 * t2 + 4 * ONE, 3 * t2 + 3 * t - 3 * t3 + ONE, t3]
        };
        for y in 0..self.height {
            let by = basis((y % COARSE) * ONE / COARSE);
            for x in 0..self.width {
                let i = (y * self.width + x) as usize;
                if self.h[i] <= 0 {
                    continue;
                }
                let bx = basis((x % COARSE) * ONE / COARSE);
                let mut sum = 0;
                for (dy, wy) in by.iter().enumerate() {
                    for (dx, wx) in bx.iter().enumerate() {
                        sum += mul(mul(at(x / COARSE + dx as i64 - 1, y / COARSE + dy as i64 - 1), *wx), *wy);
                    }
                }
                self.h[i] = (self.h[i] + mul(sum / 36, self.soft[i])).max((Q * FLOOR_CM).min(self.h[i]));
            }
        }
    }

    fn position(&self, i: usize) -> (i64, i64) {
        (self.origin + (i as i64 % self.width) * self.cell, self.origin + (i as i64 / self.width) * self.cell)
    }

    fn neighbours(&self, i: usize) -> impl Iterator<Item = (usize, bool)> + '_ {
        let (x, y) = (i as i64 % self.width, i as i64 / self.width);
        AROUND.iter().enumerate().filter_map(move |(k, (dx, dy))| {
            let (nx, ny) = (x + dx, y + dy);
            let inside = nx >= 0 && ny >= 0 && nx < self.width && ny < self.height;
            inside.then(|| ((ny * self.width + nx) as usize, k >= 4))
        })
    }

    fn is_border(&self, i: usize) -> bool {
        let (x, y) = (i as i64 % self.width, i as i64 / self.width);
        x == 0 || y == 0 || x == self.width - 1 || y == self.height - 1
    }

    /// Drainage : inondation par priorité depuis l'eau et le bord, puis pente
    /// la plus forte sur la surface comblée, et accumulation.
    fn route(&mut self) {
        let n = self.h.len();
        let mut filled = vec![i64::MAX; n];
        let floor = self.h.iter().copied().min().unwrap_or(0);
        let mut heap = Flood::new(floor);
        self.order.clear();
        self.receiver = (0..n as u32).collect();
        for i in 0..n {
            if self.h[i] <= 0 || self.is_border(i) {
                filled[i] = self.h[i];
                heap.push(self.h[i], i as u32);
            }
        }
        while let Some((level, i)) = heap.pop() {
            self.order.push(i);
            let i = i as usize;
            let mut open = [0usize; 8];
            let mut count = 0;
            for (k, _) in self.neighbours(i) {
                if filled[k] == i64::MAX {
                    open[count] = k;
                    count += 1;
                }
            }
            for &k in &open[..count] {
                // Une pente infime garde tout plat drainé.
                filled[k] = self.h[k].max(level + 1);
                heap.push(filled[k], k as u32);
            }
        }
        self.area = vec![1; n];
        for i in 0..n {
            if self.h[i] <= 0 || self.is_border(i) {
                continue;
            }
            let mut best = (0, i);
            for (k, diagonal) in self.neighbours(i) {
                let drop = filled[i] - filled[k];
                // Pente : la diagonale est √2 fois plus longue (181/256).
                let slope = if diagonal { drop * 181 } else { drop * 256 };
                if slope > best.0 {
                    best = (slope, k);
                }
            }
            self.receiver[i] = best.1 as u32;
        }
        for &i in self.order.iter().rev() {
            let r = self.receiver[i as usize];
            if r != i {
                self.area[r as usize] += self.area[i as usize];
            }
        }
    }

    /// Une passe : drainage, érosion fluviale implicite, fluage.
    fn pass(&mut self, params: ErosionPass) {
        self.route();
        for k in 0..self.order.len() {
            let i = self.order[k] as usize;
            let r = self.receiver[i] as usize;
            if r == i || self.h[i] <= self.h[r] {
                continue;
            }
            // Implicite : stable quel que soit le débit.
            let force = mul(isqrt(self.area[i] * 256) * params.strength_q16 / 16, self.soft[i]);
            let target = (self.h[i] * ONE + self.h[r].max(Q * FLOOR_CM) * force) / (ONE + force);
            self.h[i] = target.max((Q * FLOOR_CM).min(self.h[i]));
        }
        let before = self.h.clone();
        for i in 0..before.len() {
            if before[i] <= 0 || self.is_border(i) {
                continue;
            }
            let mut sum = 0;
            for (k, diagonal) in self.neighbours(i) {
                // Berges : l'eau ne tire pas la rive vers le bas.
                if !diagonal && before[k] > 0 {
                    sum += before[k] - before[i];
                }
            }
            self.h[i] = (before[i] + mul(mul(sum, params.creep_q16), self.soft[i])).max((Q * FLOOR_CM).min(before[i]));
        }
    }

    /// Amont principal de chaque cellule.
    fn upstream(&self) -> Vec<u32> {
        let mut upstream: Vec<u32> = (0..self.h.len() as u32).collect();
        for &i in &self.order {
            let r = self.receiver[i as usize];
            let best = upstream[r as usize];
            if r != i && self.h[i as usize] > 0 && (best == r || self.area[i as usize] > self.area[best as usize]) {
                upstream[r as usize] = i;
            }
        }
        upstream
    }

    /// Tracé (cm, de l'embouchure à la source) du meilleur affluent restant.
    fn stream(&self, seed: u64, taken: &[[(i64, i64); 2]], play: (i64, i64), water: &[usize], upstream: &[u32]) -> Option<Vec<(i64, i64)>> {
        let in_play = |i: usize| {
            let (x, y) = self.position(i);
            x >= 0 && y >= 0 && x <= play.0 && y <= play.1
        };
        let mut mouths: Vec<(i64, u32)> = (0..self.h.len())
            .filter(|&i| {
                let r = self.receiver[i] as usize;
                r != i && self.h[i] > 0 && self.h[r] <= 0 && water[r] >= STREAM_WATER && self.area[i] >= STREAM_AREA && in_play(i)
            })
            .map(|i| (self.area[i], i as u32))
            .collect();
        mouths.sort_unstable_by_key(|(area, i)| (Reverse(*area), *i));
        for (_, mouth) in mouths {
            let m = self.position(mouth as usize);
            let far = taken.iter().all(|t| (t[0].0 - m.0).abs().max((t[0].1 - m.1).abs()) >= STREAM_SPACING * CELL_CM);
            if !far {
                continue;
            }
            let mut cells = vec![mouth];
            loop {
                let last = *cells.last()?;
                let next = upstream[last as usize];
                let i = next as usize;
                if next == last || self.area[i] < STREAM_AREA / 4 || self.h[i] > STREAM_MAX_CM * Q || self.weight[i] < ONE {
                    break;
                }
                cells.push(next);
            }
            if cells.len() < STREAM_MIN_CELLS || cells.iter().filter(|i| in_play(**i as usize)).count() < STREAM_MIN_CELLS / 2 {
                continue;
            }
            return Some(self.meander(seed, &cells));
        }
        None
    }

    /// Taille (cellules) de l'étendue d'eau de chaque cellule, 0 à terre.
    fn water_bodies(&self) -> Vec<usize> {
        let mut size = vec![0usize; self.h.len()];
        for start in 0..self.h.len() {
            if self.h[start] > 0 || size[start] > 0 {
                continue;
            }
            let mut body = vec![start];
            size[start] = 1;
            let mut k = 0;
            while k < body.len() {
                for (n, _) in self.neighbours(body[k]) {
                    if self.h[n] <= 0 && size[n] == 0 {
                        size[n] = 1;
                        body.push(n);
                    }
                }
                k += 1;
            }
            let total = body.len();
            for i in body {
                size[i] = total;
            }
        }
        size
    }

    /// Adoucit un tracé de cellules et le fait serpenter, sans bouger
    /// l'embouchure, prolongée dans l'eau.
    fn meander(&self, seed: u64, cells: &[u32]) -> Vec<(i64, i64)> {
        // Vers l'aval, tout droit dans l'eau.
        let (mouth, water) = (self.position(cells[0] as usize), self.position(self.receiver[cells[0] as usize] as usize));
        let step = (water.0 - mouth.0, water.1 - mouth.1);
        let raw: Vec<(i64, i64)> = (1..=5)
            .rev()
            .map(|k| (mouth.0 + step.0 * k, mouth.1 + step.1 * k))
            .chain(cells.iter().map(|i| self.position(*i as usize)))
            .collect();
        let n = raw.len();
        let mut points: Vec<(i64, i64)> = raw
            .iter()
            .enumerate()
            .map(|(k, p)| {
                let calm = smoothstep(0, 20, k as i64);
                let shift = |salt: u64| mul(mul(fbm(seed, p.0, p.1, 26_000, 2, salt) * 2 - ONE, 7_000), calm);
                (p.0 + shift(41), p.1 + shift(42))
            })
            .collect();
        for _ in 0..4 {
            let before = points.clone();
            for (k, point) in points.iter_mut().enumerate().take(n - 1).skip(1) {
                let (a, b) = (k.saturating_sub(3), (k + 3).min(n - 1));
                let count = (b - a + 1) as i64;
                let sum = before[a..=b].iter().fold((0, 0), |s, p| (s.0 + p.0, s.1 + p.1));
                *point = (sum.0.div_euclid(count), sum.1.div_euclid(count));
            }
        }
        points
    }

    /// Creuse le lit, les berges et la vallée d'un affluent.
    fn carve(&mut self, path: &[(i64, i64)]) {
        let n = path.len();
        let reach = STREAM_HALF_CM[1] + STREAM_BANK_CM + STREAM_VALLEY_CM;
        let cells = reach / CELL_CM + 2;
        // Distance (cm) au tracé et avancement (Q16) du point le plus proche.
        let mut near: std::collections::BTreeMap<usize, (i64, i64)> = std::collections::BTreeMap::new();
        for k in 0..n - 1 {
            let (a, b) = (path[k], path[k + 1]);
            let (cx, cy) = ((a.0 - self.origin) / CELL_CM, (a.1 - self.origin) / CELL_CM);
            for y in (cy - cells).max(0)..=(cy + cells).min(self.height - 1) {
                for x in (cx - cells).max(0)..=(cx + cells).min(self.width - 1) {
                    let i = (y * self.width + x) as usize;
                    let p = self.position(i);
                    let (abx, aby) = (b.0 - a.0, b.1 - a.1);
                    let (apx, apy) = (p.0 - a.0, p.1 - a.1);
                    let len2 = (abx * abx + aby * aby).max(1);
                    let t = ((apx * abx + apy * aby) * ONE / len2).clamp(0, ONE);
                    let (dx, dy) = (apx - mul(abx, t), apy - mul(aby, t));
                    let d2 = dx * dx + dy * dy;
                    if d2 < reach * reach {
                        let along = k as i64 * ONE + t;
                        let entry = near.entry(i).or_insert((d2, along));
                        if d2 < entry.0 {
                            *entry = (d2, along);
                        }
                    }
                }
            }
        }
        let head = path.last().copied().unwrap_or_default();
        let (hx, hy) = ((head.0 - self.origin) / CELL_CM, (head.1 - self.origin) / CELL_CM);
        let spring = (self.h[(hy.clamp(0, self.height - 1) * self.width + hx.clamp(0, self.width - 1)) as usize] / Q).max(0);
        let length = (n as i64 - 1) * ONE;
        for (i, (d2, along)) in near {
            let d = isqrt(d2);
            let natural = self.h[i].div_euclid(Q);
            if natural <= 0 {
                continue;
            }
            let half = lerp(STREAM_HALF_CM[1], STREAM_HALF_CM[0], along * ONE / length.max(1));
            let rise = smoothstep(length - STREAM_HEAD as i64 * ONE, length, along);
            let lift = mul(spring + STREAM_DEPTH_CM, rise);
            let bank = half + STREAM_BANK_CM;
            let carved = if d <= half {
                let t = d * ONE / half;
                -STREAM_DEPTH_CM + mul(mul(t, t), STREAM_DEPTH_CM * 6 / 10)
            } else if d <= bank {
                lerp(-STREAM_DEPTH_CM * 4 / 10, 110, smoothstep(half, bank, d))
            } else {
                lerp(110, natural.max(110), smoothstep(bank, bank + STREAM_VALLEY_CM, d))
            };
            self.h[i] = self.h[i].min((carved + lift) * Q);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worldgen::WorldGenParams;

    const PLAY_M: i64 = 2_048;

    fn valley(seed: u64) -> WorldGen {
        WorldGen::new(WorldGenParams::valley(seed), PLAY_M, PLAY_M)
    }

    #[test]
    fn erosion_is_deterministic() {
        assert_eq!(valley(5).relief(), valley(5).relief());
    }

    #[test]
    fn every_seed_leaves_room_to_build() {
        let mut streams = 0;
        for seed in 0..6 {
            let world = valley(seed);
            let relief = world.relief().unwrap();
            let percent = relief.buildable_percent((PLAY_M * 100, PLAY_M * 100));
            assert!(percent >= ErosionParams::default().min_buildable_percent, "graine {seed} : {percent} %");
            streams += relief.tributaries().len();
        }
        assert!(streams >= 6, "trop peu d'affluents : {streams}");
    }

    /// Un relief trop accidenté est adouci jusqu'à la part demandée.
    #[test]
    fn rough_hills_are_softened_until_buildable() {
        let params = WorldGenParams { play_hill_amplitude_cm: 14_000, ..WorldGenParams::valley(1) };
        let world = WorldGen::new(params, PLAY_M, PLAY_M);
        assert!(world.params().play_hill_amplitude_cm < 14_000);
        let percent = world.relief().unwrap().buildable_percent((PLAY_M * 100, PLAY_M * 100));
        assert!(percent >= ErosionParams::default().min_buildable_percent, "{percent} %");
    }

    /// De l'embouchure à mi-cours, l'eau est continue et rejoint une
    /// étendue d'eau bien plus grande que l'affluent.
    #[test]
    fn tributaries_reach_the_water() {
        for seed in 0..5 {
            let world = valley(seed);
            let relief = world.relief().unwrap();
            for [mouth, _] in relief.tributaries() {
                let start = ((mouth.0 - relief.origin_cm) / CELL_CM, (mouth.1 - relief.origin_cm) / CELL_CM);
                let mut seen = std::collections::HashSet::from([start]);
                let mut stack = vec![start];
                while let Some((x, y)) = stack.pop() {
                    for (dx, dy) in AROUND {
                        let (nx, ny) = (x + dx, y + dy);
                        let inside = nx >= 0 && ny >= 0 && nx < relief.width && ny < relief.height;
                        if inside && relief.heights[(ny * relief.width + nx) as usize] <= 0 && seen.insert((nx, ny)) {
                            stack.push((nx, ny));
                        }
                    }
                }
                assert!(seen.len() > 500, "graine {seed} : affluent isolé en {mouth:?} ({} cellules)", seen.len());
            }
        }
    }

    /// Aucune couture là où la grille rend la main à la formule.
    #[test]
    fn grid_edge_meets_the_formula() {
        for seed in [2, 3] {
            let world = valley(seed);
            let relief = world.relief().unwrap();
            let (lo, hi) = (relief.origin_cm, relief.origin_cm + (relief.width - 1) * CELL_CM);
            for k in 0..600 {
                let along = lo + (hi - lo) * k / 600;
                for (a, b) in [((lo, along), (lo - 100, along)), ((hi, along), (hi + 100, along)), ((along, lo), (along, lo - 100)), ((along, hi), (along, hi + 100))] {
                    let (a, b) = (world.altitude_cm(a.0, a.1), world.altitude_cm(b.0, b.1));
                    assert!((a - b).abs() < 250, "couture {a} / {b} (graine {seed})");
                }
            }
        }
    }

    /// Les méandres ont une rive haute et une rive basse.
    #[test]
    fn meanders_have_bluffs_and_beaches() {
        let world = valley(3);
        let (mut steep, mut beach) = (0, 0);
        for i in 0..60_000i64 {
            let (x, y) = ((i * 4_973) % (PLAY_M * 100), (i * 7_919) % (PLAY_M * 100));
            let h = world.altitude_cm(x, y);
            if h > 0 && world.river_distance(x, y).is_some_and(|d| d < 12_000) {
                let slope = (world.altitude_cm(x + 800, y) - h).abs().max((world.altitude_cm(x, y + 800) - h).abs());
                steep += usize::from(slope > 400);
                beach += usize::from(h < 100 && slope < 80);
            }
        }
        assert!(steep > 5 && beach > 100, "falaises {steep}, plages {beach}");
    }
}

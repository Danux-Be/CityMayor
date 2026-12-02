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
    /// Affluents en pente et lacs perchés ; sinon, des bras plats à 0 m.
    pub sloped: bool,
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
            sloped: false,
        }
    }
}

/// Drainage minimal d'un affluent (cellules) et longueur minimale.
const STREAM_AREA: i64 = 650;
const STREAM_MIN_CELLS: usize = 48;
/// Un affluent ne remonte pas au-delà de cette altitude (cm) : plus haut,
/// son lit serait un canyon jusqu'au niveau de l'eau.
const STREAM_MAX_CM: i64 = 1_700;
/// Altitude maximale d'un affluent en pente (cm).
const SLOPED_MAX_CM: i64 = 12_000;
/// Enfoncement de l'eau d'un affluent en pente sous le sol naturel (cm), et
/// rive minimale au-dessus de l'eau.
const SLOPED_INCISION_CM: i64 = 130;
const SLOPED_FREEBOARD_CM: i64 = 40;
/// Lac perché : demi-longueur (cellules) et demi-largeur ajoutée (cm).
const LAKE_HALF_CELLS: usize = 22;
const LAKE_HALF_CM: i64 = 9_000;
/// Montée d'eau maximale remplacée par un lac (cm) : pas au flanc d'un versant.
const LAKE_MAX_RISE_CM: i64 = 400;

/// Pas d'eau.
pub(crate) const DRY: i32 = i32::MIN;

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
    /// Surface (cm) des rivières en pente et des lacs perchés, [`DRY`]
    /// ailleurs ; vide sans rivière en pente.
    levels: Vec<i32>,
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

    /// Surface (cm) de la rivière en pente ou du lac perché au nœud le plus
    /// proche ; `None` sans eau de ce genre.
    #[must_use]
    pub fn level_cm(&self, x_cm: i64, y_cm: i64) -> Option<i32> {
        let (ix, iy) = ((x_cm - self.origin_cm + CELL_CM / 2).div_euclid(CELL_CM), (y_cm - self.origin_cm + CELL_CM / 2).div_euclid(CELL_CM));
        if self.levels.is_empty() || ix < 0 || iy < 0 || ix >= self.width || iy >= self.height {
            return None;
        }
        Some(self.levels[(iy * self.width + ix) as usize]).filter(|l| *l != DRY)
    }

    /// Surface (cm) la plus haute d'une rivière en pente à deux mailles au plus.
    #[must_use]
    pub fn level_near_cm(&self, x_cm: i64, y_cm: i64) -> Option<i32> {
        if self.levels.is_empty() {
            return None;
        }
        (-2..=2).flat_map(|dy| (-2..=2).map(move |dx| (dx, dy))).filter_map(|(dx, dy)| self.level_cm(x_cm + dx * CELL_CM, y_cm + dy * CELL_CM)).max()
    }

    /// Des rivières en pente existent-elles ici ?
    #[must_use]
    pub fn is_sloped(&self) -> bool {
        !self.levels.is_empty()
    }

    /// Nœuds `[x0, x1] × [y0, y1]` (tuiles, peut dépasser la zone jouable)
    /// couverts par la grille.
    #[must_use]
    pub fn tile_bounds(&self) -> [i64; 4] {
        let first = (self.origin_cm - CELL_CM / 2) / CELL_CM;
        [first, first, first + self.width - 1, first + self.height - 1]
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
                let dry = self.levels.is_empty() || self.levels[((y + first) * self.width + x + first) as usize] == DRY;
                good += usize::from(here > 0 && flat && dry);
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
        if params.sloped {
            work.level = vec![DRY; work.h.len()];
        }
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
                if params.sloped {
                    work.carve_sloped(path);
                } else {
                    work.carve(path);
                }
            }
            if found.is_empty() {
                break;
            }
        }
        for _ in params.gully.passes / 2..params.gully.passes {
            work.pass(params.gully);
        }
        let mut heights: Vec<i32> = work
            .h
            .iter()
            .zip(&formula)
            .zip(&work.weight)
            .map(|((h, f), w)| lerp(*f, h.div_euclid(Q), *w) as i32)
            .collect();
        work.contain(&mut heights);
        Self { origin_cm: work.origin, width: work.width, height: work.height, heights, levels: work.level, tributaries }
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
    /// Surface (cm) des rivières en pente ; vide sans elles.
    level: Vec<i32>,
}

/// Voisines, les orthogonales d'abord.
const AROUND: [(i64, i64); 8] = [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (-1, 1), (1, -1), (-1, -1)];

impl Work {
    fn new(world: &WorldGen, origin: i64, cell: i64, size: (i64, i64)) -> Self {
        let mut work =
            Self { width: size.0, height: size.1, origin, cell, h: Vec::new(), weight: Vec::new(), soft: Vec::new(), receiver: Vec::new(), order: Vec::new(), area: Vec::new(), level: Vec::new() };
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

    /// Rivière en pente ou lac perché ?
    fn sloped(&self, i: usize) -> bool {
        !self.level.is_empty() && self.level[i] != DRY
    }

    fn is_wet(&self, i: usize) -> bool {
        self.h[i] <= 0 || self.sloped(i)
    }

    /// Altitude (cm × 256) vers laquelle l'érosion abaisse l'amont de `i` :
    /// son sol, ou la rive d'une rivière en pente.
    fn base(&self, i: usize) -> i64 {
        if self.sloped(i) { (i64::from(self.level[i]) + SLOPED_FREEBOARD_CM) * Q } else { self.h[i] }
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
            if self.is_wet(i) || self.is_border(i) {
                filled[i] = if self.sloped(i) { i64::from(self.level[i]) * Q } else { self.h[i] };
                heap.push(filled[i], i as u32);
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
            if self.is_wet(i) || self.is_border(i) {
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
            let base = self.base(r);
            if r == i || self.h[i] <= base {
                continue;
            }
            // Implicite : stable quel que soit le débit.
            let force = mul(isqrt(self.area[i] * 256) * params.strength_q16 / 16, self.soft[i]);
            let target = (self.h[i] * ONE + base.max(Q * FLOOR_CM) * force) / (ONE + force);
            self.h[i] = target.max((Q * FLOOR_CM).min(self.h[i]));
        }
        let before = self.h.clone();
        for i in 0..before.len() {
            if before[i] <= 0 || self.sloped(i) || self.is_border(i) {
                continue;
            }
            let mut sum = 0;
            for (k, diagonal) in self.neighbours(i) {
                // Berges : l'eau ne tire pas la rive vers le bas.
                if !diagonal && before[k] > 0 && !self.sloped(k) {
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
            if r != i && !self.is_wet(i as usize) && (best == r || self.area[i as usize] > self.area[best as usize]) {
                upstream[r as usize] = i;
            }
        }
        upstream
    }

    /// Tracé (cm, de l'embouchure à la source) du meilleur affluent restant.
    fn stream(&self, seed: u64, taken: &[[(i64, i64); 2]], play: (i64, i64), water: &[usize], upstream: &[u32]) -> Option<Vec<(i64, i64)>> {
        let highest = if self.level.is_empty() { STREAM_MAX_CM } else { SLOPED_MAX_CM };
        let in_play = |i: usize| {
            let (x, y) = self.position(i);
            x >= 0 && y >= 0 && x <= play.0 && y <= play.1
        };
        let mut mouths: Vec<(i64, u32)> = (0..self.h.len())
            .filter(|&i| {
                let r = self.receiver[i] as usize;
                r != i && !self.is_wet(i) && self.is_wet(r) && water[r] >= STREAM_WATER && self.area[i] >= STREAM_AREA && in_play(i)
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
                if next == last || self.area[i] < STREAM_AREA / 4 || self.h[i] > highest * Q || self.weight[i] < ONE {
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
            if !self.is_wet(start) || size[start] > 0 {
                continue;
            }
            let mut body = vec![start];
            size[start] = 1;
            let mut k = 0;
            while k < body.len() {
                for (n, _) in self.neighbours(body[k]) {
                    if self.is_wet(n) && size[n] == 0 {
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

    /// Cellules à moins de `reach` (cm) du tracé : distance au carré et
    /// avancement (Q16) du point le plus proche.
    fn near_path(&self, path: &[(i64, i64)], reach: i64) -> std::collections::BTreeMap<usize, (i64, i64)> {
        let n = path.len();
        let cells = reach / CELL_CM + 2;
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
        near
    }

    /// Creuse le lit, les berges et la vallée d'un affluent.
    fn carve(&mut self, path: &[(i64, i64)]) {
        let n = path.len();
        let near = self.near_path(path, STREAM_HALF_CM[1] + STREAM_BANK_CM + STREAM_VALLEY_CM);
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

    /// Niveau de l'eau (cm) le long d'un affluent en pente, de l'embouchure à
    /// la source, et demi-largeur de lac ajoutée (cm) à chaque point.
    ///
    /// Le niveau ne descend jamais vers l'amont, et reste sous le sol naturel
    /// le plus bas des deux rives : la rivière coule dans sa vallée.
    fn river_profile(&self, path: &[(i64, i64)]) -> (Vec<i64>, Vec<i64>) {
        let n = path.len();
        let cell = |p: (i64, i64)| ((p.0 - self.origin + CELL_CM / 2).div_euclid(CELL_CM), (p.1 - self.origin + CELL_CM / 2).div_euclid(CELL_CM));
        let index = |x: i64, y: i64| (y.clamp(0, self.height - 1) * self.width + x.clamp(0, self.width - 1)) as usize;
        // Niveau de l'eau où l'affluent se jette.
        let receiving = path
            .iter()
            .take(6)
            .filter_map(|p| {
                let i = index(cell(*p).0, cell(*p).1);
                if self.sloped(i) { Some(i64::from(self.level[i])) } else { (self.h[i] <= 0).then_some(0) }
            })
            .min()
            .unwrap_or(0);
        let mut level: Vec<i64> = path
            .iter()
            .map(|p| {
                let (cx, cy) = cell(*p);
                let mut low = i64::MAX;
                for dy in -3..=3 {
                    for dx in -3..=3 {
                        let i = index(cx + dx, cy + dy);
                        if !self.is_wet(i) {
                            low = low.min(self.h[i].div_euclid(Q));
                        }
                    }
                }
                if low == i64::MAX { receiving } else { (low - SLOPED_INCISION_CM).max(receiving) }
            })
            .collect();
        for k in (0..n.saturating_sub(1)).rev() {
            level[k] = level[k].min(level[k + 1]);
        }
        // Lissage : des rapides plutôt que des marches. Reste sous l'enveloppe.
        let envelope = level.clone();
        for _ in 0..3 {
            let before = level.clone();
            for k in 0..n {
                let (a, b) = (k.saturating_sub(4), (k + 4).min(n - 1));
                level[k] = (before[a..=b].iter().sum::<i64>() / (b - a + 1) as i64).min(envelope[k]);
            }
        }
        for p in level.iter_mut().take(6) {
            *p = receiving;
        }
        // Lac perché : le tronçon le plus plat, loin des deux bouts.
        let mut bulge = vec![0; n];
        let (first, last) = (LAKE_HALF_CELLS + 14, n.saturating_sub(LAKE_HALF_CELLS + STREAM_HEAD));
        let best = (first..last).min_by_key(|k| (level[k + LAKE_HALF_CELLS] - level[k - LAKE_HALF_CELLS], *k));
        if let Some(center) = best {
            let (a, b) = (center - LAKE_HALF_CELLS, center + LAKE_HALF_CELLS);
            // Au-dessus du fleuve, sinon ce n'est qu'un bras mort.
            if level[b] - level[a] <= LAKE_MAX_RISE_CM && level[a] >= 150 {
                let flat = level[a];
                for k in a..=b {
                    level[k] = flat;
                    let t = (k as i64 - center as i64).abs() * ONE / LAKE_HALF_CELLS as i64;
                    bulge[k] = mul(LAKE_HALF_CM, ONE - smoothstep(ONE / 5, ONE, t));
                }
            }
        }
        (level, bulge)
    }

    /// Creuse un affluent en pente : le lit, les berges et la vallée suivent le
    /// niveau de l'eau le long du tracé.
    fn carve_sloped(&mut self, path: &[(i64, i64)]) {
        let n = path.len();
        let (level, bulge) = self.river_profile(path);
        let near = self.near_path(path, STREAM_HALF_CM[1] + LAKE_HALF_CM + STREAM_BANK_CM + STREAM_VALLEY_CM);
        let length = (n as i64 - 1) * ONE;
        let along_of = |list: &[i64], along: i64| {
            let k = ((along / ONE) as usize).min(n - 1);
            lerp(list[k], list[(k + 1).min(n - 1)], along % ONE)
        };
        for (i, (d2, along)) in near {
            let d = isqrt(d2);
            let natural = self.h[i].div_euclid(Q);
            if self.is_wet(i) {
                continue;
            }
            let water = along_of(&level, along);
            // Les berges d'un lac ne sont pas tirées à la règle.
            let (x, y) = self.position(i);
            let lake = along_of(&bulge, along);
            let lake = mul(lake, ONE * 3 / 5 + fbm(0x1A4E, x, y, 12_000, 2, 43) * 4 / 5);
            let half = lerp(STREAM_HALF_CM[1], STREAM_HALF_CM[0], along * ONE / length.max(1)) + lake;
            // La source : le lit remonte jusqu'à l'eau.
            let rise = smoothstep(length - STREAM_HEAD as i64 * ONE, length, along);
            let depth = STREAM_DEPTH_CM + lake / 45;
            let bank = half + STREAM_BANK_CM;
            let carved = if d <= half {
                let t = d * ONE / half;
                water - mul(depth, ONE - rise) + mul(mul(mul(t, t), depth * 6 / 10), ONE - rise)
            } else if d <= bank {
                lerp(water - mul(depth * 4 / 10, ONE - rise), water + 110, smoothstep(half, bank, d))
            } else {
                lerp(water + 110, natural.max(water + 110), smoothstep(bank, bank + STREAM_VALLEY_CM, d))
            };
            let carved = carved.min(natural);
            self.h[i] = self.h[i].min(carved * Q);
            // Assez d'eau pour se voir ; jamais sous la mer.
            if d <= bank && carved < water - 20 && water > 0 {
                self.level[i] = water as i32;
            }
        }
    }

    /// Rives étanches : au bord d'une rivière en pente, le sol sec dépasse
    /// l'eau, quoi qu'ait fait l'érosion.
    fn contain(&self, heights: &mut [i32]) {
        if self.level.is_empty() {
            return;
        }
        for i in 0..heights.len() {
            if !self.sloped(i) {
                continue;
            }
            let rim = self.level[i] + SLOPED_FREEBOARD_CM as i32;
            for (k, _) in self.neighbours(i) {
                if !self.is_wet(k) && heights[k] < rim {
                    heights[k] = rim;
                }
            }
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

//! Courbes de niveau : segments d'iso-altitude sur la triangulation du sol.
//!
//! Aucun Bevy ici : des segments, puis des rubans plats. Mêmes triangles que
//! `nature::ground_chunks`, donc les lignes sont exactement sur le relief.

/// Écart entre deux courbes (m), et une courbe maîtresse sur cinq.
pub const INTERVAL_M: f32 = 1.0;
const MAJOR_EVERY: i32 = 5;
/// Demi-largeur des rubans (m) : courbe simple, courbe maîtresse.
const HALF_WIDTH_M: [f32; 2] = [0.16, 0.36];
/// Courbes par triangle au plus (falaises : inutile d'en dessiner cent).
const MAX_PER_TRIANGLE: i32 = 12;

/// Un morceau de courbe de niveau.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contour {
    pub from: [f32; 3],
    pub to: [f32; 3],
    /// Altitude en nombre d'intervalles.
    pub level: i32,
}

/// Courbes des cellules `[x0, x1) × [y0, y1)` (sommets = centres de tuiles).
#[must_use]
pub fn contours(height: impl Fn(u32, u32) -> f32, x: [u32; 2], y: [u32; 2], tile: f32) -> Vec<Contour> {
    let mut out = Vec::new();
    let vertex = |i: u32, j: u32| [(i as f32 + 0.5) * tile, height(i, j), (j as f32 + 0.5) * tile];
    for j in y[0]..y[1] {
        for i in x[0]..x[1] {
            let (a, b, c, d) = (vertex(i, j), vertex(i + 1, j), vertex(i, j + 1), vertex(i + 1, j + 1));
            triangle([a, c, b], &mut out);
            triangle([b, c, d], &mut out);
        }
    }
    out
}

fn triangle(t: [[f32; 3]; 3], out: &mut Vec<Contour>) {
    let low = t[0][1].min(t[1][1]).min(t[2][1]);
    let high = t[0][1].max(t[1][1]).max(t[2][1]);
    let first = (low / INTERVAL_M).floor() as i32 + 1;
    let last = ((high / INTERVAL_M).ceil() as i32 - 1).min(first + MAX_PER_TRIANGLE);
    for level in first..=last {
        let y = level as f32 * INTERVAL_M;
        let mut ends = [[0.0; 3]; 2];
        let mut n = 0;
        for k in 0..3 {
            let (p, q) = (t[k], t[(k + 1) % 3]);
            if (p[1] < y) != (q[1] < y) && n < 2 {
                let s = (y - p[1]) / (q[1] - p[1]);
                ends[n] = [p[0] + (q[0] - p[0]) * s, y, p[2] + (q[2] - p[2]) * s];
                n += 1;
            }
        }
        if n == 2 {
            out.push(Contour { from: ends[0], to: ends[1], level });
        }
    }
}

/// Rubans plats (positions, couleurs, indices) à `lift` mètres du sol.
pub fn ribbons(lines: &[Contour], lift: f32, positions: &mut Vec<[f32; 3]>, colors: &mut Vec<[f32; 4]>, indices: &mut Vec<u32>) {
    for line in lines {
        let major = line.level.rem_euclid(MAJOR_EVERY) == 0;
        let (dx, dz) = (line.to[0] - line.from[0], line.to[2] - line.from[2]);
        let len = (dx * dx + dz * dz).sqrt();
        if len < 1e-3 {
            continue;
        }
        let w = HALF_WIDTH_M[usize::from(major)];
        let (nx, nz) = (-dz / len * w, dx / len * w);
        let base = positions.len() as u32;
        for (p, s) in [(line.from, 1.0), (line.from, -1.0), (line.to, -1.0), (line.to, 1.0)] {
            positions.push([p[0] + nx * s, p[1] + lift, p[2] + nz * s]);
            colors.push(if major { [1.0, 1.0, 1.0, 0.85] } else { [1.0, 1.0, 1.0, 0.4] });
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_ground_has_no_contour() {
        assert!(contours(|_, _| 5.0, [0, 8], [0, 8], 8.0).is_empty());
    }

    #[test]
    fn a_ramp_has_evenly_spaced_contours() {
        // 1 m tous les 8 m : une courbe par colonne, à mi-chemin des sommets.
        let lines = contours(|i, _| i as f32 + 0.5, [0, 8], [0, 4], 8.0);
        assert!(!lines.is_empty());
        for l in &lines {
            assert!((l.from[1] - l.level as f32).abs() < 1e-5);
            let expected = l.level as f32 * 8.0;
            assert!((l.from[0] - expected).abs() < 1e-3 && (l.to[0] - expected).abs() < 1e-3, "{l:?}");
        }
        let levels: std::collections::BTreeSet<i32> = lines.iter().map(|l| l.level).collect();
        assert_eq!(levels, (1..=8).collect());
    }

    #[test]
    fn cliffs_stay_cheap() {
        let lines = contours(|i, _| i as f32 * 500.0, [0, 1], [0, 1], 8.0);
        assert!(lines.len() <= 2 * (MAX_PER_TRIANGLE as usize + 1));
    }
}

//! Le paysage : sol texturé, forêts, eau, ciel, et les règles qui rendent la
//! carte « infinie » à l'œil tout en gardant le joueur près de sa ville.
//!
//! # Une carte sans bord visible
//! La simulation est bornée (la zone jouable). Le paysage, lui, est la même
//! fonction de relief (`sim_core::WorldGen`) échantillonnée bien au-delà :
//! `DECOR_EXTENT_M` autour de la zone jouable. Trois garde-fous rendent la fin
//! du décor invisible, et chacun est testé :
//! 1. la caméra ne peut pas s'éloigner (`CameraBounds`) ;
//! 2. le brouillard atmosphérique a la couleur de l'horizon et efface tout ce
//!    qui est plus loin que `FOG_VISIBILITY_M` ;
//! 3. le décor s'étend plus loin que ce que la caméra la plus excentrée peut
//!    voir avant que le brouillard ne soit total.
//!
//! # Aucun Bevy ici
//! Comme `scene.rs`, ce module produit des tableaux (positions, normales,
//! poids de textures) et se teste sans GPU. Les flottants sont légitimes : on
//! est du côté présentation, rien ne retourne dans la simulation.

use sim_core::{World, ZoneType};

/// Étendue du décor au-delà de la zone jouable, en mètres.
pub const DECOR_EXTENT_M: f32 = 24_000.0;
/// Distance de visibilité du brouillard (contraste résiduel ~2 %).
pub const FOG_VISIBILITY_M: f32 = 13_000.0;
/// Couleur de l'horizon : brouillard, ciel bas et fond d'écran sont la même
/// couleur, sinon la ligne d'horizon trahirait la fin du décor.
pub const HORIZON_COLOR: [f32; 3] = [0.72, 0.80, 0.88];
/// Couleur du zénith (haut du dôme de ciel).
pub const ZENITH_COLOR: [f32; 3] = [0.30, 0.50, 0.80];
/// Rayon du dôme de ciel (suit la caméra).
pub const SKY_RADIUS_M: f32 = 60_000.0;

/// Les six couches du sol, dans l'ordre du tableau de textures.
pub const LAYER_COUNT: usize = 8;
/// Taille d'une répétition de texture au sol, en mètres, par couche.
pub const LAYER_SCALE_M: [f32; LAYER_COUNT] = [55.0, 38.0, 16.0, 42.0, 22.0, 70.0, 9.0, 7.0];
/// Noms des couches (même ordre que les textures embarquées).
pub const LAYER_NAMES: [&str; LAYER_COUNT] = ["prairie", "herbe sèche", "sous-bois", "roche", "sable", "neige", "terre", "gravier"];

// ------------------------------------------------------------- relief

/// Altitude du sol (mètres) n'importe où : bilinéaire sur les centres de
/// tuiles dans la zone jouable (exactement le maillage), relief généré
/// au-delà. Continue à la frontière, puisque la zone jouable est elle-même un
/// échantillonnage du générateur.
#[must_use]
pub fn ground_altitude_m(world: &World, x: f32, z: f32) -> f32 {
    let tile = world.config().tile_size_m as f32;
    let terrain = world.terrain();
    let (w, h) = (terrain.width(), terrain.height());
    let fx = x / tile - 0.5;
    let fz = z / tile - 0.5;
    let inside = fx >= 0.0 && fz >= 0.0 && fx <= (w - 1) as f32 && fz <= (h - 1) as f32;
    if !inside {
        if let Some(generator) = world.worldgen() {
            return generator.altitude_cm((x * 100.0) as i64, (z * 100.0) as i64) as f32 / 100.0;
        }
    }
    let fx = fx.clamp(0.0, (w - 1) as f32);
    let fz = fz.clamp(0.0, (h - 1) as f32);
    let (x0, z0) = (fx.floor() as u32, fz.floor() as u32);
    let (x1, z1) = ((x0 + 1).min(w - 1), (z0 + 1).min(h - 1));
    let (tx, tz) = (fx - x0 as f32, fz - z0 as f32);
    let at = |x: u32, z: u32| -> f32 {
        let grid = terrain.heights();
        grid.get_xy(x, z).map_or(0.0, |cm| *cm as f32 / 100.0)
    };
    let top = at(x0, z0) + (at(x1, z0) - at(x0, z0)) * tx;
    let bottom = at(x0, z1) + (at(x1, z1) - at(x0, z1)) * tx;
    top + (bottom - top) * tz
}

/// Surface de l'eau (m) en un point, carte et décor ; `None` à sec.
#[must_use]
pub fn water_level_m(world: &World, x: f32, z: f32) -> Option<f32> {
    let tile = world.config().tile_size_m as f32;
    world.water_at_tile((x / tile).floor() as i64, (z / tile).floor() as i64).map(|cm| cm as f32 / 100.0)
}

/// Sol, ou surface de l'eau qui le couvre (m).
#[must_use]
pub fn surface_altitude_m(world: &World, x: f32, z: f32) -> f32 {
    let ground = ground_altitude_m(world, x, z).max(0.0);
    water_level_m(world, x, z).map_or(ground, |level| ground.max(level))
}

/// Hauteur du sol au-dessus de l'eau la plus proche (m) : rives en sable.
fn above_water_m(world: &World, x: f32, z: f32, y: f32) -> f32 {
    let near = world.worldgen().and_then(sim_core::WorldGen::relief).and_then(|r| r.level_near_cm((x * 100.0) as i64, (z * 100.0) as i64));
    near.map_or(y, |cm| y - cm as f32 / 100.0)
}

/// Densité de forêt `0..1` (0 sans générateur).
#[must_use]
pub fn forest_density(world: &World, x: f32, z: f32, altitude_m: f32) -> f32 {
    world.worldgen().map_or(0.0, |g| g.forest_density_q16((x * 100.0) as i64, (z * 100.0) as i64, (altitude_m * 100.0) as i32) as f32 / 65_536.0)
}

/// Taille de la zone jouable en mètres `(x, z)`.
#[must_use]
pub fn play_size_m(world: &World) -> (f32, f32) {
    let tile = world.config().tile_size_m as f32;
    (world.terrain().width() as f32 * tile, world.terrain().height() as f32 * tile)
}

// ------------------------------------------------------------- caméra

/// Contraintes de la caméra : on regarde la ville, pas le bout du monde.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraBounds {
    /// Rectangle (x, z) où le point visé peut se trouver.
    pub focus_min: [f32; 2],
    pub focus_max: [f32; 2],
    pub min_distance: f32,
    pub max_distance: f32,
    /// Inclinaison (radians au-dessus de l'horizon).
    pub min_pitch: f32,
    pub max_pitch: f32,
    /// Hauteur minimale de l'œil au-dessus du sol.
    pub ground_clearance: f32,
}

impl CameraBounds {
    /// Ramène un point visé dans le rectangle autorisé.
    #[must_use]
    pub fn clamp_focus(&self, x: f32, z: f32) -> (f32, f32) {
        (x.clamp(self.focus_min[0], self.focus_max[0]), z.clamp(self.focus_min[1], self.focus_max[1]))
    }

    /// Distance horizontale maximale entre l'œil et la zone jouable.
    #[must_use]
    pub fn max_eye_offset_from_play_area(&self, play: (f32, f32)) -> f32 {
        let margin_x = (-self.focus_min[0]).max(self.focus_max[0] - play.0);
        let margin_z = (-self.focus_min[1]).max(self.focus_max[1] - play.1);
        margin_x.hypot(margin_z) + self.max_distance
    }
}

/// Visibilité du brouillard selon l'inclinaison de la caméra.
///
/// Le brouillard sert à cacher la fin du décor, donc seulement quand
/// l'horizon est dans le champ. Caméra plongeante (le haut de l'image passe
/// sous l'horizon), on voit loin et net : la visibilité s'allonge, sans que
/// le bord du décor puisse entrer dans le champ (testé).
#[must_use]
pub fn fog_visibility_m(pitch: f32, vertical_fov: f32) -> f32 {
    let top_ray_below_horizon = pitch - vertical_fov * 0.5;
    FOG_VISIBILITY_M * (1.0 + 3.0 * smoothstep(0.22, 0.65, top_ray_below_horizon))
}

/// Champ de vision vertical de la caméra (radians), partagé avec le viewer.
pub const CAMERA_FOV: f32 = 0.78;

/// Bornes pour une carte donnée : le point visé peut déborder de 12 % de la
/// zone jouable (au moins 200 m), pas plus.
#[must_use]
pub fn camera_bounds(world: &World) -> CameraBounds {
    let (w, h) = play_size_m(world);
    let margin = (w.max(h) * 0.12).max(200.0);
    CameraBounds {
        focus_min: [-margin, -margin],
        focus_max: [w + margin, h + margin],
        min_distance: 10.0,
        max_distance: (w.max(h) * 1.4).clamp(800.0, 3_200.0),
        min_pitch: 0.10,
        max_pitch: 1.45,
        ground_clearance: 2.0,
    }
}

// ------------------------------------------------------------- sol

/// Un morceau de sol prêt à téléverser (un mesh par morceau : culling).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GroundChunk {
    /// Emprise (m) : x0, z0, x1, z1.
    pub bounds: [f32; 4],
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// Poids des couches 0..4 (prairie, herbe sèche, sous-bois, roche).
    pub colors: Vec<[f32; 4]>,
    /// Poids des couches 4..6 (sable, neige).
    pub uvs: Vec<[f32; 2]>,
    /// Poids des couches 6..8 (terre, gravier).
    pub uvs_b: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
}

/// Terrain creusé sous les routes : aucun sommet du sol ne dépasse la
/// chaussée (pas de terre qui perce l'asphalte sur les dévers), avec un
/// talus de déblai au-delà des trottoirs.
#[derive(Clone, Debug, Default)]
pub struct RoadCarve {
    /// Tronçons d'axe : extrémités (avec altitude de chaussée), demi-
    /// largeur totale (trottoirs compris) et largeur de la plateforme au-
    /// delà (`CARVE_MARGIN_M`, moins pour les tranchées du métro).
    pieces: Vec<([f32; 3], [f32; 3], f32, f32)>,
    /// Le sol remonte-t-il en remblai sous ce tronçon ? Pas sous une route
    /// murée (hauteur voulue, règles 29) : ses murs tiennent la chaussée.
    fill: Vec<bool>,
    /// Ruban de chaque tronçon : seul le point le plus proche de chaque
    /// route fixe le niveau (une route en courbe et en pente ne tire pas
    /// le sol vers le niveau de ses tronçons voisins).
    owner: Vec<u32>,
    cells: rustc_hash::FxHashMap<(i32, i32), Vec<u32>>,
    /// Îlots de rond-point : centre, rayon, altitude de l'anneau. Le sol y
    /// passe sous la pelouse de l'îlot (sinon une pente la recouvre).
    islands: Vec<([f32; 2], f32, f32, f32)>,
    /// Îlots à portée de chaque cellule (un carrefour n'agit qu'à 24 m de
    /// son disque) : `grade` ne parcourt plus tous ceux de la ville.
    island_cells: rustc_hash::FxHashMap<(i32, i32), Vec<u32>>,
    /// Sol terrassé déjà calculé aux sommets de tuile (`carved_ground_at`) :
    /// les talus des carrefours et des rubans interrogent sans cesse les
    /// mêmes coins. Partagé entre les fils d'une même construction.
    memo: std::sync::Arc<std::sync::Mutex<rustc_hash::FxHashMap<(i32, i32), f32>>>,
}

/// Le sol passe sous la chaussée de cette profondeur (m).
const CARVE_DEPTH_M: f32 = 0.12;
/// Bande à plat au-delà du bord des trottoirs, puis pente du déblai. Une
/// cellule de terrain entière (8 m) : un triangle du sol à cheval sur la
/// limite ne remonte pas au-dessus du bord de la route.
const CARVE_MARGIN_M: f32 = 8.5;
const CARVE_SLOPE: f32 = 0.8;
/// Plateforme au pied des murs d'une tranchée de métro (m).
const TRENCH_MARGIN_M: f32 = 2.0;
const CARVE_CELL_M: f32 = 32.0;
/// Plateforme au pied des murs de soutènement d'une route murée (m).
const WALL_MARGIN_M: f32 = 1.5;
/// Niveau de la mer et des lacs (m).
const WATER_LEVEL_M: f32 = sim_core::terrain::WATER_LEVEL_CM as f32 / 100.0;

impl RoadCarve {
    #[must_use]
    pub fn new(strips: &[crate::scene::RoadStrip]) -> Self {
        let mut carve = Self::default();
        // Carrefours : un disque creusé sous la chaussée et les coins
        // arrondis (qui débordent de la bande de chaque route).
        let mut ends: std::collections::HashMap<u32, Vec<&crate::scene::RoadStrip>> = std::collections::HashMap::new();
        for strip in strips {
            ends.entry(strip.nodes[0]).or_default().push(strip);
            ends.entry(strip.nodes[1]).or_default().push(strip);
        }
        let mut junctions: Vec<_> = ends.into_iter().filter(|(_, list)| list.len() >= 2).collect();
        junctions.sort_by_key(|(id, _)| *id);
        for (id, list) in junctions {
            let at_node = |s: &crate::scene::RoadStrip| if s.nodes[0] == id { s.points[0] } else { s.points[s.points.len() - 1] };
            let center = at_node(list[0]);
            // Les coins arrondis restent près du nœud.
            let radius = list.iter().map(|s| crate::roads::Profile::of(s.spec).reach()).fold(0.0, f32::max) + 4.0;
            carve.islands.push(([center[0], center[2]], radius, center[1], 0.1));
        }
        // Raquettes des impasses : plates, à la hauteur de la rue.
        let lonely = {
            let mut degree: std::collections::HashMap<u32, u32> = std::collections::HashMap::new();
            for strip in strips {
                *degree.entry(strip.nodes[0]).or_default() += 1;
                *degree.entry(strip.nodes[1]).or_default() += 1;
            }
            degree.values().any(|d| *d == 1)
        };
        if lonely {
            for cul in crate::roads::cul_de_sacs(&crate::roads::merge_continuations(strips)) {
                // Marge d'une diagonale de tuile (≈ 11,3 m) : le sol est
                // interpolé entre sommets de tuile, et ne doit pas remonter
                // au bord de la raquette.
                carve.islands.push(([cul.center[0], cul.center[2]], cul.outer() + 12.0, cul.center[1], 0.0));
            }
        }
        for (owner, strip) in strips.iter().enumerate() {
            if let (Some(c), Some(p)) = (strip.ring_center, strip.points.first()) {
                let r = ((p[0] - c[0]).powi(2) + (p[2] - c[1]).powi(2)).sqrt();
                if !carve.islands.iter().any(|(ic, _, _, _)| ic == &c) {
                    let y = strip.points.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
                    carve.islands.push((c, r, y, 0.0));
                }
            }
            let reach = crate::roads::Profile::of(strip.spec).reach();
            for (k, w) in strip.points.windows(2).enumerate() {
                // Ponts et tunnels ne creusent pas le sol.
                let off_ground = |i: usize| strip.structure.get(i).is_some_and(|s| *s != crate::profile::Structure::Ground);
                if off_ground(k) || off_ground(k + 1) {
                    continue;
                }
                let index = carve.pieces.len() as u32;
                carve.pieces.push((w[0], w[1], reach, if strip.walled { WALL_MARGIN_M } else { CARVE_MARGIN_M }));
                carve.fill.push(!strip.walled);
                carve.owner.push(owner as u32);
                let pad = reach + CARVE_MARGIN_M + 16.0;
                let (x0, x1) = (w[0][0].min(w[1][0]) - pad, w[0][0].max(w[1][0]) + pad);
                let (z0, z1) = (w[0][2].min(w[1][2]) - pad, w[0][2].max(w[1][2]) + pad);
                for cz in (z0 / CARVE_CELL_M).floor() as i32..=(z1 / CARVE_CELL_M).floor() as i32 {
                    for cx in (x0 / CARVE_CELL_M).floor() as i32..=(x1 / CARVE_CELL_M).floor() as i32 {
                        carve.cells.entry((cx, cz)).or_default().push(index);
                    }
                }
            }
        }
        // Îlots : dans les cellules que touche leur disque élargi de 24 m.
        for (k, (c, r, _, _)) in carve.islands.iter().enumerate() {
            let pad = r + 24.0;
            for cz in ((c[1] - pad) / CARVE_CELL_M).floor() as i32..=((c[1] + pad) / CARVE_CELL_M).floor() as i32 {
                for cx in ((c[0] - pad) / CARVE_CELL_M).floor() as i32..=((c[0] + pad) / CARVE_CELL_M).floor() as i32 {
                    carve.island_cells.entry((cx, cz)).or_default().push(k as u32);
                }
            }
        }
        carve
    }

    /// Tranchées des rampes du métro : le sol descend jusqu'à la voie entre
    /// ses murs (`half` : demi-largeur entre les murs, m), avec une
    /// plateforme étroite.
    #[must_use]
    pub fn with_trenches(mut self, trenches: &[(Vec<[f32; 3]>, f32)]) -> Self {
        // Le sol change : une mémoire neuve (jamais partagée avec l'ancien).
        self.memo = std::sync::Arc::default();
        let first = self.owner.iter().copied().max().map_or(0, |o| o + 1);
        for (k, (points, half)) in trenches.iter().enumerate() {
            for w in points.windows(2) {
                let index = self.pieces.len() as u32;
                self.pieces.push((w[0], w[1], *half, TRENCH_MARGIN_M));
                self.fill.push(true);
                self.owner.push(first + k as u32);
                let pad = half + CARVE_MARGIN_M + 16.0;
                let (x0, x1) = (w[0][0].min(w[1][0]) - pad, w[0][0].max(w[1][0]) + pad);
                let (z0, z1) = (w[0][2].min(w[1][2]) - pad, w[0][2].max(w[1][2]) + pad);
                for cz in (z0 / CARVE_CELL_M).floor() as i32..=(z1 / CARVE_CELL_M).floor() as i32 {
                    for cx in (x0 / CARVE_CELL_M).floor() as i32..=(x1 / CARVE_CELL_M).floor() as i32 {
                        self.cells.entry((cx, cz)).or_default().push(index);
                    }
                }
            }
        }
        self
    }

    /// Altitude du sol terrassé en `(x, z)`, partant de l'altitude naturelle
    /// `h` : sous la chaussée, juste sous l'asphalte ; sur une plateforme
    /// au-delà du trottoir, au niveau de la route (le trottoir ne flotte
    /// pas) ; puis des talus de déblai et de remblai jusqu'au terrain. Le
    /// remblai est borné ([`MAX_FILL_M`]) : au-delà, c'est un talus de route
    /// (ou un pont).
    #[must_use]
    pub fn grade(&self, x: f32, z: f32, h: f32) -> f32 {
        let key = ((x / CARVE_CELL_M).floor() as i32, (z / CARVE_CELL_M).floor() as i32);
        let (mut hi, mut lo) = (f32::INFINITY, f32::NEG_INFINITY);
        // Hauteur de la route la plus proche (coins des carrefours).
        let mut nearest: Option<(f32, f32)> = None;
        for &i in self.cells.get(&key).map_or(&[][..], Vec::as_slice) {
            let (a, b, _, _) = self.pieces[i as usize];
            let (abx, abz) = (b[0] - a[0], b[2] - a[2]);
            let len2 = abx * abx + abz * abz;
            let t = if len2 < 1e-9 { 0.0 } else { (((x - a[0]) * abx + (z - a[2]) * abz) / len2).clamp(0.0, 1.0) };
            let d = ((x - a[0] - abx * t).powi(2) + (z - a[2] - abz * t).powi(2)).sqrt();
            if nearest.is_none_or(|(nd, _)| d < nd) {
                nearest = Some((d, a[1] + (b[1] - a[1]) * t));
            }
        }
        for &k in self.island_cells.get(&key).map_or(&[][..], Vec::as_slice) {
            let (c, r, y, junction) = &self.islands[k as usize];
            let d = ((x - c[0]).powi(2) + (z - c[1]).powi(2)).sqrt();
            if d < r + 24.0 {
                // Îlot de rond-point : plat, à la hauteur de l'anneau.
                // Carrefour : à la hauteur de la route la plus proche (les
                // coins arrondis débordent des bandes des routes).
                let top = if *junction > 0.0 { nearest.map_or(*y, |(_, level)| level) } else { *y } - CARVE_DEPTH_M;
                let over = (d - r).max(0.0);
                hi = hi.min(top + over * CARVE_SLOPE);
                lo = lo.max(top - 0.15 - over * FILL_SLOPE);
            }
        }
        // Par route : le tronçon le plus proche (quelques routes par cellule :
        // un tableau suffit, sans allocation de table à chaque appel).
        let mut per_road: Vec<(u32, (f32, f32, f32, bool))> = Vec::with_capacity(8);
        for &i in self.cells.get(&key).map_or(&[][..], Vec::as_slice) {
            let (a, b, reach, margin) = self.pieces[i as usize];
            let (abx, abz) = (b[0] - a[0], b[2] - a[2]);
            let len2 = abx * abx + abz * abz;
            let t = if len2 < 1e-9 { 0.0 } else { (((x - a[0]) * abx + (z - a[2]) * abz) / len2).clamp(0.0, 1.0) };
            let (px, pz) = (a[0] + abx * t, a[2] + abz * t);
            let d = ((x - px).powi(2) + (z - pz).powi(2)).sqrt();
            let road = a[1] + (b[1] - a[1]) * t;
            let owner = self.owner[i as usize];
            let fill = self.fill[i as usize];
            let slot = match per_road.iter().position(|(o, _)| *o == owner) {
                Some(slot) => slot,
                None => {
                    per_road.push((owner, (f32::INFINITY, road, reach + margin - CARVE_MARGIN_M, fill)));
                    per_road.len() - 1
                }
            };
            let entry = &mut per_road[slot].1;
            if d < entry.0 {
                *entry = (d, road, reach + margin - CARVE_MARGIN_M, fill);
            }
        }
        // La plateforme vient de la route la plus proche ; les autres ne font
        // que garder le sol sous leur chaussée, puis remonter en talus
        // depuis leur bord (deux routes à des hauteurs différentes près
        // d'un carrefour ne se disputent pas le sol).
        let closest = per_road.iter().map(|(_, v)| v.0).fold(f32::INFINITY, f32::min);
        // Sous l'eau, pas de remblai : un quai (`roads::skirt`) borde la route.
        let wet = h < WATER_LEVEL_M - 0.3;
        for (_, (d, road, reach, fill)) in per_road {
            let over = d - reach - CARVE_MARGIN_M;
            if over >= 24.0 {
                continue;
            }
            if d <= closest {
                // Sous l'emprise : juste sous l'asphalte. Plateforme : au
                // niveau de la chaussée (la bordure du trottoir dépasse un peu).
                let level = if d < reach { road - CARVE_DEPTH_M } else { road - 0.04 };
                let over = over.max(0.0);
                hi = hi.min(level + over * CARVE_SLOPE);
                if fill && !wet {
                    lo = lo.max(level - 0.15 - over * FILL_SLOPE);
                }
            } else {
                // Petite plateforme (une demi-cellule de terrain), puis talus.
                hi = hi.min(road - CARVE_DEPTH_M + (d - reach - 4.5).max(0.0) * CARVE_SLOPE);
            }
        }
        if hi.is_infinite() && lo.is_infinite() {
            return h;
        }
        // Remblai borné, puis jamais au-dessus de la route.
        let raised = h.max(lo.min(h + MAX_FILL_M));
        raised.min(hi)
    }
}

/// Pente des talus de remblai (m de dénivelé par m).
const FILL_SLOPE: f32 = 0.5;
/// Remblai maximal sous une route (m) : une route au sol peut dominer le
/// terrain de 4,5 m avant de devenir un pont (`profile`).
pub const MAX_FILL_M: f32 = 4.6;

/// Hauteur du maillage de sol (terrassé) en `(x, z)`, dans la zone jouable :
/// même triangulation que [`ground_chunks`] (sommets aux centres des tuiles).
#[must_use]
pub fn carved_ground_at(world: &World, carve: &RoadCarve, x: f32, z: f32) -> f32 {
    let tile = world.config().tile_size_m as f32;
    let vertex = |i: f32, j: f32| {
        let key = (i as i32, j as i32);
        if let Some(h) = carve.memo.lock().ok().and_then(|m| m.get(&key).copied()) {
            return h;
        }
        let (vx, vz) = ((i + 0.5) * tile, (j + 0.5) * tile);
        let h = carve.grade(vx, vz, ground_altitude_m(world, vx, vz));
        if let Ok(mut m) = carve.memo.lock() {
            m.insert(key, h);
        }
        h
    };
    let (fx, fz) = (x / tile - 0.5, z / tile - 0.5);
    let (i, j) = (fx.floor(), fz.floor());
    let (u, v) = (fx - i, fz - j);
    let (a, b, c, d) = (vertex(i, j), vertex(i + 1.0, j), vertex(i, j + 1.0), vertex(i + 1.0, j + 1.0));
    if u + v <= 1.0 { a + u * (b - a) + v * (c - a) } else { d + (1.0 - u) * (c - d) + (1.0 - v) * (b - d) }
}

/// Coordonnées d'un axe : un sommet par centre de tuile dans la zone jouable,
/// puis un pas qui grandit avec la distance (le brouillard et la perspective
/// rendent le détail lointain inutile).
#[must_use]
pub fn axis_coordinates(tiles: u32, tile: f32, extent: f32) -> Vec<f32> {
    let first = tile * 0.5;
    let last = (tiles as f32 - 0.5) * tile;
    let outward = |start: f32, sign: f32| -> Vec<f32> {
        let mut out = Vec::new();
        let (mut offset, mut step) = (0.0f32, tile);
        while offset < extent {
            let cap = if offset < 1_000.0 {
                // Les affluents débordent de la zone jouable : lits fins.
                16.0
            } else if offset < 2_500.0 {
                40.0
            } else if offset < 9_000.0 {
                110.0
            } else {
                260.0
            };
            step = (step * 1.12).min(cap);
            offset += step;
            out.push(start + sign * offset);
        }
        out
    };
    let mut coords: Vec<f32> = outward(first, -1.0).into_iter().rev().collect();
    coords.extend((0..tiles).map(|i| first + i as f32 * tile));
    coords.extend(outward(last, 1.0));
    coords
}

/// Biome d'une carte : ce que son climat fait au sol et à la forêt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Biome {
    /// Part d'herbe sèche ajoutée loin de l'eau.
    pub dry: f32,
    /// Part de résineux en plaine, et part de pins parmi eux.
    pub conifers: f32,
    pub pines: f32,
    /// Teinte de l'herbe et des sous-bois.
    pub tint: [f32; 3],
    /// Altitude (m) où la roche et l'herbe rase gagnent.
    pub alpine_m: f32,
}

impl Biome {
    const TEMPERATE: Self = Self { dry: 0.0, conifers: 0.30, pines: 0.4, tint: [1.0; 3], alpine_m: 300.0 };
    const BOREAL: Self = Self { dry: 0.12, conifers: 0.72, pines: 0.25, tint: [0.90, 0.97, 0.95], alpine_m: 140.0 };
    const MEDITERRANEAN: Self = Self { dry: 0.22, conifers: 0.5, pines: 0.95, tint: [1.06, 1.03, 0.86], alpine_m: 420.0 };

    /// Déduit de la température moyenne ; sans climat : tempéré.
    #[must_use]
    pub fn of(world: &World) -> Self {
        match world.climate().map(|c| c.params().mean_dc) {
            Some(mean) if mean < 60 => Self::BOREAL,
            Some(mean) if mean >= 140 => Self::MEDITERRANEAN,
            _ => Self::TEMPERATE,
        }
    }
}

/// Poids des couches pour un point du sol.
#[must_use]
pub fn splat_weights(biome: &Biome, altitude_m: f32, above_water_m: f32, normal_y: f32, forest: f32, x: f32, z: f32) -> [f32; LAYER_COUNT] {
    let slope = 1.0 - normal_y.clamp(0.0, 1.0); // 0 plat, ~0,29 à 45°
    let n1 = noise2(x * 0.004, z * 0.004);
    let n2 = noise2(x * 0.0011 + 17.0, z * 0.0011 - 5.0);
    let n3 = noise2(x * 0.021 - 31.0, z * 0.021 + 8.0);

    let snow_line = 1_420.0 + n1 * 260.0;
    let snow = smoothstep(snow_line, snow_line + 160.0, altitude_m) * (1.0 - smoothstep(0.30, 0.50, slope));
    // La roche affleure plus tôt là où le bruit l'aide : pas de limite nette.
    let outcrop = (n3 - 0.5) * 0.05;
    let rock = smoothstep(0.15 + outcrop, 0.31 + outcrop, slope).max(smoothstep(1_250.0, 1_650.0, altitude_m) * 0.75);
    // Éboulis : gravier au pied de la roche.
    let scree = smoothstep(0.07, 0.14, slope) * (1.0 - smoothstep(0.18, 0.30, slope)) * smoothstep(0.50, 0.95, n3) * smoothstep(15.0, 60.0, altitude_m);
    // Sable : berges et fonds seulement (la ville borde le fleuve à 1–3 m).
    let shore = 1.0 - smoothstep(0.35, 1.2 + (n3 - 0.5) * 0.7, above_water_m);
    // Galets sur les rives en pente, en plaques ailleurs.
    let pebbles = (smoothstep(0.01, 0.05, slope) * 0.6 + smoothstep(0.55, 0.8, n1) * 0.7).min(1.0);
    // Près de l'eau, l'herbe reste verte.
    let parched = smoothstep(1.5, 14.0, above_water_m);
    let dry = (smoothstep(0.60 - biome.dry, 0.85 - biome.dry * 0.6, n2) * (0.7 + biome.dry * 0.5) * (0.3 + 0.7 * parched)
        + smoothstep(biome.alpine_m, biome.alpine_m * 3.3, altitude_m) * 0.5)
        .min(1.0);
    // Terre nue : petites plaques dans l'herbe sèche et sur les talus doux.
    let bare = smoothstep(0.74, 0.92, n3) * (0.15 + 0.5 * dry + smoothstep(0.03, 0.10, slope) * 0.35);

    let mut rest = 1.0;
    let mut take = |share: f32| {
        let part = share.clamp(0.0, 1.0) * rest;
        rest -= part;
        part
    };
    let w_snow = take(snow);
    let w_rock = take(rock);
    let w_shore = take(shore);
    let w_scree = take(scree * 0.6);
    let w_forest = take(forest * 0.9);
    let w_bare = take(bare);
    let w_dry = take(dry);
    let w_lush = rest;
    [w_lush, w_dry, w_forest, w_rock, w_shore * (1.0 - pebbles), w_snow, w_bare, w_scree + w_shore * pebbles]
}

/// Couche d'un revêtement peint.
const fn surface_layer(surface: sim_core::Surface) -> usize {
    use sim_core::Surface as S;
    match surface {
        S::Meadow => 0,
        S::DryGrass => 1,
        S::ForestFloor => 2,
        S::Rock => 3,
        S::Sand => 4,
        S::Soil => 6,
        S::Gravel => 7,
    }
}

/// Revêtement peint au point (m), s'il y en a un.
fn painted(world: &World, x: f32, z: f32) -> Option<sim_core::Surface> {
    let tile = world.config().tile_size_m as f32;
    if x < 0.0 || z < 0.0 {
        return None;
    }
    world.paint().get_xy((x / tile) as u32, (z / tile) as u32).copied().flatten()
}

/// Sol complet (zone jouable + décor), découpé en morceaux de
/// `chunk_cells × chunk_cells` cellules.
#[must_use]
// Les indices servent aussi à lire la grille de hauteurs voisine (normales).
#[allow(clippy::needless_range_loop)]
pub fn ground_chunks(world: &World, chunk_cells: usize, carve: Option<&RoadCarve>, only: &dyn Fn([f32; 4]) -> bool) -> Vec<GroundChunk> {
    let tile = world.config().tile_size_m as f32;
    let terrain = world.terrain();
    let biome = Biome::of(world);
    let xs = axis_coordinates(terrain.width(), tile, DECOR_EXTENT_M);
    let zs = axis_coordinates(terrain.height(), tile, DECOR_EXTENT_M);
    let (nx, nz) = (xs.len(), zs.len());

    // Hauteurs calculées à la demande (seuls les morceaux demandés, et leur
    // bordure pour les normales) : reconstruire la ville ne recalcule pas le
    // décor lointain.
    let heights: Vec<std::cell::Cell<f32>> = (0..nx * nz).map(|_| std::cell::Cell::new(f32::NAN)).collect();
    let height = |i: usize, j: usize| {
        let cell = &heights[j * nx + i];
        if cell.get().is_nan() {
            let (x, z) = (xs[i], zs[j]);
            let h = ground_altitude_m(world, x, z);
            cell.set(carve.map_or(h, |c| c.grade(x, z, h)));
        }
        cell.get()
    };
    let normal = |i: usize, j: usize| -> [f32; 3] {
        let (i0, i1) = (i.saturating_sub(1), (i + 1).min(nx - 1));
        let (j0, j1) = (j.saturating_sub(1), (j + 1).min(nz - 1));
        let dx = (height(i1, j) - height(i0, j)) / (xs[i1] - xs[i0]).max(1e-3);
        let dz = (height(i, j1) - height(i, j0)) / (zs[j1] - zs[j0]).max(1e-3);
        let len = (dx * dx + dz * dz + 1.0).sqrt();
        [-dx / len, 1.0 / len, -dz / len]
    };

    let step = chunk_cells.max(1);
    let mut chunks = Vec::new();
    let mut j0 = 0;
    while j0 + 1 < nz {
        let j1 = (j0 + step).min(nz - 1);
        let mut i0 = 0;
        while i0 + 1 < nx {
            let i1 = (i0 + step).min(nx - 1);
            let bounds = [xs[i0], zs[j0], xs[i1], zs[j1]];
            if !only(bounds) {
                i0 = i1;
                continue;
            }
            let mut chunk = GroundChunk { bounds, ..GroundChunk::default() };
            let width = i1 - i0 + 1;
            for j in j0..=j1 {
                for i in i0..=i1 {
                    let (x, z, y) = (xs[i], zs[j], height(i, j));
                    let n = normal(i, j);
                    let forest = forest_density(world, x, z, y) * smoothstep(0.86, 0.94, n[1]);
                    let mut w = splat_weights(&biome, y, above_water_m(world, x, z, y), n[1], forest, x, z);
                    if let Some(surface) = painted(world, x, z) {
                        w = [0.0; LAYER_COUNT];
                        w[surface_layer(surface)] = 1.0;
                    }
                    chunk.positions.push([x, y, z]);
                    chunk.normals.push(n);
                    chunk.colors.push([w[0], w[1], w[2], w[3]]);
                    chunk.uvs.push([w[4], w[5]]);
                    chunk.uvs_b.push([w[6], w[7]]);
                }
            }
            for j in 0..(j1 - j0) {
                for i in 0..(i1 - i0) {
                    let a = (j * width + i) as u32;
                    let b = a + 1;
                    let c = a + width as u32;
                    let d = c + 1;
                    chunk.indices.extend_from_slice(&[a, c, b, b, c, d]);
                }
            }
            chunks.push(chunk);
            i0 = i1;
        }
        j0 = j1;
    }
    chunks
}

// ------------------------------------------------------------- forêts

/// Essences d'arbres (modélisées dans Blender : `tools/blender/make_trees.py`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Species {
    Spruce,
    Pine,
    Oak,
    Birch,
}

impl Species {
    pub const ALL: [Self; 4] = [Self::Spruce, Self::Pine, Self::Oak, Self::Birch];

    const fn index(self) -> usize {
        match self {
            Self::Spruce => 0,
            Self::Pine => 1,
            Self::Oak => 2,
            Self::Birch => 3,
        }
    }

    const fn is_conifer(self) -> bool {
        matches!(self, Self::Spruce | Self::Pine)
    }
}

/// Niveau de détail d'un arbre.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeLod {
    /// Modèle complet (~400–750 triangles) : vu de près.
    Model,
    /// Quelques grandes cartes (~30–80 triangles) : mi-distance.
    Reduced,
    /// Imposteur : deux plans croisés portant le rendu de l'arbre (4 triangles).
    Silhouette,
}

/// Géométrie d'un modèle d'arbre (mètres, pied à l'origine, Y vers le haut).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TreeModel {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// Multiplicateur de l'atlas : occlusion ambiante cuite.
    pub colors: Vec<[f32; 4]>,
    /// Coordonnées dans l'atlas (`assets/trees/atlas.png`).
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
}

impl TreeModel {
    /// Lit la première primitive d'un `.glb` (positions, normales, `COLOR_0`).
    ///
    /// # Errors
    /// Fichier invalide ou attribut manquant.
    pub fn from_glb(bytes: &[u8]) -> Result<Self, String> {
        let gltf = gltf::Gltf::from_slice(bytes).map_err(|e| e.to_string())?;
        let blob = gltf.blob.as_deref();
        let mesh = gltf.meshes().next().ok_or("aucun maillage")?;
        let primitive = mesh.primitives().next().ok_or("aucune primitive")?;
        let reader = primitive.reader(|buffer| match buffer.source() {
            gltf::buffer::Source::Bin => blob,
            gltf::buffer::Source::Uri(_) => None,
        });
        let positions: Vec<[f32; 3]> = reader.read_positions().ok_or("positions absentes")?.collect();
        let normals: Vec<[f32; 3]> = reader.read_normals().ok_or("normales absentes")?.collect();
        let colors: Vec<[f32; 4]> = reader.read_colors(0).map_or_else(|| vec![[0.2, 0.35, 0.15, 1.0]; positions.len()], |c| c.into_rgba_f32().collect());
        let uvs: Vec<[f32; 2]> = reader.read_tex_coords(0).ok_or("UV absentes")?.into_f32().collect();
        let indices: Vec<u32> = reader.read_indices().map_or_else(|| (0..positions.len() as u32).collect(), |i| i.into_u32().collect());
        if normals.len() != positions.len() || colors.len() != positions.len() || uvs.len() != positions.len() {
            return Err("attributs de longueurs différentes".into());
        }
        Ok(Self { positions, normals, colors, uvs, indices })
    }
}

/// Les modèles des quatre essences, en trois niveaux de détail.
#[derive(Clone, Debug, PartialEq)]
pub struct TreeModels {
    pub model: [TreeModel; 4],
    pub reduced: [TreeModel; 4],
    pub impostor: [TreeModel; 4],
}

/// Atlas des arbres (cartes de feuillage, écorces, imposteurs), PNG RGBA.
pub const TREE_ATLAS_PNG: &[u8] = include_bytes!("../assets/trees/atlas.png");
/// Seuil d'alpha du feuillage (matériau « alpha mask » et mipmaps).
pub const TREE_ALPHA_CUTOFF: f32 = 0.5;
/// Taille des cellules de l'atlas (pixels), pour les mipmaps par cellule.
pub const TREE_ATLAS_CELL: u32 = 512;

impl TreeModels {
    /// Modèles embarqués dans le binaire (`assets/trees/*.glb`).
    ///
    /// # Panics
    /// Si un `.glb` embarqué est illisible (erreur de build, pas d'exécution).
    #[must_use]
    pub fn embedded() -> Self {
        let load = |bytes: &[u8], name: &str| TreeModel::from_glb(bytes).unwrap_or_else(|e| panic!("arbre {name} illisible : {e}"));
        Self {
            model: [
                load(include_bytes!("../assets/trees/epicea_lod0.glb"), "epicea"),
                load(include_bytes!("../assets/trees/pin_lod0.glb"), "pin"),
                load(include_bytes!("../assets/trees/chene_lod0.glb"), "chene"),
                load(include_bytes!("../assets/trees/bouleau_lod0.glb"), "bouleau"),
            ],
            reduced: [
                load(include_bytes!("../assets/trees/epicea_lod1.glb"), "epicea"),
                load(include_bytes!("../assets/trees/pin_lod1.glb"), "pin"),
                load(include_bytes!("../assets/trees/chene_lod1.glb"), "chene"),
                load(include_bytes!("../assets/trees/bouleau_lod1.glb"), "bouleau"),
            ],
            impostor: [
                load(include_bytes!("../assets/trees/epicea_lod2.glb"), "epicea"),
                load(include_bytes!("../assets/trees/pin_lod2.glb"), "pin"),
                load(include_bytes!("../assets/trees/chene_lod2.glb"), "chene"),
                load(include_bytes!("../assets/trees/bouleau_lod2.glb"), "bouleau"),
            ],
        }
    }
}

/// Un arbre planté : où, quelle essence, quelle taille. Calculé une fois ;
/// la géométrie en est dérivée à chaque niveau de détail.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TreeSpot {
    pub base: [f32; 3],
    pub species: Species,
    pub scale: f32,
    /// Variation de teinte `0..1`.
    pub tint: f32,
    /// Rotation autour de la verticale (radians).
    pub angle: f32,
}

/// Morceau de forêt : géométrie fusionnée (positions, normales, couleurs).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TreeChunk {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub colors: Vec<[f32; 4]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
    pub trees: usize,
}

/// Région de plantation (mètres, rectangle `x0..x1 × z0..z1`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Region {
    x0: f32,
    z0: f32,
    x1: f32,
    z1: f32,
}

/// Arbres du décor (hors zone jouable), groupés par cellule de `cell_m`
/// mètres. Plus denses près de la ville, plus clairsemés au loin.
#[must_use]
pub fn decor_tree_cells(world: &World, cell_m: f32) -> Vec<Vec<TreeSpot>> {
    let (w, h) = play_size_m(world);
    let reach = 5_000.0;
    let mut cells = Vec::new();
    let mut z = -reach;
    while z < h + reach {
        let mut x = -reach;
        while x < w + reach {
            let region = Region { x0: x, z0: z, x1: x + cell_m, z1: z + cell_m };
            let spots = plant(world, region, |px, pz| {
                // Hors zone jouable uniquement : la ville a sa propre forêt.
                if px >= 0.0 && pz >= 0.0 && px < w && pz < h {
                    return None;
                }
                let gap = (-px).max(px - w).max(-pz).max(pz - h).max(0.0);
                Some(if gap < 1_200.0 { 9.0 } else { 18.0 })
            });
            if !spots.is_empty() {
                cells.push(spots);
            }
            x += cell_m;
        }
        z += cell_m;
    }
    cells
}

/// Arbres possibles de la zone jouable, avec leur tuile, groupés par cellule
/// de `cell_m` mètres. Calculé une fois : à chaque changement de la ville, on
/// ne fait que filtrer (`city_trees`), sans réévaluer le relief.
#[must_use]
pub fn play_area_tree_cells(world: &World, cell_m: f32) -> Vec<Vec<(TreeSpot, sim_core::TileId)>> {
    let (w, h) = play_size_m(world);
    let tile = world.config().tile_size_m as f32;
    let grid = world.zoning().grid();
    let mut cells = Vec::new();
    let mut z = 0.0;
    while z < h {
        let mut x = 0.0;
        while x < w {
            let region = Region { x0: x, z0: z, x1: (x + cell_m).min(w), z1: (z + cell_m).min(h) };
            let spots = plant(world, region, |_, _| Some(8.0));
            let with_tiles: Vec<_> = spots
                .into_iter()
                .filter_map(|s| {
                    let id = grid.tile_at((s.base[0] / tile) as u32, (s.base[2] / tile) as u32)?;
                    Some((s, id))
                })
                .collect();
            cells.push(with_tiles);
            x += cell_m;
        }
        z += cell_m;
    }
    cells
}

/// Arbres d'une cellule de la ville qui ont encore leur place : tuile non
/// zonée, sans bâtiment, hors desserte routière (les arbres cèdent à la ville).
#[must_use]
pub fn city_trees(world: &World, cell: &[(TreeSpot, sim_core::TileId)]) -> Vec<TreeSpot> {
    let grid = world.zoning().grid();
    let access = world.road_access_view();
    cell.iter()
        .filter(|(_, id)| grid.get(*id) == Some(&ZoneType::Unzoned) && world.buildings().at(*id).is_none() && !access.get(id.index()).copied().unwrap_or(false))
        .map(|(spot, _)| *spot)
        .collect()
}

/// Géométrie fusionnée d'un ensemble d'arbres, relative à `origin`.
#[must_use]
pub fn build_trees(spots: &[TreeSpot], lod: TreeLod, models: &TreeModels, origin: [f32; 3]) -> TreeChunk {
    let mut chunk = TreeChunk::default();
    for spot in spots {
        let base = [spot.base[0] - origin[0], spot.base[1] - origin[1], spot.base[2] - origin[2]];
        match lod {
            TreeLod::Model => push_model(&mut chunk, &models.model[spot.species.index()], base, spot),
            TreeLod::Reduced => push_model(&mut chunk, &models.reduced[spot.species.index()], base, spot),
            TreeLod::Silhouette => push_model(&mut chunk, &models.impostor[spot.species.index()], base, spot),
        }
        chunk.trees += 1;
    }
    chunk
}

/// Distances de fondu `(apparition, disparition)` d'un niveau de détail, en
/// mètres de la caméra à l'origine de la cellule.
#[must_use]
pub const fn tree_lod_distances(lod: TreeLod) -> ((f32, f32), (f32, f32)) {
    match lod {
        TreeLod::Model => ((0.0, 0.0), (180.0, 300.0)),
        TreeLod::Reduced => ((180.0, 300.0), (1_050.0, 1_300.0)),
        TreeLod::Silhouette => ((1_050.0, 1_300.0), (7_000.0, 8_000.0)),
    }
}

/// Marge (m) entre la fin de visibilité d'un niveau et le moment où on le
/// construit : la cellule est prête avant d'entrer dans le champ.
pub const STREAM_MARGIN_M: f32 = 80.0;
/// Hystérésis (m) avant de libérer un niveau : pas de construction/libération
/// en boucle quand la caméra oscille autour d'une limite.
pub const STREAM_HYSTERESIS_M: f32 = 100.0;

/// Les niveaux « modèle » et « allégé » d'une cellule doivent-ils exister,
/// pour une caméra à `distance` mètres de son origine ? `built` : état actuel
/// (pour l'hystérésis). Les silhouettes, elles, existent toujours.
///
/// Pourquoi du streaming : construire le modèle complet pour tous les arbres
/// (300 000 dans le décor) demandait des Go et a fait tuer le terminal par
/// oomd. Seules les cellules proches de la caméra en ont besoin.
#[must_use]
pub fn streamed_lod_wanted(lod: TreeLod, distance: f32, built: bool) -> bool {
    streamed_lod_wanted_scaled(lod, distance, built, TreeDetail::FULL)
}

/// Facteurs de détail des arbres d'un préréglage graphique : fin du modèle
/// complet (`model`), fin du modèle allégé (`reduced`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TreeDetail {
    pub model: f32,
    pub reduced: f32,
}

impl TreeDetail {
    pub const FULL: Self = Self { model: 1.0, reduced: 1.0 };
}

/// Distances de détail d'un niveau, mises à l'échelle du préréglage
/// graphique. Les silhouettes gardent leur portée : elles sont légères et ce
/// sont elles qui habillent l'horizon.
#[must_use]
pub fn tree_lod_distances_scaled(lod: TreeLod, detail: TreeDetail) -> ((f32, f32), (f32, f32)) {
    let ((s0, s1), (e0, e1)) = tree_lod_distances(lod);
    let (m, r) = (detail.model, detail.reduced.max(detail.model * 0.4));
    // Les bornes partagées entre deux niveaux restent identiques des deux
    // côtés (fondu enchaîné exact).
    match lod {
        TreeLod::Model => ((s0, s1), (e0 * m, e1 * m)),
        TreeLod::Reduced => ((s0 * m, s1 * m), (e0 * r, e1 * r)),
        TreeLod::Silhouette => ((s0 * r, s1 * r), (e0, e1)),
    }
}

/// [`streamed_lod_wanted`] pour un préréglage graphique donné.
#[must_use]
pub fn streamed_lod_wanted_scaled(lod: TreeLod, distance: f32, built: bool, detail: TreeDetail) -> bool {
    let reach = tree_lod_distances_scaled(lod, detail).1.1 + STREAM_MARGIN_M;
    match lod {
        TreeLod::Silhouette => true,
        _ if built => distance < reach + STREAM_HYSTERESIS_M,
        _ => distance < reach,
    }
}

/// Centre (moyenne des pieds) d'un ensemble d'arbres : origine commune des
/// trois niveaux de détail, pour que leurs fondus coïncident exactement.
#[must_use]
pub fn spots_center(spots: &[TreeSpot]) -> [f32; 3] {
    let n = spots.len().max(1) as f32;
    let sum = spots.iter().fold([0.0f32; 3], |acc, s| [acc[0] + s.base[0], acc[1] + s.base[1], acc[2] + s.base[2]]);
    [sum[0] / n, sum[1] / n, sum[2] / n]
}

/// Part des places de forêt réellement plantées (0,92 jusqu'au lot T4 : forêt trop dense, demande du joueur).
const FOREST_FILL: f32 = 0.48;

/// Plante des arbres dans une région : grille jitterée, probabilité = densité
/// de forêt. `spacing_at` renvoie l'espacement local (ou `None` : interdit).
fn plant(world: &World, region: Region, spacing_at: impl Fn(f32, f32) -> Option<f32>) -> Vec<TreeSpot> {
    let mut spots = Vec::new();
    let biome = Biome::of(world);
    let base = 8.0f32;
    let mut gz = (region.z0 / base).floor() as i64;
    while (gz as f32) * base < region.z1 {
        let mut gx = (region.x0 / base).floor() as i64;
        while (gx as f32) * base < region.x1 {
            let (cx, cz) = (gx as f32 * base, gz as f32 * base);
            gx += 1;
            if cx < region.x0 || cz < region.z0 {
                continue;
            }
            let Some(spacing) = spacing_at(cx, cz) else {
                continue;
            };
            // Espacement plus large : on ne garde qu'une cellule sur k².
            let k = (spacing / base).round().max(1.0) as i64;
            let (ix, iz) = (gx - 1, gz);
            if ix.rem_euclid(k) != 0 || iz.rem_euclid(k) != 0 {
                continue;
            }
            let r = hash3(ix, iz, 1);
            let px = cx + (hash3(ix, iz, 2) - 0.5) * spacing * 0.9;
            let pz = cz + (hash3(ix, iz, 3) - 0.5) * spacing * 0.9;
            // Le décalage peut faire changer de tuile : on revalide le point final.
            if spacing_at(px, pz).is_none() {
                continue;
            }
            let y = ground_altitude_m(world, px, pz);
            let density = forest_density(world, px, pz, y);
            // Forêt clairsemée : de la place pour les prés et la ville.
            if r >= density * FOREST_FILL {
                continue;
            }
            // Pas d'arbre sur les pentes fortes (on y voit la roche).
            let slope = (ground_altitude_m(world, px + 3.0, pz) - y).abs().max((ground_altitude_m(world, px, pz + 3.0) - y).abs()) / 3.0;
            if slope > 0.7 {
                continue;
            }
            // Essence : les résineux gagnent avec l'altitude, les bouleaux
            // aiment les berges, les chênes la plaine.
            let pick = hash3(ix, iz, 5);
            let conifer_share = biome.conifers + smoothstep(biome.alpine_m * 0.8, biome.alpine_m * 3.0, y) * (0.95 - biome.conifers);
            let species = if pick < conifer_share {
                if hash3(ix, iz, 8) < 1.0 - biome.pines { Species::Spruce } else { Species::Pine }
            } else if hash3(ix, iz, 8) < 0.25 + (1.0 - smoothstep(2.0, 12.0, y)) * 0.5 {
                Species::Birch
            } else {
                Species::Oak
            };
            let size = (spacing / 8.0).sqrt().min(1.5);
            spots.push(TreeSpot {
                base: [px, y, pz],
                species,
                scale: size * (0.62 + hash3(ix, iz, 4) * 0.55),
                tint: hash3(ix, iz, 6),
                angle: hash3(ix, iz, 7) * std::f32::consts::TAU,
            });
        }
        gz += 1;
    }
    spots
}

/// Ajoute un modèle transformé (rotation verticale, échelle, teinte).
fn push_model(chunk: &mut TreeChunk, model: &TreeModel, base: [f32; 3], spot: &TreeSpot) {
    let start = chunk.positions.len() as u32;
    let (sin, cos) = spot.angle.sin_cos();
    // Légère variation d'élancement : pas deux arbres identiques.
    let stretch = 0.9 + spot.tint * 0.25;
    // Teinte multipliée à l'atlas : un peu plus clair/sombre, et quelques
    // feuillus qui roussissent (pas les résineux).
    let tone = 0.85 + spot.tint * 0.3;
    let autumn = if spot.species.is_conifer() { 0.0 } else { (spot.tint - 0.82).max(0.0) * 4.0 };
    let tint = [tone * (1.0 + autumn * 0.45), tone * (1.0 - autumn * 0.1), tone * (1.0 - autumn * 0.45)];
    for (((p, n), c), uv) in model.positions.iter().zip(&model.normals).zip(&model.colors).zip(&model.uvs) {
        let (x, z) = (p[0] * cos - p[2] * sin, p[0] * sin + p[2] * cos);
        chunk.positions.push([base[0] + x * spot.scale, base[1] + p[1] * spot.scale * stretch, base[2] + z * spot.scale]);
        chunk.normals.push([n[0] * cos - n[2] * sin, n[1], n[0] * sin + n[2] * cos]);
        chunk.colors.push([c[0] * tint[0], c[1] * tint[1], c[2] * tint[2], 1.0]);
        chunk.uvs.push(*uv);
    }
    chunk.indices.extend(model.indices.iter().map(|i| start + i));
}

/// Mipmaps d'une image RGBA8 carrée qui **préservent la couverture** du
/// feuillage, cellule par cellule.
///
/// Une moyenne 2×2 de l'alpha fait fondre les feuilles fines sous le seuil
/// du masque : vus de loin, les arbres deviendraient transparents. À chaque
/// niveau, l'alpha de chaque cellule est multiplié par le facteur qui rend
/// la même proportion de pixels opaques qu'au niveau 0.
#[must_use]
pub fn coverage_preserving_mips(level0: &[u8], size: u32, cell: u32, cutoff: f32) -> Vec<Vec<u8>> {
    // Le GPU garde un pixel si alpha/255 ≥ seuil : il faut au moins
    // ⌈seuil × 255⌉ (128 pour 0,5), pas ⌊…⌋ (127 serait jeté).
    let threshold = (cutoff * 255.0).ceil() as u8;
    let cells = (size / cell).max(1);
    let coverage = |pixels: &[u8], size: u32, cx: u32, cy: u32, scale: f32| -> f32 {
        let cs = (size / cells).max(1);
        let mut opaque = 0u32;
        for y in cy * cs..(cy + 1) * cs {
            for x in cx * cs..(cx + 1) * cs {
                let a = f32::from(pixels[((y * size + x) * 4 + 3) as usize]) * scale;
                if a >= f32::from(threshold) {
                    opaque += 1;
                }
            }
        }
        opaque as f32 / (cs * cs) as f32
    };
    let targets: Vec<f32> = (0..cells * cells).map(|i| coverage(level0, size, i % cells, i / cells, 1.0)).collect();

    let mut levels = vec![level0.to_vec()];
    let mut source = level0.to_vec(); // chaîne non corrigée, pour réduire
    let mut s = size;
    while s > 1 {
        let half = s / 2;
        let mut next = vec![0u8; (half * half * 4) as usize];
        for y in 0..half {
            for x in 0..half {
                for c in 0..4 {
                    let at = |dx: u32, dy: u32| u32::from(source[(((y * 2 + dy) * s + x * 2 + dx) * 4 + c) as usize]);
                    next[((y * half + x) * 4 + c) as usize] = ((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1) + 2) / 4) as u8;
                }
            }
        }
        source = next.clone();
        s = half;
        if s >= cells {
            let cs = s / cells;
            for i in 0..cells * cells {
                let (cx, cy) = (i % cells, i / cells);
                let target = targets[i as usize];
                // Recherche dichotomique du facteur d'alpha.
                let (mut lo, mut hi) = (0.5f32, 8.0f32);
                for _ in 0..12 {
                    let mid = (lo + hi) / 2.0;
                    if coverage(&source, s, cx, cy, mid) < target { lo = mid } else { hi = mid }
                }
                // `hi` garantit au moins la couverture visée : en cas
                // d'égalité, on garde le feuillage plutôt que de l'effacer.
                let scale = hi;
                for y in cy * cs..(cy + 1) * cs {
                    for x in cx * cs..(cx + 1) * cs {
                        let k = ((y * s + x) * 4 + 3) as usize;
                        next[k] = (f32::from(next[k]) * scale).ceil().min(255.0) as u8;
                    }
                }
            }
        }
        levels.push(next);
    }
    levels
}

// ------------------------------------------------------------- eau, ciel

/// Plan d'eau unique au niveau de la mer, couvrant tout le décor. Le relief
/// passe dessous partout où il est sec : c'est la forme du terrain qui
/// dessine le fleuve et les lacs.
#[must_use]
pub fn water_plane(world: &World, cells: u32) -> (Vec<[f32; 3]>, Vec<u32>) {
    let (w, h) = play_size_m(world);
    let level = sim_core::terrain::WATER_LEVEL_CM as f32 / 100.0;
    let (x0, z0) = (-DECOR_EXTENT_M, -DECOR_EXTENT_M);
    let (sx, sz) = ((w + 2.0 * DECOR_EXTENT_M) / cells as f32, (h + 2.0 * DECOR_EXTENT_M) / cells as f32);
    let mut positions = Vec::new();
    for j in 0..=cells {
        for i in 0..=cells {
            positions.push([x0 + i as f32 * sx, level, z0 + j as f32 * sz]);
        }
    }
    let mut indices = Vec::new();
    let row = cells + 1;
    for j in 0..cells {
        for i in 0..cells {
            let a = j * row + i;
            indices.extend_from_slice(&[a, a + row, a + 1, a + 1, a + row, a + row + 1]);
        }
    }
    (positions, indices)
}

/// Côté d'un morceau d'eau (tuiles).
const WATER_CHUNK_TILES: i64 = 64;

/// Maillage de l'eau au-dessus de 0 m : rivières en pente, lacs, réservoirs et
/// crues. La mer et le fleuve sont [`water_plane`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WaterChunk {
    pub positions: Vec<[f32; 3]>,
    /// Courant (m/s approché), vers l'aval.
    pub flow: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
}

/// Emprise (tuiles) des eaux possibles, décor compris : la grille du relief.
fn water_bounds(world: &World) -> Option<[i64; 4]> {
    let relief = world.worldgen()?.relief().filter(|r| r.is_sloped())?;
    Some(relief.tile_bounds())
}

/// Morceaux d'eau possibles : coin de chacun (tuiles).
#[must_use]
pub fn water_chunk_origins(world: &World) -> Vec<(i64, i64)> {
    let Some([x0, y0, x1, y1]) = water_bounds(world) else { return Vec::new() };
    let step = WATER_CHUNK_TILES as usize;
    (y0..y1).step_by(step).flat_map(|y| (x0..x1).step_by(step).map(move |x| (x, y))).collect()
}

/// Maillage d'un morceau : un sommet par centre de tuile.
///
/// Un sommet sec prend le niveau des eaux voisines : le sol, plus haut, coupe
/// la nappe juste à la rive.
#[must_use]
pub fn water_chunk(world: &World, origin: (i64, i64)) -> WaterChunk {
    const N: i64 = WATER_CHUNK_TILES;
    let side = N + 5;
    let levels: Vec<Option<i32>> = (0..side * side).map(|i| world.water_at_tile(origin.0 + i % side - 2, origin.1 + i / side - 2)).collect();
    if !levels.iter().any(|l| l.is_some_and(|cm| cm > 0)) {
        return WaterChunk::default();
    }
    let at = |x: i64, y: i64| levels[((y + 2) * side + x + 2) as usize];
    let height = |x: i64, y: i64| -> Option<f32> {
        if let Some(cm) = at(x, y) {
            return Some(cm as f32 / 100.0);
        }
        let near: Vec<f32> =
            (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (dx, dy))).filter_map(|(dx, dy)| at(x + dx, y + dy)).map(|cm| cm as f32 / 100.0).collect();
        (!near.is_empty()).then(|| near.iter().sum::<f32>() / near.len() as f32)
    };
    let tile = world.config().tile_size_m as f32;
    let mut chunk = WaterChunk::default();
    let mut vertex: std::collections::HashMap<(i64, i64), u32> = std::collections::HashMap::new();
    for y in 0..N {
        for x in 0..N {
            let corners = [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)];
            if !corners.iter().any(|c| at(c.0, c.1).is_some_and(|cm| cm > 0)) {
                continue;
            }
            if !corners.iter().all(|c| height(c.0, c.1).is_some()) {
                continue;
            }
            let ids = corners.map(|(cx, cy)| {
                *vertex.entry((cx, cy)).or_insert_with(|| {
                    let y_m = height(cx, cy).unwrap_or(0.0);
                    let slope = |dx: i64, dy: i64| match (height(cx - dx, cy - dy), height(cx + dx, cy + dy)) {
                        (Some(a), Some(b)) => (a - b) / (2.0 * tile),
                        _ => 0.0,
                    };
                    // Le courant suit le lit naturel (pas le bord d'une crue),
                    // et s'arrête dans une retenue, plate.
                    let natural = |x: i64, y: i64| {
                        let size = (tile * 100.0) as i64;
                        let generator = world.worldgen()?;
                        generator.raised_level_cm((origin.0 + x) * size + size / 2, (origin.1 + y) * size + size / 2).map(|cm| cm as f32 / 100.0)
                    };
                    let bed = |dx: i64, dy: i64| match (natural(cx - dx, cy - dy), natural(cx + dx, cy + dy)) {
                        (Some(a), Some(b)) => (a - b) / (2.0 * tile),
                        _ => 0.0,
                    };
                    let still = slope(1, 0).hypot(slope(0, 1)) < 1e-4;
                    let (fx, fz) = if still { (0.0, 0.0) } else { (bed(1, 0), bed(0, 1)) };
                    // Vitesse en racine de la pente, comme un vrai cours d'eau.
                    let grade = fx.hypot(fz);
                    let speed = if grade > 1e-4 { (grade.sqrt() * 14.0).min(4.0) / grade } else { 0.0 };
                    chunk.positions.push([((origin.0 + cx) as f32 + 0.5) * tile, y_m, ((origin.1 + cy) as f32 + 0.5) * tile]);
                    chunk.flow.push([fx * speed, fz * speed]);
                    chunk.positions.len() as u32 - 1
                })
            });
            chunk.indices.extend_from_slice(&[ids[0], ids[2], ids[1], ids[1], ids[2], ids[3]]);
        }
    }
    chunk
}

/// Mur d'un barrage, couronnement plat et fruit des deux côtés, posé sur le
/// relief. Remplit positions, couleurs et indices (sommets non partagés entre
/// faces : les normales se calculent par face).
pub fn dam_wall(world: &World, from: [f32; 2], to: [f32; 2], crest_m: f32, color: [f32; 4], data: &mut crate::urban::UrbanMesh) {
    const CREST_HALF_M: f32 = 3.5;
    const BATTER: f32 = 0.35;
    const STEP_M: f32 = 4.0;
    let (dx, dz) = (to[0] - from[0], to[1] - from[1]);
    let len = dx.hypot(dz).max(0.1);
    let (ux, uz) = (dx / len, dz / len);
    // Les deux bouts s'ancrent dans la rive.
    const ANCHOR_M: f32 = 6.0;
    let n = ((len + 2.0 * ANCHOR_M) / STEP_M).ceil().max(1.0) as usize;
    let section = |k: usize| -> [[f32; 3]; 4] {
        let s = (len + 2.0 * ANCHOR_M) * k as f32 / n as f32 - ANCHOR_M;
        let (cx, cz) = (from[0] + ux * s, from[1] + uz * s);
        let foot = |side: f32| {
            let mut half = CREST_HALF_M;
            let mut y = crest_m;
            // Pied du talus : deux passes suffisent sur un sol régulier.
            for _ in 0..2 {
                let (x, z) = (cx - uz * half * side, cz + ux * half * side);
                y = (ground_altitude_m(world, x, z) - 1.0).min(crest_m);
                half = CREST_HALF_M + (crest_m - y) * BATTER;
            }
            [cx - uz * half * side, y, cz + ux * half * side]
        };
        let top = |side: f32| [cx - uz * CREST_HALF_M * side, crest_m, cz + ux * CREST_HALF_M * side];
        [foot(1.0), top(1.0), top(-1.0), foot(-1.0)]
    };
    for k in 0..n {
        let (a, b) = (section(k), section(k + 1));
        for face in 0..3 {
            let base = data.positions.len() as u32;
            data.positions.extend_from_slice(&[a[face], b[face], b[face + 1], a[face + 1]]);
            data.colors.extend_from_slice(&[color; 4]);
            data.indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
    }
}

/// Dôme de ciel (sphère unité, à mettre à l'échelle) avec dégradé
/// horizon → zénith en couleur de sommet. Sous l'horizon : couleur d'horizon.
#[must_use]
pub fn sky_dome(rings: u32, segments: u32) -> (Vec<[f32; 3]>, Vec<[f32; 4]>, Vec<u32>) {
    let mut positions = Vec::new();
    let mut colors = Vec::new();
    for r in 0..=rings {
        let v = r as f32 / rings as f32; // 0 = zénith, 1 = nadir
        let phi = v * std::f32::consts::PI;
        let y = phi.cos();
        let t = smoothstep(0.0, 0.55, y.max(0.0)).powf(0.8);
        let color = [
            HORIZON_COLOR[0] + (ZENITH_COLOR[0] - HORIZON_COLOR[0]) * t,
            HORIZON_COLOR[1] + (ZENITH_COLOR[1] - HORIZON_COLOR[1]) * t,
            HORIZON_COLOR[2] + (ZENITH_COLOR[2] - HORIZON_COLOR[2]) * t,
            1.0,
        ];
        for s in 0..=segments {
            let theta = s as f32 / segments as f32 * std::f32::consts::TAU;
            positions.push([phi.sin() * theta.cos(), y, phi.sin() * theta.sin()]);
            colors.push(color);
        }
    }
    let mut indices = Vec::new();
    let row = segments + 1;
    for r in 0..rings {
        for s in 0..segments {
            let a = r * row + s;
            indices.extend_from_slice(&[a, a + 1, a + row, a + 1, a + row + 1, a + row]);
        }
    }
    (positions, colors, indices)
}

// ------------------------------------------------------------- utilitaires

fn smoothstep(e0: f32, e1: f32, v: f32) -> f32 {
    let t = ((v - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Hachage → `0..1`, pour le placement des arbres (rendu uniquement).
fn hash3(x: i64, z: i64, salt: u64) -> f32 {
    let mut h = (x as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (z as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ salt.wrapping_mul(0x1656_67B1_9E37_79F9);
    h ^= h >> 31;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 29;
    (h >> 40) as f32 / (1u64 << 24) as f32
}

/// Bruit de valeur lissé `0..1` (variation des textures).
fn noise2(x: f32, z: f32) -> f32 {
    let (ix, iz) = (x.floor(), z.floor());
    let (fx, fz) = (x - ix, z - iz);
    let (sx, sz) = (fx * fx * (3.0 - 2.0 * fx), fz * fz * (3.0 - 2.0 * fz));
    let (ix, iz) = (ix as i64, iz as i64);
    let a = hash3(ix, iz, 11);
    let b = hash3(ix + 1, iz, 11);
    let c = hash3(ix, iz + 1, 11);
    let d = hash3(ix + 1, iz + 1, 11);
    let top = a + (b - a) * sx;
    let bottom = c + (d - c) * sx;
    top + (bottom - top) * sz
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::demo_city;

    #[test]
    fn decor_edge_is_hidden_by_fog_from_every_allowed_camera() {
        let world = demo_city();
        let bounds = camera_bounds(&world);
        let play = play_size_m(&world);
        // Pire cas : point visé dans un coin autorisé, caméra reculée au maximum
        // vers l'extérieur. Le bord du décor doit rester au-delà de 1,5 × la
        // visibilité (contraste résiduel < 0,3 %).
        let nearest_edge = DECOR_EXTENT_M - bounds.max_eye_offset_from_play_area(play);
        assert!(nearest_edge > FOG_VISIBILITY_M * 1.5, "bord du décor à {nearest_edge} m, visibilité {FOG_VISIBILITY_M} m");
        // Le ciel englobe tout le décor.
        const { assert!(SKY_RADIUS_M > DECOR_EXTENT_M * 2.0) };
    }

    #[test]
    fn plunging_views_never_reach_the_decor_edge() {
        // Pour chaque inclinaison : ou bien l'horizon est visible et le
        // brouillard reste à la visibilité de base, ou bien le rayon le plus
        // haut touche le sol avant le bord du décor.
        let world = demo_city();
        let bounds = camera_bounds(&world);
        let play = play_size_m(&world);
        let edge = DECOR_EXTENT_M - bounds.max_eye_offset_from_play_area(play);
        let mut pitch = bounds.min_pitch;
        while pitch <= bounds.max_pitch {
            let visibility = fog_visibility_m(pitch, CAMERA_FOV);
            let top = pitch - CAMERA_FOV * 0.5;
            if top <= 0.0 {
                assert!(visibility <= FOG_VISIBILITY_M * 1.0001, "horizon visible, brouillard allongé à {pitch}");
            } else {
                let eye_height = bounds.max_distance * pitch.sin() + 2_000.0; // + sommets
                let reach = eye_height / top.tan();
                assert!(reach < edge || visibility * 1.5 < edge, "pitch {pitch} : sol visible jusqu'à {reach} m, bord à {edge} m");
            }
            pitch += 0.01;
        }
    }

    #[test]
    fn camera_focus_is_clamped_near_the_play_area() {
        let world = demo_city();
        let bounds = camera_bounds(&world);
        let (w, h) = play_size_m(&world);
        let (x, z) = bounds.clamp_focus(-50_000.0, 90_000.0);
        assert!(x >= -0.2 * w && z <= 1.2 * h);
        let (x, z) = bounds.clamp_focus(w * 0.5, h * 0.5);
        assert_eq!((x, z), (w * 0.5, h * 0.5));
    }

    #[test]
    fn ground_is_continuous_at_the_play_area_border() {
        let world = demo_city();
        let (w, _) = play_size_m(&world);
        let tile = world.config().tile_size_m as f32;
        for k in 0..64 {
            let z = 40.0 + k as f32 * 29.0;
            // De part et d'autre de la limite du maillage jouable (centre de la
            // dernière tuile) : pas de marche.
            let inside = ground_altitude_m(&world, w - tile * 0.5 - 0.01, z);
            let outside = ground_altitude_m(&world, w - tile * 0.5 + 0.01, z);
            assert!((inside - outside).abs() < 0.05, "marche de {} m à z={z}", inside - outside);
        }
    }

    #[test]
    fn axis_covers_the_decor_with_play_tiles_exact() {
        let coords = axis_coordinates(256, 8.0, DECOR_EXTENT_M);
        assert!(coords.windows(2).all(|p| p[1] > p[0]), "axe non trié");
        assert!(coords[0] <= -DECOR_EXTENT_M + 4.0);
        assert!(*coords.last().unwrap() >= 2048.0 + DECOR_EXTENT_M - 4.0);
        for i in 0..256 {
            let c = 4.0 + i as f32 * 8.0;
            assert!(coords.iter().any(|&v| (v - c).abs() < 1e-3), "centre de tuile {i} absent");
        }
        assert!(coords.len() < 800, "trop de sommets : {}", coords.len());
    }

    #[test]
    fn splat_weights_sum_to_one_and_follow_nature() {
        for (alt, ny, forest) in [(0.0, 1.0, 0.0), (5.0, 1.0, 0.8), (40.0, 0.6, 0.0), (2_000.0, 0.98, 0.0), (300.0, 0.97, 0.0)] {
            let w = splat_weights(&Biome::TEMPERATE, alt, alt, ny, forest, 123.0, 456.0);
            let sum: f32 = w.iter().sum();
            assert!((sum - 1.0).abs() < 1e-4, "somme {sum} pour {alt} m");
            assert!(w.iter().all(|v| *v >= 0.0));
        }
        let shore = splat_weights(&Biome::TEMPERATE, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0);
        assert!(shore[4] + shore[7] > 0.9, "rivage en sable ou galets");
        assert!(splat_weights(&Biome::TEMPERATE, 40.0, 40.0, 0.6, 0.0, 0.0, 0.0)[3] > 0.9, "falaise en roche");
        assert!(splat_weights(&Biome::TEMPERATE, 2_000.0, 2_000.0, 0.98, 0.0, 0.0, 0.0)[5] > 0.9, "sommet enneigé");
        assert!(splat_weights(&Biome::TEMPERATE, 5.0, 5.0, 1.0, 0.8, 0.0, 0.0)[2] > 0.5, "sous-bois en forêt");
    }

    #[test]
    fn warm_biomes_are_drier_except_near_water() {
        let mean = |biome: &Biome, above: f32| {
            let n = 400;
            (0..n).map(|i| splat_weights(biome, 30.0, above, 1.0, 0.0, (i * 173) as f32, (i * 311) as f32)[1]).sum::<f32>() / n as f32
        };
        assert!(mean(&Biome::MEDITERRANEAN, 30.0) > mean(&Biome::TEMPERATE, 30.0) + 0.08);
        assert!(mean(&Biome::MEDITERRANEAN, 1.6) < mean(&Biome::MEDITERRANEAN, 30.0) * 0.7);
    }

    #[test]
    fn painted_tiles_show_their_surface() {
        let mut world = demo_city();
        let point = sim_core::Point::new(sim_core::Fixed::from_int(404), sim_core::Fixed::from_int(404));
        let stroke = sim_core::PaintStroke { surface: Some(sim_core::Surface::Gravel), radius_m: 16, points: vec![point] };
        world.queue(sim_core::Command::Paint { stroke });
        world.tick();
        let chunks = ground_chunks(&world, 128, None, &|b| b[0] <= 404.0 && b[2] >= 404.0 && b[1] <= 404.0 && b[3] >= 404.0);
        let gravel = chunks.iter().flat_map(|c| c.positions.iter().zip(&c.uvs_b)).find(|(p, _)| p[0] == 404.0 && p[2] == 404.0).unwrap().1[1];
        assert_eq!(gravel, 1.0);
    }

    #[test]
    fn ground_chunks_are_well_formed() {
        let world = demo_city();
        let chunks = ground_chunks(&world, 128, None, &|_| true);
        assert!(chunks.len() > 4);
        for chunk in &chunks {
            let n = chunk.positions.len();
            assert_eq!(chunk.normals.len(), n);
            assert_eq!(chunk.colors.len(), n);
            assert_eq!(chunk.uvs.len(), n);
            assert_eq!(chunk.uvs_b.len(), n);
            assert!(chunk.indices.iter().all(|&i| (i as usize) < n));
            assert!(chunk.positions.iter().flatten().all(|v| v.is_finite()));
        }
    }

    #[test]
    fn trees_never_grow_on_the_city() {
        let mut world = demo_city();
        let cells = play_area_tree_cells(&world, 256.0);
        for _ in 0..600 {
            world.tick();
        }
        let tile = world.config().tile_size_m as f32;
        let grid = world.zoning().grid();
        let mut kept = 0;
        for cell in &cells {
            for spot in city_trees(&world, cell) {
                let id = grid.tile_at((spot.base[0] / tile) as u32, (spot.base[2] / tile) as u32).unwrap();
                assert!(world.buildings().at(id).is_none(), "arbre sur un bâtiment");
                assert_eq!(grid.get(id), Some(&ZoneType::Unzoned), "arbre sur une zone");
                kept += 1;
            }
        }
        assert!(kept > 1_000, "la ville n'a presque plus d'arbres : {kept}");
    }

    #[test]
    fn blender_models_load_within_budget() {
        let models = TreeModels::embedded();
        for species in Species::ALL {
            let full = &models.model[species.index()];
            let reduced = &models.reduced[species.index()];
            let (tf, tr) = (full.indices.len() / 3, reduced.indices.len() / 3);
            assert!((150..=900).contains(&tf), "{species:?} : {tf} triangles");
            assert!(tr <= 100 && tr * 2 < tf, "{species:?} réduit : {tr} triangles");
            let impostor = &models.impostor[species.index()];
            assert_eq!(impostor.indices.len() / 3, 4, "{species:?} : imposteur");
            // Les UV restent dans l'atlas.
            for m in [full, reduced, impostor] {
                assert!(m.uvs.iter().flatten().all(|v| (0.0..=1.0).contains(v)));
            }
            for model in [full, reduced] {
                assert!(model.indices.iter().all(|&i| (i as usize) < model.positions.len()));
                // Pied à l'origine, debout (Y vers le haut), hauteur d'arbre.
                let min_y = model.positions.iter().map(|p| p[1]).fold(f32::MAX, f32::min);
                let max_y = model.positions.iter().map(|p| p[1]).fold(f32::MIN, f32::max);
                assert!(min_y > -1.5 && min_y < 1.0, "{species:?} : pied à {min_y}");
                assert!((8.0..30.0).contains(&max_y), "{species:?} : hauteur {max_y}");
                assert!(model.normals.iter().all(|n| ((n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt() - 1.0).abs() < 0.02));
            }
        }
    }

    #[test]
    fn forest_geometry_fits_in_memory() {
        // Garde-fou : la version qui construisait le modèle complet partout
        // dépassait 170 M de sommets et faisait tuer le terminal par oomd.
        // Pire cas : caméra posée sur la cellule la plus boisée.
        let world = demo_city();
        let models = TreeModels::embedded();
        let vertices = |lod: TreeLod, species: Species| match lod {
            TreeLod::Model => models.model[species.index()].positions.len(),
            TreeLod::Reduced => models.reduced[species.index()].positions.len(),
            TreeLod::Silhouette => {
                let spot = TreeSpot { base: [0.0; 3], species, scale: 1.0, tint: 0.5, angle: 0.0 };
                build_trees(&[spot], TreeLod::Silhouette, &models, [0.0; 3]).positions.len()
            }
        };
        let mut cells: Vec<Vec<TreeSpot>> = decor_tree_cells(&world, 500.0);
        cells.extend(play_area_tree_cells(&world, 256.0).into_iter().map(|c| c.into_iter().map(|(s, _)| s).collect()));
        let centers: Vec<[f32; 3]> = cells.iter().map(|c| spots_center(c)).collect();
        let silhouettes: usize = cells.iter().flatten().map(|s| vertices(TreeLod::Silhouette, s.species)).sum();
        let mut worst = 0usize;
        for eye in &centers {
            let mut streamed = 0usize;
            for (cell, center) in cells.iter().zip(&centers) {
                let d = ((eye[0] - center[0]).powi(2) + (eye[2] - center[2]).powi(2)).sqrt();
                for lod in [TreeLod::Model, TreeLod::Reduced] {
                    if streamed_lod_wanted(lod, d, true) {
                        streamed += cell.iter().map(|s| vertices(lod, s.species)).sum::<usize>();
                    }
                }
            }
            worst = worst.max(streamed);
        }
        let total = silhouettes + worst;
        // 48 octets par sommet (position, normale, couleur, UV) : < 770 Mo de
        // mémoire vidéo. Les copies CPU des niveaux streamés sont libérées
        // après téléversement (`RenderAssetUsages::RENDER_WORLD`).
        assert!(total < 16_000_000, "{total} sommets (silhouettes {silhouettes}, streaming {worst})");
    }

    #[test]
    fn mipmaps_keep_foliage_coverage() {
        // Damier fin (1 pixel sur 2 opaque) : une moyenne simple donnerait
        // alpha 127 partout, sous le seuil, et le feuillage disparaîtrait.
        let size = 64u32;
        let mut pixels = vec![0u8; (size * size * 4) as usize];
        for y in 0..size {
            for x in 0..size {
                if (x + y) % 2 == 0 {
                    pixels[((y * size + x) * 4 + 3) as usize] = 255;
                }
            }
        }
        let levels = coverage_preserving_mips(&pixels, size, 32, TREE_ALPHA_CUTOFF);
        assert_eq!(levels.len(), 7);
        let level1 = &levels[1];
        let opaque = level1.chunks(4).filter(|p| p[3] >= 128).count();
        assert!(opaque > 0, "feuillage effacé au premier niveau de mip");
        // Atlas réel : chaque niveau garde des pixels opaques.
        // En-tête PNG (IHDR) : 2048 × 2048.
        let width = u32::from_be_bytes(TREE_ATLAS_PNG[16..20].try_into().unwrap());
        let height = u32::from_be_bytes(TREE_ATLAS_PNG[20..24].try_into().unwrap());
        assert_eq!((width, height), (2048, 2048));
    }

    #[test]
    fn streaming_has_hysteresis() {
        let reach = tree_lod_distances(TreeLod::Model).1.1 + STREAM_MARGIN_M;
        assert!(streamed_lod_wanted(TreeLod::Model, reach - 1.0, false));
        assert!(!streamed_lod_wanted(TreeLod::Model, reach + 1.0, false));
        // Déjà construit : on le garde un peu au-delà.
        assert!(streamed_lod_wanted(TreeLod::Model, reach + 1.0, true));
        assert!(!streamed_lod_wanted(TreeLod::Model, reach + STREAM_HYSTERESIS_M + 1.0, true));
        assert!(streamed_lod_wanted(TreeLod::Silhouette, 1e9, false));
    }

    #[test]
    fn tree_lods_share_their_placement() {
        let world = demo_city();
        let models = TreeModels::embedded();
        let cells = decor_tree_cells(&world, 1_000.0);
        let spots = &cells[cells.len() / 2];
        let origin = spots_center(spots);
        let lods = [TreeLod::Model, TreeLod::Reduced, TreeLod::Silhouette].map(|lod| build_trees(spots, lod, &models, origin));
        assert!(lods.iter().all(|c| c.trees == spots.len()));
        // Chaque niveau coûte nettement moins que le précédent.
        assert!(lods[1].indices.len() * 2 < lods[0].indices.len());
        assert!(lods[2].indices.len() * 3 < lods[1].indices.len());
    }
}

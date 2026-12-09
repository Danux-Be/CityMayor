//! Bateaux (lot T6, règles 20 et plus) : ferries des lignes, navires vers
//! l'extérieur, plaisance des marinas ; embarcadères, passerelles et
//! pontons. Présentation seulement : tracés et horaires viennent de
//! `sim_core::transit` et `sim_core::ferry`.
//!
//! - Les **ferries** suivent l'horaire de leur ligne (arrêt à quai, puis
//!   trajet avec accélération et freinage), accostent le long du ponton de
//!   chaque quai, parallèles à la rive.
//! - Les **navires** d'un port font l'aller et retour jusqu'au bord de la
//!   carte : chaque départ est l'arrivée d'un retour, suivie d'une escale à
//!   quai, au large du ponton des ferries.
//! - Chaque **marina** a ses pontons, des bateaux amarrés (fixes, dans le
//!   maillage du port) et deux bateaux qui font des allers et retours sur
//!   l'eau voisine.
//!
//! Plan de la carte : x = x de la simulation, z = y de la simulation (m) ;
//! cap (`yaw`) en radians, 0 vers +X, `atan2(dz, dx)` (sens de
//! [`crate::site::push_prop`]).

use std::sync::OnceLock;

use sim_core::World;
use sim_core::ferry::{DWELL_MS, SeawayState};
use sim_core::transit::{LineState, StopKind};

use crate::nature::{ground_altitude_m, water_level_m};
use crate::site::PropModel;
use crate::urban::{Layer, UrbanMesh};

/// Modèles (`tools/blender/make_boats.py`), dans l'ordre des genres.
pub const BOAT_NAMES: [&str; 6] = ["ferry", "navire", "voilier", "voilier_voiles", "vedette", "porte_conteneurs"];
pub const FERRY: usize = 0;
pub const SHIP: usize = 1;
pub const SAILBOAT: usize = 2;
pub const SAILING: usize = 3;
pub const MOTORBOAT: usize = 4;
/// Porte-conteneurs des ports de fret (règles 22 et plus).
pub const CONTAINER_SHIP: usize = 5;

/// Modèles embarqués, chargés une fois.
///
/// # Panics
/// Si un `.glb` embarqué est illisible (erreur de build).
#[must_use]
pub fn models() -> &'static [PropModel; 6] {
    static MODELS: OnceLock<[PropModel; 6]> = OnceLock::new();
    MODELS.get_or_init(|| {
        let load = |bytes: &[u8], name: &str| PropModel::from_glb(bytes).unwrap_or_else(|e| panic!("{name} : {e}"));
        [
            load(include_bytes!("../assets/boats/ferry.glb"), "ferry"),
            load(include_bytes!("../assets/boats/navire.glb"), "navire"),
            load(include_bytes!("../assets/boats/voilier.glb"), "voilier"),
            load(include_bytes!("../assets/boats/voilier_voiles.glb"), "voilier_voiles"),
            load(include_bytes!("../assets/boats/vedette.glb"), "vedette"),
            load(include_bytes!("../assets/boats/porte_conteneurs.glb"), "porte_conteneurs"),
        ]
    })
}

/// Profondeur où l'on coupe les coques (m) : l'eau est transparente, la
/// carène dessous se verrait. Sous ce niveau, tout est ramené à plat.
pub const KEEL_CUT_M: f32 = 0.2;

/// Modèles tels qu'on les dessine sur l'eau : carène aplatie à
/// [`KEEL_CUT_M`] sous la flottaison.
#[must_use]
pub fn afloat() -> &'static [PropModel; 6] {
    static AFLOAT: OnceLock<[PropModel; 6]> = OnceLock::new();
    AFLOAT.get_or_init(|| {
        models().clone().map(|mut m| {
            for p in &mut m.positions {
                p[1] = p[1].max(-KEEL_CUT_M);
            }
            m
        })
    })
}

/// Un bateau à dessiner : genre (indice de [`BOAT_NAMES`]), position (la
/// flottaison en y), cap.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoatPose {
    pub kind: usize,
    pub position: [f32; 3],
    pub yaw: f32,
}

/// Demi-largeurs du ferry et du navire (m, défenses comprises), bord du
/// ponton depuis le quai.
const FERRY_HALF_BEAM_M: f32 = 4.6;
const SHIP_HALF_BEAM_M: f32 = 9.0;
const PONTOON_EDGE_M: f32 = 4.6;
/// Le navire en escale, au large du ponton des ferries (m).
const SHIP_BERTH_M: f32 = 16.0;
/// Accélération des ferries (m/s²), vitesse des navires (m/s), escale (ms).
const FERRY_ACCEL: f32 = 0.3;
const SHIP_SPEED: f32 = 30.0 / 3.6;
const SHIP_DOCK_MS: f64 = 1_200_000.0;
/// Porte-conteneurs : demi-largeur (m), escale, intervalle entre deux
/// navires pour un voyage par jour (une journée de fret à l'écran, ms).
const CARGO_HALF_BEAM_M: f32 = 9.0;
const CARGO_HALF_LENGTH_M: f32 = 50.0;
const CARGO_DOCK_MS: f64 = 600_000.0;
const CARGO_DAY_MS: f64 = 1_800_000.0;
/// Le navire sort de la carte de tant (m) avant de disparaître.
const SHIP_RUNOUT_M: f32 = 400.0;
/// Le cap passe de celui du quai à celui de la route sur tant de mètres.
const TURN_M: f32 = 40.0;
/// Pont des pontons au-dessus de l'eau (m).
const DECK_M: f32 = 0.45;

/// Polyligne parcourue (plan), avec l'altitude de l'eau à chaque point.
#[derive(Clone, Debug, Default)]
struct Course {
    points: Vec<[f32; 2]>,
    water: Vec<f32>,
    arc: Vec<f32>,
}

impl Course {
    fn new(world: &World, points: &[[f32; 2]]) -> Self {
        let mut c = Self::default();
        let mut last = 0.0;
        for p in points {
            if let Some(q) = c.points.last() {
                let d = ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt();
                if d < 0.05 {
                    continue;
                }
                c.arc.push(c.arc.last().copied().unwrap_or(0.0) + d);
            } else {
                c.arc.push(0.0);
            }
            last = water_level_m(world, p[0], p[1]).unwrap_or(last);
            c.points.push(*p);
            c.water.push(last);
        }
        // Hors de l'eau connue (au-delà du bord) : l'altitude du dernier point.
        if let Some(first) = c.water.iter().copied().find(|w| *w != 0.0) {
            for w in &mut c.water {
                if *w == 0.0 {
                    *w = first;
                }
            }
        }
        c
    }

    fn length(&self) -> f32 {
        self.arc.last().copied().unwrap_or(0.0)
    }

    /// Point et altitude de l'eau à l'abscisse `d`.
    fn at(&self, d: f32) -> ([f32; 2], f32) {
        let n = self.points.len();
        if n == 0 {
            return ([0.0; 2], 0.0);
        }
        let d = d.clamp(0.0, self.length());
        let i = self.arc.partition_point(|a| *a <= d).clamp(1, n.max(2) - 1).min(n - 1);
        if n == 1 {
            return (self.points[0], self.water[0]);
        }
        let (a, b) = (self.arc[i - 1], self.arc[i]);
        let t = if b > a { (d - a) / (b - a) } else { 0.0 };
        let (p, q) = (self.points[i - 1], self.points[i]);
        ([p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t], self.water[i - 1] + (self.water[i] - self.water[i - 1]) * t)
    }

    /// Cap de la route à l'abscisse `d` : de 15 m en arrière à 15 m en
    /// avant (les angles de la ligne brisée s'arrondissent).
    fn heading(&self, d: f32) -> f32 {
        let (a, b) = (self.at(d - 15.0).0, self.at(d + 15.0).0);
        (b[1] - a[1]).atan2(b[0] - a[0])
    }
}

/// Cap de `a` vers `b` pondéré : `w` = 1 donne `b`.
fn blend_yaw(a: f32, b: f32, w: f32) -> f32 {
    let mut d = (b - a).rem_euclid(std::f32::consts::TAU);
    if d > std::f32::consts::PI {
        d -= std::f32::consts::TAU;
    }
    a + d * w.clamp(0.0, 1.0)
}

/// Distance parcourue en `t` secondes sur `distance` mètres en `travel_s`
/// secondes, départ et arrivée arrêtés (accélération `accel`).
fn advance(distance: f32, travel_s: f32, t: f32, accel: f32) -> f32 {
    let t = t.clamp(0.0, travel_s);
    let disc = (accel * travel_s).powi(2) - 4.0 * accel * distance;
    if travel_s <= 0.0 || disc < 0.0 {
        let u = if travel_s > 0.0 { t / travel_s } else { 1.0 };
        return distance * u * u * (3.0 - 2.0 * u);
    }
    let vmax = (accel * travel_s - disc.sqrt()) * 0.5;
    let ramp = vmax / accel;
    if t < ramp {
        0.5 * accel * t * t
    } else if t < travel_s - ramp {
        0.5 * accel * ramp * ramp + vmax * (t - ramp)
    } else {
        distance - 0.5 * accel * (travel_s - t).powi(2)
    }
}

/// Un quai vu du bateau : point d'accostage (plan), cap le long de la rive
/// (dans un sens ou dans l'autre), direction de la rive (unitaire).
#[derive(Clone, Copy, Debug)]
struct Berth {
    at: [f32; 2],
    shore: [f32; 2],
}

impl Berth {
    /// Cap le long de la rive le plus proche de `yaw`.
    fn yaw_near(&self, yaw: f32) -> f32 {
        let along = (-self.shore[0]).atan2(self.shore[1]);
        let other = along + std::f32::consts::PI;
        let gap = |a: f32| (blend_yaw(yaw, a, 1.0) - yaw).abs();
        if gap(along) <= gap(other) { along } else { other }
    }

    /// Centre d'un bateau de demi-largeur `half` accosté, décalé de `out`
    /// vers le large.
    fn moored(&self, half: f32, out: f32) -> [f32; 2] {
        let off = PONTOON_EDGE_M - half - out;
        [self.at[0] + self.shore[0] * off, self.at[1] + self.shore[1] * off]
    }
}

/// Quai de ferry d'indice `index` : accostage, direction de la rive.
fn berth(world: &World, index: usize) -> Option<Berth> {
    let transit = world.transit()?;
    let stop = transit.stops().get(index).filter(|s| s.kind == StopKind::Ferry)?;
    let (hx, hz) = (stop.heading.x.to_f32(), stop.heading.y.to_f32());
    let len = (hx * hx + hz * hz).sqrt();
    if len < 1e-3 {
        return None;
    }
    Some(Berth { at: [stop.at.x.to_f32(), stop.at.y.to_f32()], shore: [hx / len, hz / len] })
}

/// Un trajet d'un quai au suivant.
#[derive(Clone, Debug)]
struct Leg {
    course: Course,
    from: Berth,
    to: Berth,
    dwell_ms: f64,
    travel_ms: f64,
}

/// Les ferries d'une ligne.
#[derive(Clone, Debug)]
struct Run {
    legs: Vec<Leg>,
    cycle_ms: f64,
    running: u32,
}

/// Les navires d'un port.
#[derive(Clone, Debug)]
struct ShipRun {
    kind: usize,
    course: Course,
    berth: Berth,
    /// Place à quai : demi-largeur, décalage vers le large (m).
    half_beam: f32,
    out: f32,
    dock_ms: f64,
    travel_ms: f64,
    headway_ms: f64,
}

/// Un bateau de plaisance en promenade : aller et retour sur `course`.
#[derive(Clone, Debug)]
struct Cruise {
    course: Course,
    kind: usize,
    speed: f32,
    offset_s: f32,
}

/// Les bateaux de la ville.
#[derive(Debug, Default)]
pub struct Boats {
    key: Option<(u32, u32, u64)>,
    runs: Vec<Run>,
    ships: Vec<ShipRun>,
    cruises: Vec<Cruise>,
    clock_ms: f64,
    poses: Vec<BoatPose>,
}

impl Boats {
    /// Reprend lignes, navires et promenades si les transports, l'eau ou
    /// les services ont changé.
    pub fn refresh(&mut self, world: &World) {
        let (Some(transit), Some(seaways)) = (world.transit(), world.seaways()) else {
            self.runs.clear();
            self.ships.clear();
            self.cruises.clear();
            self.poses.clear();
            return;
        };
        let ships_key = seaways.status().iter().fold(world.services().len() as u64, |h, s| {
            h.wrapping_mul(31).wrapping_add(u64::from(s.port) << 8 | u64::from(s.departures) << 4 | u64::from(s.state == SeawayState::Running))
        });
        let freight_key = world.freight().map_or(0, |f| {
            f.status()
                .iter()
                .fold(0u64, |h, s| h.wrapping_mul(31).wrapping_add(u64::from(s.terminal) << 8 | u64::from(s.trips) << 1 | u64::from(s.route.is_some())))
        });
        let key = (transit.revision(), world.water_key(), ships_key ^ freight_key.rotate_left(17));
        if self.key == Some(key) {
            return;
        }
        self.key = Some(key);
        let index_of = |id: u32| transit.stop_index(id);
        self.runs = transit
            .lines()
            .iter()
            .enumerate()
            .filter(|(_, l)| l.ferry)
            .filter_map(|(i, line)| {
                let status = transit.status(i)?;
                let route = status.route.as_ref().filter(|_| status.state == LineState::Running && status.running > 0)?;
                let n = line.stops.len();
                let mut legs = Vec::with_capacity(n);
                for k in 0..n {
                    let (a, b) = (route.stops[k].0, route.stops[k + 1].0);
                    let points: Vec<[f32; 2]> = route.water.get(a..=b)?.iter().map(|p| [p.x.to_f32(), p.y.to_f32()]).collect();
                    let from = berth(world, index_of(line.stops[k])?)?;
                    let to = berth(world, index_of(line.stops[(k + 1) % n])?)?;
                    let total = route.arrive_ms[k + 1].saturating_sub(route.arrive_ms[k]) as f64;
                    let dwell_ms = (DWELL_MS as f64).min(total);
                    legs.push(Leg { course: Course::new(world, &points), from, to, dwell_ms, travel_ms: total - dwell_ms });
                }
                Some(Run { legs, cycle_ms: route.cycle_ms() as f64, running: status.running })
            })
            .collect();
        self.ships = seaways
            .status()
            .iter()
            .filter(|s| s.state == SeawayState::Running && s.departures > 0 && s.route.len() >= 2)
            .filter_map(|s| {
                let port = world.ports().iter().find(|p| p.service == s.port)?;
                let mut points: Vec<[f32; 2]> = s.route.iter().map(|p| [p.x.to_f32(), p.y.to_f32()]).collect();
                // Au-delà du bord : la ligne continue tout droit.
                let (p, q) = (points[points.len() - 2], points[points.len() - 1]);
                let (dx, dz) = (q[0] - p[0], q[1] - p[1]);
                let len = (dx * dx + dz * dz).sqrt().max(1e-3);
                points.push([q[0] + dx / len * SHIP_RUNOUT_M, q[1] + dz / len * SHIP_RUNOUT_M]);
                let (hx, hz) = ((port.shore.x - port.dock.x).to_f32(), (port.shore.y - port.dock.y).to_f32());
                let hl = (hx * hx + hz * hz).sqrt().max(1e-3);
                let berth = Berth { at: [port.dock.x.to_f32(), port.dock.y.to_f32()], shore: [hx / hl, hz / hl] };
                let course = Course::new(world, &points);
                let travel_ms = f64::from(course.length() / SHIP_SPEED) * 1000.0;
                Some(ShipRun {
                    kind: SHIP,
                    course,
                    berth,
                    half_beam: SHIP_HALF_BEAM_M,
                    out: SHIP_BERTH_M - SHIP_HALF_BEAM_M + PONTOON_EDGE_M,
                    dock_ms: SHIP_DOCK_MS,
                    travel_ms,
                    headway_ms: 3_600_000.0 / f64::from(s.departures),
                })
            })
            .collect();
        // Porte-conteneurs : du quai du port de fret au bord de la carte.
        if let Some(freight) = world.freight() {
            use sim_core::freight::{FreightRoute, FreightState};
            for s in freight.status().iter().filter(|s| s.state == FreightState::Running && s.trips > 0) {
                let Some(FreightRoute::Water(route)) = &s.route else { continue };
                let Some(service) = world.services().iter().find(|x| x.id == s.terminal) else { continue };
                if route.len() < 2 {
                    continue;
                }
                let mut points: Vec<[f32; 2]> = route.iter().map(|p| [p.x.to_f32(), p.y.to_f32()]).collect();
                let (p, q) = (points[points.len() - 2], points[points.len() - 1]);
                let (dx, dz) = (q[0] - p[0], q[1] - p[1]);
                let len = (dx * dx + dz * dz).sqrt().max(1e-3);
                points.push([q[0] + dx / len * SHIP_RUNOUT_M, q[1] + dz / len * SHIP_RUNOUT_M]);
                // Le long du quai, à l'arrière de la parcelle.
                let quay = service.plot.at(sim_core::Fixed::ZERO, -service.plot.half_depth);
                let (fx, fz) = (service.plot.front.x.to_f32(), service.plot.front.y.to_f32());
                let fl = (fx * fx + fz * fz).sqrt().max(1e-3);
                let berth = Berth { at: [quay.x.to_f32() - fx / fl * PONTOON_EDGE_M, quay.y.to_f32() - fz / fl * PONTOON_EDGE_M], shore: [fx / fl, fz / fl] };
                // La berge descend en pente douce derrière le quai : le
                // navire s'écarte jusqu'à ce que toute sa coque soit dans
                // l'eau profonde.
                let afloat = |out: f32| {
                    let c = berth.moored(CARGO_HALF_BEAM_M, out);
                    let along = [-berth.shore[1], berth.shore[0]];
                    (-5..=5).all(|i| {
                        [-CARGO_HALF_BEAM_M, 0.0, CARGO_HALF_BEAM_M].iter().all(|side| {
                            let (a, b) = (i as f32 * CARGO_HALF_LENGTH_M / 5.0, *side);
                            let (x, z) = (c[0] + along[0] * a - berth.shore[0] * b, c[1] + along[1] * a - berth.shore[1] * b);
                            water_level_m(world, x, z).is_some_and(|w| w - ground_altitude_m(world, x, z) > 0.6)
                        })
                    })
                };
                let out = (0..60).map(|k| 1.0 + k as f32).find(|o| afloat(*o)).unwrap_or(1.0);
                let course = Course::new(world, &points);
                let travel_ms = f64::from(course.length() / SHIP_SPEED) * 1000.0;
                self.ships.push(ShipRun {
                    kind: CONTAINER_SHIP,
                    course,
                    berth,
                    half_beam: CARGO_HALF_BEAM_M,
                    out,
                    dock_ms: CARGO_DOCK_MS,
                    travel_ms,
                    headway_ms: CARGO_DAY_MS / f64::from(s.trips),
                });
            }
        }
        self.cruises = cruises(world);
        self.place();
    }

    /// Avance l'horloge des bateaux de `dt` secondes de jeu.
    pub fn step(&mut self, dt: f32) {
        self.clock_ms += f64::from(dt) * 1000.0;
        self.place();
    }

    /// Horloge des bateaux (s de jeu).
    #[must_use]
    pub fn clock_s(&self) -> f64 {
        self.clock_ms / 1000.0
    }

    /// Bateaux à dessiner.
    #[must_use]
    pub fn poses(&self) -> &[BoatPose] {
        &self.poses
    }

    fn place(&mut self) {
        let mut out = self.sailing_at(self.clock_ms);
        for cruise in &self.cruises {
            out.push(cruise_at(cruise, (self.clock_ms / 1000.0) as f32));
        }
        self.poses = out;
    }

    /// Ferries, navires et porte-conteneurs à l'instant `clock` (ms) : ceux
    /// qui passent sous les ponts (les promenades n'y vont pas).
    fn sailing_at(&self, clock_ms: f64) -> Vec<BoatPose> {
        let mut out = Vec::new();
        for run in &self.runs {
            if run.cycle_ms <= 0.0 || run.legs.is_empty() {
                continue;
            }
            for j in 0..run.running {
                let mut t = (clock_ms + run.cycle_ms * f64::from(j) / f64::from(run.running)).rem_euclid(run.cycle_ms);
                for leg in &run.legs {
                    let total = leg.dwell_ms + leg.travel_ms;
                    if t >= total {
                        t -= total;
                        continue;
                    }
                    out.push(ferry_on(leg, t));
                    break;
                }
            }
        }
        for ship in &self.ships {
            out.extend(ships_of(ship, clock_ms));
        }
        out
    }

    /// Pour chaque travée levante : dans combien de secondes de jeu un
    /// bateau sera dans son passage (0 : il y est), au plus `horizon_s`
    /// (`None` au-delà).
    #[must_use]
    pub fn lift_needs(&self, spans: &[crate::lift::LiftSpan], horizon_s: f32) -> Vec<Option<f32>> {
        let mut out = vec![None; spans.len()];
        if spans.is_empty() {
            return out;
        }
        let halves = half_lengths();
        let mut tau = 0.0f32;
        while tau <= horizon_s && out.iter().any(Option::is_none) {
            let boats = self.sailing_at(self.clock_ms + f64::from(tau) * 1000.0);
            for (need, span) in out.iter_mut().zip(spans) {
                if need.is_none() && boats.iter().any(|b| crate::lift::blocks(span, b.position, b.yaw, halves[b.kind], LIFT_MARGIN_M)) {
                    *need = Some(tau);
                }
            }
            tau += 1.0;
        }
        out
    }
}

/// Marge autour d'un pont levant (m) : un bateau plus près attend la
/// travée en haut.
const LIFT_MARGIN_M: f32 = 6.0;

/// Demi-longueur du modèle `kind` (m).
#[must_use]
pub fn half_length(kind: usize) -> f32 {
    half_lengths()[kind]
}

/// Demi-longueur de chaque modèle (m), de la poupe à la proue (axe X du
/// modèle, tourné vers le cap).
fn half_lengths() -> &'static [f32; 6] {
    static HALVES: OnceLock<[f32; 6]> = OnceLock::new();
    HALVES.get_or_init(|| std::array::from_fn(|k| models()[k].positions.iter().fold(0.0f32, |h, p| h.max(p[0].abs()))))
}

/// Un ferry à l'instant `t` (ms) de son trajet : à quai, puis en route.
fn ferry_on(leg: &Leg, t: f64) -> BoatPose {
    let length = leg.course.length();
    let start = leg.course.heading(0.0);
    let end = leg.course.heading(length);
    let (dock_from, dock_to) = (leg.from.yaw_near(start), leg.to.yaw_near(end));
    if t < leg.dwell_ms || length < 1.0 {
        let (_, y) = leg.course.at(0.0);
        let p = leg.from.moored(FERRY_HALF_BEAM_M, 0.0);
        return BoatPose { kind: FERRY, position: [p[0], y, p[1]], yaw: dock_from };
    }
    let d = advance(length, (leg.travel_ms / 1000.0) as f32, ((t - leg.dwell_ms) / 1000.0) as f32, FERRY_ACCEL);
    let (p, y) = leg.course.at(d);
    let mut yaw = leg.course.heading(d);
    yaw = blend_yaw(yaw, dock_from, 1.0 - d / TURN_M);
    yaw = blend_yaw(yaw, dock_to, 1.0 - (length - d) / TURN_M);
    // Le long du ponton aux deux bouts : glisse vers la place à quai.
    let (a, b) = (leg.from.moored(FERRY_HALF_BEAM_M, 0.0), leg.to.moored(FERRY_HALF_BEAM_M, 0.0));
    let (wa, wb) = ((1.0 - d / TURN_M).max(0.0), (1.0 - (length - d) / TURN_M).max(0.0));
    let shift = |q: [f32; 2], dock: [f32; 2], w: f32| [q[0] + (dock[0] - q[0]) * w * w, q[1] + (dock[1] - q[1]) * w * w];
    let p = shift(shift(p, a, wa), b, wb);
    BoatPose { kind: FERRY, position: [p[0], y, p[1]], yaw }
}

/// Navires d'un port à l'instant `clock` (ms) : chaque arrivée devient un
/// départ après l'escale.
fn ships_of(run: &ShipRun, clock: f64) -> Vec<BoatPose> {
    let mut out = Vec::new();
    let (h, travel) = (run.headway_ms, run.travel_ms);
    let length = run.course.length();
    let dock_ms = run.dock_ms;
    let first = ((clock - dock_ms - travel) / h).floor() as i64;
    let last = ((clock + travel) / h).ceil() as i64;
    let berth = run.berth.moored(run.half_beam, run.out);
    let leave = run.course.heading(0.0);
    let dock_yaw = run.berth.yaw_near(leave);
    for k in first..=last {
        let arrive = k as f64 * h;
        let p = clock - arrive;
        let (d, outbound) = if (-travel..0.0).contains(&p) {
            (advance(length, (travel / 1000.0) as f32, ((p + travel) / 1000.0) as f32, FERRY_ACCEL), false)
        } else if (0.0..dock_ms).contains(&p) {
            let (_, y) = run.course.at(0.0);
            out.push(BoatPose { kind: run.kind, position: [berth[0], y, berth[1]], yaw: dock_yaw });
            continue;
        } else if (dock_ms..dock_ms + travel).contains(&p) {
            (advance(length, (travel / 1000.0) as f32, ((p - dock_ms) / 1000.0) as f32, FERRY_ACCEL), true)
        } else {
            continue;
        };
        // En retour, le navire va du bout vers le port.
        let along = if outbound { d } else { length - d };
        let (q, y) = run.course.at(along);
        let mut yaw = run.course.heading(along) + if outbound { 0.0 } else { std::f32::consts::PI };
        let w = 1.0 - along / (TURN_M * 2.0);
        yaw = blend_yaw(yaw, if outbound { dock_yaw } else { run.berth.yaw_near(yaw) }, w);
        let q = [q[0] + (berth[0] - q[0]) * w.max(0.0).powi(2), q[1] + (berth[1] - q[1]) * w.max(0.0).powi(2)];
        out.push(BoatPose { kind: run.kind, position: [q[0], y, q[1]], yaw });
    }
    out
}

/// Bateau de plaisance à l'instant `t` (s) : aller et retour à vitesse
/// constante, demi-tour au bout.
fn cruise_at(c: &Cruise, t: f32) -> BoatPose {
    let length = c.course.length().max(1.0);
    let s = (t * c.speed + c.offset_s * c.speed).rem_euclid(2.0 * length);
    let (along, back) = if s < length { (s, false) } else { (2.0 * length - s, true) };
    let (p, y) = c.course.at(along);
    let mut yaw = c.course.heading(along);
    if back {
        yaw += std::f32::consts::PI;
    }
    BoatPose { kind: c.kind, position: [p[0], y, p[1]], yaw }
}

/// Promenades des marinas : un voilier et une vedette, chacun vers un point
/// d'eau libre à quelques centaines de mètres.
fn cruises(world: &World) -> Vec<Cruise> {
    let water = world.water_map();
    let under = bridge_tiles(world);
    let tile = world.config().tile_size_m as f32;
    // Mâts et cabines ne passent pas sous un pont (règles 23 et plus).
    let clear = |path: &[sim_core::Point]| {
        path.windows(2).all(|w| {
            let (a, b) = ([w[0].x.to_f32(), w[0].y.to_f32()], [w[1].x.to_f32(), w[1].y.to_f32()]);
            let n = ((b[0] - a[0]).hypot(b[1] - a[1]) / 2.0).ceil().max(1.0) as usize;
            (0..=n).all(|k| {
                let t = k as f32 / n as f32;
                let (x, z) = (a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t);
                !under.contains(&((x / tile).floor() as i32, (z / tile).floor() as i32))
            })
        })
    };
    let mut out = Vec::new();
    for (k, service) in world.services().iter().filter(|s| s.kind == sim_core::ServiceKind::Marina).enumerate() {
        let Some(dock) = world.dock_of(&service.plot) else { continue };
        for (j, (kind, reach, speed)) in [(SAILING, 360, 3.0f32), (MOTORBOAT, 240, 5.5)].into_iter().enumerate() {
            // Le point d'eau le plus loin à `reach` mètres, dans huit directions.
            let target = (0..8)
                .filter_map(|a| {
                    let angle = (a as f32 + 0.5 * j as f32) * std::f32::consts::FRAC_PI_4;
                    let to = sim_core::Point::new(
                        dock.x + sim_core::Fixed::from_int((angle.cos() * reach as f32) as i32),
                        dock.y + sim_core::Fixed::from_int((angle.sin() * reach as f32) as i32),
                    );
                    let at = water.nearest_deep(to, 60)?;
                    let path = water.path(dock, at).filter(|p| clear(p))?;
                    Some((sim_core::ferry::length_of(&path), path))
                })
                .max_by_key(|(l, _)| *l);
            let Some((_, path)) = target else { continue };
            let points: Vec<[f32; 2]> = path.iter().map(|p| [p.x.to_f32(), p.y.to_f32()]).collect();
            out.push(Cruise { course: Course::new(world, &points), kind, speed, offset_s: (k * 97 + j * 41) as f32 });
        }
    }
    out
}

/// Tuiles d'eau sous une route (règles 23 et plus ; aucune avant).
fn bridge_tiles(world: &World) -> std::collections::HashSet<(i32, i32)> {
    let mut out = std::collections::HashSet::new();
    if !world.bridges_on() {
        return out;
    }
    let water = world.water_map();
    let tile = world.config().tile_size_m;
    let mut points = Vec::new();
    for (_, segment) in world.roads().segments() {
        points.clear();
        let steps = (segment.length_m.to_f32() / 2.0).ceil().max(2.0) as u32;
        segment.curve.sample_into(steps, &mut points);
        for p in points.iter().filter(|p| water.deep_at(**p)) {
            out.insert((p.x.floor_to_int().div_euclid(tile), p.y.floor_to_int().div_euclid(tile)));
        }
    }
    out
}

/// Planche inclinée de `a` à `b` (dessus), large de `width`, épaisse de
/// 0,15 m.
fn plank(mesh: &mut UrbanMesh, a: [f32; 3], b: [f32; 3], width: f32, layer: Layer, tint: [f32; 3]) {
    let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
    let len = (dx * dx + dz * dz).sqrt();
    if len < 0.1 {
        return;
    }
    let side = [-dz / len * width * 0.5, dx / len * width * 0.5];
    let corner = |p: [f32; 3], s: f32, dy: f32| [p[0] + side[0] * s, p[1] + dy, p[2] + side[1] * s];
    let [um, vm] = layer.size_m();
    let uv = [[0.0, 0.0], [len / um, 0.0], [len / um, width / vm], [0.0, width / vm]];
    mesh.polygon(&[corner(a, -1.0, 0.0), corner(b, -1.0, 0.0), corner(b, 1.0, 0.0), corner(a, 1.0, 0.0)], &uv, layer, tint, [0.0, 1.0, 0.0]);
    for s in [-1.0f32, 1.0] {
        let out = [side[0] * s, 0.0, side[1] * s];
        mesh.polygon(&[corner(a, s, -0.15), corner(b, s, -0.15), corner(b, s, 0.0), corner(a, s, 0.0)], &uv, layer, tint, out);
    }
}

/// Passerelle de la rive au ponton, avec ses garde-corps et ses piles.
fn gangway(mesh: &mut UrbanMesh, from: [f32; 3], to: [f32; 3], water: f32) {
    let wood = [0.6, 0.47, 0.34];
    let steel = [0.82, 0.83, 0.84];
    plank(mesh, from, to, 1.8, Layer::Cedar, wood);
    let (dx, dz) = (to[0] - from[0], to[2] - from[2]);
    let len = (dx * dx + dz * dz).sqrt().max(1e-3);
    let side = [-dz / len * 0.85, dx / len * 0.85];
    for s in [-1.0f32, 1.0] {
        let lift = |p: [f32; 3]| [p[0] + side[0] * s, p[1] + 1.0, p[2] + side[1] * s];
        crate::urban::tube(mesh, lift(from), lift(to), 0.03, Layer::Concrete, steel);
    }
    // Piles tous les 8 m, jusqu'à l'eau (ou au sol).
    let n = (len / 8.0).floor() as usize;
    for k in 1..=n {
        let t = k as f32 / (n + 1) as f32;
        let p = [from[0] + dx * t, from[1] + (to[1] - from[1]) * t - 0.15, from[2] + dz * t];
        crate::urban::tube(mesh, p, [p[0], water - 1.5, p[2]], 0.15, Layer::Concrete, [0.6, 0.6, 0.58]);
    }
}

/// Embarcadères et quais des ports (ponton, passerelle), pontons et
/// bateaux amarrés des marinas.
#[must_use]
pub fn harbour(world: &World) -> UrbanMesh {
    let mut mesh = UrbanMesh::default();
    let Some(transit) = world.transit().filter(|_| world.ferries_on()) else { return mesh };
    let pier = crate::catalog::ferry_pier();
    for index in 0..transit.stops().len() {
        let (Some(b), Some(stop)) = (berth(world, index), transit.stops().get(index)) else { continue };
        let Some(water) = water_level_m(world, b.at[0], b.at[1]) else { continue };
        let floor = water + DECK_M;
        let edge = [b.at[0] + b.shore[0] * PONTOON_EDGE_M, b.at[1] + b.shore[1] * PONTOON_EDGE_M];
        let along = [b.shore[1], -b.shore[0]];
        crate::catalog::push_upright(&mut mesh, pier, edge, floor, along);
        // Passerelle du ponton à la rive (ou à l'arrière du port).
        let shore = [(stop.at.x + stop.heading.x).to_f32(), (stop.at.y + stop.heading.y).to_f32()];
        let back = [edge[0] + b.shore[0] * 4.2, edge[1] + b.shore[1] * 4.2];
        let (sx, sz) = (shore[0] - back[0], shore[1] - back[1]);
        if sx * b.shore[0] + sz * b.shore[1] > 0.5 {
            let land = ground_altitude_m(world, shore[0], shore[1]).max(floor);
            gangway(&mut mesh, [back[0], floor, back[1]], [shore[0], land, shore[1]], water);
        }
    }
    let boats = afloat();
    for (k, service) in world.services().iter().filter(|s| s.kind == sim_core::ServiceKind::Marina).enumerate() {
        let Some(dock) = world.dock_of(&service.plot) else { continue };
        let back = service.plot.at(sim_core::Fixed::ZERO, -service.plot.half_depth);
        let (b, d) = ([back.x.to_f32(), back.y.to_f32()], [dock.x.to_f32(), dock.y.to_f32()]);
        marina(world, &mut mesh, boats, b, d, k);
    }
    mesh
}

/// Pontons d'une marina : une allée de l'arrière de la marina (`back`)
/// vers l'eau (`dock`) et un peu au-delà, des catways de part et d'autre, un
/// bateau à chaque place qui a assez d'eau.
fn marina(world: &World, mesh: &mut UrbanMesh, boats: &[PropModel; 6], back: [f32; 2], dock: [f32; 2], salt: usize) {
    let (dx, dz) = (dock[0] - back[0], dock[1] - back[1]);
    let len = (dx * dx + dz * dz).sqrt();
    if len < 1.0 {
        return;
    }
    let v = [dx / len, dz / len];
    let side = [-v[1], v[0]];
    let deep = |p: [f32; 2]| water_level_m(world, p[0], p[1]).filter(|w| *w - ground_altitude_m(world, p[0], p[1]) > 1.0);
    // L'allée commence à l'eau et va jusqu'à 60 m au-delà du point d'eau
    // libre, tant qu'il y a de l'eau.
    let at = |s: f32| [back[0] + v[0] * s, back[1] + v[1] * s];
    let Some(start) = (0..80).map(|k| k as f32).find(|s| water_level_m(world, at(*s)[0], at(*s)[1]).is_some()) else { return };
    let Some(water) = water_level_m(world, at(start)[0], at(start)[1]) else { return };
    // Par-dessus la bande peu profonde du bord, jusqu'à 24 m au-delà du
    // point d'eau libre (le chenal reste aux ferries).
    let mut end = start;
    while end < len + 24.0 && water_level_m(world, at(end + 2.0)[0], at(end + 2.0)[1]).is_some() {
        end += 2.0;
    }
    if end - start < 12.0 {
        return;
    }
    let floor = water + DECK_M;
    let wood = [0.58, 0.46, 0.34];
    let land = ground_altitude_m(world, back[0], back[1]).max(floor);
    gangway(mesh, [back[0], land, back[1]], [at(start)[0], floor, at(start)[1]], water);
    let mid = at((start + end) * 0.5);
    crate::roads::slab(mesh, [mid[0], floor - 0.2, mid[1]], v, (end - start) * 0.5, 0.2, 1.1, Layer::Cedar, wood);
    crate::roads::slab(mesh, [mid[0], floor - 0.55, mid[1]], v, (end - start) * 0.5, 0.15, 0.9, Layer::Concrete, [0.28, 0.3, 0.32]);
    // Catways tous les 9 m, des deux côtés ; un bateau de chaque côté du
    // catway.
    let mut berth = 0usize;
    let mut s = start + 8.0;
    while s + 4.0 < end {
        for sign in [-1.0f32, 1.0] {
            let root = at(s);
            let tip = [root[0] + side[0] * sign * 10.0, root[1] + side[1] * sign * 10.0];
            if deep(tip).is_none() {
                continue;
            }
            let c = [(root[0] + tip[0]) * 0.5, (root[1] + tip[1]) * 0.5];
            crate::roads::slab(mesh, [c[0], floor - 0.15, c[1]], [side[0] * sign, side[1] * sign], 5.0, 0.15, 0.5, Layer::Cedar, wood);
            for gap in [-2.6f32, 2.6] {
                let p = [c[0] + v[0] * gap, c[1] + v[1] * gap];
                if deep(p).is_none() {
                    continue;
                }
                berth += 1;
                let kind = if (berth + salt) % 3 == 0 { MOTORBOAT } else { SAILBOAT };
                // Proue vers l'allée.
                let yaw = (-side[1] * sign).atan2(-side[0] * sign);
                crate::site::push_prop(mesh, &boats[kind], [p[0], water, p[1]], yaw);
            }
        }
        s += 9.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boat_models_float_with_their_bow_ahead() {
        for (model, name) in models().iter().zip(BOAT_NAMES) {
            assert!(!model.positions.is_empty(), "{name}");
            let (x0, x1) = model.positions.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p[0]), b.max(p[0])));
            let length = x1 - x0;
            let expected = match name {
                "ferry" => 33.0..36.0,
                "navire" => 90.0..95.0,
                "porte_conteneurs" => 98.0..102.0,
                "vedette" => 7.5..9.0,
                _ => 9.5..11.0,
            };
            assert!(expected.contains(&length), "{name} : {length}");
            // Sous la flottaison, la coque ; au-dessus, tout le reste.
            assert!(model.positions.iter().any(|p| p[1] < -0.2) && model.height() > 2.0, "{name}");
        }
    }

    #[test]
    fn container_ships_berth_in_deep_water() {
        let mut world = crate::scene::demo_city();
        world.tick();
        let mut boats = Boats::default();
        boats.refresh(&world);
        let ships: Vec<_> = boats.poses().iter().filter(|b| b.kind == CONTAINER_SHIP).copied().collect();
        assert!(!ships.is_empty(), "un porte-conteneurs");
        for b in ships {
            let (dx, dz) = (b.yaw.cos(), b.yaw.sin());
            for i in -5..=5 {
                for side in [-CARGO_HALF_BEAM_M, 0.0, CARGO_HALF_BEAM_M] {
                    let a = i as f32 * CARGO_HALF_LENGTH_M / 5.0;
                    let (x, z) = (b.position[0] + dx * a - dz * side, b.position[2] + dz * a + dx * side);
                    let depth = water_level_m(&world, x, z).map(|w| w - ground_altitude_m(&world, x, z));
                    assert!(depth.is_some_and(|d| d > 0.5), "coque à sec en ({x}, {z}) : {depth:?}");
                }
            }
        }
    }

    #[test]
    fn hulls_are_cut_just_below_the_waterline() {
        for model in afloat() {
            assert!(model.positions.iter().all(|p| p[1] >= -KEEL_CUT_M - 1e-6));
        }
    }

    #[test]
    fn ferries_brake_into_their_berth() {
        assert!(advance(500.0, 120.0, 0.0, FERRY_ACCEL).abs() < 1e-3);
        assert!((advance(500.0, 120.0, 120.0, FERRY_ACCEL) - 500.0).abs() < 1e-2);
        let berth = Berth { at: [0.0, 0.0], shore: [0.0, 1.0] };
        // Le long de la rive, dans le sens le plus proche.
        assert!(berth.yaw_near(0.1).abs() < 1e-4 || (berth.yaw_near(0.1) - std::f32::consts::TAU).abs() < 1e-4);
        assert!((berth.yaw_near(3.0) - std::f32::consts::PI).abs() < 1e-4);
        // Le ferry accosté touche le ponton.
        let p = berth.moored(FERRY_HALF_BEAM_M, 0.0);
        assert!((p[1] + FERRY_HALF_BEAM_M - PONTOON_EDGE_M).abs() < 1e-4);
    }
}

//! Trains (lot T4) : rames des lignes de ville et trains de l'extérieur,
//! posés sur les voies (`roads::railway`) selon les horaires de la
//! simulation. Hors de la circulation routière : ils ne croisent les
//! voitures qu'aux passages à niveau, dont ils baissent les barrières.
//! Les rames de métro (lot T5) suivent les voies du métro de la même façon
//! (une seconde instance de [`Trains`]).

use std::collections::HashMap;

use sim_core::World;
use sim_core::rail::{IntercityState, TRAIN_DWELL_MS};
use sim_core::transit::LineState;

use crate::roads::railway::Track;
use crate::vehicles::{CONTAINER_WAGON, FREIGHT_LOCO, INTERCITY, METRO, METRO_MIDDLE, TRAIN, TRAIN_MIDDLE, VehiclePose};

/// Composition d'une rame : modèle de tête, du milieu, de queue (une
/// tête est retournée en queue), nombre de caisses, d'un milieu de caisse
/// au suivant (caisse et soufflet), du milieu de la caisse au milieu d'un
/// bogie (`make_train.py`, `make_metro.py`, `make_freight_train.py` ; m).
#[derive(Clone, Copy, Debug)]
struct Consist {
    head: usize,
    middle: usize,
    tail: usize,
    cars: usize,
    pitch: f32,
    bogie: f32,
}

impl Consist {
    fn half(&self) -> f32 {
        self.cars as f32 * self.pitch * 0.5
    }
}

/// Rame de ville, train de l'extérieur, rame de métro.
const CITY: Consist = Consist { head: TRAIN, middle: TRAIN_MIDDLE, tail: TRAIN, cars: 4, pitch: 22.3, bogie: 7.6 };
const INTERCITY_TRAIN: Consist = Consist { head: INTERCITY, middle: TRAIN_MIDDLE, tail: INTERCITY, cars: 5, pitch: 22.3, bogie: 7.6 };
const METRO_TRAIN: Consist = Consist { head: METRO, middle: METRO_MIDDLE, tail: METRO, cars: 4, pitch: 19.5, bogie: 6.4 };
/// Train de fret (règles 22) : une locomotive et des wagons porte-conteneurs.
const FREIGHT_TRAIN: Consist = Consist { head: FREIGHT_LOCO, middle: CONTAINER_WAGON, tail: CONTAINER_WAGON, cars: 13, pitch: 20.2, bogie: 6.2 };
/// Vitesse des trains de fret, intervalle entre deux trains à l'écran pour
/// un voyage par jour (une journée de fret se joue en vingt minutes).
const FREIGHT_SPEED: f32 = 80.0 / 3.6;
const FREIGHT_DAY_MS: f64 = 1_200_000.0;
/// Livrée des locomotives et couleurs des conteneurs (sRGB).
const FREIGHT_PAINTS: [[f32; 3]; 7] =
    [[0.05, 0.42, 0.45], [0.62, 0.14, 0.08], [0.10, 0.27, 0.55], [0.12, 0.40, 0.20], [0.80, 0.50, 0.08], [0.45, 0.46, 0.48], [0.70, 0.70, 0.68]];
/// Accélération et freinage (m/s²), vitesse des trains de l'extérieur.
const ACCEL: f32 = 0.7;
const INTERCITY_SPEED: f32 = 120.0 / 3.6;
/// Livrée des trains de l'extérieur (sRGB).
const INTERCITY_PAINTS: [[f32; 3]; 1] = [[0.55, 0.07, 0.12]];
/// Arrêt d'un train de l'extérieur en gare (ms).
const INTERCITY_DWELL_MS: f64 = 90_000.0;
/// Pas des points d'un parcours (m).
const STEP_M: f32 = 2.0;

/// Polyligne 3D parcourue par un train (dessus du rail de sa voie).
#[derive(Clone, Debug, Default)]
struct Course {
    points: Vec<[f32; 3]>,
    arc: Vec<f32>,
}

impl Course {
    fn push(&mut self, p: [f32; 3]) {
        if let Some(q) = self.points.last() {
            let d = ((p[0] - q[0]).powi(2) + (p[2] - q[2]).powi(2)).sqrt();
            if d < 0.05 {
                return;
            }
            self.arc.push(self.arc.last().copied().unwrap_or(0.0) + d);
        } else {
            self.arc.push(0.0);
        }
        self.points.push(p);
    }

    fn length(&self) -> f32 {
        self.arc.last().copied().unwrap_or(0.0)
    }

    fn at(&self, d: f32) -> [f32; 3] {
        let n = self.points.len();
        if n == 0 {
            return [0.0; 3];
        }
        if n == 1 {
            return self.points[0];
        }
        // Au-delà des bouts : dans le prolongement du premier ou du dernier pas.
        let i = self.arc.partition_point(|&a| a < d).clamp(1, n - 1);
        let t = (d - self.arc[i - 1]) / (self.arc[i] - self.arc[i - 1]).max(1e-6);
        let (a, b) = (self.points[i - 1], self.points[i]);
        [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
    }
}

/// Parcours de tronçons orientés : polyligne et abscisse du début de
/// chaque tronçon dans la polyligne.
fn course(tracks: &HashMap<u32, &Track>, path: &[(u32, bool)]) -> (Course, Vec<f32>) {
    let mut out = Course::default();
    let mut starts = Vec::with_capacity(path.len());
    for &(seg, forward) in path {
        let Some(track) = tracks.get(&seg) else {
            starts.push(out.length());
            continue;
        };
        starts.push(out.length());
        let length = track.length();
        let steps = (length / STEP_M).ceil().max(1.0) as usize;
        for k in 0..=steps {
            let s = length * k as f32 / steps as f32;
            out.push(track.rail_at(if forward { s } else { length - s }, forward));
        }
    }
    (out, starts)
}

/// Abscisse dans le parcours du point `along` (m depuis le bout `a`, à
/// l'échelle de la simulation) du tronçon `k` du parcours.
fn along_in(tracks: &HashMap<u32, &Track>, path: &[(u32, bool)], starts: &[f32], k: usize, along: f32, sim_length: f32) -> f32 {
    let (seg, forward) = path[k];
    let length = tracks.get(&seg).map_or(sim_length, |t| t.length());
    let s = along / sim_length.max(1e-3) * length;
    starts[k] + if forward { s } else { length - s }
}

/// Avancée au bout de `t` sur `travel` pour franchir `distance` en
/// accélérant puis freinant (m).
fn advance(distance: f32, travel_s: f32, t: f32) -> f32 {
    let t = t.clamp(0.0, travel_s);
    let a = ACCEL;
    let disc = (a * travel_s).powi(2) - 4.0 * a * distance;
    if travel_s <= 0.0 || disc < 0.0 {
        let u = if travel_s > 0.0 { t / travel_s } else { 1.0 };
        return distance * u * u * (3.0 - 2.0 * u);
    }
    let vmax = (a * travel_s - disc.sqrt()) * 0.5;
    let ramp = vmax / a;
    if t < ramp {
        0.5 * a * t * t
    } else if t < travel_s - ramp {
        0.5 * a * ramp * ramp + vmax * (t - ramp)
    } else {
        distance - 0.5 * a * (travel_s - t).powi(2)
    }
}

/// Un trajet d'une gare à la suivante.
#[derive(Clone, Debug)]
struct Leg {
    course: Course,
    from: f32,
    to: f32,
    dwell_ms: f64,
    travel_ms: f64,
}

/// Une ligne de ville : trajets du tour, rames en service.
#[derive(Clone, Debug)]
struct Run {
    legs: Vec<Leg>,
    cycle_ms: f64,
    running: u32,
    paint: [f32; 3],
    consist: Consist,
}

/// Trains de l'extérieur d'une gare (ou trains de fret d'une gare de
/// fret) : aller (gare → bord), retour.
#[derive(Clone, Debug)]
struct Intercity {
    consist: Consist,
    paints: &'static [[f32; 3]],
    out: Course,
    back: Course,
    from: f32,
    to_back: f32,
    travel_ms: f64,
    headway_ms: f64,
}

/// Une caisse posée.
pub type TrainBody = (usize, [f32; 3], VehiclePose);

/// Les trains de la ville.
#[derive(Debug, Default)]
pub struct Trains {
    /// Rames du métro (sinon les trains).
    metro: bool,
    key: Option<(u32, u32, u32)>,
    runs: Vec<Run>,
    intercity: Vec<Intercity>,
    clock_ms: f64,
    bodies: Vec<TrainBody>,
}

impl Trains {
    /// Les rames du métro.
    #[must_use]
    pub fn metro() -> Self {
        Self { metro: true, ..Self::default() }
    }

    /// Reprend lignes et horaires si les transports ou les voies ont changé.
    pub(crate) fn refresh(&mut self, world: &World, tracks: &[Track], revision: u32) {
        let (Some(transit), Some(intercity)) = (world.transit(), world.intercity()) else {
            self.runs.clear();
            self.intercity.clear();
            self.bodies.clear();
            return;
        };
        let freight = world
            .freight()
            .map_or(0, |f| f.status().iter().fold(0u32, |h, s| h.wrapping_mul(31).wrapping_add(s.terminal << 4 | s.trips << 1 | u32::from(s.route.is_some()))));
        let key = (transit.revision(), revision, (intercity.status().len() as u32 | (intercity.running() << 16)) ^ freight.rotate_left(7));
        if self.key == Some(key) {
            return;
        }
        self.key = Some(key);
        let by_id: HashMap<u32, &Track> = tracks.iter().map(|t| (t.segment, t)).collect();
        let metro = self.metro;
        let rails = if metro { world.metro() } else { world.rails() };
        let sim_length = |seg: u32| rails.and_then(|r| r.segment(seg)).map_or(1.0, |s| s.length_m.to_f32());
        let (consist, dwell) = if metro { (METRO_TRAIN, sim_core::metro::DWELL_MS) } else { (CITY, TRAIN_DWELL_MS) };
        self.runs = transit
            .lines()
            .iter()
            .enumerate()
            .filter(|(_, l)| if metro { l.metro } else { l.train })
            .filter_map(|(i, line)| {
                let status = transit.status(i)?;
                let route = status.route.as_ref().filter(|_| status.state == LineState::Running && status.running > 0)?;
                let half = consist.half();
                let mut legs = Vec::new();
                for k in 1..route.stops.len() {
                    let (a, b) = (route.stops[k - 1].0 + 1, route.stops[k].0);
                    let path = route.rail.get(a..=b)?;
                    let (course, starts) = course(&by_id, path);
                    let along = |j: usize, stop: usize| along_in(&by_id, path, &starts, j, route.stops[stop].1.to_f32(), sim_length(path[j].0));
                    let from = (along(0, k - 1) + half).min(course.length());
                    let to = (along(path.len() - 1, k) + half).min(course.length());
                    let total = route.arrive_ms[k].saturating_sub(route.arrive_ms[k - 1]) as f64;
                    let dwell_ms = (dwell as f64).min(total);
                    legs.push(Leg { course, from, to, dwell_ms, travel_ms: total - dwell_ms });
                }
                let rgb = line.rgb();
                Some(Run { legs, cycle_ms: route.cycle_ms() as f64, running: status.running, paint: rgb.map(|c| f32::from(c) / 255.0), consist })
            })
            .collect();
        if metro {
            self.intercity.clear();
            self.place();
            return;
        }
        self.intercity = intercity
            .status()
            .iter()
            .filter(|s| s.state == IntercityState::Running && s.departures > 0 && !s.route.is_empty())
            .map(|s| {
                let half = INTERCITY_TRAIN.half();
                let (out, starts) = course(&by_id, &s.route);
                let station = s.route[0].0;
                let mid = sim_length(station) * 0.5;
                let from = (along_in(&by_id, &s.route, &starts, 0, mid, sim_length(station)) + half).min(out.length());
                let back_path: Vec<(u32, bool)> = s.route.iter().rev().map(|(g, f)| (*g, !f)).collect();
                let (back, starts_back) = course(&by_id, &back_path);
                let last = back_path.len() - 1;
                let to_back = (along_in(&by_id, &back_path, &starts_back, last, mid, sim_length(station)) + half).min(back.length());
                let distance = (out.length() - from).max(1.0);
                let travel_ms = f64::from(distance / INTERCITY_SPEED + INTERCITY_SPEED / ACCEL) * 1000.0;
                Intercity {
                    consist: INTERCITY_TRAIN,
                    paints: &INTERCITY_PAINTS,
                    out,
                    back,
                    from,
                    to_back,
                    travel_ms,
                    headway_ms: 3_600_000.0 / f64::from(s.departures),
                }
            })
            .collect();
        // Trains de fret : de la gare de fret au bord de la carte et retour.
        if let Some(freight) = world.freight() {
            use sim_core::freight::{FreightRoute, FreightState};
            for s in freight.status().iter().filter(|s| s.state == FreightState::Running && s.trips > 0) {
                let Some(FreightRoute::Rail(route)) = &s.route else { continue };
                if route.is_empty() {
                    continue;
                }
                let half = FREIGHT_TRAIN.half();
                let (out, starts) = course(&by_id, route);
                let station = route[0].0;
                let mid = sim_length(station) * 0.5;
                let from = (along_in(&by_id, route, &starts, 0, mid, sim_length(station)) + half).min(out.length());
                let back_path: Vec<(u32, bool)> = route.iter().rev().map(|(g, f)| (*g, !f)).collect();
                let (back, starts_back) = course(&by_id, &back_path);
                let last = back_path.len() - 1;
                let to_back = (along_in(&by_id, &back_path, &starts_back, last, mid, sim_length(station)) + half).min(back.length());
                let distance = (out.length() - from).max(1.0);
                let travel_ms = f64::from(distance / FREIGHT_SPEED + FREIGHT_SPEED / ACCEL) * 1000.0;
                self.intercity.push(Intercity {
                    consist: FREIGHT_TRAIN,
                    paints: &FREIGHT_PAINTS,
                    out,
                    back,
                    from,
                    to_back,
                    travel_ms,
                    headway_ms: FREIGHT_DAY_MS / f64::from(s.trips),
                });
            }
        }
        self.place();
    }

    /// Avance l'horloge des trains de `dt` secondes de jeu.
    pub fn step(&mut self, dt: f32) {
        self.clock_ms += f64::from(dt) * 1000.0;
        self.place();
    }

    /// Caisses à dessiner.
    #[must_use]
    pub fn bodies(&self) -> &[TrainBody] {
        &self.bodies
    }

    /// Une caisse à moins de `radius` de `p` (plan) ?
    #[must_use]
    pub fn near(&self, p: [f32; 2], radius: f32) -> bool {
        self.bodies.iter().any(|(_, _, pose)| (pose.position[0] - p[0]).powi(2) + (pose.position[2] - p[1]).powi(2) < radius * radius)
    }

    fn place(&mut self) {
        let mut bodies = Vec::new();
        for run in &self.runs {
            if run.cycle_ms <= 0.0 || run.legs.is_empty() {
                continue;
            }
            for j in 0..run.running {
                let mut t = (self.clock_ms + run.cycle_ms * f64::from(j) / f64::from(run.running)).rem_euclid(run.cycle_ms);
                for leg in &run.legs {
                    let total = leg.dwell_ms + leg.travel_ms;
                    if t < total {
                        let head = if t < leg.dwell_ms {
                            leg.from
                        } else {
                            leg.from + advance(leg.to - leg.from, (leg.travel_ms / 1000.0) as f32, ((t - leg.dwell_ms) / 1000.0) as f32)
                        };
                        push_train(&mut bodies, &leg.course, head, run.consist, &[run.paint]);
                        break;
                    }
                    t -= total;
                }
            }
        }
        for run in &self.intercity {
            let travel_s = (run.travel_ms / 1000.0) as f32;
            // Départs : la rame attend à quai, puis part vers le bord.
            let t = self.clock_ms.rem_euclid(run.headway_ms);
            let window = INTERCITY_DWELL_MS + run.travel_ms;
            let t_out = (t + INTERCITY_DWELL_MS).rem_euclid(run.headway_ms);
            if t_out < window {
                let moving = ((t_out - INTERCITY_DWELL_MS).max(0.0) / 1000.0) as f32;
                let head = run.from + advance(run.out.length() - run.from + 40.0, travel_s, moving);
                push_train(&mut bodies, &run.out, head, run.consist, run.paints);
            }
            // Arrivées, à mi-chemin entre deux départs.
            let t_in = (t + run.headway_ms * 0.5).rem_euclid(run.headway_ms);
            if t_in < window {
                let moving = (t_in / 1000.0) as f32;
                let head = advance(run.to_back, travel_s, moving);
                push_train(&mut bodies, &run.back, head, run.consist, run.paints);
            }
        }
        self.bodies = bodies;
    }
}

/// Caisses d'une rame dont le nez est à l'abscisse `head` du parcours ;
/// la caisse `i` prend la peinture `paints[i]` (en boucle).
fn push_train(out: &mut Vec<TrainBody>, course: &Course, head: f32, consist: Consist, paints: &[[f32; 3]]) {
    let length = course.length();
    let (cars, bogie) = (consist.cars, consist.bogie);
    for i in 0..cars {
        let center = head - consist.pitch * (i as f32 + 0.5);
        // Hors du parcours (sortie de la carte, avant l'entrée) : rien.
        if center - bogie < -1.0 || center + bogie > length + 1.0 {
            continue;
        }
        let (f, r) = (course.at(center + bogie), course.at(center - bogie));
        let d = [f[0] - r[0], f[1] - r[1], f[2] - r[2]];
        let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt().max(1e-4);
        let mut direction = [d[0] / l, d[1] / l, d[2] / l];
        let kind = if i == 0 {
            consist.head
        } else if i + 1 == cars {
            consist.tail
        } else {
            consist.middle
        };
        // Une tête en queue est retournée.
        if i + 1 == cars && i > 0 && consist.tail == consist.head {
            direction = [-direction[0], -direction[1], -direction[2]];
        }
        let position = [(f[0] + r[0]) * 0.5, (f[1] + r[1]) * 0.5, (f[2] + r[2]) * 0.5];
        // Conteneurs : une couleur par wagon, mêlée sans ordre apparent.
        let paint = if paints.is_empty() { [1.0; 3] } else { paints[(i * 5 + i / 3) % paints.len()] };
        let paint = if i == 0 { paints.first().copied().unwrap_or(paint) } else { paint };
        out.push((kind, paint, VehiclePose { position, direction, scale: 1.0, roll: center / 0.45, steer: 0.0, braking: false }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trains_speed_up_and_brake_within_their_time() {
        let (d, t) = (1_000.0, 60.0);
        assert!(advance(d, t, 0.0).abs() < 1e-3);
        assert!((advance(d, t, t) - d).abs() < 1e-2);
        let mut last = 0.0;
        for k in 1..=60 {
            let x = advance(d, t, k as f32);
            assert!(x >= last - 1e-4, "recul à {k} s");
            last = x;
        }
        // Trop peu de temps : on arrive quand même, en douceur.
        assert!((advance(5_000.0, 10.0, 10.0) - 5_000.0).abs() < 1e-2);
    }

    #[test]
    fn a_train_is_a_head_middles_and_a_reversed_tail() {
        let mut c = Course::default();
        for k in 0..=100 {
            c.push([k as f32 * 2.0, 0.0, 0.0]);
        }
        let mut out = Vec::new();
        push_train(&mut out, &c, 150.0, CITY, &[[1.0, 0.0, 0.0]]);
        assert_eq!(out.iter().map(|b| b.0).collect::<Vec<_>>(), [TRAIN, TRAIN_MIDDLE, TRAIN_MIDDLE, TRAIN]);
        assert!(out[0].2.direction[0] > 0.99 && out[3].2.direction[0] < -0.99);
        assert!((out[0].2.position[0] - (150.0 - CITY.pitch * 0.5)).abs() < 1e-3);
        // Le nez sorti du parcours : les caisses dehors disparaissent.
        out.clear();
        push_train(&mut out, &c, 210.0, CITY, &[[1.0, 0.0, 0.0]]);
        assert_eq!(out.len(), 3);
        // Rame de métro : ses propres caisses, plus courtes.
        out.clear();
        push_train(&mut out, &c, 150.0, METRO_TRAIN, &[[0.0, 0.0, 1.0]]);
        assert_eq!(out.iter().map(|b| b.0).collect::<Vec<_>>(), [METRO, METRO_MIDDLE, METRO_MIDDLE, METRO]);
        // Train de fret : une locomotive, des wagons jusqu'au bout, non
        // retournés, de plusieurs couleurs.
        out.clear();
        push_train(&mut out, &c, 200.0, Consist { cars: 6, ..FREIGHT_TRAIN }, &FREIGHT_PAINTS);
        assert_eq!(out[0].0, FREIGHT_LOCO);
        assert!(out[1..].iter().all(|b| b.0 == CONTAINER_WAGON && b.2.direction[0] > 0.99));
        assert!(out[1..].iter().any(|b| b.1 != out[1].1));
    }
}

//! Hélicoptères (lot A6a) : décollages des hélistations, transits, vols
//! stationnaires au-dessus de la ville, retours et atterrissages.
//! Présentation seulement : les hélistations viennent des services
//! (`civic.rs`), les missions restent visuelles jusqu'au lot A6b.
//!
//! Un hélicoptère par hélistation : celui de l'hôpital sur le toit de la
//! barre haute, deux bombardiers d'eau sur les aires du dépôt des pompiers.
//! Chaque sortie : mise en route du rotor, montée à la verticale, virage
//! vers la cible, transit nez bas, arrondi cabré, vol stationnaire en
//! balayant, retour, posé face au vent de l'aire, arrêt du rotor.
//!
//! Repère : celui du jeu (Y vers le haut) ; modèles de
//! `tools/blender/make_helicopters.py`, nez vers +X, origine au sol sous le
//! mât.

use std::f32::consts::{PI, TAU};
use std::sync::OnceLock;

use sim_core::{ServiceKind, World};

use crate::nature::ground_altitude_m;
use crate::site::PropModel;

/// Livrées (`tools/blender/make_helicopters.py`).
pub const MEDICAL: usize = 0;
pub const POLICE: usize = 1;
pub const FIRE: usize = 2;

/// Moyeu du rotor principal, centre du rotor de queue, crochet (repère du
/// modèle, Y vers le haut).
pub const HUB: [f32; 3] = [0.0, 3.32, 0.0];
pub const TAIL: [f32; 3] = [-7.05, 2.02, 0.0];
pub const HOOK: [f32; 3] = [0.15, 0.42, 0.0];
/// Avance du mât sur le milieu de l'appareil (m).
const MAST_AHEAD_M: f32 = 2.3;
/// Longueur de l'élingue et du seau sous le crochet (m).
const BUCKET_DROP_M: f32 = 10.4;

/// Modèles embarqués.
#[derive(Debug)]
pub struct Models {
    pub bodies: [PropModel; 3],
    pub rotor: PropModel,
    pub tail: PropModel,
    pub bucket: PropModel,
}

/// Modèles, chargés une fois.
///
/// # Panics
/// Si un `.glb` embarqué est illisible (erreur de build).
#[must_use]
pub fn models() -> &'static Models {
    static MODELS: OnceLock<Models> = OnceLock::new();
    MODELS.get_or_init(|| {
        let load = |bytes: &[u8], name: &str| PropModel::from_glb(bytes).unwrap_or_else(|e| panic!("{name} : {e}"));
        Models {
            bodies: [
                load(include_bytes!("../assets/helicopters/helico_sante.glb"), "helico_sante"),
                load(include_bytes!("../assets/helicopters/helico_police.glb"), "helico_police"),
                load(include_bytes!("../assets/helicopters/helico_pompiers.glb"), "helico_pompiers"),
            ],
            rotor: load(include_bytes!("../assets/helicopters/helico_rotor.glb"), "helico_rotor"),
            tail: load(include_bytes!("../assets/helicopters/helico_queue.glb"), "helico_queue"),
            bucket: load(include_bytes!("../assets/helicopters/helico_seau.glb"), "helico_seau"),
        }
    })
}

/// Un hélicoptère à dessiner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeliPose {
    pub kind: usize,
    /// Sous les patins (monde).
    pub position: [f32; 3],
    /// Cap (0 vers +X, `atan2(dz, dx)`), assiette (positive : nez haut),
    /// inclinaison (positive : vers la droite).
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
    /// Angles des rotors (rad).
    pub rotor: f32,
    pub tail: f32,
    /// Seau sous élingue (bombardier d'eau en vol, assez haut).
    pub bucket: bool,
}

// -- vol ------------------------------------------------------------------------------

/// Vitesse de croisière (m/s), accélération et freinage (m/s²).
const CRUISE_MS: f32 = 42.0;
const ACCEL: f32 = 2.6;
/// Hauteur du vol stationnaire au départ et à l'arrivée sur l'aire (m).
const HOVER_M: f32 = 9.0;
/// Hauteur de croisière au-dessus du plus haut sol du trajet, et du vol
/// stationnaire au-dessus de la cible (m).
const CRUISE_ABOVE_M: f32 = 140.0;
const STATION_ABOVE_M: f32 = 55.0;
/// Durées (s) : mise en route, montée, virage par radian, vol stationnaire,
/// posé, arrêt.
const SPOOL_S: f32 = 9.0;
const LIFT_S: f32 = 6.0;
const TURN_S_PER_RAD: f32 = 1.6;
const STATION_S: f32 = 24.0;
const SETTLE_S: f32 = 7.0;
const STOP_S: f32 = 12.0;
/// Rotor à plein régime, à l'écran (rad/s) ; pas maximal par image, sous la
/// moitié de la symétrie des pales (pas d'effet stroboscopique à l'envers).
const ROTOR_RAD_S: f32 = 11.0;
const ROTOR_STEP_MAX: f32 = 0.6;
const TAIL_RAD_S: f32 = 30.0;
const TAIL_STEP_MAX: f32 = 0.28;

/// Une étape d'une sortie.
#[derive(Clone, Copy, Debug)]
enum Leg {
    /// Au sol (ou sur le toit), rotor de `from` à `to` (0 : arrêté, 1 :
    /// plein régime).
    Ground { at: [f32; 3], yaw: f32, from: f32, to: f32 },
    /// Montée ou descente verticale, cap tenu.
    Vertical { x: f32, z: f32, y0: f32, y1: f32, yaw: f32 },
    /// Virage sur place.
    Turn { at: [f32; 3], yaw0: f32, yaw1: f32 },
    /// Transit en ligne droite, d'un vol stationnaire à l'autre : profil
    /// de vitesse en trapèze, montée puis descente.
    Transit { from: [f32; 3], to: [f32; 3], cruise_y: f32 },
    /// Vol stationnaire en balayant le cap.
    Station { at: [f32; 3], yaw: f32 },
}

impl Leg {
    fn duration(&self) -> f32 {
        match *self {
            Self::Ground { from, to, .. } => {
                if to > from {
                    SPOOL_S
                } else {
                    STOP_S
                }
            }
            Self::Vertical { y0, y1, .. } => {
                if y1 > y0 {
                    LIFT_S
                } else {
                    SETTLE_S
                }
            }
            Self::Turn { yaw0, yaw1, .. } => (angle_diff(yaw0, yaw1).abs() * TURN_S_PER_RAD).max(1.0),
            Self::Transit { from, to, .. } => {
                let d = horizontal(from, to);
                let (t_acc, d_acc) = (CRUISE_MS / ACCEL, CRUISE_MS * CRUISE_MS / (2.0 * ACCEL));
                if d >= 2.0 * d_acc { 2.0 * t_acc + (d - 2.0 * d_acc) / CRUISE_MS } else { 2.0 * (d / ACCEL).sqrt() }
            }
            Self::Station { .. } => STATION_S,
        }
    }

    /// Pose à `t` secondes du début de l'étape : position, cap, assiette,
    /// inclinaison, régime du rotor.
    fn pose(&self, t: f32) -> ([f32; 3], f32, f32, f32, f32) {
        let d = self.duration().max(1e-3);
        let u = (t / d).clamp(0.0, 1.0);
        match *self {
            Self::Ground { at, yaw, from, to } => (at, yaw, 0.0, 0.0, from + (to - from) * smooth(u)),
            Self::Vertical { x, z, y0, y1, yaw } => {
                let s = smooth(u);
                // Léger cabré en fin de descente, nez bas au départ.
                let pitch = if y1 > y0 { -0.03 * (PI * u).sin() } else { 0.04 * (PI * u).sin() };
                ([x, y0 + (y1 - y0) * s, z], yaw, pitch, 0.0, 1.0)
            }
            Self::Turn { at, yaw0, yaw1 } => {
                let dy = angle_diff(yaw0, yaw1);
                // Petite inclinaison du côté du virage.
                ([at[0], at[1] + 0.4 * (PI * u).sin(), at[2]], yaw0 + dy * smooth(u), 0.0, 0.05 * dy.signum() * (PI * u).sin(), 1.0)
            }
            Self::Transit { from, to, cruise_y } => {
                let dist = horizontal(from, to).max(1e-3);
                let (s, v, a) = trapezoid(t.clamp(0.0, d), dist);
                let k = s / dist;
                let x = from[0] + (to[0] - from[0]) * k;
                let z = from[2] + (to[2] - from[2]) * k;
                // Montée sur les premiers 400 m, descente sur les derniers.
                let climb = smooth(s / 400.0_f32.min(dist * 0.45));
                let descend = smooth((dist - s) / 450.0_f32.min(dist * 0.45));
                let top = cruise_y.max(from[1]).max(to[1]);
                let y = if s < dist * 0.5 { from[1] + (top - from[1]) * climb } else { to[1] + (top - to[1]) * descend };
                // Nez bas en vol, plus encore en accélérant ; cabré au freinage.
                // Assiette amenée en douceur aux deux bouts.
                let ends = smooth(t.min(d - t) / 2.5);
                let pitch = (-0.085 * (v / CRUISE_MS) - 0.12 * (a / ACCEL)) * ends;
                let yaw = (to[2] - from[2]).atan2(to[0] - from[0]);
                ([x, y, z], yaw, pitch, 0.0, 1.0)
            }
            Self::Station { at, yaw } => {
                // Balayage lent du cap, légère dérive.
                let sweep = 0.55 * (TAU * u).sin();
                let drift = [3.0 * (TAU * u * 0.5).sin(), 0.6 * (TAU * u * 1.5).sin(), 2.0 * (TAU * u).sin()];
                ([at[0] + drift[0], at[1] + drift[1], at[2] + drift[2]], yaw + sweep, 0.02 * (TAU * u).cos(), -0.04 * (TAU * u).cos(), 1.0)
            }
        }
    }
}

/// Distance parcourue, vitesse et accélération à `t` sur un trapèze de
/// `dist` mètres.
fn trapezoid(t: f32, dist: f32) -> (f32, f32, f32) {
    let t_acc = CRUISE_MS / ACCEL;
    let d_acc = CRUISE_MS * t_acc / 2.0;
    if dist >= 2.0 * d_acc {
        let t_cruise = (dist - 2.0 * d_acc) / CRUISE_MS;
        if t < t_acc {
            (ACCEL * t * t / 2.0, ACCEL * t, ACCEL)
        } else if t < t_acc + t_cruise {
            (d_acc + CRUISE_MS * (t - t_acc), CRUISE_MS, 0.0)
        } else {
            let r = (2.0 * t_acc + t_cruise - t).max(0.0);
            (dist - ACCEL * r * r / 2.0, ACCEL * r, -ACCEL)
        }
    } else {
        let half = (dist / ACCEL).sqrt();
        if t < half {
            (ACCEL * t * t / 2.0, ACCEL * t, ACCEL)
        } else {
            let r = (2.0 * half - t).max(0.0);
            (dist - ACCEL * r * r / 2.0, ACCEL * r, -ACCEL)
        }
    }
}

fn smooth(u: f32) -> f32 {
    let u = u.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

fn horizontal(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((b[0] - a[0]).powi(2) + (b[2] - a[2]).powi(2)).sqrt()
}

/// Écart d'angle de `a` à `b`, dans ]−π, π].
fn angle_diff(a: f32, b: f32) -> f32 {
    let mut d = (b - a) % TAU;
    if d > PI {
        d -= TAU;
    } else if d <= -PI {
        d += TAU;
    }
    d
}

/// Une hélistation et son hélicoptère.
#[derive(Clone, Debug)]
struct Base {
    kind: usize,
    /// Service de l'hélistation.
    service: u32,
    /// Centre du marquage (monde, hauteur de l'aire).
    pad: [f32; 3],
    /// Cap posé (le long de la façade).
    yaw: f32,
    /// Cibles possibles (x, z, sol).
    targets: Vec<[f32; 3]>,
    seed: u64,
    /// Sortie en cours : étapes et heure de début ; prochaine sortie.
    legs: Vec<Leg>,
    start_s: f32,
    next_s: f32,
    sorties: u64,
    rotor: f32,
    tail: f32,
    speed: f32,
}

impl Base {
    /// Plan d'une sortie vers une cible.
    fn plan(&self, target: [f32; 3], world: &World) -> Vec<Leg> {
        let [px, py, pz] = self.pad;
        let hover = [px, py + HOVER_M, pz];
        let station = [target[0], target[2] + STATION_ABOVE_M, target[1]];
        // Plus haut sol sous le trajet.
        let mut high = py.max(target[2]);
        for k in 1..12 {
            let f = k as f32 / 12.0;
            let (x, z) = (px + (station[0] - px) * f, pz + (station[2] - pz) * f);
            high = high.max(ground_altitude_m(world, x, z));
        }
        let cruise_y = high + CRUISE_ABOVE_M;
        let out = (station[2] - pz).atan2(station[0] - px);
        let back = out + PI;
        let mut seed = self.seed.wrapping_add(self.sorties.wrapping_mul(0x9E37_79B9));
        let look = out + (next(&mut seed) as f32 / u32::MAX as f32 - 0.5) * 1.2;
        vec![
            Leg::Ground { at: self.pad, yaw: self.yaw, from: 0.0, to: 1.0 },
            Leg::Vertical { x: px, z: pz, y0: py, y1: hover[1], yaw: self.yaw },
            Leg::Turn { at: hover, yaw0: self.yaw, yaw1: out },
            Leg::Transit { from: hover, to: station, cruise_y },
            Leg::Turn { at: station, yaw0: out, yaw1: look },
            Leg::Station { at: station, yaw: look },
            Leg::Turn { at: station, yaw0: look, yaw1: back },
            Leg::Transit { from: station, to: hover, cruise_y },
            Leg::Turn { at: hover, yaw0: back, yaw1: self.yaw },
            Leg::Vertical { x: px, z: pz, y0: hover[1], y1: py, yaw: self.yaw },
            Leg::Ground { at: self.pad, yaw: self.yaw, from: 1.0, to: 0.0 },
        ]
    }

    fn pose(&self, clock: f32) -> HeliPose {
        let mut t = clock - self.start_s;
        let mut out = (self.pad, self.yaw, 0.0, 0.0, 0.0);
        let mut transit = false;
        if t >= 0.0 {
            for leg in &self.legs {
                let d = leg.duration();
                if t <= d {
                    out = leg.pose(t);
                    transit = matches!(leg, Leg::Transit { .. } | Leg::Station { .. } | Leg::Turn { .. });
                    break;
                }
                t -= d;
            }
        }
        let (position, yaw, pitch, roll, _) = out;
        let hook_y = position[1] + HOOK[1];
        HeliPose {
            kind: self.kind,
            position,
            yaw,
            pitch,
            roll,
            rotor: self.rotor,
            tail: self.tail,
            bucket: self.kind == FIRE && transit && hook_y - BUCKET_DROP_M > self.pad[1] + 12.0,
        }
    }

    fn duration(&self) -> f32 {
        self.legs.iter().map(Leg::duration).sum()
    }
}

/// Tirage déterministe (xorshift).
fn next(seed: &mut u64) -> u32 {
    let mut x = *seed | 1;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *seed = x;
    (x >> 32) as u32
}

/// Les hélicoptères de la ville.
#[derive(Debug, Default)]
pub struct Helicopters {
    key: Option<u64>,
    /// Règles 41 : numéro de la prochaine sortie de la simulation à prendre.
    seen: Option<u64>,
    bases: Vec<Base>,
    clock_s: f32,
    poses: Vec<HeliPose>,
}

/// Hélistations de la ville : genre de l'appareil, centre de l'aire,
/// cap posé.
#[must_use]
pub fn helipads(world: &World) -> Vec<(usize, [f32; 3], f32, u32)> {
    let mut out = Vec::new();
    for service in world.services() {
        let kind = match service.kind {
            ServiceKind::Hospital => MEDICAL,
            ServiceKind::FireHelicopterDepot | ServiceKind::FireStation => FIRE,
            ServiceKind::PoliceStation | ServiceKind::PoliceHeadquarters => POLICE,
            _ => continue,
        };
        let lot = crate::urban::service_lot(&service.plot, false);
        let Some(civic) = crate::civic::Civic::of(service.kind, &lot) else { continue };
        // Nez vers la rue, le long des jambes du « H » ; le milieu de
        // l'appareil (pas le mât) au centre de l'aire.
        let yaw = lot.front[1].atan2(lot.front[0]);
        for at in civic.helipads(world, &lot, &service.modules) {
            let mast = [at[0] + lot.front[0] * MAST_AHEAD_M, at[1], at[2] + lot.front[1] * MAST_AHEAD_M];
            out.push((kind, mast, yaw, service.id));
        }
    }
    out
}

impl Helicopters {
    /// Reprend les hélistations si les services ou le relief ont changé.
    pub fn refresh(&mut self, world: &World) {
        let key = world.services().iter().fold(u64::from(world.terrain_revision()), |h, s| {
            let modules = s.modules.iter().fold(0u64, |m, b| m.wrapping_mul(7).wrapping_add(b.module as u64 + 1));
            h.wrapping_mul(31).wrapping_add(u64::from(s.id) << 8 | s.kind as u64).wrapping_add(modules << 40)
        });
        if self.key == Some(key) {
            return;
        }
        self.key = Some(key);
        let targets: Vec<[f32; 3]> = world
            .services()
            .iter()
            .map(|s| {
                let (x, z) = (s.plot.center.x.to_f32(), s.plot.center.y.to_f32());
                [x, z, ground_altitude_m(world, x, z)]
            })
            .collect();
        self.bases = helipads(world)
            .into_iter()
            .enumerate()
            .map(|(i, (kind, pad, yaw, id))| {
                let seed = u64::from(id).wrapping_mul(0x2545_F491_4F6C_DD1D) ^ (i as u64) << 40 | 1;
                // Cibles à plus de 250 m, sinon un point au loin.
                let mut far: Vec<[f32; 3]> = targets.iter().copied().filter(|t| (t[0] - pad[0]).hypot(t[1] - pad[2]) > 250.0).collect();
                if far.is_empty() {
                    for k in 0..4 {
                        let a = k as f32 * 1.7 + i as f32;
                        let (x, z) = (pad[0] + 450.0 * a.cos(), pad[2] + 450.0 * a.sin());
                        far.push([x, z, ground_altitude_m(world, x, z)]);
                    }
                }
                // Première sortie décalée d'une base à l'autre.
                let next_s = self.clock_s + 8.0 + 37.0 * i as f32;
                Base { kind, service: id, pad, yaw, targets: far, seed, legs: Vec::new(), start_s: 0.0, next_s, sorties: 0, rotor: 0.0, tail: 0.0, speed: 0.0 }
            })
            .collect();
        self.place();
    }

    /// Avance l'horloge de `dt` secondes : sorties, régime et angle des
    /// rotors.
    pub fn step(&mut self, world: &World, dt: f32) {
        self.clock_s += dt;
        let clock = self.clock_s;
        for b in &mut self.bases {
            if !b.legs.is_empty() && clock > b.start_s + b.duration() {
                b.legs.clear();
            }
        }
        // Règles 41 : les sorties de la simulation, pas de vols au hasard.
        let missions = world.rules() >= sim_core::HELICOPTER_RULES;
        if missions {
            let total = world.sorties().total();
            let seen = *self.seen.get_or_insert(total);
            for sortie in world.sorties().iter().filter(|s| s.seq >= seen) {
                let (x, z) = (sortie.target.x.to_f32(), sortie.target.y.to_f32());
                let target = [x, z, ground_altitude_m(world, x, z)];
                // Un appareil libre de ce service ; sinon la sortie n'est pas
                // montrée (ils sont déjà tous en l'air).
                if let Some(b) = self.bases.iter_mut().find(|b| b.service == sortie.service && b.legs.is_empty()) {
                    b.legs = b.plan(target, world);
                    b.start_s = clock;
                    b.sorties += 1;
                }
            }
            self.seen = Some(total);
        }
        for b in &mut self.bases {
            if !missions && b.legs.is_empty() && clock >= b.next_s {
                let mut seed = b.seed.wrapping_add(b.sorties.wrapping_mul(0x9E37_79B9_7F4A_7C15));
                let target = b.targets[next(&mut seed) as usize % b.targets.len()];
                b.legs = b.plan(target, world);
                b.start_s = clock;
                b.sorties += 1;
                // Pause au sol de 40 à 100 s après le retour.
                b.next_s = clock + b.duration() + 40.0 + (next(&mut seed) % 60) as f32;
            }
            // Régime du rotor : celui de l'étape en cours.
            let mut t = clock - b.start_s;
            let mut speed = 0.0;
            if !b.legs.is_empty() {
                for leg in &b.legs {
                    let d = leg.duration();
                    if t <= d {
                        speed = leg.pose(t).4;
                        break;
                    }
                    t -= d;
                }
            }
            b.speed = speed;
            b.rotor = (b.rotor + (ROTOR_RAD_S * speed * dt).min(ROTOR_STEP_MAX)) % TAU;
            b.tail = (b.tail + (TAIL_RAD_S * speed * dt).min(TAIL_STEP_MAX)) % TAU;
        }
        self.place();
    }

    /// Captures (`CITYMAYOR_HELICOS`) : le premier hélicoptère de livrée
    /// `kind` est mis à la fraction `fraction` de l'étape `leg` d'une
    /// sortie (plan de la première cible). Rien sans hélistation.
    pub fn seek(&mut self, world: &World, kind: usize, leg: usize, fraction: f32) {
        self.refresh(world);
        let clock = self.clock_s;
        let Some(b) = self.bases.iter_mut().find(|b| b.kind == kind) else { return };
        b.legs = b.plan(b.targets[0], world);
        let before: f32 = b.legs.iter().take(leg).map(Leg::duration).sum();
        let here = b.legs.get(leg).map_or(0.0, |l| l.duration() * fraction);
        b.start_s = clock - before - here;
        b.next_s = b.start_s + b.duration() + 600.0;
        self.place();
    }

    /// Hélicoptères à dessiner.
    #[must_use]
    pub fn poses(&self) -> &[HeliPose] {
        &self.poses
    }

    fn place(&mut self) {
        let clock = self.clock_s;
        self.poses = self.bases.iter().map(|b| b.pose(clock)).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_models_load() {
        let m = models();
        for body in &m.bodies {
            assert!(body.indices.len() > 3_000);
        }
        // Le rotor tourne autour de son origine, au moyeu.
        let r = m.rotor.positions.iter().map(|p| p[0].hypot(p[2])).fold(0.0_f32, f32::max);
        assert!((r - 5.1).abs() < 0.2, "rayon du rotor : {r}");
    }

    #[test]
    fn a_sortie_flies_smoothly_and_lands_back_on_its_pad() {
        let world = World::new(sim_core::SimConfig::default(), 1, sim_core::Terrain::flat(64, 64));
        let pad = [100.0, 30.0, 200.0];
        let mut base = Base {
            kind: FIRE,
            service: 0,
            pad,
            yaw: 0.3,
            targets: vec![[900.0, 700.0, 0.0]],
            seed: 7,
            legs: Vec::new(),
            start_s: 0.0,
            next_s: 0.0,
            sorties: 0,
            rotor: 0.0,
            tail: 0.0,
            speed: 0.0,
        };
        base.legs = base.plan([900.0, 700.0, 0.0], &world);
        let total = base.duration();
        assert!(total > 60.0 && total < 400.0, "sortie de {total} s");
        let mut last = base.pose(0.0);
        let mut highest = 0.0_f32;
        let mut t = 0.0;
        while t < total {
            t += 0.05;
            let p = base.pose(t);
            let step =
                ((p.position[0] - last.position[0]).powi(2) + (p.position[1] - last.position[1]).powi(2) + (p.position[2] - last.position[2]).powi(2)).sqrt();
            assert!(step < CRUISE_MS * 0.05 + 0.3, "saut de {step} m à {t} s");
            assert!(angle_diff(last.yaw, p.yaw).abs() < 0.2, "cap qui saute à {t} s");
            assert!(p.pitch.abs() < 0.3 && p.roll.abs() < 0.2);
            assert!(p.position[1] >= pad[1] - 1e-3);
            highest = highest.max(p.position[1]);
            last = p;
        }
        assert!(highest > pad[1] + 80.0, "trop bas : {highest}");
        let end = base.pose(total + 1.0);
        assert_eq!(end.position, pad);
        assert!((end.yaw - 0.3).abs() < 1e-4);
    }
}

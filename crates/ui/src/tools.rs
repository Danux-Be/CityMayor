//! Outils de construction : machine à états indépendante du moteur.
//!
//! Le viewer fournit la position du curseur sur le sol (mètres, plan de la
//! carte) et les clics ; l'outil répond par un **fantôme** (ce qui serait
//! construit, valide ou non, avec la raison) et, au clic, par des
//! [`Command`] à mettre en file. Aucune règle de jeu ici : la simulation
//! reste seule juge (elle peut encore refuser une commande, le refus arrive
//! alors comme événement traduit).
//!
//! | Outil | Geste |
//! |---|---|
//! | Route droite | clic au départ, clic à l'arrivée ; le tracé continue depuis l'arrivée |
//! | Route courbe | départ, point de contrôle, arrivée |
//! | Rond-point | un clic au centre |
//! | Terrassement | maintenir et peindre (pente : glisser du bas au haut) |
//! | Service | un clic près d'une route : la façade s'y aligne |
//! | Zonage, polygone | un clic par sommet, puis sur le premier pour fermer |
//! | Zonage, pinceau | maintenir et peindre |
//! | Démolition | glisser un rectangle de tuiles |
//! | Démolition d'une route | clic sur la route (sans glisser) |
//! | Arrêt de bus | un clic au bord de la rue, du côté voulu |
//! | Ligne de bus | un clic par arrêt, puis sur le premier pour fermer la boucle |
//! | Voie ferrée | départ, arrivée ; la voie continue en courbe douce depuis l'arrivée |
//! | Métro | idem, au niveau choisi (tunnel, sol, viaduc) |
//!
//! Clic droit ou Échap : annule le tracé en cours, puis l'outil.

use sim_core::{
    BrushKind, Command, Dam, DamError, Fixed, JunctionMode, JunctionSetting, LandError, LineError, MAX_ZONE_CORNERS, PaintChange, PaintStroke, Point,
    PowerLine, RailPlan, Rect, RoadClass, RoadFeatures, RoadPiece, RoadSegment, RoadSpec, RoundaboutIsland, SegmentId, ServiceKind, ServicePlan,
    ServiceRefusal, Surface, TerraformError, TerrainPlan, TerrainStroke, TransitError, World, ZoneChange, ZoneError, ZoneShape, ZoneType,
    interchange::InterchangeKind,
    rail::{RailError, TrackLevel},
    transit::StopPlace,
};

/// Rayon dans lequel un clic vise un arrêt de bus (m).
pub const STOP_PICK_M: f32 = 9.0;

/// Refus d'un tracé qui ne passe que sur des extensions de services : un
/// clic propose de les démolir (lot A5c).
pub const EXTENSION_IN_THE_WAY: &str = "error-extension-under-road";

/// Route refusée parce qu'elle passe sur des extensions : la commande à
/// rejouer une fois celles-ci démolies.
#[derive(Clone, Debug, PartialEq)]
pub struct RoadConflict {
    /// Extensions (service, module) sous la route.
    pub extensions: Vec<(u32, sim_core::ServiceModule)>,
    pub command: Command,
}

/// Rayon d'accroche aux nœuds existants (m) : un carrefour se crée en
/// visant à peu près l'extrémité d'une route.
pub const SNAP_RADIUS_M: f32 = 7.0;
/// Distance au premier sommet d'une zone où le clic la ferme (m).
pub const CLOSE_RADIUS_M: f32 = 8.0;
/// Second clic au même endroit (double-clic) : ferme la zone (m).
pub const REPEAT_RADIUS_M: f32 = 2.0;
/// Un sommet de zone à moins de cette distance du bord du trottoir s'y pose (m).
pub const KERB_SNAP_M: f32 = 3.0;
/// Longueur minimale d'un tronçon (m).
pub const MIN_ROAD_M: f32 = 8.0;
/// Rayons proposés pour les ronds-points (m), du mini au très grand ;
/// `None` dans l'outil : rayon libre, au second clic.
pub const ROUNDABOUT_RADII_M: [i32; 5] = [10, 14, 20, 28, 40];
/// Un clic à moins de cette distance d'un carrefour y centre le rond-point (m).
pub const ROUNDABOUT_SNAP_M: f32 = 16.0;

/// Outil actif.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// Aucun outil : le clic gauche déplace la caméra.
    Select,
    Road {
        spec: RoadSpec,
        mode: RoadMode,
    },
    /// Rond-point : rayon de l'axe (`None` : libre, centre puis bord),
    /// voies de l'anneau, îlot (règles 42).
    Roundabout {
        radius_m: Option<i32>,
        lanes: u8,
        island: RoundaboutIsland,
    },
    /// Échangeur sur une autoroute (règles 30) : un clic sur une section
    /// droite.
    Interchange {
        kind: InterchangeKind,
    },
    /// Carrefour (règles 34) : un clic règle son régime ; `None` : allume
    /// ou éteint ses passages piétons.
    Junction {
        edit: JunctionEdit,
    },
    /// Zonage en forme libre : polygone (un clic par sommet, puis sur le
    /// premier ou deux fois au même endroit pour fermer), ou pinceau de
    /// `brush_m` mètres de rayon.
    Zone {
        zone: ZoneType,
        brush_m: Option<u16>,
    },
    Bulldoze,
    /// Terrassement : outil, rayon (m), indice de force.
    Terrain {
        kind: BrushKind,
        radius_m: u16,
        strength: u8,
    },
    /// Peinture du sol ; `None` : rendre naturel.
    Paint {
        surface: Option<Surface>,
        radius_m: u16,
    },
    /// Achat de parcelles.
    Land,
    /// Barrage, d'une rive à l'autre (deux clics).
    Dam,
    /// Service, au bord d'une route (un clic).
    Service(ServiceKind),
    /// Ligne haute tension, de pylône en pylône (un clic par pylône).
    PowerLine,
    /// Arrêt de bus, au bord d'une rue (un clic).
    BusStop,
    /// Ligne de bus : un clic par arrêt, le premier à nouveau pour finir.
    BusLine,
    /// Station de taxis, au bord d'une rue (un clic ; règles 16 et plus).
    TaxiStand,
    /// Rails de tram : un clic sur une rue les pose, sur des rails les
    /// retire (règles 17 et plus).
    TramTracks,
    /// Arrêt de tram, au bord d'une rue à rails (un clic).
    TramStop,
    /// Embarcadère de ferry (règles 20 et plus) : un clic au bord de l'eau
    /// profonde.
    FerryPier,
    /// Voie ferrée double (règles 18) : un clic au départ, un à l'arrivée ;
    /// la voie continue depuis l'arrivée, dans son axe. `elevated` : viaduc.
    Rail {
        elevated: bool,
    },
    /// Voie de métro double (règles 19) : même geste que la voie ferrée,
    /// au niveau choisi (tunnel, sol, viaduc) ; deux niveaux qui se
    /// rejoignent font une rampe.
    Metro {
        level: TrackLevel,
    },
}

impl Tool {
    /// Clé de l'aide affichée près du curseur, selon l'étape du geste.
    #[must_use]
    pub fn hint_key(self, step: usize) -> &'static str {
        match self {
            Tool::Select => "tool-hint-select",
            Tool::Road { mode: RoadMode::Straight, .. } => {
                if step == 0 {
                    "tool-hint-road-start"
                } else {
                    "tool-hint-road-end"
                }
            }
            Tool::Road { mode: RoadMode::Curved, .. } => match step {
                0 => "tool-hint-road-start",
                1 => "tool-hint-curve-control",
                _ => "tool-hint-road-end",
            },
            Tool::Road { mode: RoadMode::Continuous, .. } => {
                if step == 0 {
                    "tool-hint-road-start"
                } else {
                    "tool-hint-road-continuous"
                }
            }
            Tool::Road { mode: RoadMode::Grid, .. } => match step {
                0 => "tool-hint-grid-start",
                1 => "tool-hint-grid-side",
                _ => "tool-hint-grid-depth",
            },
            Tool::Road { mode: RoadMode::Parallel, .. } => "tool-hint-parallel",
            Tool::Road { mode: RoadMode::Replace, .. } => "tool-hint-replace",
            Tool::Roundabout { radius_m: None, .. } => {
                if step == 0 {
                    "tool-hint-roundabout-center"
                } else {
                    "tool-hint-roundabout-size"
                }
            }
            Tool::Roundabout { .. } => "tool-hint-roundabout",
            Tool::Interchange { .. } => "tool-hint-interchange",
            Tool::Junction { .. } => "tool-hint-junction",
            Tool::Zone { brush_m: Some(_), .. } => "tool-hint-zone-brush",
            Tool::Zone { brush_m: None, .. } => match step {
                0 => "tool-hint-zone-start",
                1 | 2 => "tool-hint-zone-next",
                _ => "tool-hint-zone-close",
            },
            Tool::Bulldoze => "tool-hint-bulldoze",
            Tool::Land => "tool-hint-land",
            Tool::Paint { .. } => "tool-hint-paint",
            Tool::Service(_) => "tool-hint-service",
            Tool::BusStop => "tool-hint-bus-stop",
            Tool::TaxiStand => "tool-hint-taxi-stand",
            Tool::TramTracks => "tool-hint-tram-tracks",
            Tool::TramStop => "tool-hint-tram-stop",
            Tool::FerryPier => "tool-hint-ferry-pier",
            Tool::Rail { .. } => {
                if step == 0 {
                    "tool-hint-rail-start"
                } else {
                    "tool-hint-rail-end"
                }
            }
            Tool::Metro { .. } => {
                if step == 0 {
                    "tool-hint-metro-start"
                } else {
                    "tool-hint-metro-end"
                }
            }
            Tool::BusLine => match step {
                0 => "tool-hint-bus-line-start",
                1 => "tool-hint-bus-line-next",
                _ => "tool-hint-bus-line-close",
            },
            Tool::PowerLine => {
                if step == 0 {
                    "tool-hint-line-start"
                } else {
                    "tool-hint-line-end"
                }
            }
            Tool::Dam => {
                if step == 0 {
                    "tool-hint-dam-start"
                } else {
                    "tool-hint-dam-end"
                }
            }
            Tool::Terrain { kind: BrushKind::Slope, .. } => {
                if step == 0 {
                    "tool-hint-slope-start"
                } else {
                    "tool-hint-slope-end"
                }
            }
            Tool::Terrain { kind: BrushKind::Level, .. } => "tool-hint-level",
            Tool::Terrain { .. } => "tool-hint-terrain",
        }
    }
}

/// Ce que l'outil montrerait au clic suivant.
#[derive(Clone, Debug, PartialEq)]
pub enum Ghost {
    None,
    Road {
        from: [f32; 2],
        to: [f32; 2],
        /// Poignées de tangente (m), comme `Command::BuildCurve`.
        from_handle: [f32; 2],
        to_handle: [f32; 2],
        spec: RoadSpec,
        length_m: f32,
        /// `Err(clé)` : raison du refus, traduite par l'interface.
        validity: Result<(), &'static str>,
        /// Accroches retenues, à dessiner (alignements, angle).
        guides: Vec<Guide>,
        /// Angle (°) avec la direction de référence du départ, s'il y en a
        /// une (tronçon précédent, route accrochée).
        angle_deg: Option<f32>,
        /// Pente du terrain d'un bout à l'autre (%).
        slope_pct: f32,
        /// Hauteur voulue de la chaussée au-dessus du sol à chaque bout (m,
        /// règles 29) ; un bout sur un nœud existant garde la sienne.
        elevation: [f32; 2],
    },
    /// Quadrillage : rues à poser (une commande par ligne ; la simulation
    /// fait les carrefours aux croisements).
    RoadGrid {
        lines: Vec<([f32; 2], [f32; 2])>,
        spec: RoadSpec,
        length_m: f32,
        validity: Result<(), &'static str>,
    },
    /// Point de contrôle posé, arrivée pas encore choisie (route courbe).
    Control {
        from: [f32; 2],
        control: [f32; 2],
    },
    Roundabout {
        center: [f32; 2],
        radius_m: f32,
        spec: RoadSpec,
        island: RoundaboutIsland,
        validity: Result<(), &'static str>,
    },
    /// Échangeur : routes à poser (avenue puis bretelles), longueur totale.
    Interchange {
        kind: InterchangeKind,
        pieces: Vec<RoadPiece>,
        length_m: f32,
        validity: Result<(), &'static str>,
    },
    /// Carrefour visé : position du nœud, réglage actuel et réglage après
    /// le clic.
    Junction {
        at: [f32; 2],
        now: JunctionSetting,
        next: JunctionSetting,
        validity: Result<(), &'static str>,
    },
    /// Rectangle de tuiles à démolir.
    Area {
        rect: Rect,
    },
    /// Forme à zoner, sommet visé compris, et ce qu'elle changerait.
    Zone {
        zone: ZoneType,
        shape: ZoneShape,
        /// Sommet visé (accroché) ou centre du pinceau.
        cursor: [f32; 2],
        /// Le clic fermerait le polygone.
        closes: bool,
        plan: Result<Vec<ZoneChange>, ZoneError>,
    },
    /// Terrassement : le geste en cours (ou un passage, au survol) et ce
    /// qu'il changerait.
    Terrain {
        center: [f32; 2],
        stroke: TerrainStroke,
        plan: TerrainPlan,
        validity: Result<(), TerraformError>,
    },
    /// Peinture : le geste en cours (ou un passage, au survol).
    Paint {
        center: [f32; 2],
        stroke: PaintStroke,
        plan: Result<Vec<PaintChange>, TerraformError>,
    },
    /// Parcelle visée : son prix, ou pourquoi elle n'est pas à vendre.
    Parcel {
        column: u32,
        row: u32,
        price: Result<i64, LandError>,
    },
    /// Barrage tracé, et ce qu'il donnerait.
    Dam {
        from: [f32; 2],
        to: [f32; 2],
        plan: Result<Box<Dam>, DamError>,
    },
    /// Service visé, et ce que donnerait la pose.
    Service {
        kind: ServiceKind,
        plan: Result<Box<ServicePlan>, ServiceRefusal>,
    },
    /// Service visé par la démolition.
    ServiceTarget {
        id: u32,
    },
    /// Route visée par la démolition.
    RoadTarget {
        segment: SegmentId,
    },
    /// Barrage visé par la démolition.
    DamTarget {
        id: u32,
    },
    /// Ligne haute tension tracée, et ce qu'elle donnerait.
    PowerLine {
        from: [f32; 2],
        to: [f32; 2],
        plan: Result<PowerLine, LineError>,
    },
    /// Ligne haute tension visée par la démolition.
    LineTarget {
        id: u32,
    },
    /// Arrêt de bus : où il irait, ou pourquoi pas.
    BusStop {
        plan: Result<StopPlace, TransitError>,
    },
    /// Station de taxis : où elle irait, ou pourquoi pas.
    TaxiStand {
        plan: Result<StopPlace, TransitError>,
    },
    /// Rails de tram : rue visée (aucune à portée : `None`), rails à
    /// retirer, coût de la pose ou pourquoi pas.
    TramTracks {
        segment: Option<sim_core::SegmentId>,
        remove: bool,
        plan: Result<i64, TransitError>,
    },
    /// Arrêt de tram : où il irait, ou pourquoi pas.
    TramStop {
        plan: Result<StopPlace, TransitError>,
    },
    /// Embarcadère : point d'accostage et point de la rive, ou pourquoi pas.
    FerryPier {
        plan: Result<(Point, Point), TransitError>,
    },
    /// Ligne de bus en cours : arrêts choisis (identifiants), arrêt visé,
    /// et si le clic fermerait la boucle.
    BusLine {
        stops: Vec<u32>,
        hover: Option<u32>,
        closes: bool,
    },
    /// Arrêt de bus visé par la démolition.
    StopTarget {
        id: u32,
    },
    /// Voie ferrée tracée : bouts (accrochés), point de passage de la
    /// courbe, et ce qu'elle donnerait.
    Rail {
        from: [f32; 2],
        via: [f32; 2],
        to: [f32; 2],
        plan: Result<RailPlan, RailError>,
    },
    /// Voie ferrée visée par la démolition (point sur la voie).
    RailTarget {
        at: [f32; 2],
    },
    /// Voie de métro visée par la démolition (point sur la voie).
    MetroTarget {
        at: [f32; 2],
    },
}

/// État d'un outil pendant un geste.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolController {
    pub tool: Tool,
    /// Points posés (route : départ, contrôle).
    points: Vec<[f32; 2]>,
    /// Début d'un glisser (zonage, démolition) : position au sol.
    drag_from: Option<[f32; 2]>,
    /// Route courbe en cours : direction (unitaire) à l'arrivée du tronçon
    /// précédent. Le tronçon suivant part dans cette direction : un clic
    /// suffit pour prolonger la route sans cassure.
    tangent: Option<[f32; 2]>,
    /// Terrassement : temps passé depuis le dernier passage du pinceau (s).
    hold: f32,
    /// Ligne de bus en cours : arrêts choisis (identifiants).
    stops: Vec<u32>,
    /// Route droite en cours : direction du tronçon précédent, référence
    /// des angles du suivant.
    heading: Option<[f32; 2]>,
    /// Accroches du tracé de route.
    pub snaps: Snaps,
    /// Maj enfoncée : accroches coupées le temps du geste (les nœuds et
    /// les routes accrochent toujours).
    pub free: bool,
    /// Écart (m) entre les rues d'un quadrillage, ou entre une route et sa
    /// parallèle (d'axe à axe).
    pub spacing_m: f32,
    /// Hauteur voulue des routes posées (m au-dessus du sol, négative
    /// dessous), par pas de [`ELEVATION_STEP_M`].
    pub elevation_m: f32,
    /// Dernier clic sur un tracé refusé à cause d'extensions : à proposer
    /// au joueur (le HUD le prend).
    pub conflict: Option<RoadConflict>,
}

/// Pas de la hauteur voulue (m), Page précédente / suivante.
pub const ELEVATION_STEP_M: f32 = 2.5;

/// Un passage du pinceau tous les… (s), bouton maintenu sur place.
const DAB_S: f32 = 0.1;

impl Default for ToolController {
    fn default() -> Self {
        Self {
            tool: Tool::Select,
            points: Vec::new(),
            drag_from: None,
            tangent: None,
            hold: 0.0,
            stops: Vec::new(),
            heading: None,
            snaps: Snaps::default(),
            free: false,
            spacing_m: SPACINGS_M[1],
            elevation_m: 0.0,
            conflict: None,
        }
    }
}

/// Point de contrôle automatique d'un prolongement lisse : dans l'axe du
/// tronçon précédent, à mi-distance de la cible.
fn smooth_control(from: [f32; 2], tangent: [f32; 2], end: [f32; 2]) -> [f32; 2] {
    let reach = dist(from, end) * 0.5;
    [from[0] + tangent[0] * reach, from[1] + tangent[1] * reach]
}

fn unit(a: [f32; 2], b: [f32; 2]) -> Option<[f32; 2]> {
    let d = dist(a, b);
    (d > 1e-3).then(|| [(b[0] - a[0]) / d, (b[1] - a[1]) / d])
}

/// Mètres → point de la simulation (virgule fixe).
#[must_use]
pub fn point(p: [f32; 2]) -> Point {
    let fixed = |v: f32| Fixed::from_raw((f64::from(v) * 65_536.0).round() as i64);
    Point::new(fixed(p[0]), fixed(p[1]))
}

fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

impl ToolController {
    /// Change d'outil (abandonne le geste en cours).
    pub fn set_tool(&mut self, tool: Tool) {
        self.tool = tool;
        self.points.clear();
        self.drag_from = None;
        self.tangent = None;
        self.heading = None;
        self.stops.clear();
    }

    /// Étape du geste (nombre de points posés ; un prolongement lisse en
    /// est déjà à l'arrivée).
    #[must_use]
    pub fn step(&self) -> usize {
        if self.tool == Tool::BusLine {
            return self.stops.len().min(2);
        }
        if self.continuing() { 2 } else { self.points.len() }
    }

    /// Route courbe (ou voie ferrée) qui se prolonge dans l'axe du tronçon
    /// précédent.
    fn continuing(&self) -> bool {
        let curved = matches!(self.tool, Tool::Road { mode, .. } if mode.is_curved());
        (curved || matches!(self.tool, Tool::Rail { .. } | Tool::Metro { .. })) && self.points.len() == 1 && self.tangent.is_some()
    }

    /// Clic droit / Échap : annule le tracé en cours ; s'il n'y en a pas,
    /// repose l'outil. Renvoie `true` si quelque chose a été annulé. Un
    /// polygone de zonage se défait sommet par sommet.
    pub fn cancel(&mut self) -> bool {
        if matches!(self.tool, Tool::Zone { brush_m: None, .. }) && self.points.pop().is_some() {
            return true;
        }
        if !self.points.is_empty() || self.drag_from.is_some() || !self.stops.is_empty() {
            self.points.clear();
            self.drag_from = None;
            self.tangent = None;
            self.heading = None;
            self.stops.clear();
            return true;
        }
        if self.tool != Tool::Select {
            self.tool = Tool::Select;
            return true;
        }
        false
    }

    /// Fantôme pour le curseur au sol `cursor` (`None` : curseur hors sol).
    #[must_use]
    pub fn ghost(&self, world: &World, cursor: Option<[f32; 2]>) -> Ghost {
        let ghost = self.ghost_at_ground(world, cursor);
        match (self.tool, ghost) {
            (Tool::Road { mode, .. }, Ghost::Road { from, to, from_handle, to_handle, spec, length_m, validity, guides, angle_deg, slope_pct, .. })
                if !matches!(mode, RoadMode::Replace | RoadMode::Grid) =>
            {
                let elevation = [end_elevation(world, from, self.elevation_m), end_elevation(world, to, self.elevation_m)];
                // Rampe trop raide entre deux hauteurs.
                let validity =
                    if validity.is_ok() && (elevation[1] - elevation[0]).abs() > max_grade(spec) * length_m { Err("tool-error-too-steep") } else { validity };
                Ghost::Road { from, to, from_handle, to_handle, spec, length_m, validity, guides, angle_deg, slope_pct, elevation }
            }
            (_, ghost) => ghost,
        }
    }

    /// Change la hauteur voulue d'un pas (`+1` : plus haut).
    pub fn raise(&mut self, steps: i32) {
        let max = sim_core::road::MAX_ELEVATION_M as f32;
        self.elevation_m = (self.elevation_m + steps as f32 * ELEVATION_STEP_M).clamp(-max, max);
    }

    fn ghost_at_ground(&self, world: &World, cursor: Option<[f32; 2]>) -> Ghost {
        let Some(cursor) = cursor else {
            return if self.tool == Tool::BusLine { Ghost::BusLine { stops: self.stops.clone(), hover: None, closes: false } } else { Ghost::None };
        };
        match self.tool {
            Tool::Select => Ghost::None,
            Tool::BusStop => Ghost::BusStop { plan: world.plan_bus_stop(point(cursor)) },
            Tool::TaxiStand => Ghost::TaxiStand { plan: world.plan_taxi_stand(point(cursor)) },
            Tool::TramStop => Ghost::TramStop { plan: world.plan_tram_stop(point(cursor)) },
            Tool::FerryPier => Ghost::FerryPier { plan: world.plan_ferry_pier(point(cursor)) },
            Tool::TramTracks => match world.tram_segment_at(point(cursor)) {
                Some(segment) if world.roads().segment(segment).is_some_and(|s| s.tram) => {
                    Ghost::TramTracks { segment: Some(segment), remove: true, plan: Ok(0) }
                }
                Some(segment) => Ghost::TramTracks { segment: Some(segment), remove: false, plan: world.plan_tram_tracks(point(cursor)).map(|(_, cost)| cost) },
                None => Ghost::TramTracks { segment: None, remove: false, plan: Err(TransitError::NoRoad) },
            },
            Tool::BusLine => {
                // Les bus ne s'arrêtent pas aux stations de taxis ; une ligne
                // garde le genre de son premier arrêt (bus ou tram).
                use sim_core::transit::StopKind;
                let kind = |id: &u32| world.transit().and_then(|t| t.stop_index(*id).map(|i| t.stops()[i].kind));
                let first = self.stops.first().and_then(kind);
                let bus = |id: &u32| kind(id).is_some_and(|k| k != StopKind::Taxi && first.is_none_or(|f| f == k));
                let hover = stop_under(world, cursor).filter(bus);
                let closes = self.stops.len() >= 2 && hover.is_some() && hover == self.stops.first().copied();
                Ghost::BusLine { stops: self.stops.clone(), hover, closes }
            }
            Tool::Land => {
                let side = sim_core::territory::PARCEL_TILES as f32 * world.config().tile_size_m as f32;
                if cursor[0] < 0.0 || cursor[1] < 0.0 {
                    return Ghost::None;
                }
                let (column, row) = ((cursor[0] / side) as u32, (cursor[1] / side) as u32);
                Ghost::Parcel { column, row, price: world.check_parcel(column, row) }
            }
            Tool::Service(kind) => Ghost::Service { kind, plan: world.plan_service(kind, point(cursor)).map(Box::new) },
            Tool::PowerLine => match self.points.as_slice() {
                [from] => {
                    let plan = world.plan_power_line(point(*from), point(cursor));
                    let (from, to) = plan.as_ref().map_or((*from, cursor), |l| (pair(l.from), pair(l.to)));
                    Ghost::PowerLine { from, to, plan }
                }
                _ => Ghost::None,
            },
            Tool::Rail { elevated } => match self.points.as_slice() {
                [from] => {
                    // Prolongement : la courbe part dans l'axe de la voie
                    // précédente ; sinon droite.
                    let via = self.tangent.map_or([(from[0] + cursor[0]) * 0.5, (from[1] + cursor[1]) * 0.5], |t| smooth_control(*from, t, cursor));
                    let plan = world.plan_rail(point(*from), point(via), point(cursor), elevated);
                    let (from, to) = plan.as_ref().map_or((*from, cursor), |p| (pair(p.curve.p0), pair(p.curve.p1)));
                    Ghost::Rail { from, via, to, plan }
                }
                _ => Ghost::None,
            },
            Tool::Metro { level } => match self.points.as_slice() {
                [from] => {
                    let via = self.tangent.map_or([(from[0] + cursor[0]) * 0.5, (from[1] + cursor[1]) * 0.5], |t| smooth_control(*from, t, cursor));
                    let plan = world.plan_metro(point(*from), point(via), point(cursor), level);
                    let (from, to) = plan.as_ref().map_or((*from, cursor), |p| (pair(p.curve.p0), pair(p.curve.p1)));
                    Ghost::Rail { from, via, to, plan }
                }
                _ => Ghost::None,
            },
            Tool::Dam => match self.points.as_slice() {
                [from] => Ghost::Dam { from: *from, to: cursor, plan: world.plan_dam(point(*from), point(cursor)).map(Box::new) },
                _ => Ghost::None,
            },
            Tool::Road { spec, mode: RoadMode::Grid } => self.grid_ghost(world, cursor, spec),
            Tool::Road { spec, mode: RoadMode::Parallel } => parallel_ghost(world, cursor, spec, self.spacing_m),
            Tool::Road { spec, mode: RoadMode::Replace } => replace_ghost(world, cursor, spec),
            Tool::Road { spec, mode } => {
                let snaps = if self.free { Snaps::NONE } else { self.snaps };
                // Continu : le premier tronçon est droit s'il ne part pas
                // d'un bout de route.
                let curved = mode == RoadMode::Curved || (mode == RoadMode::Continuous && self.tangent.is_some());
                match (self.points.as_slice(), curved) {
                    ([from], false) => {
                        let reference = self.heading.or_else(|| road_direction_at(world, *from));
                        let end = snap_end(world, *from, reference, cursor, snaps);
                        with_guides(road_ghost(world, *from, end.point, None, spec), end, reference, *from)
                    }
                    ([from], true) => match self.tangent {
                        Some(t) => {
                            let end = snap_end(world, *from, None, cursor, Snaps { angle: false, length: false, ..snaps });
                            with_guides(road_ghost(world, *from, end.point, Some(smooth_control(*from, t, end.point)), spec), end, Some(t), *from)
                        }
                        None => Ghost::Control { from: *from, control: cursor },
                    },
                    ([from, control], true) => {
                        let end = snap_end(world, *from, None, cursor, Snaps { angle: false, length: false, ..snaps });
                        with_guides(road_ghost(world, *from, end.point, Some(*control), spec), end, unit(*from, *control), *from)
                    }
                    _ => Ghost::None,
                }
            }
            Tool::Roundabout { radius_m, lanes, island } => {
                let spec =
                    if world.rules() >= sim_core::ROUNDABOUT_RULES { sim_core::road::roundabout_spec(lanes, RoadFeatures::NONE) } else { RoadSpec::ONE_WAY };
                let smallest = roundabout_min_radius(spec);
                let (center, r) = match (radius_m, self.points.first()) {
                    (None, Some(c)) => {
                        let d = ((cursor[0] - c[0]).powi(2) + (cursor[1] - c[1]).powi(2)).sqrt();
                        (*c, d.round().clamp(smallest, sim_core::road::ROUNDABOUT_MAX_RADIUS_M as f32))
                    }
                    (Some(r), _) => (roundabout_center(world, cursor), (r as f32).max(smallest)),
                    (None, None) => (roundabout_center(world, cursor), (ROUNDABOUT_RADII_M[2] as f32).max(smallest)),
                };
                Ghost::Roundabout { center, radius_m: r, spec, island, validity: roundabout_validity(world, center, r, spec, island) }
            }
            Tool::Interchange { kind } => interchange_ghost(world, kind, cursor),
            Tool::Junction { edit } => junction_ghost(world, edit, cursor),
            Tool::Zone { zone, brush_m: Some(radius_m) } => {
                let mut points: Vec<Point> = self.points.iter().map(|p| point(*p)).collect();
                if points.is_empty() {
                    points.push(point(cursor));
                }
                let shape = ZoneShape::Brush { radius_m, points };
                let plan = world.plan_zone(&shape, zone);
                Ghost::Zone { zone, shape, cursor, closes: false, plan }
            }
            Tool::Zone { zone, brush_m: None } => {
                let closes = self.closes_polygon(cursor);
                let target = if closes { self.points[0] } else { snap_to_kerb(world, cursor) };
                let mut corners: Vec<Point> = self.points.iter().map(|p| point(*p)).collect();
                if !closes {
                    corners.push(point(target));
                }
                let shape = ZoneShape::Polygon { corners };
                let plan = world.plan_zone(&shape, zone);
                Ghost::Zone { zone, shape, cursor: target, closes, plan }
            }
            Tool::Terrain { kind, radius_m, strength } => {
                let mut points: Vec<Point> = self.points.iter().map(|p| point(*p)).collect();
                if points.is_empty() || kind == BrushKind::Slope {
                    points.push(point(cursor));
                }
                let stroke = TerrainStroke { kind, radius_m, strength, points };
                let plan = world.plan_terrain(&stroke);
                let validity = world.check_terrain(&plan);
                Ghost::Terrain { center: cursor, stroke, plan, validity }
            }
            Tool::Paint { surface, radius_m } => {
                let mut points: Vec<Point> = self.points.iter().map(|p| point(*p)).collect();
                if points.is_empty() {
                    points.push(point(cursor));
                }
                let stroke = PaintStroke { surface, radius_m, points };
                let plan = world.plan_paint(&stroke);
                Ghost::Paint { center: cursor, stroke, plan }
            }
            Tool::Bulldoze => match self.drag_from {
                Some(from) if dist(from, cursor) > 4.0 => self.area(world, cursor).map_or(Ghost::None, |rect| Ghost::Area { rect }),
                // Le quai d'une gare part avec elle (démolir la gare).
                _ if street_stop_under(world, cursor).is_some() => Ghost::StopTarget { id: street_stop_under(world, cursor).unwrap_or_default() },
                _ => match (road_under(world, cursor), dam_under(world, cursor), world.service_at(point(cursor))) {
                    (Some(segment), ..) => Ghost::RoadTarget { segment },
                    (None, Some(id), _) => Ghost::DamTarget { id },
                    (None, None, Some(service)) => Ghost::ServiceTarget { id: service.id },
                    (None, None, None) => match (line_under(world, cursor), rail_under(world, cursor), metro_under(world, cursor)) {
                        (Some(id), ..) => Ghost::LineTarget { id },
                        (None, Some(at), _) => Ghost::RailTarget { at },
                        (None, None, Some(at)) => Ghost::MetroTarget { at },
                        (None, None, None) => self.area(world, cursor).map_or(Ghost::None, |rect| Ghost::Area { rect }),
                    },
                },
            },
        }
    }

    /// Un clic ici fermerait-il le polygone de zonage ? Sur le premier
    /// sommet, ou une seconde fois sur le dernier (double-clic).
    fn closes_polygon(&self, cursor: [f32; 2]) -> bool {
        match self.points.as_slice() {
            [first, .., last] if self.points.len() >= 3 => dist(*first, cursor) <= CLOSE_RADIUS_M || dist(*last, cursor) <= REPEAT_RADIUS_M,
            _ => false,
        }
    }

    /// Rectangle de tuiles du glisser en cours (ou de la tuile visée).
    fn area(&self, world: &World, cursor: [f32; 2]) -> Option<Rect> {
        let size = world.config().tile_size_m as f32;
        let grid = world.zoning().grid();
        let tile = |p: [f32; 2]| {
            let (x, y) = ((p[0] / size).floor(), (p[1] / size).floor());
            (x >= 0.0 && y >= 0.0 && (x as u32) < grid.width() && (y as u32) < grid.height()).then_some((x as u32, y as u32))
        };
        let b = tile(cursor)?;
        let a = self.drag_from.and_then(tile).unwrap_or(b);
        Some(Rect::new(a.0, a.1, b.0, b.1))
    }

    /// Bouton gauche enfoncé (début d'un glisser).
    pub fn press(&mut self, cursor: Option<[f32; 2]>) {
        if self.tool == Tool::Bulldoze {
            self.drag_from = cursor;
        }
        if let (Tool::Terrain { .. } | Tool::Paint { .. } | Tool::Zone { brush_m: Some(_), .. }, Some(cursor)) = (self.tool, cursor) {
            self.points = vec![cursor];
            self.hold = 0.0;
        }
    }

    /// Bouton gauche maintenu pendant `dt` secondes : le pinceau avance avec
    /// le curseur (sans trou si le geste est rapide), ou insiste sur place.
    pub fn drag(&mut self, cursor: Option<[f32; 2]>, dt: f32) {
        let (Some(cursor), Some(last)) = (cursor, self.points.last().copied()) else { return };
        // La peinture n'insiste pas sur place : repasser n'y change rien.
        let (radius_m, dabs) = match self.tool {
            Tool::Terrain { kind, radius_m, .. } if kind != BrushKind::Slope => (radius_m, true),
            Tool::Paint { radius_m, .. } | Tool::Zone { brush_m: Some(radius_m), .. } => (radius_m, false),
            _ => return,
        };
        let room = |points: &Vec<[f32; 2]>| points.len() < sim_core::terraform::MAX_STROKE_POINTS;
        let (spacing, d) = (f32::from(radius_m) / 4.0, dist(last, cursor));
        self.hold += dt;
        if d >= spacing {
            let n = (d / spacing).floor();
            for k in 1..=n as u32 {
                let t = k as f32 * spacing / d;
                if room(&self.points) {
                    self.points.push([last[0] + (cursor[0] - last[0]) * t, last[1] + (cursor[1] - last[1]) * t]);
                }
            }
            self.hold = 0.0;
        }
        while dabs && self.hold >= DAB_S {
            self.hold -= DAB_S;
            if room(&self.points) {
                self.points.push(cursor);
            }
        }
    }

    /// Bouton gauche relâché : renvoie les commandes à mettre en file.
    pub fn release(&mut self, world: &World, cursor: Option<[f32; 2]>) -> Vec<Command> {
        let Some(cursor) = cursor else {
            self.drag_from = None;
            if matches!(self.tool, Tool::Terrain { .. } | Tool::Paint { .. } | Tool::Zone { brush_m: Some(_), .. }) {
                self.points.clear();
            }
            return Vec::new();
        };
        let ghost = self.ghost(world, Some(cursor));
        let mut commands = Vec::new();
        // Tracé refusé à cause d'extensions : la proposition de les démolir.
        self.conflict = match &ghost {
            Ghost::Road { from, to, from_handle, to_handle, spec, validity: Err(EXTENSION_IN_THE_WAY), elevation, .. }
                if !matches!(self.tool, Tool::Road { mode: RoadMode::Grid | RoadMode::Replace, .. }) =>
            {
                let extensions = world.extensions_in_the_way(&road_points(*from, *to, *from_handle, *to_handle), spec.reach_m());
                Some(RoadConflict { extensions, command: road_command(*from, *to, *from_handle, *to_handle, *spec, *elevation) })
            }
            Ghost::Roundabout { center, radius_m, spec, island, validity: Err(EXTENSION_IN_THE_WAY) } => {
                let extensions = world.extensions_in_the_way(&[point(*center)], Fixed::from_int(*radius_m as i32 + 6));
                Some(RoadConflict {
                    extensions,
                    command: Command::BuildRoundabout { center: point(*center), radius_m: Fixed::from_int(*radius_m as i32), spec: *spec, island: *island },
                })
            }
            _ => None,
        }
        .filter(|c| !c.extensions.is_empty());
        match self.tool {
            Tool::Select => {}
            Tool::Land => {
                if let Ghost::Parcel { column, row, price: Ok(_) } = ghost {
                    commands.push(Command::BuyLand { column, row });
                }
            }
            Tool::Service(kind) => {
                if let Ghost::Service { plan: Ok(_), .. } = ghost {
                    commands.push(Command::BuildService { kind, at: point(cursor) });
                }
            }
            Tool::BusStop => {
                if let Ghost::BusStop { plan: Ok(_) } = ghost {
                    commands.push(Command::BuildBusStop { at: point(cursor) });
                }
            }
            Tool::TaxiStand => {
                if let Ghost::TaxiStand { plan: Ok(_) } = ghost {
                    commands.push(Command::BuildTaxiStand { at: point(cursor) });
                }
            }
            Tool::TramStop => {
                if let Ghost::TramStop { plan: Ok(_) } = ghost {
                    commands.push(Command::BuildTramStop { at: point(cursor) });
                }
            }
            Tool::FerryPier => {
                if let Ghost::FerryPier { plan: Ok(_) } = ghost {
                    commands.push(Command::BuildFerryPier { at: point(cursor) });
                }
            }
            Tool::TramTracks => {
                if let Ghost::TramTracks { segment: Some(_), remove, plan: Ok(_) } = ghost {
                    commands.push(Command::LayTramTracks { at: point(cursor), on: !remove });
                }
            }
            Tool::BusLine => {
                if let Ghost::BusLine { hover: Some(id), closes, .. } = ghost {
                    if closes {
                        let mut stops = std::mem::take(&mut self.stops);
                        stops.push(id);
                        commands.push(Command::CreateLine { stops });
                    } else if !self.stops.contains(&id) && self.stops.len() < sim_core::transit::MAX_LINE_STOPS {
                        self.stops.push(id);
                    }
                }
            }
            Tool::PowerLine => match ghost {
                // La ligne continue depuis le dernier pylône.
                Ghost::PowerLine { from, to, plan: Ok(_) } => {
                    commands.push(Command::BuildPowerLine { from: point(from), to: point(to) });
                    self.points = vec![to];
                }
                Ghost::PowerLine { .. } => {}
                _ => self.points = vec![cursor],
            },
            Tool::Rail { elevated } => match ghost {
                // La voie continue depuis l'arrivée, dans son axe.
                Ghost::Rail { via, plan: Ok(plan), .. } => {
                    let (from, to) = (pair(plan.curve.p0), pair(plan.curve.p1));
                    commands.push(Command::BuildRail { from: point(from), via: point(via), to: point(to), elevated });
                    self.tangent = unit(pair(plan.curve.c1), to).or_else(|| unit(from, to));
                    self.points = vec![to];
                }
                Ghost::Rail { .. } => {}
                _ => self.points = vec![cursor],
            },
            Tool::Metro { level } => match ghost {
                Ghost::Rail { via, plan: Ok(plan), .. } => {
                    let (from, to) = (pair(plan.curve.p0), pair(plan.curve.p1));
                    commands.push(Command::BuildMetro { from: point(from), via: point(via), to: point(to), level });
                    self.tangent = unit(pair(plan.curve.c1), to).or_else(|| unit(from, to));
                    self.points = vec![to];
                }
                Ghost::Rail { .. } => {}
                _ => self.points = vec![cursor],
            },
            Tool::Dam => match ghost {
                Ghost::Dam { from, to, plan: Ok(_) } => {
                    commands.push(Command::BuildDam { from: point(from), to: point(to) });
                    self.points.clear();
                }
                // Refusé : on garde la première rive, on peut viser ailleurs.
                Ghost::Dam { .. } => {}
                _ => self.points = vec![cursor],
            },
            Tool::Road { mode: RoadMode::Grid, .. } => {
                let snaps = if self.free { Snaps::NONE } else { self.snaps };
                match ghost {
                    Ghost::RoadGrid { lines, spec, validity: Ok(()), .. } => {
                        // Règles 28 : tout le quadrillage s'annule d'un coup.
                        if world.road_undo_on() {
                            commands.push(Command::BuildRoadGrid { lines: lines.iter().map(|(a, b)| (point(*a), point(*b))).collect(), spec });
                        } else {
                            commands.extend(lines.iter().map(|(a, b)| Command::BuildRoad { from: point(*a), to: point(*b), spec }));
                        }
                        self.points.clear();
                    }
                    Ghost::RoadGrid { .. } => {}
                    // Premier côté : son arrivée devient le deuxième coin.
                    Ghost::Road { to, validity: Ok(()), .. } => self.points.push(to),
                    Ghost::Road { .. } => {}
                    _ => self.points = vec![snap_start(world, cursor, snaps)],
                }
            }
            Tool::Road { spec, mode: RoadMode::Replace } => {
                if let (Ghost::Road { validity: Ok(()), .. }, Some((segment, _))) = (ghost, replace_target(world, cursor)) {
                    commands.push(Command::ReplaceRoad { segment, spec });
                }
            }
            Tool::Road { mode: RoadMode::Parallel, .. } => {
                if let Ghost::Road { from, to, from_handle, to_handle, spec, validity: Ok(()), elevation, .. } = ghost {
                    commands.push(road_command(from, to, from_handle, to_handle, spec, elevation));
                }
            }
            Tool::Road { mode, .. } => {
                let curved = mode.is_curved();
                let target = if mode == RoadMode::Curved && self.points.len() == 1 {
                    cursor
                } else {
                    snap_start(world, cursor, if self.free { Snaps::NONE } else { self.snaps })
                };
                match ghost {
                    Ghost::Road { from, to, from_handle, to_handle, spec, validity: Ok(()), elevation, .. } => {
                        // Direction d'arrivée, pour prolonger sans cassure.
                        let control = if curved { self.points.get(1).copied().or_else(|| self.tangent.map(|t| smooth_control(from, t, to))) } else { None };
                        self.tangent = control.and_then(|c| unit(c, to)).or_else(|| curved.then(|| unit(from, to)).flatten());
                        self.heading = if curved { None } else { unit(from, to) };
                        commands.push(road_command(from, to, from_handle, to_handle, spec, elevation));
                        // Le tracé continue depuis l'arrivée.
                        self.points = vec![to];
                    }
                    Ghost::Road { .. } => {} // invalide : on reste sur place
                    _ => {
                        self.points.push(target);
                        // Continu : au bout d'une route, on part dans son axe.
                        if mode == RoadMode::Continuous {
                            self.tangent = outward_tangent(world, target);
                        }
                    }
                }
            }
            Tool::Roundabout { radius_m, .. } => match ghost {
                // Rayon libre : le premier clic fixe le centre.
                Ghost::Roundabout { center, .. } if radius_m.is_none() && self.points.is_empty() => self.points.push(center),
                Ghost::Roundabout { center, radius_m: r, spec, island, validity: Ok(()) } => {
                    commands.push(Command::BuildRoundabout { center: point(center), radius_m: Fixed::from_int(r.round() as i32), spec, island });
                    self.points.clear();
                }
                _ => {}
            },
            Tool::Interchange { .. } => {
                if let Ghost::Interchange { pieces, validity: Ok(()), .. } = ghost {
                    commands.push(Command::BuildRoads { pieces });
                }
            }
            Tool::Junction { .. } => {
                if let Ghost::Junction { at, next, validity: Ok(()), .. } = ghost {
                    commands.push(Command::SetJunction { at: point(at), setting: next });
                }
            }
            Tool::Zone { brush_m: Some(_), .. } => {
                if let (false, Ghost::Zone { zone, shape, plan: Ok(_), .. }) = (self.points.is_empty(), ghost) {
                    commands.push(Command::ZoneShape { shape, zone });
                }
                self.points.clear();
            }
            Tool::Zone { brush_m: None, .. } => match ghost {
                Ghost::Zone { zone, shape, closes: true, plan, .. } => {
                    // Refusé (côtés croisés…) : on garde le tracé, à corriger.
                    if plan.is_ok() {
                        commands.push(Command::ZoneShape { shape, zone });
                    }
                    if plan.is_ok() || plan == Err(ZoneError::NoEffect) {
                        self.points.clear();
                    }
                }
                Ghost::Zone { cursor: corner, .. }
                    if self.points.len() < MAX_ZONE_CORNERS && self.points.last().is_none_or(|p| dist(*p, corner) > REPEAT_RADIUS_M) =>
                {
                    self.points.push(corner);
                }
                _ => {}
            },
            Tool::Terrain { .. } => {
                // Geste annulé (clic droit) pendant l'appui : rien à faire.
                if !self.points.is_empty() {
                    if let Ghost::Terrain { stroke, validity: Ok(()), .. } = ghost {
                        commands.push(Command::Terraform { stroke });
                    }
                }
                self.points.clear();
            }
            Tool::Paint { .. } => {
                if !self.points.is_empty() {
                    if let Ghost::Paint { stroke, plan: Ok(_), .. } = ghost {
                        commands.push(Command::Paint { stroke });
                    }
                }
                self.points.clear();
            }
            Tool::Bulldoze => match ghost {
                Ghost::DamTarget { id } => commands.push(Command::RemoveDam { id }),
                Ghost::StopTarget { id } => commands.push(Command::RemoveBusStop { id }),
                Ghost::LineTarget { id } => commands.push(Command::RemovePowerLine { id }),
                Ghost::RailTarget { at } => commands.push(Command::RemoveRail { at: point(at) }),
                Ghost::MetroTarget { at } => commands.push(Command::RemoveMetro { at: point(at) }),
                Ghost::ServiceTarget { id } => commands.push(Command::RemoveService { id }),
                Ghost::RoadTarget { segment } => commands.push(Command::BulldozeRoad { segment }),
                Ghost::Area { rect, .. } => commands.push(Command::BulldozeRect { rect }),
                _ => {}
            },
        }
        self.drag_from = None;
        commands
    }
}

/// Arrêt de bus sous le curseur (à moins de [`STOP_PICK_M`] de son bord de
/// trottoir ou de son point sur la voie), le plus proche.
#[must_use]
pub fn stop_under(world: &World, p: [f32; 2]) -> Option<u32> {
    let transit = world.transit()?;
    let at = |q: Point| [q.x.to_f32(), q.y.to_f32()];
    transit
        .stops()
        .iter()
        .enumerate()
        .filter_map(|(i, stop)| {
            let d = match transit.place(i) {
                Some(place) => dist(at(place.curb), p).min(dist(at(place.point), p)),
                None => dist(at(stop.at), p),
            };
            (d <= STOP_PICK_M).then_some((d, stop.id))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, id)| id)
}

/// Arrêt de rue sous le curseur (pas un quai de gare).
fn street_stop_under(world: &World, p: [f32; 2]) -> Option<u32> {
    let transit = world.transit()?;
    stop_under(world, p).filter(|id| transit.stop_index(*id).is_some_and(|i| transit.stops()[i].kind != sim_core::transit::StopKind::Train))
}

/// Accroche au nœud de route le plus proche (à moins de `SNAP_RADIUS_M`).
#[must_use]
pub fn snap(world: &World, p: [f32; 2]) -> [f32; 2] {
    // Nœuds encore reliés à une route (un nœud orphelin, après démolition,
    // n'attire pas le curseur).
    world
        .roads()
        .segments()
        .flat_map(|(_, s)| [s.a, s.b])
        .filter_map(|n| world.roads().node(n).map(|n| [n.pos.x.to_f32(), n.pos.y.to_f32()]))
        .map(|q| (dist(p, q), q))
        .filter(|(d, _)| *d <= SNAP_RADIUS_M)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, q)| q)
        .or_else(|| snap_to_road(world, p))
        .unwrap_or(p)
}

/// Accroche d'un sommet de zone au bord du trottoir : la zone longe la rue
/// au lieu de mordre dessus. Au milieu de la chaussée, rien (la zone peut
/// enjamber une rue).
#[must_use]
pub fn snap_to_kerb(world: &World, p: [f32; 2]) -> [f32; 2] {
    let roads = world.roads();
    let Some((id, t, d)) = roads.nearest_on_road(point(p), Fixed::from_int(40)) else { return p };
    let Some(seg) = roads.segment(id) else { return p };
    let (edge, d) = (seg.spec.reach_m().to_f32(), d.to_f32());
    if d < 0.1 || (d - edge).abs() > KERB_SNAP_M {
        return p;
    }
    let axis = pair(seg.curve.eval(t));
    [axis[0] + (p[0] - axis[0]) / d * edge, axis[1] + (p[1] - axis[1]) / d * edge]
}

/// Accroche sur l'axe d'une route proche : la simulation y coupera la route
/// (carrefour en T).
fn snap_to_road(world: &World, p: [f32; 2]) -> Option<[f32; 2]> {
    let mut best: Option<(f32, [f32; 2])> = None;
    let mut samples = Vec::new();
    for (_, seg) in world.roads().segments() {
        seg.curve.sample_into(seg.curve.suggested_steps(), &mut samples);
        for w in samples.windows(2) {
            let (a, b) = ([w[0].x.to_f32(), w[0].y.to_f32()], [w[1].x.to_f32(), w[1].y.to_f32()]);
            let q = closest_on_segment(p, a, b);
            let d = dist(p, q);
            if d <= SNAP_RADIUS_M && best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, q));
            }
        }
    }
    best.map(|(_, q)| q)
}

fn closest_on_segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let len2 = ab[0] * ab[0] + ab[1] * ab[1];
    let t = if len2 < 1e-9 { 0.0 } else { (((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / len2).clamp(0.0, 1.0) };
    [a[0] + ab[0] * t, a[1] + ab[1] * t]
}

/// Segment de route sous le curseur (à moins de sa demi-largeur + 1 m).
#[must_use]
pub fn road_under(world: &World, p: [f32; 2]) -> Option<SegmentId> {
    let mut best: Option<(f32, SegmentId)> = None;
    let mut samples = Vec::new();
    for (id, seg) in world.roads().segments() {
        let reach = f32::from(seg.spec.total_lanes().max(1)) * 1.9 + 1.5;
        seg.curve.sample_into(seg.curve.suggested_steps(), &mut samples);
        for w in samples.windows(2) {
            let (a, b) = ([w[0].x.to_f32(), w[0].y.to_f32()], [w[1].x.to_f32(), w[1].y.to_f32()]);
            let d = distance_to_segment(p, a, b);
            if d <= reach && best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, id));
            }
        }
    }
    best.map(|(_, id)| id)
}

fn distance_to_segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    dist(p, closest_on_segment(p, a, b))
}

/// Tracé d'une route de `from` à `to`, courbe si `control` est donné
/// (courbe quadratique convertie en cubique : poignées à 2/3 du contrôle).
fn road_ghost(world: &World, from: [f32; 2], to: [f32; 2], control: Option<[f32; 2]>, spec: RoadSpec) -> Ghost {
    let (from_handle, to_handle) = match control {
        Some(c) => ([(c[0] - from[0]) * 2.0 / 3.0, (c[1] - from[1]) * 2.0 / 3.0], [(to[0] - c[0]) * 2.0 / 3.0, (to[1] - c[1]) * 2.0 / 3.0]),
        None => ([0.0, 0.0], [0.0, 0.0]),
    };
    road_ghost_handles(world, from, to, from_handle, to_handle, spec)
}

/// Tracé d'une route de `from` à `to` aux poignées données (cubique).
fn road_ghost_handles(world: &World, from: [f32; 2], to: [f32; 2], from_handle: [f32; 2], to_handle: [f32; 2], spec: RoadSpec) -> Ghost {
    let curve = |t: f32| {
        let c0 = [from[0] + from_handle[0], from[1] + from_handle[1]];
        let c1 = [to[0] - to_handle[0], to[1] - to_handle[1]];
        let u = 1.0 - t;
        let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
        [w[0] * from[0] + w[1] * c0[0] + w[2] * c1[0] + w[3] * to[0], w[0] * from[1] + w[1] * c0[1] + w[2] * c1[1] + w[3] * to[1]]
    };
    let samples: Vec<[f32; 2]> = (0..=32).map(|k| curve(k as f32 / 32.0)).collect();
    let length_m: f32 = samples.windows(2).map(|w| dist(w[0], w[1])).sum();
    let validity = if length_m < MIN_ROAD_M {
        Err("tool-error-too-short")
    } else if samples.iter().any(|p| !in_bounds(world, *p)) {
        Err("error-out-of-bounds")
    } else if !samples.iter().all(|p| world.owns_point(point(*p))) {
        Err("error-land-not-owned")
    } else if under_water(world, from) || under_water(world, to) {
        // Les extrémités sur la terre ferme ; entre les deux, un pont
        // franchit l'eau.
        Err("tool-error-water")
    } else if let Some(error) = under_service(world, &samples.iter().map(|p| point(*p)).collect::<Vec<_>>(), spec.reach_m()) {
        Err(error)
    } else {
        Ok(())
    };
    let rise = (world.altitude_at(point(to)) - world.altitude_at(point(from))).to_f32();
    let slope_pct = if length_m > 0.5 { rise / length_m * 100.0 } else { 0.0 };
    Ghost::Road { from, to, from_handle, to_handle, spec, length_m, validity, guides: Vec::new(), angle_deg: None, slope_pct, elevation: [0.0; 2] }
}

/// Plus loin du curseur (m), pas d'autoroute visée.
const INTERCHANGE_PICK_M: i32 = 30;
/// Écart maximal (m) entre une chaussée et la droite de l'échangeur.
const INTERCHANGE_STRAIGHT_M: i32 = 2;

/// Plus loin du curseur (m), pas de carrefour visé.
const JUNCTION_PICK_M: i32 = 16;

/// Réglage que pose un clic de l'outil Carrefour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JunctionEdit {
    /// Ce régime.
    Mode(JunctionMode),
    /// Allume ou éteint les passages piétons.
    Crossings,
    /// Ajoute ou retire les voies de tourne (règles 35).
    TurnLanes,
    /// Interdit ou permet de tourner à gauche (règles 35).
    NoLeft,
}

impl JunctionEdit {
    pub const ALL: [JunctionEdit; 7] = [
        JunctionEdit::Mode(JunctionMode::Auto),
        JunctionEdit::Mode(JunctionMode::Lights),
        JunctionEdit::Mode(JunctionMode::AllStop),
        JunctionEdit::Mode(JunctionMode::Priority),
        JunctionEdit::Crossings,
        JunctionEdit::TurnLanes,
        JunctionEdit::NoLeft,
    ];

    /// Le réglage après le clic.
    #[must_use]
    pub fn apply(self, now: JunctionSetting) -> JunctionSetting {
        match self {
            JunctionEdit::Mode(mode) => JunctionSetting { mode, ..now },
            JunctionEdit::Crossings => JunctionSetting { crossings: !now.crossings, ..now },
            JunctionEdit::TurnLanes => JunctionSetting { turn_lanes: !now.turn_lanes, ..now },
            JunctionEdit::NoLeft => JunctionSetting { no_left: !now.no_left, ..now },
        }
    }

    /// Réglage des règles 35 (voies de tourne, gauche interdite) ?
    #[must_use]
    pub const fn needs_turn_rules(self) -> bool {
        matches!(self, JunctionEdit::TurnLanes | JunctionEdit::NoLeft)
    }

    /// Clé du nom du bouton.
    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            JunctionEdit::Mode(mode) => mode.message_key(),
            JunctionEdit::Crossings => "junction-crossings",
            JunctionEdit::TurnLanes => "junction-turn-lanes",
            JunctionEdit::NoLeft => "junction-no-left",
        }
    }

    /// Nom de l'icône.
    #[must_use]
    pub const fn icon(self) -> &'static str {
        match self {
            JunctionEdit::Mode(JunctionMode::Auto) => "junction_auto",
            JunctionEdit::Mode(JunctionMode::Lights) => "junction_lights",
            JunctionEdit::Mode(JunctionMode::AllStop) => "junction_all_stop",
            JunctionEdit::Mode(JunctionMode::Priority) => "junction_priority",
            JunctionEdit::Crossings => "junction_crossings",
            JunctionEdit::TurnLanes => "junction_turn_lanes",
            JunctionEdit::NoLeft => "junction_no_left",
        }
    }
}

/// Fantôme de réglage de carrefour au curseur.
fn junction_ghost(world: &World, edit: JunctionEdit, cursor: [f32; 2]) -> Ghost {
    let none = |validity| Ghost::Junction { at: cursor, now: JunctionSetting::default(), next: JunctionSetting::default(), validity };
    if !world.junction_on() {
        return none(Err("tool-error-junction-rules"));
    }
    let Some(node) = world.roads().junction_near(point(cursor), Fixed::from_int(JUNCTION_PICK_M)) else {
        return none(Err("tool-error-junction-none"));
    };
    let Some(pos) = world.roads().node(node).map(|n| [n.pos.x.to_f32(), n.pos.y.to_f32()]) else { return none(Err("tool-error-junction-none")) };
    let now = world.roads().junction(node);
    if edit.needs_turn_rules() && !world.roads().turn_rules() {
        return Ghost::Junction { at: pos, now, next: now, validity: Err("tool-error-junction-turn-rules") };
    }
    let next = edit.apply(now);
    let validity = if next == now { Err("tool-error-junction-same") } else { Ok(()) };
    Ghost::Junction { at: pos, now, next, validity }
}

/// Fantôme d'échangeur au curseur.
fn interchange_ghost(world: &World, kind: InterchangeKind, cursor: [f32; 2]) -> Ghost {
    let none = |validity| Ghost::Interchange { kind, pieces: Vec::new(), length_m: 0.0, validity };
    if !world.interchange_on() {
        return none(Err("tool-error-interchange-rules"));
    }
    let (frame, mut validity) = match interchange_frame(world, kind, cursor) {
        Ok(found) => found,
        Err(key) => return none(Err(key)),
    };
    let pieces = sim_core::interchange::pieces(kind, frame);
    let mut length_m = 0.0;
    for piece in &pieces {
        let f = |p: Point| [p.x.to_f32(), p.y.to_f32()];
        if let Ghost::Road { length_m: l, validity: v, .. } =
            road_ghost_handles(world, f(piece.from), f(piece.to), f(piece.from_handle), f(piece.to_handle), piece.spec)
        {
            length_m += l;
            if validity.is_ok() {
                validity = v;
            }
        }
    }
    Ghost::Interchange { kind, pieces, length_m, validity }
}

/// Autoroute visée : sa chaussée jumelle (chaussées séparées) ou elle seule
/// (autoroute à double sens) ; puis le refus éventuel de l'échangeur posé
/// là (virage, autre échangeur), qu'on dessine quand même.
fn interchange_frame(world: &World, kind: InterchangeKind, cursor: [f32; 2]) -> Result<(sim_core::interchange::Frame, Result<(), &'static str>), &'static str> {
    use sim_core::interchange::{Frame, ramp_span_m};
    let roads = world.roads();
    let main = |s: &RoadSegment| s.spec.class == RoadClass::Highway && s.spec != RoadSpec::HIGHWAY_RAMP;
    let Some((id, t, _)) = roads.nearest_on_road_where(point(cursor), Fixed::from_int(INTERCHANGE_PICK_M), main) else {
        return Err("tool-error-interchange-no-highway");
    };
    let seg = roads.segment(id).ok_or("tool-error-interchange-no-highway")?;
    let at = |t: Fixed| {
        let p = seg.curve.eval(t.clamp(Fixed::ZERO, Fixed::ONE));
        [p.x.to_f64(), p.y.to_f64()]
    };
    let step = Fixed::from_ratio(1, 64);
    let (q, a, b) = (at(t), at(t - step), at(t + step));
    let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
    if len < 1e-6 {
        return Err("tool-error-interchange-no-highway");
    }
    // Sens de la chaussée visée (pour une autoroute à double sens, celui
    // du tracé).
    let axis = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
    let normal = [-axis[1], axis[0]];
    let mut frame = Frame { center: q, axis, side: 1.0, offset: 0.0 };
    if seg.spec.backward_lanes == 0 {
        // Chaussée jumelle : en sens inverse, de 8 à 40 m de côté.
        let twin = (8..=40).flat_map(|k| [k, -k]).find_map(|k| {
            let probe = [q[0] + normal[0] * f64::from(k), q[1] + normal[1] * f64::from(k)];
            let pick = Point::new(sim_core::interchange::fixed(probe[0]), sim_core::interchange::fixed(probe[1]));
            let (other, ot, _) = roads.nearest_on_road_where(pick, Fixed::ONE, |s| main(s) && s.spec.backward_lanes == 0)?;
            let o = roads.segment(other)?;
            let p0 = o.curve.eval((ot - step).clamp(Fixed::ZERO, Fixed::ONE));
            let p1 = o.curve.eval((ot + step).clamp(Fixed::ZERO, Fixed::ONE));
            let dot = (p1.x - p0.x).to_f64() * axis[0] + (p1.y - p0.y).to_f64() * axis[1];
            let p = o.curve.eval(ot);
            (other != id && dot < 0.0).then(|| (p.x.to_f64() - q[0]) * normal[0] + (p.y.to_f64() - q[1]) * normal[1])
        });
        let Some(w) = twin else { return Err("tool-error-interchange-one-carriageway") };
        frame.center = [q[0] + normal[0] * w / 2.0, q[1] + normal[1] * w / 2.0];
        frame.offset = w.abs() / 2.0;
        // La chaussée visée roule vers `+u` : elle est à `v = +offset`.
        frame.side = if w < 0.0 { 1.0 } else { -1.0 };
    }
    // Section droite sous toutes les bretelles.
    let span = ramp_span_m(kind) + 20.0;
    let mut u = -span;
    while u <= span {
        for v in [frame.offset, -frame.offset] {
            let p = frame.at(u, v);
            let pick = Point::new(sim_core::interchange::fixed(p.0), sim_core::interchange::fixed(p.1));
            if roads.nearest_on_road_where(pick, Fixed::from_int(INTERCHANGE_STRAIGHT_M), main).is_none() {
                return Ok((frame, Err("tool-error-interchange-curve")));
            }
            // Pas de bretelle déjà branchée là : un autre échangeur.
            if roads.nearest_on_road_where(pick, Fixed::from_int(INTERCHANGE_STRAIGHT_M + 4), |s| s.spec == RoadSpec::HIGHWAY_RAMP).is_some() {
                return Ok((frame, Err("tool-error-interchange-taken")));
            }
        }
        u += 20.0;
    }
    Ok((frame, Ok(())))
}

/// Accroches du tracé de route, activables une à une.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Snaps {
    /// Angle par pas de [`ANGLE_STEP_DEG`] avec la direction de référence.
    pub angle: bool,
    /// Longueur par pas de [`LENGTH_STEP_M`].
    pub length: bool,
    /// Prolongement et perpendiculaire des routes voisines.
    pub align: bool,
    /// Grille des tuiles.
    pub grid: bool,
}

impl Snaps {
    /// Aucune accroche (Maj enfoncée) : nœuds et routes accrochent encore.
    pub const NONE: Self = Self { angle: false, length: false, align: false, grid: false };
}

impl Default for Snaps {
    fn default() -> Self {
        Self { angle: true, length: true, align: true, grid: false }
    }
}

/// Pas des angles accrochés (°).
pub const ANGLE_STEP_DEG: f32 = 15.0;
/// Écart (°) en deçà duquel l'angle s'accroche.
const ANGLE_CATCH_DEG: f32 = 4.0;
/// Pas des longueurs accrochées (m), la largeur d'une tuile.
pub const LENGTH_STEP_M: f32 = 8.0;
/// Distance (m) en deçà de laquelle le curseur s'aligne.
const ALIGN_CATCH_M: f32 = 3.0;
/// Portée (m) des alignements : nœuds plus loin ignorés.
const ALIGN_RANGE_M: f32 = 400.0;

/// Ligne ou angle à dessiner près du tracé.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Guide {
    /// Alignement (pointillés) de `a` à `b`.
    Line { a: [f32; 2], b: [f32; 2] },
    /// Arc au point `at`, de la direction `from` à la direction `to`.
    Angle { at: [f32; 2], from: [f32; 2], to: [f32; 2] },
}

/// Arrivée retenue, et les guides qui l'expliquent.
#[derive(Clone, Debug, PartialEq)]
pub struct SnappedEnd {
    pub point: [f32; 2],
    pub guides: Vec<Guide>,
}

/// Départ d'une route : nœud ou route proche, sinon la grille.
#[must_use]
pub fn snap_start(world: &World, cursor: [f32; 2], snaps: Snaps) -> [f32; 2] {
    let snapped = snap(world, cursor);
    if snapped != cursor || !snaps.grid {
        return snapped;
    }
    grid_point(world, cursor)
}

fn grid_point(world: &World, p: [f32; 2]) -> [f32; 2] {
    let size = world.config().tile_size_m as f32;
    p.map(|v| (v / size).round() * size)
}

/// Arrivée d'un tronçon parti de `from`. Un nœud ou une route proche
/// l'emporte (carrefour) ; sinon l'angle, puis l'alignement, puis la
/// longueur, puis la grille.
#[must_use]
pub fn snap_end(world: &World, from: [f32; 2], reference: Option<[f32; 2]>, cursor: [f32; 2], snaps: Snaps) -> SnappedEnd {
    let snapped = snap(world, cursor);
    if snapped != cursor {
        return SnappedEnd { point: snapped, guides: Vec::new() };
    }
    let mut guides = Vec::new();
    let length = dist(from, cursor);
    if length < 1.0 {
        return SnappedEnd { point: cursor, guides };
    }
    // Direction accrochée : un multiple de 15° de la référence (de l'axe
    // des x sans référence).
    let base = reference.unwrap_or([1.0, 0.0]);
    let mut direction = [(cursor[0] - from[0]) / length, (cursor[1] - from[1]) / length];
    let mut ray = false;
    if snaps.angle {
        let turn = (base[0] * direction[1] - base[1] * direction[0]).atan2(base[0] * direction[0] + base[1] * direction[1]).to_degrees();
        let rounded = (turn / ANGLE_STEP_DEG).round() * ANGLE_STEP_DEG;
        if (turn - rounded).abs() <= ANGLE_CATCH_DEG {
            let (sin, cos) = rounded.to_radians().sin_cos();
            direction = [base[0] * cos - base[1] * sin, base[0] * sin + base[1] * cos];
            ray = true;
        }
    }
    let along = |d: f32| [from[0] + direction[0] * d, from[1] + direction[1] * d];
    let mut point = if ray { along(length) } else { cursor };
    // Alignement : prolongement ou perpendiculaire d'une route voisine.
    let mut aligned = false;
    if snaps.align {
        let mut best: Option<(f32, [f32; 2], [f32; 2])> = None;
        for (origin, axis) in alignment_lines(world, cursor, from) {
            let candidate = if ray {
                // Croisement du rayon accroché et de la ligne.
                line_crossing(from, direction, origin, axis).filter(|q| dist(*q, from) > 1.0)
            } else {
                let t = (cursor[0] - origin[0]) * axis[0] + (cursor[1] - origin[1]) * axis[1];
                Some([origin[0] + axis[0] * t, origin[1] + axis[1] * t])
            };
            let Some(q) = candidate else { continue };
            let off = dist(q, point);
            if off <= ALIGN_CATCH_M && best.is_none_or(|(d, ..)| off < d) {
                best = Some((off, q, origin));
            }
        }
        if let Some((_, q, origin)) = best {
            point = q;
            aligned = true;
            guides.push(Guide::Line { a: origin, b: q });
        }
    }
    if !aligned {
        if snaps.length {
            let d = dist(from, point);
            let rounded = (d / LENGTH_STEP_M).round() * LENGTH_STEP_M;
            let unit_dir = unit(from, point).unwrap_or(direction);
            point = [from[0] + unit_dir[0] * rounded, from[1] + unit_dir[1] * rounded];
        } else if snaps.grid && !ray {
            point = grid_point(world, point);
        }
    }
    if ray {
        guides.push(Guide::Angle { at: from, from: base, to: direction });
    }
    SnappedEnd { point, guides }
}

/// Lignes d'alignement près du curseur : pour chaque bout de route voisin
/// (hors le départ), son prolongement et sa perpendiculaire.
fn alignment_lines(world: &World, cursor: [f32; 2], from: [f32; 2]) -> Vec<([f32; 2], [f32; 2])> {
    let roads = world.roads();
    let mut lines = Vec::new();
    for (_, seg) in roads.segments() {
        for (node, t) in [(seg.a, Fixed::ZERO), (seg.b, Fixed::ONE)] {
            let Some(n) = roads.node(node) else { continue };
            let origin = [n.pos.x.to_f32(), n.pos.y.to_f32()];
            if dist(origin, cursor) > ALIGN_RANGE_M || dist(origin, from) < 0.5 {
                continue;
            }
            let Some(axis) = curve_direction(&seg.curve, t) else { continue };
            lines.push((origin, axis));
            lines.push((origin, [-axis[1], axis[0]]));
        }
    }
    lines
}

/// Croisement du rayon `from + s·dir` et de la droite `origin + t·axis`
/// (en avant du départ seulement).
fn line_crossing(from: [f32; 2], dir: [f32; 2], origin: [f32; 2], axis: [f32; 2]) -> Option<[f32; 2]> {
    let denom = dir[0] * axis[1] - dir[1] * axis[0];
    if denom.abs() < 1e-3 {
        return None;
    }
    let s = ((origin[0] - from[0]) * axis[1] - (origin[1] - from[1]) * axis[0]) / denom;
    (s > 0.0).then(|| [from[0] + dir[0] * s, from[1] + dir[1] * s])
}

/// Direction d'une route au point `p` (nœud ou point de son axe) : la
/// référence des angles d'une route qui en part.
fn road_direction_at(world: &World, p: [f32; 2]) -> Option<[f32; 2]> {
    let roads = world.roads();
    let (id, t, _) = roads.nearest_on_road(point(p), Fixed::from_int(2))?;
    curve_direction(&roads.segment(id)?.curve, t)
}

/// Direction (unitaire) d'une courbe en `t`. Une route droite a des
/// poignées nulles, donc une dérivée nulle à ses bouts : on prend la corde
/// d'un petit pas le long de la courbe.
fn curve_direction(curve: &sim_core::spline::BezierCubic, t: Fixed) -> Option<[f32; 2]> {
    let step = Fixed::from_ratio(1, 64);
    let (t0, t1) = if t + step > Fixed::ONE { (t - step, t) } else { (t, t + step) };
    let (a, b) = (curve.eval(t0), curve.eval(t1));
    unit([a.x.to_f32(), a.y.to_f32()], [b.x.to_f32(), b.y.to_f32()])
}

/// Mode de l'outil de route.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RoadMode {
    /// Tronçons droits, clic après clic.
    Straight,
    /// Départ, point de contrôle, arrivée.
    Curved,
    /// Courbe lisse qui suit le curseur : un clic par tronçon, chacun
    /// part dans l'axe du précédent (ou de la route d'où il part).
    Continuous,
    /// Quadrillage : un coin, le premier côté, la profondeur.
    Grid,
    /// Route parallèle à celle visée, à [`ToolController::spacing_m`].
    Parallel,
    /// Change le type de la route visée sans la démolir (règles 28).
    Replace,
}

impl RoadMode {
    pub const ALL: [Self; 6] = [Self::Straight, Self::Curved, Self::Continuous, Self::Grid, Self::Parallel, Self::Replace];

    #[must_use]
    pub const fn is_curved(self) -> bool {
        matches!(self, Self::Curved | Self::Continuous)
    }

    /// Clé du nom du mode (`locales/*/interface.ftl`).
    #[must_use]
    pub const fn message_key(self) -> &'static str {
        match self {
            Self::Straight => "tool-straight",
            Self::Curved => "tool-curved",
            Self::Continuous => "tool-continuous",
            Self::Grid => "tool-grid",
            Self::Parallel => "tool-parallel",
            Self::Replace => "tool-replace",
        }
    }
}

/// Écarts proposés (m) pour le quadrillage et la parallèle.
pub const SPACINGS_M: [f32; 4] = [24.0, 48.0, 72.0, 96.0];
/// Rues au plus dans un quadrillage.
const GRID_MAX_LINES: usize = 40;

impl ToolController {
    /// Quadrillage : premier côté comme une route droite, puis la
    /// profondeur, en nombre entier d'écarts.
    fn grid_ghost(&self, world: &World, cursor: [f32; 2], spec: RoadSpec) -> Ghost {
        let snaps = if self.free { Snaps::NONE } else { self.snaps };
        match self.points.as_slice() {
            [from] => {
                let reference = road_direction_at(world, *from);
                let end = snap_end(world, *from, reference, cursor, snaps);
                with_guides(road_ghost(world, *from, end.point, None, spec), end, reference, *from)
            }
            [a, b] => {
                let lines = grid_lines(*a, *b, cursor, self.spacing_m);
                let length_m = lines.iter().map(|(p, q)| dist(*p, *q)).sum();
                let validity = if lines.len() > GRID_MAX_LINES {
                    Err("tool-error-grid-too-large")
                } else {
                    lines
                        .iter()
                        .map(|(p, q)| match road_ghost(world, *p, *q, None, spec) {
                            Ghost::Road { validity, .. } => validity,
                            _ => Ok(()),
                        })
                        .find(Result::is_err)
                        .unwrap_or(Ok(()))
                };
                Ghost::RoadGrid { lines, spec, length_m, validity }
            }
            _ => Ghost::None,
        }
    }
}

/// Rues d'un quadrillage de côté `[a, b]`, profond jusqu'au curseur : les
/// parallèles au côté tous les `spacing` m (profondeur arrondie, au moins
/// un écart), et les perpendiculaires réparties sur le côté.
#[must_use]
pub fn grid_lines(a: [f32; 2], b: [f32; 2], cursor: [f32; 2], spacing: f32) -> Vec<([f32; 2], [f32; 2])> {
    let Some(u) = unit(a, b) else { return Vec::new() };
    let side = dist(a, b);
    let mut n = [-u[1], u[0]];
    let depth = (cursor[0] - a[0]) * n[0] + (cursor[1] - a[1]) * n[1];
    if depth < 0.0 {
        n = [-n[0], -n[1]];
    }
    let rows = ((depth.abs() / spacing).round() as usize).max(1);
    let columns = ((side / spacing).round() as usize).max(1);
    let deep = rows as f32 * spacing;
    let at = |s: f32, d: f32| [a[0] + u[0] * s + n[0] * d, a[1] + u[1] * s + n[1] * d];
    let mut lines = Vec::new();
    for i in 0..=rows {
        let d = i as f32 * spacing;
        lines.push((at(0.0, d), at(side, d)));
    }
    for j in 0..=columns {
        let s = side * j as f32 / columns as f32;
        lines.push((at(s, 0.0), at(s, deep)));
    }
    lines
}

/// Parallèle à la route sous le curseur, du côté du curseur, à `spacing`
/// m d'axe à axe (décalage des points de contrôle de la courbe).
fn parallel_ghost(world: &World, cursor: [f32; 2], spec: RoadSpec, spacing: f32) -> Ghost {
    let roads = world.roads();
    let Some((id, t, _)) = roads.nearest_on_road(point(cursor), Fixed::from_int(spacing as i32 + 40)) else { return Ghost::None };
    let Some(seg) = roads.segment(id) else { return Ghost::None };
    let c = seg.curve;
    let pair = |p: Point| [p.x.to_f32(), p.y.to_f32()];
    let (Some(d0), Some(d1), Some(dt)) = (curve_direction(&c, Fixed::ZERO), curve_direction(&c, Fixed::ONE), curve_direction(&c, t)) else {
        return Ghost::None;
    };
    let foot = pair(c.eval(t));
    let side = if dt[0] * (cursor[1] - foot[1]) - dt[1] * (cursor[0] - foot[0]) >= 0.0 { 1.0 } else { -1.0 };
    let shift = |p: [f32; 2], d: [f32; 2]| [p[0] - d[1] * spacing * side, p[1] + d[0] * spacing * side];
    let (p0, c0, c1, p1) = (shift(pair(c.p0), d0), shift(pair(c.c0), d0), shift(pair(c.c1), d1), shift(pair(c.p1), d1));
    let mut ghost = road_ghost_handles(world, p0, p1, [c0[0] - p0[0], c0[1] - p0[1]], [p1[0] - c1[0], p1[1] - c1[1]], spec);
    if let Ghost::Road { validity, guides, .. } = &mut ghost {
        // Les deux emprises ne se touchent pas.
        if validity.is_ok() && spacing < (seg.spec.reach_m() + spec.reach_m()).to_f32() + 1.0 {
            *validity = Err("tool-error-parallel-too-close");
        }
        guides.push(Guide::Line { a: foot, b: shift(foot, dt) });
    }
    ghost
}

/// Commande de pose : à la hauteur voulue s'il y en a une, sinon la même
/// qu'avant les règles 29.
fn road_command(from: [f32; 2], to: [f32; 2], from_handle: [f32; 2], to_handle: [f32; 2], spec: RoadSpec, elevation: [f32; 2]) -> Command {
    let (from, to, from_handle, to_handle) = (point(from), point(to), point(from_handle), point(to_handle));
    if elevation == [0.0; 2] {
        Command::BuildCurve { from, to, from_handle, to_handle, spec }
    } else {
        Command::BuildRoadAt { from, to, from_handle, to_handle, spec, elevation: elevation.map(|e| Fixed::from_ratio((e * 10.0).round() as i32, 10)) }
    }
}

/// Hauteur d'un bout de route : celle du nœud existant qu'il touche, sinon
/// la hauteur voulue.
fn end_elevation(world: &World, p: [f32; 2], wanted: f32) -> f32 {
    let roads = world.roads();
    roads
        .segments()
        .flat_map(|(_, s)| [s.a, s.b])
        .filter_map(|n| roads.node(n))
        .find(|n| dist([n.pos.x.to_f32(), n.pos.y.to_f32()], p) < 0.5)
        .map_or(wanted, |n| n.elevation.to_f32())
}

/// Pente la plus forte d'une rampe (m/m), comme le profil en long du rendu.
fn max_grade(spec: RoadSpec) -> f32 {
    match spec.class {
        RoadClass::Highway => 0.045,
        RoadClass::Gravel => 0.09,
        _ => 0.06,
    }
}

/// Portée de l'outil de remplacement autour de l'axe d'une route (m).
const REPLACE_CATCH_M: i32 = 12;

/// Route visée par l'outil de remplacement.
fn replace_target(world: &World, cursor: [f32; 2]) -> Option<(SegmentId, RoadSegment)> {
    let roads = world.roads();
    let (id, _, _) = roads.nearest_on_road(point(cursor), Fixed::from_int(REPLACE_CATCH_M))?;
    roads.segment(id).map(|s| (id, *s))
}

/// Fantôme du remplacement : la route visée, tracée avec le nouveau type.
fn replace_ghost(world: &World, cursor: [f32; 2], spec: RoadSpec) -> Ghost {
    let Some((id, seg)) = replace_target(world, cursor) else { return Ghost::None };
    let c = seg.curve;
    let pair = |p: Point| [p.x.to_f32(), p.y.to_f32()];
    let (p0, c0, c1, p1) = (pair(c.p0), pair(c.c0), pair(c.c1), pair(c.p1));
    let mut ghost = road_ghost_handles(world, p0, p1, [c0[0] - p0[0], c0[1] - p0[1]], [p1[0] - c1[0], p1[1] - c1[1]], spec);
    if let Ghost::Road { validity, .. } = &mut ghost {
        let fixed = |class| class == RoadClass::Highway;
        *validity = if !world.road_undo_on() || fixed(seg.spec.class) || fixed(spec.class) || world.roads().is_ring_segment(id) {
            Err("error-road-not-replaceable")
        } else if seg.spec == spec {
            Err("error-road-same-type")
        } else if spec.reach_m() <= seg.spec.reach_m() && *validity == Err("error-service-under-road") {
            // Pas plus large qu'avant : le service était déjà là.
            Ok(())
        } else {
            *validity
        };
    }
    ghost
}

/// Direction pour quitter le bout de route en `p` (continu) : dans l'axe
/// de la route, vers l'extérieur.
fn outward_tangent(world: &World, p: [f32; 2]) -> Option<[f32; 2]> {
    let roads = world.roads();
    roads.segments().find_map(|(_, seg)| {
        let at = |n| roads.node(n).map(|n| [n.pos.x.to_f32(), n.pos.y.to_f32()]);
        if at(seg.a).is_some_and(|q| dist(q, p) < 0.5) {
            curve_direction(&seg.curve, Fixed::ZERO).map(|d| [-d[0], -d[1]])
        } else if at(seg.b).is_some_and(|q| dist(q, p) < 0.5) {
            curve_direction(&seg.curve, Fixed::ONE)
        } else {
            None
        }
    })
}

/// Ajoute au fantôme d'une route les guides de son arrivée et son angle.
fn with_guides(mut ghost: Ghost, end: SnappedEnd, reference: Option<[f32; 2]>, from: [f32; 2]) -> Ghost {
    if let Ghost::Road { guides, angle_deg, to, from_handle, .. } = &mut ghost {
        *guides = end.guides;
        // Direction de départ : la poignée si la route est courbe.
        let start = if *from_handle == [0.0, 0.0] { unit(from, *to) } else { unit([0.0, 0.0], *from_handle) };
        *angle_deg = reference.zip(start).map(|(r, s)| (r[0] * s[0] + r[1] * s[1]).clamp(-1.0, 1.0).acos().to_degrees());
    }
    ghost
}

/// Barrage sous le curseur.
/// Ligne haute tension sous le curseur (à moins de 6 m de son axe).
pub fn line_under(world: &World, p: [f32; 2]) -> Option<u32> {
    world
        .power_lines()
        .iter()
        .map(|l| {
            let (a, b) = (pair(l.from), pair(l.to));
            let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
            let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dz) / (dx * dx + dz * dz).max(1e-3)).clamp(0.0, 1.0);
            (dist(p, [a[0] + dx * t, a[1] + dz * t]), l.id)
        })
        .filter(|(d, _)| *d <= 6.0)
        .min_by(|x, y| x.0.total_cmp(&y.0))
        .map(|(_, id)| id)
}

fn pair(p: sim_core::Point) -> [f32; 2] {
    [p.x.to_f32(), p.y.to_f32()]
}

/// Voie ferrée sous le curseur (hors voies à quai, qui suivent leur gare).
fn rail_under(world: &World, p: [f32; 2]) -> Option<[f32; 2]> {
    let rails = world.rails()?;
    let (seg, t, _) = rails.nearest(point(p), Fixed::from_int(sim_core::rail::TRACK_REACH_M), |s| s.station.is_none())?;
    rails.segment(seg).map(|s| pair(s.curve.eval(t)))
}

/// Voie de métro sous le curseur, souterraine comprise (hors quais, qui
/// suivent leur station).
fn metro_under(world: &World, p: [f32; 2]) -> Option<[f32; 2]> {
    let metro = world.metro()?;
    let (seg, t, _) = metro.nearest(point(p), Fixed::from_int(sim_core::rail::TRACK_REACH_M), |s| s.station.is_none())?;
    metro.segment(seg).map(|s| pair(s.curve.eval(t)))
}

fn dam_under(world: &World, p: [f32; 2]) -> Option<u32> {
    let size = world.config().tile_size_m as f32;
    let tile = world.zoning().grid().tile_at((p[0].max(0.0) / size) as u32, (p[1].max(0.0) / size) as u32)?;
    world.dam_at(tile).map(|d| d.id)
}

fn in_bounds(world: &World, p: [f32; 2]) -> bool {
    let size = world.config().tile_size_m as f32;
    let grid = world.zoning().grid();
    p[0] >= 0.0 && p[1] >= 0.0 && p[0] <= grid.width() as f32 * size && p[1] <= grid.height() as f32 * size
}

/// Sol sous l'eau (mer, fleuve, rivière, lac).
fn under_water(world: &World, p: [f32; 2]) -> bool {
    let size = world.config().tile_size_m as f32;
    world.zoning().grid().tile_at((p[0] / size) as u32, (p[1] / size) as u32).is_some_and(|t| world.terrain().water_level_cm(t).is_some())
}

/// Emprise circulaire constructible : dans la carte, hors de l'eau.
/// Rayon d'axe le plus petit pour un anneau : la demi-largeur de sa
/// chaussée plus un îlot de 3 m (8 m au moins).
#[must_use]
pub fn roundabout_min_radius(spec: RoadSpec) -> f32 {
    (spec.reach_m().to_f32() + 3.0).ceil().max(sim_core::road::ROUNDABOUT_MIN_RADIUS_M as f32)
}

/// Centre d'un rond-point visé : le carrefour proche (à
/// [`ROUNDABOUT_SNAP_M`]), sinon le point de route sous le curseur.
#[must_use]
pub fn roundabout_center(world: &World, cursor: [f32; 2]) -> [f32; 2] {
    let p = point(cursor);
    if world.rules() < sim_core::ROUNDABOUT_RULES {
        return cursor;
    }
    let roads = world.roads();
    if let Some(node) = roads.junction_near(p, Fixed::from_int(ROUNDABOUT_SNAP_M as i32)).and_then(|n| roads.node(n)) {
        return [node.pos.x.to_f32(), node.pos.y.to_f32()];
    }
    if let Some((seg, t, _)) = roads.nearest_on_road(p, Fixed::from_int(6)) {
        if let Some(s) = roads.segment(seg) {
            let q = s.curve.eval(t);
            return [q.x.to_f32(), q.y.to_f32()];
        }
    }
    cursor
}

/// Le rond-point peut-il se poser ? Terrain d'abord, puis (règles 42) le
/// raccordement essayé sur une copie du réseau.
fn roundabout_validity(world: &World, center: [f32; 2], radius: f32, spec: RoadSpec, island: RoundaboutIsland) -> Result<(), &'static str> {
    area_validity(world, center, radius + 6.0)?;
    if world.rules() >= sim_core::ROUNDABOUT_RULES {
        let mut roads = world.roads().clone();
        roads.place_roundabout(point(center), Fixed::from_int(radius.round() as i32), spec, island).map_err(|e| e.message_key())?;
    }
    Ok(())
}

fn area_validity(world: &World, center: [f32; 2], radius: f32) -> Result<(), &'static str> {
    let probes = (0..16).map(|k| {
        let a = k as f32 / 16.0 * std::f32::consts::TAU;
        [center[0] + radius * a.cos(), center[1] + radius * a.sin()]
    });
    let mut all = probes.chain(std::iter::once(center));
    if !all.clone().all(|p| in_bounds(world, p)) {
        return Err("error-out-of-bounds");
    }
    if !all.clone().all(|p| world.owns_point(point(p))) {
        return Err("error-land-not-owned");
    }
    if all.any(|p| under_water(world, p)) {
        return Err("tool-error-water");
    }
    if let Some(error) = under_service(world, &[point(center)], Fixed::from_int(radius as i32)) {
        return Err(error);
    }
    Ok(())
}

/// Refus d'un tracé sur un service : sur sa parcelle, ou seulement sur ses
/// extensions (à démolir au choix).
fn under_service(world: &World, points: &[Point], reach: Fixed) -> Option<&'static str> {
    if !world.service_in_the_way(points, reach) {
        return None;
    }
    Some(if world.extensions_in_the_way(points, reach).is_empty() { "error-service-under-road" } else { EXTENSION_IN_THE_WAY })
}

/// Points d'un tracé de route (cubique de poignées données).
fn road_points(from: [f32; 2], to: [f32; 2], from_handle: [f32; 2], to_handle: [f32; 2]) -> Vec<Point> {
    let (c0, c1) = ([from[0] + from_handle[0], from[1] + from_handle[1]], [to[0] - to_handle[0], to[1] - to_handle[1]]);
    (0..=32)
        .map(|k| {
            let t = k as f32 / 32.0;
            let u = 1.0 - t;
            let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            point([w[0] * from[0] + w[1] * c0[0] + w[2] * c1[0] + w[3] * to[0], w[0] * from[1] + w[1] * c0[1] + w[2] * c1[1] + w[3] * to[1]])
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_core::{SimConfig, Terrain};

    #[test]
    fn paint_tool_strokes_follow_the_drag() {
        let w = world();
        let mut t = ToolController::default();
        t.set_tool(Tool::Paint { surface: Some(Surface::Sand), radius_m: 16 });
        t.press(Some([100.0, 100.0]));
        t.drag(Some([100.0, 100.0]), 1.0);
        t.drag(Some([140.0, 100.0]), 0.1);
        let commands = t.release(&w, Some([140.0, 100.0]));
        let [Command::Paint { stroke }] = commands.as_slice() else { panic!("{commands:?}") };
        assert_eq!((stroke.surface, stroke.points.len()), (Some(Surface::Sand), 11));
        // Sans appui : rien.
        assert!(t.release(&w, Some([140.0, 100.0])).is_empty());
    }

    #[test]
    fn dam_tool_takes_two_clicks_and_says_why_not() {
        let w = world();
        let mut t = ToolController::default();
        t.set_tool(Tool::Dam);
        assert_eq!(t.ghost(&w, Some([100.0, 100.0])), Ghost::None);
        assert!(t.release(&w, Some([100.0, 100.0])).is_empty());
        assert!(matches!(t.ghost(&w, Some([200.0, 100.0])), Ghost::Dam { plan: Err(DamError::NoRiver), .. }));
        assert!(t.release(&w, Some([200.0, 100.0])).is_empty());
        assert_eq!(t.step(), 1);
        assert!(t.cancel());
        assert_eq!(t.step(), 0);
    }

    #[test]
    fn power_line_tool_chains_pylons_and_the_bulldozer_takes_them_down() {
        let mut w = world();
        let mut t = ToolController::default();
        t.set_tool(Tool::PowerLine);
        assert!(t.release(&w, Some([100.0, 100.0])).is_empty());
        assert!(matches!(t.ghost(&w, Some([102.0, 100.0])), Ghost::PowerLine { plan: Err(LineError::Length), .. }));
        let first = t.release(&w, Some([200.0, 100.0]));
        assert!(matches!(first.as_slice(), [Command::BuildPowerLine { .. }]), "{first:?}");
        // Le tracé repart du dernier pylône.
        let Ghost::PowerLine { from, plan: Ok(_), .. } = t.ghost(&w, Some([200.0, 180.0])) else { panic!("pas de suite") };
        assert_eq!(from, [200.0, 100.0]);
        for c in first {
            w.queue(c);
        }
        w.tick();
        assert_eq!(w.power_lines().len(), 1);
        t.set_tool(Tool::Bulldoze);
        assert_eq!(t.ghost(&w, Some([150.0, 103.0])), Ghost::LineTarget { id: 0 });
        t.press(Some([150.0, 103.0]));
        assert_eq!(t.release(&w, Some([150.0, 103.0])), vec![Command::RemovePowerLine { id: 0 }]);
    }

    #[test]
    fn land_tool_buys_next_door_and_roads_stay_home() {
        let mut w = World::new(SimConfig { road_construction: false, ..SimConfig::default() }, 1, Terrain::flat(512, 512));
        w.set_territory(sim_core::Territory::starting(512, 512, 128));
        let mut t = ToolController::default();
        t.set_tool(Tool::Land);
        assert!(matches!(t.ghost(&w, Some([100.0, 100.0])), Ghost::Parcel { price: Err(LandError::AlreadyOwned), .. }));
        assert!(matches!(t.ghost(&w, Some([4_000.0, 4_000.0])), Ghost::Parcel { price: Err(LandError::NotAdjacent), .. }));
        assert_eq!(t.release(&w, Some([4_000.0, 4_000.0])), Vec::new());
        assert_eq!(t.release(&w, Some([2_100.0, 100.0])), [Command::BuyLand { column: 4, row: 0 }]);

        t.set_tool(Tool::Road { spec: RoadSpec::TWO_WAY, mode: RoadMode::Straight });
        t.release(&w, Some([1_900.0, 100.0]));
        let outside = t.ghost(&w, Some([2_150.0, 100.0]));
        assert!(matches!(outside, Ghost::Road { validity: Err("error-land-not-owned"), .. }));
        w.queue(Command::BuyLand { column: 4, row: 0 });
        w.tick();
        assert!(matches!(t.ghost(&w, Some([2_150.0, 100.0])), Ghost::Road { validity: Ok(()), .. }));
    }

    fn world() -> World {
        let config = SimConfig { road_construction: false, building_construction: false, ..SimConfig::default() };
        World::new(config, 1, Terrain::flat(64, 64))
    }

    /// Chaussées séparées nord-sud (x = 500 m, sens de marche à droite) sur
    /// 128 × 128 tuiles ; `twin` : avec la chaussée jumelle.
    fn motorway(twin: bool, bend: bool) -> World {
        let config = SimConfig { road_construction: false, road_prices: false, building_construction: false, ..SimConfig::default() };
        let mut w = World::new(config, 1, Terrain::flat(128, 128));
        let p = |x: f32, y: f32| point([x, y]);
        // Vers le sud (y croissants), à droite : à l'ouest de l'axe.
        let far = if bend { p(420.0, 1010.0) } else { p(489.5, 1010.0) };
        w.queue(Command::BuildRoad { from: p(489.5, 10.0), to: far, spec: RoadSpec::HIGHWAY_ONE_WAY });
        if twin {
            w.queue(Command::BuildRoad { from: p(510.5, 1010.0), to: p(510.5, 10.0), spec: RoadSpec::HIGHWAY_ONE_WAY });
        }
        w.tick();
        w
    }

    #[test]
    fn interchanges_land_on_a_straight_motorway_in_one_gesture() {
        for kind in InterchangeKind::ALL {
            let mut w = motorway(true, false);
            let mut tool = ToolController::default();
            tool.set_tool(Tool::Interchange { kind });
            let Ghost::Interchange { pieces, validity, length_m, .. } = tool.ghost(&w, Some([495.0, 500.0])) else { panic!("échangeur attendu") };
            assert_eq!(validity, Ok(()), "{kind:?}");
            assert!(length_m > 500.0 && !pieces.is_empty());
            // L'avenue croise l'autoroute en son milieu, d'est en ouest.
            let avenue = pieces[0];
            assert_eq!(avenue.spec, RoadSpec::AVENUE);
            assert!((avenue.from.y.to_f32() - 500.0).abs() < 0.1 && (avenue.to.y.to_f32() - 500.0).abs() < 0.1, "{avenue:?}");
            let commands = tool.release(&w, Some([495.0, 500.0]));
            let [Command::BuildRoads { .. }] = commands.as_slice() else { panic!("un seul geste attendu : {commands:?}") };
            let before = w.roads().live_segments();
            for c in commands {
                w.queue(c);
            }
            let report = w.tick();
            assert_eq!(report.rejects().count(), 0, "{kind:?}");
            assert!(w.roads().live_segments() > before + 6);
        }
    }

    #[test]
    fn interchanges_need_two_straight_carriageways() {
        let mut tool = ToolController::default();
        tool.set_tool(Tool::Interchange { kind: InterchangeKind::Diamond });
        let refusal = |w: &World, at: [f32; 2]| match tool.ghost(w, Some(at)) {
            Ghost::Interchange { validity, .. } => validity,
            other => panic!("{other:?}"),
        };
        assert_eq!(refusal(&motorway(true, false), [300.0, 500.0]), Err("tool-error-interchange-no-highway"));
        assert_eq!(refusal(&motorway(false, false), [490.0, 500.0]), Err("tool-error-interchange-one-carriageway"));
        assert_eq!(refusal(&motorway(true, true), [480.0, 250.0]), Err("tool-error-interchange-curve"));
        // Sur un échangeur déjà posé.
        let mut taken = motorway(true, false);
        let mut place = ToolController::default();
        place.set_tool(Tool::Interchange { kind: InterchangeKind::Parclo });
        for c in place.release(&taken, Some([495.0, 500.0])) {
            taken.queue(c);
        }
        taken.tick();
        assert_eq!(refusal(&taken, [495.0, 650.0]), Err("tool-error-interchange-taken"));
        let mut old = motorway(true, false);
        old.set_rules(sim_core::INTERCHANGE_RULES - 1);
        assert_eq!(refusal(&old, [495.0, 500.0]), Err("tool-error-interchange-rules"));
    }

    #[test]
    fn curved_roads_continue_smoothly_with_one_click() {
        let w = world();
        let mut tool = ToolController::default();
        tool.set_tool(Tool::Road { spec: RoadSpec::TWO_WAY, mode: RoadMode::Curved });
        assert!(tool.release(&w, Some([40.0, 40.0])).is_empty());
        assert!(tool.release(&w, Some([120.0, 40.0])).is_empty());
        let first = tool.release(&w, Some([160.0, 120.0]));
        assert_eq!(first.len(), 1);
        // Prolongement : un seul clic, départ dans l'axe de l'arrivée.
        assert_eq!(tool.step(), 2);
        let second = tool.release(&w, Some([160.0, 260.0]));
        let (Command::BuildCurve { to_handle: a, .. }, Command::BuildCurve { from_handle: b, .. }) = (&first[0], &second[0]) else {
            panic!("tronçons courbes attendus");
        };
        let (a, b) = ([a.x.to_f32(), a.y.to_f32()], [b.x.to_f32(), b.y.to_f32()]);
        let cos = (a[0] * b[0] + a[1] * b[1]) / (dist(a, [0.0, 0.0]) * dist(b, [0.0, 0.0]));
        assert!(cos > 0.999, "cassure entre les tronçons ({cos})");
    }

    /// Lot A5c : un tracé qui ne passe que sur une extension est refusé à
    /// part, et le clic garde la route à poser après démolition.
    #[test]
    fn a_road_over_an_extension_offers_to_demolish_it() {
        let config = SimConfig { road_construction: false, building_construction: false, water_required: false, power_required: false, ..SimConfig::default() };
        let mut w = World::new(config, 1, Terrain::flat(64, 64));
        w.queue(Command::BuildRoad { from: point([40.0, 100.0]), to: point([470.0, 100.0]), spec: RoadSpec::TWO_WAY });
        w.queue(Command::BuildService { kind: ServiceKind::Cemetery, at: point([250.0, 140.0]) });
        w.tick();
        let id = w.services()[0].id;
        w.queue(Command::BuildModule { service: id, module: sim_core::ServiceModule::NewSection });
        w.tick();
        let ext = w.services()[0].modules.get(sim_core::ServiceModule::NewSection).and_then(|b| b.plot).expect("extension posée");
        let y = ext.center.y.to_f32();
        let mut tool = ToolController::default();
        tool.set_tool(Tool::Road { spec: RoadSpec::TWO_WAY, mode: RoadMode::Straight });
        tool.free = true;
        assert!(tool.release(&w, Some([150.0, y])).is_empty());
        assert!(matches!(tool.ghost(&w, Some([350.0, y])), Ghost::Road { validity: Err(EXTENSION_IN_THE_WAY), .. }));
        assert!(tool.release(&w, Some([350.0, y])).is_empty());
        let conflict = tool.conflict.take().expect("proposition");
        assert_eq!(conflict.extensions, [(id, sim_core::ServiceModule::NewSection)]);
        // Démolie, l'extension laisse passer la route proposée.
        w.queue(Command::RemoveModule { service: id, module: sim_core::ServiceModule::NewSection });
        w.queue(conflict.command);
        assert_eq!(w.tick().rejects().count(), 0);
        assert_eq!(w.roads().live_segments(), 2);
        // Sur la parcelle d'origine : refus ordinaire, rien à proposer.
        let front = w.services()[0].plot.center.y.to_f32();
        tool.set_tool(Tool::Road { spec: RoadSpec::TWO_WAY, mode: RoadMode::Straight });
        assert!(tool.release(&w, Some([150.0, front])).is_empty());
        assert!(matches!(tool.ghost(&w, Some([350.0, front])), Ghost::Road { validity: Err("error-service-under-road"), .. }));
        tool.release(&w, Some([350.0, front]));
        assert!(tool.conflict.is_none());
    }

    #[test]
    fn straight_roads_take_two_clicks_and_chain() {
        let mut w = world();
        let mut tool = ToolController::default();
        tool.set_tool(Tool::Road { spec: RoadSpec::TWO_WAY, mode: RoadMode::Straight });
        assert!(tool.release(&w, Some([40.0, 40.0])).is_empty());
        assert_eq!(tool.step(), 1);
        // Longueur accrochée par pas de 8 m : 101 m → 104 m.
        let ghost = tool.ghost(&w, Some([141.0, 40.0]));
        assert!(matches!(ghost, Ghost::Road { validity: Ok(()), length_m, .. } if (length_m - 104.0).abs() < 0.5));
        let commands = tool.release(&w, Some([141.0, 40.0]));
        assert_eq!(commands.len(), 1);
        for c in commands {
            w.queue(c);
        }
        w.tick();
        assert_eq!(w.roads().live_segments(), 1);
        // Le tracé continue depuis l'arrivée, accrochée au nœud existant.
        assert_eq!(tool.step(), 1);
        for c in tool.release(&w, Some([144.0, 140.0])) {
            w.queue(c);
        }
        w.tick();
        assert_eq!(w.roads().live_segments(), 2);
        assert!(w.roads().node_count() <= 3, "les deux tronçons partagent le nœud");
    }

    /// Arrivée du fantôme d'une route droite.
    fn ghost_end(tool: &ToolController, w: &World, cursor: [f32; 2]) -> ([f32; 2], Vec<Guide>, Option<f32>) {
        match tool.ghost(w, Some(cursor)) {
            Ghost::Road { to, guides, angle_deg, .. } => (to, guides, angle_deg),
            other => panic!("fantôme de route attendu : {other:?}"),
        }
    }

    #[test]
    fn straight_roads_snap_to_angles_and_lengths() {
        let mut w = world();
        let mut tool = ToolController::default();
        tool.set_tool(Tool::Road { spec: RoadSpec::TWO_WAY, mode: RoadMode::Straight });
        tool.release(&w, Some([100.0, 100.0]));
        // Sans route alentour : angle accroché sur l'axe des x, longueur
        // par pas de 8 m.
        let (to, guides, _) = ghost_end(&tool, &w, [181.0, 102.0]);
        assert!(dist(to, [180.0, 100.0]) < 0.01, "{to:?}");
        assert!(guides.iter().any(|g| matches!(g, Guide::Angle { .. })));
        for c in tool.release(&w, Some([181.0, 102.0])) {
            w.queue(c);
        }
        w.tick();
        // Le suivant part du tronçon posé : 90° à 3° près s'accroche.
        let (to, _, angle) = ghost_end(&tool, &w, [182.0, 157.0]);
        assert!(dist(to, [180.0, 156.0]) < 0.01, "{to:?}");
        assert!((angle.unwrap() - 90.0).abs() < 0.01);
        // 45° aussi ; un angle quelconque reste libre.
        let (to, _, angle) = ghost_end(&tool, &w, [180.0 + 41.0, 100.0 + 42.0]);
        assert!((angle.unwrap() - 45.0).abs() < 0.01, "{to:?}");
        let (_, guides, angle) = ghost_end(&tool, &w, [180.0 + 40.0, 100.0 + 18.0]);
        assert!(!guides.iter().any(|g| matches!(g, Guide::Angle { .. })));
        assert!((angle.unwrap() - 24.2).abs() < 1.0, "{angle:?}");
        // Maj : plus d'accroche du tout.
        tool.free = true;
        let (to, guides, _) = ghost_end(&tool, &w, [182.0, 161.0]);
        assert_eq!(to, [182.0, 161.0]);
        assert!(guides.is_empty());
    }

    #[test]
    fn roads_line_up_with_their_neighbours() {
        let mut w = world();
        // Une rue nord-sud en x = 100.
        w.queue(Command::BuildRoad { from: point([100.0, 40.0]), to: point([100.0, 120.0]), spec: RoadSpec::TWO_WAY });
        w.tick();
        assert_eq!(w.roads().live_segments(), 1);
        let mut tool = ToolController::default();
        tool.set_tool(Tool::Road { spec: RoadSpec::TWO_WAY, mode: RoadMode::Straight });
        tool.snaps.angle = false;
        tool.snaps.length = false;
        tool.release(&w, Some([300.0, 300.0]));
        // Près du prolongement de la rue (x = 100) : le point s'y met.
        let (to, guides, _) = ghost_end(&tool, &w, [102.0, 251.0]);
        assert!((to[0] - 100.0).abs() < 0.01, "{to:?}");
        assert!(matches!(guides.as_slice(), [Guide::Line { .. }]));
        // Perpendiculaire au bout nord (y = 120).
        let (to, _, _) = ghost_end(&tool, &w, [200.0, 122.0]);
        assert!((to[1] - 120.0).abs() < 0.01, "{to:?}");
        // Accroche coupée : rien.
        tool.snaps.align = false;
        assert_eq!(ghost_end(&tool, &w, [102.0, 251.0]).0, [102.0, 251.0]);
    }

    #[test]
    fn the_grid_places_the_start_on_tile_corners() {
        let w = world();
        let mut tool = ToolController::default();
        tool.set_tool(Tool::Road { spec: RoadSpec::TWO_WAY, mode: RoadMode::Straight });
        tool.snaps.grid = true;
        tool.release(&w, Some([101.0, 99.0]));
        assert_eq!(tool.points, vec![[104.0, 96.0]]);
    }

    #[test]
    fn continuous_roads_leave_a_road_end_along_its_axis() {
        let mut w = world();
        w.queue(Command::BuildRoad { from: point([100.0, 100.0]), to: point([200.0, 100.0]), spec: RoadSpec::TWO_WAY });
        w.tick();
        let mut tool = ToolController::default();
        tool.set_tool(Tool::Road { spec: RoadSpec::TWO_WAY, mode: RoadMode::Continuous });
        tool.release(&w, Some([201.0, 101.0]));
        assert_eq!(tool.step(), 2, "un clic suffit déjà pour le premier tronçon");
        let commands = tool.release(&w, Some([300.0, 160.0]));
        let [Command::BuildCurve { from_handle, .. }] = commands.as_slice() else { panic!("un tronçon courbe attendu : {commands:?}") };
        let h = [from_handle.x.to_f32(), from_handle.y.to_f32()];
        assert!(h[0] > 0.0 && h[1].abs() < 1e-3, "départ dans l'axe de la rue : {h:?}");
        // Le suivant prolonge sans cassure.
        assert_eq!(tool.step(), 2);
        // Sans route au départ : un premier tronçon droit.
        tool.set_tool(Tool::Road { spec: RoadSpec::TWO_WAY, mode: RoadMode::Continuous });
        tool.release(&w, Some([100.0, 300.0]));
        assert!(matches!(tool.ghost(&w, Some([180.0, 300.0])), Ghost::Road { from_handle: [0.0, 0.0], .. }));
    }

    #[test]
    fn grids_are_laid_in_three_clicks_with_junctions() {
        let mut w = world();
        let mut tool = ToolController::default();
        tool.set_tool(Tool::Road { spec: RoadSpec::TWO_WAY, mode: RoadMode::Grid });
        tool.spacing_m = 48.0;
        assert!(tool.release(&w, Some([100.0, 100.0])).is_empty());
        assert!(tool.release(&w, Some([196.0, 100.0])).is_empty());
        assert_eq!(tool.step(), 2);
        // 50 m de profondeur : une rangée d'îlots ; 96 m de côté : deux.
        let Ghost::RoadGrid { lines, validity: Ok(()), .. } = tool.ghost(&w, Some([150.0, 150.0])) else { panic!("quadrillage attendu") };
        assert_eq!(lines.len(), 5);
        let commands = tool.release(&w, Some([150.0, 150.0]));
        let [Command::BuildRoadGrid { lines: sent, .. }] = commands.as_slice() else { panic!("un seul geste attendu : {commands:?}") };
        assert_eq!(sent.len(), 5);
        assert_eq!(tool.step(), 0, "le quadrillage est posé, on recommence");
        for c in commands {
            w.queue(c);
        }
        w.tick();
        assert_eq!(w.roads().node_count(), 6, "six carrefours (2 × 3)");
        assert_eq!(w.roads().live_segments(), 7);
        // Trop grand : refusé avec une raison.
        tool.spacing_m = 24.0;
        tool.release(&w, Some([20.0, 20.0]));
        tool.release(&w, Some([500.0, 20.0]));
        assert!(matches!(tool.ghost(&w, Some([20.0, 500.0])), Ghost::RoadGrid { validity: Err("tool-error-grid-too-large"), .. }));
    }

    #[test]
    fn roads_are_raised_at_the_chosen_height() {
        let mut w = world();
        let mut tool = ToolController::default();
        tool.set_tool(Tool::Road { spec: RoadSpec::TWO_WAY, mode: RoadMode::Straight });
        tool.raise(3);
        tool.raise(100);
        assert_eq!(tool.elevation_m, 20.0, "borné");
        tool.raise(-5);
        assert_eq!(tool.elevation_m, 7.5);
        tool.release(&w, Some([40.0, 100.0]));
        let commands = tool.release(&w, Some([300.0, 100.0]));
        let [Command::BuildRoadAt { elevation, .. }] = commands.as_slice() else { panic!("pose en hauteur attendue : {commands:?}") };
        assert_eq!(*elevation, [Fixed::from_ratio(15, 2); 2]);
        for c in commands {
            w.queue(c);
        }
        w.tick();
        // Depuis le bout du viaduc, au sol : la rampe de 7,5 m doit faire
        // 125 m au moins.
        tool.elevation_m = 0.0;
        let Ghost::Road { elevation, validity, .. } = tool.ghost(&w, Some([360.0, 100.0])) else { panic!("route attendue") };
        assert_eq!(elevation, [7.5, 0.0], "le bout posé garde la hauteur du viaduc");
        assert_eq!(validity, Err("tool-error-too-steep"));
        let Ghost::Road { validity, .. } = tool.ghost(&w, Some([440.0, 100.0])) else { panic!("route attendue") };
        assert_eq!(validity, Ok(()));
        // Au sol partout : la commande d'avant.
        tool.set_tool(Tool::Road { spec: RoadSpec::TWO_WAY, mode: RoadMode::Straight });
        tool.release(&w, Some([40.0, 300.0]));
        assert!(matches!(tool.release(&w, Some([300.0, 300.0])).as_slice(), [Command::BuildCurve { .. }]));
    }

    #[test]
    fn roads_are_replaced_in_place() {
        let mut w = world();
        w.queue(Command::BuildRoad { from: point([40.0, 100.0]), to: point([300.0, 100.0]), spec: RoadSpec::TWO_WAY });
        w.tick();
        let mut tool = ToolController::default();
        tool.set_tool(Tool::Road { spec: RoadSpec::AVENUE, mode: RoadMode::Replace });
        assert_eq!(tool.tool.hint_key(0), "tool-hint-replace");
        let ghost = tool.ghost(&w, Some([150.0, 106.0]));
        let Ghost::Road { from, to, validity, .. } = ghost else { panic!("fantôme de la route visée : {ghost:?}") };
        assert_eq!(validity, Ok(()));
        assert!(dist(from, [40.0, 100.0]) < 0.1 && dist(to, [300.0, 100.0]) < 0.1);
        // Loin de toute route : rien.
        assert!(matches!(tool.ghost(&w, Some([150.0, 200.0])), Ghost::None));
        let commands = tool.release(&w, Some([150.0, 106.0]));
        assert!(matches!(commands.as_slice(), [Command::ReplaceRoad { spec: RoadSpec::AVENUE, .. }]));
        for c in commands {
            w.queue(c);
        }
        w.tick();
        // Déjà une avenue ; l'autoroute garde son type.
        assert!(matches!(tool.ghost(&w, Some([150.0, 106.0])), Ghost::Road { validity: Err("error-road-same-type"), .. }));
        tool.set_tool(Tool::Road { spec: RoadSpec::HIGHWAY, mode: RoadMode::Replace });
        assert!(matches!(tool.ghost(&w, Some([150.0, 106.0])), Ghost::Road { validity: Err("error-road-not-replaceable"), .. }));
        // Un parc au bord de la rue : une route plus large le mordrait.
        w.queue(Command::BuildService { kind: ServiceKind::SmallPark, at: point([150.0, 125.0]) });
        w.tick();
        assert_eq!(w.services().len(), 1, "parc posé");
        tool.set_tool(Tool::Road { spec: RoadSpec::TWO_WAY, mode: RoadMode::Replace });
        let narrower = tool.ghost(&w, Some([150.0, 106.0]));
        assert!(matches!(narrower, Ghost::Road { validity: Ok(()), .. }), "{narrower:?}");
    }

    #[test]
    fn parallel_roads_follow_their_model_on_the_cursor_side() {
        let mut w = world();
        w.queue(Command::BuildRoad { from: point([100.0, 100.0]), to: point([300.0, 100.0]), spec: RoadSpec::TWO_WAY });
        w.tick();
        let mut tool = ToolController::default();
        tool.set_tool(Tool::Road { spec: RoadSpec::AVENUE, mode: RoadMode::Parallel });
        tool.spacing_m = 48.0;
        let Ghost::Road { from, to, validity: Ok(()), spec, .. } = tool.ghost(&w, Some([200.0, 130.0])) else { panic!("parallèle attendue") };
        assert!(dist(from, [100.0, 148.0]) < 0.01 && dist(to, [300.0, 148.0]) < 0.01, "{from:?} {to:?}");
        assert_eq!(spec, RoadSpec::AVENUE);
        // De l'autre côté.
        let Ghost::Road { from, .. } = tool.ghost(&w, Some([200.0, 80.0])) else { panic!() };
        assert!((from[1] - 52.0).abs() < 0.01);
        assert_eq!(tool.release(&w, Some([200.0, 130.0])).len(), 1);
        // Trop près : les emprises se toucheraient.
        tool.spacing_m = 8.0;
        assert!(matches!(tool.ghost(&w, Some([200.0, 105.0])), Ghost::Road { validity: Err("tool-error-parallel-too-close"), .. }));
    }

    #[test]
    fn curves_take_three_clicks_and_bend_through_the_control_point() {
        let mut w = world();
        let mut tool = ToolController::default();
        tool.set_tool(Tool::Road { spec: RoadSpec::AVENUE, mode: RoadMode::Curved });
        tool.release(&w, Some([40.0, 40.0]));
        assert!(matches!(tool.ghost(&w, Some([140.0, 40.0])), Ghost::Control { .. }));
        tool.release(&w, Some([140.0, 40.0]));
        let commands = tool.release(&w, Some([140.0, 140.0]));
        assert_eq!(commands.len(), 1);
        w.queue(commands[0].clone());
        w.tick();
        let (_, seg) = w.roads().segments().next().unwrap();
        assert!(!seg.curve.is_straight());
        assert_eq!(seg.spec, RoadSpec::AVENUE);
    }

    #[test]
    fn short_roads_and_water_are_refused_with_a_reason() {
        let w = world();
        let mut tool = ToolController::default();
        tool.set_tool(Tool::Road { spec: RoadSpec::TWO_WAY, mode: RoadMode::Straight });
        tool.release(&w, Some([40.0, 40.0]));
        assert!(matches!(tool.ghost(&w, Some([43.0, 40.0])), Ghost::Road { validity: Err("tool-error-too-short"), .. }));
        assert!(tool.release(&w, Some([43.0, 40.0])).is_empty(), "rien n'est construit");
        assert!(matches!(tool.ghost(&w, Some([-50.0, 40.0])), Ghost::Road { validity: Err("error-out-of-bounds"), .. }));
    }

    #[test]
    fn terrain_stroke_is_previewed_then_applied_as_one_command() {
        let mut world = World::new(SimConfig::default(), 1, Terrain::flat(64, 64));
        let mut c = ToolController::default();
        c.set_tool(Tool::Terrain { kind: BrushKind::Raise, radius_m: 32, strength: 1 });
        // Survol : un passage.
        assert!(matches!(c.ghost(&world, Some([250.0, 250.0])), Ghost::Terrain { ref stroke, .. } if stroke.points.len() == 1));
        assert!(c.release(&world, Some([250.0, 250.0])).is_empty(), "sans appui, rien");
        c.press(Some([200.0, 250.0]));
        c.drag(Some([200.0, 250.0]), 0.35);
        c.drag(Some([300.0, 250.0]), 0.016);
        let Ghost::Terrain { plan, stroke, validity, .. } = c.ghost(&world, Some([300.0, 250.0])) else { panic!() };
        assert_eq!(validity, Ok(()));
        assert!(stroke.points.len() > 12, "insistance et glisser sans trou : {}", stroke.points.len());
        let commands = c.release(&world, Some([300.0, 250.0]));
        assert_eq!(commands, vec![Command::Terraform { stroke }]);
        for command in commands {
            world.queue(command);
        }
        world.tick();
        assert!(plan.changes.iter().all(|h| world.terrain().altitude_cm(h.tile) == Some(h.after)));
        assert!(matches!(c.ghost(&world, Some([300.0, 250.0])), Ghost::Terrain { ref stroke, .. } if stroke.points.len() == 1));
    }

    #[test]
    fn cancelled_terrain_stroke_does_nothing() {
        let world = World::new(SimConfig::default(), 1, Terrain::flat(64, 64));
        let mut c = ToolController::default();
        c.set_tool(Tool::Terrain { kind: BrushKind::Slope, radius_m: 16, strength: 2 });
        c.press(Some([200.0, 200.0]));
        assert!(c.cancel());
        assert!(c.release(&world, Some([260.0, 200.0])).is_empty());
        assert!(matches!(c.tool, Tool::Terrain { .. }), "l'outil reste pris");
    }

    #[test]
    fn zones_are_drawn_corner_by_corner() {
        let mut w = world();
        for y in [32.0, 192.0] {
            w.queue(Command::BuildRoad { from: point([20.0, y]), to: point([400.0, y]), spec: RoadSpec::TWO_WAY });
        }
        w.tick();
        let mut tool = ToolController::default();
        let zone = Tool::Zone { zone: ZoneType::Residential, brush_m: None };
        tool.set_tool(zone);
        for at in [[40.0, 40.0], [120.0, 50.0], [110.0, 120.0], [30.0, 100.0]] {
            tool.press(Some(at));
            assert!(tool.release(&w, Some(at)).is_empty());
        }
        // Le clic droit retire le dernier sommet.
        assert!(tool.cancel());
        assert_eq!(tool.step(), 3);
        assert!(matches!(tool.ghost(&w, Some([44.0, 42.0])), Ghost::Zone { closes: true, plan: Ok(_), .. }));
        let commands = tool.release(&w, Some([44.0, 42.0]));
        let [Command::ZoneShape { shape: ZoneShape::Polygon { corners }, zone: ZoneType::Residential }] = commands.as_slice() else { panic!("{commands:?}") };
        assert_eq!((corners.len(), tool.step()), (3, 0));
        w.queue(commands[0].clone());
        w.tick();
        assert!(w.zoning().count(ZoneType::Residential) > 30);
        // Double-clic : ferme aussi ; côtés croisés : le tracé reste.
        for at in [[200.0, 200.0], [240.0, 200.0], [240.0, 240.0]] {
            tool.release(&w, Some(at));
        }
        assert_eq!(tool.release(&w, Some([240.5, 240.5])).len(), 1);
        for at in [[300.0, 200.0], [340.0, 240.0], [340.0, 200.0], [300.0, 240.0]] {
            tool.release(&w, Some(at));
        }
        assert!(tool.release(&w, Some([300.0, 200.0])).is_empty());
        assert_eq!(tool.step(), 4);
        while tool.cancel() {}
        assert_eq!(tool.tool, Tool::Select);
    }

    #[test]
    fn zone_corners_stick_to_the_kerb() {
        let mut w = world();
        w.queue(Command::BuildRoad { from: point([20.0, 100.0]), to: point([300.0, 100.0]), spec: RoadSpec::TWO_WAY });
        w.tick();
        let edge = RoadSpec::TWO_WAY.reach_m().to_f32();
        let snapped = snap_to_kerb(&w, [150.0, 100.0 + edge + 2.0]);
        assert!(dist(snapped, [150.0, 100.0 + edge]) < 0.1, "{snapped:?}");
        assert_eq!(snap_to_kerb(&w, [150.0, 100.0 + edge + 20.0]), [150.0, 100.0 + edge + 20.0]);
        assert_eq!(snap_to_kerb(&w, [150.0, 100.2]), [150.0, 100.2]);
    }

    #[test]
    fn the_zoning_brush_follows_the_cursor() {
        let mut w = world();
        w.queue(Command::BuildRoad { from: point([20.0, 40.0]), to: point([300.0, 40.0]), spec: RoadSpec::TWO_WAY });
        w.tick();
        let mut tool = ToolController::default();
        tool.set_tool(Tool::Zone { zone: ZoneType::Commercial, brush_m: Some(12) });
        tool.press(Some([60.0, 60.0]));
        tool.drag(Some([100.0, 60.0]), 0.02);
        let commands = tool.release(&w, Some([100.0, 60.0]));
        let [Command::ZoneShape { shape: ZoneShape::Brush { radius_m: 12, points }, .. }] = commands.as_slice() else { panic!("{commands:?}") };
        assert!(points.len() > 10);
        assert!(tool.release(&w, Some([100.0, 60.0])).is_empty(), "sans appui, rien");
    }

    #[test]
    fn bulldozing_removes_the_road_under_the_cursor() {
        let mut w = world();
        let mut tool = ToolController::default();
        // Démolition d'une route par un simple clic dessus.
        w.queue(Command::BuildRoad { from: point([20.0, 100.0]), to: point([200.0, 100.0]), spec: RoadSpec::TWO_WAY });
        w.tick();
        tool.set_tool(Tool::Bulldoze);
        tool.press(Some([100.0, 101.0]));
        let commands = tool.release(&w, Some([100.0, 101.0]));
        assert!(matches!(commands.as_slice(), [Command::BulldozeRoad { .. }]));
    }

    #[test]
    fn a_roundabout_centres_on_a_junction_and_takes_a_free_size() {
        let mut w = world();
        w.queue(Command::BuildRoad { from: point([40.0, 200.0]), to: point([360.0, 200.0]), spec: RoadSpec::TWO_WAY });
        w.queue(Command::BuildRoad { from: point([200.0, 40.0]), to: point([200.0, 360.0]), spec: RoadSpec::TWO_WAY });
        w.tick();
        let mut tool = ToolController::default();
        // Taille proposée : un clic à 9 m du carrefour s'y centre.
        tool.set_tool(Tool::Roundabout { radius_m: Some(14), lanes: 1, island: RoundaboutIsland::Trees });
        let Ghost::Roundabout { center, validity, .. } = tool.ghost(&w, Some([206.0, 207.0])) else { panic!("fantôme") };
        assert_eq!(center, [200.0, 200.0]);
        assert_eq!(validity, Ok(()));
        // Taille libre : centre, puis bord (rayon arrondi au mètre).
        tool.set_tool(Tool::Roundabout { radius_m: None, lanes: 2, island: RoundaboutIsland::Fountain });
        assert!(tool.release(&w, Some([203.0, 196.0])).is_empty());
        assert_eq!(tool.step(), 1);
        let Ghost::Roundabout { center, radius_m, .. } = tool.ghost(&w, Some([200.0, 223.4])) else { panic!("fantôme") };
        assert_eq!((center, radius_m), ([200.0, 200.0], 23.0));
        let commands = tool.release(&w, Some([200.0, 223.4]));
        let [Command::BuildRoundabout { radius_m, spec, island, .. }] = commands.as_slice() else { panic!("{commands:?}") };
        assert_eq!((*radius_m, spec.forward_lanes, *island), (Fixed::from_int(23), 2, RoundaboutIsland::Fountain));
        // Libre, bord trop près du centre pour trois voies : le rayon
        // remonte au minimum (îlot de 3 m).
        tool.set_tool(Tool::Roundabout { radius_m: None, lanes: 3, island: RoundaboutIsland::Lawn });
        tool.release(&w, Some([200.0, 200.0]));
        let Ghost::Roundabout { radius_m, spec, .. } = tool.ghost(&w, Some([200.0, 202.0])) else { panic!("fantôme") };
        assert_eq!(radius_m, roundabout_min_radius(spec));
        assert!(radius_m - spec.reach_m().to_f32() >= 3.0, "{radius_m}");
    }

    #[test]
    fn cancel_unwinds_the_gesture_then_the_tool() {
        let w = world();
        let mut tool = ToolController::default();
        tool.set_tool(Tool::Roundabout { radius_m: Some(ROUNDABOUT_RADII_M[1]), lanes: 2, island: RoundaboutIsland::Lawn });
        assert!(matches!(tool.ghost(&w, Some([200.0, 200.0])), Ghost::Roundabout { validity: Ok(()), .. }));
        assert_eq!(tool.release(&w, Some([200.0, 200.0])).len(), 1);
        tool.set_tool(Tool::Road { spec: RoadSpec::TWO_WAY, mode: RoadMode::Straight });
        tool.release(&w, Some([40.0, 40.0]));
        assert!(tool.cancel());
        assert_eq!(tool.step(), 0);
        assert!(tool.cancel());
        assert_eq!(tool.tool, Tool::Select);
        assert!(!tool.cancel());
    }

    #[test]
    fn services_are_placed_and_bulldozed_by_click() {
        let mut w = world();
        let mut t = ToolController::default();
        t.set_tool(Tool::Service(ServiceKind::Playground));
        let here = Some([200.0, 125.0]);
        assert!(matches!(t.ghost(&w, here), Ghost::Service { .. }));
        w.queue(Command::BuildRoad { from: point([100.0, 100.0]), to: point([300.0, 100.0]), spec: RoadSpec::TWO_WAY });
        w.tick();
        for command in t.release(&w, here) {
            w.queue(command);
        }
        w.tick();
        assert_eq!(w.services().len(), 1);
        t.set_tool(Tool::Bulldoze);
        assert_eq!(t.ghost(&w, here), Ghost::ServiceTarget { id: 0 });
        assert_eq!(t.release(&w, here), vec![Command::RemoveService { id: 0 }]);
    }

    #[test]
    fn rails_are_drawn_click_by_click_and_bulldozed() {
        let mut w = world();
        let mut t = ToolController::default();
        t.set_tool(Tool::Rail { elevated: false });
        assert_eq!(t.tool.hint_key(t.step()), "tool-hint-rail-start");
        assert!(t.release(&w, Some([40.0, 200.0])).is_empty());
        // Trop court : refusé, le départ reste posé.
        assert!(matches!(t.ghost(&w, Some([45.0, 200.0])), Ghost::Rail { plan: Err(RailError::TooShort), .. }));
        let Ghost::Rail { plan: Ok(plan), .. } = t.ghost(&w, Some([300.0, 200.0])) else { panic!("voie refusée") };
        assert!(plan.cost_cents > 0 && !plan.elevated && plan.curve.is_straight());
        let commands = t.release(&w, Some([300.0, 200.0]));
        assert!(matches!(commands.as_slice(), [Command::BuildRail { elevated: false, .. }]), "{commands:?}");
        for command in commands {
            w.queue(command);
        }
        assert!(w.tick().rejects().next().is_none());
        assert_eq!(w.rails().unwrap().segments().count(), 1);
        // Prolongement : un clic, départ dans l'axe (courbe vers le nord).
        assert_eq!(t.step(), 2);
        assert_eq!(t.tool.hint_key(t.step()), "tool-hint-rail-end");
        let Ghost::Rail { from, via, plan: Ok(next), .. } = t.ghost(&w, Some([460.0, 300.0])) else { panic!("prolongement refusé") };
        assert!((from[0] - 300.0).abs() < 0.5 && (via[1] - 200.0).abs() < 0.5, "{from:?} {via:?}");
        assert!(!next.curve.is_straight());
        // Démolition : clic sur la voie.
        t.set_tool(Tool::Bulldoze);
        t.press(Some([150.0, 202.0]));
        let commands = t.release(&w, Some([150.0, 202.0]));
        assert!(matches!(commands.as_slice(), [Command::RemoveRail { .. }]), "{commands:?}");
    }

    #[test]
    fn metro_tracks_are_drawn_at_their_level_and_bulldozed() {
        let mut w = world();
        let mut t = ToolController::default();
        t.set_tool(Tool::Metro { level: TrackLevel::Underground });
        assert_eq!(t.tool.hint_key(t.step()), "tool-hint-metro-start");
        assert!(t.release(&w, Some([40.0, 200.0])).is_empty());
        let g = t.ghost(&w, Some([140.0, 200.0]));
        let Ghost::Rail { plan: Ok(plan), .. } = g else { panic!("tunnel refusé : {g:?}") };
        assert_eq!(plan.level, TrackLevel::Underground);
        let commands = t.release(&w, Some([140.0, 200.0]));
        assert!(matches!(commands.as_slice(), [Command::BuildMetro { level: TrackLevel::Underground, .. }]), "{commands:?}");
        for command in commands {
            w.queue(command);
        }
        assert!(w.tick().rejects().next().is_none());
        assert_eq!(w.metro().unwrap().segments().count(), 1);
        assert_eq!(t.tool.hint_key(t.step()), "tool-hint-metro-end");
        // Rampe : la suite en surface part du bout du tunnel.
        t.set_tool(Tool::Metro { level: TrackLevel::Ground });
        t.release(&w, Some([140.0, 200.0]));
        let Ghost::Rail { from, plan: Ok(_), .. } = t.ghost(&w, Some([300.0, 200.0])) else { panic!("rampe refusée") };
        assert!((from[0] - 140.0).abs() < 0.5);
        t.set_tool(Tool::Bulldoze);
        t.press(Some([100.0, 202.0]));
        let commands = t.release(&w, Some([100.0, 202.0]));
        assert!(matches!(commands.as_slice(), [Command::RemoveMetro { .. }]), "{commands:?}");
    }

    #[test]
    fn tram_tracks_toggle_by_click_and_tram_stops_need_them() {
        let mut w = world();
        w.queue(Command::BuildRoad { from: point([100.0, 100.0]), to: point([500.0, 100.0]), spec: RoadSpec::TWO_WAY });
        w.tick();
        let mut t = ToolController::default();
        let here = Some([300.0, 108.0]);
        t.set_tool(Tool::TramStop);
        assert!(matches!(t.ghost(&w, here), Ghost::TramStop { plan: Err(TransitError::NoTracks) }));
        t.set_tool(Tool::TramTracks);
        assert!(matches!(t.ghost(&w, Some([300.0, 400.0])), Ghost::TramTracks { segment: None, .. }));
        let Ghost::TramTracks { segment: Some(_), remove: false, plan: Ok(cost) } = t.ghost(&w, here) else { panic!("rue non visée") };
        assert!(cost > 0);
        let at = point([300.0, 108.0]);
        assert_eq!(t.release(&w, here), vec![Command::LayTramTracks { at, on: true }]);
        w.queue(Command::LayTramTracks { at, on: true });
        w.tick();
        // Sur des rails : l'outil les retire.
        assert!(matches!(t.ghost(&w, here), Ghost::TramTracks { remove: true, plan: Ok(0), .. }));
        assert_eq!(t.release(&w, here), vec![Command::LayTramTracks { at, on: false }]);
        t.set_tool(Tool::TramStop);
        assert!(matches!(t.ghost(&w, here), Ghost::TramStop { plan: Ok(_) }));
        let commands = t.release(&w, here);
        assert!(matches!(commands[..], [Command::BuildTramStop { .. }]));
        for command in commands {
            w.queue(command);
        }
        w.queue(Command::BuildBusStop { at: point([300.0, 92.0]) });
        w.tick();
        let ids: Vec<u32> = w.transit().unwrap().stops().iter().map(|s| s.id).collect();
        // L'outil de ligne commencé sur l'arrêt de tram ignore l'arrêt de bus.
        t.set_tool(Tool::BusLine);
        let tram_at = w.transit().unwrap().place(0).map(|p| [p.curb.x.to_f32(), p.curb.y.to_f32()]);
        let bus_at = w.transit().unwrap().place(1).map(|p| [p.curb.x.to_f32(), p.curb.y.to_f32()]);
        assert!(matches!(t.ghost(&w, tram_at), Ghost::BusLine { hover: Some(id), .. } if id == ids[0]));
        let _ = t.release(&w, tram_at);
        assert!(matches!(t.ghost(&w, bus_at), Ghost::BusLine { hover: None, .. }));
    }

    #[test]
    fn ferry_piers_need_deep_water() {
        let w = world();
        let mut t = ToolController::default();
        t.set_tool(Tool::FerryPier);
        assert_eq!(Tool::FerryPier.hint_key(0), "tool-hint-ferry-pier");
        // Sans eau : refusé, aucun ordre.
        assert!(matches!(t.ghost(&w, Some([300.0, 300.0])), Ghost::FerryPier { plan: Err(_) }));
        assert!(t.release(&w, Some([300.0, 300.0])).is_empty());
    }

    #[test]
    fn taxi_stands_are_placed_by_click_and_skipped_by_the_line_tool() {
        let mut w = world();
        w.queue(Command::BuildRoad { from: point([100.0, 100.0]), to: point([500.0, 100.0]), spec: RoadSpec::TWO_WAY });
        w.tick();
        let mut t = ToolController::default();
        t.set_tool(Tool::TaxiStand);
        let here = Some([300.0, 108.0]);
        assert!(matches!(t.ghost(&w, here), Ghost::TaxiStand { plan: Ok(_) }));
        assert!(matches!(t.ghost(&w, Some([300.0, 400.0])), Ghost::TaxiStand { plan: Err(_) }));
        let commands = t.release(&w, here);
        assert!(matches!(commands[..], [Command::BuildTaxiStand { .. }]));
        for command in commands {
            w.queue(command);
        }
        w.tick();
        let stand = w.transit().unwrap().stops()[0].id;
        // L'outil des lignes ne voit pas la station ; le bulldozer, si.
        t.set_tool(Tool::BusLine);
        assert!(matches!(t.ghost(&w, here), Ghost::BusLine { hover: None, .. }));
        t.set_tool(Tool::Bulldoze);
        assert_eq!(t.ghost(&w, here), Ghost::StopTarget { id: stand });
    }
}

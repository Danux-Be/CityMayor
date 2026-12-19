//! Commandes : **seule** porte d'entrée des mutations du monde.
//!
//! # Pourquoi une file de commandes et pas des appels directs ?
//! 1. **Déterminisme** : les commandes sont appliquées en FIFO en début de
//!    tick. L'ordre UI → simulation est donc indépendant du framerate.
//! 2. **Replay / multijoueur** : `(seed, [Command])` suffit à reconstruire
//!    n'importe quelle ville. C'est aussi la base d'un système de sauvegarde
//!    incrémental et de tests de non-régression ("scénario + 10 000 ticks").
//! 3. **Outils de construction** : l'UI peut appeler `validate` sur une copie
//!    légère pour dessiner un ghost, sans muter la ville.
//!
//! Une commande refusée **ne modifie rien** et remonte un
//! [`crate::world::SimEvent::CommandRejected`] : l'UI affiche l'erreur, le joueur
//! comprend immédiatement pourquoi c'est rouge.

use crate::dam::DamError;
use crate::fixed::Fixed;
use crate::ids::{SegmentId, TileId};
use crate::road::{Point, RoadError, RoadSpec};
use crate::service::{ServiceError, ServiceKind};
use crate::terraform::{TerraformError, TerrainStroke};
use crate::territory::LandError;
use crate::transmission::LineError;
use crate::zoning::ZoneType;

/// Une route courbe d'un geste à plusieurs routes ([`Command::BuildRoads`]) :
/// mêmes champs que [`Command::BuildCurve`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoadPiece {
    pub from: Point,
    pub to: Point,
    pub from_handle: Point,
    pub to_handle: Point,
    pub spec: RoadSpec,
}

/// Rectangle inclusif de tuiles, normalisé à la construction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub min_x: u32,
    pub min_y: u32,
    pub max_x: u32,
    pub max_y: u32,
}

impl Rect {
    #[must_use]
    pub const fn new(ax: u32, ay: u32, bx: u32, by: u32) -> Self {
        Self {
            min_x: if ax < bx { ax } else { bx },
            min_y: if ay < by { ay } else { by },
            max_x: if ax > bx { ax } else { bx },
            max_y: if ay > by { ay } else { by },
        }
    }

    #[must_use]
    pub const fn single(x: u32, y: u32) -> Self {
        Self { min_x: x, min_y: y, max_x: x, max_y: y }
    }

    /// Tuiles du rectangle, **découpées** aux bornes de la carte.
    ///
    /// Le découpage (plutôt que le rejet) est un choix d'ergonomie : un
    /// balayage de zonage qui déborde de la carte doit zoner ce qui est valide,
    /// pas échouer entièrement.
    pub fn tiles(self, width: u32, height: u32) -> impl Iterator<Item = TileId> {
        let (x0, x1) = if width == 0 { (1, 0) } else { (self.min_x, self.max_x.min(width - 1)) };
        let (y0, y1) = if height == 0 { (1, 0) } else { (self.min_y.min(height - 1), self.max_y.min(height - 1)) };
        (y0..=y1).flat_map(move |y| (x0..=x1).map(move |x| TileId::new(y * width + x)))
    }

    #[must_use]
    pub fn tile_count(self, width: u32, height: u32) -> u32 {
        self.tiles(width, height).count() as u32
    }
}

/// Mutation demandée par le joueur (ou par un scénario de test).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Peint une zone. N'affecte pas les tuiles déjà bâties (dézonifier ou
    /// changer une zone sous un bâtiment impose de le démolir d'abord).
    ZoneRect { rect: Rect, zone: ZoneType },
    /// Zone une forme libre (polygone ou trait de pinceau), à 2 m près.
    /// Annulable ; n'affecte pas les tuiles bâties.
    ZoneShape { shape: crate::zone_shape::ZoneShape, zone: ZoneType },
    /// Démolit les bâtiments du rectangle et remet les tuiles en "non zoné".
    BulldozeRect { rect: Rect },
    /// Construit une route droite entre deux points (mètres, coordonnées
    /// monde). Les extrémités sont *snappées* sur un nœud existant si elles
    /// sont à moins de `road_snap_radius_m`.
    BuildRoad { from: Point, to: Point, spec: RoadSpec },
    /// Construit une route courbe : les poignées sont les tangentes sortantes
    /// des extrémités (équivalent à tirer les poignées dans l'outil de
    /// construction). Des poignées nulles produisent une droite, donc l'UI n'a
    /// qu'un seul chemin de code pour les deux cas.
    BuildCurve { from: Point, to: Point, from_handle: Point, to_handle: Point, spec: RoadSpec },
    /// Comme `BuildCurve`, à la hauteur voulue aux deux bouts (m au-dessus
    /// du sol, négative dessous ; règles 29). Un bout posé sur un nœud
    /// existant garde la hauteur de ce nœud.
    BuildRoadAt { from: Point, to: Point, from_handle: Point, to_handle: Point, spec: RoadSpec, elevation: [Fixed; 2] },
    /// Pose un rond-point de rayon `radius_m` (axe de l'anneau) centré sur
    /// `center`. Les rues qui y aboutissent se raccordent à ses 8 nœuds
    /// (aux points cardinaux et diagonaux) par l'accroche habituelle.
    /// Rond-point ; l'îlot ne compte qu'à partir des règles 42.
    BuildRoundabout { center: Point, radius_m: Fixed, spec: RoadSpec, island: crate::road::RoundaboutIsland },
    /// Démolit un segment de route. Un arc de rond-point emporte tout
    /// l'anneau (un rond-point ouvert n'a pas de sens).
    BulldozeRoad { segment: SegmentId },
    /// Change le type d'un segment ; le tracé, les carrefours et les
    /// bâtiments qui tiennent encore restent (règles 28).
    ReplaceRoad { segment: SegmentId, spec: RoadSpec },
    /// Pose un quadrillage : des rues droites, un seul geste à annuler
    /// (règles 28 ; avant, chaque rue reste posée sans annulation).
    BuildRoadGrid { lines: Vec<(Point, Point)>, spec: RoadSpec },
    /// Pose plusieurs routes courbes en un seul geste, dans l'ordre :
    /// un échangeur (avenue puis bretelles), annulé d'un seul Ctrl+Z
    /// (règles 30).
    BuildRoads { pieces: Vec<RoadPiece> },
    /// Taux d'imposition (%) des habitants et des entreprises, bornés à
    /// `economy::MAX_TAX_PERCENT`.
    SetTaxes { residential_percent: u8, business_percent: u8 },
    /// Terrassement : un geste de pinceau complet.
    Terraform { stroke: TerrainStroke },
    /// Peint le sol (ou le rend naturel).
    Paint { stroke: crate::paint::PaintStroke },
    /// Achète une parcelle voisine du territoire.
    BuyLand { column: u32, row: u32 },
    /// Barrage en travers d'une rivière, d'une rive à l'autre.
    BuildDam { from: Point, to: Point },
    /// Démolit un barrage : la rivière reprend son lit.
    RemoveDam { id: u32 },
    /// Pose un service au bord de la route la plus proche du point.
    BuildService { kind: ServiceKind, at: Point },
    /// Démolit un service.
    RemoveService { id: u32 },
    /// Construit un module sur un service (règles 38 et plus).
    BuildModule { service: u32, module: crate::module::ServiceModule },
    /// Démolit un module : une part du prix est rendue selon son âge.
    RemoveModule { service: u32, module: crate::module::ServiceModule },
    /// Ligne haute tension droite entre deux pylônes.
    BuildPowerLine { from: Point, to: Point },
    /// Démolit une ligne haute tension.
    RemovePowerLine { id: u32 },
    /// Annule le dernier geste annulable (voir [`crate::history`]).
    Undo,
    /// Active ou coupe les chantiers routiers pour les routes tracées
    /// ensuite (scénarios : réseau initial livré ouvert, puis chantiers).
    SetRoadConstruction { enabled: bool },
    /// Routes payantes (règles 36) ; coupé pendant la pose de la carte.
    SetRoadPrices { enabled: bool },
    /// Active les paliers (règles 13 et plus) : la ville telle qu'elle est
    /// part de la fondation, et les routes, services et outils se débloquent
    /// palier après palier.
    SetProgression { enabled: bool },
    /// Achète un nœud de l'arbre de développement (règles 14 et plus).
    DevelopService { kind: ServiceKind },
    /// Achète une amélioration de l'arbre (règles 15 et plus).
    DevelopUpgrade { upgrade: crate::progression::Upgrade },
    /// Pose un arrêt de bus au bord de la rue la plus proche, du côté du
    /// point (règles 15 et plus).
    BuildBusStop { at: Point },
    /// Retire un arrêt de bus (et des lignes qui le desservent).
    RemoveBusStop { id: u32 },
    /// Ouvre une ligne de bus sur ces arrêts, parcourus dans l'ordre puis
    /// retour au premier.
    CreateLine { stops: Vec<u32> },
    /// Règle une ligne : couleur, bus demandés, prix du billet, bus
    /// articulés.
    SetLine { id: u32, color: u8, buses: u8, fare_cents: u16, articulated: bool },
    /// Supprime une ligne de bus.
    RemoveLine { id: u32 },
    /// Pose une station de taxis au bord de la rue la plus proche (règles
    /// 16 et plus) ; elle se retire comme un arrêt (`RemoveBusStop`).
    BuildTaxiStand { at: Point },
    /// Prix d'une course de taxi au km (centimes).
    SetTaxiFare { km_cents: u16 },
    /// Cars d'une gare routière (identifiant du service) : départs par
    /// heure (0 : aucun), prix du billet.
    SetCoaches { station: u32, departures: u8, fare_cents: u16 },
    /// Pose (`on`) ou retire les rails de tram de la rue, de l'avenue ou du
    /// boulevard la plus proche de `at` (règles 17 et plus).
    LayTramTracks { at: Point, on: bool },
    /// Pose un arrêt de tram au bord de la route à rails la plus proche
    /// (règles 17 et plus) ; il se retire comme un arrêt (`RemoveBusStop`).
    BuildTramStop { at: Point },
    /// Pose une double voie ferrée de `from` à `to`, courbée vers `via`
    /// (au milieu : droite), au sol ou en viaduc (règles 18 et plus).
    BuildRail { from: Point, via: Point, to: Point, elevated: bool },
    /// Retire le tronçon de voie le plus proche de `at` (règles 18 et plus).
    RemoveRail { at: Point },
    /// Trains de l'extérieur d'une gare de train (identifiant du service) :
    /// départs par heure (0 : aucun), prix du billet.
    SetTrains { station: u32, departures: u8, fare_cents: u16 },
    /// Pose une double voie de métro de `from` à `to`, courbée vers `via`,
    /// en tunnel, au sol ou en viaduc (règles 19 et plus). Un bout posé sur
    /// une voie d'un autre niveau la rejoint par une rampe.
    BuildMetro { from: Point, via: Point, to: Point, level: crate::rail::TrackLevel },
    /// Retire le tronçon de métro le plus proche de `at` (règles 19 et plus).
    RemoveMetro { at: Point },
    /// Pose un embarcadère sur l'eau navigable la plus proche de `at`
    /// (règles 20 et plus) ; il se retire comme un arrêt (`RemoveBusStop`).
    BuildFerryPier { at: Point },
    /// Navires d'un port de voyageurs (identifiant du service) vers
    /// l'extérieur : départs par heure (0 : aucun), prix du billet.
    SetShips { port: u32, departures: u8, fare_cents: u16 },
    /// Vols d'un aéroport (identifiant du service) vers l'extérieur (règles
    /// 21 et plus) : départs par heure (0 : aucun), prix du billet.
    SetFlights { airport: u32, departures: u8, fare_cents: u16 },
    /// Voyages par jour d'un terminal de fret (identifiant du service ;
    /// règles 22 et plus ; 0 : aucun).
    SetFreight { terminal: u32, trips: u8 },
    /// Règle le carrefour le plus proche de `at` (règles 34) : régime et
    /// passages piétons.
    SetJunction { at: Point, setting: crate::road::JunctionSetting },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandError {
    /// Point ou rectangle hors des limites de la carte.
    OutOfBounds,
    /// Le graphe routier a refusé la création (doublon, boucle, spec invalide…).
    Road(RoadError),
    /// Terrassement ou annulation refusés.
    Terraform(TerraformError),
    /// Hors du territoire de la ville.
    NotOwned,
    /// Achat de parcelle refusé.
    Land(LandError),
    /// Barrage refusé.
    Dam(DamError),
    /// Service refusé, ou route refusée parce qu'elle en couvrirait un.
    Service(ServiceError),
    /// Ligne haute tension refusée.
    PowerLine(LineError),
    /// Pas encore débloqué : il faut atteindre ce palier.
    Locked { milestone: u8 },
    /// Service à acheter d'abord dans l'arbre de développement.
    Undeveloped { kind: ServiceKind },
    /// Nœud de l'arbre refusé.
    Tree(crate::progression::TreeError),
    /// Arrêt ou ligne de bus refusés.
    Transit(crate::transit::TransitError),
    /// Voie ferrée refusée.
    Rail(crate::rail::RailError),
    /// Voie de métro refusée.
    Metro(crate::rail::RailError),
    /// Forme de zone refusée.
    Zone(crate::zone_shape::ZoneError),
    /// Module de service refusé.
    Module(crate::module::ModuleError),
}

impl CommandError {
    /// Clé du message affiché au joueur (fichiers de langue). `Display` reste
    /// un texte de diagnostic pour les journaux, jamais montré en jeu.
    #[must_use]
    pub const fn message_key(&self) -> &'static str {
        match self {
            CommandError::OutOfBounds => "error-out-of-bounds",
            CommandError::Road(inner) => inner.message_key(),
            CommandError::Terraform(inner) => inner.message_key(),
            CommandError::NotOwned => "error-land-not-owned",
            CommandError::Land(inner) => inner.message_key(),
            CommandError::Dam(inner) => inner.message_key(),
            CommandError::Service(inner) => inner.message_key(),
            CommandError::PowerLine(inner) => inner.message_key(),
            CommandError::Locked { .. } => "error-locked",
            CommandError::Undeveloped { .. } => "error-undeveloped",
            CommandError::Tree(inner) => inner.message_key(),
            CommandError::Transit(inner) => inner.message_key(),
            CommandError::Rail(inner) => inner.message_key(),
            CommandError::Metro(inner) => inner.metro_message_key(),
            CommandError::Zone(inner) => inner.message_key(),
            CommandError::Module(inner) => inner.message_key(),
        }
    }
}

impl core::fmt::Display for CommandError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            CommandError::OutOfBounds => write!(f, "hors des limites de la carte"),
            CommandError::Road(inner) => write!(f, "route refusée : {inner}"),
            CommandError::NotOwned => write!(f, "hors du territoire"),
            CommandError::Land(inner) => write!(f, "achat refusé : {inner:?}"),
            CommandError::Dam(inner) => write!(f, "barrage refusé : {inner:?}"),
            CommandError::Service(inner) => write!(f, "service refusé : {inner:?}"),
            CommandError::PowerLine(inner) => write!(f, "ligne refusée : {inner}"),
            CommandError::Terraform(inner) => write!(f, "terrassement refusé : {inner:?}"),
            CommandError::Locked { milestone } => write!(f, "verrouillé jusqu'au palier {milestone}"),
            CommandError::Undeveloped { kind } => write!(f, "{kind:?} à acheter dans l'arbre"),
            CommandError::Tree(inner) => write!(f, "arbre : {inner:?}"),
            CommandError::Transit(inner) => write!(f, "transports : {inner:?}"),
            CommandError::Rail(inner) => write!(f, "voie ferrée : {inner:?}"),
            CommandError::Metro(inner) => write!(f, "métro : {inner:?}"),
            CommandError::Zone(inner) => write!(f, "zonage refusé : {inner:?}"),
            CommandError::Module(inner) => write!(f, "module refusé : {inner:?}"),
        }
    }
}

impl std::error::Error for CommandError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_normalizes_corners() {
        assert_eq!(Rect::new(8, 9, 2, 3), Rect::new(2, 3, 8, 9));
    }

    #[test]
    fn rect_tiles_are_clipped_to_map() {
        let r = Rect::new(0, 0, 100, 100);
        let tiles: Vec<_> = r.tiles(4, 4).collect();
        assert_eq!(tiles.len(), 16);
        assert_eq!(r.tile_count(4, 4), 16);
    }

    #[test]
    fn rect_fully_outside_is_empty() {
        let r = Rect::new(10, 10, 12, 12);
        assert_eq!(r.tiles(4, 4).count(), 0);
    }

    #[test]
    fn zero_sized_map_yields_no_tiles() {
        assert_eq!(Rect::new(0, 0, 3, 3).tiles(0, 0).count(), 0);
    }
}

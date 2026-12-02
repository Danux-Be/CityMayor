//! Génération procédurale du monde : **une** fonction d'altitude continue,
//! définie sur un plan infini, dont la carte jouable n'est qu'une fenêtre.
//!
//! # Pourquoi une fonction continue plutôt qu'une heightmap bornée
//! La zone jouable (`Terrain`) est un échantillonnage de cette fonction aux
//! centres de tuiles. Le rendu échantillonne **la même fonction** au-delà des
//! limites pour dessiner le décor jusqu'à l'horizon : la jonction entre la
//! ville et le paysage est donc invisible par construction (pas de couture,
//! pas de mur), comme dans *Cities: Skylines*.
//!
//! # Déterminisme
//! 100 % entier (`i64`, coordonnées en centimètres, bruit en Q16). Aucune
//! fonction transcendante, aucun flottant : deux machines génèrent exactement
//! le même relief, donc la même constructibilité. Le rendu convertit en `f32`
//! à sa frontière, jamais l'inverse.
//!
//! # Composition du relief
//! ```text
//! plaine + collines (fBm)              atténuées dans la zone jouable
//!        + montagnes (fBm « ridged »)  masquées par la distance à la zone jouable
//!        − lacs (bassins de basse fréquence, seulement en plaine)
//!        − fleuve (vallée creusée le long d'une ligne méandreuse)
//!        → érosion et affluents autour de la zone jouable ([`crate::relief`])
//! ```
//! La mer et le fleuve sont à `WATER_LEVEL_CM` (rivières en pente : [`crate::water`]) : tout point creusé sous ce
//! niveau est de l'eau, ce que `Terrain::is_buildable` sait déjà refuser.

use crate::climate::ClimateParams;
use crate::resources::ResourceParams;
use crate::relief::{ErosionParams, Relief};
use crate::terrain::{Terrain, TerrainError, WATER_LEVEL_CM};

/// Unité Q16.
pub(crate) const ONE: i64 = 1 << 16;

/// Paramètres du fleuve (mètres, sauf mention).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RiverParams {
    /// Demi-largeur du lit en eau.
    pub half_width_m: i64,
    /// Largeur de la berge (du bord de l'eau au haut de la berge).
    pub bank_m: i64,
    /// Largeur de la vallée qui raccorde la berge au relief naturel.
    pub valley_m: i64,
    /// Profondeur du lit sous le niveau de l'eau (cm).
    pub depth_cm: i64,
    /// Amplitude latérale des méandres.
    pub meander_amplitude_m: i64,
    /// Longueur d'onde des méandres.
    pub meander_wavelength_m: i64,
}

impl Default for RiverParams {
    fn default() -> Self {
        Self {
            half_width_m: 42,
            bank_m: 26,
            valley_m: 300,
            depth_cm: 450,
            meander_amplitude_m: 900,
            meander_wavelength_m: 3_400,
        }
    }
}

/// Paramètres de génération. Toutes les longueurs en mètres, altitudes en cm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorldGenParams {
    pub seed: u64,
    /// Altitude de base de la plaine.
    pub plain_altitude_cm: i64,
    /// Amplitude des collines **dans** la zone jouable (reste constructible).
    pub play_hill_amplitude_cm: i64,
    /// Amplitude des collines hors de la zone jouable.
    pub hill_amplitude_cm: i64,
    pub hill_wavelength_m: i64,
    /// Altitude maximale ajoutée par les montagnes.
    pub mountain_amplitude_cm: i64,
    pub mountain_wavelength_m: i64,
    /// Distance au bord de la zone jouable où les montagnes commencent…
    pub mountain_start_m: i64,
    /// … et où elles atteignent leur pleine amplitude.
    pub mountain_full_m: i64,
    pub lake_wavelength_m: i64,
    /// Seuil (Q16, `0..65536`) du bruit de lac au-delà duquel on creuse.
    pub lake_threshold_q16: i64,
    pub lake_depth_cm: i64,
    pub river: Option<RiverParams>,
    /// Érosion et affluents ([`crate::relief`]) ; `None` : la formule seule,
    /// telle qu'au premier jour (démo et sauvegardes existantes).
    pub erosion: Option<ErosionParams>,
    pub sea: Option<SeaParams>,
    /// Bordure (m) au nord, au sud et à l'est de la carte où le relief du
    /// décor commence déjà ; l'ouest, d'où vient l'autoroute, reste plat.
    pub rim_m: i64,
    /// Saisons et neige ; `None` : été perpétuel (cartes d'origine).
    pub climate: Option<ClimateParams>,
    /// Ressources naturelles ; `None` : aucune (cartes d'origine).
    pub resources: Option<ResourceParams>,
}

/// Mer : ce qui sépare la terre du large.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeaKind {
    /// Un littoral d'un seul côté (jamais l'ouest, d'où vient l'autoroute).
    Coast,
    /// Des îles : une grande au centre, un îlot à l'ouest, d'autres au large.
    Islands,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeaParams {
    pub kind: SeaKind,
    /// Recul du rivage vers le large (cm) : plus de terre.
    pub retreat_cm: i64,
}

/// Type de carte d'une nouvelle partie.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MapType {
    Plain,
    #[default]
    Valley,
    Coast,
    Archipelago,
    Mountain,
}

impl MapType {
    pub const ALL: [Self; 5] = [Self::Plain, Self::Valley, Self::Coast, Self::Archipelago, Self::Mountain];

    /// Nom stable (sauvegardes).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Valley => "valley",
            Self::Coast => "coast",
            Self::Archipelago => "archipelago",
            Self::Mountain => "mountain",
        }
    }

    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.name() == name)
    }

    /// Clés du nom et de la description (fichiers de langue).
    #[must_use]
    pub const fn message_keys(self) -> [&'static str; 2] {
        match self {
            Self::Plain => ["map-plain", "map-plain-detail"],
            Self::Valley => ["map-valley", "map-valley-detail"],
            Self::Coast => ["map-coast", "map-coast-detail"],
            Self::Archipelago => ["map-archipelago", "map-archipelago-detail"],
            Self::Mountain => ["map-mountain", "map-mountain-detail"],
        }
    }
}

impl WorldGenParams {
    /// Paramètres d'un type de carte. **Figés** : une sauvegarde ne contient
    /// que le type et la graine, son journal se rejoue sur ce relief.
    #[must_use]
    pub fn map(map: MapType, seed: u64) -> Self {
        let valley = Self::valley(seed);
        let erosion = |min_buildable_percent| Some(ErosionParams { min_buildable_percent, ..ErosionParams::default() });
        match map {
            MapType::Valley => valley,
            MapType::Plain => Self {
                plain_altitude_cm: 500,
                play_hill_amplitude_cm: 1_700,
                hill_amplitude_cm: 3_000,
                hill_wavelength_m: 1_500,
                mountain_amplitude_cm: 60_000,
                mountain_start_m: 5_000,
                mountain_full_m: 12_000,
                lake_threshold_q16: 44_500,
                erosion: erosion(75),
                ..valley
            },
            MapType::Coast => Self { erosion: erosion(50), sea: Some(SeaParams { kind: SeaKind::Coast, retreat_cm: 0 }), ..valley },
            MapType::Archipelago => Self {
                plain_altitude_cm: 400,
                play_hill_amplitude_cm: 3_200,
                hill_amplitude_cm: 4_500,
                mountain_amplitude_cm: 24_000,
                mountain_start_m: 1_500,
                lake_threshold_q16: 50_000,
                river: None,
                erosion: erosion(35),
                sea: Some(SeaParams { kind: SeaKind::Islands, retreat_cm: 0 }),
                ..valley
            },
            MapType::Mountain => Self {
                plain_altitude_cm: 600,
                play_hill_amplitude_cm: 9_000,
                hill_amplitude_cm: 14_000,
                mountain_start_m: 150,
                mountain_full_m: 3_500,
                mountain_amplitude_cm: 210_000,
                lake_threshold_q16: 45_000,
                erosion: erosion(40),
                ..valley
            },
        }
    }

    /// Grande carte (8 km) : mêmes reliefs, plus d'affluents, et les hauteurs
    /// entrent dans la carte. **Figés** comme [`Self::map`].
    #[must_use]
    pub fn large_map(map: MapType, seed: u64) -> Self {
        let base = Self::map(map, seed);
        let erosion = base.erosion.map(|e| ErosionParams { tributaries: 12, sloped: true, ..e });
        // Moyenne et amplitude (dixièmes de degré), jours humides (%) ; puis
        // part de terre : fertile, minerai, pétrole, nappes (%).
        let (climate, percent) = match map {
            MapType::Plain => ([85, 140, 38], [32, 6, 8, 25]),
            MapType::Valley => ([75, 140, 42], [22, 10, 6, 25]),
            MapType::Coast => ([115, 80, 45], [20, 6, 10, 20]),
            MapType::Archipelago => ([165, 60, 35], [16, 6, 12, 14]),
            MapType::Mountain => ([45, 120, 45], [10, 18, 4, 18]),
        };
        let base = Self {
            climate: Some(ClimateParams { mean_dc: climate[0], amplitude_dc: climate[1], wet_percent: i64::from(climate[2]) }),
            resources: Some(ResourceParams { percent }),
            ..base
        };
        match map {
            MapType::Plain => Self { play_hill_amplitude_cm: 2_200, rim_m: 400, erosion, ..base },
            MapType::Valley => Self { rim_m: 1_500, erosion, ..base },
            MapType::Coast => Self { rim_m: 1_300, erosion, ..base },
            MapType::Archipelago => Self { erosion, ..base },
            MapType::Mountain => Self { rim_m: 1_900, erosion: erosion.map(|e| ErosionParams { min_buildable_percent: 28, ..e }), ..base },
        }
    }

    /// Vallée réaliste d'une nouvelle partie : collines plus hautes, érodées,
    /// affluents, falaises aux méandres.
    #[must_use]
    pub fn valley(seed: u64) -> Self {
        Self {
            seed,
            plain_altitude_cm: 450,
            play_hill_amplitude_cm: 4_200,
            erosion: Some(ErosionParams::default()),
            ..Self::default()
        }
    }
}

impl Default for WorldGenParams {
    fn default() -> Self {
        Self {
            seed: 0x5EED_C17E,
            plain_altitude_cm: 600,
            play_hill_amplitude_cm: 1_400,
            hill_amplitude_cm: 6_000,
            hill_wavelength_m: 1_100,
            mountain_amplitude_cm: 185_000,
            mountain_wavelength_m: 5_200,
            mountain_start_m: 900,
            mountain_full_m: 6_500,
            lake_wavelength_m: 2_300,
            lake_threshold_q16: 43_000,
            lake_depth_cm: 600,
            river: Some(RiverParams::default()),
            erosion: None,
            sea: None,
            rim_m: 0,
            climate: None,
            resources: None,
        }
    }
}

/// Seize directions unitaires (Q16), tous les 22,5° : évite toute fonction
/// trigonométrique pour orienter le fleuve.
const DIRECTIONS: [(i64, i64); 16] = [
    (65_536, 0),
    (60_547, 25_080),
    (46_341, 46_341),
    (25_080, 60_547),
    (0, 65_536),
    (-25_080, 60_547),
    (-46_341, 46_341),
    (-60_547, 25_080),
    (-65_536, 0),
    (-60_547, -25_080),
    (-46_341, -46_341),
    (-25_080, -60_547),
    (0, -65_536),
    (25_080, -60_547),
    (46_341, -46_341),
    (60_547, -25_080),
];

/// Hauteur ajoutée au coteau d'une rive extérieure (cm).
const BLUFF_CM: i64 = 900;
/// Pas d'échantillonnage de l'axe du fleuve (cm).
const RIVER_STEP_CM: i64 = 2_500;
/// Demi-étendue de l'axe du fleuve le long de sa direction (cm) : couvre
/// largement le décor visible (le brouillard tombe bien avant).
const RIVER_HALF_SPAN_CM: i64 = 6_000_000;
/// Au-delà de cette distance, le fleuve n'influence plus le relief : inutile
/// de chercher le segment le plus proche.
const RIVER_INFLUENCE_CM: i64 = 400_000;

/// Générateur prêt à échantillonner. Données entières, sérialisables.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldGen {
    params: WorldGenParams,
    /// Taille de la zone jouable (cm), coin `(0, 0)`.
    play_width_cm: i64,
    play_height_cm: i64,
    /// Direction du fleuve (Q16) et point d'ancrage (cm).
    river_dir: (i64, i64),
    /// Direction du large (Q16), carte littorale.
    sea_dir: (i64, i64),
    river_origin: (i64, i64),
    /// Décalage latéral de l'axe (cm), un point tous les `RIVER_STEP_CM`
    /// depuis `-RIVER_HALF_SPAN_CM`, dans le repère du fleuve. Vide sans fleuve.
    ///
    /// Précalculé : la distance « verticale » `|v − off(u)|` est fausse loin du
    /// lit et dessinait des stries ; la distance exacte à la polyligne non.
    river_axis: Vec<i64>,
    /// Courbure de l'axe du fleuve (Q16, signée), aux mêmes points.
    river_curve: Vec<i64>,
    /// Relief érodé autour de la zone jouable.
    relief: Option<Relief>,
}

impl WorldGen {
    /// Prépare le générateur pour une zone jouable de `width_m × height_m`.
    #[must_use]
    pub fn new(params: WorldGenParams, width_m: i64, height_m: i64) -> Self {
        let (w, h) = (width_m * 100, height_m * 100);
        let mut world = Self::unshaped(params, width_m, height_m);
        if let Some(erosion) = params.erosion {
            // Part constructible garantie : collines adoucies et lacs plus
            // rares jusqu'à l'obtenir.
            for attempt in 0..6 {
                let relief = Relief::erode(&world, &erosion);
                let enough = relief.buildable_percent((w, h)) >= erosion.min_buildable_percent;
                if enough || attempt == 5 {
                    world.relief = Some(relief);
                    break;
                }
                world.params.play_hill_amplitude_cm = world.params.play_hill_amplitude_cm * 3 / 4;
                world.params.lake_threshold_q16 += 2_500;
                if let Some(sea) = &mut world.params.sea {
                    sea.retreat_cm += 12_000;
                }
            }
        }
        world
    }

    /// La formule seule.
    fn unshaped(params: WorldGenParams, width_m: i64, height_m: i64) -> Self {
        let (w, h) = (width_m * 100, height_m * 100);
        let pick = hash(params.seed, 17, 29, 0xA11CE);
        // Le fleuve traverse la carte (jamais parallèle à un bord à 0° près,
        // pour éviter qu'il longe une limite) près de son centre.
        let river_dir = DIRECTIONS[1 + (pick as usize % 7) * 2 % 15];
        // Le large : du nord au sud en passant par l'est.
        let sea_dir = DIRECTIONS[[13, 14, 15, 0, 1, 2, 3][(hash(params.seed, 23, 31, 0x5EA) % 7) as usize]];
        // Sur le littoral, le fleuve coule vers la mer.
        let river_dir = if params.sea.is_some_and(|s| s.kind == SeaKind::Coast) { sea_dir } else { river_dir };
        let jitter_x = (hash(params.seed, 3, 5, 0xB0B) - ONE / 2) * w / (5 * ONE);
        let jitter_y = (hash(params.seed, 7, 11, 0xB0B) - ONE / 2) * h / (5 * ONE);
        let river_axis = params.river.map_or_else(Vec::new, |river| {
            (-RIVER_HALF_SPAN_CM..=RIVER_HALF_SPAN_CM)
                .step_by(RIVER_STEP_CM as usize)
                .map(|u| meander_offset_cm(params.seed, &river, u))
                .collect()
        });
        let river_curve = if params.erosion.is_some() { river_curvature(&river_axis) } else { Vec::new() };
        Self {
            params,
            play_width_cm: w,
            play_height_cm: h,
            river_dir,
            sea_dir,
            river_origin: (w / 2 + jitter_x, h / 2 + jitter_y),
            river_axis,
            river_curve,
            relief: None,
        }
    }

    /// Ébauche immédiate, sans érosion ni affluents : pour montrer la forme
    /// d'une carte pendant qu'elle se génère.
    #[must_use]
    pub fn draft(params: WorldGenParams, width_m: i64, height_m: i64) -> Self {
        Self::unshaped(params, width_m, height_m)
    }

    /// Relief érodé, s'il y en a un.
    #[must_use]
    pub const fn relief(&self) -> Option<&Relief> {
        self.relief.as_ref()
    }

    pub(crate) const fn play_size_cm(&self) -> (i64, i64) {
        (self.play_width_cm, self.play_height_cm)
    }

    pub(crate) const fn seed(&self) -> u64 {
        self.params.seed
    }

    #[must_use]
    pub const fn params(&self) -> &WorldGenParams {
        &self.params
    }

    /// Comme [`Self::distance_to_play_area_cm`], bordure montagneuse exclue.
    fn distance_to_core_cm(&self, x_cm: i64, y_cm: i64) -> i64 {
        let rim = self.params.rim_m * 100;
        let dx = (-x_cm).max(x_cm - (self.play_width_cm - rim)).max(0);
        let dy = (rim - y_cm).max(y_cm - (self.play_height_cm - rim)).max(0);
        isqrt(dx * dx + dy * dy)
    }

    /// Distance (cm) d'un point au rectangle de la zone jouable (0 dedans).
    #[must_use]
    pub fn distance_to_play_area_cm(&self, x_cm: i64, y_cm: i64) -> i64 {
        let dx = (-x_cm).max(x_cm - self.play_width_cm).max(0);
        let dy = (-y_cm).max(y_cm - self.play_height_cm).max(0);
        isqrt(dx * dx + dy * dy)
    }

    /// Altitude (cm) en un point quelconque du plan, dedans ou hors carte.
    #[must_use]
    pub fn altitude_cm(&self, x_cm: i64, y_cm: i64) -> i32 {
        self.relief.as_ref().and_then(|r| r.altitude_cm(x_cm, y_cm)).unwrap_or_else(|| self.formula_cm(x_cm, y_cm))
    }

    /// Surface de l'eau (cm) d'une rivière en pente ou d'un lac perché.
    #[must_use]
    pub fn raised_level_cm(&self, x_cm: i64, y_cm: i64) -> Option<i32> {
        self.relief.as_ref().and_then(|r| r.level_cm(x_cm, y_cm))
    }

    /// Altitude (cm) de la formule seule, sans érosion.
    pub(crate) fn formula_cm(&self, x_cm: i64, y_cm: i64) -> i32 {
        let p = &self.params;
        let seed = p.seed;
        let outside = self.distance_to_core_cm(x_cm, y_cm);

        // Déformation du domaine : les formes s'étirent et se tordent comme un
        // relief érodé, au lieu de suivre la grille du bruit.
        // Basse fréquence et amplitude modérée : au-delà, le relief s'étire en
        // stries (mesuré : pentes > 150 % et lacs en étoile).
        let warp_wl = p.hill_wavelength_m * 400;
        let wx = x_cm + mul(fbm(seed, x_cm, y_cm, warp_wl, 2, 8) - ONE / 2, warp_wl / 3);
        let wy = y_cm + mul(fbm(seed, x_cm, y_cm, warp_wl, 2, 9) - ONE / 2, warp_wl / 3);

        // Collines : douces dans la zone jouable, franches au-delà.
        let hills = fbm(seed, wx, wy, p.hill_wavelength_m * 100, 5, 1);
        let hill_amp = lerp(
            p.play_hill_amplitude_cm,
            p.hill_amplitude_cm,
            smoothstep(0, 120_000, outside),
        );
        let mut h = p.plain_altitude_cm + mul(hills, hill_amp);

        // Montagnes : crêtes (bruit « ridged ») + socle large, masquées par la
        // distance à la zone jouable. La ville est dans une vallée.
        let mask = smoothstep(p.mountain_start_m * 100, p.mountain_full_m * 100, outside);
        if mask > 0 {
            let wl = p.mountain_wavelength_m * 100;
            // 5 octaves : chaque octave de fBm ajoute autant de pente que la
            // précédente ; à 7, les versants dépassaient 150 % (mesuré).
            let ridges = ridged(seed, wx, wy, wl, 5, 2);
            let massif = fbm(seed, wx, wy, wl * 2, 3, 3);
            let shape = (ridges * 3 + massif) / 4;
            // Accentue les sommets (courbe convexe) pour des pics, pas des dômes.
            let shape = mul(shape, shape / 2 + ONE / 2);
            h += mul(mul(shape, mask), p.mountain_amplitude_cm);
        }

        // Lacs : bassins de basse fréquence, seulement en plaine (un lac ne doit
        // pas creuser un puits au sommet d'une montagne).
        let lake_noise = fbm(seed, (x_cm + wx) / 2, (y_cm + wy) / 2, p.lake_wavelength_m * 100, 3, 4);
        if lake_noise > p.lake_threshold_q16 {
            let t = smoothstep(p.lake_threshold_q16, p.lake_threshold_q16 + 5_000, lake_noise);
            let lowland = ONE - smoothstep(p.plain_altitude_cm + 1_500, p.plain_altitude_cm + 4_500, h);
            let t = mul(t, lowland);
            let bed = i64::from(WATER_LEVEL_CM) - p.lake_depth_cm;
            if bed < h {
                h += mul(bed - h, t);
            }
        }

        // Fleuve : on creuse une vallée (min avec le relief naturel).
        if let Some(river) = p.river {
            let distance = self.river_distance_cm(x_cm, y_cm, &river);
            let carved = if p.erosion.is_some() {
                // Méandres : rive extérieure sapée (falaise), intérieure basse.
                let bend = self.river_bend(x_cm, y_cm);
                // Le coteau sapé domine la rive.
                h += mul(mul(bend.max(0), ONE - smoothstep(6_000, 30_000, distance)), BLUFF_CM);
                // Une haute falaise s'étale : sans cela, les grandes collines
                // des cartes de montagne finissent en mur de 80° (mesuré). Les
                // rives de la vallée gardent leurs 12 m.
                let bluff_m = 12 + (p.play_hill_amplitude_cm - 4_200).max(0) / 80 + if p.sea.is_some() { 14 } else { 0 };
                let river = RiverParams {
                    bank_m: if bend > 0 { lerp(river.bank_m, 18, bend) } else { lerp(river.bank_m, 85, -bend) },
                    valley_m: if bend > 0 { lerp(river.valley_m, bluff_m, mul(bend, ONE - mask)) } else { lerp(river.valley_m, 420, -bend) },
                    ..river
                };
                river_profile_cm(&river, distance, h, mask)
            } else {
                river_profile_cm(&river, distance, h, mask)
            };
            h = h.min(carved);
        }

        // Mer : plage en pente douce ou côte escarpée, puis le relief.
        if let Some(sea) = p.sea {
            let inland = self.inland_cm(&sea, x_cm, y_cm);
            h = if inland <= 0 {
                h.min((60 + inland / 25).max(-1_600))
            } else {
                let rough = fbm(seed, x_cm, y_cm, 130_000, 2, 12);
                let beach = lerp(5_000, 34_000, smoothstep(ONE * 2 / 5, ONE * 3 / 5, rough));
                let t = smoothstep(0, beach + mul(mask, 300_000), inland);
                // Un lac ou le fleuve restent sous l'eau jusqu'au rivage.
                if h < 60 { h } else { lerp(60, h, t) }
            };
        }

        h.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    }

    /// Distance signée approchée au rivage (cm), positive à terre.
    fn inland_cm(&self, sea: &SeaParams, x_cm: i64, y_cm: i64) -> i64 {
        let seed = self.params.seed;
        let (w, h) = (self.play_width_cm, self.play_height_cm);
        match sea.kind {
            SeaKind::Coast => {
                let out = ((x_cm - w / 2) * self.sea_dir.0 + (y_cm - h / 2) * self.sea_dir.1) / ONE;
                let wander = mul(fbm(seed, x_cm, y_cm, 180_000, 4, 10) * 2 - ONE, 60_000);
                w.min(h) * 22 / 100 - out + wander + sea.retreat_cm
            }
            SeaKind::Islands => {
                let noise = mul(fbm(seed, x_cm, y_cm, 170_000, 4, 11) - ONE * 56 / 100, 260_000);
                let bump = |cx: i64, cy: i64, radius: i64, height: i64| {
                    let d = isqrt((x_cm - cx) * (x_cm - cx) + (y_cm - cy) * (y_cm - cy));
                    mul(height, ONE - smoothstep(0, radius, d))
                };
                let size = w.min(h);
                noise + bump(w * 54 / 100, h / 2, size * 58 / 100, 90_000) + bump(w * 4 / 100, h / 2, size * 22 / 100, 80_000) + sea.retreat_cm / 2
            }
        }
    }

    /// Distance (cm) à l'axe du fleuve, `None` s'il n'y a pas de fleuve.
    #[must_use]
    pub fn river_distance(&self, x_cm: i64, y_cm: i64) -> Option<i64> {
        self.params
            .river
            .map(|river| self.river_distance_cm(x_cm, y_cm, &river))
    }

    /// Part de la crue du fleuve (Q16) : nulle à la mer, entière à 900 m à
    /// l'intérieur des terres.
    pub(crate) fn sea_distance_share_q16(&self, x_cm: i64, y_cm: i64) -> i64 {
        self.params.sea.as_ref().map_or(ONE, |sea| smoothstep(0, 90_000, self.inland_cm(sea, x_cm, y_cm)))
    }

    /// Tenue du sol près du fleuve (Q16) : 1 sur les berges, dont le profil
    /// doit rester net, et au bord des rives extérieures (falaises).
    pub(crate) fn bank_hold_q16(&self, x_cm: i64, y_cm: i64) -> i64 {
        let (Some(river), Some(distance)) = (self.params.river, self.river_distance(x_cm, y_cm)) else { return 0 };
        if distance > 25_000 {
            return 0;
        }
        let bend = self.river_bend(x_cm, y_cm);
        let bank = (river.half_width_m + if bend < 0 { lerp(river.bank_m, 85, -bend) } else { river.bank_m }) * 100;
        let shore = ONE - smoothstep(bank, bank + 6_000, distance);
        let bluff = mul(bend.max(0), ONE - smoothstep(12_000, 25_000, distance));
        shore.max(bluff)
    }

    /// Côté du méandre (Q16) : `ONE` sur une rive extérieure, `−ONE` sur une
    /// rive intérieure, 0 en ligne droite.
    fn river_bend(&self, x_cm: i64, y_cm: i64) -> i64 {
        let (dx, dy) = (x_cm - self.river_origin.0, y_cm - self.river_origin.1);
        let (cx, cy) = self.river_dir;
        let u = (dx * cx + dy * cy) / ONE;
        let v = (-dx * cy + dy * cx) / ONE;
        let last = self.river_axis.len() as i64 - 1;
        let at = |list: &[i64]| -> i64 {
            let s = (u + RIVER_HALF_SPAN_CM).clamp(0, last * RIVER_STEP_CM - 1);
            let (i, f) = ((s / RIVER_STEP_CM) as usize, s % RIVER_STEP_CM);
            list[i] + (list[i + 1] - list[i]) * f / RIVER_STEP_CM
        };
        let side = if v >= at(&self.river_axis) { -1 } else { 1 };
        let t = at(&self.river_curve);
        // Courbure faible : rives symétriques.
        let strength = smoothstep(ONE / 6, ONE, t.abs());
        side * t.signum() * strength
    }

    fn river_distance_cm(&self, x_cm: i64, y_cm: i64, _river: &RiverParams) -> i64 {
        let (dx, dy) = (x_cm - self.river_origin.0, y_cm - self.river_origin.1);
        let (cx, cy) = self.river_dir;
        // Repère du fleuve : `u` le long, `v` en travers (cm).
        let u = (dx * cx + dy * cy) / ONE;
        let v = (-dx * cy + dy * cx) / ONE;
        let last = self.river_axis.len() as i64 - 1;
        if last < 1 {
            return i64::MAX / 4;
        }
        let index = |u: i64| ((u + RIVER_HALF_SPAN_CM) / RIVER_STEP_CM).clamp(0, last - 1);
        let here = index(u);
        // Majorant : distance verticale à l'axe. Le segment le plus proche est
        // forcément à moins de cette distance le long de `u`.
        let vertical = (v - self.river_axis[here as usize]).abs();
        if vertical > RIVER_INFLUENCE_CM + 200_000 {
            return vertical;
        }
        let reach = vertical.min(RIVER_INFLUENCE_CM) + RIVER_STEP_CM;
        let (first, end) = (index(u - reach), index(u + reach));
        let mut best = i64::MAX;
        for i in first..=end {
            let ua = i * RIVER_STEP_CM - RIVER_HALF_SPAN_CM;
            let va = self.river_axis[i as usize];
            let vb = self.river_axis[i as usize + 1];
            best = best.min(segment_distance_sq(u, v, ua, va, ua + RIVER_STEP_CM, vb));
        }
        isqrt(best)
    }

    /// Densité de forêt (Q16, `0..=65536`). Nulle sur l'eau, les berges et
    /// au-dessus de la limite des arbres. La pente est laissée au rendu.
    #[must_use]
    pub fn forest_density_q16(&self, x_cm: i64, y_cm: i64, altitude_cm: i32) -> i64 {
        // Au-dessus de l'eau la plus proche : pas d'arbre sur une rive.
        let near = self.relief.as_ref().and_then(|r| r.level_near_cm(x_cm, y_cm));
        let altitude = i64::from(altitude_cm);
        if near.is_some_and(|level| altitude <= i64::from(level) + 90) {
            return 0;
        }
        if altitude <= i64::from(WATER_LEVEL_CM) + 150 {
            return 0;
        }
        let n = fbm(self.params.seed, x_cm, y_cm, 90_000, 4, 6);
        let patches = smoothstep(29_000, 39_000, n);
        let treeline = ONE - smoothstep(170_000, 210_000, altitude);
        mul(patches, treeline)
    }

    /// Échantillonne la zone jouable aux centres des tuiles.
    ///
    /// # Errors
    /// Dimensions nulles.
    pub fn terrain(&self, width: u32, height: u32, tile_size_m: i32) -> Result<Terrain, TerrainError> {
        let tile_cm = i64::from(tile_size_m) * 100;
        let heights = crate::relief::parallel(width as usize * height as usize, |i| {
            let (x, y) = ((i % width as usize) as i64, (i / width as usize) as i64);
            self.altitude_cm(x * tile_cm + tile_cm / 2, y * tile_cm + tile_cm / 2)
        });
        Terrain::from_heights(width, height, heights)
    }
}

/// Courbure des grands méandres (Q16, `±ONE` au plus serré) : l'axe est lissé
/// sur ±400 m, sinon chaque petite ondulation dessine une strie sur la rive.
fn river_curvature(axis: &[i64]) -> Vec<i64> {
    const SMOOTH: usize = 16;
    const SPAN: usize = 14;
    const FULL_CM: i64 = 5_500;
    let n = axis.len();
    let blur = |list: &[i64]| -> Vec<i64> {
        let mut sums = vec![0i64; n + 1];
        for (k, v) in list.iter().enumerate() {
            sums[k + 1] = sums[k] + v;
        }
        (0..n)
            .map(|k| {
                let (a, b) = (k.saturating_sub(SMOOTH), (k + SMOOTH + 1).min(n));
                (sums[b] - sums[a]) / (b - a) as i64
            })
            .collect()
    };
    let smooth = blur(axis);
    let curve: Vec<i64> = (0..n)
        .map(|k| {
            let (a, b) = (smooth[k.saturating_sub(SPAN)], smooth[(k + SPAN).min(n - 1)]);
            ((a + b - 2 * smooth[k]) * ONE / FULL_CM).clamp(-ONE, ONE)
        })
        .collect();
    blur(&curve)
}

/// Décalage latéral de l'axe du fleuve en `u` (cm) : méandres lisses.
fn meander_offset_cm(seed: u64, river: &RiverParams, u: i64) -> i64 {
    let n = fbm(seed, u, 0, river.meander_wavelength_m * 100, 3, 5);
    mul(2 * n - ONE, river.meander_amplitude_m * 100)
}

/// Carré de la distance du point `(px, py)` au segment `a→b` (cm²).
fn segment_distance_sq(px: i64, py: i64, ax: i64, ay: i64, bx: i64, by: i64) -> i64 {
    let (abx, aby) = (bx - ax, by - ay);
    let (apx, apy) = (px - ax, py - ay);
    let len_sq = abx * abx + aby * aby;
    let (qx, qy) = if len_sq == 0 {
        (ax, ay)
    } else {
        let t = (apx * abx + apy * aby).clamp(0, len_sq);
        (ax + abx * t / len_sq, ay + aby * t / len_sq)
    };
    (px - qx) * (px - qx) + (py - qy) * (py - qy)
}

/// Profil en travers du fleuve : lit, berge, puis vallée qui rejoint `natural`.
///
/// La vallée s'élargit en montagne (`mountain_mask`, Q16) pour former une
/// gorge praticable plutôt qu'un canyon vertical. Ce facteur doit varier
/// **lentement** : l'indexer sur l'altitude locale faisait bouger le bord de la
/// vallée avec chaque colline et dessinait des stries parallèles au fleuve.
fn river_profile_cm(river: &RiverParams, distance_cm: i64, natural_cm: i64, mountain_mask: i64) -> i64 {
    let water = i64::from(WATER_LEVEL_CM);
    let half = river.half_width_m * 100;
    let bank_end = half + river.bank_m * 100;
    let bank_top = water + 140;
    let valley_end = bank_end + river.valley_m * 100 + mul(mountain_mask, 250_000);
    if distance_cm <= half {
        // Lit concave : plus profond au centre.
        let t = (distance_cm * ONE) / half.max(1);
        water - river.depth_cm + mul(mul(t, t), river.depth_cm * 6 / 10)
    } else if distance_cm <= bank_end {
        let t = smoothstep(half, bank_end, distance_cm);
        lerp(water - river.depth_cm * 4 / 10, bank_top, t)
    } else {
        let t = smoothstep(bank_end, valley_end, distance_cm);
        lerp(bank_top, natural_cm.max(bank_top), t)
    }
}

// ------------------------------------------------------------ bruit entier

/// Hachage 2D → `0..65536` (finaliseur SplitMix64).
pub(crate) fn hash(seed: u64, ix: i64, iy: i64, salt: u64) -> i64 {
    let mut h = seed
        ^ (ix as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (iy as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
        ^ salt.wrapping_mul(0x1656_67B1_9E37_79F9);
    h ^= h >> 30;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^= h >> 31;
    (h >> 48) as i64
}

/// Produit Q16.
pub(crate) const fn mul(a: i64, b: i64) -> i64 {
    (a * b) >> 16
}

pub(crate) const fn lerp(a: i64, b: i64, t: i64) -> i64 {
    a + (((b - a) * t) >> 16)
}

/// `smoothstep` Q16 : 0 sous `e0`, `ONE` au-dessus de `e1`.
pub(crate) fn smoothstep(e0: i64, e1: i64, v: i64) -> i64 {
    if e1 <= e0 {
        return if v >= e1 { ONE } else { 0 };
    }
    let t = (((v - e0) * ONE) / (e1 - e0)).clamp(0, ONE);
    mul(mul(t, t), 3 * ONE - 2 * t)
}

/// Courbe d'atténuation quintique de Perlin (`6t⁵ − 15t⁴ + 10t³`), Q16.
const fn fade(t: i64) -> i64 {
    // t³ · (t · (6t − 15) + 10)
    let inner = mul(t, 6 * t - 15 * ONE) + 10 * ONE;
    mul(mul(mul(t, t), t), inner)
}

/// Bruit de gradient (Perlin) 2D **signé**, environ `−46341..46341` (±√2/2).
///
/// Les gradients sont tirés parmi les 16 directions de `DIRECTIONS` : aucune
/// trigonométrie, aucun flottant. Contrairement au bruit de valeur, il ne
/// laisse pas de motifs carrés alignés sur la grille.
fn gradient_noise(seed: u64, x: i64, y: i64, wavelength: i64, salt: u64) -> i64 {
    let wl = wavelength.max(1);
    let (ix, iy) = (x.div_euclid(wl), y.div_euclid(wl));
    let fx = (x.rem_euclid(wl) * ONE) / wl;
    let fy = (y.rem_euclid(wl) * ONE) / wl;
    let corner = |cx: i64, cy: i64, dx: i64, dy: i64| -> i64 {
        let (gx, gy) = DIRECTIONS[(hash(seed, cx, cy, salt) & 15) as usize];
        mul(gx, dx) + mul(gy, dy)
    };
    let a = corner(ix, iy, fx, fy);
    let b = corner(ix + 1, iy, fx - ONE, fy);
    let c = corner(ix, iy + 1, fx, fy - ONE);
    let d = corner(ix + 1, iy + 1, fx - ONE, fy - ONE);
    let (sx, sy) = (fade(fx), fade(fy));
    lerp(lerp(a, b, sx), lerp(c, d, sx), sy)
}

/// Bruit de gradient ramené dans `0..65536`.
fn value_noise(seed: u64, x: i64, y: i64, wavelength: i64, salt: u64) -> i64 {
    // ±0,707 → 0..1 : `0,5 + n / √2`.
    (ONE / 2 + mul(gradient_noise(seed, x, y, wavelength, salt), 92_682)).clamp(0, ONE)
}

/// Bruit fractal (fBm) normalisé dans `0..65536`.
pub(crate) fn fbm(seed: u64, x: i64, y: i64, wavelength: i64, octaves: u32, salt: u64) -> i64 {
    let (mut sum, mut total, mut amp, mut wl) = (0i64, 0i64, ONE, wavelength);
    for octave in 0..octaves {
        // Décalage par octave : casse l'alignement des grilles de bruit.
        let shift = i64::from(octave) * 1_234_567;
        sum += mul(value_noise(seed, x + shift, y - shift, wl, salt * 31 + u64::from(octave)), amp);
        total += amp;
        amp /= 2;
        wl = (wl / 2).max(1);
    }
    (sum * ONE) / total.max(1)
}

/// Bruit « ridged » : crêtes nettes (`1 − |2n − 1|`, au carré), `0..65536`.
fn ridged(seed: u64, x: i64, y: i64, wavelength: i64, octaves: u32, salt: u64) -> i64 {
    let (mut sum, mut total, mut amp, mut wl) = (0i64, 0i64, ONE, wavelength);
    let mut weight = ONE;
    for octave in 0..octaves {
        let shift = i64::from(octave) * 2_345_678;
        let n = gradient_noise(seed, x - shift, y + shift, wl, salt * 37 + u64::from(octave));
        // |n| ≤ √2/2 : on le ramène à 0..1 avant de creuser la crête. La
        // valeur absolue est adoucie (`√(n² + ε²) − ε`) : une crête en lame de
        // couteau donnait des versants à 70° sur le premier octave.
        let soft_abs = isqrt(n * n + 4_000 * 4_000) - 4_000;
        let r = (ONE - mul(soft_abs, 92_682)).clamp(0, ONE);
        let r = mul(r, r);
        // Les petites crêtes n'apparaissent que sur les grandes : relief érodé.
        let contribution = mul(r, weight);
        weight = contribution.clamp(0, ONE);
        sum += mul(contribution, amp);
        total += amp;
        amp = amp * 45 / 100; // gain 0,45 : moins de pente cumulée par les petits octaves
        wl = (wl / 2).max(1);
    }
    (sum * ONE) / total.max(1)
}

/// Racine carrée entière (Newton), `isqrt(n)² <= n`.
pub(crate) fn isqrt(n: i64) -> i64 {
    if n <= 0 {
        return 0;
    }
    let mut x = n;
    let mut y = (x + 1) / 2;
    while y < x {
        x = y;
        y = (x + n / x) / 2;
    }
    x
}

#[cfg(test)]
mod tests {
    use super::*;

    fn generator() -> WorldGen {
        WorldGen::new(WorldGenParams::default(), 2_048, 2_048)
    }

    #[test]
    fn generation_is_deterministic() {
        let a = generator();
        let b = generator();
        for i in 0..500i64 {
            let (x, y) = (i * 7_919 - 400_000, i * 104_729 % 900_000 - 200_000);
            assert_eq!(a.altitude_cm(x, y), b.altitude_cm(x, y));
        }
    }

    #[test]
    fn seeds_change_the_world() {
        let a = generator();
        let b = WorldGen::new(
            WorldGenParams {
                seed: 99,
                ..WorldGenParams::default()
            },
            2_048,
            2_048,
        );
        let differs = (0..200i64).any(|i| a.altitude_cm(i * 1_000, i * 700) != b.altitude_cm(i * 1_000, i * 700));
        assert!(differs);
    }

    #[test]
    fn relief_is_continuous() {
        // Pas de couture ni de marche : 1 m de déplacement ne change jamais
        // l'altitude de plus de 3 m. Les versants les plus raides des massifs
        // approchent 2,5 m/m (falaises) ; une marche de génération ferait des
        // dizaines de mètres.
        let g = generator();
        let mut steepest = 0;
        for i in 0..6_000i64 {
            let x = -1_200_000 + i * 997;
            let y = -300_000 + (i * 7_717) % 1_400_000;
            let a = i64::from(g.altitude_cm(x, y));
            let b = i64::from(g.altitude_cm(x + 100, y));
            let c = i64::from(g.altitude_cm(x, y + 100));
            steepest = steepest.max((a - b).abs()).max((a - c).abs());
            assert!((a - b).abs() < 300, "saut {a} -> {b} en ({x}, {y})");
            assert!((a - c).abs() < 300, "saut {a} -> {c} en ({x}, {y})");
        }
        assert!(steepest > 30, "relief suspectement plat : {steepest} cm/m");
    }

    #[test]
    fn play_area_slopes_stay_gentle() {
        // Dans la zone jouable, aucune pente ne dépasse 30 % hors des berges.
        let g = generator();
        for i in 0..4_000i64 {
            let (x, y) = ((i * 4_973) % 204_000, (i * 7_919) % 204_000);
            let a = i64::from(g.altitude_cm(x, y));
            let b = i64::from(g.altitude_cm(x + 100, y));
            assert!((a - b).abs() <= 30 || a <= 200 || b <= 200, "pente {a} -> {b} en ({x}, {y})");
        }
    }

    #[test]
    fn play_area_is_mostly_buildable_land_with_some_water() {
        let g = generator();
        let terrain = g.terrain(256, 256, 8).unwrap();
        let tiles = terrain.tile_count();
        let mut water = 0;
        let mut buildable = 0;
        for i in 0..tiles {
            let tile = crate::ids::TileId::new(i as u32);
            if terrain.altitude_cm(tile).unwrap() <= WATER_LEVEL_CM {
                water += 1;
            }
            if terrain.is_buildable(tile, 400) {
                buildable += 1;
            }
        }
        assert!(water > tiles / 100, "pas d'eau : {water}/{tiles}");
        assert!(buildable > tiles * 6 / 10, "trop peu constructible : {buildable}/{tiles}");
    }

    #[test]
    fn mountains_rise_around_the_play_area() {
        let g = generator();
        let inside_max = (0..64i64)
            .flat_map(|i| (0..64i64).map(move |j| (i, j)))
            .map(|(i, j)| g.altitude_cm(i * 3_200, j * 3_200))
            .max()
            .unwrap();
        // Couronne à ~8 km : on y cherche de vrais sommets.
        let ring_max = (0..720i64)
            .map(|k| {
                let (dx, dy) = DIRECTIONS[(k % 16) as usize];
                let r = 900_000 + (k / 16) * 10_000;
                g.altitude_cm(102_400 + dx * r / ONE, 102_400 + dy * r / ONE)
            })
            .max()
            .unwrap();
        assert!(inside_max < 3_500, "zone jouable trop accidentée : {inside_max} cm");
        assert!(ring_max > 60_000, "pas de montagnes : {ring_max} cm");
    }

    #[test]
    fn river_bed_is_under_water_and_banks_are_dry() {
        let g = generator();
        let river = g.params().river.unwrap();
        // Échantillonne autour du centre et vérifie la cohérence lit/berge.
        let mut wet_bed = 0;
        let mut checked = 0;
        for i in 0..40_000i64 {
            let (x, y) = ((i * 4_973) % 204_800, (i * 7_919) % 204_800);
            let d = g.river_distance(x, y).unwrap();
            let alt = g.altitude_cm(x, y);
            if d < river.half_width_m * 100 / 2 {
                checked += 1;
                if alt < WATER_LEVEL_CM {
                    wet_bed += 1;
                }
            }
            if d > (river.half_width_m + river.bank_m) * 100 {
                // Hors du lit, le fleuve ne creuse jamais sous l'eau (seuls les
                // lacs le peuvent).
                let natural = WorldGen::new(
                    WorldGenParams {
                        river: None,
                        ..*g.params()
                    },
                    2_048,
                    2_048,
                )
                .altitude_cm(x, y);
                if natural > WATER_LEVEL_CM {
                    assert!(alt > WATER_LEVEL_CM, "berge noyée en ({x}, {y})");
                }
            }
        }
        assert!(checked > 20, "le fleuve ne traverse pas la carte");
        assert_eq!(wet_bed, checked);
    }

    #[test]
    fn every_map_type_keeps_its_promise() {
        for map in MapType::ALL {
            assert_eq!(MapType::from_name(map.name()), Some(map));
            for seed in [1, 7] {
                let params = WorldGenParams::map(map, seed);
                let g = WorldGen::new(params, 2_048, 2_048);
                let least = params.erosion.unwrap().min_buildable_percent;
                let buildable = g.relief().unwrap().buildable_percent((204_800, 204_800));
                assert!(buildable >= least, "{map:?} {seed} : {buildable} % < {least} %");
                let (mut water, mut highest) = (0, 0);
                for y in (0..204_800).step_by(1_600) {
                    for x in (0..204_800).step_by(1_600) {
                        let h = g.altitude_cm(x, y);
                        water += i32::from(h <= 0);
                        highest = highest.max(h);
                        // Ni couture ni marche, plages et falaises comprises.
                        let step = (i64::from(g.altitude_cm(x + 100, y)) - i64::from(h)).abs();
                        assert!(step <= 300, "{map:?} {seed} : marche de {step} cm en {x},{y}");
                    }
                }
                let water = water * 100 / (128 * 128);
                let expected = match map {
                    MapType::Plain | MapType::Valley | MapType::Mountain => 2..=30,
                    MapType::Coast => 10..=50,
                    MapType::Archipelago => 25..=65,
                };
                assert!(expected.contains(&water), "{map:?} {seed} : {water} % d'eau");
                assert!(highest > 0);
            }
        }
    }

    #[test]
    fn large_maps_keep_their_promise() {
        std::thread::scope(|scope| {
            for map in MapType::ALL {
                scope.spawn(move || {
                    let params = WorldGenParams::large_map(map, 7);
                    let g = WorldGen::new(params, 8_192, 8_192);
                    let least = params.erosion.unwrap().min_buildable_percent;
                    assert!(g.relief().unwrap().buildable_percent((819_200, 819_200)) >= least, "{map:?}");
                    assert!(g.relief().unwrap().tributaries().len() >= 4, "{map:?}");
                    // Rivières en pente : elles montent, et leurs rives les tiennent.
                    let level = |x: i64, y: i64| g.raised_level_cm(x * 800 + 400, y * 800 + 400);
                    let mut highest = 0;
                    for y in 0..1_024 {
                        for x in 0..1_024 {
                            let Some(here) = level(x, y) else { continue };
                            highest = highest.max(here);
                            assert!(g.altitude_cm(x * 800 + 400, y * 800 + 400) < here, "{map:?} sans eau en ({x}, {y})");
                            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                                let bank = g.altitude_cm((x + dx) * 800 + 400, (y + dy) * 800 + 400);
                                assert!(level(x + dx, y + dy).is_some() || bank <= 0 || bank > here, "{map:?} fuit en ({x}, {y})");
                            }
                        }
                    }
                    assert!(highest > 1_000, "{map:?} : {highest} cm");
                    // L'ébauche montre la même forme que la carte finie.
                    let draft = WorldGen::draft(params, 8_192, 8_192);
                    let same = (0..400).filter(|k| {
                        let p = (k % 20 * 40_000 + 20_000, k / 20 * 40_000 + 20_000);
                        (g.altitude_cm(p.0, p.1) > 0) == (draft.altitude_cm(p.0, p.1) > 0)
                    });
                    assert!(same.count() > 370, "{map:?}");
                });
            }
        });
    }

    #[test]
    fn valley_seed_three_is_frozen() {
        // Les sauvegardes `valley` et `valley:3` se rejouent sur ce relief.
        assert_eq!(WorldGenParams::map(MapType::Valley, 3), WorldGenParams::valley(3));
        assert!(WorldGenParams::valley(3).sea.is_none() && WorldGenParams::default().sea.is_none());
    }

    #[test]
    fn forest_avoids_water_and_summits() {
        let g = generator();
        assert_eq!(g.forest_density_q16(0, 0, WATER_LEVEL_CM - 10), 0);
        assert_eq!(g.forest_density_q16(0, 0, 250_000), 0);
        let any_forest = (0..2_000i64).any(|i| g.forest_density_q16(i * 9_000, i * 5_000, 900) > ONE / 2);
        assert!(any_forest);
    }

    #[test]
    fn isqrt_is_exact_floor() {
        for n in [0i64, 1, 2, 3, 4, 15, 16, 17, 1 << 40, (1 << 40) + 12_345] {
            let r = isqrt(n);
            assert!(r * r <= n && (r + 1) * (r + 1) > n, "{n}");
        }
    }
}

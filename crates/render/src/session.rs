//! Parties et réglages, sans Bevy : nouvelle partie, sauvegarde, chargement
//! par rejeu du journal (`sim_core::journal`), liste des sauvegardes, et
//! réglages du joueur (fichier `key = value`).
//!
//! Le chargement rejoue la partie tick par tick : il rapporte sa
//! progression (`progress(0..=1)`) pour l'écran de chargement.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use sim_core::{MapType, SaveGame, World};

use crate::scene;

/// Ticks simulés à la création d'une nouvelle partie : la ville est déjà
/// peuplée, avec des chantiers en cours.
pub const NEW_GAME_TICKS: u64 = 2_400;

/// Extension des fichiers de sauvegarde.
pub const SAVE_EXTENSION: &str = "cmsave";

/// Scénarios de départ connus.
#[must_use]
pub fn scenario(name: &str) -> Option<World> {
    scenario_with_rules(name, sim_core::RULES)
}

/// Scénario tel qu'il était sous les règles `rules` (rejeu d'une sauvegarde).
#[must_use]
pub fn scenario_with_rules(name: &str, rules: u32) -> Option<World> {
    match name {
        "demo" => Some(scene::demo_city_with_rules(rules)),
        "blank" => Some(scene::blank_map()),
        "valley" => Some(scene::valley_map()),
        "block" => Some(scene::small_block()),
        "services" => Some(scene::service_parade()),
        "civic" => Some(scene::civic_parade()),
        "corners" => Some(scene::corner_district()),
        "interchanges" => Some(scene::interchange_test()),
        "streets" => Some(scene::streets_test()),
        "roundabouts" => Some(scene::roundabouts_test()),
        "interchanges-built" => Some(scene::interchanges_built()),
        _ => {
            let (map, seed, large, free) = parse_map(name)?;
            if !large {
                return Some(scene::map_world(map, seed));
            }
            Some(with_progression(scene::large_map_world_with_rules(map, seed, rules), free, rules))
        }
    }
}

/// Suffixe d'une carte où tout est débloqué d'emblée.
const FREE_SUFFIX: &str = ":free";

/// Carte d'un nom de scénario : type, graine, grande carte ?, tout débloqué ?
fn parse_map(name: &str) -> Option<(MapType, u64, bool, bool)> {
    let (base, free) = name.strip_suffix(FREE_SUFFIX).map_or((name, false), |b| (b, true));
    let mut parts = base.split(':');
    let map = MapType::from_name(parts.next()?)?;
    let seed = parts.next()?.parse().ok()?;
    match (parts.next(), parts.next()) {
        (None, _) if !free => Some((map, seed, false, false)),
        (Some(size), None) if size.parse() == Ok(scene::LARGE_MAP_TILES) => Some((map, seed, true, free)),
        _ => None,
    }
}

/// Une grande carte neuve démarre ses paliers après ses routes de départ
/// (règles 13 et plus) ; « tout débloquer » s'en passe.
fn with_progression(mut world: World, free: bool, rules: u32) -> World {
    if !free && rules >= sim_core::PROGRESSION_RULES {
        world.queue(sim_core::Command::SetProgression { enabled: true });
    }
    world
}

/// Scénario d'une grande carte choisie : `type:graine:côté en tuiles`, suivi
/// de `:free` si tout est débloqué (sans côté : les cartes de 2 km d'avant).
#[must_use]
pub fn map_scenario(map: MapType, seed: u64, free: bool) -> String {
    format!("{}:{seed}:{}{}", map.name(), scene::LARGE_MAP_TILES, if free { FREE_SUFFIX } else { "" })
}

/// Dernière carte prévisualisée, pour ne pas la générer deux fois (plusieurs
/// secondes) entre le menu et la partie.
static PREVIEWED: std::sync::Mutex<Option<(String, World)>> = std::sync::Mutex::new(None);

/// Garde une carte prête, telle que [`scene::large_map_world`] la
/// construit, sous le nom de son scénario avec paliers
/// (`map_scenario(.., false)`) : elle sert aussi à sa version « tout
/// débloquer ».
pub fn remember(name: String, world: World) {
    if let Ok(mut slot) = PREVIEWED.lock() {
        *slot = Some((name, world));
    }
}

fn remembered(name: &str) -> Option<World> {
    let mut slot = PREVIEWED.lock().ok()?;
    slot.take_if(|(known, _)| known == name).map(|(_, world)| world)
}

/// Premier nom libre (`base`, `base 2`, `base 3`…) : une nouvelle partie
/// n'écrase pas la sauvegarde d'une autre.
#[must_use]
pub fn free_name(base: &str, taken: &[String]) -> String {
    let mut name = base.to_owned();
    let mut k = 2;
    while taken.contains(&name) {
        name = format!("{base} {k}");
        k += 1;
    }
    name
}

/// Partie en cours : le monde, et de quoi la sauvegarder.
#[derive(Debug)]
pub struct Session {
    pub world: World,
    pub scenario: String,
    /// Entrées du journal produites par le scénario (non rejouées au chargement).
    pub skip: usize,
    pub name: String,
}

/// Nouvelle partie sur un scénario. Le scénario `demo` est pré-simulé
/// (`NEW_GAME_TICKS`), avec un chantier d'autoroute ouvert à mi-parcours.
///
/// # Errors
/// Scénario inconnu.
pub fn new_game(scenario_name: &str, name: &str, ticks: u64, progress: &mut dyn FnMut(f32)) -> Result<Session, String> {
    let ready = parse_map(scenario_name)
        .filter(|(_, _, large, _)| *large)
        .and_then(|(map, seed, _, free)| remembered(&map_scenario(map, seed, false)).map(|w| with_progression(w, free, sim_core::RULES)));
    let mut world = ready.or_else(|| scenario(scenario_name)).ok_or_else(|| format!("scénario inconnu : {scenario_name}"))?;
    let skip = world.journal().len();
    for tick in 0..ticks {
        if scenario_name == "demo" && tick == ticks / 2 {
            scene::demo_road_works(&mut world);
        }
        world.tick();
        if tick % 32 == 0 {
            progress(tick as f32 / ticks.max(1) as f32);
        }
    }
    progress(1.0);
    Ok(Session { world, scenario: scenario_name.to_owned(), skip, name: name.to_owned() })
}

/// Recharge une partie en rejouant son journal.
///
/// # Errors
/// Scénario inconnu, journal incohérent avec le scénario.
pub fn load(save: &SaveGame, progress: &mut dyn FnMut(f32)) -> Result<Session, String> {
    let mut world = scenario_with_rules(&save.scenario, save.rules).ok_or_else(|| format!("scénario inconnu : {}", save.scenario))?;
    if world.journal().len() != save.skip {
        return Err("la sauvegarde ne correspond pas à ce scénario".into());
    }
    // Une partie ancienne garde les règles de sa version, pour toujours.
    world.set_rules(save.rules);
    let replay = &save.entries[save.skip..];
    let mut next = 0;
    let start = world.current_tick().raw();
    let span = save.tick.saturating_sub(start).max(1);
    while world.current_tick().raw() < save.tick {
        let now = world.current_tick().raw();
        while let Some((tick, command)) = replay.get(next) {
            if *tick > now {
                break;
            }
            world.queue(command.clone());
            next += 1;
        }
        world.tick();
        if now % 32 == 0 {
            progress((now - start) as f32 / span as f32);
        }
    }
    // Commandes mises en file au tick de la sauvegarde (pas encore appliquées).
    for (_, command) in &replay[next..] {
        world.queue(command.clone());
    }
    progress(1.0);
    Ok(Session { world, scenario: save.scenario.clone(), skip: save.skip, name: save.name.clone() })
}

/// Sauvegarde d'un monde à son tick courant.
#[must_use]
pub fn make_save(world: &World, scenario: &str, skip: usize, name: &str) -> SaveGame {
    SaveGame {
        scenario: scenario.to_owned(),
        name: name.to_owned(),
        saved_at: SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()),
        skip,
        tick: world.current_tick().raw(),
        rules: world.rules(),
        entries: world.journal().to_vec(),
    }
}

/// Écrit la sauvegarde d'un monde dans `dir` (un fichier par nom de
/// partie) ; renvoie le chemin du fichier.
///
/// # Errors
/// Dossier ou fichier impossible à écrire.
pub fn save_world(world: &World, scenario: &str, skip: usize, name: &str, dir: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let save = make_save(world, scenario, skip, name);
    let slug: String = name.chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    let path = dir.join(format!("{slug}.{SAVE_EXTENSION}"));
    // Écriture atomique : un fichier temporaire, puis renommage.
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, save.to_text())?;
    std::fs::rename(&tmp, &path)?;
    Ok(path)
}

impl Session {
    /// Sauvegarde de la partie à son tick courant.
    #[must_use]
    pub fn to_save(&self) -> SaveGame {
        make_save(&self.world, &self.scenario, self.skip, &self.name)
    }

    /// Écrit la sauvegarde dans `dir` ; renvoie le chemin du fichier.
    ///
    /// # Errors
    /// Dossier ou fichier impossible à écrire.
    pub fn save_to(&self, dir: &Path) -> std::io::Result<PathBuf> {
        save_world(&self.world, &self.scenario, self.skip, &self.name, dir)
    }
}

fn data_home() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn config_home() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Dossier des sauvegardes (`CITYMAYOR_SAVES` pour le surcharger).
#[must_use]
pub fn saves_dir() -> PathBuf {
    std::env::var_os("CITYMAYOR_SAVES").map_or_else(|| data_home().join("citymayor/saves"), PathBuf::from)
}

/// Sauvegardes lisibles de `dir`, la plus récente d'abord.
#[must_use]
pub fn list_saves(dir: &Path) -> Vec<(PathBuf, SaveGame)> {
    let mut saves: Vec<(PathBuf, SaveGame)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == SAVE_EXTENSION))
        .filter_map(|p| {
            let text = std::fs::read_to_string(&p).ok()?;
            SaveGame::from_text(&text).ok().map(|s| (p, s))
        })
        .collect();
    saves.sort_by(|a, b| b.1.saved_at.cmp(&a.1.saved_at).then_with(|| a.0.cmp(&b.0)));
    saves
}

/// Préréglage graphique. `Auto` choisit selon la carte graphique.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Quality {
    #[default]
    Auto,
    Low,
    Medium,
    High,
    Ultra,
}

impl Quality {
    pub const ALL: [Self; 5] = [Self::Auto, Self::Low, Self::Medium, Self::High, Self::Ultra];

    /// Nom dans le fichier de réglages et clé de texte (`quality-<nom>`).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Ultra => "ultra",
        }
    }

    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|q| q.name() == name)
    }

    /// Préréglage effectif : `Auto` devient `Low` sur une puce graphique
    /// intégrée (ou un rendu logiciel), `High` sur une carte dédiée.
    #[must_use]
    pub const fn resolve(self, integrated_gpu: bool) -> Self {
        match self {
            Self::Auto if integrated_gpu => Self::Low,
            Self::Auto => Self::High,
            other => other,
        }
    }
}

/// Ombres d'un préréglage : cascades, limite de la première (m), portée (m),
/// résolution de la carte d'ombres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowProfile {
    pub cascades: usize,
    pub first_far_m: f32,
    pub max_m: f32,
    pub map_size: usize,
}

/// Ce que coûte un préréglage, poste par poste.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GraphicsProfile {
    pub quality: Quality,
    pub shadows: Option<ShadowProfile>,
    /// Échantillons d'anticrénelage (1 = aucun).
    pub msaa: u32,
    /// Facteur des distances de détail des arbres : fin du modèle complet.
    pub tree_detail: f32,
    /// Facteur de la fin du modèle allégé (au-delà : silhouettes, deux
    /// plans par arbre). C'est le poste le plus coûteux sur une puce
    /// intégrée : des dizaines de cartes de feuillage superposées.
    pub reduced_tree_detail: f32,
    /// Les arbres au modèle allégé portent-ils une ombre ?
    pub distant_tree_shadows: bool,
    /// Sol : 0 = une lecture de texture par couche, 1 = deux échelles et
    /// roche triplanaire.
    pub terrain_detail: f32,
    /// Halo des lumières fortes (lampadaires, vitrines la nuit, soleil).
    pub bloom: bool,
    /// Occlusion ambiante en espace écran (recoins, pieds de murs).
    pub ssao: bool,
    /// Anticrénelage SMAA (l'occlusion ambiante exclut le MSAA).
    pub smaa: bool,
    /// Distance (m, caméra → centre d'un carré de ville) au-delà de laquelle
    /// les bâtiments passent au niveau de détail lointain.
    pub building_detail_m: f32,
    /// Véhicules en circulation au plus.
    pub vehicles: usize,
    /// Distance (m) du modèle complet des véhicules ; l'allégé va jusqu'au
    /// triple, le lointain jusqu'à `viewer::VEHICLE_RANGE`.
    pub vehicle_detail_m: f32,
    /// Piétons visibles au plus.
    pub pedestrians: usize,
    /// Distance (m) du modèle complet des piétons (`viewer::PERSON_RANGE`).
    pub pedestrian_detail_m: f32,
}

impl GraphicsProfile {
    #[must_use]
    pub fn of(quality: Quality) -> Self {
        let shadows = |cascades, first_far_m, max_m, map_size| Some(ShadowProfile { cascades, first_far_m, max_m, map_size });
        match quality {
            Quality::Low | Quality::Auto => Self {
                quality: Quality::Low,
                shadows: None,
                msaa: 1,
                tree_detail: 0.6,
                reduced_tree_detail: 0.3,
                distant_tree_shadows: false,
                terrain_detail: 0.0,
                building_detail_m: 260.0,
                vehicles: 250,
                vehicle_detail_m: 50.0,
                pedestrians: 150,
                pedestrian_detail_m: 30.0,
                bloom: false,
                ssao: false,
                smaa: false,
            },
            Quality::Medium => Self {
                quality,
                shadows: shadows(2, 150.0, 900.0, 1024),
                msaa: 1,
                bloom: true,
                ssao: false,
                smaa: true,
                tree_detail: 0.8,
                reduced_tree_detail: 0.6,
                distant_tree_shadows: false,
                terrain_detail: 1.0,
                building_detail_m: 360.0,
                vehicles: 600,
                vehicle_detail_m: 80.0,
                pedestrians: 400,
                pedestrian_detail_m: 40.0,
            },
            Quality::High => Self {
                quality,
                shadows: shadows(3, 180.0, 1_800.0, 2048),
                msaa: 1,
                bloom: true,
                ssao: true,
                smaa: true,
                tree_detail: 1.0,
                reduced_tree_detail: 1.0,
                distant_tree_shadows: false,
                terrain_detail: 1.0,
                building_detail_m: 480.0,
                vehicles: 1200,
                vehicle_detail_m: 120.0,
                pedestrians: 800,
                pedestrian_detail_m: 55.0,
            },
            Quality::Ultra => Self {
                quality,
                shadows: shadows(4, 180.0, 2_600.0, 4096),
                msaa: 1,
                bloom: true,
                ssao: true,
                smaa: true,
                tree_detail: 1.3,
                reduced_tree_detail: 1.3,
                distant_tree_shadows: true,
                terrain_detail: 1.0,
                building_detail_m: 700.0,
                vehicles: 2000,
                vehicle_detail_m: 180.0,
                pedestrians: 1500,
                pedestrian_detail_m: 80.0,
            },
        }
    }
}

/// Réglages du joueur.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub fullscreen: bool,
    pub quality: Quality,
    /// Cycle jour/nuit (sinon : début d'après-midi en permanence).
    pub day_night: bool,
    /// Taille de l'interface (%).
    pub ui_scale_percent: u16,
    pub language: String,
    /// Volume de la musique (%).
    pub music_percent: u8,
    /// Volume des ambiances (ville, nature, eau) (%).
    pub ambience_percent: u8,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            fullscreen: false,
            quality: Quality::Auto,
            day_night: true,
            ui_scale_percent: 100,
            language: city_i18n_default_language(),
            music_percent: 50,
            ambience_percent: 75,
        }
    }
}

fn city_i18n_default_language() -> String {
    "en".to_owned()
}

/// Volumes proposés (%).
pub const VOLUME_STEPS: [u8; 5] = [0, 25, 50, 75, 100];

/// Tailles d'interface proposées (%).
pub const UI_SCALES: [u16; 4] = [85, 100, 115, 130];

impl Settings {
    /// Fichier des réglages (`CITYMAYOR_CONFIG` pour le surcharger).
    #[must_use]
    pub fn path() -> PathBuf {
        std::env::var_os("CITYMAYOR_CONFIG").map_or_else(|| config_home().join("citymayor/settings.cfg"), PathBuf::from)
    }

    /// Lit les réglages (valeurs par défaut pour ce qui manque ou est illisible).
    #[must_use]
    pub fn load(path: &Path) -> Self {
        let mut settings = Self::default();
        let Ok(text) = std::fs::read_to_string(path) else { return settings };
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else { continue };
            let (key, value) = (key.trim(), value.trim());
            match key {
                "fullscreen" => settings.fullscreen = value == "true",
                "day_night" => settings.day_night = value != "false",
                "quality" => settings.quality = Quality::from_name(value).unwrap_or_default(),
                "ui_scale" => {
                    if let Ok(v) = value.parse::<u16>() {
                        settings.ui_scale_percent = v.clamp(UI_SCALES[0], UI_SCALES[UI_SCALES.len() - 1]);
                    }
                }
                "language" if !value.is_empty() => settings.language = value.to_owned(),
                "music" => {
                    if let Ok(v) = value.parse::<u8>() {
                        settings.music_percent = v.min(100);
                    }
                }
                "ambience" => {
                    if let Ok(v) = value.parse::<u8>() {
                        settings.ambience_percent = v.min(100);
                    }
                }
                _ => {}
            }
        }
        settings
    }

    /// Écrit les réglages.
    ///
    /// # Errors
    /// Dossier ou fichier impossible à écrire.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(
            path,
            format!(
                "# CityMayor settings\nfullscreen = {}\nquality = {}\nday_night = {}\nui_scale = {}\nlanguage = {}\nmusic = {}\nambience = {}\n",
                self.fullscreen,
                self.quality.name(),
                self.day_night,
                self.ui_scale_percent,
                self.language,
                self.music_percent,
                self.ambience_percent
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_core::{Command, Rect, ZoneType};

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("citymayor-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn saved_games_reload_identically() {
        let mut session = new_game("block", "Test town", 300, &mut |_| {}).unwrap();
        // Le joueur joue : zonage, impôts, puis encore du temps.
        session.world.queue(Command::ZoneRect { rect: Rect::new(10, 26, 50, 27), zone: ZoneType::Residential });
        session.world.queue(Command::SetTaxes { residential_percent: 12, business_percent: 8 });
        for _ in 0..500 {
            session.world.tick();
        }
        // Une commande encore en file au moment de la sauvegarde.
        session.world.queue(Command::ZoneRect { rect: Rect::new(10, 14, 50, 14), zone: ZoneType::Industrial });
        let dir = temp_dir("saves");
        let path = session.save_to(&dir).unwrap();
        assert!(path.ends_with("test-town.cmsave"));
        let listed = list_saves(&dir);
        assert_eq!(listed.len(), 1);
        let mut steps = 0;
        let mut loaded = load(&listed[0].1, &mut |_| steps += 1).unwrap();
        assert!(steps > 3, "la progression est rapportée");
        assert_eq!(loaded.world.snapshot(), session.world.snapshot());
        assert_eq!(loaded.world.journal(), session.world.journal());
        // Et la suite de la partie reste identique.
        for _ in 0..200 {
            loaded.world.tick();
            session.world.tick();
        }
        assert_eq!(loaded.world.snapshot(), session.world.snapshot());
        assert_eq!(loaded.world.treasury().tax_percent, [12, 8]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn version_1_saves_replay_with_their_own_rules() {
        let session = new_game("block", "Old town", 20, &mut |_| {}).unwrap();
        assert_eq!(session.world.rules(), sim_core::RULES);
        // Le même fichier, tel qu'écrit avant les règles 2.
        let text = session.to_save().to_text().replace(&format!("citymayor-save 2\nrules {}\n", sim_core::RULES), "citymayor-save 1\n");
        let loaded = load(&SaveGame::from_text(&text).unwrap(), &mut |_| {}).unwrap();
        assert_eq!(loaded.world.rules(), 1);
        assert_eq!(loaded.world.snapshot(), session.world.snapshot());
        // Réenregistrée, elle garde ses règles.
        assert_eq!(loaded.to_save().rules, 1);
        assert_eq!(load(&loaded.to_save(), &mut |_| {}).unwrap().world.rules(), 1);
    }

    #[test]
    fn demo_saves_from_before_electricity_and_water_still_load() {
        for rules in [
            sim_core::POWER_RULES - 1,
            sim_core::WATER_RULES - 1,
            sim_core::TRANSIT_RULES - 1,
            sim_core::TAXI_RULES - 1,
            sim_core::TRAM_RULES - 1,
            sim_core::RAIL_RULES - 1,
            sim_core::METRO_RULES - 1,
            sim_core::FERRY_RULES - 1,
            sim_core::AIR_RULES - 1,
            sim_core::FREIGHT_RULES - 1,
            sim_core::BRIDGE_RULES - 1,
            sim_core::HIGHWAY_RULES - 1,
            sim_core::RULES,
        ] {
            let mut world = scenario_with_rules("demo", rules).unwrap();
            world.set_rules(rules);
            let skip = world.journal().len();
            for _ in 0..200 {
                world.tick();
            }
            let loaded = load(&make_save(&world, "demo", skip, "Old demo"), &mut |_| {}).unwrap();
            assert_eq!(loaded.world.rules(), rules);
            assert_eq!(loaded.world.snapshot(), world.snapshot(), "règles {rules}");
            let expected = usize::from(rules >= sim_core::POWER_RULES)
                + 3 * usize::from(rules >= sim_core::WATER_RULES)
                + usize::from(rules >= sim_core::GARBAGE_RULES)
                + 2 * usize::from(rules >= sim_core::HEALTH_RULES)
                + 2 * usize::from(rules >= sim_core::POLICE_RULES)
                + usize::from(rules >= sim_core::FIRE_RULES)
                + 3 * usize::from(rules >= sim_core::EDUCATION_RULES)
                + usize::from(rules >= sim_core::TRANSIT_RULES)
                + 2 * usize::from(rules >= sim_core::TAXI_RULES)
                + usize::from(rules >= sim_core::TRAM_RULES)
                + 2 * usize::from(rules >= sim_core::RAIL_RULES)
                + 3 * usize::from(rules >= sim_core::METRO_RULES)
                + 2 * usize::from(rules >= sim_core::FERRY_RULES)
                + usize::from(rules >= sim_core::AIR_RULES)
                + 3 * usize::from(rules >= sim_core::FREIGHT_RULES);
            assert_eq!(loaded.world.services().len(), expected, "règles {rules}");
        }
    }

    #[test]
    fn chosen_maps_reload_identically() {
        for map in MapType::ALL {
            let mut session = new_game(&format!("{}:12", map.name()), "Town", 2, &mut |_| {}).unwrap();
            for _ in 0..20 {
                session.world.tick();
            }
            let loaded = load(&session.to_save(), &mut |_| {}).unwrap();
            assert_eq!(loaded.world.terrain(), session.world.terrain());
            assert_eq!(loaded.world.snapshot(), session.world.snapshot());
        }
        assert!(scenario("coast:3:77").is_none());
        assert!(scenario("coast:").is_none() && scenario("moon:3").is_none());
    }

    #[test]
    fn large_maps_reload_with_their_land() {
        let name = map_scenario(MapType::Valley, 4, true);
        // Une carte déjà prévisualisée sert telle quelle, une seule fois,
        // avec ou sans paliers.
        remember(map_scenario(MapType::Valley, 4, false), crate::scene::large_map_world(MapType::Valley, 4));
        let mut session = new_game(&name, "Town", 2, &mut |_| {}).unwrap();
        assert!(remembered(&map_scenario(MapType::Valley, 4, false)).is_none());
        assert!(session.world.progression().is_none(), "tout est débloqué");
        let row = (0..16).find(|r| session.world.check_parcel(4, *r).is_ok()).unwrap();
        session.world.queue(Command::BuyLand { column: 4, row });
        session.world.tick();
        // Un barrage et sa retenue aussi.
        let (from, to) = crate::scene::dam_site(&session.world).unwrap();
        session.world.queue(Command::BuildDam { from, to });
        session.world.tick();
        assert_eq!(session.world.dams().len(), 1);
        // Et une ligne haute tension qui sort de la carte.
        let from = sim_core::Point::new(sim_core::Fixed::from_int(10), sim_core::Fixed::from_int(300));
        let to = sim_core::Point::new(sim_core::Fixed::from_int(200), sim_core::Fixed::from_int(320));
        session.world.queue(Command::BuildPowerLine { from, to });
        session.world.tick();
        assert_eq!(session.world.power_lines().len(), 1);
        let loaded = load(&session.to_save(), &mut |_| {}).unwrap();
        assert!(loaded.world.territory().unwrap().owns(4, row));
        assert_eq!(loaded.world.territory(), session.world.territory());
        assert_eq!(loaded.world.dams(), session.world.dams());
        assert_eq!(loaded.world.power_lines(), session.world.power_lines());
        assert_eq!(loaded.world.terrain(), session.world.terrain());
        assert_eq!(loaded.world.snapshot(), session.world.snapshot());
    }

    #[test]
    fn new_maps_start_at_the_founding_milestone() {
        let name = map_scenario(MapType::Valley, 3, false);
        let mut session = new_game(&name, "Town", 2, &mut |_| {}).unwrap();
        let progression = session.world.progression().expect("paliers actifs");
        assert_eq!((progression.milestone(), progression.xp()), (0, 0), "l'autoroute de départ ne rapporte rien");
        let row = (0..16).find(|r| session.world.check_parcel(4, *r) != Err(sim_core::LandError::NotAdjacent)).unwrap();
        session.world.queue(Command::BuyLand { column: 4, row });
        session.world.queue(Command::SetTaxes { residential_percent: 14, business_percent: 14 });
        let rejected: Vec<_> = session.world.tick().rejects().cloned().collect();
        assert_eq!(
            rejected,
            [Command::BuyLand { column: 4, row }, Command::SetTaxes { residential_percent: 14, business_percent: 14 }]
                .map(|c| { sim_core::CommandError::Locked { milestone: session.world.locked(&c).unwrap() } })
        );
        for _ in 0..500 {
            session.world.tick();
        }
        // Le rejeu retrouve les mêmes refus et la même progression.
        let loaded = load(&session.to_save(), &mut |_| {}).unwrap();
        assert_eq!(loaded.world.progression(), session.world.progression());
        assert_eq!(loaded.world.snapshot(), session.world.snapshot());
        assert_eq!(loaded.world.territory(), session.world.territory());
        // Une partie d'avant les paliers se rejoue sans eux.
        let mut old = scenario_with_rules(&name, sim_core::PROGRESSION_RULES - 1).unwrap();
        old.set_rules(sim_core::PROGRESSION_RULES - 1);
        old.tick();
        assert!(old.progression().is_none());
        let paced = scenario_with_rules(&name, sim_core::PROGRESSION_RULES).unwrap();
        assert_eq!(old.journal().len() + 1, paced.journal().len());
        assert!(scenario("valley:3:free").is_none() && scenario("valley:3:1024:free:free").is_none());
    }

    #[test]
    fn new_games_never_share_a_name() {
        assert_eq!(free_name("My city", &[]), "My city");
        let taken = ["My city".to_owned(), "My city 2".to_owned()];
        assert_eq!(free_name("My city", &taken), "My city 3");
    }

    #[test]
    fn presets_scale_their_costs() {
        assert_eq!(Quality::Auto.resolve(true), Quality::Low);
        assert_eq!(Quality::Auto.resolve(false), Quality::High);
        assert_eq!(Quality::Ultra.resolve(true), Quality::Ultra);
        let profiles: Vec<_> = [Quality::Low, Quality::Medium, Quality::High, Quality::Ultra].map(GraphicsProfile::of).into();
        assert!(profiles[0].shadows.is_none() && profiles[0].msaa == 1 && !profiles[0].bloom);
        // L'occlusion ambiante de Bevy exige l'absence de MSAA.
        assert!(profiles.iter().all(|p| !p.ssao || p.msaa == 1));
        for w in profiles.windows(2) {
            assert!(w[1].tree_detail >= w[0].tree_detail);
            assert!(w[1].reduced_tree_detail >= w[0].reduced_tree_detail);
            assert!(w[1].building_detail_m > w[0].building_detail_m);
            let cascades = |p: &GraphicsProfile| p.shadows.map_or(0, |s| s.cascades);
            assert!(cascades(&w[1]) >= cascades(&w[0]));
        }
        for q in Quality::ALL {
            assert_eq!(Quality::from_name(q.name()), Some(q));
        }
    }

    #[test]
    fn settings_round_trip_and_survive_garbage() {
        let dir = temp_dir("settings");
        let path = dir.join("settings.cfg");
        assert_eq!(Settings::load(&path), Settings::default());
        let custom = Settings {
            fullscreen: true,
            quality: Quality::Medium,
            day_night: false,
            ui_scale_percent: 115,
            language: "en".into(),
            music_percent: 25,
            ambience_percent: 0,
        };
        custom.save(&path).unwrap();
        assert_eq!(Settings::load(&path), custom);
        std::fs::write(&path, "ui_scale = 9999\nnonsense\nquality = maybe\n").unwrap();
        let read = Settings::load(&path);
        assert_eq!(read.ui_scale_percent, 130);
        assert_eq!(read.quality, Quality::Auto);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

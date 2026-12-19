//! Journal des commandes et sauvegardes par rejeu.
//!
//! La simulation est déterministe : une partie est entièrement décrite par
//! son **scénario** de départ (nom connu de l'hôte, ex. `demo`), la liste des
//! commandes reçues avec leur tick, et le tick atteint. Sauvegarder, c'est
//! écrire ce journal ; charger, c'est reconstruire le scénario et rejouer.
//! Le fichier reste petit (quelques kilo-octets), lisible, et ne dépend
//! d'aucune bibliothèque de sérialisation.
//!
//! Limite assumée : le chargement coûte le temps de rejouer la partie (une
//! partie d'une heure se rejoue en quelques dizaines de secondes). Une
//! sauvegarde par instantané viendra avec l'étape « production ».
//!
//! # Format (texte, une entrée par ligne)
//! ```text
//! citymayor-save 2
//! rules 2
//! scenario demo
//! name My city
//! saved-at 1795712912
//! skip 412
//! tick 36000
//! cmd 0 road 1234 5678 9012 3456 0 0 0 0 1 1 50 1
//! ```

use crate::command::{Command, Rect, RoadPiece};
use crate::fixed::Fixed;
use crate::ids::SegmentId;
use crate::paint::{PaintStroke, Surface};
use crate::road::{Point, RoadClass, RoadSpec};
use crate::service::ServiceKind;
use crate::terraform::{BrushKind, MAX_STROKE_POINTS, TerrainStroke};
use crate::zone_shape::{MAX_ZONE_CORNERS, ZoneShape};
use crate::zoning::ZoneType;

/// Version du format de sauvegarde. La version 1 n'a pas de ligne `rules` :
/// ses parties suivent les règles 1 (`crate::world::RULES`).
pub const SAVE_VERSION: u32 = 2;

/// Partie sauvegardée.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveGame {
    /// Scénario de départ (reconstruit par l'hôte).
    pub scenario: String,
    /// Nom donné à la partie.
    pub name: String,
    /// Horodatage Unix de la sauvegarde (secondes).
    pub saved_at: u64,
    /// Entrées du journal produites par le scénario lui-même : déjà
    /// rejouées en le reconstruisant, à ne pas rejouer une seconde fois.
    pub skip: usize,
    /// Tick atteint.
    pub tick: u64,
    /// Règles de la partie (`World::rules`), à rétablir avant le rejeu.
    pub rules: u32,
    /// Journal complet : `(tick de mise en file, commande)`.
    pub entries: Vec<(u64, Command)>,
}

impl SaveGame {
    /// Texte du fichier.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut out = format!(
            "citymayor-save {SAVE_VERSION}\nrules {}\nscenario {}\nname {}\nsaved-at {}\nskip {}\ntick {}\n",
            self.rules,
            self.scenario,
            self.name.replace('\n', " "),
            self.saved_at,
            self.skip,
            self.tick
        );
        for (tick, command) in &self.entries {
            out.push_str(&format!("cmd {tick} {}\n", encode(command)));
        }
        out
    }

    /// Lit un fichier de sauvegarde.
    ///
    /// # Errors
    /// En-tête absent, version inconnue, ligne illisible.
    pub fn from_text(text: &str) -> Result<Self, String> {
        let mut lines = text.lines();
        let header = lines.next().ok_or("fichier vide")?;
        let version = header.strip_prefix("citymayor-save ").ok_or("pas une sauvegarde CityMayor")?;
        let version = version.trim().parse::<u32>().map_err(|e| e.to_string())?;
        if !(1..=SAVE_VERSION).contains(&version) {
            return Err(format!("version de sauvegarde inconnue : {version}"));
        }
        let mut save = SaveGame { scenario: String::new(), name: String::new(), saved_at: 0, skip: 0, tick: 0, rules: 1, entries: Vec::new() };
        let mut rules = None;
        for line in lines {
            let (key, rest) = line.split_once(' ').unwrap_or((line, ""));
            match key {
                "scenario" => save.scenario = rest.to_owned(),
                "name" => save.name = rest.to_owned(),
                "saved-at" => save.saved_at = rest.parse().map_err(|e| format!("saved-at : {e}"))?,
                "skip" => save.skip = rest.parse().map_err(|e| format!("skip : {e}"))?,
                "tick" => save.tick = rest.parse().map_err(|e| format!("tick : {e}"))?,
                "rules" if version >= 2 => rules = Some(rest.parse().map_err(|e| format!("rules : {e}"))?),
                "cmd" => {
                    let (tick, command) = rest.split_once(' ').ok_or("commande sans tick")?;
                    save.entries.push((tick.parse().map_err(|e| format!("tick de commande : {e}"))?, decode(command)?));
                }
                "" => {}
                other => return Err(format!("ligne inconnue : {other}")),
            }
        }
        if save.scenario.is_empty() {
            return Err("scénario absent".into());
        }
        if version >= 2 {
            save.rules = rules.ok_or("règles absentes")?;
        }
        if !(1..=crate::world::RULES).contains(&save.rules) {
            return Err(format!("règles inconnues : {}", save.rules));
        }
        if save.skip > save.entries.len() {
            return Err("journal tronqué".into());
        }
        Ok(save)
    }
}

fn zone_index(zone: ZoneType) -> u8 {
    zone as u8
}

fn zone_from(index: i64) -> Result<ZoneType, String> {
    ZoneType::ALL.iter().copied().find(|z| i64::from(*z as u8) == index).ok_or_else(|| format!("zone inconnue : {index}"))
}

fn class_index(class: RoadClass) -> i64 {
    RoadClass::ALL.iter().position(|c| *c == class).unwrap_or(0) as i64
}

fn class_from(index: i64) -> Result<RoadClass, String> {
    usize::try_from(index).ok().and_then(|i| RoadClass::ALL.get(i).copied()).ok_or_else(|| format!("classe de route inconnue : {index}"))
}

fn spec_fields(spec: RoadSpec) -> [i64; 4] {
    // Drapeaux du profil (règles 32) au-dessus de la classe : les anciens
    // journaux (sans drapeaux) s'écrivent et se relisent à l'identique.
    [i64::from(spec.forward_lanes), i64::from(spec.backward_lanes), i64::from(spec.speed_kph), class_index(spec.class) + i64::from(spec.features.0) * 256]
}

fn point_fields(p: Point) -> [i64; 2] {
    [p.x.raw(), p.y.raw()]
}

/// Commande → texte (`mot-clé` puis entiers).
#[must_use]
pub fn encode(command: &Command) -> String {
    let join = |name: &str, fields: &[i64]| {
        let mut s = name.to_owned();
        for f in fields {
            s.push(' ');
            s.push_str(&f.to_string());
        }
        s
    };
    let rect = |r: &Rect| [i64::from(r.min_x), i64::from(r.min_y), i64::from(r.max_x), i64::from(r.max_y)];
    match command {
        Command::ZoneRect { rect: r, zone } => join("zone", &[&rect(r)[..], &[i64::from(zone_index(*zone))]].concat()),
        Command::ZoneShape { shape, zone } => {
            let (name, radius, points) = match shape {
                ZoneShape::Polygon { corners } => ("zone-polygon", None, corners),
                ZoneShape::Brush { radius_m, points } => ("zone-brush", Some(i64::from(*radius_m)), points),
            };
            let head = std::iter::once(i64::from(zone_index(*zone))).chain(radius);
            join(name, &head.chain(points.iter().flat_map(|p| point_fields(*p))).collect::<Vec<_>>())
        }
        Command::BulldozeRect { rect: r } => join("bulldoze", &rect(r)),
        Command::BuildRoad { from, to, spec } => join("road", &[&point_fields(*from)[..], &point_fields(*to)[..], &spec_fields(*spec)[..]].concat()),
        Command::BuildCurve { from, to, from_handle, to_handle, spec } => join(
            "curve",
            &[&point_fields(*from)[..], &point_fields(*to)[..], &point_fields(*from_handle)[..], &point_fields(*to_handle)[..], &spec_fields(*spec)[..]]
                .concat(),
        ),
        Command::BuildRoadAt { from, to, from_handle, to_handle, spec, elevation } => join(
            "road-at",
            &[
                &point_fields(*from)[..],
                &point_fields(*to)[..],
                &point_fields(*from_handle)[..],
                &point_fields(*to_handle)[..],
                &spec_fields(*spec)[..],
                &[elevation[0].raw(), elevation[1].raw()],
            ]
            .concat(),
        ),
        Command::BuildRoundabout { center, radius_m, spec, island } => {
            join("roundabout", &[&point_fields(*center)[..], &[radius_m.raw()], &spec_fields(*spec)[..], &[i64::from(island.code())]].concat())
        }
        Command::BulldozeRoad { segment } => join("bulldoze-road", &[i64::from(segment.raw())]),
        Command::ReplaceRoad { segment, spec } => join("replace-road", &[&[i64::from(segment.raw())][..], &spec_fields(*spec)[..]].concat()),
        Command::BuildRoadGrid { lines, spec } => {
            let points = lines.iter().flat_map(|(a, b)| point_fields(*a).into_iter().chain(point_fields(*b)));
            join("road-grid", &spec_fields(*spec).into_iter().chain(points).collect::<Vec<_>>())
        }
        Command::BuildRoads { pieces } => {
            let fields: Vec<i64> = pieces
                .iter()
                .flat_map(|r| {
                    [point_fields(r.from), point_fields(r.to), point_fields(r.from_handle), point_fields(r.to_handle)]
                        .concat()
                        .into_iter()
                        .chain(spec_fields(r.spec))
                })
                .collect();
            join("roads", &fields)
        }
        Command::SetTaxes { residential_percent, business_percent } => join("taxes", &[i64::from(*residential_percent), i64::from(*business_percent)]),
        Command::Terraform { stroke } => {
            let kind = BrushKind::ALL.iter().position(|k| *k == stroke.kind).unwrap_or(0) as i64;
            let points: Vec<i64> = stroke.points.iter().flat_map(|p| point_fields(*p)).collect();
            join("terrain", &[&[kind, i64::from(stroke.radius_m), i64::from(stroke.strength)], &points[..]].concat())
        }
        Command::Paint { stroke } => {
            let surface = stroke.surface.and_then(|s| Surface::ALL.iter().position(|k| *k == s)).map_or(0, |i| i as i64 + 1);
            let points: Vec<i64> = stroke.points.iter().flat_map(|p| point_fields(*p)).collect();
            join("paint", &[&[surface, i64::from(stroke.radius_m)], &points[..]].concat())
        }
        Command::BuyLand { column, row } => join("buy-land", &[i64::from(*column), i64::from(*row)]),
        Command::BuildDam { from, to } => join("dam", &[&point_fields(*from)[..], &point_fields(*to)[..]].concat()),
        Command::RemoveDam { id } => join("remove-dam", &[i64::from(*id)]),
        // Le genre est un nom : la liste peut changer d'ordre sans casser les parties.
        Command::BuildService { kind, at } => join(&format!("service-{}", kind.slug()), &point_fields(*at)),
        Command::RemoveService { id } => join("remove-service", &[i64::from(*id)]),
        Command::BuildModule { service, module } => join(&format!("module-{}", module.slug()), &[i64::from(*service)]),
        Command::RemoveModule { service, module } => join(&format!("remove-module-{}", module.slug()), &[i64::from(*service)]),
        Command::BuildPowerLine { from, to } => join("power-line", &[&point_fields(*from)[..], &point_fields(*to)[..]].concat()),
        Command::RemovePowerLine { id } => join("remove-power-line", &[i64::from(*id)]),
        Command::Undo => "undo".to_owned(),
        Command::SetRoadConstruction { enabled } => join("road-works", &[i64::from(*enabled)]),
        Command::SetRoadPrices { enabled } => join("road-prices", &[i64::from(*enabled)]),
        Command::SetProgression { enabled } => join("progression", &[i64::from(*enabled)]),
        Command::DevelopService { kind } => format!("develop-{}", kind.slug()),
        Command::DevelopUpgrade { upgrade } => format!("upgrade-{}", upgrade.slug()),
        Command::BuildBusStop { at } => join("bus-stop", &point_fields(*at)),
        Command::RemoveBusStop { id } => join("remove-bus-stop", &[i64::from(*id)]),
        Command::CreateLine { stops } => join("line", &stops.iter().map(|s| i64::from(*s)).collect::<Vec<_>>()),
        Command::SetLine { id, color, buses, fare_cents, articulated } => {
            join("set-line", &[i64::from(*id), i64::from(*color), i64::from(*buses), i64::from(*fare_cents), i64::from(*articulated)])
        }
        Command::RemoveLine { id } => join("remove-line", &[i64::from(*id)]),
        Command::BuildTaxiStand { at } => join("taxi-stand", &point_fields(*at)),
        Command::SetTaxiFare { km_cents } => join("taxi-fare", &[i64::from(*km_cents)]),
        Command::LayTramTracks { at, on } => {
            let [x, y] = point_fields(*at);
            join("tram-tracks", &[x, y, i64::from(*on)])
        }
        Command::BuildTramStop { at } => join("tram-stop", &point_fields(*at)),
        Command::SetCoaches { station, departures, fare_cents } => join("coaches", &[i64::from(*station), i64::from(*departures), i64::from(*fare_cents)]),
        Command::BuildRail { from, via, to, elevated } => {
            let mut fields = Vec::with_capacity(7);
            for p in [from, via, to] {
                fields.extend(point_fields(*p));
            }
            fields.push(i64::from(*elevated));
            join("rail", &fields)
        }
        Command::RemoveRail { at } => join("remove-rail", &point_fields(*at)),
        Command::SetTrains { station, departures, fare_cents } => join("trains", &[i64::from(*station), i64::from(*departures), i64::from(*fare_cents)]),
        Command::BuildMetro { from, via, to, level } => {
            let mut fields = Vec::with_capacity(7);
            for p in [from, via, to] {
                fields.extend(point_fields(*p));
            }
            fields.push(i64::from(level.code()));
            join("metro", &fields)
        }
        Command::RemoveMetro { at } => join("remove-metro", &point_fields(*at)),
        Command::BuildFerryPier { at } => join("ferry-pier", &point_fields(*at)),
        Command::SetShips { port, departures, fare_cents } => join("ships", &[i64::from(*port), i64::from(*departures), i64::from(*fare_cents)]),
        Command::SetFlights { airport, departures, fare_cents } => join("flights", &[i64::from(*airport), i64::from(*departures), i64::from(*fare_cents)]),
        Command::SetFreight { terminal, trips } => join("freight", &[i64::from(*terminal), i64::from(*trips)]),
        Command::SetJunction { at, setting } => {
            let [x, y] = point_fields(*at);
            join("junction", &[x, y, i64::from(setting.mode.index()), i64::from(setting.flags())])
        }
    }
}

/// Texte → commande.
///
/// # Errors
/// Mot-clé inconnu, nombre de champs incorrect, valeur hors bornes.
pub fn decode(text: &str) -> Result<Command, String> {
    let mut parts = text.split_whitespace();
    let name = parts.next().ok_or("commande vide")?;
    let f: Vec<i64> = parts.map(|p| p.parse::<i64>().map_err(|e| format!("{p} : {e}"))).collect::<Result<_, _>>()?;
    let need = |n: usize| if f.len() == n { Ok(()) } else { Err(format!("{name} : {n} champs attendus, {} reçus", f.len())) };
    let u32_of = |v: i64| u32::try_from(v).map_err(|_| format!("valeur hors bornes : {v}"));
    let u8_of = |v: i64| u8::try_from(v).map_err(|_| format!("valeur hors bornes : {v}"));
    let rect = |s: &[i64]| -> Result<Rect, String> { Ok(Rect::new(u32_of(s[0])?, u32_of(s[1])?, u32_of(s[2])?, u32_of(s[3])?)) };
    let point = |s: &[i64]| Point::new(Fixed::from_raw(s[0]), Fixed::from_raw(s[1]));
    let spec = |s: &[i64]| -> Result<RoadSpec, String> {
        Ok(RoadSpec {
            forward_lanes: u8_of(s[0])?,
            backward_lanes: u8_of(s[1])?,
            speed_kph: u16::try_from(s[2]).map_err(|_| format!("vitesse hors bornes : {}", s[2]))?,
            class: class_from(s[3] & 0xff)?,
            features: {
                let bits = u16::try_from(s[3] >> 8).map_err(|_| format!("profil hors bornes : {}", s[3]))?;
                if bits & !crate::road::RoadFeatures::ALL.0 != 0 {
                    return Err(format!("profil inconnu : {bits}"));
                }
                crate::road::RoadFeatures(bits)
            },
        })
    };
    Ok(match name {
        "zone" => {
            need(5)?;
            Command::ZoneRect { rect: rect(&f)?, zone: zone_from(f[4])? }
        }
        "zone-polygon" => {
            if f.len() < 7 || f.len() % 2 == 0 || f.len() > 1 + 2 * MAX_ZONE_CORNERS {
                return Err(format!("zone-polygon : {} champs", f.len()));
            }
            Command::ZoneShape { shape: ZoneShape::Polygon { corners: f[1..].chunks_exact(2).map(point).collect() }, zone: zone_from(f[0])? }
        }
        "zone-brush" => {
            if f.len() < 4 || f.len() % 2 != 0 || f.len() > 2 + 2 * MAX_STROKE_POINTS {
                return Err(format!("zone-brush : {} champs", f.len()));
            }
            let radius_m = u16::try_from(f[1]).map_err(|_| format!("rayon hors bornes : {}", f[1]))?;
            Command::ZoneShape { shape: ZoneShape::Brush { radius_m, points: f[2..].chunks_exact(2).map(point).collect() }, zone: zone_from(f[0])? }
        }
        "bulldoze" => {
            need(4)?;
            Command::BulldozeRect { rect: rect(&f)? }
        }
        "road" => {
            need(8)?;
            Command::BuildRoad { from: point(&f[0..2]), to: point(&f[2..4]), spec: spec(&f[4..8])? }
        }
        "curve" => {
            need(12)?;
            Command::BuildCurve { from: point(&f[0..2]), to: point(&f[2..4]), from_handle: point(&f[4..6]), to_handle: point(&f[6..8]), spec: spec(&f[8..12])? }
        }
        "road-at" => {
            need(14)?;
            Command::BuildRoadAt {
                from: point(&f[0..2]),
                to: point(&f[2..4]),
                from_handle: point(&f[4..6]),
                to_handle: point(&f[6..8]),
                spec: spec(&f[8..12])?,
                elevation: [Fixed::from_raw(f[12]), Fixed::from_raw(f[13])],
            }
        }
        "roundabout" => {
            if f.len() != 8 {
                need(7)?;
            }
            // L'îlot (8e champ) vient des règles 42 ; avant, une pelouse.
            let island = match f.get(7) {
                Some(code) => crate::road::RoundaboutIsland::from_code(u8_of(*code)?).ok_or_else(|| format!("îlot inconnu : {code}"))?,
                None => crate::road::RoundaboutIsland::Lawn,
            };
            Command::BuildRoundabout { center: point(&f[0..2]), radius_m: Fixed::from_raw(f[2]), spec: spec(&f[3..7])?, island }
        }
        "bulldoze-road" => {
            need(1)?;
            Command::BulldozeRoad { segment: SegmentId::new(u32_of(f[0])?) }
        }
        "replace-road" => {
            need(5)?;
            Command::ReplaceRoad { segment: SegmentId::new(u32_of(f[0])?), spec: spec(&f[1..5])? }
        }
        "road-grid" => {
            if f.len() < 8 || (f.len() - 4) % 4 != 0 {
                return Err(format!("road-grid : {} champs", f.len()));
            }
            Command::BuildRoadGrid { lines: f[4..].chunks_exact(4).map(|c| (point(&c[0..2]), point(&c[2..4]))).collect(), spec: spec(&f[0..4])? }
        }
        "roads" => {
            if f.is_empty() || f.len() % 12 != 0 {
                return Err(format!("roads : {} champs", f.len()));
            }
            let pieces = f
                .chunks_exact(12)
                .map(|c| {
                    Ok(RoadPiece {
                        from: point(&c[0..2]),
                        to: point(&c[2..4]),
                        from_handle: point(&c[4..6]),
                        to_handle: point(&c[6..8]),
                        spec: spec(&c[8..12])?,
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            Command::BuildRoads { pieces }
        }
        "taxes" => {
            need(2)?;
            Command::SetTaxes { residential_percent: u8_of(f[0])?, business_percent: u8_of(f[1])? }
        }
        "terrain" => {
            if f.len() < 5 || f.len() % 2 == 0 || f.len() > 3 + 2 * MAX_STROKE_POINTS {
                return Err(format!("terrain : {} champs", f.len()));
            }
            let kind = usize::try_from(f[0]).ok().and_then(|i| BrushKind::ALL.get(i).copied()).ok_or_else(|| format!("pinceau inconnu : {}", f[0]))?;
            let radius_m = u16::try_from(f[1]).map_err(|_| format!("rayon hors bornes : {}", f[1]))?;
            Command::Terraform { stroke: TerrainStroke { kind, radius_m, strength: u8_of(f[2])?, points: f[3..].chunks_exact(2).map(point).collect() } }
        }
        "paint" => {
            if f.len() < 4 || f.len() % 2 != 0 || f.len() > 2 + 2 * MAX_STROKE_POINTS {
                return Err(format!("paint : {} champs", f.len()));
            }
            let surface = match usize::try_from(f[0]).map_err(|_| format!("revêtement inconnu : {}", f[0]))? {
                0 => None,
                i => Some(*Surface::ALL.get(i - 1).ok_or_else(|| format!("revêtement inconnu : {i}"))?),
            };
            let radius_m = u16::try_from(f[1]).map_err(|_| format!("rayon hors bornes : {}", f[1]))?;
            Command::Paint { stroke: PaintStroke { surface, radius_m, points: f[2..].chunks_exact(2).map(point).collect() } }
        }
        "buy-land" => {
            need(2)?;
            Command::BuyLand { column: u32_of(f[0])?, row: u32_of(f[1])? }
        }
        "dam" => {
            need(4)?;
            Command::BuildDam { from: point(&f[0..2]), to: point(&f[2..4]) }
        }
        "remove-dam" => {
            need(1)?;
            Command::RemoveDam { id: u32_of(f[0])? }
        }
        "remove-service" => {
            need(1)?;
            Command::RemoveService { id: u32_of(f[0])? }
        }
        "power-line" => {
            need(4)?;
            Command::BuildPowerLine { from: point(&f[0..2]), to: point(&f[2..4]) }
        }
        "remove-power-line" => {
            need(1)?;
            Command::RemovePowerLine { id: u32_of(f[0])? }
        }
        upgrade if upgrade.starts_with("upgrade-") => {
            need(0)?;
            let slug = &upgrade["upgrade-".len()..];
            Command::DevelopUpgrade { upgrade: crate::progression::Upgrade::from_slug(slug).ok_or_else(|| format!("amélioration inconnue : {slug}"))? }
        }
        "bus-stop" => {
            need(2)?;
            Command::BuildBusStop { at: point(&f[0..2]) }
        }
        "remove-bus-stop" => {
            need(1)?;
            Command::RemoveBusStop { id: u32_of(f[0])? }
        }
        "line" => {
            // Une ligne refusée par la simulation reste au journal : on la
            // relit telle quelle (même vide), dans une borne raisonnable.
            if f.len() > 1_000 {
                return Err(format!("line : {} champs", f.len()));
            }
            Command::CreateLine { stops: f.iter().map(|v| u32_of(*v)).collect::<Result<_, _>>()? }
        }
        "set-line" => {
            need(5)?;
            Command::SetLine {
                id: u32_of(f[0])?,
                color: u8_of(f[1])?,
                buses: u8_of(f[2])?,
                fare_cents: u16::try_from(f[3]).map_err(|_| format!("prix hors bornes : {}", f[3]))?,
                articulated: f[4] != 0,
            }
        }
        "remove-line" => {
            need(1)?;
            Command::RemoveLine { id: u32_of(f[0])? }
        }
        "tram-tracks" => {
            need(3)?;
            Command::LayTramTracks { at: point(&f[0..2]), on: f[2] != 0 }
        }
        "tram-stop" => {
            need(2)?;
            Command::BuildTramStop { at: point(&f[0..2]) }
        }
        "taxi-stand" => {
            need(2)?;
            Command::BuildTaxiStand { at: point(&f[0..2]) }
        }
        "taxi-fare" => {
            need(1)?;
            Command::SetTaxiFare { km_cents: u16::try_from(f[0]).map_err(|_| format!("prix hors bornes : {}", f[0]))? }
        }
        "coaches" => {
            need(3)?;
            Command::SetCoaches {
                station: u32_of(f[0])?,
                departures: u8_of(f[1])?,
                fare_cents: u16::try_from(f[2]).map_err(|_| format!("prix hors bornes : {}", f[2]))?,
            }
        }
        "rail" => {
            need(7)?;
            Command::BuildRail { from: point(&f[0..2]), via: point(&f[2..4]), to: point(&f[4..6]), elevated: f[6] != 0 }
        }
        "metro" => {
            need(7)?;
            let level = u8::try_from(f[6]).ok().and_then(crate::rail::TrackLevel::from_code).ok_or_else(|| format!("niveau inconnu : {}", f[6]))?;
            Command::BuildMetro { from: point(&f[0..2]), via: point(&f[2..4]), to: point(&f[4..6]), level }
        }
        "remove-metro" => {
            need(2)?;
            Command::RemoveMetro { at: point(&f[0..2]) }
        }
        "ferry-pier" => {
            need(2)?;
            Command::BuildFerryPier { at: point(&f[0..2]) }
        }
        "ships" => {
            need(3)?;
            Command::SetShips {
                port: u32_of(f[0])?,
                departures: u8_of(f[1])?,
                fare_cents: u16::try_from(f[2]).map_err(|_| format!("prix hors bornes : {}", f[2]))?,
            }
        }
        "flights" => {
            need(3)?;
            Command::SetFlights {
                airport: u32_of(f[0])?,
                departures: u8_of(f[1])?,
                fare_cents: u16::try_from(f[2]).map_err(|_| format!("prix hors bornes : {}", f[2]))?,
            }
        }
        "freight" => {
            need(2)?;
            Command::SetFreight { terminal: u32_of(f[0])?, trips: u8_of(f[1])? }
        }
        "junction" => {
            need(4)?;
            let mode = crate::road::JunctionMode::from_index(u8_of(f[2])?).ok_or_else(|| format!("régime inconnu : {}", f[2]))?;
            // Drapeaux : passages piétons (règles 34), voies de tourne et
            // gauche interdite (règles 35).
            let flags = u8::try_from(f[3]).ok().filter(|f| *f < 8).ok_or_else(|| format!("drapeaux de carrefour : {}", f[3]))?;
            Command::SetJunction { at: point(&f[0..2]), setting: crate::road::JunctionSetting::with_flags(mode, flags) }
        }
        "remove-rail" => {
            need(2)?;
            Command::RemoveRail { at: point(&f[0..2]) }
        }
        "trains" => {
            need(3)?;
            Command::SetTrains {
                station: u32_of(f[0])?,
                departures: u8_of(f[1])?,
                fare_cents: u16::try_from(f[2]).map_err(|_| format!("prix hors bornes : {}", f[2]))?,
            }
        }
        develop if develop.starts_with("develop-") => {
            need(0)?;
            let slug = &develop["develop-".len()..];
            Command::DevelopService { kind: ServiceKind::from_slug(slug).ok_or_else(|| format!("service inconnu : {slug}"))? }
        }
        module if module.starts_with("module-") || module.starts_with("remove-module-") => {
            need(1)?;
            let slug = module.trim_start_matches("remove-").trim_start_matches("module-");
            let parsed = crate::module::ServiceModule::from_slug(slug).ok_or_else(|| format!("module inconnu : {slug}"))?;
            let service = u32_of(f[0])?;
            if module.starts_with("remove-") { Command::RemoveModule { service, module: parsed } } else { Command::BuildModule { service, module: parsed } }
        }
        service if service.starts_with("service-") => {
            need(2)?;
            let slug = &service["service-".len()..];
            let kind = ServiceKind::from_slug(slug).ok_or_else(|| format!("service inconnu : {slug}"))?;
            Command::BuildService { kind, at: point(&f[0..2]) }
        }
        "undo" => {
            need(0)?;
            Command::Undo
        }
        "road-works" => {
            need(1)?;
            Command::SetRoadConstruction { enabled: f[0] != 0 }
        }
        "road-prices" => {
            need(1)?;
            Command::SetRoadPrices { enabled: f[0] != 0 }
        }
        "progression" => {
            need(1)?;
            Command::SetProgression { enabled: f[0] != 0 }
        }
        other => return Err(format!("commande inconnue : {other}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples() -> Vec<Command> {
        let p = |x: i64, y: i64| Point::new(Fixed::from_raw(x), Fixed::from_raw(y));
        vec![
            Command::ZoneRect { rect: Rect::new(1, 2, 30, 40), zone: ZoneType::Commercial },
            Command::ZoneShape { shape: ZoneShape::Polygon { corners: vec![p(1, -2), p(65_536, 9), p(7, 65_536)] }, zone: ZoneType::Residential },
            Command::ZoneShape { shape: ZoneShape::Brush { radius_m: 12, points: vec![p(1, -2), p(5, 6)] }, zone: ZoneType::Unzoned },
            Command::BulldozeRect { rect: Rect::new(0, 0, 3, 3) },
            Command::BuildRoad { from: p(123_456, -7), to: p(9, 10), spec: RoadSpec::AVENUE },
            Command::BuildCurve { from: p(1, 2), to: p(3, 4), from_handle: p(-5, 6), to_handle: p(7, -8), spec: RoadSpec::HIGHWAY_RAMP },
            Command::BuildRoundabout {
                center: p(65_536 * 100, 65_536 * 200),
                radius_m: Fixed::from_int(20),
                spec: RoadSpec::ONE_WAY,
                island: crate::road::RoundaboutIsland::Fountain,
            },
            Command::BulldozeRoad { segment: SegmentId::new(42) },
            Command::ReplaceRoad { segment: SegmentId::new(7), spec: RoadSpec::AVENUE },
            Command::BuildRoadAt {
                from: p(1, 2),
                to: p(3, 4),
                from_handle: p(5, 6),
                to_handle: p(7, 8),
                spec: RoadSpec::TWO_WAY,
                elevation: [Fixed::from_int(-10), Fixed::from_ratio(15, 2)],
            },
            Command::BuildRoadGrid { lines: vec![(p(1, 2), p(3, 4)), (p(-5, 6), p(7, 65_536))], spec: RoadSpec::TWO_WAY },
            Command::BuildRoads {
                pieces: vec![
                    RoadPiece { from: p(1, 2), to: p(3, 4), from_handle: p(5, -6), to_handle: p(-7, 8), spec: RoadSpec::HIGHWAY_RAMP },
                    RoadPiece { from: p(9, 10), to: p(11, 12), from_handle: Point::default(), to_handle: Point::default(), spec: RoadSpec::AVENUE },
                ],
            },
            Command::SetTaxes { residential_percent: 12, business_percent: 7 },
            Command::SetRoadConstruction { enabled: true },
            Command::SetRoadPrices { enabled: false },
            Command::SetProgression { enabled: true },
            Command::DevelopService { kind: ServiceKind::NuclearPlant },
            Command::Terraform { stroke: TerrainStroke { kind: BrushKind::Slope, radius_m: 56, strength: 2, points: vec![p(1, -2), p(65_536, 9)] } },
            Command::Paint { stroke: PaintStroke { surface: Some(Surface::Gravel), radius_m: 32, points: vec![p(1, -2), p(5, 6)] } },
            Command::Paint { stroke: PaintStroke { surface: None, radius_m: 16, points: vec![p(1, 2)] } },
            Command::BuyLand { column: 3, row: 15 },
            Command::BuildDam { from: p(1, 2), to: p(-3, 4) },
            Command::RemoveDam { id: 2 },
            Command::BuildService { kind: ServiceKind::FireStation, at: p(5, -6) },
            Command::RemoveService { id: 3 },
            Command::BuildModule { service: 3, module: crate::module::ServiceModule::WardWing },
            Command::RemoveModule { service: 7, module: crate::module::ServiceModule::GarbageGarage },
            Command::BuildPowerLine { from: p(7, 8), to: p(-9, 10) },
            Command::RemovePowerLine { id: 4 },
            Command::Undo,
            Command::DevelopUpgrade { upgrade: crate::progression::Upgrade::ArticulatedBuses },
            Command::BuildBusStop { at: p(65_536 * 12, -3) },
            Command::RemoveBusStop { id: 5 },
            Command::CreateLine { stops: vec![0, 3, 2, 7] },
            Command::SetLine { id: 1, color: 4, buses: 12, fare_cents: 350, articulated: true },
            Command::RemoveLine { id: 1 },
            Command::BuildTaxiStand { at: p(65_536 * 30, 65_536 * 7 / 2) },
            Command::SetTaxiFare { km_cents: 175 },
            Command::LayTramTracks { at: p(65_536 * 12, 65_536 * 5), on: true },
            Command::LayTramTracks { at: p(65_536 * 3, 65_536 * 7), on: false },
            Command::BuildTramStop { at: p(65_536 * 40, 65_536 * 9) },
            Command::SetCoaches { station: 4, departures: 6, fare_cents: 2_250 },
            Command::BuildRail { from: p(0, 65_536 * 400), via: p(65_536 * 200, 65_536 * 410), to: p(65_536 * 400, 65_536 * 400), elevated: true },
            Command::RemoveRail { at: p(65_536 * 100, -7) },
            Command::SetTrains { station: 9, departures: 3, fare_cents: 4_500 },
            Command::BuildMetro {
                from: p(65_536 * 10, 65_536 * 20),
                via: p(65_536 * 60, 65_536 * 25),
                to: p(65_536 * 110, 65_536 * 20),
                level: crate::rail::TrackLevel::Underground,
            },
            Command::BuildMetro { from: p(0, 0), via: p(65_536 * 50, 0), to: p(65_536 * 100, 0), level: crate::rail::TrackLevel::Elevated },
            Command::RemoveMetro { at: p(65_536 * 30, 65_536 * 2) },
            Command::BuildFerryPier { at: p(65_536 * 12, -65_536 * 3) },
            Command::SetShips { port: 4, departures: 2, fare_cents: 3_250 },
            Command::SetFlights { airport: 9, departures: 3, fare_cents: 12_000 },
            Command::SetFreight { terminal: 7, trips: 4 },
            Command::SetJunction { at: p(65_536 * 64, 65_536 * 32), setting: crate::road::JunctionSetting::with_flags(crate::road::JunctionMode::AllStop, 0) },
            Command::SetJunction { at: p(65_536 * 8, 65_536 * 32), setting: crate::road::JunctionSetting::with_flags(crate::road::JunctionMode::Lights, 7) },
        ]
    }

    #[test]
    fn every_command_round_trips() {
        for command in samples() {
            assert_eq!(decode(&encode(&command)).unwrap(), command, "{}", encode(&command));
        }
        for (_, spec) in RoadSpec::CATALOGUE {
            let c = Command::BuildRoad { from: Point::default(), to: Point::default(), spec };
            assert_eq!(decode(&encode(&c)).unwrap(), c);
        }
    }

    #[test]
    fn saves_round_trip_and_reject_garbage() {
        let save = SaveGame {
            scenario: "demo".into(),
            name: "My city".into(),
            saved_at: 1_795_712_912,
            skip: 2,
            tick: 3600,
            rules: 2,
            entries: samples().into_iter().enumerate().map(|(i, c)| (i as u64 * 10, c)).collect(),
        };
        assert_eq!(SaveGame::from_text(&save.to_text()).unwrap(), save);
        assert!(SaveGame::from_text("hello").is_err());
        assert!(SaveGame::from_text("citymayor-save 99\nscenario demo\n").is_err());
        assert!(SaveGame::from_text("citymayor-save 1\nscenario demo\ncmd 0 teleport 1\n").is_err());
        assert!(SaveGame::from_text("citymayor-save 2\nscenario demo\n").is_err(), "règles absentes");
        assert!(SaveGame::from_text("citymayor-save 2\nrules 99\nscenario demo\n").is_err());
    }

    #[test]
    fn version_1_saves_keep_rules_1() {
        let old = SaveGame::from_text("citymayor-save 1\nscenario demo\nname Old\nsaved-at 1\nskip 0\ntick 10\n").unwrap();
        assert_eq!(old.rules, 1);
        // Réécrite, elle garde ses règles.
        assert_eq!(SaveGame::from_text(&old.to_text()).unwrap(), old);
    }
}

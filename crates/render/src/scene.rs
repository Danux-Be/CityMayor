//! Dérivation des données de **présentation** depuis les vues de simulation.
//!
//! # Pourquoi ce module n'a aucune dépendance à Bevy
//! Il transforme `&World` (lecture seule) en structures triviales
//! (positions, boîtes, polylignes) qui n'ont aucun sens hors du rendu et ne
//! doivent **jamais** revenir dans la simulation. Comme il compile sans moteur,
//! on peut le tester instantanément et vérifier ses invariants numériques
//! (aucun NaN, boîtes non dégénérées, ordre déterministe) sans ouvrir de
//! fenêtre ni de GPU.
//!
//! # Invariants
//! - **Lecture seule** : aucune méthode ne prend `&mut World`.
//! - **Ordre déterministe** : on itère `Buildings::iter()` (ordre des indices),
//!   jamais un `HashMap` ; deux rendus de la même ville produisent la même
//!   géométrie, ce qui permet de comparer des captures en CI.
//! - **Toutes les coordonnées sont finies** : les `f32` ne viennent que de
//!   conversions de valeurs entières bornées (`Fixed::to_f32`, `i32` cm).
//! - Le rendu est en **mètres, Y vers le haut**. La simulation est en 2D
//!   (`Point { x, y }` = plan du sol) : la conversion se fait ici, une fois.

use std::collections::HashMap;

use sim_core::{BuildingKind, Command, Fixed, MapType, Point, Rect, RoadSpec, SimConfig, Terrain, Territory, World, WorldGenParams, ZoneType, tile_center_m};

/// Taille de la carte de démonstration (tuiles de 8 m → 2 048 m de côté,
/// l'ordre de grandeur d'une case de *Cities: Skylines*).
pub const DEMO_MAP_TILES: u32 = 256;
/// Construit un monde de démonstration sur un relief généré (collines,
/// fleuve, lacs, montagnes à l'horizon), avec tout le catalogue routier et
/// un plan **organique** : un boulevard qui serpente d'ouest en est, coupé
/// par un rond-point et par des avenues en biais ; des rues courbes qui
/// traversent les avenues (vrais carrefours) ; une autoroute au nord reliée
/// au rond-point ; un chemin vers la campagne. Le zonage suit les routes :
/// commerces le long des grands axes, logements derrière, industrie à
/// l'ouest. Le boulevard, une rue et l'autoroute franchissent le fleuve
/// en pont vers un quartier de la rive est.
/// Le réseau initial est livré ouvert ; [`demo_road_works`] ouvre ensuite un
/// chantier. Vit ici (sans Bevy) pour être testé.
#[must_use]
pub fn demo_city() -> World {
    demo_city_with_rules(sim_core::RULES)
}

/// Ville de démo telle qu'elle était sous les règles `rules` : avant
/// l'électricité (`POWER_RULES`), sans centrale ; avant l'eau
/// (`WATER_RULES`), sans pompage ni épuration (les anciennes sauvegardes se
/// rejouent sur le scénario d'alors).
#[must_use]
pub fn demo_city_with_rules(rules: u32) -> World {
    let powered = rules >= sim_core::POWER_RULES;
    let watered = rules >= sim_core::WATER_RULES;
    let collected = rules >= sim_core::GARBAGE_RULES;
    let cared = rules >= sim_core::HEALTH_RULES;
    let policed = rules >= sim_core::POLICE_RULES;
    let fire_safe = rules >= sim_core::FIRE_RULES;
    let schooled = rules >= sim_core::EDUCATION_RULES;
    let bused = rules >= sim_core::TRANSIT_RULES;
    let taxied = rules >= sim_core::TAXI_RULES;
    let trammed = rules >= sim_core::TRAM_RULES;
    let railed = rules >= sim_core::RAIL_RULES;
    let metro = rules >= sim_core::METRO_RULES;
    let boats = rules >= sim_core::FERRY_RULES;
    let planes = rules >= sim_core::AIR_RULES;
    let freighted = rules >= sim_core::FREIGHT_RULES;
    // Rayon d'accès de 3 tuiles : le premier rang de zonage est à deux tuiles
    // de l'axe de la route.
    // La centrale de la démo est offerte : le joueur garde son capital de
    // départ.
    let mut budget = sim_core::BudgetParams::default();
    if powered {
        budget.start_funds_cents += DEMO_PLANT.cost_cents();
    }
    if watered {
        budget.start_funds_cents += DEMO_WATERWORKS.iter().map(|(kind, _)| kind.cost_cents()).sum::<i64>();
    }
    if collected {
        budget.start_funds_cents += DEMO_LANDFILL.0.cost_cents();
    }
    if cared {
        budget.start_funds_cents += DEMO_HEALTH.iter().map(|(kind, _)| kind.cost_cents()).sum::<i64>();
    }
    if policed {
        budget.start_funds_cents += DEMO_POLICE.iter().map(|(kind, _)| kind.cost_cents()).sum::<i64>();
    }
    if fire_safe {
        budget.start_funds_cents += DEMO_FIRE_STATION.0.cost_cents();
    }
    if schooled {
        budget.start_funds_cents += DEMO_SCHOOLS.iter().map(|(kind, _)| kind.cost_cents()).sum::<i64>();
    }
    if bused {
        budget.start_funds_cents += DEMO_BUS_DEPOT.0.cost_cents() + DEMO_BUS_STOPS as i64 * sim_core::transit::STOP_COST_CENTS;
    }
    if taxied {
        budget.start_funds_cents +=
            DEMO_TAXIS.iter().map(|(kind, _)| kind.cost_cents()).sum::<i64>() + DEMO_TAXI_STANDS as i64 * sim_core::transit::STAND_COST_CENTS;
    }
    if trammed {
        budget.start_funds_cents +=
            DEMO_TRAM_DEPOT.0.cost_cents() + DEMO_TRAM_STOPS as i64 * sim_core::transit::TRAM_STOP_COST_CENTS + DEMO_TRACK_ALLOWANCE_CENTS;
    }
    if railed {
        budget.start_funds_cents += DEMO_STATIONS.len() as i64 * sim_core::ServiceKind::TrainStation.cost_cents() + DEMO_RAIL_ALLOWANCE_CENTS;
    }
    if metro {
        budget.start_funds_cents += DEMO_SUBWAY.len() as i64 * sim_core::ServiceKind::SubwayStation.cost_cents() + DEMO_METRO_ALLOWANCE_CENTS;
    }
    if boats {
        budget.start_funds_cents += sim_core::ServiceKind::FerryPort.cost_cents()
            + sim_core::ServiceKind::Marina.cost_cents()
            + DEMO_PIERS.len() as i64 * sim_core::ferry::PIER_COST_CENTS
            + DEMO_QUAY_ALLOWANCE_CENTS;
    }
    if planes {
        budget.start_funds_cents += sim_core::ServiceKind::RegionalAirport.cost_cents() + DEMO_AIRPORT_ALLOWANCE_CENTS;
    }
    if freighted {
        budget.start_funds_cents += DEMO_FREIGHT.iter().map(|(kind, _)| kind.cost_cents()).sum::<i64>() + DEMO_FREIGHT_ALLOWANCE_CENTS;
    }
    let config = SimConfig { road_access_radius_tiles: 3, road_construction: false, road_prices: false, budget, ..SimConfig::default() };
    let mut world = World::generated(config, 0x0C17_CAFE, WorldGenParams::default(), DEMO_MAP_TILES, DEMO_MAP_TILES);
    let mut plan = DemoPlan::default();
    let r_tiles = DEMO_ROUNDABOUT_RADIUS_M as f32 / TILE_M;
    let (cx, cy) = DEMO_RING;

    // --- rond-point sur le boulevard, puis le boulevard qui serpente.
    let ring = Point::new(m_of(cx), m_of(cy));
    world.queue(Command::BuildRoundabout {
        center: ring,
        radius_m: Fixed::from_int(DEMO_ROUNDABOUT_RADIUS_M),
        spec: RoadSpec::ONE_WAY,
        island: sim_core::RoundaboutIsland::Lawn,
    });
    plan.ring = Some(([tile_m(cx), tile_m(cy)], DEMO_ROUNDABOUT_RADIUS_M as f32));
    let boulevard_west = plan.road(&mut world, &[[14.0, 55.0], [32.0, 61.0], [52.0, 56.0], [cx - r_tiles, cy]], RoadSpec::BOULEVARD);
    // Le boulevard franchit le fleuve (pont) vers le quartier de la rive est.
    plan.road(&mut world, &[[cx + r_tiles, cy], [90.0, 62.0], [108.0, 57.0], [150.0, 60.0], [172.0, 55.0]], RoadSpec::BOULEVARD);

    // --- avenues et rues en biais, du nord au sud, coupant le boulevard.
    let west = plan.road(&mut world, &[[20.0, 24.0], [25.0, 58.0], [19.0, 96.0]], RoadSpec::TWO_WAY);
    let avenue = plan.road(&mut world, &[[40.0, 20.0], [45.0, 40.0], [50.0, 76.0], [45.0, 100.0]], RoadSpec::AVENUE);
    let east = plan.road(&mut world, &[[100.0, 22.0], [106.0, 46.0], [104.0, 74.0], [108.0, 100.0]], RoadSpec::TWO_WAY);
    // Rond-point : au nord vers l'autoroute, au sud vers les quartiers.
    plan.road(&mut world, &[[cx, cy + r_tiles], [74.0, 80.0], [71.0, 101.0]], RoadSpec::TWO_WAY);

    // --- rues courbes d'ouest en est, d'une rue de bord à l'autre : elles
    // croisent l'avenue et l'axe du rond-point (carrefours en croix).
    let (mut street_30, mut street_42, mut street_74) = (Vec::new(), Vec::new(), Vec::new());
    for (k, y) in [30.0f32, 42.0, 74.0, 86.0].into_iter().enumerate() {
        let (Some(a), Some(b)) = (at_row(&west, y), at_row(&east, y)) else { continue };
        let wave = if k % 2 == 0 { 2.5 } else { -2.5 };
        let spec = if k == 1 { RoadSpec::ONE_WAY_SINGLE } else { RoadSpec::TWO_WAY };
        let line = plan.road(&mut world, &[a, [38.0, y + wave], [60.0, y - wave], [86.0, y + wave], b], spec);
        if k == 0 {
            street_30 = line;
        } else if k == 1 {
            street_42 = line;
        } else if k == 2 {
            street_74 = line;
        }
    }

    // --- rive est : une rue nord-sud, deux rues en travers, et un second
    // pont plus au sud.
    let far = plan.road(&mut world, &[[148.0, 30.0], [152.0, 58.0], [147.0, 96.0]], RoadSpec::TWO_WAY);
    for y in [42.0f32, 76.0] {
        if let Some(a) = at_row(&far, y) {
            plan.road(&mut world, &[a, [160.0, y + 2.0], [174.0, y - 1.0]], RoadSpec::TWO_WAY);
        }
    }
    if let (Some(a), Some(b)) = (at_row(&east, 88.0), at_row(&far, 88.0)) {
        plan.road(&mut world, &[a, [128.0, 90.0], b], RoadSpec::TWO_WAY);
    }

    // --- chemin vers la campagne, au sud-est, et la centrale au gaz qui
    // alimente la ville (≈ 43 MW une fois pleine).
    plan.road(&mut world, &[[19.0, 96.0], [11.0, 106.0], [14.0, 118.0]], RoadSpec::GRAVEL);
    if powered {
        world.queue(Command::BuildService { kind: DEMO_PLANT, at: Point::new(m_of(16.0), m_of(114.0)) });
    }
    // Eau : pompage dans la nappe et épuration près de la centrale (rien
    // n'est rejeté sans traitement).
    if watered {
        for (kind, [x, y]) in DEMO_WATERWORKS {
            world.queue(Command::BuildService { kind, at: Point::new(m_of(x), m_of(y)) });
        }
    }
    // Déchets : une décharge au bord du même chemin (60 t par jour).
    if collected {
        let (kind, [x, y]) = DEMO_LANDFILL;
        world.queue(Command::BuildService { kind, at: Point::new(m_of(x), m_of(y)) });
    }
    // Santé : un hôpital au sud de la rue est, un cimetière à l'ouest.
    if cared {
        for (kind, [x, y]) in DEMO_HEALTH {
            world.queue(Command::BuildService { kind, at: Point::new(m_of(x), m_of(y)) });
        }
    }
    // Pompiers : une caserne au milieu de la rue nord.
    if fire_safe {
        let (kind, [x, y]) = DEMO_FIRE_STATION;
        world.queue(Command::BuildService { kind, at: Point::new(m_of(x), m_of(y)) });
    }
    // Éducation : une école primaire de chaque côté du fleuve, un lycée au
    // centre.
    if schooled {
        for (kind, [x, y]) in DEMO_SCHOOLS {
            world.queue(Command::BuildService { kind, at: Point::new(m_of(x), m_of(y)) });
        }
    }
    // Bus (règles 15) : un dépôt sur la rive est ; une ligne sur l'avenue
    // (abribus) avec un arrêt de rue (poteau) ; une qui fait le tour du pâté
    // du boulevard, de l'avenue et de la rue ouest (un arrêt partagé).
    if bused {
        let (kind, [x, y]) = DEMO_BUS_DEPOT;
        world.queue(Command::BuildService { kind, at: Point::new(m_of(x), m_of(y)) });
        let stops = [
            beside(&avenue, [tile_m(44.0), tile_m(36.0)], 1.0),
            beside(&avenue, [tile_m(50.0), tile_m(66.0)], 1.0),
            beside(&street_74, [tile_m(67.0), tile_m(73.0)], 1.0),
            beside(&avenue, [tile_m(50.0), tile_m(66.0)], -1.0),
            beside(&avenue, [tile_m(44.0), tile_m(36.0)], -1.0),
            beside(&boulevard_west, [tile_m(38.0), tile_m(60.0)], 1.0),
            beside(&west, [tile_m(24.0), tile_m(66.0)], -1.0),
        ];
        for at in stops.into_iter().flatten() {
            world.queue(Command::BuildBusStop { at });
        }
        world.queue(Command::CreateLine { stops: vec![0, 1, 2, 3, 4] });
        world.queue(Command::CreateLine { stops: vec![5, 1, 6] });
    }
    // Stations de taxis (règles 16), avec les arrêts : au milieu des pâtés,
    // les files des carrefours n'y arrivent pas.
    if taxied {
        let stands = [beside(&avenue, [tile_m(42.5), tile_m(29.0)], 1.0), beside(&west, [tile_m(21.47), tile_m(34.0)], 1.0)];
        for at in stands.into_iter().flatten() {
            world.queue(Command::BuildTaxiStand { at });
        }
    }
    // Tram (règles 17) : des rails autour du pâté nord (rue ouest, rue à
    // sens unique, avenue, rue du nord), trois arrêts, une ligne dans le sens
    // de la rue à sens unique.
    if trammed {
        // Chaque rue du tour, entre ses deux carrefours du pâté (tuiles :
        // y pour les rues nord-sud, x pour les autres).
        let loop_roads: [(&Vec<[f32; 2]>, usize, f32, f32); 4] =
            [(&west, 1, 30.8, 42.2), (&street_42, 0, 24.2, 45.2), (&avenue, 1, 32.3, 40.2), (&street_30, 0, 21.8, 43.4)];
        let crossings = [&west, &street_42, &avenue, &street_30];
        for (line, axis, from, to) in loop_roads {
            for p in samples(line, TILE_M / 2.0) {
                let along = p[axis] / TILE_M - 0.5;
                // Pas exactement sur un carrefour : la rue visée est celle-ci.
                let clear = crossings.iter().filter(|other| !std::ptr::eq(**other, line)).all(|other| distance_to(other, p) > 0.4 * TILE_M);
                if (from..=to).contains(&along) && clear {
                    let fixed = |v: f32| Fixed::from_raw((f64::from(v) * 65_536.0).round() as i64);
                    world.queue(Command::LayTramTracks { at: Point::new(fixed(p[0]), fixed(p[1])), on: true });
                }
            }
        }
        let stops = [
            beside_along(&street_42, [tile_m(31.0), tile_m(41.3)], 1.0),
            beside_along(&street_30, [tile_m(31.0), tile_m(31.5)], -1.0),
            beside_along(&west, [tile_m(23.0), tile_m(39.5)], 1.0),
        ];
        for at in stops.into_iter().flatten() {
            world.queue(Command::BuildTramStop { at });
        }
        let first = (DEMO_BUS_STOPS + if taxied { DEMO_TAXI_STANDS } else { 0 }) as u32;
        world.queue(Command::CreateLine { stops: (first..first + DEMO_TRAM_STOPS as u32).collect() });
    }
    // Police : un commissariat central à l'est, une prison au nord.
    if policed {
        for (kind, [x, y]) in DEMO_POLICE {
            world.queue(Command::BuildService { kind, at: Point::new(m_of(x), m_of(y)) });
        }
    }

    // --- autoroute au nord, reliée au rond-point. Le dernier tronçon à
    // l'est est laissé au chantier (`demo_road_works`).
    let hy = DEMO_HIGHWAY_ROW;
    let at = |x: u32, y: u32| Point::new(tile_center_m(x as i32), tile_center_m(y as i32));
    let ring_x = cx as u32;
    let runs = dry_runs(&world, hy);
    // Une seule autoroute d'ouest en est : elle franchit le fleuve en pont.
    let whole: Vec<(u32, u32)> = match (runs.first(), runs.last()) {
        (Some(first), Some(last)) => vec![(first.0, last.1)],
        _ => Vec::new(),
    };
    for (x0, x1) in whole {
        let east_end = x1.saturating_sub(DEMO_HIGHWAY_WORKS_TILES).max(x0 + 8);
        if ring_x > x0 && ring_x < east_end {
            world.queue(Command::BuildRoad { from: at(x0, hy), to: at(ring_x, hy), spec: RoadSpec::HIGHWAY });
            world.queue(Command::BuildRoad { from: at(ring_x, hy), to: at(east_end, hy), spec: RoadSpec::HIGHWAY });
        } else {
            world.queue(Command::BuildRoad { from: at(x0, hy), to: at(east_end, hy), spec: RoadSpec::HIGHWAY });
        }
        plan.lines.push((vec![[tile_m(x0 as f32), tile_m(hy as f32)], [tile_m(east_end as f32), tile_m(hy as f32)]], RoadSpec::HIGHWAY));
    }
    plan.road(&mut world, &[[cx, hy as f32], [cx + 3.0, 32.0], [cx, cy - r_tiles]], RoadSpec::TWO_WAY);
    // Taxis et cars (règles 16) : un dépôt de taxis au nord, une gare
    // routière sur l'avenue près de l'autoroute (ses cars sortent par le
    // bout ouest). Posés une fois toutes les routes tracées.
    if taxied {
        for (kind, [x, y]) in DEMO_TAXIS {
            world.queue(Command::BuildService { kind, at: Point::new(m_of(x), m_of(y)) });
        }
    }
    if trammed {
        let (kind, [x, y]) = DEMO_TRAM_DEPOT;
        world.queue(Command::BuildService { kind, at: Point::new(m_of(x), m_of(y)) });
    }
    if railed {
        demo_railway(&mut world, &mut plan, taxied, trammed, freighted);
    }
    if metro {
        demo_metro(&mut world);
    }
    if boats {
        demo_harbour(&mut world, &mut plan);
    }
    if planes {
        demo_airport(&mut world);
    }
    if freighted {
        demo_freight(&mut world, planes);
    }

    plan.zone(&mut world);
    world
}

/// Stations de métro de la démo (tuiles), au sud de la rue courbe du
/// centre ; queue de manœuvre à l'est : sous le fleuve, rampe sur le
/// plateau de la rive est (hors de l'eau), puis voie au sol.
const DEMO_SUBWAY: [[f32; 2]; 3] = [[33.0, 78.0], [62.0, 75.0], [92.0, 79.0]];
const DEMO_METRO_TAIL: [[f32; 2]; 2] = [[178.0, 90.0], [194.0, 90.0]];
/// Tunnels et voie de la démo (centimes, environ 930 m de tunnel).
const DEMO_METRO_ALLOWANCE_CENTS: i64 = 27_000_000;

/// Métro (règles 19) : trois stations sous la rue courbe du centre, reliées
/// en tunnel, une ligne ; à l'est, une queue de manœuvre passe sous le
/// fleuve, remonte en rampe sur le plateau et finit au sol. Les quais ne se connaissent qu'une fois les stations
/// posées : une copie de la ville les pose d'abord pour lire leurs bouts
/// (la vraie ville refait les mêmes poses dans le même ordre).
fn demo_metro(world: &mut World) {
    let stations: Vec<Command> =
        DEMO_SUBWAY.iter().map(|[x, y]| Command::BuildService { kind: sim_core::ServiceKind::SubwayStation, at: Point::new(m_of(*x), m_of(*y)) }).collect();
    let mut probe = world.clone();
    for command in &stations {
        probe.queue(command.clone());
    }
    probe.tick();
    let Some(net) = probe.metro() else { return };
    let ends: Vec<(Point, Point)> = probe
        .services()
        .iter()
        .filter(|s| s.kind == sim_core::ServiceKind::SubwayStation)
        .filter_map(|s| {
            let seg = net.segment(net.station_track(s.id)?)?;
            let (a, b) = (net.node(seg.a)?.pos, net.node(seg.b)?.pos);
            Some(if a.x < b.x { (a, b) } else { (b, a) })
        })
        .collect();
    if ends.len() != DEMO_SUBWAY.len() {
        return;
    }
    let stops_before = probe.transit().map_or(0, |t| t.stops().len()) - DEMO_SUBWAY.len();
    for command in stations {
        world.queue(command);
    }
    let half = |a: Point, b: Point| Point::new((a.x + b.x) / Fixed::from_int(2), (a.y + b.y) / Fixed::from_int(2));
    let [t0, t1] = DEMO_METRO_TAIL.map(|[x, y]| Point::new(m_of(x), m_of(y)));
    let tunnels = [
        (ends[0].1, ends[1].0, sim_core::rail::TrackLevel::Underground),
        (ends[1].1, ends[2].0, sim_core::rail::TrackLevel::Underground),
        (ends[2].1, t0, sim_core::rail::TrackLevel::Underground),
        (t0, t1, sim_core::rail::TrackLevel::Ground),
    ];
    for (from, to, level) in tunnels {
        world.queue(Command::BuildMetro { from, via: half(from, to), to, level });
    }
    let first = stops_before as u32;
    world.queue(Command::CreateLine { stops: (first..first + DEMO_SUBWAY.len() as u32).collect() });
}

/// Rue du quai de la démo (tuiles) : de la rue est, au sud du pont du
/// boulevard, puis le long de la rive ouest ; et ce qu'elle coûte
/// (centimes).
const DEMO_QUAY: [[f32; 2]; 4] = [[104.8, 64.0], [109.5, 65.0], [111.5, 71.0], [112.5, 80.0]];
const DEMO_QUAY_ALLOWANCE_CENTS: i64 = 2_000_000;
/// Port de voyageurs (sur la rue du quai), marina (rive est), embarcadères
/// (au nord sur la rive ouest, au sud sur la rive est), en tuiles.
const DEMO_PORT: [f32; 2] = [115.0, 67.0];
const DEMO_MARINA: [f32; 2] = [114.0, 54.0];
const DEMO_PIERS: [[f32; 2]; 2] = [[113.0, 26.0], [134.0, 96.0]];

/// Eau (règles 20) : une rue de quai sur la rive ouest, un port de
/// voyageurs adossé au fleuve, deux embarcadères, une ligne de ferry qui
/// les relie (ses navires partent par le fleuve vers le bord de la carte),
/// une marina au nord du boulevard. Les quais ne se connaissent qu'une fois
/// posés : une copie de la ville les pose d'abord pour lire leurs
/// identifiants.
fn demo_harbour(world: &mut World, plan: &mut DemoPlan) {
    plan.road(world, &DEMO_QUAY, RoadSpec::TWO_WAY);
    let at = |[x, y]: [f32; 2]| Point::new(m_of(x), m_of(y));
    let mut commands = vec![
        Command::BuildService { kind: sim_core::ServiceKind::FerryPort, at: at(DEMO_PORT) },
        Command::BuildService { kind: sim_core::ServiceKind::Marina, at: at(DEMO_MARINA) },
    ];
    commands.extend(DEMO_PIERS.iter().map(|p| Command::BuildFerryPier { at: at(*p) }));
    let mut probe = world.clone();
    for command in &commands {
        probe.queue(command.clone());
    }
    probe.tick();
    let quays: Vec<u32> =
        probe.transit().map_or_else(Vec::new, |t| t.stops().iter().filter(|s| s.kind == sim_core::transit::StopKind::Ferry).map(|s| s.id).collect());
    for command in commands {
        world.queue(command);
    }
    // Quai du port, embarcadère nord, embarcadère sud-est.
    if quays.len() == 1 + DEMO_PIERS.len() {
        world.queue(Command::CreateLine { stops: quays });
    }
}

/// Aéroport de la démo (tuiles) : une rue depuis le bout de la rue de la
/// gare est, vers le sud, puis une rue droite d'ouest en est sur le plateau
/// du sud-est ; l'aéroport régional au sud de celle-ci, sa piste parallèle.
const DEMO_AIRPORT_LINK: [[f32; 2]; 2] = [[222.0, 123.0], [222.0, 148.0]];
const DEMO_AIRPORT_STREET: [[f32; 2]; 2] = [[172.0, 148.0], [252.0, 148.0]];
const DEMO_AIRPORT: [f32; 2] = [213.0, 151.0];
const DEMO_AIRPORT_ALLOWANCE_CENTS: i64 = 2_000_000;

/// Avions (règles 21) : l'aéroport régional et ses rues, sans zonage autour
/// (ses zones d'approche couvrent l'est de la ville).
fn demo_airport(world: &mut World) {
    let at = |[x, y]: [f32; 2]| Point::new(m_of(x), m_of(y));
    // La rue d'abord : la liaison s'y raccorde en T.
    for [a, b] in [DEMO_AIRPORT_STREET, DEMO_AIRPORT_LINK] {
        world.queue(Command::BuildRoad { from: at(a), to: at(b), spec: RoadSpec::TWO_WAY });
    }
    world.queue(Command::BuildService { kind: sim_core::ServiceKind::RegionalAirport, at: at(DEMO_AIRPORT) });
}

/// Fret de la démo (règles 22, tuiles : milieu de la façade) : une gare de
/// fret à l'est de la gare est, sur la même voie ; un port de fret sur la
/// rive ouest du fleuve, au nord ; un terminal de fret aérien en face de
/// l'aéroport.
const DEMO_FREIGHT: [(sim_core::ServiceKind, [f32; 2]); 3] = [
    (sim_core::ServiceKind::CargoStation, [232.0, 123.0]),
    (sim_core::ServiceKind::CargoPort, [108.0, 36.0]),
    (sim_core::ServiceKind::AirCargoTerminal, [240.0, 145.0]),
];
/// Rue de la gare de fret, au bout de celle de la gare est (tuiles).
const DEMO_FREIGHT_STREET: [[f32; 2]; 2] = [[222.0, 123.0], [246.0, 123.0]];
const DEMO_FREIGHT_ALLOWANCE_CENTS: i64 = 1_000_000;

/// Fret (règles 22) : le port de fret et le terminal aérien (la gare de
/// fret et sa rue viennent avec les gares, avant les voies).
fn demo_freight(world: &mut World, planes: bool) {
    let at = |[x, y]: [f32; 2]| Point::new(m_of(x), m_of(y));
    for (kind, xy) in DEMO_FREIGHT {
        if kind == sim_core::ServiceKind::CargoStation || (kind == sim_core::ServiceKind::AirCargoTerminal && !planes) {
            continue;
        }
        world.queue(Command::BuildService { kind, at: at(xy) });
    }
    // La berge descend en pente douce derrière le port : on la drague au
    // niveau du fond, le long du quai, pour que le porte-conteneurs accoste
    // sous les grues. Une copie de la ville pose d'abord le port pour lire
    // sa parcelle.
    let mut probe = world.clone();
    probe.tick();
    let Some(plot) = probe.services().iter().find(|s| s.kind == sim_core::ServiceKind::CargoPort).map(|s| s.plot) else { return };
    let Some(deep) = probe.dock_of(&plot) else { return };
    let half = plot.half_width.to_f32();
    for _ in 0..DEMO_DREDGE_PASSES {
        for back in DEMO_DREDGE_BACK_M {
            let mut points = vec![deep];
            let n = 12;
            for k in 0..=n {
                let r = -half - 12.0 + (2.0 * half + 24.0) * k as f32 / n as f32;
                let fixed = |v: f32| Fixed::from_raw((f64::from(v) * 65_536.0).round() as i64);
                points.push(plot.at(fixed(r), -plot.half_depth - fixed(back)));
            }
            world.queue(Command::Terraform { stroke: sim_core::TerrainStroke { kind: sim_core::BrushKind::Level, radius_m: 10, strength: 2, points } });
        }
    }
}

/// Dragage de la berge du port de fret : passes, et distances au quai des
/// lignes de dragage (m).
const DEMO_DREDGE_PASSES: usize = 4;
const DEMO_DREDGE_BACK_M: [f32; 4] = [4.0, 10.0, 18.0, 28.0];

/// Gares de la démo (tuiles : milieu de la façade sur sa rue droite).
const DEMO_STATIONS: [[f32; 2]; 2] = [[58.0, 123.0], [208.0, 123.0]];
/// Voies de la démo (centimes, environ 2,2 km dont 640 m de viaduc).
const DEMO_RAIL_ALLOWANCE_CENTS: i64 = 30_000_000;
/// Viaduc de la démo, au-dessus de la vallée et du fleuve (tuiles).
const DEMO_VIADUCT: [f32; 2] = [90.0, 170.0];

/// Train (règles 18) : au sud de la ville, une voie d'un bord à l'autre de
/// la carte, par deux gares, un passage à niveau sur la route du sud et un
/// viaduc au-dessus du fleuve ; une ligne de ville entre les deux gares.
fn demo_railway(world: &mut World, plan: &mut DemoPlan, taxied: bool, trammed: bool, freighted: bool) {
    let [[x0, row], [x1, _]] = DEMO_STATIONS;
    // Rue de la gare ouest, reliée à la route du sud qui continue au-delà
    // des voies (passage à niveau) ; rue de la gare est, depuis la rive est.
    plan.road(world, &[[48.0, row], [71.0, row], [90.0, row]], RoadSpec::TWO_WAY);
    plan.road(world, &[[71.0, 101.0], [71.0, row]], RoadSpec::TWO_WAY);
    plan.road(world, &[[71.0, row], [72.0, 140.0], [69.0, 152.0]], RoadSpec::TWO_WAY);
    plan.road(world, &[[147.0, 96.0], [176.0, 112.0], [196.0, row], [222.0, row]], RoadSpec::TWO_WAY);
    for [x, y] in DEMO_STATIONS {
        world.queue(Command::BuildService { kind: sim_core::ServiceKind::TrainStation, at: Point::new(m_of(x), m_of(y + 3.0)) });
    }
    if freighted {
        let [a, b] = DEMO_FREIGHT_STREET.map(|[x, y]| Point::new(m_of(x), m_of(y)));
        world.queue(Command::BuildRoad { from: a, to: b, spec: RoadSpec::TWO_WAY });
        let (kind, [x, y]) = DEMO_FREIGHT[0];
        world.queue(Command::BuildService { kind, at: Point::new(m_of(x), m_of(y + 3.0)) });
    }
    // La voie à quai passe derrière la gare : rue, demi-chaussée, gare.
    let track_y = tile_m(row) + RoadSpec::TWO_WAY.reach_m().to_f32() + 0.05 + sim_core::rail::STATION_TRACK_DEPTH_M as f32;
    let half = sim_core::ServiceKind::TrainStation.cells().0 as f32 * sim_core::service::CELL_M as f32 * 0.5 + sim_core::rail::STATION_STUB_M as f32;
    let fixed = |v: f32| Fixed::from_raw((f64::from(v) * 65_536.0).round() as i64);
    let at = |x: f32| Point::new(fixed(x), fixed(track_y));
    let edge = DEMO_MAP_TILES as f32 * TILE_M;
    let [v0, v1] = DEMO_VIADUCT.map(|x| x * TILE_M);
    let mut pieces = vec![
        (4.0, tile_m(x0) - half, false),
        (tile_m(x0) + half, v0, false),
        (v0, v1, true),
        (v1, tile_m(x1) - half, false),
        (tile_m(x1) + half, edge - 4.0, false),
    ];
    // Règles 22 : la voie de la gare de fret coupe le dernier tronçon (la
    // gare elle-même vient avec le fret, une fois sa rue tracée).
    if freighted {
        let cargo = tile_m(DEMO_FREIGHT[0].1[0]);
        let cargo_half = sim_core::ServiceKind::CargoStation.cells().0 as f32 * sim_core::service::CELL_M as f32 * 0.5 + sim_core::rail::STATION_STUB_M as f32;
        pieces.pop();
        pieces.push((tile_m(x1) + half, cargo - cargo_half, false));
        pieces.push((cargo + cargo_half, edge - 4.0, false));
    }
    for (a, b, elevated) in pieces {
        let (from, to) = (at(a), at(b));
        let via = Point::new(fixed((a + b) * 0.5), fixed(track_y));
        world.queue(Command::BuildRail { from, via, to, elevated });
    }
    let first = (DEMO_BUS_STOPS + if taxied { DEMO_TAXI_STANDS } else { 0 } + if trammed { DEMO_TRAM_STOPS } else { 0 }) as u32;
    world.queue(Command::CreateLine { stops: vec![first, first + 1] });
}

/// Centrale de la démo (60 MW).
const DEMO_PLANT: sim_core::ServiceKind = sim_core::ServiceKind::GasPlant;
/// Eau de la démo, en tuiles, hors des zones : deux pompes à nappe
/// (8 000 m³/j) et une station d'épuration (10 000 m³/j), au bout du chemin
/// de la centrale.
const DEMO_WATERWORKS: [(sim_core::ServiceKind, [f32; 2]); 3] = [
    (sim_core::ServiceKind::GroundwaterPump, [12.0, 108.0]),
    (sim_core::ServiceKind::GroundwaterPump, [12.0, 120.0]),
    (sim_core::ServiceKind::WastewaterPlant, [6.0, 112.0]),
];

/// Décharge de la démo, en tuiles : au bord du chemin de la centrale.
const DEMO_LANDFILL: (sim_core::ServiceKind, [f32; 2]) = (sim_core::ServiceKind::Landfill, [24.0, 100.0]);

/// Hôpital (500 patients par jour) et cimetière de la démo, en tuiles.
const DEMO_HEALTH: [(sim_core::ServiceKind, [f32; 2]); 2] = [(sim_core::ServiceKind::Hospital, [112.0, 104.0]), (sim_core::ServiceKind::Cemetery, [8.0, 96.0])];

/// Commissariat central et prison de la démo, en tuiles.
const DEMO_POLICE: [(sim_core::ServiceKind, [f32; 2]); 2] =
    [(sim_core::ServiceKind::PoliceHeadquarters, [112.0, 90.0]), (sim_core::ServiceKind::Prison, [85.0, 45.0])];

/// Caserne de pompiers de la démo, en tuiles.
const DEMO_FIRE_STATION: (sim_core::ServiceKind, [f32; 2]) = (sim_core::ServiceKind::FireStation, [68.0, 70.0]);

/// Écoles de la démo, en tuiles : deux écoles primaires (une par rive) et
/// un lycée.
const DEMO_SCHOOLS: [(sim_core::ServiceKind, [f32; 2]); 3] = [
    (sim_core::ServiceKind::ElementarySchool, [37.0, 66.0]),
    (sim_core::ServiceKind::HighSchool, [85.0, 63.0]),
    (sim_core::ServiceKind::ElementarySchool, [160.0, 50.0]),
];

/// Dépôt de bus de la démo, en tuiles : au sud de la rue de la rive est.
const DEMO_BUS_DEPOT: (sim_core::ServiceKind, [f32; 2]) = (sim_core::ServiceKind::BusDepot, [160.0, 81.0]);
/// Arrêts de bus de la démo.
const DEMO_BUS_STOPS: usize = 7;
/// Dépôt de taxis et gare routière de la démo, en tuiles.
const DEMO_TAXIS: [(sim_core::ServiceKind, [f32; 2]); 2] =
    [(sim_core::ServiceKind::TaxiDepot, [76.0, 22.0]), (sim_core::ServiceKind::BusStation, [40.0, 19.0])];
/// Stations de taxis de la démo.
const DEMO_TAXI_STANDS: usize = 2;
/// Dépôt de tram de la démo (tuiles), arrêts de tram, et de quoi payer les
/// rails (centimes).
const DEMO_TRAM_DEPOT: (sim_core::ServiceKind, [f32; 2]) = (sim_core::ServiceKind::TramDepot, [18.0, 47.0]);
const DEMO_TRAM_STOPS: usize = 3;
const DEMO_TRACK_ALLOWANCE_CENTS: i64 = 1_000_000;

/// Points d'une polyligne (mètres) tous les `step` mètres.
fn samples(line: &[[f32; 2]], step: f32) -> Vec<[f32; 2]> {
    let mut out = Vec::new();
    for w in line.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
        let n = (len / step).ceil().max(1.0) as usize;
        out.extend((0..n).map(|i| {
            let t = i as f32 / n as f32;
            [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
        }));
    }
    out
}

/// Distance d'un point à une polyligne (mètres).
fn distance_to(line: &[[f32; 2]], p: [f32; 2]) -> f32 {
    line.windows(2)
        .map(|w| {
            let (a, b) = (w[0], w[1]);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let t = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0);
            ((a[0] + dx * t - p[0]).powi(2) + (a[1] + dy * t - p[1]).powi(2)).sqrt()
        })
        .fold(f32::MAX, f32::min)
}

/// Point où poser un arrêt au bord d'une polyligne (mètres), près de
/// `near` : côté des véhicules qui la parcourent dans son sens (`side` 1),
/// ou en sens inverse (−1).
fn beside(line: &[[f32; 2]], near: [f32; 2], side: f32) -> Option<Point> {
    let k = (0..line.len()).min_by(|a, b| {
        let d = |i: usize| (line[i][0] - near[0]).powi(2) + (line[i][1] - near[1]).powi(2);
        d(*a).total_cmp(&d(*b))
    })?;
    let (a, b) = (line[k.saturating_sub(1)], line[(k + 1).min(line.len() - 1)]);
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1e-3 {
        return None;
    }
    // Bord droit du sens de marche : (−dy, dx), comme la simulation.
    let (nx, ny) = (-dy / len * side, dx / len * side);
    let fixed = |v: f32| Fixed::from_raw((f64::from(v) * 65_536.0).round() as i64);
    Some(Point::new(fixed(line[k][0] + nx * 9.0), fixed(line[k][1] + ny * 9.0)))
}

/// Comme [`beside`], mais au pied de `near` sur la polyligne (pas à son
/// sommet le plus proche, souvent un carrefour).
fn beside_along(line: &[[f32; 2]], near: [f32; 2], side: f32) -> Option<Point> {
    let (a, b, t) = line
        .windows(2)
        .map(|w| {
            let (a, b) = (w[0], w[1]);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let t = (((near[0] - a[0]) * dx + (near[1] - a[1]) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0);
            (a, b, t)
        })
        .min_by(|x, y| {
            let d = |(a, b, t): &([f32; 2], [f32; 2], f32)| (a[0] + (b[0] - a[0]) * t - near[0]).powi(2) + (a[1] + (b[1] - a[1]) * t - near[1]).powi(2);
            d(x).total_cmp(&d(y))
        })?;
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1e-3 {
        return None;
    }
    let (nx, ny) = (-dy / len * side, dx / len * side);
    let fixed = |v: f32| Fixed::from_raw((f64::from(v) * 65_536.0).round() as i64);
    Some(Point::new(fixed(a[0] + dx * t + nx * 9.0), fixed(a[1] + dy * t + ny * 9.0)))
}

/// Mètres par tuile (démo).
const TILE_M: f32 = sim_core::TILE_SIZE_M as f32;
/// Centre du rond-point de la démo (tuiles).
const DEMO_RING: (f32, f32) = (72.0, 58.0);

/// Tuile (fractionnaire) → mètres, au centre de la tuile.
fn tile_m(t: f32) -> f32 {
    (t + 0.5) * TILE_M
}

fn m_of(t: f32) -> Fixed {
    Fixed::from_raw((f64::from(tile_m(t)) * 65_536.0).round() as i64)
}

/// Point d'une polyligne (mètres) à la rangée `y` (tuiles) : là où une rue
/// vient se raccorder.
fn at_row(line: &[[f32; 2]], y: f32) -> Option<[f32; 2]> {
    let ym = tile_m(y);
    line.windows(2).find_map(|w| {
        let (a, b) = (w[0], w[1]);
        if (a[1] - ym) * (b[1] - ym) > 0.0 || (b[1] - a[1]).abs() < 1e-4 {
            return None;
        }
        let t = (ym - a[1]) / (b[1] - a[1]);
        // En tuiles, pour `DemoPlan::road`.
        Some([(a[0] + (b[0] - a[0]) * t) / TILE_M - 0.5, y])
    })
}

/// Tronçons secs d'au moins 16 tuiles sur une rangée (autoroute).
fn dry_runs(world: &World, y: u32) -> Vec<(u32, u32)> {
    let mut runs = Vec::new();
    let mut start = None;
    for x in 6..DEMO_MAP_TILES - 6 {
        match (dry_tile(world, x, y), start) {
            (true, None) => start = Some(x),
            (false, Some(s)) => {
                runs.push((s, x - 1));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        runs.push((s, DEMO_MAP_TILES - 7));
    }
    runs.into_iter().filter(|(a, b)| b - a >= 16).map(|(a, b)| (a + 1, b - 1)).collect()
}

fn dry_tile(world: &World, x: u32, y: u32) -> bool {
    let max_slope = world.config().max_slope_cm;
    world.zoning().grid().tile_at(x, y).is_some_and(|tile| world.terrain().is_buildable(tile, max_slope))
}

/// Plan de la démo : polylignes (mètres) des routes, pour le zonage.
#[derive(Default)]
struct DemoPlan {
    lines: Vec<(Vec<[f32; 2]>, RoadSpec)>,
    ring: Option<([f32; 2], f32)>,
}

impl DemoPlan {
    /// Route lisse par les points `pts` (tuiles) : une cubique par tronçon,
    /// tangentes de Catmull-Rom (continuité aux nœuds). Un tronçon qui
    /// passerait sur l'eau est sauté. Renvoie la polyligne (mètres).
    fn road(&mut self, world: &mut World, pts: &[[f32; 2]], spec: RoadSpec) -> Vec<[f32; 2]> {
        let p: Vec<[f32; 2]> = pts.iter().map(|q| [tile_m(q[0]), tile_m(q[1])]).collect();
        let n = p.len();
        let tangent = |i: usize| {
            let (a, b) = (p[i.saturating_sub(1)], p[(i + 1).min(n - 1)]);
            let k = if i == 0 || i == n - 1 { 3.0 } else { 6.0 };
            [(b[0] - a[0]) / k, (b[1] - a[1]) / k]
        };
        let mut line = Vec::new();
        for i in 0..n - 1 {
            let (a, b, ta, tb) = (p[i], p[i + 1], tangent(i), tangent(i + 1));
            let c0 = [a[0] + ta[0], a[1] + ta[1]];
            let c1 = [b[0] - tb[0], b[1] - tb[1]];
            let samples: Vec<[f32; 2]> = (0..=16)
                .map(|k| {
                    let t = k as f32 / 16.0;
                    let u = 1.0 - t;
                    let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
                    [w[0] * a[0] + w[1] * c0[0] + w[2] * c1[0] + w[3] * b[0], w[0] * a[1] + w[1] * c0[1] + w[2] * c1[1] + w[3] * b[1]]
                })
                .collect();
            // Les bouts sur la terre ferme ; entre les deux, un pont.
            let wet = |q: [f32; 2]| !dry_tile(world, (q[0] / TILE_M) as u32, (q[1] / TILE_M) as u32);
            if wet(a) || wet(b) {
                continue;
            }
            let fixed = |v: f32| Fixed::from_raw((f64::from(v) * 65_536.0).round() as i64);
            let pt = |q: [f32; 2]| Point::new(fixed(q[0]), fixed(q[1]));
            world.queue(Command::BuildCurve { from: pt(a), to: pt(b), from_handle: pt(ta), to_handle: pt(tb), spec });
            line.extend(samples);
        }
        self.lines.push((line.clone(), spec));
        line
    }

    /// Zonage le long des routes : commerces au bord des grands axes,
    /// logements derrière, industrie à l'est ; rien sur l'emprise des
    /// routes ni le long de l'autoroute.
    fn zone(&self, world: &mut World) {
        for y in 16..106u32 {
            let mut run: Option<(u32, ZoneType)> = None;
            let flush = |world: &mut World, run: &mut Option<(u32, ZoneType)>, end: u32| {
                if let Some((x0, zone)) = run.take() {
                    world.queue(Command::ZoneRect { rect: Rect::new(x0, y, end, y), zone });
                }
            };
            for x in 8..186u32 {
                // Pas de bâti sur la berge (sous les rampes des ponts).
                let bank = (x.saturating_sub(4)..=x + 4).any(|bx| (y.saturating_sub(4)..=y + 4).any(|by| !dry_tile(world, bx, by)));
                let zone = if bank { None } else { self.zone_at([tile_m(x as f32), tile_m(y as f32)], x) };
                match (zone, run) {
                    (Some(z), Some((_, current))) if z == current => {}
                    (Some(z), _) => {
                        flush(world, &mut run, x - 1);
                        run = Some((x, z));
                    }
                    (None, _) => flush(world, &mut run, x - 1),
                }
            }
            flush(world, &mut run, 185);
        }
    }

    fn zone_at(&self, p: [f32; 2], x: u32) -> Option<ZoneType> {
        if let Some((c, r)) = self.ring {
            if ((p[0] - c[0]).powi(2) + (p[1] - c[1]).powi(2)).sqrt() < r + 14.0 {
                return None;
            }
        }
        let mut best: Option<(f32, RoadSpec)> = None;
        for (line, spec) in &self.lines {
            let reach = crate::roads::Profile::of(*spec).reach();
            for w in line.windows(2) {
                let d = segment_distance(p, w[0], w[1]) - reach;
                if best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, *spec));
                }
            }
        }
        let (d, spec) = best?;
        if !(0.0..=28.0).contains(&d) || spec.class == sim_core::RoadClass::Highway {
            return None;
        }
        let major = matches!(spec.class, sim_core::RoadClass::Boulevard | sim_core::RoadClass::Avenue);
        Some(if x < 26 {
            ZoneType::Industrial
        } else if major && d < 13.0 {
            ZoneType::Commercial
        } else {
            ZoneType::Residential
        })
    }
}

fn segment_distance(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let len2 = ab[0] * ab[0] + ab[1] * ab[1];
    let t = if len2 < 1e-9 { 0.0 } else { (((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / len2).clamp(0.0, 1.0) };
    ((p[0] - a[0] - ab[0] * t).powi(2) + (p[1] - a[1] - ab[1] * t).powi(2)).sqrt()
}

/// Carte vierge d'une nouvelle partie : le relief généré (collines,
/// fleuve, lacs, forêts, montagnes), sans zone ni bâtiment. Seule une
/// entrée d'autoroute arrive de l'ouest et se prolonge par une courte rue :
/// c'est le raccordement au reste du pays, d'où le joueur trace sa ville.
/// Les routes du joueur passent ensuite par un chantier.
#[must_use]
pub fn blank_map() -> World {
    new_map(WorldGenParams::default())
}

/// Première carte érodée (scénario `valley`, sauvegardes de cette époque).
#[must_use]
pub fn valley_map() -> World {
    new_map(WorldGenParams::valley(3))
}

/// Carte d'une nouvelle partie, d'un type et d'une graine choisis. Comme
/// [`blank_map`], mais l'autoroute entre par la rangée la plus favorable.
///
/// Les sauvegardes ne gardent que le type et la graine : toute modification
/// du tracé de l'entrée ou du relief les rendrait illisibles.
#[must_use]
pub fn map_world(map: MapType, seed: u64) -> World {
    sized_map(WorldGenParams::map(map, seed), DEMO_MAP_TILES).0
}

/// Côté d'une grande carte (tuiles) : 8 km.
pub const LARGE_MAP_TILES: u32 = 1_024;

/// Grande carte : comme [`map_world`] sur 8 km, dont la ville ne possède
/// d'abord qu'un bloc de 2 km autour de son autoroute.
#[must_use]
pub fn large_map_world(map: MapType, seed: u64) -> World {
    large_map_world_with_rules(map, seed, sim_core::RULES)
}

/// Grande carte telle qu'elle était sous les règles `rules` : avant les
/// règles 24, une entrée d'autoroute à l'ouest ; ensuite, l'autoroute de
/// bord à bord et ses échangeurs (`motorway`).
#[must_use]
pub fn large_map_world_with_rules(map: MapType, seed: u64, rules: u32) -> World {
    if rules >= sim_core::HIGHWAY_RULES {
        let mut world = bare_large_map(map, seed);
        if let Some(plan) = crate::motorway::plan(&world) {
            for command in plan.commands {
                world.queue(command);
            }
            world.queue(Command::SetRoadConstruction { enabled: true });
            world.queue(Command::SetRoadPrices { enabled: true });
            // Posées avant le territoire : l'autoroute le dépasse.
            world.tick();
            world.set_territory(Territory::starting(LARGE_MAP_TILES, LARGE_MAP_TILES, plan.interchanges[0].row));
            return world;
        }
    }
    let (mut world, row) = sized_map(WorldGenParams::large_map(map, seed), LARGE_MAP_TILES);
    world.set_territory(Territory::starting(LARGE_MAP_TILES, LARGE_MAP_TILES, row));
    world
}

/// Grande carte générée, sans route ni territoire.
#[must_use]
pub fn bare_large_map(map: MapType, seed: u64) -> World {
    let params = WorldGenParams::large_map(map, seed);
    let seed = params.seed;
    let config = SimConfig { road_access_radius_tiles: 3, road_construction: false, road_prices: false, ..SimConfig::default() };
    World::generated(config, seed, params, LARGE_MAP_TILES, LARGE_MAP_TILES)
}

/// Monde généré avec son entrée d'autoroute, et la rangée de celle-ci.
fn sized_map(params: WorldGenParams, tiles: u32) -> (World, u32) {
    let seed = params.seed;
    let config = SimConfig { road_access_radius_tiles: 3, road_construction: false, road_prices: false, ..SimConfig::default() };
    let mut world = World::generated(config, seed, params, tiles, tiles);
    let entry = best_entry(&world);
    let at = |x: u32, y: u32| Point::new(tile_center_m(x as i32), tile_center_m(y as i32));
    world.queue(Command::BuildRoad { from: at(entry.x0, entry.y), to: at(entry.x1, entry.y), spec: RoadSpec::HIGHWAY });
    if entry.street != 0 {
        let y = entry.y.saturating_add_signed(entry.street);
        world.queue(Command::BuildRoad { from: at(entry.x1, entry.y), to: at(entry.x1, y), spec: RoadSpec::TWO_WAY });
    }
    world.queue(Command::SetRoadConstruction { enabled: true });
    world.queue(Command::SetRoadPrices { enabled: true });
    (world, entry.y)
}

/// Entrée d'autoroute : rangée, début et fin (tuiles), puis la rue de départ
/// (tuiles, vers le sud si positif).
#[derive(Clone, Copy, Debug)]
struct Entry {
    y: u32,
    x0: u32,
    x1: u32,
    street: i32,
}

/// Meilleure entrée depuis l'ouest : longue, plate, centrale, avec une rue
/// qui en part ; à défaut, un pont relie l'îlot de l'ouest à la grande île.
fn best_entry(world: &World) -> Entry {
    const LONGEST: u32 = 60;
    const STREET: u32 = 18;
    let max_slope = world.config().max_slope_cm;
    let grid = world.zoning().grid();
    let dry = |x: u32, y: u32| grid.tile_at(x, y).is_some_and(|t| world.terrain().is_buildable(t, max_slope));
    let height = |x: u32, y: u32| world.terrain().heights().get_xy(x, y).copied().unwrap_or(0);
    let mut best: Option<(i64, Entry)> = None;
    let rows = grid.height();
    for y in (20..rows - 20).step_by(3) {
        let Some(x0) = (2..40).find(|&x| dry(x, y)) else { continue };
        let mut x1 = x0;
        while x1 < x0 + LONGEST && dry(x1 + 1, y) {
            x1 += 1;
        }
        let mut penalty = i64::from(x0) * 4;
        if x1 - x0 < 24 {
            // Trop court : traverser l'eau, si la terre ferme est en vue.
            let Some(landing) = (x1 + 2..(x1 + 110).min(DEMO_MAP_TILES - 24)).find(|&x| (x..x + 12).all(|k| dry(k, y))) else { continue };
            penalty += 60 + i64::from(landing - x1);
            x1 = landing + 10;
        }
        let reach = |down: bool| (1..=STREET).take_while(|&k| dry(x1, if down { y + k } else { y - k })).count() as i32;
        let (south, north) = (reach(true), reach(false));
        let street = if south >= north { south } else { -north };
        let rough: i64 = (x0..x1).map(|x| i64::from((height(x + 1, y) - height(x, y)).abs())).sum::<i64>() / i64::from(x1 - x0).max(1);
        // De la place pour bâtir autour de l'arrivée : pas une langue de terre
        // entre le fleuve et un lac.
        let room: i64 = (-6i32..=6)
            .flat_map(|dy| (-3i32..=9).map(move |dx| (dx, dy)))
            .filter(|&(dx, dy)| dry(x1.saturating_add_signed(dx * 5), y.saturating_add_signed(dy * 5)))
            .count() as i64;
        let score =
            room + i64::from((x1 - x0).min(LONGEST)) + i64::from(street.abs()) * 4 - penalty - rough / 2 - (i64::from(y) - i64::from(rows / 2)).abs() / 4;
        if best.is_none_or(|(s, _)| score > s) {
            best = Some((score, Entry { y, x0, x1, street: if street.abs() > 3 { street } else { 0 } }));
        }
    }
    best.map_or(Entry { y: rows / 2, x0: 2, x1: 30, street: 0 }, |(_, e)| e)
}

fn new_map(params: WorldGenParams) -> World {
    let config = SimConfig { road_access_radius_tiles: 3, road_construction: false, road_prices: false, ..SimConfig::default() };
    let mut world = World::generated(config, 0x0C17_CAFE, params, DEMO_MAP_TILES, DEMO_MAP_TILES);
    let max_slope = world.config().max_slope_cm;
    let dry = |world: &World, x: u32, y: u32| world.zoning().grid().tile_at(x, y).is_some_and(|tile| world.terrain().is_buildable(tile, max_slope));
    let at = |x: u32, y: u32| Point::new(tile_center_m(x as i32), tile_center_m(y as i32));
    // Premier tronçon sec de la rangée de l'autoroute, depuis le bord ouest.
    let hy = DEMO_HIGHWAY_ROW;
    let x0 = (2..DEMO_MAP_TILES / 2).find(|&x| dry(&world, x, hy)).unwrap_or(2);
    let mut xe = x0;
    while xe < x0 + 70 && dry(&world, xe + 1, hy) {
        xe += 1;
    }
    world.queue(Command::BuildRoad { from: at(x0, hy), to: at(xe, hy), spec: RoadSpec::HIGHWAY });
    // Bretelle de sortie : une rue vers le sud, sur la terre ferme.
    let mut ye = hy;
    while ye < hy + 18 && dry(&world, xe, ye + 1) {
        ye += 1;
    }
    if ye > hy + 3 {
        world.queue(Command::BuildRoad { from: at(xe, hy), to: at(xe, ye), spec: RoadSpec::TWO_WAY });
    }
    world.queue(Command::SetRoadConstruction { enabled: true });
    world.queue(Command::SetRoadPrices { enabled: true });
    world
}

/// Point de départ de la caméra : le bout de la route de départ sur une
/// carte vierge, le centre de la carte sinon.
#[must_use]
pub fn start_focus(world: &World) -> [f32; 3] {
    let roads = world.roads();
    // Carte neuve à échangeurs : sur le trèfle (le premier tronçon d'avenue
    // posé passe sous l'autoroute).
    if world.buildings().live_count() == 0 {
        if let Some((_, seg)) = roads.segments().find(|(_, s)| s.spec == RoadSpec::AVENUE) {
            if let (Some(a), Some(b)) = (roads.node(seg.a), roads.node(seg.b)) {
                let (x, z) = ((a.pos.x.to_f32() + b.pos.x.to_f32()) * 0.5, (a.pos.y.to_f32() + b.pos.y.to_f32()) * 0.5);
                return [x, altitude_at(world, x, z), z];
            }
        }
    }
    if world.buildings().live_count() == 0 && roads.live_segments() > 0 && roads.live_segments() <= 4 {
        if let Some((_, seg)) = roads.segments().last() {
            if let Some(node) = roads.node(seg.b) {
                let (x, z) = (node.pos.x.to_f32(), node.pos.y.to_f32());
                return [x, altitude_at(world, x, z), z];
            }
        }
    }
    map_center(world)
}

/// Centres des échangeurs d'autoroute (x, z) : nœuds où une bretelle
/// rejoint une avenue, regroupés par avenue.
#[must_use]
pub fn interchange_centers(world: &World) -> Vec<[f32; 2]> {
    let roads = world.roads();
    let mut groups: Vec<(f32, Vec<f32>)> = Vec::new();
    for (id, node) in roads.nodes() {
        let arms = roads.neighbors(id);
        let has = |spec: RoadSpec| arms.iter().any(|e| roads.segment(e.segment).is_some_and(|s| s.spec == spec));
        if !(has(RoadSpec::HIGHWAY_RAMP) && has(RoadSpec::AVENUE)) {
            continue;
        }
        let (x, z) = (node.pos.x.to_f32(), node.pos.y.to_f32());
        match groups.iter_mut().find(|(gx, _)| (gx - x).abs() < 2.0) {
            Some((_, zs)) => zs.push(z),
            None => groups.push((x, vec![z])),
        }
    }
    groups.sort_by(|a, b| a.0.total_cmp(&b.0));
    groups.into_iter().map(|(x, zs)| [x, zs.iter().sum::<f32>() / zs.len() as f32]).collect()
}

/// Petit pâté de maisons pour les tests d'outils : carte de 64 × 64 tuiles
/// (512 m), deux rues, un îlot zoné, et de la place libre au sud.
#[must_use]
pub fn small_block() -> World {
    // Vérification des outils : l'électricité, l'eau et la pollution n'y comptent pas.
    let config = SimConfig {
        road_access_radius_tiles: 3,
        road_construction: false,
        road_prices: false,
        power_required: false,
        water_required: false,
        pollution: false,
        ..SimConfig::default()
    };
    // Sans fleuve : le pâté et la place libre autour restent au sec.
    let params = WorldGenParams { river: None, ..WorldGenParams::default() };
    let mut world = World::generated(config, 0x0C17_CAFE, params, 64, 64);
    let at = |x: i32, y: i32| Point::new(tile_center_m(x), tile_center_m(y));
    for (from, to) in [((8, 20), (56, 20)), ((8, 20), (8, 32)), ((56, 20), (56, 32))] {
        world.queue(Command::BuildRoad { from: at(from.0, from.1), to: at(to.0, to.1), spec: RoadSpec::TWO_WAY });
    }
    world.queue(Command::ZoneRect { rect: Rect::new(10, 21, 54, 23), zone: ZoneType::Residential });
    world.queue(Command::ZoneRect { rect: Rect::new(10, 17, 54, 19), zone: ZoneType::Commercial });
    world
}

/// Tous les services, le long de rues parallèles sur un terrain plat
/// (vérification visuelle).
#[must_use]
pub fn service_parade() -> World {
    const TILES: u32 = 192;
    /// Entre deux rues (m) : deux parcelles dos à dos.
    const STREETS_M: i32 = 224;
    let budget = sim_core::BudgetParams { start_funds_cents: 1_000_000_000, ..Default::default() };
    let config = SimConfig { road_construction: false, road_prices: false, budget, ..SimConfig::default() };
    let mut world = World::new(config, 7, Terrain::at_altitude(TILES, TILES, 500));
    // Vérification des modèles : tous posés sur une carte sèche, comme avant
    // les règles de l'eau (la station de pompage et la sortie d'égout
    // demandent un rivage depuis).
    world.set_rules(sim_core::WATER_RULES - 1);
    let at = |x: i32, y: i32| Point::new(Fixed::from_int(x), Fixed::from_int(y));
    let (left, right) = (80, TILES as i32 * 8 - 80);
    let (mut x, mut street, mut side) = (left, 160, -1);
    let road = |world: &mut World, y| world.queue(Command::BuildRoad { from: at(left - 30, y), to: at(right + 30, y), spec: RoadSpec::TWO_WAY });
    road(&mut world, street);
    // Port et marina demandent de l'eau derrière eux : pas sur cette carte.
    // Les aéroports (règles 21, parcelles de 300 à 900 m) et le fret (règles
    // 22) sont dans la démo.
    for kind in sim_core::ServiceKind::ALL.iter().filter(|k| !k.on_water() && !k.is_airport() && !k.is_freight()) {
        let width = kind.cells().0 * 8;
        if x + width > right {
            x = left;
            side = -side;
            if side < 0 {
                street += STREETS_M;
                road(&mut world, street);
            }
        }
        world.queue(Command::BuildService { kind: *kind, at: at(x + width / 2, street + side * 20) });
        x += width + 8;
    }
    all_modules(&mut world);
    world
}

/// Les services procéduraux (`civic.rs`) dans chacun des quatre quartiers :
/// une rangée par quartier, le long de rues est-ouest
/// (`CITYMAYOR_SERVICES=civic`).
#[must_use]
pub fn civic_parade() -> World {
    use crate::massing::District;
    const TILES: u32 = 416;
    let budget = sim_core::BudgetParams { start_funds_cents: 1_000_000_000, ..Default::default() };
    let config = SimConfig { road_construction: false, road_prices: false, budget, ..SimConfig::default() };
    let mut world = World::new(config, 7, Terrain::at_altitude(TILES, TILES, 500));
    let at = |x: i32, y: i32| Point::new(Fixed::from_int(x), Fixed::from_int(y));
    let (left, right) = (60, TILES as i32 * 8 - 60);
    // (rue, début, genres) : une rangée par quartier et par famille.
    let mut rows: Vec<(i32, i32, Vec<sim_core::ServiceKind>)> = Vec::new();
    for program in [
        crate::civic::Program::Hall,
        crate::civic::Program::School,
        crate::civic::Program::Care,
        crate::civic::Program::Rescue,
        crate::civic::Program::Depot,
        crate::civic::Program::Works,
    ] {
        let all: Vec<sim_core::ServiceKind> = sim_core::ServiceKind::ALL.iter().copied().filter(|k| crate::civic::Program::of(*k) == Some(program)).collect();
        // Sept au plus par rangée, pour qu’elle tienne dans un quartier.
        for (kinds, district) in all.chunks(7).flat_map(|c| District::ALL.into_iter().map(move |d| (c.to_vec(), d))) {
            let need: i32 = kinds.iter().map(|k| k.cells().0 * 8 + 8).sum();
            // Première rue libre dont la rangée, côté nord, tombe toute dans
            // ce quartier.
            'search: for street in (130..TILES as i32 * 8 - 40).step_by(104) {
                if rows.iter().any(|(s, ..)| (s - street).abs() < 100) {
                    continue;
                }
                let mut x = left;
                while x + need < right {
                    let mut cursor = x;
                    let fits = kinds.iter().all(|k| {
                        let (w, d) = (k.cells().0 * 8, k.cells().1 * 8);
                        let centre = [(cursor + w / 2) as f32, (street - 6 - d / 2) as f32];
                        cursor += w + 8;
                        District::at(centre).0 == district
                    });
                    if fits {
                        rows.push((street, x, kinds.clone()));
                        break 'search;
                    }
                    x += 16;
                }
            }
        }
    }
    for (street, x0, kinds) in rows {
        let need: i32 = kinds.iter().map(|k| k.cells().0 * 8 + 8).sum();
        world.queue(Command::BuildRoad { from: at(x0 - 30, street), to: at(x0 + need + 30, street), spec: RoadSpec::TWO_WAY });
        let mut x = x0;
        for kind in &kinds {
            let (width, depth) = (kind.cells().0 * 8, kind.cells().1 * 8);
            world.queue(Command::BuildService { kind: *kind, at: at(x + width / 2, street - 6 - depth / 2) });
            x += width + 8;
        }
    }
    all_modules(&mut world);
    world
}

/// `CITYMAYOR_MODULES=all` : chaque service reçoit tous ses modules. Les
/// services posés, la carte passe aux règles actuelles (celle de tous les
/// services en garde d'anciennes, d'avant les modules).
fn all_modules(world: &mut World) {
    if std::env::var_os("CITYMAYOR_MODULES").is_some() {
        world.tick();
        world.set_rules(sim_core::RULES);
        let services: Vec<_> = world.services().iter().map(|s| (s.id, s.kind)).collect();
        for (id, kind) in services {
            for module in sim_core::ServiceModule::for_kind(kind) {
                world.queue(Command::BuildModule { service: id, module });
            }
        }
    }
}

/// Côté de la carte des échangeurs (tuiles).
pub const INTERCHANGE_TEST_TILES: u32 = 200;
/// Axe de l'autoroute de cette carte (m, d'ouest en est).
pub const INTERCHANGE_TEST_AXIS_M: f32 = 800.0;

/// Centres des échangeurs de la carte de test, le long de l'autoroute (m),
/// et leurs modèles dans l'ordre.
pub const INTERCHANGE_TEST_X: [f32; 3] = [300.0, 800.0, 1300.0];
pub const INTERCHANGE_TEST_KINDS: [sim_core::interchange::InterchangeKind; 3] = sim_core::interchange::InterchangeKind::ALL;

/// Échangeur `k` de la carte de test : ses routes, et les bouts nord et
/// sud de son avenue.
#[must_use]
pub fn interchange_test_plan(k: usize) -> (Vec<sim_core::RoadPiece>, [f32; 2], [f32; 2]) {
    use sim_core::interchange::{Frame, pieces};
    let plan = pieces(INTERCHANGE_TEST_KINDS[k], Frame::east(f64::from(INTERCHANGE_TEST_X[k]), f64::from(INTERCHANGE_TEST_AXIS_M)));
    let ends: Vec<[f32; 2]> = plan.iter().filter(|p| p.spec == RoadSpec::AVENUE).flat_map(|p| [p.from, p.to]).map(|p| [p.x.to_f32(), p.y.to_f32()]).collect();
    let north = ends.iter().copied().min_by(|a, b| a[1].total_cmp(&b[1])).unwrap_or_default();
    let south = ends.iter().copied().max_by(|a, b| a[1].total_cmp(&b[1])).unwrap_or_default();
    (plan, north, south)
}

/// La carte des échangeurs, les trois déjà posés (vidéo de conduite).
#[must_use]
pub fn interchanges_built() -> World {
    let mut world = interchange_test();
    world.tick();
    for k in 0..3 {
        world.queue(Command::BuildRoads { pieces: interchange_test_plan(k).0 });
    }
    world
}

/// Une autoroute à chaussées séparées d'ouest en est sur un terrain plat :
/// la place de poser les trois échangeurs (vérification visuelle).
#[must_use]
pub fn interchange_test() -> World {
    let budget = sim_core::BudgetParams { start_funds_cents: 1_000_000_000, ..Default::default() };
    let config = SimConfig { road_construction: false, road_prices: false, budget, ..SimConfig::default() };
    let tiles = INTERCHANGE_TEST_TILES;
    let mut world = World::new(config, 7, Terrain::at_altitude(tiles, tiles, 500));
    let d = sim_core::interchange::CARRIAGEWAY_OFFSET_M;
    let (axis, end) = (f64::from(INTERCHANGE_TEST_AXIS_M), f64::from(tiles * 8) - 20.0);
    let at = |x: f64, y: f64| sim_core::interchange::point((x, y));
    world.queue(Command::BuildRoad { from: at(20.0, axis + d), to: at(end, axis + d), spec: RoadSpec::HIGHWAY_ONE_WAY });
    world.queue(Command::BuildRoad { from: at(end, axis - d), to: at(20.0, axis - d), spec: RoadSpec::HIGHWAY_ONE_WAY });
    world
}

/// Carrefours de la carte « ronds-points » (`CITYMAYOR_TOOLTEST=ronds-points`) :
/// trois rues nord-sud (la troisième en biais) croisent une rue et une
/// avenue est-ouest.
pub const ROUNDABOUTS_TEST: [[f32; 2]; 6] = [[300.0, 300.0], [600.0, 300.0], [857.0, 300.0], [300.0, 650.0], [600.0, 650.0], [909.0, 650.0]];

/// Carte « ronds-points » : un quadrillage de carrefours, des logements,
/// des commerces et des bureaux (de la circulation), rien d'autre.
#[must_use]
pub fn roundabouts_test() -> World {
    let budget = sim_core::BudgetParams { start_funds_cents: 1_000_000_000, ..Default::default() };
    let config = SimConfig {
        road_construction: false,
        building_construction: false,
        road_prices: false,
        budget,
        power_required: false,
        water_required: false,
        pollution: false,
        ..SimConfig::default()
    };
    let mut world = World::new(config, 9, Terrain::at_altitude(150, 120, 500));
    let at = |x: f32, z: f32| Point::new(Fixed::from_int(x as i32), Fixed::from_int(z as i32));
    world.queue(Command::BuildRoad { from: at(100.0, 300.0), to: at(1_100.0, 300.0), spec: RoadSpec::TWO_WAY });
    world.queue(Command::BuildRoad { from: at(100.0, 650.0), to: at(1_100.0, 650.0), spec: RoadSpec::AVENUE });
    world.queue(Command::BuildRoad { from: at(300.0, 120.0), to: at(300.0, 860.0), spec: RoadSpec::TWO_WAY });
    world.queue(Command::BuildRoad { from: at(600.0, 120.0), to: at(600.0, 860.0), spec: RoadSpec::TWO_WAY });
    world.queue(Command::BuildRoad { from: at(830.0, 120.0), to: at(940.0, 860.0), spec: RoadSpec::TWO_WAY });
    for (rect, zone) in [
        (Rect::new(42, 30, 68, 35), ZoneType::Residential),
        (Rect::new(82, 41, 104, 46), ZoneType::Residential),
        (Rect::new(42, 76, 68, 79), ZoneType::Commercial),
        (Rect::new(82, 84, 104, 88), ZoneType::Industrial),
    ] {
        world.queue(Command::ZoneRect { rect, zone });
    }
    world
}

/// Carte « rues » (`CITYMAYOR_TOOLTEST=rues`) : abscisse du milieu des rues.
pub const STREETS_TEST_X: f32 = 300.0;
/// Bout est des rues du test : une impasse, donc une raquette (R4c).
pub const STREETS_TEST_END_X: f32 = 700.0;

/// Ordonnée de la rue du type `i` du catalogue sur la carte « rues ».
#[must_use]
pub fn streets_test_row(i: usize) -> f32 {
    100.0 + 60.0 * i as f32
}

/// Une rue de chaque type du catalogue, d'ouest en est, croisées par une
/// avenue nord-sud (sauf les autoroutes), des logements le long des rues.
#[must_use]
pub fn streets_test() -> World {
    let budget = sim_core::BudgetParams { start_funds_cents: 1_000_000_000, ..Default::default() };
    let config = SimConfig {
        road_construction: false,
        road_prices: false,
        budget,
        power_required: false,
        water_required: false,
        pollution: false,
        ..SimConfig::default()
    };
    let mut world = World::new(config, 5, Terrain::at_altitude(200, 200, 500));
    let at = |x: f32, z: f32| Point::new(Fixed::from_int(x as i32), Fixed::from_int(z as i32));
    let mut last_street = 0.0f32;
    for (i, (_, spec)) in RoadSpec::CATALOGUE.iter().enumerate() {
        let z = streets_test_row(i);
        world.queue(Command::BuildRoad { from: at(60.0, z), to: at(STREETS_TEST_END_X, z), spec: *spec });
        if spec.class != sim_core::RoadClass::Highway {
            last_street = z;
            let row = (z / 8.0) as u32;
            world.queue(Command::ZoneRect { rect: Rect::new(10, row.saturating_sub(4), 32, row + 4), zone: ZoneType::Residential });
        }
    }
    world.queue(Command::BuildRoad { from: at(450.0, 60.0), to: at(450.0, last_street + 30.0), spec: RoadSpec::AVENUE });
    // Usure (règles 37) : la rue (rangée 2) fissurée, l'avenue (rangée 9)
    // abîmée, à l'ouest de l'avenue nord-sud.
    world.tick();
    let worn: Vec<(sim_core::SegmentId, u32)> = world
        .roads()
        .segments()
        .filter_map(|(id, s)| {
            let mid = s.curve.eval(Fixed::HALF);
            let (x, z) = (mid.x.to_f32(), mid.y.to_f32());
            let near = |row: usize| (z - streets_test_row(row)).abs() < 1.0 && x < 450.0;
            if near(2) {
                Some((id, 450_000))
            } else if near(9) {
                Some((id, 800_000))
            } else {
                None
            }
        })
        .collect();
    for (id, ppm) in worn {
        world.set_road_wear(id, ppm);
    }
    world
}

/// Quartier en damier, logements et commerces : des coins de rue à vérifier.
#[must_use]
pub fn corner_district() -> World {
    // Vérification visuelle : l'électricité, l'eau et la pollution n'y comptent pas.
    let config = SimConfig {
        road_construction: false,
        road_prices: false,
        road_access_radius_tiles: 3,
        power_required: false,
        water_required: false,
        pollution: false,
        ..SimConfig::default()
    };
    let mut world = World::new(config, 11, Terrain::at_altitude(80, 80, 500));
    let at = |x: i32, y: i32| Point::new(Fixed::from_int(x), Fixed::from_int(y));
    for k in 0..5 {
        let c = 100 + 100 * k;
        for (from, to) in [(at(60, c), at(560, c)), (at(c, 60), at(c, 560))] {
            world.queue(Command::BuildRoad { from, to, spec: RoadSpec::TWO_WAY });
        }
    }
    for k in 0..5u32 {
        let zone = if k % 2 == 0 { ZoneType::Residential } else { ZoneType::Commercial };
        world.queue(Command::ZoneRect { rect: Rect::new(8, 8 + 12 * k, 70, 19 + 12 * k), zone });
    }
    world
}

/// Rangée (tuiles) de l'autoroute de la démo.
pub const DEMO_HIGHWAY_ROW: u32 = 9;
/// Rayon de l'anneau du rond-point de la démo (m).
pub const DEMO_ROUNDABOUT_RADIUS_M: i32 = 20;
/// Longueur (tuiles) du tronçon d'autoroute laissé au chantier.
const DEMO_HIGHWAY_WORKS_TILES: u32 = 36;

/// Ouvre le chantier de la démo : le dernier tronçon de l'autoroute, avec
/// la durée de travaux normale (la route ouvrira en cours de partie).
pub fn demo_road_works(world: &mut World) {
    world.queue(Command::SetRoadConstruction { enabled: true });
    let hy = DEMO_HIGHWAY_ROW;
    let at = |x: u32| Point::new(tile_center_m(x as i32), tile_center_m(hy as i32));
    // Extrémité est actuelle de l'autoroute : le nœud le plus à l'est sur sa rangée.
    let east = world
        .roads()
        .segments()
        .filter(|(_, s)| s.spec == RoadSpec::HIGHWAY)
        .flat_map(|(_, s)| [s.a, s.b])
        .filter_map(|n| world.roads().node(n).map(|node| node.pos))
        .max_by_key(|p| p.x);
    if let Some(from) = east {
        let x0 = (from.x.to_f32() / world.config().tile_size_m as f32) as u32;
        let x1 = (x0 + DEMO_HIGHWAY_WORKS_TILES).min(DEMO_MAP_TILES - 7);
        if x1 > x0 + 4 {
            world.queue(Command::BuildRoad { from, to: at(x1), spec: RoadSpec::HIGHWAY });
        }
    }
    // La démo est posée : à partir d'ici, les routes se paient.
    world.queue(Command::SetRoadPrices { enabled: true });
}

/// Repères de la démo (pour le tour de captures) : nom et point visé (m).
#[must_use]
pub fn demo_landmarks(world: &World) -> Vec<(&'static str, [f32; 3])> {
    let mut marks = Vec::new();
    let mid = |s: &sim_core::RoadSegment| {
        let p = s.curve.eval(Fixed::HALF);
        let (x, z) = (p.x.to_f32(), p.y.to_f32());
        [x, altitude_at(world, x, z), z]
    };
    if let Some(r) = world.roads().roundabouts().first() {
        let (x, z) = (r.center.x.to_f32(), r.center.y.to_f32());
        marks.push(("rond-point", [x, altitude_at(world, x, z), z]));
        // Un point de l'anneau, pour voir les véhicules de près.
        let rx = x + r.radius_m.to_f32();
        marks.push(("rond-point-route", [rx, altitude_at(world, rx, z), z]));
    }
    let now = world.current_tick();
    if let Some((_, s)) = world.roads().segments().find(|(_, s)| !s.is_open(now)) {
        marks.push(("chantier", mid(s)));
    }
    if let Some((_, s)) = world.roads().segments().find(|(_, s)| s.spec == RoadSpec::HIGHWAY && s.is_open(now)) {
        marks.push(("autoroute", mid(s)));
    }
    if let Some((_, s)) = world.roads().segments().find(|(_, s)| s.spec == RoadSpec::BOULEVARD) {
        marks.push(("boulevard", mid(s)));
    }
    if let Some((_, s)) = world.roads().segments().find(|(_, s)| s.spec == RoadSpec::ONE_WAY_SINGLE) {
        marks.push(("sens-unique", mid(s)));
    }
    // Pont : le premier point de boulevard au-dessus de l'eau.
    if let Some(p) = roads(world).iter().filter(|s| s.spec == RoadSpec::BOULEVARD).find_map(|s| {
        s.points.iter().zip(&s.structure).find(|(p, k)| **k == crate::profile::Structure::Bridge && altitude_at(world, p[0], p[2]) < 0.0).map(|(p, _)| *p)
    }) {
        marks.push(("pont", p));
    }
    // Carrefours : un croisement de rues, un carrefour de grande artère.
    let degree = |node: sim_core::NodeId, big: bool| {
        world
            .roads()
            .segments()
            .filter(|(_, s)| (s.a == node || s.b == node) && s.is_open(now))
            .filter(|(_, s)| !big || matches!(s.spec.class, sim_core::RoadClass::Avenue | sim_core::RoadClass::Boulevard))
            .count()
    };
    let at_node = |pos: sim_core::Point| {
        let (x, z) = (pos.x.to_f32(), pos.y.to_f32());
        [x, altitude_at(world, x, z), z]
    };
    if let Some((_, node)) = world.roads().nodes().find(|(id, _)| degree(*id, false) >= 4) {
        marks.push(("carrefour", at_node(node.pos)));
    }
    let ring_node = |id: sim_core::NodeId| world.roads().roundabouts().iter().any(|r| r.nodes.contains(&id));
    if let Some((_, node)) = world.roads().nodes().find(|(id, _)| !ring_node(*id) && degree(*id, true) >= 2 && degree(*id, false) >= 3) {
        marks.push(("carrefour-artere", at_node(node.pos)));
    }
    // Trottoir le plus animé : le commerce le plus entouré.
    let places: Vec<(bool, [f32; 2])> = world
        .buildings()
        .iter()
        .filter(|(_, b)| b.complete)
        .filter_map(|(_, b)| {
            let lot = world.lots().at(b.tile)?;
            let reach = lot.depth.to_f32() * 0.5 + 1.5;
            Some((b.kind == BuildingKind::Shop, [lot.center.x.to_f32() + lot.front.x.to_f32() * reach, lot.center.y.to_f32() + lot.front.y.to_f32() * reach]))
        })
        .collect();
    let around = |p: [f32; 2]| places.iter().filter(|(_, q)| (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) < 60.0 * 60.0).count();
    if let Some((_, p)) = places.iter().filter(|(shop, _)| *shop).max_by_key(|(_, p)| around(*p)) {
        marks.push(("pietons", [p[0], altitude_at(world, p[0], p[1]), p[1]]));
    }
    // Eau (règles 20) : le quai du port, la marina, un embarcadère.
    let on_water = |p: sim_core::Point| {
        let (x, z) = (p.x.to_f32(), p.y.to_f32());
        [x, crate::nature::surface_altitude_m(world, x, z), z]
    };
    if let Some(port) = world.ports().first() {
        marks.push(("port", on_water(port.dock)));
    }
    if let Some(dock) = world.services().iter().find(|s| s.kind == sim_core::ServiceKind::Marina).and_then(|s| world.dock_of(&s.plot)) {
        marks.push(("marina", on_water(dock)));
    }
    let quays: Vec<u32> = world.ports().iter().map(|p| p.stop).collect();
    if let Some(stop) = world.transit().and_then(|t| t.stops().iter().find(|s| s.kind == sim_core::transit::StopKind::Ferry && !quays.contains(&s.id))) {
        marks.push(("embarcadere", on_water(stop.at)));
    }
    // Avions (règles 21) : le milieu de la piste, et l'aire de stationnement.
    if let Some(s) = world.services().iter().find(|s| s.kind.is_airport()) {
        let p = s.plot.at(Fixed::from_int(120), Fixed::from_int(-40));
        let (x, z) = (p.x.to_f32(), p.y.to_f32());
        marks.push(("aeroport", [x, altitude_at(world, x, z), z]));
        let p = s.plot.at(Fixed::ZERO, Fixed::from_int(20));
        let (x, z) = (p.x.to_f32(), p.y.to_f32());
        marks.push(("aerogare", [x, altitude_at(world, x, z), z]));
    }
    // Fret (règles 22) : la gare de fret (voies et portique), le quai du port
    // de fret, le terminal aérien.
    let find = |kind| world.services().iter().find(|s| s.kind == kind);
    if let Some(s) = find(sim_core::ServiceKind::CargoStation) {
        let p = s.plot.at(Fixed::ZERO, Fixed::from_int(-8));
        let (x, z) = (p.x.to_f32(), p.y.to_f32());
        marks.push(("fret", [x, altitude_at(world, x, z), z]));
    }
    if let Some(s) = find(sim_core::ServiceKind::CargoPort) {
        let p = s.plot.at(Fixed::ZERO, -s.plot.half_depth);
        marks.push(("port-fret", on_water(p)));
    }
    if let Some(s) = find(sim_core::ServiceKind::AirCargoTerminal) {
        let p = s.plot.at(Fixed::ZERO, Fixed::from_int(-20));
        let (x, z) = (p.x.to_f32(), p.y.to_f32());
        marks.push(("fret-aerien", [x, altitude_at(world, x, z), z]));
    }
    // Ponts levants (règles 23) : les deux premières travées.
    for (name, span) in ["pont-levant", "pont-levant-2"].into_iter().zip(crate::lift::spans(world, &roads(world))) {
        marks.push((name, span.center));
    }
    marks
}

/// Nœuds de carrefour à inspecter (`CITYMAYOR_NODES`) : tous les nœuds
/// de trois bras ou plus, et les coudes, avec leur description.
#[must_use]
pub fn junction_nodes(world: &World) -> Vec<(String, [f32; 3])> {
    let roads = world.roads();
    let mut out = Vec::new();
    for (id, node) in roads.nodes() {
        let segs: Vec<_> = roads.segments().filter(|(_, s)| s.a == id || s.b == id).map(|(_, s)| s).collect();
        if segs.len() < 2 {
            continue;
        }
        if segs.len() == 2 && segs[0].spec == segs[1].spec {
            // Continuité sans changement de type : seulement si coude.
            let dir = |s: &sim_core::RoadSegment| {
                let d = if s.a == id {
                    s.curve.derivative(Fixed::ZERO)
                } else {
                    let d = s.curve.derivative(Fixed::ONE);
                    sim_core::Point::new(-d.x, -d.y)
                };
                let l = (d.x.to_f32().powi(2) + d.y.to_f32().powi(2)).sqrt().max(1e-4);
                [d.x.to_f32() / l, d.y.to_f32() / l]
            };
            let (a, b) = (dir(segs[0]), dir(segs[1]));
            if a[0] * b[0] + a[1] * b[1] < -0.94 {
                continue;
            }
        }
        let mut kinds: Vec<String> = segs.iter().map(|s| format!("{:?}", s.spec.class).to_lowercase()).collect();
        kinds.sort();
        let (x, z) = (node.pos.x.to_f32(), node.pos.y.to_f32());
        out.push((format!("n{}-{}", id.raw(), kinds.join("-")), [x, altitude_at(world, x, z), z]));
    }
    out
}

/// Bloc de bâtiment prêt à être instancié (boîte alignée sur les axes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BuildingBlock {
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub kind: BuildingKind,
}

impl BuildingBlock {
    #[must_use]
    pub fn center(&self) -> [f32; 3] {
        [(self.min[0] + self.max[0]) * 0.5, (self.min[1] + self.max[1]) * 0.5, (self.min[2] + self.max[2]) * 0.5]
    }
}

/// Bande de chaussée (polyligne + demi-largeur) pour générer un ruban.
#[derive(Clone, Debug, PartialEq)]
pub struct RoadStrip {
    /// Points en mètres, Y = altitude du sol (+ surépaisseur anti z-fighting).
    pub points: Vec<[f32; 3]>,
    /// Demi-largeur revêtue (`roads::Profile::half_width`).
    pub half_width_m: f32,
    pub spec: RoadSpec,
    /// Nœuds de départ et d'arrivée (indices) : carrefours et continuités.
    pub nodes: [u32; 2],
    /// Avancement du chantier `[0, 1]` (1 = route ouverte).
    pub progress: f32,
    /// Centre du rond-point si ce segment appartient à un anneau.
    pub ring_center: Option<[f32; 2]>,
    /// Nature de chaque point : au sol, pont ou tunnel (`profile`).
    pub structure: Vec<crate::profile::Structure>,
    /// Rails de tram dans la chaussée (règles 17 et plus).
    pub tram: bool,
    /// Hauteur voulue à un bout au moins (règles 29) : murs de
    /// soutènement au lieu de talus.
    pub walled: bool,
}

/// Maillage de terrain prêt à téléverser.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TerrainMeshData {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
}

/// Fraction de la tuile réellement occupée par l'emprise d'un bâtiment.
///
/// Laisser un jeu visuel entre bâtiments rend la densité lisible (et évite
/// l'effet "mur continu" quand tout un quartier est bâti).
const FOOTPRINT_RATIO: f32 = 0.72;

/// Hauteur d'un bâtiment, en mètres.
///
/// Dérivée de la capacité (habitants ou emplois) : c'est le seul signal dont
/// dispose le rendu, et il est suffisant pour que la silhouette de la ville
/// raconte la densité. Les niveaux 2/3 (itération 4) affineront cette formule.
#[must_use]
pub fn building_height_m(kind: BuildingKind, capacity: u32) -> f32 {
    let base = match kind {
        BuildingKind::Household => 4.0,
        BuildingKind::Shop => 6.0,
        BuildingKind::Factory => 8.0,
    };
    let per_unit = match kind {
        BuildingKind::Household => 0.55,
        BuildingKind::Shop => 0.70,
        BuildingKind::Factory => 0.50,
    };
    (base + capacity as f32 * per_unit).clamp(6.0, 90.0)
}

/// Boîtes de tous les bâtiments, dans l'ordre des indices de tuiles.
#[must_use]
pub fn buildings(world: &World) -> Vec<BuildingBlock> {
    let tile_size = world.config().tile_size_m as f32;
    let half = tile_size * FOOTPRINT_RATIO * 0.5;
    let grid = world.zoning().grid();

    let mut blocks = Vec::with_capacity(world.buildings().live_count() as usize);
    for (_, building) in world.buildings().iter() {
        let Some((x, y)) = grid.xy(building.tile) else {
            continue;
        };
        let ground = altitude_m(world, building.tile);
        let height = building_height_m(building.kind, world.building_density(building));
        // Fondations : sur une pente, la boîte descend sous le sol au lieu de
        // flotter au-dessus du côté aval.
        let foundation = FOUNDATION_DEPTH_M;
        let cx = (x as f32 + 0.5) * tile_size;
        let cz = (y as f32 + 0.5) * tile_size;
        blocks.push(BuildingBlock { min: [cx - half, ground - foundation, cz - half], max: [cx + half, ground + height, cz + half], kind: building.kind });
    }
    blocks
}

/// Bretelle qui quitte (ou rejoint) une chaussée d'autoroute : là où elle
/// court sous la chaussée (musoir), elle en prend la hauteur, puis s'en
/// écarte en douceur sur [`FOLLOW_FADE_M`]. Sinon, sur un dévers, son
/// remblai recouvre la chaussée voisine (plaques et talus en travers).
fn follow_carriageway(
    points: &mut [[f32; 3]],
    segment: &sim_core::RoadSegment,
    plans: &[(&sim_core::RoadSegment, Vec<[f32; 2]>)],
    done: &[Option<RoadStrip>],
    main: &dyn Fn(RoadSpec) -> bool,
) {
    let n = points.len();
    if n < 2 {
        return;
    }
    let mut along = vec![0.0f32; n];
    for i in 1..n {
        along[i] = along[i - 1] + (points[i][0] - points[i - 1][0]).hypot(points[i][2] - points[i - 1][2]);
    }
    let total = along[n - 1];
    for (j, (other, _)) in plans.iter().enumerate() {
        let Some(deck) = done[j].as_ref() else { continue };
        if !main(other.spec) {
            continue;
        }
        for (node, from_start) in [(segment.a, true), (segment.b, false)] {
            if node != other.a && node != other.b {
                continue;
            }
            // Hauteur de la chaussée au plus près de chaque point.
            let nearest = |p: [f32; 3]| -> (f32, f32) {
                let mut best = (f32::MAX, p[1]);
                for w in deck.points.windows(2) {
                    let (a, b) = (w[0], w[1]);
                    let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
                    let l2 = (dx * dx + dz * dz).max(1e-6);
                    let t = (((p[0] - a[0]) * dx + (p[2] - a[2]) * dz) / l2).clamp(0.0, 1.0);
                    let d = (p[0] - a[0] - dx * t).hypot(p[2] - a[2] - dz * t);
                    if d < best.0 {
                        best = (d, a[1] + (b[1] - a[1]) * t);
                    }
                }
                best
            };
            let from = |i: usize| if from_start { along[i] } else { total - along[i] };
            let near: Vec<(f32, f32)> = points.iter().map(|p| nearest(*p)).collect();
            // Fin du tronçon caché sous la chaussée.
            let hidden = (0..n).filter(|&i| near[i].0 < deck.half_width_m).map(from).fold(0.0f32, f32::max).min(total * 0.5);
            for (i, p) in points.iter_mut().enumerate() {
                let d = from(i);
                let w = if d <= hidden { 1.0 } else { (1.0 - (d - hidden) / FOLLOW_FADE_M).max(0.0) };
                if w > 0.0 {
                    let w = w * w * (3.0 - 2.0 * w);
                    p[1] += (near[i].1 - p[1]) * w;
                }
            }
        }
    }
}

/// Raccord d'une bretelle à la hauteur de sa chaussée (m).
const FOLLOW_FADE_M: f32 = 30.0;

/// Rubans de chaussée, un par segment routier.
#[must_use]
pub fn roads(world: &World) -> Vec<RoadStrip> {
    use crate::profile::{OVERPASS_CLEARANCE_M, cross, densify};
    // Plans (axe au sol, densifié) de chaque segment.
    let mut plans = Vec::with_capacity(world.roads().live_segments() as usize);
    for (id, segment) in world.roads().segments() {
        let Some(polyline) = world.roads().segment_polyline(id, segment.curve.suggested_steps()) else {
            continue;
        };
        let flat: Vec<[f32; 2]> = polyline.iter().map(|p| [p.x.to_f32(), p.y.to_f32()]).collect();
        plans.push((segment, densify(&flat)));
    }
    // Autoroutes d'abord : elles passent au-dessus des routes qu'elles
    // croisent sans carrefour, aussi haut que leur pente le permet ; ces
    // routes descendent ensuite sous leur tablier (passage inférieur).
    let mut strips: Vec<RoadStrip> = Vec::with_capacity(plans.len());
    let mut order: Vec<usize> = (0..plans.len()).collect();
    // Ordre : chaussées d'autoroute, routes qui passent dessous (leurs
    // bouts peuvent descendre), puis le reste (bretelles comprises, qui
    // rejoignent ces bouts à leur niveau).
    let main_highway = |spec: RoadSpec| spec.class == sim_core::RoadClass::Highway && spec.speed_kph >= 100;
    let crosses_under: Vec<bool> = plans
        .iter()
        .map(|(segment, plan)| {
            !main_highway(segment.spec)
                && segment.spec.class != sim_core::RoadClass::Highway
                && plans.iter().any(|(other, oplan)| {
                    main_highway(other.spec)
                        && ![segment.a, segment.b].iter().any(|n| *n == other.a || *n == other.b)
                        && plan.windows(2).any(|w| oplan.windows(2).any(|v| cross(w[0], w[1], v[0], v[1]).is_some()))
                })
        })
        .collect();
    order.sort_by_key(|&k| {
        if main_highway(plans[k].0.spec) {
            0
        } else if crosses_under[k] {
            1
        } else {
            2
        }
    });
    // Bouts abaissés des passages inférieurs (nœud → niveau de chaussée).
    let mut lowered: HashMap<u32, f32> = HashMap::new();
    let length = |p: &[[f32; 2]]| p.windows(2).map(|w| ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2)).sqrt()).collect::<Vec<f32>>();
    let span =
        |p: &[[f32; 2]]| p.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, q| [b[0].min(q[0]), b[1].min(q[1]), b[2].max(q[0]), b[3].max(q[1])]);
    let plan_boxes: Vec<[f32; 4]> = plans.iter().map(|(_, p)| span(p)).collect();
    let mut done: Vec<Option<RoadStrip>> = vec![None; plans.len()];
    // Ronds-points plats : un niveau par anneau (moyenne du sol sous ses
    // nœuds), imposé à l'anneau et aux bouts des routes qui y entrent.
    let mut ring_level: HashMap<u32, f32> = HashMap::new();
    for ring in world.roads().roundabouts() {
        let heights: Vec<f32> = ring
            .nodes
            .iter()
            .filter_map(|n| world.roads().node(*n))
            .map(|n| altitude_at(world, n.pos.x.to_f32(), n.pos.y.to_f32()).max(0.0) + ROAD_LIFT_M)
            .collect();
        let level = heights.iter().sum::<f32>() / heights.len().max(1) as f32;
        for n in &ring.nodes {
            ring_level.insert(n.raw(), level);
        }
    }
    for k in order {
        let (segment, plan) = &plans[k];
        let mut above = Vec::new();
        // Croisements par-dessus (abscisse, demi-largeur de la route
        // enjambée) : là, l'autoroute est un pont, si bas soit-il.
        let mut spans: Vec<(f32, f32)> = Vec::new();
        // Passage inférieur : plafonds sous les autoroutes déjà faites.
        let mut below = Vec::new();
        let highway = segment.spec.class == sim_core::RoadClass::Highway;
        let b = plan_boxes[k];
        let lens = length(plan);
        for (j, (other, oplan)) in plans.iter().enumerate() {
            let ob = plan_boxes[j];
            if j == k || ob[0] > b[2] || b[0] > ob[2] || ob[1] > b[3] || b[1] > ob[3] {
                continue;
            }
            let other_highway = other.spec.class == sim_core::RoadClass::Highway;
            if highway == other_highway || [segment.a, segment.b].iter().any(|n| *n == other.a || *n == other.b) {
                continue;
            }
            let olens = length(oplan);
            let mut sa = 0.0;
            for (w, la) in plan.windows(2).zip(&lens) {
                for ((v, _), oi) in oplan.windows(2).zip(&olens).zip(0..) {
                    let Some((t, u)) = cross(w[0], w[1], v[0], v[1]) else { continue };
                    let at = sa + la * t;
                    if highway {
                        // Au-dessus d'une route au sol.
                        let (x, z) = (w[0][0] + (w[1][0] - w[0][0]) * t, w[0][1] + (w[1][1] - w[0][1]) * t);
                        above.push((at, altitude_at(world, x, z).max(0.0) + ROAD_LIFT_M + OVERPASS_CLEARANCE_M));
                        spans.push((at, crate::roads::Profile::of(other.spec).half_width()));
                    } else if let Some(deck) = done[j].as_ref() {
                        // Sous le tablier tel qu'il est.
                        let (p, q) = (deck.points[oi], deck.points[oi + 1]);
                        below.push((at, p[1] + (q[1] - p[1]) * u - crate::profile::UNDERPASS_CLEARANCE_M));
                    }
                }
                sa += la;
            }
        }
        let ring = ring_level.contains_key(&segment.a.raw()) && ring_level.contains_key(&segment.b.raw());
        let level = |n: sim_core::NodeId| ring_level.get(&n.raw()).or_else(|| lowered.get(&n.raw())).copied();
        let mut ends = [level(segment.a), level(segment.b)];
        if !below.is_empty() && !ring {
            // Trop peu de longueur pour descendre sous le tablier depuis le
            // sol : les bouts descendent aussi (les bretelles suivent).
            let total: f32 = lens.iter().sum();
            let ground = |p: [f32; 2]| altitude_at(world, p[0], p[1]).max(0.0) + ROAD_LIFT_M;
            let (g0, g1) = (ground(plan[0]), ground(plan[plan.len() - 1]));
            let grade = crate::profile::UNDERPASS_GRADE * 0.95;
            let (mut need0, mut need1) = (g0, g1);
            for (at, max_y) in &below {
                need0 = need0.min(max_y + at * grade);
                need1 = need1.min(max_y + (total - at) * grade);
            }
            for (end, need, g, node) in [(0, need0, g0, segment.a), (1, need1, g1, segment.b)] {
                if need < g - 0.05 && ends[end].is_none() {
                    ends[end] = Some(need);
                    lowered.insert(node.raw(), need);
                }
            }
        }
        let height = |n: sim_core::NodeId| world.roads().node(n).map_or(0.0, |n| n.elevation.to_f32());
        // Tranchée d'un passage inférieur : murs de soutènement.
        let walled = height(segment.a) != 0.0 || height(segment.b) != 0.0 || !below.is_empty();
        let (points, structure) = if let (true, Some(ya)) = (ring, ends[0]) {
            // Tronçon d'anneau : plat.
            (plan.iter().map(|p| [p[0], ya, p[1]]).collect(), vec![crate::profile::Structure::Ground; plan.len()])
        } else {
            crate::profile::profile_under(world, plan, segment.spec, ROAD_LIFT_M, &above, &below, ends, [height(segment.a), height(segment.b)])
        };
        let mut points = points;
        if highway && !main_highway(segment.spec) {
            follow_carriageway(&mut points, segment, &plans, &done, &main_highway);
        }
        let mut structure = structure;
        if !spans.is_empty() {
            // Tablier au-dessus de la route enjambée, culées comprises.
            let mut s = 0.0;
            for i in 0..plan.len() {
                if i > 0 {
                    s += ((plan[i][0] - plan[i - 1][0]).powi(2) + (plan[i][1] - plan[i - 1][1]).powi(2)).sqrt();
                }
                if spans.iter().any(|(at, half)| (s - at).abs() <= half + 3.0) {
                    structure[i] = crate::profile::Structure::Bridge;
                }
            }
        }
        let ring_center = world
            .roads()
            .roundabouts()
            .iter()
            .find(|r| r.nodes.contains(&segment.a) && r.nodes.contains(&segment.b))
            .map(|r| [r.center.x.to_f32(), r.center.y.to_f32()]);
        done[k] = Some(RoadStrip {
            points,
            half_width_m: crate::roads::Profile::of(segment.spec).half_width(),
            spec: segment.spec,
            nodes: [segment.a.raw(), segment.b.raw()],
            progress: segment.construction_progress(world.current_tick()).to_f32(),
            ring_center,
            structure,
            tram: segment.tram,
            walled,
        });
    }
    strips.extend(done.into_iter().flatten());
    // Ponts levants là où passent les bateaux (règles 23 et plus).
    crate::lift::mark(world, &mut strips);
    strips
}

/// Maillage du terrain : un sommet par tuile, deux triangles par cellule.
#[must_use]
pub fn terrain(world: &World) -> TerrainMeshData {
    let terrain = world.terrain();
    let (width, height) = (terrain.width(), terrain.height());
    let tile_size = world.config().tile_size_m as f32;
    let count = (width as usize) * (height as usize);

    let mut positions = Vec::with_capacity(count);
    let mut normals = Vec::with_capacity(count);
    for y in 0..height {
        for x in 0..width {
            let Some(tile) = world.zoning().grid().tile_at(x, y) else {
                continue;
            };
            positions.push([(x as f32 + 0.5) * tile_size, altitude_m(world, tile), (y as f32 + 0.5) * tile_size]);
            normals.push([0.0, 1.0, 0.0]);
        }
    }

    let mut indices = Vec::with_capacity(count * 6);
    for y in 0..height.saturating_sub(1) {
        for x in 0..width.saturating_sub(1) {
            let i = y * width + x;
            let right = i + 1;
            let down = i + width;
            let down_right = down + 1;
            indices.extend_from_slice(&[i, down, right, right, down, down_right]);
        }
    }

    TerrainMeshData { positions, normals, indices }
}

/// Profondeur des fondations sous l'altitude de la tuile (pentes ≤ 4 m/tuile).
const FOUNDATION_DEPTH_M: f32 = 3.0;

/// Surépaisseur de la chaussée au-dessus du terrain. Le sol est creusé sous
/// les routes (`nature::RoadCarve`) : la chaussée reste au ras du sol, sans
/// marche ni talus visible sur terrain plat.
pub(crate) const ROAD_LIFT_M: f32 = 0.08;

/// Deux rives où un barrage est possible chez la ville, celui qui retient le
/// plus d'eau (captures de vérification).
#[must_use]
pub fn dam_site(world: &World) -> Option<(Point, Point)> {
    let heights = world.terrain().heights();
    let size = world.config().tile_size_m;
    let mut best: Option<(i64, (Point, Point))> = None;
    for (tile, _) in heights.iter() {
        let (x, y) = heights.xy(tile)?;
        if x % 5 != 0 || y % 5 != 0 || !world.owns_tile(x, y) || world.terrain().water_level_cm(tile).is_none_or(|cm| cm < 100) {
            continue;
        }
        for (dx, dy) in [(9, 0), (0, 9), (7, 7), (7, -7), (16, 0), (0, 16), (12, 12), (12, -12)] {
            let at = |s: i32| Point::new(Fixed::from_int((x as i32 + dx * s) * size), Fixed::from_int((y as i32 + dy * s) * size));
            if let Ok(dam) = world.plan_dam(at(-1), at(1)) {
                if best.as_ref().is_none_or(|(m, _)| dam.storage_m3 > *m) {
                    best = Some((dam.storage_m3, (dam.from, dam.to)));
                }
            }
        }
    }
    best.map(|(_, site)| site)
}

/// Altitude du sol, en mètres, à une position monde (mètres) : la même
/// surface que le maillage du sol (bilinéaire), prolongée hors carte.
pub(crate) fn altitude_at(world: &World, x: f32, z: f32) -> f32 {
    crate::nature::ground_altitude_m(world, x, z)
}

/// Altitude en mètres d'une tuile (`Fixed` centimètres → f32 mètres).
fn altitude_m(world: &World, tile: sim_core::TileId) -> f32 {
    world.terrain().altitude_cm(tile).map_or(0.0, |cm| cm as f32 / 100.0)
}

/// Couleur d'accent par type de bâtiment (l'overlay de zonage s'y accroche).
#[must_use]
pub fn kind_color(kind: BuildingKind) -> [f32; 3] {
    match kind {
        BuildingKind::Household => [0.78, 0.62, 0.42],
        BuildingKind::Shop => [0.30, 0.55, 0.80],
        BuildingKind::Factory => [0.55, 0.52, 0.48],
    }
}

/// Centre de la carte en mètres, pour cadrer la caméra au démarrage.
#[must_use]
pub fn map_center(world: &World) -> [f32; 3] {
    let tile_size = world.config().tile_size_m as f32;
    let grid = world.zoning().grid();
    [grid.width() as f32 * tile_size * 0.5, 0.0, grid.height() as f32 * tile_size * 0.5]
}

/// Vrai si toutes les coordonnées d'un bloc sont finies et non dégénérées.
#[must_use]
pub fn block_is_sane(block: &BuildingBlock) -> bool {
    block.min.iter().chain(block.max.iter()).all(|v| v.is_finite()) && block.min[0] < block.max[0] && block.min[1] < block.max[1] && block.min[2] < block.max[2]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_maps_have_only_the_highway_entry() {
        std::thread::scope(|scope| {
            for map in MapType::ALL {
                scope.spawn(move || {
                    // Grande carte : l'autoroute traversante et ses échangeurs,
                    // rien de refusé (détail : `motorway::tests`).
                    let mut world = large_map_world(map, 4);
                    assert_eq!(world.tick().rejects().count(), 0, "{map:?}");
                    assert!(world.roads().live_segments() > 40, "{map:?}");
                    assert_eq!(world.territory().map(Territory::count), Some(16));
                });
            }
        });
        let maps = MapType::ALL.into_iter().flat_map(|m| [1, 2].map(|seed| map_world(m, seed)));
        for world in [blank_map(), valley_map()].into_iter().chain(maps) {
            only_the_highway_entry(world);
        }
    }

    fn only_the_highway_entry(mut world: World) {
        for _ in 0..3 {
            world.tick();
        }
        let roads = world.roads();
        assert_eq!(roads.live_segments(), 2, "autoroute d'entrée + rue de départ");
        assert!(roads.segments().any(|(_, s)| s.spec == RoadSpec::HIGHWAY));
        // Livrées ouvertes ; les routes du joueur, elles, passeront par un chantier.
        let now = world.current_tick();
        assert!(roads.segments().all(|(_, s)| s.is_open(now)));
        assert!(world.config().road_construction);
        assert_eq!(world.zoning().count(ZoneType::Residential), 0);
        assert_eq!(world.buildings().live_count(), 0);
        // La caméra démarre au bout de la rue, sur la carte.
        let focus = start_focus(&world);
        assert_ne!(focus, map_center(&world));
        assert!(focus[0] > 0.0 && focus[2] > 0.0);
    }

    /// Démo (règles 15) : deux lignes de bus qui roulent, des voyageurs ;
    /// sous les règles 14, aucun bus.
    #[test]
    fn the_demo_runs_two_bus_lines() {
        let mut world = demo_city_with_rules(sim_core::RULES);
        let report = world.tick();
        let events: Vec<_> =
            report.events.iter().filter(|e| matches!(e, sim_core::SimEvent::CommandRejected { .. } | sim_core::SimEvent::BusStopBuilt { .. })).collect();
        assert_eq!(report.rejects().count(), 0, "{events:?}");
        // Jusqu'au premier balayage complet du trafic (la ville pousse).
        for _ in 0..4_000 {
            if !world.traffic().trips().is_empty() {
                break;
            }
            world.tick();
        }
        let transit = world.transit().expect("transports");
        assert_eq!(
            (transit.stops().len(), transit.lines().len()),
            // Le quai du port et les embarcadères ; la ligne de ferry.
            (DEMO_BUS_STOPS + DEMO_TAXI_STANDS + DEMO_TRAM_STOPS + DEMO_STATIONS.len() + DEMO_SUBWAY.len() + 1 + DEMO_PIERS.len(), 6)
        );
        for i in 0..2 {
            let status = transit.status(i).unwrap();
            assert_eq!(status.state, sim_core::LineState::Running, "ligne {i}");
            assert!(status.running > 0);
        }
        assert!(world.traffic().riders() > 0, "personne dans les bus : {} habitants, {} trajets", world.snapshot().population, world.traffic().trips().len());
        // Poteau sur la rue, abribus sur l'avenue et le boulevard.
        let classes: Vec<_> = (0..DEMO_BUS_STOPS).map(|i| world.roads().segment(transit.place(i).unwrap().segment).unwrap().spec.class).collect();
        assert!(classes.contains(&sim_core::RoadClass::Street) && classes.contains(&sim_core::RoadClass::Boulevard));
        let mut old = demo_city_with_rules(sim_core::TRANSIT_RULES - 1);
        old.set_rules(sim_core::TRANSIT_RULES - 1);
        assert_eq!(old.tick().rejects().count(), 0);
        assert!(old.transit().is_none() && old.services().iter().all(|s| s.kind != sim_core::ServiceKind::BusDepot));
    }

    /// La démo a ses taxis et ses cars (règles 16) ; sous les règles 15,
    /// ni dépôt de taxis ni gare routière.
    #[test]
    fn the_demo_has_taxis_and_coaches() {
        let mut world = demo_city_with_rules(sim_core::RULES);
        let rejects: Vec<_> = world.tick().rejects().cloned().collect();
        assert!(rejects.is_empty(), "{rejects:?}");
        for _ in 0..4_000 {
            if !world.traffic().trips().is_empty() {
                break;
            }
            world.tick();
        }
        let transit = world.transit().expect("transports");
        let stands = transit.stops().iter().filter(|s| s.kind == sim_core::transit::StopKind::Taxi).count();
        assert_eq!(stands, DEMO_TAXI_STANDS);
        assert_eq!(transit.taxi_fleet(), sim_core::transit::TAXIS_PER_DEPOT);
        let (rides, _) = world.traffic().taxi_trips();
        assert!(rides > 0, "personne en taxi");
        let status = &transit.coaches().status()[0];
        assert_eq!(status.state, sim_core::coach::CoachState::Running, "{status:?}");
        assert!(world.coach_flows()[0].visitors > 0);
        let mut old = demo_city_with_rules(sim_core::TAXI_RULES - 1);
        old.set_rules(sim_core::TAXI_RULES - 1);
        assert_eq!(old.tick().rejects().count(), 0);
        assert!(old.services().iter().all(|s| !matches!(s.kind, sim_core::ServiceKind::TaxiDepot | sim_core::ServiceKind::BusStation)));
    }

    #[test]
    fn the_demo_has_a_tram_line() {
        let mut world = demo_city_with_rules(sim_core::RULES);
        let rejects: Vec<_> = world.tick().rejects().cloned().collect();
        assert!(rejects.is_empty(), "{rejects:?}");
        world.tick();
        let transit = world.transit().expect("transports");
        let trams = transit.stops().iter().filter(|s| s.kind == sim_core::transit::StopKind::Tram).count();
        assert_eq!(trams, DEMO_TRAM_STOPS);
        let index = transit.lines().iter().position(|l| l.tram).expect("ligne de tram");
        let status = transit.status(index).unwrap();
        assert_eq!((status.state, status.running), (sim_core::LineState::Running, 3), "{status:?}");
        assert_eq!(transit.running_trams(), (3, sim_core::transit::TRAMS_PER_DEPOT));
        let railed = world.roads().segments().filter(|(_, s)| s.tram).count();
        assert_eq!(railed, 7, "tronçons à rails");
        // Le tracé ne passe que sur des rails, tous posés autour du pâté.
        assert!(status.route.as_ref().unwrap().route.iter().all(|(s, _)| world.roads().segment(*s).is_some_and(|seg| seg.tram)));
        assert!(world.roads().tram_track_m().to_f32() < 1_600.0, "{} m de rails", world.roads().tram_track_m().to_f32());
    }

    #[test]
    fn the_demo_has_a_railway_with_two_stations() {
        let mut world = demo_city_with_rules(sim_core::RULES);
        let rejects: Vec<_> = world.tick().rejects().cloned().collect();
        assert!(rejects.is_empty(), "{rejects:?}");
        world.tick();
        let rails = world.rails().expect("voies");
        let stations: Vec<u32> = world.services().iter().filter(|s| s.kind == sim_core::ServiceKind::TrainStation).map(|s| s.id).collect();
        assert_eq!(stations.len(), DEMO_STATIONS.len());
        assert!(stations.iter().all(|id| rails.station_track(*id).is_some()));
        // Une seule voie continue, d'un bord à l'autre : deux sorties.
        let tile = TILE_M * DEMO_MAP_TILES as f32;
        let size = (Fixed::from_int(tile as i32), Fixed::from_int(tile as i32));
        assert_eq!(rails.exits(size).len(), 2);
        assert!(rails.segments().any(|(_, s)| s.elevated), "viaduc");
        // La route du sud, et la rue de l'aéroport (règles 21).
        assert_eq!(world.level_crossings().len(), 1 + usize::from(world.rules() >= sim_core::AIR_RULES), "passages à niveau");
        let transit = world.transit().unwrap();
        let index = transit.lines().iter().position(|l| l.train).expect("ligne de train");
        let status = transit.status(index).unwrap();
        assert_eq!((status.state, status.running), (sim_core::LineState::Running, 2), "{status:?}");
        let intercity = world.intercity().unwrap();
        assert!(stations.iter().all(|id| intercity.status_of(*id).is_some_and(|s| s.state == sim_core::rail::IntercityState::Running)));
    }

    #[test]
    fn the_demo_has_a_metro_line_in_tunnels_with_a_ramp() {
        let mut world = demo_city_with_rules(sim_core::RULES);
        let rejects: Vec<_> = world.tick().rejects().cloned().collect();
        assert!(rejects.is_empty(), "{rejects:?}");
        world.tick();
        let metro = world.metro().expect("métro");
        let stations: Vec<u32> = world.services().iter().filter(|s| s.kind == sim_core::ServiceKind::SubwayStation).map(|s| s.id).collect();
        assert_eq!(stations.len(), DEMO_SUBWAY.len());
        assert!(stations.iter().all(|id| metro.station_track(*id).is_some()));
        assert!(metro.tunnel_m().to_f32() > 400.0, "tunnels");
        assert!(metro.segments().any(|(_, s)| !s.underground), "rampe vers la surface");
        let transit = world.transit().unwrap();
        let index = transit.lines().iter().position(|l| l.metro).expect("ligne de métro");
        let status = transit.status(index).unwrap();
        assert_eq!(status.state, sim_core::LineState::Running, "{status:?}");
        assert!(status.running >= 2, "{status:?}");
        assert!(transit.lines()[index].stops.iter().all(|s| transit.stops().iter().any(|t| t.id == *s && t.kind == sim_core::transit::StopKind::Metro)));
    }

    #[test]
    fn the_demo_has_a_port_piers_a_ferry_line_and_a_marina() {
        let mut world = demo_city_with_rules(sim_core::RULES);
        let rejects: Vec<_> = world.tick().rejects().cloned().collect();
        assert!(rejects.is_empty(), "{rejects:?}");
        world.tick();
        assert_eq!(world.ports().len(), 1);
        assert!(world.services().iter().any(|s| s.kind == sim_core::ServiceKind::Marina));
        let transit = world.transit().unwrap();
        assert_eq!(transit.ferry_quays() as usize, 1 + DEMO_PIERS.len());
        let index = transit.lines().iter().position(|l| l.ferry).expect("ligne de ferry");
        let status = transit.status(index).unwrap();
        assert_eq!(status.state, sim_core::LineState::Running, "{status:?}");
        assert!(status.running >= 2 && status.route.as_ref().is_some_and(|r| r.water.len() >= 4), "{status:?}");
        // Les navires du port descendent le fleuve jusqu'au bord.
        let seaways = world.seaways().unwrap();
        assert!(seaways.status().iter().all(|s| s.state == sim_core::ferry::SeawayState::Running), "{:?}", seaways.status());
        // Avant les règles 20 : ni port ni rue du quai.
        let mut old = demo_city_with_rules(sim_core::FERRY_RULES - 1);
        old.tick();
        assert!(old.ports().is_empty() && old.services().iter().all(|s| !s.kind.on_water()));
    }

    /// Le pâté de test se peuple (les verrous du terrassement s'y vérifient).
    #[test]
    fn small_block_gets_inhabited() {
        let mut world = small_block();
        for _ in 0..1_500 {
            world.tick();
        }
        assert!(world.buildings().live_count() > 5, "{} bâtiments", world.buildings().live_count());
    }

    /// Simulation et rendu lisent la même altitude, terrassement compris.
    #[test]
    fn simulation_and_render_agree_on_the_ground() {
        let mut world = small_block();
        let at = |x: i32, z: i32| Point::new(Fixed::from_int(x), Fixed::from_int(z));
        world.queue(Command::Terraform {
            stroke: sim_core::TerrainStroke { kind: sim_core::BrushKind::Raise, radius_m: 56, strength: 2, points: vec![at(256, 400); 10] },
        });
        world.tick();
        assert_eq!(world.terrain_revision(), 1);
        for k in 0..4_000u32 {
            // Dans la carte et 60 m autour.
            let (x, z) = ((k * 37 % 632) as f32 - 59.6, (k * 101 % 632) as f32 - 59.3);
            let sim =
                world.altitude_at(Point::new(Fixed::from_ratio((x * 10.0).round() as i32, 10), Fixed::from_ratio((z * 10.0).round() as i32, 10))).to_f32();
            let shown = crate::nature::ground_altitude_m(&world, x, z);
            assert!((sim - shown).abs() < 0.03, "({x}, {z}) : {sim} / {shown}");
        }
    }

    #[test]
    fn the_parade_shows_every_service() {
        let mut world = service_parade();
        world.tick();
        assert_eq!(world.services().len(), sim_core::ServiceKind::ALL.iter().filter(|k| !k.on_water() && !k.is_airport() && !k.is_freight()).count());
        let mesh = crate::urban::buildings_in(&world, &crate::urban::RoadIndex::new(&roads(&world)), 0, 0, 192, 192, true);
        assert!(!mesh.is_empty());
        // Les arbres sont sur leur parcelle, et pas ailleurs.
        let spots = crate::urban::service_tree_spots(&world);
        assert!(spots.len() > 100, "{} arbres", spots.len());
    }

    #[test]
    fn small_block_is_dry_land_with_room_to_build() {
        let world = small_block();
        let max_slope = world.config().max_slope_cm;
        let grid = world.zoning().grid();
        let dry = (12..52).flat_map(|y| (6..58).map(move |x| (x, y)));
        let wet: Vec<_> = dry.filter(|&(x, y)| !grid.tile_at(x, y).is_some_and(|t| world.terrain().is_buildable(t, max_slope))).collect();
        assert!(wet.len() < 40, "{} tuiles non constructibles", wet.len());
    }

    #[test]
    fn demo_city_builds_on_both_banks_with_a_curved_boulevard() {
        let mut world = demo_city();
        world.tick();
        let roads = world.roads();
        assert!(roads.live_segments() >= 20, "{} segments", roads.live_segments());
        // Le boulevard courbe croise des rangées : il est coupé aux carrefours,
        // chaque morceau gardant sa portion de courbe.
        let curved = roads.segments().filter(|(id, seg)| !seg.curve.is_straight() && !roads.is_ring_segment(*id)).count();
        assert!(curved >= 2, "le boulevard doit être courbe ({curved} morceaux)");
        // Tout le catalogue de la démo est présent.
        for spec in [RoadSpec::AVENUE, RoadSpec::TWO_WAY, RoadSpec::BOULEVARD, RoadSpec::ONE_WAY_SINGLE, RoadSpec::HIGHWAY, RoadSpec::GRAVEL] {
            assert!(roads.segments().any(|(_, s)| s.spec == spec), "{spec:?} absent de la démo");
        }
        assert_eq!(roads.roundabouts().len(), 1);
        // Centrale, eau et décharge posées.
        assert_eq!(
            world.services().len(),
            1 + DEMO_WATERWORKS.len()
                + 1
                + DEMO_HEALTH.len()
                + DEMO_POLICE.len()
                + 1
                + DEMO_SCHOOLS.len()
                + 1
                + DEMO_TAXIS.len()
                + 1
                + DEMO_STATIONS.len()
                + DEMO_SUBWAY.len()
                + 2 // port de voyageurs, marina
                + 1 // aéroport régional
                + DEMO_FREIGHT.len()
        );
        // Les trois terminaux de fret travaillent.
        let freight = world.freight().expect("fret");
        for (kind, _) in DEMO_FREIGHT {
            let id = world.services().iter().find(|s| s.kind == kind).map(|s| s.id).expect("terminal");
            assert_eq!(freight.status_of(id).map(|s| s.state), Some(sim_core::freight::FreightState::Running), "{kind:?}");
        }
        assert!(world.services().iter().any(|s| s.kind == DEMO_LANDFILL.0));
        // Aucune route ne part d'une tuile noyée.
        let tile = world.config().tile_size_m as f32;
        for (_, node) in roads.nodes() {
            let (x, z) = (node.pos.x.to_f32() / tile, node.pos.y.to_f32() / tile);
            let id = world.zoning().grid().tile_at(x as u32, z as u32).unwrap();
            assert!(world.terrain().altitude_cm(id).unwrap() > 0, "nœud dans l'eau");
        }
    }

    fn demo() -> World {
        let config = SimConfig { road_construction: false, road_prices: false, ..SimConfig::default() };
        let mut world = World::new(config, 21, Terrain::flat(32, 32));
        world.queue(Command::BuildRoad {
            from: Point::new(tile_center_m(2), tile_center_m(8)),
            to: Point::new(tile_center_m(28), tile_center_m(8)),
            spec: RoadSpec::TWO_WAY,
        });
        world.queue(Command::BuildCurve {
            from: Point::new(tile_center_m(8), tile_center_m(8)),
            to: Point::new(tile_center_m(8), tile_center_m(28)),
            from_handle: Point::new(Fixed::from_int(12), Fixed::from_int(6)),
            to_handle: Point::new(Fixed::from_int(-6), Fixed::from_int(-12)),
            spec: RoadSpec::TWO_WAY,
        });
        world.queue(Command::ZoneRect { rect: Rect::new(3, 9, 26, 11), zone: ZoneType::Residential });
        world.queue(Command::ZoneRect { rect: Rect::new(3, 6, 26, 7), zone: ZoneType::Commercial });
        for _ in 0..400 {
            world.tick();
        }
        world
    }

    #[test]
    fn blocks_match_the_simulation_one_for_one() {
        let world = demo();
        let blocks = buildings(&world);
        assert_eq!(blocks.len() as u32, world.buildings().live_count());
        assert!(!blocks.is_empty(), "la démo doit produire des bâtiments");
        for block in &blocks {
            assert!(block_is_sane(block), "bloc invalide: {block:?}");
        }
    }

    #[test]
    fn heights_grow_with_capacity_and_stay_bounded() {
        let small = building_height_m(BuildingKind::Household, 6);
        let big = building_height_m(BuildingKind::Household, 48);
        assert!(big > small);
        assert!(building_height_m(BuildingKind::Factory, 0) >= 6.0);
        assert!(building_height_m(BuildingKind::Shop, 10_000) <= 90.0);
    }

    #[test]
    fn roads_are_curved_polylines_not_chords() {
        let world = demo();
        let strips = roads(&world);
        assert_eq!(strips.len(), world.roads().live_segments() as usize);
        let curved = strips.iter().find(|s| s.points.len() > 16).expect("un segment courbe doit produire une longue polyligne");
        assert!(curved.points.iter().flatten().all(|v| v.is_finite()));
        assert!(curved.half_width_m > 0.0);
    }

    #[test]
    fn terrain_mesh_is_well_formed() {
        let world = demo();
        let mesh = terrain(&world);
        let count = (world.terrain().width() * world.terrain().height()) as usize;
        assert_eq!(mesh.positions.len(), count);
        assert_eq!(mesh.normals.len(), count);
        assert!(mesh.positions.iter().flatten().all(|v| v.is_finite()));
        let limit = mesh.positions.len() as u32;
        assert!(mesh.indices.iter().all(|i| *i < limit));
        assert_eq!(mesh.indices.len() % 3, 0);
    }

    #[test]
    fn derivation_is_deterministic() {
        let world = demo();
        assert_eq!(buildings(&world), buildings(&world));
        assert_eq!(roads(&world), roads(&world));
        assert_eq!(terrain(&world), terrain(&world));
    }

    #[test]
    fn zz_probe_crossings() {
        let mut world = demo_city();
        world.tick();
        let water = world.water_map();
        let spans = |curve: sim_core::spline::BezierCubic, len: f32| {
            let n = (len / 2.0).ceil().max(2.0) as u32;
            let mut pts = Vec::new();
            curve.sample_into(n, &mut pts);
            let wet: Vec<bool> = pts.iter().map(|p| water.deep_at(*p)).collect();
            let first = wet.iter().position(|w| *w);
            let last = wet.iter().rposition(|w| *w);
            first.zip(last).map(|(a, b)| (pts[a], pts[b], wet.iter().filter(|w| **w).count()))
        };
        for (id, s) in world.roads().segments() {
            if let Some((a, b, k)) = spans(s.curve, s.length_m.to_f32()) {
                println!(
                    "ROAD {id:?} {:?} tram={} wet {k} from ({:.0},{:.0}) to ({:.0},{:.0}) len {:.0}",
                    s.spec.class,
                    s.tram,
                    a.x.to_f32(),
                    a.y.to_f32(),
                    b.x.to_f32(),
                    b.y.to_f32(),
                    s.length_m.to_f32()
                );
            }
        }
        if let Some(rails) = world.rails() {
            for (id, s) in rails.segments() {
                if let Some((a, b, k)) = spans(s.curve, s.length_m.to_f32()) {
                    println!(
                        "RAIL {id} elevated={} under={} wet {k} from ({:.0},{:.0}) to ({:.0},{:.0})",
                        s.elevated,
                        s.underground,
                        a.x.to_f32(),
                        a.y.to_f32(),
                        b.x.to_f32(),
                        b.y.to_f32()
                    );
                }
            }
        }
        if let Some(sw) = world.seaways() {
            for st in sw.status() {
                println!("SEAWAY {:?} -> {:?} ({} pts)", st.route.first(), st.route.last(), st.route.len());
            }
        }
        println!("map {}x{}", water.width(), water.height());
        for st in world.freight().unwrap().status() {
            if let Some(sim_core::freight::FreightRoute::Water(r)) = &st.route {
                println!("CARGO {:?} -> {:?}", r.first(), r.last());
            }
        }
    }
}

#[cfg(test)]
mod balance_tests {
    /// Montée de niveau (règles 27) : des bâtiments se surélèvent, la ville
    /// gagne des habitants sans s'emballer ; rien ne bouge en règles 26.
    #[test]
    fn the_city_rises_level_by_level() {
        let grown = |rules: u32| {
            let mut w = super::demo_city_with_rules(rules);
            w.set_rules(rules);
            let (mut leveled, mut renovating) = (0u32, 0u32);
            for _ in 0..24_000 {
                let report = w.tick();
                leveled += report.events.iter().filter(|e| matches!(e, sim_core::SimEvent::BuildingLeveled { .. })).count() as u32;
                let now = w.current_tick();
                if now.raw() % 2_000 == 0 {
                    renovating = renovating.max(w.buildings().iter().filter(|(_, b)| b.renovation(now).is_some()).count() as u32);
                }
            }
            let levels = w.buildings().iter().fold([0u32; 3], |mut n, (_, b)| {
                n[usize::from(b.level.clamp(1, 3) - 1)] += 1;
                n
            });
            let s = w.snapshot();
            eprintln!("règles {rules} : {leveled} montées, {renovating} chantiers au plus, niveaux {levels:?}, {} habitants, {} emplois", s.population, s.jobs);
            (leveled, renovating, levels, s.population)
        };
        let (none, _, flat, before) = grown(sim_core::LEVEL_RULES - 1);
        assert_eq!(none, 0);
        assert_eq!(flat[1] + flat[2], 0);
        let (leveled, renovating, levels, after) = grown(sim_core::LEVEL_RULES);
        assert!(leveled > 20 && renovating > 0, "{leveled} montées, {renovating} chantiers");
        assert!(levels[1] > 0, "{levels:?}");
        // La ville grandit sans s'emballer.
        assert!(after >= before && after * 10 < before * 14, "{after} habitants contre {before}");
    }

    /// Les parcelles variables (règles 26) ne changent pas l'équilibre d'une
    /// ville remplie : moins de bâtiments, autant d'habitants et d'impôts.
    #[test]
    fn wider_parcels_keep_the_city_balanced() {
        let grown = |rules: u32| {
            let mut w = super::demo_city_with_rules(rules);
            w.set_rules(rules);
            for _ in 0..6_000 {
                w.tick();
            }
            let (s, b) = (w.snapshot(), w.budget_estimate());
            (s.buildings, [i64::from(s.population), i64::from(s.jobs), b.residential_tax_cents + b.business_tax_cents])
        };
        let (many, before) = grown(sim_core::PARCEL_RULES - 1);
        let (fewer, after) = grown(sim_core::PARCEL_RULES);
        assert!(fewer * 5 < many * 4, "{fewer} bâtiments contre {many}");
        for (a, b) in after.iter().zip(&before) {
            assert!((a - b).abs() * 20 <= *b, "plus de 5 % d'écart : {after:?} contre {before:?}");
        }
    }
}

#[cfg(test)]
mod underpass_tests {
    use super::*;

    /// Autoroute au-dessus de chaque avenue d'échangeur (tablier, tirant
    /// d'air), et pas de marche entre deux rubans qui se touchent, même sur
    /// la pente d'une grande carte.
    #[test]
    fn avenues_pass_under_the_highway_without_steps() {
        for world in [interchanges_built(), large_map_world(sim_core::MapType::Valley, 3)] {
            let mut world = world;
            for _ in 0..4 {
                world.tick();
            }
            let strips = roads(&world);
            let mut at_node: HashMap<u32, f32> = HashMap::new();
            for s in &strips {
                for (node, p) in [(s.nodes[0], s.points[0]), (s.nodes[1], *s.points.last().expect("points"))] {
                    if let Some(y) = at_node.insert(node, p[1]) {
                        assert!((y - p[1]).abs() < 0.15, "marche de {:.2} m au nœud {node} ({:.0}, {:.0})", (y - p[1]).abs(), p[0], p[2]);
                    }
                }
            }
            let main = |s: &RoadStrip| s.spec.class == sim_core::RoadClass::Highway && s.spec.speed_kph >= 100;
            let mut crossings = 0;
            for h in strips.iter().filter(|s| main(s)) {
                for a in strips.iter().filter(|s| s.spec.class != sim_core::RoadClass::Highway) {
                    for (i, w) in h.points.windows(2).enumerate() {
                        for v in a.points.windows(2) {
                            let Some((t, u)) = crate::profile::cross([w[0][0], w[0][2]], [w[1][0], w[1][2]], [v[0][0], v[0][2]], [v[1][0], v[1][2]]) else {
                                continue;
                            };
                            let top = w[0][1] + (w[1][1] - w[0][1]) * t;
                            let low = v[0][1] + (v[1][1] - v[0][1]) * u;
                            assert!(top - low > 5.0, "tirant d'air {:.2} m en ({:.0}, {:.0})", top - low, w[0][0], w[0][2]);
                            assert_eq!(h.structure[i], crate::profile::Structure::Bridge, "tablier");
                            crossings += 1;
                        }
                    }
                }
            }
            assert!(crossings >= 6, "{crossings} croisements");
        }
    }
}

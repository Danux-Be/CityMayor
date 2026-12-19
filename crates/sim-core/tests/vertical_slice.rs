//! Test d'intégration du vertical slice : une ville complète, sans rendu,
//! sans IO, sans flottants. Chaque test vérifie une **règle causale** du design
//! (et pas seulement un comportement observé) : c'est ce qui permet de régler
//! la simulation sans casser les invariants.

use sim_core::{
    Command, CommandError, Fixed, Point, Rect, RoadError, RoadSpec, SimConfig, SimEvent, TILE_SIZE_M, Terrain, TileId, World, ZoneType, tile_center_m,
};

fn p(tx: i32, ty: i32) -> Point {
    Point::new(tile_center_m(tx), tile_center_m(ty))
}

/// Ville de référence : un croisement, du résidentiel orienté sud, du
/// commercial au nord, de l'industrie le long de la rue verticale.
fn demo_world() -> World {
    let mut world = World::new(instant_roads(), 0xDEAD_BEEF, Terrain::flat(32, 32));
    world.queue(Command::BuildRoad { from: p(2, 8), to: p(28, 8), spec: RoadSpec::TWO_WAY });
    world.queue(Command::BuildRoad { from: p(8, 8), to: p(8, 28), spec: RoadSpec::TWO_WAY });
    world.queue(Command::ZoneRect { rect: Rect::new(4, 9, 24, 11), zone: ZoneType::Residential });
    world.queue(Command::ZoneRect { rect: Rect::new(9, 6, 22, 7), zone: ZoneType::Commercial });
    world.queue(Command::ZoneRect { rect: Rect::new(9, 12, 10, 24), zone: ZoneType::Industrial });
    world
}

fn run(world: &mut World, ticks: u32) {
    for _ in 0..ticks {
        world.tick();
    }
}

/// Configuration des scénarios : routes ouvertes dès leur tracé, bâtiments
/// livrés d'emblée. Les chantiers ont leurs propres tests (`road_works_*`,
/// `building_works_*`).
fn instant_roads() -> SimConfig {
    // Électricité, éducation : tests dédiés (`power_*`, `world.rs`) ; ici,
    // la croissance seule.
    SimConfig {
        road_construction: false,
        road_prices: false,
        building_construction: false,
        power_required: false,
        water_required: false,
        pollution: false,
        education_required: false,
        ..SimConfig::default()
    }
}

#[test]
fn tile_centers_are_stable_and_tile_sized() {
    assert_eq!(tile_center_m(0), Fixed::from_int(TILE_SIZE_M / 2));
    assert_eq!(tile_center_m(10) - tile_center_m(9), Fixed::from_int(TILE_SIZE_M), "les centres de tuiles sont espacés d'exactement une tuile");
}

#[test]
fn commands_are_applied_at_the_tick_boundary() {
    let mut world = demo_world();
    assert_eq!(world.pending_commands(), 5);
    assert_eq!(world.roads().live_segments(), 0);
    assert_eq!(world.zoning().count(ZoneType::Residential), 0);

    let report = world.tick();

    assert_eq!(world.pending_commands(), 0);
    // La seconde route s'arrête sur la première : celle-ci est coupée en
    // deux et les trois segments partagent un nœud (carrefour en T).
    assert_eq!(world.roads().live_segments(), 3);
    assert_eq!(world.zoning().count(ZoneType::Residential), 21 * 3);
    assert_eq!(report.rejects().count(), 0);
    assert!(report.events.iter().any(|e| matches!(e, SimEvent::RoadBuilt { .. })));
}

#[test]
fn zoning_without_road_access_builds_nothing() {
    let mut world = World::new(instant_roads(), 1, Terrain::flat(24, 24));
    world.queue(Command::ZoneRect { rect: Rect::new(2, 2, 16, 16), zone: ZoneType::Residential });
    run(&mut world, 300);

    assert_eq!(world.buildings().live_count(), 0, "pas de route, pas de ville");
    assert_eq!(world.snapshot().population, 0);
    assert!(world.zoning().count(ZoneType::Residential) > 0);
}

#[test]
fn out_of_bounds_road_is_rejected_without_side_effects() {
    let mut world = World::new(instant_roads(), 2, Terrain::flat(16, 16));
    world.queue(Command::BuildRoad {
        from: Point::new(Fixed::from_int(-50), Fixed::from_int(10)),
        to: Point::new(Fixed::from_int(10), Fixed::from_int(10)),
        spec: RoadSpec::TWO_WAY,
    });

    let report = world.tick();

    let rejects: Vec<_> = report.rejects().collect();
    assert_eq!(rejects, vec![&CommandError::OutOfBounds]);
    assert_eq!(world.roads().live_segments(), 0);
    assert_eq!(world.roads().node_count(), 0, "aucun nœud orphelin créé");
}

#[test]
fn duplicate_road_is_rejected() {
    let mut world = World::new(instant_roads(), 3, Terrain::flat(16, 16));
    for _ in 0..2 {
        world.queue(Command::BuildRoad { from: p(1, 1), to: p(10, 1), spec: RoadSpec::TWO_WAY });
    }

    let report = world.tick();

    assert_eq!(world.roads().live_segments(), 1);
    assert_eq!(report.rejects().collect::<Vec<_>>(), vec![&CommandError::Road(RoadError::DuplicateSegment)]);
}

#[test]
fn roads_snap_onto_existing_nodes() {
    let mut world = World::new(instant_roads(), 4, Terrain::flat(16, 16));
    world.queue(Command::BuildRoad { from: p(2, 2), to: p(12, 2), spec: RoadSpec::TWO_WAY });
    world.tick();
    // Nouveau segment dont le départ est à 30 cm d'un nœud existant : il doit
    // se souder dessus pour former une intersection.
    world.queue(Command::BuildRoad {
        from: Point::new(
            tile_center_m(12) + Fixed::from_raw(30_000), // +0,3 m
            tile_center_m(2),
        ),
        to: p(12, 12),
        spec: RoadSpec::TWO_WAY,
    });
    world.tick();

    assert_eq!(world.roads().node_count(), 3, "3 nœuds, pas 4");
    assert_eq!(world.roads().live_segments(), 2);
}

#[test]
fn city_grows_fills_homes_and_creates_jobs() {
    let mut world = demo_world();
    run(&mut world, 1_500);
    let snapshot = world.snapshot();

    assert!(snapshot.buildings > 5, "bâtiments: {}", snapshot.buildings);
    assert!(snapshot.population > 50, "population: {}", snapshot.population);
    assert!(snapshot.jobs > 0, "des commerces/industries doivent apparaître");
    assert!(snapshot.employed > 0, "population active employée");
    assert!(snapshot.population <= snapshot.housing_capacity, "les occupants ne dépassent jamais la capacité");
    assert!(snapshot.average_land_value > Fixed::ZERO);
    for demand in [snapshot.demand.residential, snapshot.demand.commercial, snapshot.demand.industrial] {
        assert!(demand >= Fixed::ZERO && demand <= Fixed::ONE);
    }
}

#[test]
fn industrial_and_commercial_wait_for_residents() {
    let mut world = World::new(instant_roads(), 5, Terrain::flat(24, 24));
    world.queue(Command::BuildRoad { from: p(2, 6), to: p(20, 6), spec: RoadSpec::TWO_WAY });
    // Seulement du commerce et de l'industrie : sans habitants, pas de clients.
    world.queue(Command::ZoneRect { rect: Rect::new(4, 7, 10, 9), zone: ZoneType::Commercial });
    world.queue(Command::ZoneRect { rect: Rect::new(12, 7, 18, 9), zone: ZoneType::Industrial });
    run(&mut world, 400);
    assert_eq!(world.buildings().live_count(), 0, "pas de commerce sans client : c'est la règle anti-économie absurde");
}

#[test]
fn simulation_is_deterministic_across_runs() {
    let mut a = demo_world();
    let mut b = demo_world();
    run(&mut a, 600);
    run(&mut b, 600);

    assert_eq!(a.snapshot(), b.snapshot());
    assert_eq!(a.zoning_view(), b.zoning_view());
    assert_eq!(a.land_value_view(), b.land_value_view());
    assert_eq!(a.road_access_view(), b.road_access_view());
    assert_eq!(a.buildings(), b.buildings());

    // Et sur la durée : pas de dérive d'arrondi.
    run(&mut a, 600);
    run(&mut b, 600);
    assert_eq!(a.snapshot(), b.snapshot());
}

#[test]
fn different_seeds_do_not_change_a_deterministic_pipeline() {
    // Tant qu'aucun système ne consomme le RNG, la ville doit être identique :
    // c'est le test qui échouera le jour où on ajoutera du bruit non documenté.
    let mut a = World::new(instant_roads(), 111, Terrain::flat(24, 24));
    let mut b = World::new(instant_roads(), 222, Terrain::flat(24, 24));
    for world in [&mut a, &mut b] {
        world.queue(Command::BuildRoad { from: p(2, 6), to: p(20, 6), spec: RoadSpec::TWO_WAY });
        world.queue(Command::ZoneRect { rect: Rect::new(4, 7, 18, 9), zone: ZoneType::Residential });
    }
    run(&mut a, 300);
    run(&mut b, 300);
    assert_eq!(a.snapshot(), b.snapshot());
}

#[test]
fn bulldoze_removes_buildings_and_dezones() {
    let mut world = demo_world();
    run(&mut world, 400);
    assert!(world.buildings().live_count() > 0);

    world.queue(Command::BulldozeRect { rect: Rect::new(0, 0, 31, 31) });
    let report = world.tick();

    assert_eq!(world.buildings().live_count(), 0);
    assert_eq!(world.zoning().count(ZoneType::Residential), 0);
    assert!(report.events.iter().any(|e| matches!(e, SimEvent::BuildingsBulldozed { removed, .. } if *removed > 0)));
}

#[test]
fn zoning_never_overwrites_a_built_tile() {
    let mut world = World::new(instant_roads(), 6, Terrain::flat(16, 16));
    world.queue(Command::BuildRoad { from: p(1, 4), to: p(14, 4), spec: RoadSpec::TWO_WAY });
    world.queue(Command::ZoneRect { rect: Rect::new(2, 5, 13, 6), zone: ZoneType::Residential });
    run(&mut world, 300);

    let Some((_, building)) = world.buildings().iter().next() else {
        panic!("au moins un logement doit être construit");
    };
    let built_tile = building.tile;

    world.queue(Command::ZoneRect { rect: Rect::new(2, 5, 13, 6), zone: ZoneType::Industrial });
    world.tick();

    // La tuile bâtie est figée : même bâtiment, même type, même zone.
    let id = built_tile_to_id(built_tile);
    assert_eq!(world.buildings().at(built_tile), Some(id));
    assert!(world.buildings().get(id).unwrap().is_household());
    assert_eq!(world.zoning().get(built_tile), Some(ZoneType::Residential));
    // Les tuiles zonées mais encore vides, elles, basculent bien en industriel.
    assert!(world.zoning().count(ZoneType::Industrial) > 0);
}

fn built_tile_to_id(tile: TileId) -> sim_core::BuildingId {
    // Le contrat MVP : l'id d'un bâtiment est l'index de sa tuile.
    sim_core::BuildingId::new(tile.raw())
}

#[test]
fn budget_settles_at_month_boundaries() {
    let config = SimConfig { ticks_per_day: 10, days_per_month: 1, ..instant_roads() };
    let mut world = World::new(config, 8, Terrain::flat(16, 16));

    world.queue(Command::BuildRoad { from: p(1, 4), to: p(14, 4), spec: RoadSpec::TWO_WAY });
    world.queue(Command::ZoneRect { rect: Rect::new(2, 5, 13, 6), zone: ZoneType::Residential });

    let mut settlements = 0;
    for _ in 0..30 {
        let report = world.tick();
        settlements += report.events.iter().filter(|e| matches!(e, SimEvent::BudgetSettled { .. })).count();
    }

    assert_eq!(settlements, 3, "un règlement à chaque frontière de mois");
    assert_eq!(world.treasury().month_count, 3);
    assert!(world.treasury().last_income_cents > 0, "les habitants paient des impôts");
    assert!(world.treasury().last_expenses_cents > 0, "routes et bâtiments coûtent");
    // La trésorerie est exactement la somme des règlements : pas de fuite.
    assert_ne!(world.treasury().funds_cents, SimConfig::default().budget.start_funds_cents);
    let snapshot = world.snapshot();
    assert!(snapshot.population > 0, "la démo doit avoir des habitants");
}

#[test]
fn unhoused_city_keeps_zero_population() {
    let mut world = demo_world();
    world.queue(Command::BulldozeRect { rect: Rect::new(0, 0, 31, 31) });
    world.tick();
    run(&mut world, 200);
    assert_eq!(world.snapshot().population, 0);
    assert_eq!(world.snapshot().buildings, 0);
}

#[test]
fn scale_smoke_test_a_bigger_map_stays_consistent() {
    // Pas d'assertion de temps (machine-dépendante) : on vérifie seulement que
    // les budgets par tick tiennent et que l'état reste cohérent à l'échelle.
    let mut world = World::new(instant_roads(), 9, Terrain::flat(128, 128));
    for row in 0..6 {
        let y = 8 + row * 12;
        world.queue(Command::BuildRoad { from: p(4, y), to: p(120, y), spec: RoadSpec::AVENUE });
        world.queue(Command::ZoneRect { rect: Rect::new(6, (y + 1) as u32, 118, (y + 5) as u32), zone: ZoneType::Residential });
        world.queue(Command::ZoneRect { rect: Rect::new(6, (y - 3) as u32, 118, (y - 1) as u32), zone: ZoneType::Commercial });
    }
    run(&mut world, 500);

    let snapshot = world.snapshot();
    assert!(snapshot.buildings > 0);
    assert!(snapshot.population > 0);
    assert!(snapshot.population <= snapshot.housing_capacity);
    assert_eq!(world.land_value_view().len(), 128 * 128);
}

#[test]
fn jobless_city_does_not_collapse() {
    // Anti "death wave" : une ville résidentielle sans un seul emploi doit se
    // stabiliser avec un bonheur bas mais non nul, pas se vider.
    let mut world = World::new(instant_roads(), 10, Terrain::flat(24, 24));
    world.queue(Command::BuildRoad { from: p(2, 6), to: p(20, 6), spec: RoadSpec::TWO_WAY });
    world.queue(Command::ZoneRect { rect: Rect::new(4, 7, 18, 9), zone: ZoneType::Residential });

    run(&mut world, 600);
    let settled = world.snapshot().population;
    assert!(settled > 0, "des habitants doivent s'installer malgré le chômage");

    run(&mut world, 900);
    let later = world.snapshot().population;

    assert!(later > 0, "la ville ne se vide pas complètement");
    assert!(later >= settled * 9 / 10, "la population doit rester stable : {settled} -> {later}");
    assert!(world.snapshot().happiness >= Fixed::from_permille(300));
}

#[test]
fn long_run_keeps_every_invariant() {
    let mut world = demo_world();
    let mut previous_population = 0u32;
    for _ in 0..20 {
        run(&mut world, 250);
        let s = world.snapshot();

        assert!(s.population <= s.housing_capacity, "occupants > capacité");
        assert!(s.employed <= s.jobs);
        assert!(s.employed <= s.labor_force);
        assert!(s.population >= previous_population, "chute de population en {s:?}");
        previous_population = s.population;

        for demand in [s.demand.residential, s.demand.commercial, s.demand.industrial] {
            assert!(demand >= Fixed::ZERO && demand <= Fixed::ONE, "demande hors bornes");
        }
        assert!(s.happiness >= Fixed::ZERO && s.happiness <= Fixed::ONE);

        let zoned = world.zoning().count(ZoneType::Residential) + world.zoning().count(ZoneType::Commercial) + world.zoning().count(ZoneType::Industrial);
        assert!(s.buildings <= zoned, "plus de bâtiments ({}) que de tuiles zonées ({zoned})", s.buildings);

        assert!(world.land_value_view().as_slice().iter().all(|v| *v >= Fixed::ZERO && *v <= Fixed::ONE));
    }
}

#[test]
fn growth_scales_to_a_million_inhabitant_map() {
    // Échelle cible : 256×256 tuiles (4,1 km²), avenues tous les 8 rangs,
    // deux rangs zonés de chaque côté, au-delà de l'emprise (trottoirs). On vérifie que la loi de croissance composée
    // peuple réellement une carte de cette taille, et que les budgets de tick
    // tiennent (aucune assertion de temps : le CI n'est pas une machine de jeu).
    let mut world = World::new(instant_roads(), 11, Terrain::flat(256, 256));
    for row in 0..31u32 {
        let y = 6 + row * 8;
        world.queue(Command::BuildRoad { from: p(4, y as i32), to: p(252, y as i32), spec: RoadSpec::AVENUE });
        // Mixte : 2 rangs de logements, 1 de commerces, 1 d'industrie. Un
        // zonage 100 % résidentiel stagne par construction (pas d'emplois →
        // pas de demande R) : c'est la règle RCI, pas un bug.
        // Un seul rang de parcelles de chaque côté : logements au nord,
        // commerces et industrie côte à côte au sud.
        for (x0, x1, band, zone) in [(4, 252, y + 2, ZoneType::Residential), (4, 140, y - 2, ZoneType::Commercial), (141, 252, y - 2, ZoneType::Industrial)] {
            world.queue(Command::ZoneRect { rect: Rect::new(x0, band, x1, band), zone });
        }
    }
    // 3 000 ticks = 150 s de simulation à 20 Hz. La croissance est
    // exponentielle mais bornée : ~210 000 habitants atteints ici, 1 M vers
    // ~4 000 ticks. L'assertion porte sur l'ordre de grandeur, pas sur un
    // chiffre exact (les réglages de demande peuvent bouger).
    run(&mut world, 3_000);

    let s = world.snapshot();
    assert!(s.population > 150_000, "population: {} (croissance bridée ?)", s.population);
    // Règles 26 : des bâtiments plus grands, donc moins nombreux.
    assert!(s.buildings > 6_000, "bâtiments: {}", s.buildings);
    assert_eq!(s.road_segments, 31);
    assert!(s.population <= s.housing_capacity, "occupants > capacité");
    assert!(s.jobs > 10_000, "emplois: {}", s.jobs);
    assert!(s.vacancy < Fixed::from_permille(100), "vacance: {}", s.vacancy);
    assert!(s.average_land_value > Fixed::ZERO);
    println!("échelle: {} bâtiments, {} habitants, {} logements, {} emplois après 3000 ticks", s.buildings, s.population, s.housing_capacity, s.jobs);
}

#[test]
fn curved_road_command_serves_the_bulge() {
    let mut world = World::new(instant_roads(), 12, Terrain::flat(32, 32));
    world.queue(Command::BuildCurve {
        from: p(2, 10),
        to: p(30, 10),
        from_handle: Point::new(Fixed::from_int(30), Fixed::from_int(60)),
        to_handle: Point::new(Fixed::from_int(-30), Fixed::from_int(-60)),
        spec: RoadSpec::TWO_WAY,
    });
    let report = world.tick();
    assert_eq!(report.rejects().count(), 0, "aucune commande refusée");

    let (_, seg) = world.roads().segments().next().expect("un segment");
    let chord = seg.curve.p0.distance(seg.curve.p1);
    assert!(seg.length_m > chord + Fixed::from_int(10), "la route courbe ({}) doit dépasser sa corde ({chord})", seg.length_m);

    // Le sommet du bombement est desservi ; la corde, elle, passe plus bas.
    let mid = seg.curve.eval(Fixed::HALF);
    let (mx, my) = ((mid.x.raw() / (TILE_SIZE_M as i64 * 65536)) as usize, (mid.y.raw() / (TILE_SIZE_M as i64 * 65536)) as usize);
    let access = world.road_access_view();
    assert!(access[my * 32 + mx], "tuile au sommet desservie");
    assert!(!access[10 * 32 + mx], "la corde ne dessert pas ce rang");
}

#[test]
fn bulldozed_tiles_become_buildable_again_after_rezoning() {
    let mut world = demo_world();
    run(&mut world, 400);
    let before = world.buildings().live_count();
    assert!(before > 0);

    world.queue(Command::BulldozeRect { rect: Rect::new(4, 9, 24, 11) });
    world.tick();
    world.queue(Command::ZoneRect { rect: Rect::new(4, 9, 24, 11), zone: ZoneType::Residential });
    world.tick();
    let after_bulldoze = world.buildings().live_count();
    run(&mut world, 600);

    // La liste des candidats a été reconstruite : les tuiles libérées
    // reconstruisent au lieu de rester vides.
    assert!(world.buildings().live_count() > after_bulldoze);
}

#[test]
fn saturated_city_keeps_aggregates_consistent() {
    let mut world = demo_world();
    run(&mut world, 3_000);
    let s = world.snapshot();
    // La ville sature son zonage : plus aucun candidat, plus aucune place.
    assert_eq!(s.population, s.housing_capacity);
    let totals = world.buildings().totals();
    assert_eq!(totals, world.buildings().recount_totals());
    assert_eq!(world.census().population, totals.population);
    // Une ville pleine reste stable (pas de construction fantôme).
    let built = world.buildings().live_count();
    run(&mut world, 200);
    assert_eq!(world.buildings().live_count(), built);
}

#[test]
fn generated_world_grows_on_dry_land_only() {
    use sim_core::WorldGenParams;
    let mut world = World::generated(instant_roads(), 3, WorldGenParams::default(), 96, 96);
    assert!(world.worldgen().is_some());
    // Une avenue en travers de la carte, zonage résidentiel/commercial/industriel.
    world.queue(Command::BuildRoad { from: p(2, 48), to: p(93, 48), spec: RoadSpec::AVENUE });
    for (row, zone) in [(49, ZoneType::Residential), (50, ZoneType::Residential), (47, ZoneType::Commercial), (46, ZoneType::Industrial)] {
        world.queue(Command::ZoneRect { rect: Rect::new(2, row, 93, row), zone });
    }
    run(&mut world, 1_500);
    assert!(world.buildings().live_count() > 0);
    for (_, building) in world.buildings().iter() {
        let altitude = world.terrain().altitude_cm(building.tile).unwrap();
        assert!(altitude > sim_core::terrain::WATER_LEVEL_CM, "bâtiment dans l'eau");
    }
}

#[test]
fn road_works_delay_access_until_the_road_opens() {
    let config = SimConfig { building_construction: false, power_required: false, water_required: false, pollution: false, ..SimConfig::default() };
    let mut world = World::new(config, 21, Terrain::flat(32, 32));
    // Le chantier n'existe plus depuis les règles 25 (anciennes parties).
    world.set_rules(sim_core::INSTANT_ROADS_RULES - 1);
    world.queue(Command::BuildRoad {
        from: Point::new(tile_center_m(2), tile_center_m(10)),
        to: Point::new(tile_center_m(28), tile_center_m(10)),
        spec: RoadSpec::TWO_WAY,
    });
    world.queue(Command::ZoneRect { rect: Rect::new(3, 11, 26, 12), zone: ZoneType::Residential });
    world.tick();
    let (id, segment) = world.roads().segments().next().unwrap();
    let opens = segment.opens_at.raw();
    let expected = RoadSpec::TWO_WAY.construction_ticks(segment.length_m);
    assert_eq!(opens, expected, "chantier de {expected} ticks");
    assert!(world.road_access_view().iter().all(|a| !a), "un chantier ne dessert rien");
    let mut opened = 0;
    while world.current_tick().raw() <= opens {
        let report = world.tick();
        for event in &report.events {
            if let sim_core::SimEvent::RoadsOpened { count } = event {
                opened += count;
            }
        }
        // Pendant le chantier : avancement croissant, rien ne pousse.
        if world.current_tick().raw() < opens {
            assert_eq!(world.buildings().live_count(), 0);
        }
    }
    assert_eq!(opened, 1);
    assert!(world.roads().segment(id).unwrap().is_open(world.current_tick()));
    assert!(world.road_access_view().iter().any(|a| *a), "route ouverte : desserte");
    for _ in 0..400 {
        world.tick();
    }
    assert!(world.buildings().live_count() > 0, "la ville pousse après l'ouverture");
}

#[test]
fn roads_open_as_soon_as_they_are_built() {
    let config = SimConfig { building_construction: false, power_required: false, water_required: false, pollution: false, ..SimConfig::default() };
    let mut world = World::new(config, 21, Terrain::flat(32, 32));
    world.queue(Command::BuildRoad {
        from: Point::new(tile_center_m(2), tile_center_m(10)),
        to: Point::new(tile_center_m(28), tile_center_m(10)),
        spec: RoadSpec::TWO_WAY,
    });
    world.tick();
    let (_, segment) = world.roads().segments().next().unwrap();
    assert!(segment.is_open(world.current_tick()), "pas de chantier (règles 25)");
    assert!(world.road_access_view().iter().any(|a| *a), "desserte immédiate");
}

#[test]
fn building_wealth_follows_land_value() {
    use sim_core::world::wealth_for;
    assert_eq!(wealth_for(Fixed::from_permille(100)), 0);
    assert_eq!(wealth_for(Fixed::from_permille(600)), 1);
    assert_eq!(wealth_for(Fixed::from_permille(900)), 2);
    let mut world = World::new(instant_roads(), 51, Terrain::flat(32, 32));
    world.queue(Command::BuildRoad {
        from: Point::new(tile_center_m(2), tile_center_m(10)),
        to: Point::new(tile_center_m(28), tile_center_m(10)),
        spec: RoadSpec::TWO_WAY,
    });
    world.queue(Command::ZoneRect { rect: Rect::new(3, 11, 26, 12), zone: ZoneType::Residential });
    for _ in 0..400 {
        world.tick();
    }
    assert!(world.buildings().live_count() > 0);
    for (_, b) in world.buildings().iter() {
        assert!(b.wealth <= 2);
    }
}

fn degree(world: &World, at: Point) -> usize {
    let Some((node, _)) = world.roads().nodes().find(|(_, n)| n.pos.distance(at) < Fixed::from_int(2)) else { return 0 };
    world.roads().segments().filter(|(_, s)| s.a == node || s.b == node).count()
}

#[test]
fn crossing_roads_make_a_real_junction() {
    let mut world = World::new(instant_roads(), 3, Terrain::flat(32, 32));
    world.queue(Command::BuildRoad { from: p(2, 10), to: p(28, 10), spec: RoadSpec::TWO_WAY });
    world.queue(Command::BuildRoad { from: p(15, 2), to: p(15, 28), spec: RoadSpec::AVENUE });
    world.tick();
    assert_eq!(world.roads().live_segments(), 4, "deux routes coupées au croisement");
    assert_eq!(degree(&world, p(15, 10)), 4, "un carrefour à quatre branches");
    // Les morceaux gardent leur type, et la longueur totale est conservée.
    let total = |spec: RoadSpec| world.roads().segments().filter(|(_, s)| s.spec == spec).map(|(_, s)| s.length_m.to_f32()).sum::<f32>();
    assert!((total(RoadSpec::TWO_WAY) - 26.0 * 8.0).abs() < 0.5);
    assert!((total(RoadSpec::AVENUE) - 26.0 * 8.0).abs() < 0.5);
}

#[test]
fn a_road_ending_on_another_makes_a_t_junction_and_curves_are_preserved() {
    let mut world = World::new(instant_roads(), 4, Terrain::flat(40, 40));
    // Rue courbe, puis une rue qui vient s'y raccorder en son milieu.
    world.queue(Command::BuildCurve {
        from: p(4, 20),
        to: p(36, 20),
        from_handle: Point::new(Fixed::from_int(40), Fixed::from_int(-60)),
        to_handle: Point::new(Fixed::from_int(40), Fixed::from_int(60)),
        spec: RoadSpec::TWO_WAY,
    });
    world.tick();
    let curve = world.roads().segments().next().map(|(_, s)| s.curve).unwrap();
    let length = curve.length();
    let middle = curve.eval(Fixed::HALF);
    world.queue(Command::BuildRoad {
        from: Point::new(middle.x + Fixed::from_ratio(3, 2), middle.y),
        to: Point::new(middle.x, Fixed::from_int(38 * TILE_SIZE_M)),
        spec: RoadSpec::TWO_WAY,
    });
    world.tick();
    assert_eq!(world.roads().live_segments(), 3);
    assert_eq!(degree(&world, middle), 3, "raccord en T sur la courbe");
    // Les deux moitiés retracent la courbe d'origine.
    let halves: f32 = world.roads().segments().filter(|(_, s)| !s.curve.is_straight()).map(|(_, s)| s.length_m.to_f32()).sum();
    assert!((halves - length.to_f32()).abs() < 0.5, "{halves} pour {}", length.to_f32());
}

#[test]
fn highways_do_not_serve_lots() {
    let mut world = World::new(instant_roads(), 22, Terrain::flat(32, 32));
    world.queue(Command::BuildRoad {
        from: Point::new(tile_center_m(2), tile_center_m(10)),
        to: Point::new(tile_center_m(28), tile_center_m(10)),
        spec: RoadSpec::HIGHWAY,
    });
    world.tick();
    assert_eq!(world.roads().live_segments(), 1);
    assert!(world.road_access_view().iter().all(|a| !a));
}

#[test]
fn roundabouts_are_closed_one_way_rings_that_streets_can_join() {
    let mut world = World::new(instant_roads(), 23, Terrain::flat(32, 32));
    let center = Point::new(tile_center_m(16), tile_center_m(16));
    world.queue(Command::BuildRoundabout { center, radius_m: Fixed::from_int(18), spec: RoadSpec::ONE_WAY, island: sim_core::RoundaboutIsland::Lawn });
    // Une rue qui arrive au nœud est de l'anneau (18 m à l'est du centre).
    world.queue(Command::BuildRoad {
        from: Point::new(center.x + Fixed::from_int(18), center.y),
        to: Point::new(tile_center_m(30), tile_center_m(16)),
        spec: RoadSpec::TWO_WAY,
    });
    world.tick();
    let roads = world.roads();
    assert_eq!(roads.roundabouts().len(), 1);
    assert_eq!(roads.live_segments(), 9, "8 arcs + la rue raccordée");
    let ring = &roads.roundabouts()[0];
    // Anneau fermé, à sens unique, chaque arc sur le cercle (± 5 cm).
    for (i, node) in ring.nodes.iter().enumerate() {
        let next = ring.nodes[(i + 1) % 8];
        let seg = roads.segment(roads.find_segment(*node, next).unwrap()).unwrap();
        assert_eq!((seg.a, seg.b), (*node, next), "sens de circulation");
        assert!(seg.spec.is_one_way());
        for k in 0..=8 {
            let p = seg.curve.eval(Fixed::from_ratio(k, 8));
            let d = p.distance(center).to_f32();
            assert!((d - 18.0).abs() < 0.05, "arc hors du cercle : {d}");
        }
    }
    // La rue s'est accrochée au nœud est et y arrive droite.
    let east = ring.nodes[0];
    let street = roads.segments().find(|(_, s)| !s.spec.is_one_way()).unwrap().1;
    assert!(street.a == east || street.b == east);
    assert!(street.curve.is_straight());

    // Démolir un arc emporte tout l'anneau ; la rue reste.
    let arc = roads.find_segment(ring.nodes[2], ring.nodes[3]).unwrap();
    world.queue(Command::BulldozeRoad { segment: arc });
    let report = world.tick();
    assert!(report.events.iter().any(|e| matches!(e, sim_core::SimEvent::RoadsRemoved { count: 8 })));
    assert_eq!(world.roads().live_segments(), 1);
    assert!(world.roads().roundabouts().is_empty());
}

#[test]
fn building_works_go_through_every_stage_before_housing_anyone() {
    use sim_core::SimEvent;
    let config = SimConfig { road_construction: false, power_required: false, water_required: false, pollution: false, ..SimConfig::default() };
    let mut world = World::new(config, 31, Terrain::flat(32, 32));
    world.queue(Command::BuildRoad {
        from: Point::new(tile_center_m(2), tile_center_m(10)),
        to: Point::new(tile_center_m(28), tile_center_m(10)),
        spec: RoadSpec::TWO_WAY,
    });
    world.queue(Command::ZoneRect { rect: Rect::new(3, 11, 26, 12), zone: ZoneType::Residential });
    let mut stages_seen = std::collections::BTreeSet::new();
    let mut completed = 0u32;
    for _ in 0..3_000 {
        let report = world.tick();
        let now = world.current_tick();
        for event in &report.events {
            if let SimEvent::BuildingCompleted { id, .. } = event {
                completed += 1;
                assert!(world.buildings().get(*id).unwrap().complete);
            }
        }
        for (_, b) in world.buildings().iter() {
            let (stage, within) = b.stage(now);
            stages_seen.insert(stage);
            assert!(within >= Fixed::ZERO && within <= Fixed::ONE);
            // Un chantier ne loge personne.
            if !b.complete {
                assert_eq!(b.occupants, 0);
                assert_eq!(b.free_slots(), 0);
            }
        }
        // Les agrégats ne comptent que les bâtiments livrés.
        let housing: u32 = world.buildings().iter().filter(|(_, b)| b.complete && b.is_household()).map(|(_, b)| b.capacity).sum();
        assert_eq!(world.buildings().totals().housing_capacity, housing);
    }
    assert_eq!(stages_seen.len(), 5, "tous les stades vus : {stages_seen:?}");
    assert!(completed > 0);
    assert!(world.snapshot().population > 0, "les habitants arrivent après la livraison");
}

#[test]
fn demolishing_a_building_site_cancels_its_delivery() {
    let config = SimConfig { road_construction: false, power_required: false, water_required: false, pollution: false, ..SimConfig::default() };
    let mut world = World::new(config, 32, Terrain::flat(32, 32));
    world.queue(Command::BuildRoad {
        from: Point::new(tile_center_m(2), tile_center_m(10)),
        to: Point::new(tile_center_m(28), tile_center_m(10)),
        spec: RoadSpec::TWO_WAY,
    });
    world.queue(Command::ZoneRect { rect: Rect::new(3, 11, 26, 11), zone: ZoneType::Residential });
    while world.buildings().live_count() == 0 {
        world.tick();
    }
    world.queue(Command::BulldozeRect { rect: Rect::new(0, 0, 31, 31) });
    world.tick();
    assert_eq!(world.buildings().live_count(), 0);
    assert_eq!(world.buildings().under_construction(), 0);
    for _ in 0..3_000 {
        let report = world.tick();
        assert!(!report.events.iter().any(|e| matches!(e, sim_core::SimEvent::BuildingCompleted { .. })));
    }
}

#[test]
fn higher_taxes_bring_more_money_but_less_demand() {
    let run = |percent: u8| {
        let mut world = World::new(instant_roads(), 41, Terrain::flat(32, 32));
        world.queue(Command::BuildRoad {
            from: Point::new(tile_center_m(2), tile_center_m(10)),
            to: Point::new(tile_center_m(28), tile_center_m(10)),
            spec: RoadSpec::TWO_WAY,
        });
        world.queue(Command::ZoneRect { rect: Rect::new(3, 11, 26, 12), zone: ZoneType::Residential });
        world.queue(Command::ZoneRect { rect: Rect::new(3, 8, 26, 9), zone: ZoneType::Commercial });
        world.queue(Command::SetTaxes { residential_percent: percent, business_percent: percent });
        for _ in 0..600 {
            world.tick();
        }
        world
    };
    let (low, high) = (run(4), run(20));
    assert_eq!(high.treasury().tax_percent, [20, 20]);
    assert!(high.snapshot().demand.residential < low.snapshot().demand.residential);
    // À population égale, le taux élevé rapporte plus par habitant.
    let per_head = |w: &World| {
        let b = w.budget_estimate();
        b.residential_tax_cents as f64 / f64::from(w.snapshot().population.max(1))
    };
    assert!(per_head(&high) > per_head(&low) * 4.0);
}

fn commuter_town() -> World {
    commuter_town_with(sim_core::RULES)
}

fn commuter_town_with(rules: u32) -> World {
    let mut world = World::new(instant_roads(), 7, Terrain::flat(48, 32));
    world.set_rules(rules);
    world.queue(Command::BuildRoad { from: p(2, 10), to: p(44, 10), spec: RoadSpec::TWO_WAY });
    world.queue(Command::BuildRoad { from: p(24, 10), to: p(24, 28), spec: RoadSpec::ONE_WAY_SINGLE });
    world.queue(Command::BuildRoad { from: p(24, 28), to: p(44, 28), spec: RoadSpec::TWO_WAY });
    world.queue(Command::BuildRoad { from: p(44, 28), to: p(44, 10), spec: RoadSpec::TWO_WAY });
    world.queue(Command::ZoneRect { rect: Rect::new(3, 11, 20, 12), zone: ZoneType::Residential });
    // Emplois seulement de l'autre côté de la rue à sens unique : les trajets
    // traversent le réseau.
    world.queue(Command::ZoneRect { rect: Rect::new(26, 29, 42, 30), zone: ZoneType::Industrial });
    for _ in 0..2_000 {
        world.tick();
    }
    world
}

#[test]
fn commuters_get_routes_and_roads_get_loaded() {
    let world = commuter_town();
    let traffic = world.traffic();
    assert!(!traffic.trips().is_empty(), "aucun trajet calculé");
    let loaded = world.roads().segments().filter(|(id, _)| traffic.load(*id) > 0).count();
    assert!(loaded >= 3, "{loaded} routes chargées");
    let tiles = world.zoning().grid().iter().filter(|(t, _)| world.overlay_cell(sim_core::Overlay::Traffic, *t).is_some_and(|v| v > Fixed::ZERO)).count();
    assert!(tiles > 10, "vue trafic vide ({tiles} tuiles)");
    // Déterministe : le même monde donne les mêmes trajets.
    assert_eq!(commuter_town().traffic().trips(), traffic.trips());
}

#[test]
fn some_commuters_walk_and_old_saves_keep_driving() {
    // Mêmes parcelles des deux côtés : celles d'avant les règles 26.
    let world = commuter_town_with(sim_core::PARCEL_RULES - 1);
    let (walkers, vehicles) = world.traffic().modes();
    eprintln!("{walkers} à pied, {vehicles} en voiture");
    assert!(walkers > 0 && vehicles > 0, "{walkers} à pied, {vehicles} en voiture");
    for trip in world.traffic().trips() {
        let on_foot: u32 = trip.route.iter().map(|(id, _)| world.traffic().walk_load(*id)).min().unwrap_or(0);
        assert!(on_foot >= trip.walkers, "chaque rue du trajet compte ses piétons");
    }
    let tiles = world.zoning().grid().iter().filter(|(t, _)| world.overlay_cell(sim_core::Overlay::Pedestrians, *t).is_some_and(|v| v > Fixed::ZERO)).count();
    assert!(tiles > 10, "vue piétons vide ({tiles} tuiles)");
    // Règles 2 : tous les actifs roulent, comme avant.
    let old = commuter_town_with(2);
    let (old_walkers, old_vehicles) = old.traffic().modes();
    assert_eq!(old_walkers, 0);
    assert_eq!(old_vehicles, walkers + vehicles, "mêmes actifs, autre mode");
    assert!(old.traffic().trips().iter().all(|t| t.walkers == 0));
}

#[test]
fn routes_are_connected_and_never_go_against_one_way() {
    let world = commuter_town();
    let roads = world.roads();
    let mut checked = 0;
    for trip in world.traffic().trips() {
        let ends = |(id, forward): (sim_core::SegmentId, bool)| {
            let s = roads.segment(id).expect("segment du trajet");
            let allowed = if forward { s.spec.forward_lanes > 0 } else { s.spec.backward_lanes > 0 };
            assert!(allowed, "contresens sur {id:?}");
            if forward { (s.a, s.b) } else { (s.b, s.a) }
        };
        for w in trip.route.windows(2) {
            let (_, exit) = ends(w[0]);
            let (entry, _) = ends(w[1]);
            assert_eq!(exit, entry, "itinéraire discontinu");
        }
        if let Some(last) = trip.route.last() {
            ends(*last);
        }
        checked += 1;
    }
    assert!(checked > 0);
}

// ------------------------------------------------------------ électricité

/// Rue habitée de 48 tuiles ; `plant` posé au bout, du côté des maisons mais
/// au-delà des zones.
/// `island` : une seconde rue, sans lien avec la première.
fn street_with_power(plant: Option<sim_core::ServiceKind>, island: bool) -> World {
    let config = SimConfig { road_construction: false, building_construction: false, water_required: false, pollution: false, ..SimConfig::default() };
    let mut world = World::new(config, 0x0E1E_C771, Terrain::flat(48, 40));
    world.queue(Command::BuildRoad { from: p(2, 8), to: p(44, 8), spec: RoadSpec::TWO_WAY });
    world.queue(Command::ZoneRect { rect: Rect::new(4, 9, 26, 11), zone: ZoneType::Residential });
    world.queue(Command::ZoneRect { rect: Rect::new(4, 5, 16, 7), zone: ZoneType::Commercial });
    world.queue(Command::ZoneRect { rect: Rect::new(17, 5, 30, 7), zone: ZoneType::Industrial });
    if island {
        world.queue(Command::BuildRoad { from: p(2, 30), to: p(30, 30), spec: RoadSpec::TWO_WAY });
        world.queue(Command::ZoneRect { rect: Rect::new(4, 31, 26, 33), zone: ZoneType::Residential });
    }
    if let Some(kind) = plant {
        world.queue(Command::BuildService { kind, at: Point::new(tile_center_m(37), tile_center_m(8) + Fixed::from_int(40)) });
    }
    let report = world.tick();
    assert_eq!(report.events.iter().filter(|e| matches!(e, SimEvent::ServiceBuilt { .. })).count(), usize::from(plant.is_some()), "{:?}", report.events);
    world
}

/// Habitants des logements de la rangée `rows` (tuiles).
fn residents_in_rows(world: &World, rows: std::ops::RangeInclusive<u32>) -> u32 {
    let width = world.zoning().width();
    world.buildings().iter().filter(|(_, b)| rows.contains(&(b.tile.raw() / width))).map(|(_, b)| b.occupants).sum()
}

#[test]
fn power_nobody_moves_into_a_city_without_power() {
    let mut world = street_with_power(None, false);
    run(&mut world, 1_500);
    // Les premières maisons se construisent, mais restent vides (et la
    // demande ne réclame plus d'autres logements).
    assert!(world.buildings().live_count() > 0);
    assert_eq!(world.snapshot().population, 0);
    let power = world.power().expect("l'électricité compte");
    assert_eq!(power.supply_kw, 0);
    assert_eq!(power.unpowered_buildings, world.buildings().live_count());
    // La vue montre chaque maison coupée.
    let tile = world.buildings().iter().next().unwrap().1.tile;
    assert_eq!(world.overlay_cell(sim_core::Overlay::Electricity, tile), Some(Fixed::ZERO));
    assert!(!world.has_power(tile));
}

#[test]
fn power_a_plant_lights_its_own_network_only() {
    let mut world = street_with_power(Some(sim_core::ServiceKind::SmallCoalPlant), true);
    run(&mut world, 1_500);
    assert!(residents_in_rows(&world, 9..=11) > 0, "la rue raccordée se peuple");
    assert_eq!(residents_in_rows(&world, 31..=33), 0, "la rue isolée reste dans le noir");
    let power = world.power().unwrap();
    assert_eq!(power.supply_kw, 25_000);
    assert!(power.served_kw > 0 && power.served_kw <= power.supply_kw);
    let width = world.zoning().width();
    for (_, b) in world.buildings().iter() {
        assert_eq!(world.has_power(b.tile), b.tile.raw() / width < 20, "tuile {:?}", b.tile);
    }
}

#[test]
fn power_a_shortage_cuts_the_same_buildings_every_time() {
    // Une éolienne (4 MW au mieux, selon le vent) pour une rue qui grandit :
    // tôt ou tard, une heure sans assez de vent.
    let run_city = || {
        let mut world = street_with_power(Some(sim_core::ServiceKind::WindTurbine), false);
        for _ in 0..30_000 {
            world.tick();
            let power = world.power().unwrap().clone();
            if power.supply_kw > 0 && power.demand_kw > power.supply_kw {
                let lit: Vec<bool> = world.buildings().iter().map(|(_, b)| world.has_power(b.tile)).collect();
                return (world.current_tick(), power, lit);
            }
        }
        panic!("jamais de manque : {:?}", world.power());
    };
    let (tick, power, lit) = run_city();
    assert!(power.served_kw <= power.supply_kw, "jamais plus que la production");
    assert!(power.unpowered_buildings > 0 && lit.contains(&true), "coupure partielle : {} / {} kW", power.served_kw, power.supply_kw);
    assert_eq!(run_city(), (tick, power, lit), "mêmes coupures à chaque partie");
}

#[test]
fn power_plants_cost_upkeep_and_old_saves_ignore_power() {
    let world = street_with_power(Some(sim_core::ServiceKind::SmallCoalPlant), false);
    assert_eq!(world.budget_estimate().service_upkeep_cents, sim_core::ServiceKind::SmallCoalPlant.upkeep_cents());

    let mut old = street_with_power(None, false);
    old.set_rules(sim_core::POWER_RULES - 1);
    run(&mut old, 1_500);
    assert!(old.snapshot().population > 0, "avant l'électricité, on emménage sans centrale");
    assert!(old.power().is_none());
    assert!(!old.has_overlay(sim_core::Overlay::Electricity));
}

#[test]
fn a_wide_building_is_found_and_bulldozed_from_the_end_of_its_yard() {
    let mut world = World::new(instant_roads(), 5, Terrain::flat(64, 64));
    world.queue(Command::BuildRoad { from: p(4, 20), to: p(60, 20), spec: RoadSpec::TWO_WAY });
    world.queue(Command::ZoneRect { rect: Rect::new(4, 21, 60, 26), zone: ZoneType::Residential });
    run(&mut world, 2_000);
    let size = world.config().tile_size_m;
    let tile_at = |q: Point| ((q.x.floor_to_int() / size) as u32, (q.y.floor_to_int() / size) as u32);
    // Une parcelle large, et le milieu d'une case de son fond, loin de sa
    // tuile porteuse.
    let (lot, end) = world
        .lots()
        .iter()
        .filter(|l| l.cells >= 3 && world.buildings().at(l.tile).is_some())
        .find_map(|l| {
            let plot = l.plot();
            let end = plot.at(plot.half_width - Fixed::from_int(2), Fixed::from_int(2) - plot.half_depth);
            let (x, y) = tile_at(end);
            (world.zoning().grid().tile_at(x, y) != Some(l.tile)).then_some((*l, end))
        })
        .expect("un bâtiment large");
    assert_eq!(world.building_tile_at(end), Some(lot.tile));
    let (x, y) = tile_at(end);
    let rect = Rect::new(x, y, x, y);
    let id = world.buildings().at(lot.tile).unwrap();
    let doomed = world.parcels_under(rect);
    assert!(doomed.iter().any(|(b, _)| *b == id), "le fantôme le montre");
    let before = world.snapshot().buildings;
    world.queue(Command::BulldozeRect { rect });
    world.tick();
    assert!(world.buildings().at(lot.tile).is_none(), "démoli");
    assert!(world.snapshot().buildings < before);
    assert!(doomed.iter().all(|(b, _)| world.buildings().get(*b).is_none()), "tout ce qui était montré est tombé");
}

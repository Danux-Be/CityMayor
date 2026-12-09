//! Transports en commun dans l'interface (règles 15 et plus) : panneau des
//! lignes, fiche d'une ligne et d'un arrêt, réglages, marqueurs des outils.

use city_ui::Arg;
use city_ui::text;
use sim_core::ServiceKind;
use sim_core::coach::{COACH_FARE_STEP_CENTS, CoachSettings, CoachState, MAX_COACH_DEPARTURES, MAX_COACH_FARE_CENTS};
use sim_core::transit::{
    DISPATCH_REACH_M, FARE_STEP_CENTS, LineState, MAX_FARE_CENTS, MAX_LINE_BUSES, MAX_TAXI_KM_CENTS, STAND_UPKEEP_CENTS, StopKind, TAXI_BASE_CENTS,
    TAXI_KM_STEP_CENTS,
};
use sim_core::{Command, LineSettings, World};

use super::{Selected, Tools};
use crate::urban;
use crate::viewer::Texts;

type Card = Option<(String, Vec<(String, String)>)>;

/// Prix d'un billet, centimes compris (« $2.50 »).
pub(super) fn fare(texts: &Texts, cents: u16) -> String {
    texts.format("unit-fare", &[("value", Arg::from(format!("{}.{:02}", cents / 100, cents % 100)))])
}

/// Nom d'une ligne (« Line 3 »).
pub(super) fn line_name(texts: &Texts, number: u32) -> String {
    texts.format("line-name", &[("number", Arg::from(number))])
}

fn minutes(ms: u64) -> u64 {
    (ms + 30_000) / 60_000
}

/// Panneau des lignes : bilan, puis une ligne par ligne de bus.
pub(super) fn lines_content(tools: &Tools, world: &World, texts: &Texts) -> Card {
    if !tools.lines_open {
        return None;
    }
    let transit = world.transit()?;
    let traffic = world.traffic();
    let mut rows =
        vec![(texts.text("lines-riders"), text::number(texts, traffic.riders() as i64)), (texts.text("lines-fleet"), transit.running_buses().to_string())];
    if transit.lines().is_empty() {
        rows.push((texts.text("lines-none"), String::new()));
    }
    if transit.taxis_on() {
        // Taxis et cars (règles 16 et plus) : une ligne chacun.
        let (rides, _) = traffic.taxi_trips();
        let taxis = if transit.taxi_fleet() == 0 {
            texts.text("lines-taxis-none")
        } else {
            texts.format(
                "lines-taxis-row",
                &[
                    ("rides", Arg::from(text::number(texts, i64::from(rides)))),
                    ("busy", Arg::from(traffic.busy_taxis())),
                    ("fleet", Arg::from(transit.taxi_fleet())),
                ],
            )
        };
        rows.push((texts.text("lines-taxis"), taxis));
        if let Some(row) = tram_summary(world, texts) {
            rows.push(row);
        }
        rows.extend(train_summary(world, texts));
        rows.extend(metro_summary(world, texts));
        rows.extend(ferry_summary(world, texts));
        let flows = world.coach_flows();
        if !transit.coaches().status().is_empty() {
            let travellers: u32 = flows.iter().map(|f| f.outbound + f.visitors).sum();
            rows.push((
                texts.text("lines-coaches"),
                texts.format(
                    "lines-coaches-row",
                    &[("travellers", Arg::from(text::number(texts, i64::from(travellers)))), ("stations", Arg::from(transit.coaches().status().len()))],
                ),
            ));
        }
    }
    for (i, line) in transit.lines().iter().enumerate().take(super::PANEL_ROWS.saturating_sub(rows.len())) {
        let status = transit.status(i);
        let value = match status {
            Some(s) if s.state == LineState::Running => texts.format(
                if line.ferry {
                    "lines-row-ferry"
                } else if line.metro {
                    "lines-row-metro"
                } else if line.train {
                    "lines-row-train"
                } else if line.tram {
                    "lines-row-tram"
                } else {
                    "lines-row"
                },
                &[
                    ("riders", Arg::from(text::number(texts, i64::from(traffic.line_riders(i).0)))),
                    ("capacity", Arg::from(text::number(texts, i64::from(s.capacity)))),
                    ("buses", Arg::from(s.running)),
                ],
            ),
            Some(s) => texts.text(state_key(line, s.state)),
            None => String::new(),
        };
        rows.push((line_name(texts, line.number), value));
    }
    Some((texts.text("lines-title"), rows))
}

/// Fiche d'une ligne de bus.
pub(super) fn line_card(world: &World, id: u32, texts: &Texts) -> Card {
    let transit = world.transit()?;
    let index = transit.line_index(id)?;
    let line = &transit.lines()[index];
    let status = transit.status(index)?;
    let (riders, refused) = world.traffic().line_riders(index);
    let per_month = |cents: i64| texts.format("info-per-month", &[("value", Arg::from(text::money(texts, cents)))]);
    let mut state = texts.text(state_key(line, status.state));
    if let LineState::Unreachable(stop) = status.state {
        state = format!("{state} ({} → {})", stop + 1, (stop + 1) % line.stops.len() + 1);
    }
    let mut rows = vec![(texts.text("info-status"), state), (texts.text("info-line-stops"), line.stops.len().to_string())];
    if let Some(route) = &status.route {
        // À 100 m près : « 2.3 km » (un flottant brut afficherait ses
        // erreurs d'arrondi).
        let km = format!("{:.1}", route.length_m.to_f32() / 1000.0);
        rows.push((texts.text("info-length"), texts.format("unit-kilometers", &[("value", Arg::from(km))])));
        rows.push((texts.text("info-line-round"), texts.format("unit-minutes", &[("value", Arg::from(minutes(route.cycle_ms())))])));
    }
    rows.push((
        texts.text(if line.ferry {
            "info-line-ferries"
        } else if line.metro {
            "info-line-metros"
        } else if line.train {
            "info-line-trains"
        } else if line.tram {
            "info-line-trams"
        } else {
            "info-line-buses"
        }),
        texts.format("info-line-buses-value", &[("running", Arg::from(status.running)), ("wanted", Arg::from(line.buses))]),
    ));
    let vehicle = if line.ferry {
        "line-vehicle-ferry"
    } else if line.metro {
        "line-vehicle-metro"
    } else if line.train {
        "line-vehicle-train"
    } else if line.tram {
        "line-vehicle-tram"
    } else if line.articulated {
        "line-vehicle-articulated"
    } else {
        "line-vehicle-standard"
    };
    rows.push((texts.text("info-line-vehicle"), texts.format(vehicle, &[("seats", Arg::from(line.seats()))])));
    if status.running > 0 {
        rows.push((texts.text("info-line-frequency"), texts.format("line-frequency-value", &[("minutes", Arg::from(minutes(status.headway_ms).max(1)))])));
    }
    rows.push((
        texts.text("info-line-riders"),
        texts.format(
            "info-line-riders-value",
            &[("riders", Arg::from(text::number(texts, i64::from(riders)))), ("capacity", Arg::from(text::number(texts, i64::from(status.capacity))))],
        ),
    ));
    if refused > 0 {
        rows.push((texts.text("info-line-refused"), text::number(texts, i64::from(refused))));
    }
    let monthly = world.line_passengers_per_month(index);
    rows.push((texts.text("info-line-monthly"), text::number(texts, monthly as i64)));
    rows.push((texts.text("info-line-fare"), fare(texts, line.fare_cents)));
    rows.push((texts.text("info-line-fares"), per_month(monthly as i64 * i64::from(line.fare_cents))));
    rows.push((texts.text("info-upkeep"), per_month(line.bus_upkeep_cents(status.running))));
    Some((line_name(texts, line.number), rows))
}

/// Fiche d'un arrêt de bus ou d'une station de taxis.
pub(super) fn stop_card(world: &World, id: u32, texts: &Texts) -> Card {
    let transit = world.transit()?;
    let index = transit.stop_index(id)?;
    if transit.stops()[index].kind == StopKind::Taxi {
        let state = if transit.place(index).is_some() { texts.text("stop-in-service") } else { texts.text(LineState::StopOffRoad.message_key()) };
        let (rides, _) = world.traffic().stop_use(index);
        return Some((
            texts.text("info-taxi-stand"),
            vec![
                (texts.text("info-status"), state),
                (texts.text("info-stand-boarding"), text::number(texts, i64::from(rides))),
                (texts.text("info-upkeep"), texts.format("info-per-month", &[("value", Arg::from(text::money(texts, STAND_UPKEEP_CENTS)))])),
            ],
        ));
    }
    let kind = transit.stops()[index].kind;
    let tram = kind == StopKind::Tram;
    let lines: Vec<String> = transit.lines_at(id).into_iter().map(|i| transit.lines()[i].number.to_string()).collect();
    let (boarding, alighting) = world.traffic().stop_use(index);
    let state = if transit.place(index).is_some() { texts.text("stop-in-service") } else { texts.text(LineState::StopOffRoad.message_key()) };
    if kind == StopKind::Ferry {
        // Embarcadère (ou quai d'un port, entretenu par le port).
        let port = world.ports().iter().any(|p| p.stop == id);
        let mut rows = vec![
            (texts.text("info-status"), state),
            (texts.text("info-stop-lines"), if lines.is_empty() { texts.text("stop-no-line") } else { lines.join(", ") }),
            (texts.text("info-stop-boarding"), text::number(texts, i64::from(boarding))),
            (texts.text("info-stop-alighting"), text::number(texts, i64::from(alighting))),
        ];
        if !port {
            rows.push((
                texts.text("info-upkeep"),
                texts.format("info-per-month", &[("value", Arg::from(text::money(texts, sim_core::ferry::PIER_UPKEEP_CENTS)))]),
            ));
        }
        return Some((texts.text(if port { "info-port-quay" } else { "info-ferry-pier" }), rows));
    }
    if matches!(kind, StopKind::Train | StopKind::Metro) {
        // Quais d'une gare : leur entretien est celui de la gare.
        return Some((
            texts.text(if kind == StopKind::Metro { "info-metro-stop" } else { "info-train-stop" }),
            vec![
                (texts.text("info-status"), state),
                (texts.text("info-stop-lines"), if lines.is_empty() { texts.text("stop-no-line") } else { lines.join(", ") }),
                (texts.text("info-stop-boarding"), text::number(texts, i64::from(boarding))),
                (texts.text("info-stop-alighting"), text::number(texts, i64::from(alighting))),
            ],
        ));
    }
    Some((
        texts.text(if tram { "info-tram-stop" } else { "info-bus-stop" }),
        vec![
            (texts.text("info-status"), state),
            (texts.text("info-stop-lines"), if lines.is_empty() { texts.text("stop-no-line") } else { lines.join(", ") }),
            (texts.text("info-stop-boarding"), text::number(texts, i64::from(boarding))),
            (texts.text("info-stop-alighting"), text::number(texts, i64::from(alighting))),
            (
                texts.text("info-upkeep"),
                texts.format(
                    "info-per-month",
                    &[(
                        "value",
                        Arg::from(text::money(texts, if tram { sim_core::transit::TRAM_STOP_UPKEEP_CENTS } else { sim_core::transit::STOP_UPKEEP_CENTS })),
                    )],
                ),
            ),
        ],
    ))
}

/// État d'une ligne : « pas de tram » (ou de train) plutôt que « pas de bus ».
fn state_key(line: &sim_core::transit::TransitLine, state: LineState) -> &'static str {
    match state {
        LineState::NoBuses if line.ferry => "line-state-no-ferries",
        LineState::NoBuses if line.metro => "line-state-no-metros",
        LineState::NoBuses if line.train => "line-state-no-trains",
        LineState::NoBuses if line.tram => "line-state-no-trams",
        _ => state.message_key(),
    }
}

/// Lignes « Trains » et « Trains intercités » du panneau des lignes
/// (règles 18 et plus).
fn train_summary(world: &World, texts: &Texts) -> Vec<(String, String)> {
    let (Some(transit), Some(rails), Some(intercity)) = (world.transit(), world.rails(), world.intercity()) else { return Vec::new() };
    let (running, fleet) = transit.running_trains();
    let (ground, viaduct) = rails.track_m();
    let km = (ground + viaduct).to_f32();
    let mut rows = Vec::new();
    if fleet > 0 || km > 0.0 {
        let km = format!("{:.1}", km / 1000.0);
        rows.push((
            texts.text("lines-trains"),
            texts.format("lines-trains-row", &[("running", Arg::from(running)), ("fleet", Arg::from(fleet)), ("km", Arg::from(km))]),
        ));
    }
    if !intercity.status().is_empty() {
        let travellers: u32 = world.train_flows().iter().map(|f| f.outbound + f.visitors).sum();
        rows.push((
            texts.text("lines-intercity"),
            texts.format(
                "lines-intercity-row",
                &[("travellers", Arg::from(text::number(texts, i64::from(travellers)))), ("stations", Arg::from(intercity.status().len()))],
            ),
        ));
    }
    rows
}

/// Lignes « Ferries » et « Navires » du panneau des lignes (règles 20 et
/// plus).
fn ferry_summary(world: &World, texts: &Texts) -> Vec<(String, String)> {
    let (Some(transit), Some(seaways)) = (world.transit(), world.seaways()) else { return Vec::new() };
    let (running, fleet) = transit.running_ferries();
    let quays = transit.ferry_quays();
    let mut rows = Vec::new();
    if fleet > 0 || quays > 0 {
        rows.push((
            texts.text("lines-ferries"),
            texts.format("lines-ferries-row", &[("running", Arg::from(running)), ("fleet", Arg::from(fleet)), ("quays", Arg::from(quays))]),
        ));
    }
    if !seaways.status().is_empty() {
        let travellers: u32 = world.ship_flows().iter().map(|f| f.outbound + f.visitors).sum();
        rows.push((
            texts.text("lines-ships"),
            texts.format(
                "lines-ships-row",
                &[("travellers", Arg::from(text::number(texts, i64::from(travellers)))), ("ports", Arg::from(seaways.status().len()))],
            ),
        ));
    }
    rows
}

/// Lignes de la fiche d'un port de passagers : ferries, navires vers
/// l'extérieur.
pub(super) fn ship_rows(world: &World, port: u32, texts: &Texts) -> Vec<(String, String)> {
    let (Some(transit), Some(seaways)) = (world.transit(), world.seaways()) else { return Vec::new() };
    let (running, fleet) = transit.running_ferries();
    let mut rows =
        vec![(texts.text("info-ferry-fleet"), texts.format("info-train-fleet-value", &[("running", Arg::from(running)), ("fleet", Arg::from(fleet))]))];
    let settings = seaways.settings(port);
    if let Some(status) = seaways.status_of(port) {
        rows.push((texts.text("info-ships"), texts.text(status.state.message_key())));
        if status.state == sim_core::ferry::SeawayState::Running {
            let km = format!("{:.1}", status.length_m.to_f32() / 1000.0);
            rows.push((
                texts.text("info-ship-route"),
                format!(
                    "{} · {}",
                    texts.format("unit-kilometers", &[("value", Arg::from(km))]),
                    texts.format("unit-minutes", &[("value", Arg::from(minutes(status.one_way_ms).max(1)))])
                ),
            ));
            rows.push((texts.text("info-ship-ships"), status.ships.to_string()));
            rows.push((texts.text("info-ship-seats"), text::number(texts, i64::from(status.seats_per_day))));
        }
    }
    rows.push((texts.text("info-ship-departures"), texts.format("ship-departures-value", &[("departures", Arg::from(settings.departures))])));
    if let Some(flow) = world.ship_flows().into_iter().find(|f| f.port == port) {
        rows.push((texts.text("info-ship-outbound"), text::number(texts, i64::from(flow.outbound))));
        rows.push((texts.text("info-ship-visitors"), text::number(texts, i64::from(flow.visitors))));
    }
    rows.push((texts.text("info-ship-fare"), fare(texts, settings.fare_cents)));
    rows
}

/// Lignes de la fiche d'un aéroport : vols vers l'extérieur, voyageurs,
/// billet, zones d'approche.
pub(super) fn airport_rows(world: &World, airport: u32, texts: &Texts) -> Vec<(String, String)> {
    use sim_core::air::{AirportClass, AirwayState};
    let Some(airways) = world.airways() else { return Vec::new() };
    let Some(class) = world.services().iter().find(|s| s.id == airport).and_then(|s| AirportClass::of(s.kind)) else { return Vec::new() };
    let spec = class.spec();
    let settings = airways.settings(airport, class);
    let mut rows = vec![(texts.text("info-runways"), spec.runways.len().to_string())];
    if let Some(status) = airways.status_of(airport) {
        rows.push((texts.text("info-flights"), texts.text(status.state.message_key())));
        if status.state == AirwayState::Running {
            rows.push((
                texts.text("info-planes"),
                texts.format("info-train-fleet-value", &[("running", Arg::from(status.planes)), ("fleet", Arg::from(spec.fleet))]),
            ));
            rows.push((texts.text("info-flight-seats"), text::number(texts, i64::from(status.seats_per_day))));
        }
    }
    rows.push((texts.text("info-flight-departures"), texts.format("flight-departures-value", &[("departures", Arg::from(settings.departures))])));
    if let Some(flow) = world.flight_flows().into_iter().find(|f| f.airport == airport) {
        rows.push((texts.text("info-flight-outbound"), text::number(texts, i64::from(flow.outbound))));
        rows.push((texts.text("info-flight-visitors"), text::number(texts, i64::from(flow.visitors))));
    }
    rows.push((texts.text("info-flight-fare"), fare(texts, settings.fare_cents)));
    rows.push((texts.text("info-approach"), texts.format("approach-value", &[("low", Arg::from(spec.low_m)), ("length", Arg::from(spec.approach_m))])));
    rows
}

/// Lignes de la fiche d'un terminal de fret : voyages, capacité,
/// marchandises emportées, puis le bilan des marchandises de la ville.
pub(super) fn freight_rows(world: &World, terminal: u32, texts: &Texts) -> Vec<(String, String)> {
    use sim_core::freight::{FreightState, TerminalKind};
    let Some(freight) = world.freight() else { return Vec::new() };
    let Some(kind) = world.services().iter().find(|s| s.id == terminal).and_then(|s| TerminalKind::of(s.kind)) else { return Vec::new() };
    let tonnes = |t: u32| texts.format("tonnes-value", &[("tonnes", Arg::from(text::number(texts, i64::from(t))))]);
    let goods = world.goods();
    let mut rows = Vec::new();
    if let Some(status) = freight.status_of(terminal) {
        rows.push((texts.text("info-freight"), texts.text(status.state.message_key())));
        if status.state == FreightState::Running {
            rows.push((texts.text("info-freight-capacity"), tonnes(status.capacity_t)));
        }
    }
    let settings = freight.settings(terminal, kind);
    rows.push((texts.text("info-freight-trips"), texts.format("freight-trips-value", &[("trips", Arg::from(settings.trips))])));
    let carried = goods.by_terminal.iter().find(|(id, _)| *id == terminal).map_or(0, |(_, t)| *t);
    rows.push((texts.text("info-freight-carried"), tonnes(carried)));
    let days = world.config().days_per_month as i64;
    rows.push((
        texts.text("info-freight-fees"),
        texts.format("info-per-month", &[("value", Arg::from(text::money(texts, i64::from(carried) * kind.spec().fee_cents_per_t * days)))]),
    ));
    rows.push((texts.text("info-goods-production"), tonnes(goods.production_t)));
    rows.push((texts.text("info-goods-consumption"), tonnes(goods.consumption_t)));
    rows.push((texts.text("info-goods-exports"), tonnes(goods.export_t)));
    rows.push((texts.text("info-goods-imports"), tonnes(goods.import_t)));
    rows.push((texts.text("info-goods-trucks"), texts.format("trucks-value", &[("trucks", Arg::from(goods.trucks()))])));
    let stuck = goods.stuck_export_t + goods.stuck_import_t;
    if stuck > 0 {
        rows.push((texts.text("info-goods-stuck"), tonnes(stuck)));
    }
    rows
}

/// Terminal de fret inspecté (règles 22 et plus).
fn selected_terminal(tools: &Tools, world: &World) -> Option<(u32, sim_core::freight::TerminalKind)> {
    let Some(Selected::Service(id)) = tools.selected else { return None };
    if !world.freight_on() {
        return None;
    }
    world.services().iter().find(|s| s.id == id).and_then(|s| sim_core::freight::TerminalKind::of(s.kind).map(|k| (id, k)))
}

/// Aéroport inspecté (règles 21 et plus).
fn selected_airport(tools: &Tools, world: &World) -> Option<(u32, sim_core::air::AirportClass)> {
    let Some(Selected::Service(id)) = tools.selected else { return None };
    if !world.air_on() {
        return None;
    }
    world.services().iter().find(|s| s.id == id).and_then(|s| sim_core::air::AirportClass::of(s.kind).map(|c| (id, c)))
}

/// Lignes de la fiche d'une marina : anneaux, visiteurs, loyers.
pub(super) fn marina_rows(world: &World, texts: &Texts) -> Vec<(String, String)> {
    use sim_core::ferry::{BERTH_FEE_CENTS, MARINA_BERTHS};
    let marinas = world.services().iter().filter(|s| s.kind == ServiceKind::Marina).count().max(1) as u32;
    let per_month = |cents: i64| texts.format("info-per-month", &[("value", Arg::from(text::money(texts, cents)))]);
    vec![
        (texts.text("info-marina-berths"), MARINA_BERTHS.to_string()),
        (texts.text("info-marina-visitors"), text::number(texts, i64::from(world.marina_visitors() / marinas))),
        (texts.text("info-marina-rent"), per_month(i64::from(MARINA_BERTHS) * BERTH_FEE_CENTS)),
        (texts.text("info-marina-value"), texts.format("marina-value-value", &[("reach", Arg::from(sim_core::ferry::MARINA_REACH_M))])),
    ]
}

/// Ligne « Métro » du panneau des lignes (règles 19 et plus).
fn metro_summary(world: &World, texts: &Texts) -> Vec<(String, String)> {
    let (Some(transit), Some(metro)) = (world.transit(), world.metro()) else { return Vec::new() };
    let (running, fleet) = transit.running_metros();
    let (ground, viaduct) = metro.track_m();
    let km = (ground + viaduct + metro.tunnel_m()).to_f32();
    if fleet == 0 && km <= 0.0 {
        return Vec::new();
    }
    let km = format!("{:.1}", km / 1000.0);
    vec![(texts.text("lines-metros"), texts.format("lines-metros-row", &[("running", Arg::from(running)), ("fleet", Arg::from(fleet)), ("km", Arg::from(km))]))]
}

/// Lignes de la fiche d'une station de métro : rames, longueur du réseau.
pub(super) fn metro_rows(world: &World, texts: &Texts) -> Vec<(String, String)> {
    let (Some(transit), Some(metro)) = (world.transit(), world.metro()) else { return Vec::new() };
    let (running, fleet) = transit.running_metros();
    let (ground, viaduct) = metro.track_m();
    let km = format!("{:.1}", (ground + viaduct + metro.tunnel_m()).to_f32() / 1000.0);
    vec![
        (texts.text("info-metro-fleet"), texts.format("info-train-fleet-value", &[("running", Arg::from(running)), ("fleet", Arg::from(fleet))])),
        (texts.text("info-metro-tracks"), texts.format("unit-kilometers", &[("value", Arg::from(km))])),
    ]
}

/// Lignes de la fiche d'une gare : trains de ville, voie, trains
/// intercités vers le bord de la carte.
pub(super) fn train_rows(world: &World, station: u32, texts: &Texts) -> Vec<(String, String)> {
    let (Some(transit), Some(rails), Some(intercity)) = (world.transit(), world.rails(), world.intercity()) else { return Vec::new() };
    let (running, fleet) = transit.running_trains();
    let (ground, viaduct) = rails.track_m();
    let km = format!("{:.1}", (ground + viaduct).to_f32() / 1000.0);
    let mut rows = vec![
        (texts.text("info-train-fleet"), texts.format("info-train-fleet-value", &[("running", Arg::from(running)), ("fleet", Arg::from(fleet))])),
        (texts.text("info-rail-tracks"), texts.format("unit-kilometers", &[("value", Arg::from(km))])),
    ];
    let settings = intercity.settings(station);
    if let Some(status) = intercity.status_of(station) {
        rows.push((texts.text("info-intercity"), texts.text(status.state.message_key())));
        if status.state == sim_core::rail::IntercityState::Running {
            let km = format!("{:.1}", status.length_m.to_f32() / 1000.0);
            rows.push((
                texts.text("info-intercity-route"),
                format!(
                    "{} · {}",
                    texts.format("unit-kilometers", &[("value", Arg::from(km))]),
                    texts.format("unit-minutes", &[("value", Arg::from(minutes(status.one_way_ms).max(1)))])
                ),
            ));
            rows.push((texts.text("info-intercity-trains"), status.trains.to_string()));
            rows.push((texts.text("info-intercity-seats"), text::number(texts, i64::from(status.seats_per_day))));
        }
    }
    rows.push((texts.text("info-intercity-departures"), texts.format("intercity-departures-value", &[("departures", Arg::from(settings.departures))])));
    if let Some(flow) = world.train_flows().into_iter().find(|f| f.station == station) {
        rows.push((texts.text("info-intercity-outbound"), text::number(texts, i64::from(flow.outbound))));
        rows.push((texts.text("info-intercity-visitors"), text::number(texts, i64::from(flow.visitors))));
    }
    rows.push((texts.text("info-intercity-fare"), fare(texts, settings.fare_cents)));
    rows
}

/// Ligne « Trams » du panneau des lignes (règles 17 et plus) : rames en
/// service, flotte, rails posés.
fn tram_summary(world: &World, texts: &Texts) -> Option<(String, String)> {
    let transit = world.transit().filter(|_| world.trams_on())?;
    let (running, fleet) = transit.running_trams();
    let track_m = world.roads().tram_track_m().to_f32();
    if fleet == 0 && track_m <= 0.0 {
        return None;
    }
    let km = format!("{:.1}", track_m / 1000.0);
    Some((texts.text("lines-trams"), texts.format("lines-trams-row", &[("running", Arg::from(running)), ("fleet", Arg::from(fleet)), ("km", Arg::from(km))])))
}

/// Lignes de la fiche d'un dépôt de tram : rames, rails.
pub(super) fn tram_rows(world: &World, texts: &Texts) -> Vec<(String, String)> {
    let Some(transit) = world.transit().filter(|_| world.trams_on()) else { return Vec::new() };
    let (running, fleet) = transit.running_trams();
    let km = format!("{:.1}", world.roads().tram_track_m().to_f32() / 1000.0);
    vec![
        (texts.text("info-tram-fleet"), texts.format("info-tram-fleet-value", &[("running", Arg::from(running)), ("fleet", Arg::from(fleet))])),
        (texts.text("info-tram-tracks"), texts.format("unit-kilometers", &[("value", Arg::from(km))])),
    ]
}

/// Ligne inspectée : réglages actuels.
fn selected_line(tools: &Tools, world: &World) -> Option<(u32, LineSettings)> {
    let Some(Selected::BusLine(id)) = tools.selected else { return None };
    let line = world.transit()?.lines().iter().find(|l| l.id == id)?;
    Some((id, LineSettings { color: line.color, buses: line.buses, fare_cents: line.fare_cents, articulated: line.articulated }))
}

/// Bouton de réglage d'une ligne : la commande à envoyer.
pub(super) fn line_command(tools: &Tools, world: &World, change: super::LineChange) -> Option<Command> {
    use super::LineChange;
    let (id, mut s) = selected_line(tools, world)?;
    match change {
        LineChange::Buses(d) => s.buses = (i16::from(s.buses) + i16::from(d)).clamp(1, i16::from(MAX_LINE_BUSES)) as u8,
        LineChange::Fare(d) => s.fare_cents = (i32::from(s.fare_cents) + i32::from(d) * i32::from(FARE_STEP_CENTS)).clamp(0, i32::from(MAX_FARE_CENTS)) as u16,
        LineChange::Color => s.color = (s.color + 1) % sim_core::transit::LINE_COLORS.len() as u8,
        LineChange::Articulated => s.articulated = !s.articulated,
        LineChange::Remove => return Some(Command::RemoveLine { id }),
    }
    Some(Command::SetLine { id, color: s.color, buses: s.buses, fare_cents: s.fare_cents, articulated: s.articulated })
}

/// La ligne inspectée roule-t-elle en bus articulés ?
pub(super) fn articulated(tools: &Tools, world: &World) -> bool {
    selected_line(tools, world).is_some_and(|(_, s)| s.articulated)
}

/// Ligne suivante (ou précédente) du panneau : sa fiche s'ouvre.
pub(super) fn step_line(tools: &mut Tools, world: &World, delta: i8) {
    let Some(transit) = world.transit() else { return };
    let n = transit.lines().len();
    if n == 0 {
        return;
    }
    let current = match tools.selected {
        Some(Selected::BusLine(id)) => transit.line_index(id),
        _ => None,
    };
    let next = match current {
        Some(i) => (i as i64 + i64::from(delta)).rem_euclid(n as i64) as usize,
        None if delta < 0 => n - 1,
        None => 0,
    };
    tools.selected = Some(Selected::BusLine(transit.lines()[next].id));
}

/// Pastille au sol (octogone) de rayon `r` (m).
pub(super) fn disc(world: &World, at: [f32; 2], r: f32, color: [f32; 4], data: &mut urban::UrbanMesh) {
    let y = crate::nature::surface_altitude_m(world, at[0], at[1]) + 0.7;
    let base = data.positions.len() as u32;
    data.positions.push([at[0], y, at[1]]);
    data.colors.push(color);
    for k in 0..8 {
        let a = k as f32 * std::f32::consts::TAU / 8.0;
        data.positions.push([at[0] + r * a.cos(), y, at[1] + r * a.sin()]);
        data.colors.push(color);
    }
    for k in 0..8u32 {
        data.indices.extend_from_slice(&[base, base + 1 + (k + 1) % 8, base + 1 + k]);
    }
}

/// Trait au sol de `a` à `b`, large de `w` (m).
pub(super) fn dash(world: &World, a: [f32; 2], b: [f32; 2], w: f32, color: [f32; 4], data: &mut urban::UrbanMesh) {
    let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
    let len = (dx * dx + dz * dz).sqrt();
    if len < 0.1 {
        return;
    }
    let (nx, nz) = (-dz / len * w * 0.5, dx / len * w * 0.5);
    let base = data.positions.len() as u32;
    for (x, z) in [(a[0] + nx, a[1] + nz), (a[0] - nx, a[1] - nz), (b[0] - nx, b[1] - nz), (b[0] + nx, b[1] + nz)] {
        data.positions.push([x, crate::nature::surface_altitude_m(world, x, z) + 0.65, z]);
        data.colors.push(color);
    }
    data.indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

/// Bord de trottoir d'un arrêt (m), ou sa position de pose s'il a perdu
/// sa rue.
pub(super) fn stop_spot(world: &World, id: u32) -> Option<[f32; 2]> {
    let transit = world.transit()?;
    let index = transit.stop_index(id)?;
    let p = transit.place(index).map_or(transit.stops()[index].at, |place| place.curb);
    Some([p.x.to_f32(), p.y.to_f32()])
}

/// Tous les arrêts en gris : où cliquer.
pub(super) fn all_stops(world: &World, data: &mut urban::UrbanMesh) {
    let Some(transit) = world.transit() else { return };
    for stop in transit.stops() {
        if let Some(at) = stop_spot(world, stop.id) {
            disc(world, at, 2.6, [0.85, 0.88, 0.95, 0.55], data);
        }
    }
}

/// Lignes de la fiche d'un dépôt de taxis : flotte, courses, prix.
pub(super) fn taxi_rows(world: &World, texts: &Texts) -> Vec<(String, String)> {
    let Some(transit) = world.transit().filter(|t| t.taxis_on()) else { return Vec::new() };
    let traffic = world.traffic();
    let (rides, refused) = traffic.taxi_trips();
    let mut rows = vec![
        (
            texts.text("info-taxi-fleet"),
            texts.format(
                "info-taxi-fleet-value",
                &[("busy", Arg::from(traffic.busy_taxis().min(transit.taxi_fleet()))), ("fleet", Arg::from(transit.taxi_fleet()))],
            ),
        ),
        (texts.text("info-taxi-rides"), text::number(texts, i64::from(rides))),
    ];
    if refused > 0 {
        rows.push((texts.text("info-taxi-refused"), text::number(texts, i64::from(refused))));
    }
    let km = transit.taxi_km_cents();
    rows.push((
        texts.text("info-taxi-fare"),
        texts.format("taxi-fare-value", &[("base", Arg::from(fare(texts, TAXI_BASE_CENTS as u16))), ("km", Arg::from(fare(texts, km)))]),
    ));
    let pickup =
        if transit.dispatch() { texts.format("taxi-dispatch-on", &[("km", Arg::from(DISPATCH_REACH_M / 1000))]) } else { texts.text("taxi-dispatch-off") };
    rows.push((texts.text("info-taxi-dispatch"), pickup));
    rows
}

/// Lignes de la fiche d'une gare routière : cars vers l'extérieur.
pub(super) fn coach_rows(world: &World, station: u32, texts: &Texts) -> Vec<(String, String)> {
    let Some(transit) = world.transit().filter(|t| t.taxis_on()) else { return Vec::new() };
    let coaches = transit.coaches();
    let settings = coaches.settings(station);
    let mut rows = Vec::new();
    if let Some(status) = coaches.status_of(station) {
        rows.push((texts.text("info-status"), texts.text(status.state.message_key())));
        if status.state == CoachState::Running {
            let km = format!("{:.1}", status.length_m.to_f32() / 1000.0);
            rows.push((
                texts.text("info-coach-route"),
                format!(
                    "{} · {}",
                    texts.format("unit-kilometers", &[("value", Arg::from(km))]),
                    texts.format("unit-minutes", &[("value", Arg::from(minutes(status.one_way_ms)))])
                ),
            ));
            rows.push((texts.text("info-coach-coaches"), status.coaches.to_string()));
            rows.push((texts.text("info-coach-seats"), text::number(texts, i64::from(status.seats_per_day))));
        }
    }
    rows.push((texts.text("info-coach-departures"), texts.format("coach-departures-value", &[("departures", Arg::from(settings.departures))])));
    if let Some(flow) = world.coach_flows().into_iter().find(|f| f.station == station) {
        rows.push((texts.text("info-coach-outbound"), text::number(texts, i64::from(flow.outbound))));
        rows.push((texts.text("info-coach-visitors"), text::number(texts, i64::from(flow.visitors))));
    }
    rows.push((texts.text("info-coach-fare"), fare(texts, settings.fare_cents)));
    rows
}

/// Service inspecté, s'il est de cette sorte.
fn selected_service(tools: &Tools, world: &World, kind: ServiceKind) -> Option<u32> {
    let Some(Selected::Service(id)) = tools.selected else { return None };
    world.services().iter().any(|s| s.id == id && s.kind == kind).then_some(id)
}

/// Le service inspecté est-il un dépôt de taxis (ou une gare routière) dont
/// les réglages comptent ?
pub(super) fn taxi_depot_selected(tools: &Tools, world: &World) -> bool {
    world.taxis_on() && selected_service(tools, world, ServiceKind::TaxiDepot).is_some()
}

/// Gare routière (cars) ou gare de train (intercités) inspectée : ses
/// réglages de départs et de billets.
pub(super) fn station_selected(tools: &Tools, world: &World) -> bool {
    (world.taxis_on() && selected_service(tools, world, ServiceKind::BusStation).is_some())
        || (world.rails_on() && selected_service(tools, world, ServiceKind::TrainStation).is_some())
        || (world.ferries_on() && selected_service(tools, world, ServiceKind::FerryPort).is_some())
        || selected_airport(tools, world).is_some()
        || selected_terminal(tools, world).is_some()
}

/// Bouton de réglage des taxis ou des cars : la commande à envoyer.
pub(super) fn taxi_command(tools: &Tools, world: &World, change: super::TaxiChange) -> Option<Command> {
    use super::TaxiChange;
    let transit = world.transit().filter(|t| t.taxis_on())?;
    let step = |value: u16, delta: i8, by: u16, max: u16| (i32::from(value) + i32::from(delta) * i32::from(by)).clamp(0, i32::from(max)) as u16;
    match change {
        TaxiChange::Fare(d) => Some(Command::SetTaxiFare { km_cents: step(transit.taxi_km_cents(), d, TAXI_KM_STEP_CENTS, MAX_TAXI_KM_CENTS) }),
        // Terminal de fret : des voyages par jour, pas de billet.
        TaxiChange::Departures(d) if selected_terminal(tools, world).is_some() => {
            let (terminal, kind) = selected_terminal(tools, world)?;
            let s = world.freight()?.settings(terminal, kind);
            let trips = step(u16::from(s.trips), d, 1, u16::from(kind.spec().max_trips)) as u8;
            Some(Command::SetFreight { terminal, trips })
        }
        TaxiChange::CoachFare(_) if selected_terminal(tools, world).is_some() => None,
        TaxiChange::Departures(d) | TaxiChange::CoachFare(d) if selected_airport(tools, world).is_some() => {
            let (airport, class) = selected_airport(tools, world)?;
            let mut s = world.airways()?.settings(airport, class);
            if matches!(change, TaxiChange::Departures(_)) {
                s.departures = step(u16::from(s.departures), d, 1, u16::from(class.max_departures())) as u8;
            } else {
                let spec = class.spec();
                s.fare_cents = step(s.fare_cents, d, spec.fare_step_cents, spec.max_fare_cents);
            }
            Some(Command::SetFlights { airport, departures: s.departures, fare_cents: s.fare_cents })
        }
        TaxiChange::Departures(d) | TaxiChange::CoachFare(d) if selected_service(tools, world, ServiceKind::FerryPort).is_some() => {
            use sim_core::ferry::{MAX_SHIP_DEPARTURES, MAX_SHIP_FARE_CENTS, SHIP_FARE_STEP_CENTS};
            let port = selected_service(tools, world, ServiceKind::FerryPort)?;
            let mut s = world.seaways()?.settings(port);
            if matches!(change, TaxiChange::Departures(_)) {
                s.departures = step(u16::from(s.departures), d, 1, u16::from(MAX_SHIP_DEPARTURES)) as u8;
            } else {
                s.fare_cents = step(s.fare_cents, d, SHIP_FARE_STEP_CENTS, MAX_SHIP_FARE_CENTS);
            }
            Some(Command::SetShips { port, departures: s.departures, fare_cents: s.fare_cents })
        }
        TaxiChange::Departures(d) | TaxiChange::CoachFare(d) if selected_service(tools, world, ServiceKind::TrainStation).is_some() => {
            use sim_core::rail::{MAX_TRAIN_DEPARTURES, MAX_TRAIN_FARE_CENTS, TRAIN_FARE_STEP_CENTS};
            let station = selected_service(tools, world, ServiceKind::TrainStation)?;
            let mut s = world.intercity()?.settings(station);
            if matches!(change, TaxiChange::Departures(_)) {
                s.departures = step(u16::from(s.departures), d, 1, u16::from(MAX_TRAIN_DEPARTURES)) as u8;
            } else {
                s.fare_cents = step(s.fare_cents, d, TRAIN_FARE_STEP_CENTS, MAX_TRAIN_FARE_CENTS);
            }
            Some(Command::SetTrains { station, departures: s.departures, fare_cents: s.fare_cents })
        }
        TaxiChange::Departures(d) | TaxiChange::CoachFare(d) => {
            let station = selected_service(tools, world, ServiceKind::BusStation)?;
            let mut s: CoachSettings = transit.coaches().settings(station);
            if matches!(change, TaxiChange::Departures(_)) {
                s.departures = step(u16::from(s.departures), d, 1, u16::from(MAX_COACH_DEPARTURES)) as u8;
            } else {
                s.fare_cents = step(s.fare_cents, d, COACH_FARE_STEP_CENTS, MAX_COACH_FARE_CENTS);
            }
            Some(Command::SetCoaches { station, departures: s.departures, fare_cents: s.fare_cents })
        }
    }
}

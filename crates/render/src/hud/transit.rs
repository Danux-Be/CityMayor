//! Transports en commun dans l'interface (règles 15 et plus) : panneau des
//! lignes, fiche d'une ligne et d'un arrêt, réglages, marqueurs des outils.

use city_ui::Arg;
use city_ui::text;
use sim_core::transit::{FARE_STEP_CENTS, LineState, MAX_FARE_CENTS, MAX_LINE_BUSES};
use sim_core::{Command, LineSettings, World};

use super::{Selected, Tools};
use crate::nature::ground_altitude_m;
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
    for (i, line) in transit.lines().iter().enumerate().take(super::PANEL_ROWS - rows.len()) {
        let status = transit.status(i);
        let value = match status {
            Some(s) if s.state == LineState::Running => texts.format(
                "lines-row",
                &[
                    ("riders", Arg::from(text::number(texts, i64::from(traffic.line_riders(i).0)))),
                    ("capacity", Arg::from(text::number(texts, i64::from(s.capacity)))),
                    ("buses", Arg::from(s.running)),
                ],
            ),
            Some(s) => texts.text(s.state.message_key()),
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
    let mut state = texts.text(status.state.message_key());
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
        texts.text("info-line-buses"),
        texts.format("info-line-buses-value", &[("running", Arg::from(status.running)), ("wanted", Arg::from(line.buses))]),
    ));
    let vehicle = if line.articulated { "line-vehicle-articulated" } else { "line-vehicle-standard" };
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

/// Fiche d'un arrêt de bus.
pub(super) fn stop_card(world: &World, id: u32, texts: &Texts) -> Card {
    let transit = world.transit()?;
    let index = transit.stop_index(id)?;
    let lines: Vec<String> = transit.lines_at(id).into_iter().map(|i| transit.lines()[i].number.to_string()).collect();
    let (boarding, alighting) = world.traffic().stop_use(index);
    let state = if transit.place(index).is_some() { texts.text("stop-in-service") } else { texts.text(LineState::StopOffRoad.message_key()) };
    Some((
        texts.text("info-bus-stop"),
        vec![
            (texts.text("info-status"), state),
            (texts.text("info-stop-lines"), if lines.is_empty() { texts.text("stop-no-line") } else { lines.join(", ") }),
            (texts.text("info-stop-boarding"), text::number(texts, i64::from(boarding))),
            (texts.text("info-stop-alighting"), text::number(texts, i64::from(alighting))),
            (texts.text("info-upkeep"), texts.format("info-per-month", &[("value", Arg::from(text::money(texts, sim_core::transit::STOP_UPKEEP_CENTS)))])),
        ],
    ))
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
    let y = ground_altitude_m(world, at[0], at[1]) + 0.7;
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
        data.positions.push([x, ground_altitude_m(world, x, z) + 0.65, z]);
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

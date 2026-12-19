//! Textes du jeu : traduction des concepts de la simulation.
//!
//! La simulation ne connaît que des clés (`ZoneType::message_key`…) ; ce
//! module les associe à leurs arguments et les fait formater par la langue
//! choisie. C'est le seul pont entre `sim-core` et `city-i18n`.

use city_i18n::{Arg, Localizer};
use sim_core::{BuildingKind, CommandError, ConstructionStage, Fixed, Overlay, RoadSpec, SimEvent, ZoneType};

#[must_use]
pub fn zone(loc: &Localizer, zone: ZoneType) -> String {
    loc.text(zone.message_key())
}

#[must_use]
pub fn building_kind(loc: &Localizer, kind: BuildingKind) -> String {
    loc.text(kind.message_key())
}

#[must_use]
pub fn overlay(loc: &Localizer, overlay: Overlay) -> String {
    loc.text(overlay.message_key())
}

#[must_use]
pub fn road_type(loc: &Localizer, spec: RoadSpec) -> String {
    loc.text(spec.message_key())
}

#[must_use]
pub fn command_error(loc: &Localizer, error: &CommandError) -> String {
    use sim_core::progression::TreeError;
    match error {
        CommandError::Locked { milestone } | CommandError::Tree(TreeError::Milestone(milestone)) => locked(loc, *milestone),
        CommandError::Undeveloped { kind } => undeveloped(loc, *kind),
        CommandError::Tree(TreeError::Parent(parent)) => loc.format("error-tree-parent", &[("name", Arg::from(loc.text(parent.message_key())))]),
        _ => loc.text(error.message_key()),
    }
}

/// « Unlock Hospital in the development tree (3 points). »
#[must_use]
pub fn undeveloped(loc: &Localizer, kind: sim_core::ServiceKind) -> String {
    let points = kind.node().map_or(0, |n| n.cost);
    loc.format("error-undeveloped", &[("name", Arg::from(loc.text(kind.message_key()))), ("points", Arg::from(points))])
}

/// « Unlocks at milestone 3 (Village) ».
#[must_use]
pub fn locked(loc: &Localizer, milestone: u8) -> String {
    loc.format("error-locked", &[("number", Arg::from(u32::from(milestone))), ("name", Arg::from(milestone_name(loc, milestone)))])
}

/// Nom d'un palier.
#[must_use]
pub fn milestone_name(loc: &Localizer, milestone: u8) -> String {
    loc.text(sim_core::progression::milestone_key(milestone))
}

/// Déblocages d'un palier, en une ligne (« Avenue, Elementary school, Taxes »).
#[must_use]
pub fn unlocks(loc: &Localizer, milestone: u8, rules: u32) -> String {
    let u = sim_core::progression::unlocks_under(milestone, rules);
    let names: Vec<String> = u
        .features
        .iter()
        .map(|f| loc.text(f.message_key()))
        .chain(u.roads.iter().map(|r| road_type(loc, *r)))
        .chain(u.services.iter().map(|k| loc.text(k.message_key())))
        .chain(u.upgrades.iter().map(|k| loc.text(k.message_key())))
        .collect();
    names.join(", ")
}

/// Stade d'un chantier et son avancement global, ex. « Structural work (42%) ».
#[must_use]
pub fn construction(loc: &Localizer, stage: ConstructionStage, progress: Fixed) -> String {
    if stage == ConstructionStage::Complete {
        return loc.text(stage.message_key());
    }
    let percent = (progress.to_f32() * 100.0).round() as i32;
    loc.format("construction-progress", &[("stage", Arg::from(loc.text(stage.message_key()))), ("percent", Arg::from(percent))])
}

/// Entier avec séparateur de milliers de la langue (`number-group-separator`).
#[must_use]
pub fn number(loc: &Localizer, value: i64) -> String {
    let separator = loc.text("number-group-separator");
    let digits = value.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push_str(&separator);
        }
        out.push(c);
    }
    if value < 0 { format!("-{out}") } else { out }
}

/// Nombre d'habitants, pluriel et séparateurs compris.
#[must_use]
pub fn inhabitants(loc: &Localizer, count: u32) -> String {
    loc.format("unit-inhabitants", &[("count", Arg::from(count)), ("formatted", Arg::from(number(loc, i64::from(count))))])
}

/// Somme en dollars (centimes → unités entières).
#[must_use]
pub fn money(loc: &Localizer, cents: i64) -> String {
    loc.format("unit-money", &[("value", Arg::from(number(loc, cents / 100)))])
}

/// Message d'actualité d'un événement de simulation, s'il en mérite un.
/// `month` : mois courant (le rapport de budget ne le porte pas).
#[must_use]
pub fn event(loc: &Localizer, event: &SimEvent, month: u32) -> Option<String> {
    Some(match event {
        SimEvent::ZoneRectApplied { zone: z, changed, .. } => {
            loc.format("event-zone-applied", &[("changed", Arg::from(*changed)), ("zone", Arg::from(zone(loc, *z)))])
        }
        SimEvent::ZoneShapeApplied { zone: z, area_m2 } => {
            loc.format("event-zone-shape", &[("area", Arg::from(number(loc, i64::from(*area_m2)))), ("zone", Arg::from(zone(loc, *z)))])
        }
        SimEvent::BuildingsBulldozed { removed, .. } => loc.format("event-bulldozed", &[("removed", Arg::from(*removed))]),
        SimEvent::RoadBuilt { length_m, .. } => loc.format("event-road-built", &[("length", Arg::from(length_m.to_f32().round()))]),
        SimEvent::BuildingBuilt { kind, capacity, .. } => {
            loc.format("event-building-built", &[("kind", Arg::from(building_kind(loc, *kind).to_lowercase())), ("capacity", Arg::from(*capacity))])
        }
        SimEvent::HouseholdEmptied { .. } => loc.text("event-household-emptied"),
        SimEvent::BuildingCompleted { kind, .. } => loc.format("event-building-completed", &[("kind", Arg::from(building_kind(loc, *kind)))]),
        SimEvent::BudgetSettled { report } => loc.format(
            "event-budget-settled",
            &[
                ("month", Arg::from(month)),
                ("income", Arg::from(report.income_cents / 100)),
                ("expenses", Arg::from(report.expenses_cents / 100)),
                ("funds", Arg::from(report.funds_cents / 100)),
            ],
        ),
        SimEvent::CommandRejected { error } => loc.format("error-command-rejected", &[("reason", Arg::from(command_error(loc, error)))]),
        SimEvent::RoundaboutBuilt { .. } => loc.text("event-roundabout-built"),
        SimEvent::ServiceDeveloped { kind, points } => {
            loc.format("event-service-developed", &[("name", Arg::from(loc.text(kind.message_key()))), ("points", Arg::from(*points))])
        }
        SimEvent::MilestoneReached { milestone, reward_cents } => loc.format(
            "event-milestone-reached",
            &[
                ("number", Arg::from(u32::from(*milestone))),
                ("name", Arg::from(milestone_name(loc, *milestone))),
                ("reward", Arg::from(money(loc, *reward_cents))),
            ],
        ),
        SimEvent::RoadsRemoved { count } => loc.format("event-roads-removed", &[("count", Arg::from(*count))]),
        SimEvent::RoadReplaced { spec, .. } => loc.format("event-road-replaced", &[("road", Arg::from(loc.text(spec.message_key())))]),
        SimEvent::TerrainChanged { cost_cents, .. } => loc.format("event-terrain-changed", &[("cost", Arg::from(money(loc, *cost_cents)))]),
        SimEvent::LandBought { cost_cents } => loc.format("event-land-bought", &[("cost", Arg::from(money(loc, *cost_cents)))]),
        SimEvent::SeasonChanged { season } => loc.format("event-season", &[("season", Arg::from(loc.text(season.message_key())))]),
        SimEvent::FloodAnnounced { rise_cm } => loc.format("event-flood-announced", &[("rise", Arg::from(f64::from(*rise_cm / 10) / 10.0))]),
        SimEvent::FloodStarted => loc.text("event-flood-started"),
        SimEvent::FloodEnded => loc.text("event-flood-ended"),
        SimEvent::FloodDamage { buildings, evacuated, cost_cents } => loc.format(
            "event-flood-damage",
            &[("buildings", Arg::from(*buildings)), ("people", Arg::from(*evacuated)), ("cost", Arg::from(money(loc, *cost_cents)))],
        ),
        SimEvent::DamBuilt { cost_cents } => loc.format("event-dam-built", &[("cost", Arg::from(money(loc, *cost_cents)))]),
        SimEvent::ServiceBuilt { kind, cost_cents } => {
            loc.format("event-service-built", &[("name", Arg::from(loc.text(kind.message_key()))), ("cost", Arg::from(money(loc, *cost_cents)))])
        }
        SimEvent::ServiceRemoved { kind } => loc.format("event-service-removed", &[("name", Arg::from(loc.text(kind.message_key())))]),
        SimEvent::ModuleBuilt { kind, module, cost_cents } => loc.format(
            "event-module-built",
            &[
                ("module", Arg::from(loc.text(module.message_key()))),
                ("name", Arg::from(loc.text(kind.message_key()))),
                ("cost", Arg::from(money(loc, *cost_cents))),
            ],
        ),
        SimEvent::ModuleRemoved { kind, module, refund_cents } => loc.format(
            "event-module-removed",
            &[
                ("module", Arg::from(loc.text(module.message_key()))),
                ("name", Arg::from(loc.text(kind.message_key()))),
                ("refund", Arg::from(money(loc, *refund_cents))),
            ],
        ),
        SimEvent::DamRemoved => loc.text("event-dam-removed"),
        SimEvent::PowerLineBuilt { cost_cents } => loc.format("event-power-line-built", &[("cost", Arg::from(money(loc, *cost_cents)))]),
        SimEvent::PowerLineRemoved => loc.text("event-power-line-removed"),
        SimEvent::Undone { refund_cents } => loc.format("event-undone", &[("refund", Arg::from(money(loc, *refund_cents)))]),
        SimEvent::RoadsOpened { count } => loc.format("event-roads-opened", &[("count", Arg::from(*count))]),
        SimEvent::UpgradeDeveloped { upgrade, points } => {
            loc.format("event-upgrade-developed", &[("name", Arg::from(loc.text(upgrade.message_key()))), ("points", Arg::from(*points))])
        }
        SimEvent::BusStopBuilt { cost_cents, .. } => loc.format("event-bus-stop-built", &[("cost", Arg::from(money(loc, *cost_cents)))]),
        SimEvent::BusStopRemoved { lines_removed } => loc.format("event-bus-stop-removed", &[("lines", Arg::from(*lines_removed))]),
        SimEvent::LineCreated { .. } => loc.text("event-line-created"),
        SimEvent::LineChanged { .. } => loc.text("event-line-changed"),
        SimEvent::LineRemoved => loc.text("event-line-removed"),
        SimEvent::TaxiStandBuilt { cost_cents, .. } => loc.format("event-taxi-stand-built", &[("cost", Arg::from(money(loc, *cost_cents)))]),
        SimEvent::TaxiFareChanged { km_cents } => {
            loc.format("event-taxi-fare-changed", &[("fare", Arg::from(format!("${}.{:02}", km_cents / 100, km_cents % 100)))])
        }
        SimEvent::CoachesChanged { .. } => loc.text("event-coaches-changed"),
        SimEvent::TramTracksChanged { on: true, cost_cents, .. } => loc.format("event-tram-tracks-laid", &[("cost", Arg::from(money(loc, *cost_cents)))]),
        SimEvent::TramTracksChanged { on: false, .. } => loc.text("event-tram-tracks-removed"),
        SimEvent::RailBuilt { length_m, elevated, cost_cents, demolished } => {
            let built = loc.format(
                "event-rail-built",
                &[
                    ("elevated", Arg::from(if *elevated { "yes" } else { "no" })),
                    ("length", Arg::from(length_m.to_f32().round() as i64)),
                    ("cost", Arg::from(money(loc, *cost_cents))),
                ],
            );
            if *demolished > 0 { format!("{built} · {}", loc.format("event-rail-cleared", &[("count", Arg::from(*demolished))])) } else { built }
        }
        SimEvent::RailRemoved { length_m } => loc.format("event-rail-removed", &[("length", Arg::from(length_m.to_f32().round() as i64))]),
        SimEvent::TrainsChanged { .. } => loc.text("event-trains-changed"),
        SimEvent::MetroBuilt { length_m, level, cost_cents, .. } => loc.format(
            "event-metro-built",
            &[
                ("level", Arg::from(metro_level_key(*level))),
                ("length", Arg::from(length_m.to_f32().round() as i64)),
                ("cost", Arg::from(money(loc, *cost_cents))),
            ],
        ),
        SimEvent::MetroRemoved { length_m } => loc.format("event-metro-removed", &[("length", Arg::from(length_m.to_f32().round() as i64))]),
        SimEvent::TramStopBuilt { cost_cents, .. } => loc.format("event-tram-stop-built", &[("cost", Arg::from(money(loc, *cost_cents)))]),
        SimEvent::FerryPierBuilt { cost_cents, .. } => loc.format("event-ferry-pier-built", &[("cost", Arg::from(money(loc, *cost_cents)))]),
        SimEvent::ShipsChanged { .. } => loc.text("event-ships-changed"),
        #[allow(unreachable_patterns)]
        _ => return None,
    })
}

/// Variante des textes du métro selon le niveau (`metro-details`,
/// `event-metro-built`).
#[must_use]
pub fn metro_level_key(level: sim_core::rail::TrackLevel) -> &'static str {
    match level {
        sim_core::rail::TrackLevel::Underground => "tunnel",
        sim_core::rail::TrackLevel::Elevated => "viaduct",
        sim_core::rail::TrackLevel::Ground => "ground",
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;
    use sim_core::RoadError;

    /// Chaque clé exposée par la simulation existe en anglais.
    #[test]
    fn every_simulation_key_is_translated() {
        let en = Localizer::english();
        let mut keys: Vec<&str> = Vec::new();
        keys.extend(ZoneType::ALL.iter().map(|z| z.message_key()));
        keys.extend(BuildingKind::ALL.iter().map(|k| k.message_key()));
        keys.extend(Overlay::ALL.iter().map(|o| o.message_key()));
        keys.extend(RoadError::ALL.iter().map(RoadError::message_key));
        keys.extend(sim_core::RoundaboutIsland::ALL.iter().map(|i| i.message_key()));
        keys.extend(sim_core::TerraformError::ALL.iter().map(|e| e.message_key()));
        keys.extend(sim_core::BrushKind::ALL.iter().map(|k| k.message_key()));
        keys.extend(sim_core::LandError::ALL.iter().map(|e| e.message_key()));
        keys.extend(sim_core::ZoneError::ALL.iter().map(|e| e.message_key()));
        keys.extend(sim_core::Season::ALL.iter().map(|s| s.message_key()));
        keys.extend(sim_core::Surface::ALL.iter().map(|s| s.message_key()));
        keys.extend(sim_core::Resource::ALL.iter().map(|r| r.message_key()));
        keys.extend(sim_core::ServiceKind::ALL.iter().map(|k| k.message_key()));
        keys.extend(sim_core::ServiceGroup::ALL.iter().map(|g| g.message_key()));
        keys.extend(sim_core::ServiceError::ALL.iter().map(|e| e.message_key()));
        keys.extend(sim_core::DamError::ALL.iter().map(|e| e.message_key()));
        keys.extend(sim_core::ModuleError::ALL.iter().map(|e| e.message_key()));
        keys.extend(sim_core::ServiceModule::ALL.iter().map(|m| m.message_key()));
        keys.extend(["event-module-built", "event-module-removed", "info-modules"]);
        keys.extend([
            "module-add",
            "module-demolish",
            "module-gain-places",
            "module-gain-patients",
            "module-gain-ambulances",
            "module-gain-bodies",
            "module-gain-jail",
            "module-gain-fire-trucks",
            "module-gain-patrol-cars",
            "module-gain-cases",
            "module-gain-garbage-trucks",
            "module-gain-collection",
            "module-gain-water",
            "module-gain-sewage",
            "module-gain-storage",
            "module-gain-battery-power",
            "module-gain-emission",
            "module-gain-fleet",
            "module-gain-repair",
            "module-gain-graves",
            "conflict-road",
            "conflict-extension",
            "conflict-confirm",
            "conflict-cancel",
            "error-extension-under-road",
            "module-gain-landfill",
            "module-gain-output",
            "module-gain-helicopters",
            "module-cost",
            "module-refund",
        ]);
        keys.push(CommandError::NotOwned.message_key());
        keys.push(CommandError::Locked { milestone: 1 }.message_key());
        keys.push(CommandError::Undeveloped { kind: sim_core::ServiceKind::College }.message_key());
        keys.extend(sim_core::progression::TreeError::ALL.iter().map(|e| e.message_key()));
        keys.extend((0..sim_core::progression::MILESTONES as u8).map(sim_core::progression::milestone_key));
        keys.extend(sim_core::progression::Feature::ALL.iter().map(|f| f.message_key()));
        keys.extend(sim_core::progression::Upgrade::ALL.iter().map(|u| u.message_key()));
        keys.extend(sim_core::TransitError::ALL.iter().map(|e| e.message_key()));
        keys.extend(sim_core::LineState::ALL.iter().map(|s| s.message_key()));
        keys.extend(["alert-lines-down", "alert-lines-full", "alert-taxis-short", "alert-coaches-no-exit"]);
        keys.extend(sim_core::coach::CoachState::ALL.iter().map(|s| s.message_key()));
        keys.extend(["event-taxi-stand-built", "event-taxi-fare-changed", "event-coaches-changed"]);
        keys.extend(["event-tram-tracks-laid", "event-tram-tracks-removed", "event-tram-stop-built", "line-state-no-trams"]);
        keys.extend(sim_core::rail::RailError::ALL.iter().map(|e| e.message_key()));
        keys.extend(sim_core::rail::IntercityState::ALL.iter().map(|s| s.message_key()));
        keys.extend(["event-rail-built", "event-rail-cleared", "event-rail-removed", "event-trains-changed", "line-state-no-trains"]);
        keys.extend(sim_core::rail::RailError::ALL.iter().map(|e| e.metro_message_key()));
        keys.extend(["event-metro-built", "event-metro-removed", "line-state-no-metros"]);
        keys.extend(sim_core::ferry::SeawayState::ALL.iter().map(|s| s.message_key()));
        keys.extend(sim_core::air::AirwayState::ALL.iter().map(|s| s.message_key()));
        keys.extend([sim_core::air::HeightCap::Low, sim_core::air::HeightCap::Mid].iter().map(|c| c.message_key()));
        keys.extend(sim_core::freight::FreightState::ALL.iter().map(|s| s.message_key()));
        keys.extend(["event-ferry-pier-built", "event-ships-changed", "line-state-no-ferries"]);
        keys.extend(sim_core::MapType::ALL.iter().flat_map(|m| m.message_keys()));
        keys.push(CommandError::OutOfBounds.message_key());
        keys.extend(RoadSpec::CATALOGUE.iter().map(|(key, _)| *key));
        keys.push("road-custom");
        keys.extend(ConstructionStage::ALL.iter().map(|s| s.message_key()));
        // Aides et refus des outils (renvoyés par `tools`, pas écrits en dur).
        use crate::tools::Tool;
        for tool in [
            Tool::Select,
            Tool::Road { spec: RoadSpec::TWO_WAY, mode: crate::tools::RoadMode::Straight },
            Tool::Road { spec: RoadSpec::TWO_WAY, mode: crate::tools::RoadMode::Curved },
            Tool::Road { spec: RoadSpec::TWO_WAY, mode: crate::tools::RoadMode::Continuous },
            Tool::Road { spec: RoadSpec::TWO_WAY, mode: crate::tools::RoadMode::Grid },
            Tool::Road { spec: RoadSpec::TWO_WAY, mode: crate::tools::RoadMode::Parallel },
            Tool::Roundabout { radius_m: Some(20), lanes: 2, island: sim_core::RoundaboutIsland::Lawn },
            Tool::Roundabout { radius_m: None, lanes: 2, island: sim_core::RoundaboutIsland::Lawn },
            Tool::Interchange { kind: sim_core::interchange::InterchangeKind::Diamond },
            Tool::Junction { edit: crate::tools::JunctionEdit::Crossings },
            Tool::Zone { zone: ZoneType::Residential, brush_m: None },
            Tool::Zone { zone: ZoneType::Residential, brush_m: Some(12) },
            Tool::Bulldoze,
            Tool::Land,
            Tool::Dam,
            Tool::Rail { elevated: false },
            Tool::Metro { level: sim_core::rail::TrackLevel::Underground },
            Tool::Service(sim_core::ServiceKind::Hospital),
            Tool::BusStop,
            Tool::BusLine,
            Tool::TaxiStand,
            Tool::FerryPier,
            Tool::Paint { surface: None, radius_m: 16 },
            Tool::Terrain { kind: sim_core::BrushKind::Raise, radius_m: 32, strength: 1 },
            Tool::Terrain { kind: sim_core::BrushKind::Level, radius_m: 32, strength: 1 },
            Tool::Terrain { kind: sim_core::BrushKind::Slope, radius_m: 32, strength: 1 },
        ] {
            keys.extend((0..4).map(|step| tool.hint_key(step)));
        }
        keys.extend([
            "tool-error-too-short",
            "tool-error-water",
            "error-out-of-bounds",
            "tool-error-grid-too-large",
            "tool-error-parallel-too-close",
            "tool-error-too-steep",
            "tool-raise",
            "tool-lower",
            "tool-road-height",
            "tool-interchange-details",
            "tool-error-interchange-rules",
            "tool-error-interchange-no-highway",
            "tool-error-interchange-one-carriageway",
            "tool-error-interchange-curve",
            "tool-error-interchange-taken",
            "tool-error-junction-rules",
            "tool-error-junction-none",
            "tool-error-junction-same",
            "tool-error-junction-turn-rules",
            "tool-junction-details",
            "tool-junction-crossings-on",
            "tool-junction-crossings-off",
        ]);
        keys.extend(crate::tools::JunctionEdit::ALL.iter().map(|e| e.message_key()));
        keys.extend(["tool-junction-turns", "tool-junction-left-allowed", "tool-junction-left-banned"]);
        keys.extend(crate::tools::RoadMode::ALL.iter().map(|m| m.message_key()));
        keys.extend(sim_core::interchange::InterchangeKind::ALL.iter().map(|k| k.key()));
        let missing: Vec<_> = keys.into_iter().filter(|k| !en.has(k)).collect();
        assert!(missing.is_empty(), "clés absentes de locales/en : {missing:?}");
    }

    fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                rust_files(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }

    /// Chaque clé écrite en dur dans le code (`.text("…")`, `.format("…"`)
    /// existe en anglais : une faute de frappe fait échouer le test au lieu
    /// d'afficher `[clé]` en jeu.
    #[test]
    fn every_literal_key_in_the_code_exists() {
        let en = Localizer::english();
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut files = Vec::new();
        rust_files(&crates, &mut files);
        let mut checked = 0;
        for file in files {
            let source = std::fs::read_to_string(&file).unwrap();
            for marker in [".text(\"", ".format(\"", "text_key(\""] {
                for (at, _) in source.match_indices(marker) {
                    let rest = &source[at + marker.len()..];
                    let key: String = rest.chars().take_while(|c| *c != '"').collect();
                    if key.is_empty() || !key.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
                        continue;
                    }
                    // Clés d'exemple des tests d'i18n.
                    if key == "no-such-key" {
                        continue;
                    }
                    assert!(en.has(&key), "{} : clé « {key} » absente de locales/en", file.display());
                    checked += 1;
                }
            }
        }
        assert!(checked > 10, "le balayage n'a rien trouvé ({checked})");
    }

    #[test]
    fn events_read_naturally() {
        let en = Localizer::english();
        let built = SimEvent::BuildingBuilt { id: sim_core::BuildingId::new(0), tile: sim_core::TileId::new(0), kind: BuildingKind::Shop, capacity: 12 };
        assert_eq!(event(&en, &built, 1).unwrap(), "Construction started: shop (12 capacity)");
        assert_eq!(construction(&en, ConstructionStage::Structure, Fixed::from_permille(420)), "Structural work (42%)");
        let rejected = SimEvent::CommandRejected { error: CommandError::OutOfBounds };
        assert_eq!(event(&en, &rejected, 1).unwrap(), "Action refused: You can't build outside the city limits.");
        assert_eq!(money(&en, 123_456), "$1,234");
        assert_eq!(money(&en, 500_000_000), "$5,000,000");
        assert_eq!(inhabitants(&en, 16_242), "16,242 inhabitants");
        assert_eq!(inhabitants(&en, 1), "1 inhabitant");
    }
}

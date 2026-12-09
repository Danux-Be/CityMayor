//! Page de progression : frise des 21 paliers, fiche du palier choisi
//! (prime, points, permis, déblocages) et arbre de développement.
//!
//! L'arbre est une grille : une colonne par palier où un nœud se débloque,
//! une ligne (ou plusieurs couloirs) par famille de services. Chaque nœud
//! est relié à son parent ; les nœuds sans parent partent du tronc de leur
//! famille. Les nœuds sont des boutons du HUD (`Action::Develop`) : achat,
//! verrous et infobulles sont ceux du reste de l'interface.

use bevy::input::mouse::AccumulatedMouseScroll;
use bevy::prelude::*;
use bevy::text::LineBreak;
use bevy::ui::{ComputedNode, ScrollPosition, UiGlobalTransform};
use city_ui::Arg;
use city_ui::text;
use sim_core::ServiceGroup;
use sim_core::progression::{
    Feature, MILESTONE_PERMITS, MILESTONE_POINTS, MILESTONE_REWARD_CENTS, MILESTONE_XP, MILESTONES, Upgrade, milestone_key, unlocks_under,
};
use sim_core::service::ServiceKind;

use super::{
    ACCENT, Action, BUTTON, BUTTON_EDGE, Blocker, DevelopmentPanel, DevelopmentPoints, HudButton, HudFont, PANEL_EDGE, TEXT, TEXT_DIM, Tools, XP_COLOR,
    action_icon, font, group_icon, spawn_button,
};
use crate::icons;
use crate::viewer::{Sim, Texts};

/// Hauteur d'un couloir de l'arbre.
const LANE_PX: f32 = 58.0;
/// Largeur de la colonne des familles.
const LABEL_PX: f32 = 172.0;
/// Écart entre deux nœuds voisins (part de colonne).
const CARD_SHARE: f32 = 0.92;
const LINE: Color = Color::srgba(0.45, 0.70, 1.0, 0.45);
const LINE_DONE: Color = Color::srgb(0.42, 0.76, 1.0);

/// Médaillon d'un palier dans la frise.
#[derive(Component, Clone, Copy, Debug)]
pub(super) struct Medal(pub u8);

/// Texte d'un médaillon (numéro, ou rien une fois atteint).
#[derive(Component, Clone, Copy, Debug)]
pub(super) struct MedalText(pub u8);

/// Coche d'un médaillon atteint.
#[derive(Component, Clone, Copy, Debug)]
pub(super) struct MedalCheck(pub u8);

/// Remplissage de la frise jusqu'au palier en cours.
#[derive(Component, Debug)]
pub(super) struct TrackFill;

/// Voile derrière la page (masque la carte et la barre d'outils).
#[derive(Component, Debug)]
pub(super) struct PageBackdrop;

/// Zone défilante de la page.
#[derive(Component, Debug)]
pub(super) struct PageScroll;

/// Textes de la fiche du palier choisi.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Detail {
    Number,
    Name,
    Status,
    Reward,
    Points,
    Permits,
    /// En-tête : palier atteint et points d'expansion.
    Current,
    Xp,
}

/// Jauge de la fiche (vers le palier choisi).
#[derive(Component, Debug)]
pub(super) struct DetailFill;

/// Jauge des points d'expansion de l'en-tête.
#[derive(Component, Debug)]
pub(super) struct HeaderFill;

/// Liste des déblocages du palier choisi (pastilles).
#[derive(Component, Debug)]
pub(super) struct UnlockList(pub Option<u8>);

/// Ligne « coût » d'un nœud : icône et texte.
#[derive(Component, Clone, Copy, Debug)]
pub(super) struct NodeCost(pub Action);

/// Icône d'état d'un nœud.
#[derive(Component, Clone, Copy, Debug)]
pub(super) struct NodeState(pub Action);

/// Trait de liaison vers un nœud (allumé une fois le nœud acheté).
#[derive(Component, Clone, Copy, Debug)]
pub(super) struct Link(pub Action);

/// Élément de la page qui ignore la mise en couleur des boutons.
#[derive(Component, Debug)]
pub(super) struct CustomLook;

/// Un nœud de l'arbre, à placer.
#[derive(Clone, Copy, Debug)]
struct TreeNode {
    action: Action,
    group: ServiceGroup,
    milestone: u8,
    cost: u32,
    /// Parent dans l'arbre (nœud acheté avant).
    parent: Option<ServiceKind>,
    name: &'static str,
}

fn tree_nodes(world: &sim_core::World) -> Vec<TreeNode> {
    let mut nodes: Vec<TreeNode> = ServiceKind::ALL
        .iter()
        .filter_map(|k| {
            let node = k.node()?;
            Some(TreeNode {
                action: Action::Develop(*k),
                group: k.group(),
                milestone: k.milestone(),
                cost: node.cost,
                parent: node.parent,
                name: k.message_key(),
            })
        })
        .collect();
    for u in Upgrade::ALL {
        let shown = world.transit_on() && (u != Upgrade::TaxiDispatch || world.taxis_on());
        if shown {
            nodes.push(TreeNode {
                action: Action::Upgrade(u),
                group: u.service().group(),
                milestone: u.milestone(),
                cost: u.cost(),
                parent: None,
                name: u.message_key(),
            });
        }
    }
    nodes
}

/// Couloirs d'une famille. Un enfant reste sur le couloir de son parent
/// si celui-ci en est le dernier nœud ; sinon il prend un couloir libre
/// depuis le palier du parent (son coude n'y croise rien). Une racine prend
/// le premier couloir libre à son palier.
fn lanes(nodes: &[TreeNode]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..nodes.len()).collect();
    order.sort_by_key(|&i| (nodes[i].milestone, nodes[i].parent.is_some(), nodes[i].name));
    let mut lane_of = vec![0usize; nodes.len()];
    // Dernier palier occupé de chaque couloir, et le nœud qui l'occupe.
    let mut ends: Vec<(u8, usize)> = Vec::new();
    for i in order {
        let n = nodes[i];
        let parent = n.parent.and_then(|p| nodes.iter().position(|o| o.action == Action::Develop(p)));
        let lane = match parent {
            Some(p) => {
                let own = Some(lane_of[p]).filter(|&l| ends[l].1 == p);
                own.or_else(|| ends.iter().position(|(m, _)| *m < nodes[p].milestone))
            }
            None => ends.iter().position(|(m, _)| *m < n.milestone),
        }
        .unwrap_or(ends.len());
        if lane == ends.len() {
            ends.push((n.milestone, i));
        } else {
            ends[lane] = (n.milestone, i);
        }
        lane_of[i] = lane;
    }
    lane_of
}

/// Le nœud `i` est-il relié à son parent par un coude (autre couloir) ?
fn elbow(nodes: &[TreeNode], lane_of: &[usize], i: usize) -> Option<usize> {
    let p = nodes[i].parent.and_then(|p| nodes.iter().position(|o| o.action == Action::Develop(p)))?;
    (lane_of[p] != lane_of[i]).then_some(p)
}

fn section_title(parent: &mut ChildSpawnerCommands, hud_font: &HudFont, label: String, icon: &str) {
    parent
        .spawn(Node {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            column_gap: Val::Px(8.0),
            margin: UiRect::vertical(Val::Px(6.0)),
            ..default()
        })
        .with_children(|row| {
            row.spawn(icons::bundle(icon, 18.0, ACCENT));
            row.spawn((Text::new(label.to_uppercase()), font(hud_font, 12.0, 800), TextColor(ACCENT)));
            row.spawn((Node { flex_grow: 1.0, height: Val::Px(1.0), margin: UiRect::left(Val::Px(6.0)), ..default() }, BackgroundColor(PANEL_EDGE)));
        });
}

fn line(parent: &mut ChildSpawnerCommands, action: Action, left: Val, top: Val, width: Val, height: Val) {
    parent.spawn((Link(action), Node { position_type: PositionType::Absolute, left, top, width, height, ..default() }, BackgroundColor(LINE)));
}

/// Construit la page (cachée) ; `update_page` la tient à jour.
pub(super) fn spawn_page(commands: &mut Commands, hud_font: &HudFont, texts: &Texts, world: &sim_core::World) {
    let t = |key: &str| texts.text(key);
    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            top: Val::Px(76.0),
            bottom: Val::Px(0.0),
            left: Val::Px(0.0),
            right: Val::Px(0.0),
            justify_content: JustifyContent::Center,
            padding: UiRect::bottom(Val::Px(12.0)),
            display: Display::None,
            ..default()
        })
        .insert((PageBackdrop, GlobalZIndex(10), BackgroundColor(Color::srgba(0.0, 0.015, 0.04, 0.6))))
        .with_children(|wrap| {
            wrap.spawn((
                DevelopmentPanel,
                Blocker,
                BackgroundGradient::from(LinearGradient::to_bottom(vec![
                    ColorStop::auto(Color::srgba(0.07, 0.125, 0.22, 0.985)),
                    ColorStop::auto(Color::srgba(0.03, 0.06, 0.115, 0.985)),
                ])),
                BorderColor::all(PANEL_EDGE),
                BoxShadow::new(Color::srgba(0.0, 0.02, 0.06, 0.6), Val::Px(0.0), Val::Px(10.0), Val::Px(0.0), Val::Px(30.0)),
                Node {
                    flex_direction: FlexDirection::Column,
                    width: Val::Percent(94.0),
                    max_width: Val::Px(1500.0),
                    height: Val::Percent(100.0),
                    border: UiRect::all(Val::Px(1.0)),
                    padding: UiRect::all(Val::Px(18.0)),
                    row_gap: Val::Px(10.0),
                    border_radius: BorderRadius::all(Val::Px(16.0)),
                    ..default()
                },
            ))
            .with_children(|page| {
                header(page, hud_font, texts);
                page.spawn((
                    PageScroll,
                    ScrollPosition::default(),
                    Node {
                        flex_direction: FlexDirection::Column,
                        flex_grow: 1.0,
                        min_height: Val::Px(0.0),
                        overflow: Overflow::scroll_y(),
                        row_gap: Val::Px(8.0),
                        padding: UiRect::right(Val::Px(8.0)),
                        ..default()
                    },
                ))
                .with_children(|body| {
                    section_title(body, hud_font, t("progress-milestones"), "milestone");
                    track(body, hud_font);
                    detail(body, hud_font);
                    if world.development_on() {
                        body.spawn(Node { height: Val::Px(6.0), ..default() });
                        section_title(body, hud_font, t("development-title"), "development");
                        body.spawn((Text::new(t("development-hint")), font(hud_font, 12.0, 400), TextColor(TEXT_DIM)));
                        tree(body, hud_font, texts, world);
                    }
                });
            });
        });
}

fn header(page: &mut ChildSpawnerCommands, hud_font: &HudFont, texts: &Texts) {
    let t = |key: &str| texts.text(key);
    page.spawn(Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, column_gap: Val::Px(14.0), ..default() }).with_children(|head| {
        head.spawn((
            Node {
                width: Val::Px(46.0),
                height: Val::Px(46.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                border_radius: BorderRadius::all(Val::Px(12.0)),
                ..default()
            },
            BackgroundGradient::from(LinearGradient::to_bottom_right(vec![
                ColorStop::auto(Color::srgb(0.35, 0.75, 1.0)),
                ColorStop::auto(Color::srgb(0.12, 0.38, 0.85)),
            ])),
        ))
        .with_children(|logo| {
            logo.spawn(icons::bundle("milestone", 30.0, Color::WHITE));
        });
        head.spawn(Node { flex_direction: FlexDirection::Column, ..default() }).with_children(|c| {
            c.spawn((Text::new(t("progress-title")), font(hud_font, 22.0, 800), TextColor(TEXT)));
            c.spawn((Detail::Current, Text::new(""), font(hud_font, 13.0, 600), TextColor(ACCENT)));
        });
        head.spawn(Node { flex_grow: 1.0, ..default() });
        // Points d'expansion et jauge.
        head.spawn(Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(4.0), ..default() }).with_children(|c| {
            c.spawn((Text::new(t("progression-xp").to_uppercase()), font(hud_font, 10.0, 700), TextColor(TEXT_DIM)));
            c.spawn((Detail::Xp, Text::new(""), font(hud_font, 15.0, 700), TextColor(TEXT)));
            c.spawn((
                Node { width: Val::Px(240.0), height: Val::Px(6.0), border_radius: BorderRadius::all(Val::Px(3.0)), ..default() },
                BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.10)),
            ))
            .with_children(|bar| {
                bar.spawn((
                    HeaderFill,
                    Node { width: Val::Percent(0.0), height: Val::Percent(100.0), border_radius: BorderRadius::all(Val::Px(3.0)), ..default() },
                    BackgroundGradient::from(LinearGradient::to_right(vec![ColorStop::auto(ACCENT), ColorStop::auto(XP_COLOR)])),
                ));
            });
        });
        // Points de développement.
        head.spawn((
            Node {
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                column_gap: Val::Px(8.0),
                padding: UiRect::axes(Val::Px(12.0), Val::Px(8.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(10.0)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.98, 0.78, 0.32, 0.10)),
            BorderColor::all(XP_COLOR.with_alpha(0.45)),
        ))
        .with_children(|c| {
            c.spawn(icons::bundle("development", 22.0, XP_COLOR));
            c.spawn((DevelopmentPoints, Text::new(""), font(hud_font, 14.0, 700), TextColor(XP_COLOR)));
        });
        spawn_button(head, hud_font, "×".into(), Action::ToggleDevelopment, 34.0);
    });
}

fn track(body: &mut ChildSpawnerCommands, hud_font: &HudFont) {
    body.spawn(Node { height: Val::Px(62.0), flex_shrink: 0.0, margin: UiRect::horizontal(Val::Px(6.0)), ..default() }).with_children(|track| {
        // Rail et remplissage, derrière les médaillons.
        track
            .spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(20.0),
                    right: Val::Px(20.0),
                    top: Val::Px(19.0),
                    height: Val::Px(4.0),
                    border_radius: BorderRadius::all(Val::Px(2.0)),
                    ..default()
                },
                BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.10)),
            ))
            .with_children(|rail| {
                rail.spawn((
                    TrackFill,
                    Node { width: Val::Percent(0.0), height: Val::Percent(100.0), border_radius: BorderRadius::all(Val::Px(2.0)), ..default() },
                    BackgroundGradient::from(LinearGradient::to_right(vec![ColorStop::auto(Color::srgb(0.16, 0.48, 0.92)), ColorStop::auto(ACCENT)])),
                ));
            });
        track
            .spawn(Node { width: Val::Percent(100.0), flex_direction: FlexDirection::Row, justify_content: JustifyContent::SpaceBetween, ..default() })
            .with_children(|row| {
                for m in 0..MILESTONES as u8 {
                    row.spawn(Node {
                        flex_direction: FlexDirection::Column,
                        align_items: AlignItems::Center,
                        row_gap: Val::Px(5.0),
                        width: Val::Px(42.0),
                        ..default()
                    })
                    .with_children(|slot| {
                        slot.spawn((
                            Medal(m),
                            CustomLook,
                            HudButton { action: Action::ViewMilestone(m), hovered: false },
                            Node {
                                width: Val::Px(40.0),
                                height: Val::Px(40.0),
                                justify_content: JustifyContent::Center,
                                align_items: AlignItems::Center,
                                border: UiRect::all(Val::Px(2.0)),
                                border_radius: BorderRadius::MAX,
                                ..default()
                            },
                            BackgroundColor(BUTTON),
                            BorderColor::all(BUTTON_EDGE),
                            BoxShadow::default(),
                        ))
                        .with_children(|medal| {
                            medal.spawn((MedalText(m), Text::new(m.to_string()), font(hud_font, 14.0, 800), TextColor(TEXT)));
                            medal.spawn((
                                MedalCheck(m),
                                icons::image("check", Color::WHITE),
                                Node { width: Val::Px(22.0), height: Val::Px(22.0), display: Display::None, ..default() },
                            ));
                        });
                    });
                }
            });
    });
}

fn detail(body: &mut ChildSpawnerCommands, hud_font: &HudFont) {
    body.spawn((
        Node {
            flex_direction: FlexDirection::Row,
            flex_shrink: 0.0,
            column_gap: Val::Px(24.0),
            padding: UiRect::all(Val::Px(16.0)),
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(12.0)),
            ..default()
        },
        BackgroundGradient::from(LinearGradient::to_right(vec![
            ColorStop::auto(Color::srgba(0.16, 0.48, 0.92, 0.22)),
            ColorStop::auto(Color::srgba(0.10, 0.17, 0.28, 0.55)),
        ])),
        BorderColor::all(PANEL_EDGE),
    ))
    .with_children(|card| {
        card.spawn(Node { flex_direction: FlexDirection::Column, width: Val::Px(330.0), row_gap: Val::Px(4.0), flex_shrink: 0.0, ..default() }).with_children(
            |c| {
                c.spawn((Detail::Number, Text::new(""), font(hud_font, 11.0, 800), TextColor(ACCENT)));
                c.spawn((Detail::Name, Text::new(""), font(hud_font, 26.0, 800), TextColor(TEXT)));
                c.spawn((Detail::Status, Text::new(""), font(hud_font, 13.0, 500), TextColor(TEXT_DIM)));
                c.spawn((
                    Node {
                        width: Val::Px(300.0),
                        height: Val::Px(6.0),
                        margin: UiRect::top(Val::Px(6.0)),
                        border_radius: BorderRadius::all(Val::Px(3.0)),
                        ..default()
                    },
                    BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.10)),
                ))
                .with_children(|bar| {
                    bar.spawn((
                        DetailFill,
                        Node { width: Val::Percent(0.0), height: Val::Percent(100.0), border_radius: BorderRadius::all(Val::Px(3.0)), ..default() },
                        BackgroundGradient::from(LinearGradient::to_right(vec![ColorStop::auto(ACCENT), ColorStop::auto(XP_COLOR)])),
                    ));
                });
            },
        );
        card.spawn(Node { flex_direction: FlexDirection::Column, row_gap: Val::Px(10.0), flex_grow: 1.0, ..default() }).with_children(|c| {
            c.spawn(Node { flex_direction: FlexDirection::Row, column_gap: Val::Px(10.0), flex_wrap: FlexWrap::Wrap, ..default() }).with_children(|rewards| {
                for (which, icon, color) in
                    [(Detail::Reward, "funds", Color::srgb(0.45, 0.9, 0.55)), (Detail::Points, "development", XP_COLOR), (Detail::Permits, "land", ACCENT)]
                {
                    rewards
                        .spawn((
                            Node {
                                flex_direction: FlexDirection::Row,
                                align_items: AlignItems::Center,
                                column_gap: Val::Px(8.0),
                                padding: UiRect::axes(Val::Px(12.0), Val::Px(7.0)),
                                border_radius: BorderRadius::all(Val::Px(9.0)),
                                ..default()
                            },
                            BackgroundColor(Color::srgba(0.02, 0.05, 0.10, 0.45)),
                        ))
                        .with_children(|chip| {
                            chip.spawn(icons::bundle(icon, 20.0, color));
                            chip.spawn((which, Text::new(""), font(hud_font, 13.0, 700), TextColor(TEXT)));
                        });
                }
            });
            c.spawn(UnlockList(None)).insert(Node {
                flex_direction: FlexDirection::Row,
                flex_wrap: FlexWrap::Wrap,
                column_gap: Val::Px(6.0),
                row_gap: Val::Px(6.0),
                ..default()
            });
        });
    });
}

fn tree(body: &mut ChildSpawnerCommands, hud_font: &HudFont, texts: &Texts, world: &sim_core::World) {
    let nodes = tree_nodes(world);
    let mut columns: Vec<u8> = nodes.iter().map(|n| n.milestone).collect();
    columns.sort_unstable();
    columns.dedup();
    let span = 100.0 / columns.len().max(1) as f32;
    let column_of = |m: u8| columns.iter().position(|c| *c == m).unwrap_or(0) as f32;
    // En-têtes de colonnes : le palier.
    body.spawn(Node { flex_direction: FlexDirection::Row, flex_shrink: 0.0, height: Val::Px(30.0), ..default() }).with_children(|head| {
        head.spawn(Node { width: Val::Px(LABEL_PX), flex_shrink: 0.0, ..default() });
        head.spawn(Node { flex_grow: 1.0, ..default() }).with_children(|cols| {
            for (i, m) in columns.iter().enumerate() {
                cols.spawn(Node {
                    position_type: PositionType::Absolute,
                    left: Val::Percent(i as f32 * span),
                    width: Val::Percent(span * CARD_SHARE),
                    flex_direction: FlexDirection::Column,
                    ..default()
                })
                .with_children(|c| {
                    c.spawn((Text::new(texts.format("progress-column", &[("number", Arg::from(*m))])), font(hud_font, 10.0, 800), TextColor(ACCENT)));
                    c.spawn((Text::new(texts.text(milestone_key(*m))), font(hud_font, 10.0, 500), TextColor(TEXT_DIM)));
                });
            }
        });
    });
    for group in ServiceGroup::ALL {
        let family: Vec<TreeNode> = nodes.iter().copied().filter(|n| n.group == group).collect();
        if family.is_empty() {
            continue;
        }
        let lane_of = lanes(&family);
        let count = lane_of.iter().max().map_or(1, |l| l + 1);
        body.spawn((
            Node {
                flex_direction: FlexDirection::Row,
                flex_shrink: 0.0,
                height: Val::Px(count as f32 * LANE_PX + 8.0),
                border: UiRect::top(Val::Px(1.0)),
                padding: UiRect::top(Val::Px(4.0)),
                ..default()
            },
            BorderColor::all(Color::srgba(0.45, 0.70, 1.0, 0.08)),
        ))
        .with_children(|row| {
            row.spawn(Node {
                width: Val::Px(LABEL_PX),
                flex_shrink: 0.0,
                height: Val::Px(LANE_PX),
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                column_gap: Val::Px(9.0),
                ..default()
            })
            .with_children(|label| {
                label
                    .spawn((
                        Node {
                            width: Val::Px(30.0),
                            height: Val::Px(30.0),
                            justify_content: JustifyContent::Center,
                            align_items: AlignItems::Center,
                            border_radius: BorderRadius::all(Val::Px(8.0)),
                            ..default()
                        },
                        BackgroundColor(Color::srgba(0.42, 0.76, 1.0, 0.16)),
                    ))
                    .with_children(|i| {
                        i.spawn(icons::bundle(group_icon(group), 20.0, ACCENT));
                    });
                label.spawn((Text::new(texts.text(group.message_key())), font(hud_font, 12.5, 700), TextColor(TEXT)));
            });
            row.spawn(Node { flex_grow: 1.0, ..default() }).with_children(|lanes_area| {
                let center = |lane: usize| Val::Px(lane as f32 * LANE_PX + LANE_PX * 0.5 - 1.0);
                // Tronc de la famille : du premier au dernier couloir à racine.
                let root_lanes: Vec<usize> = (0..count)
                    .filter(|&l| {
                        let first = (0..family.len()).filter(|&i| lane_of[i] == l).min_by_key(|&i| family[i].milestone);
                        first.is_some_and(|i| elbow(&family, &lane_of, i).is_none())
                    })
                    .collect();
                if let Some(&last) = root_lanes.iter().max() {
                    lanes_area.spawn((
                        Node {
                            position_type: PositionType::Absolute,
                            left: Val::Px(-10.0),
                            top: Val::Px(-4.0),
                            width: Val::Px(2.0),
                            height: Val::Px(last as f32 * LANE_PX + LANE_PX * 0.5 + 5.0),
                            ..default()
                        },
                        BackgroundColor(LINE),
                    ));
                }
                // Rails : chaque couloir relie ses nœuds dans l'ordre, depuis
                // le tronc ; un enfant d'un autre couloir arrive par un coude.
                let gap = span * (1.0 - CARD_SHARE);
                for lane in 0..count {
                    let mut members: Vec<usize> = (0..family.len()).filter(|&i| lane_of[i] == lane).collect();
                    members.sort_by_key(|&i| family[i].milestone);
                    let mut previous: Option<f32> = None;
                    for &i in &members {
                        let n = &family[i];
                        let left = column_of(n.milestone) * span;
                        match elbow(&family, &lane_of, i) {
                            Some(p) => {
                                let parent_lane = lane_of[p];
                                let from = column_of(family[p].milestone) * span + span * CARD_SHARE;
                                let mid = from + gap * 0.5;
                                line(lanes_area, n.action, Val::Percent(from), center(parent_lane), Val::Percent(gap * 0.5), Val::Px(2.0));
                                let (a, b) = (parent_lane.min(lane), parent_lane.max(lane));
                                line(lanes_area, n.action, Val::Percent(mid), center(a), Val::Px(2.0), Val::Px((b - a) as f32 * LANE_PX + 2.0));
                                line(lanes_area, n.action, Val::Percent(mid), center(lane), Val::Percent(left - mid), Val::Px(2.0));
                            }
                            None => match previous {
                                Some(from) => line(lanes_area, n.action, Val::Percent(from), center(lane), Val::Percent(left - from), Val::Px(2.0)),
                                None if n.parent.is_none() || family.iter().all(|o| Some(o.action) != n.parent.map(Action::Develop)) => {
                                    lanes_area.spawn((
                                        Link(n.action),
                                        Node {
                                            position_type: PositionType::Absolute,
                                            left: Val::Px(-10.0),
                                            top: center(lane),
                                            width: Val::Percent(left),
                                            height: Val::Px(2.0),
                                            ..default()
                                        },
                                        BackgroundColor(LINE),
                                    ));
                                }
                                None => {}
                            },
                        }
                        previous = Some(left + span * CARD_SHARE);
                    }
                }
                // Cartes par-dessus les traits.
                for (n, &lane) in family.iter().zip(&lane_of) {
                    node_card(
                        lanes_area,
                        hud_font,
                        texts,
                        n,
                        Val::Percent(column_of(n.milestone) * span),
                        Val::Px(lane as f32 * LANE_PX + 4.0),
                        Val::Percent(span * CARD_SHARE),
                    );
                }
            });
        });
    }
}

fn node_card(parent: &mut ChildSpawnerCommands, hud_font: &HudFont, texts: &Texts, n: &TreeNode, left: Val, top: Val, width: Val) {
    parent
        .spawn((
            HudButton { action: n.action, hovered: false },
            Node {
                position_type: PositionType::Absolute,
                left,
                top,
                width,
                height: Val::Px(LANE_PX - 8.0),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(2.0),
                padding: UiRect::axes(Val::Px(7.0), Val::Px(4.0)),
                border: UiRect::all(Val::Px(1.0)),
                border_radius: BorderRadius::all(Val::Px(9.0)),
                overflow: Overflow::clip(),
                ..default()
            },
            BackgroundColor(BUTTON),
            BorderColor::all(BUTTON_EDGE),
        ))
        .with_children(|card| {
            card.spawn(Node {
                flex_direction: FlexDirection::Row,
                justify_content: JustifyContent::SpaceBetween,
                align_items: AlignItems::Center,
                ..default()
            })
            .with_children(|top| {
                top.spawn((
                    NodeState(n.action),
                    icons::image(action_icon(n.action).unwrap_or("services"), TEXT),
                    Node { width: Val::Px(17.0), height: Val::Px(17.0), ..default() },
                ));
                top.spawn((NodeCost(n.action), Text::new(n.cost.to_string()), font(hud_font, 10.0, 800), TextColor(XP_COLOR)));
            });
            card.spawn((Text::new(texts.text(n.name)), font(hud_font, 10.0, 700), TextColor(TEXT), TextLayout::linebreak(LineBreak::WordOrCharacter)));
        });
}

/// Icône d'un déblocage.
fn feature_icon(feature: Feature) -> &'static str {
    match feature {
        Feature::Land => "land",
        Feature::Taxes => "budget",
        Feature::Roundabouts => "roundabout",
        Feature::PowerLines => "power_line",
        Feature::Dams => "dam",
        Feature::BusLines => "bus_line",
        Feature::TaxiStands => "taxi",
        Feature::CoachLines => "transport_group",
        Feature::TramLines => "tram",
        Feature::Railways => "rail",
        Feature::Metro => "metro",
        Feature::Ferries => "ferry",
        Feature::Flights => "plane",
        Feature::Freight => "container",
    }
}

fn unlock_chip(list: &mut ChildSpawnerCommands, hud_font: &HudFont, icon: &str, label: String) {
    list.spawn((
        Node {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            column_gap: Val::Px(6.0),
            padding: UiRect::axes(Val::Px(9.0), Val::Px(5.0)),
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(8.0)),
            ..default()
        },
        BackgroundColor(Color::srgba(0.10, 0.17, 0.28, 0.75)),
        BorderColor::all(BUTTON_EDGE),
    ))
    .with_children(|chip| {
        chip.spawn(icons::bundle(icon, 18.0, ACCENT));
        chip.spawn((Text::new(label), font(hud_font, 12.0, 600), TextColor(TEXT)));
    });
}

/// Palier montré dans la fiche : celui choisi, sinon le prochain.
fn shown_milestone(tools: &Tools, current: u8) -> u8 {
    tools.viewed_milestone.unwrap_or_else(|| (current + 1).min(MILESTONES as u8 - 1))
}

/// Tient la page à jour : frise, fiche, déblocages, état des nœuds.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn update_page(
    mut commands: Commands,
    sim: Res<Sim>,
    texts: Res<Texts>,
    tools: Res<Tools>,
    hud_font: Res<HudFont>,
    mut medals: Query<(&Medal, &HudButton, &mut BackgroundColor, &mut BorderColor, &mut BoxShadow), Without<Link>>,
    mut medal_texts: Query<(&MedalText, &mut Node), (Without<MedalCheck>, Without<TrackFill>, Without<DetailFill>, Without<HeaderFill>)>,
    mut medal_checks: Query<(&MedalCheck, &mut Node), (Without<MedalText>, Without<TrackFill>, Without<DetailFill>, Without<HeaderFill>)>,
    mut fills: ParamSet<(Query<&mut Node, With<TrackFill>>, Query<&mut Node, With<DetailFill>>, Query<&mut Node, With<HeaderFill>>)>,
    mut details: Query<(&Detail, &mut Text)>,
    mut lists: Query<(Entity, &mut UnlockList)>,
    mut costs: Query<(&NodeCost, &mut Text, &mut TextColor), Without<Detail>>,
    mut states: Query<(&NodeState, &mut ImageNode)>,
    mut links: Query<(&Link, &mut BackgroundColor), Without<Medal>>,
    mut cards: Query<(&HudButton, &mut BorderColor), (Without<Medal>, Without<CustomLook>)>,
    mut backdrops: Query<
        &mut Node,
        (With<PageBackdrop>, Without<MedalText>, Without<MedalCheck>, Without<TrackFill>, Without<DetailFill>, Without<HeaderFill>),
    >,
) {
    for mut node in &mut backdrops {
        let display = if tools.development_open { Display::Flex } else { Display::None };
        if node.display != display {
            node.display = display;
        }
    }
    if !tools.development_open {
        return;
    }
    let world = &sim.world;
    let Some(p) = world.progression() else { return };
    let current = p.milestone();
    let shown = shown_milestone(&tools, current);
    let number = |v: u64| text::number(&texts, v as i64);
    // --- frise
    for (medal, button, mut color, mut edge, mut shadow) in &mut medals {
        let m = medal.0;
        let (fill, border, glow) = if m <= current {
            (Color::srgb(0.16, 0.48, 0.92), ACCENT, 0.0)
        } else if m == current + 1 {
            (Color::srgba(0.98, 0.78, 0.32, 0.18), XP_COLOR, 10.0)
        } else {
            (Color::srgba(0.06, 0.10, 0.17, 0.95), Color::srgba(0.5, 0.65, 0.85, 0.35), 0.0)
        };
        let border = if m == shown {
            Color::WHITE
        } else if button.hovered {
            ACCENT
        } else {
            border
        };
        if color.0 != fill {
            color.0 = fill;
        }
        if edge.top != border {
            *edge = BorderColor::all(border);
        }
        let wanted = if glow > 0.0 || m == shown {
            BoxShadow::new(if m == shown { ACCENT.with_alpha(0.6) } else { XP_COLOR.with_alpha(0.5) }, Val::Px(0.0), Val::Px(0.0), Val::Px(1.0), Val::Px(12.0))
        } else {
            BoxShadow::default()
        };
        if *shadow != wanted {
            *shadow = wanted;
        }
    }
    let show = |node: &mut Node, visible: bool| {
        let display = if visible { Display::Flex } else { Display::None };
        if node.display != display {
            node.display = display;
        }
    };
    for (m, mut node) in &mut medal_texts {
        show(&mut node, m.0 > current);
    }
    for (m, mut node) in &mut medal_checks {
        show(&mut node, m.0 <= current);
    }
    let (from, next) = p.span();
    let share = next.map_or(1.0, |next| p.xp().saturating_sub(from) as f32 / (next - from).max(1) as f32).clamp(0.0, 1.0);
    let track = ((f32::from(current) + share) / (MILESTONES - 1) as f32 * 100.0).min(100.0);
    for mut node in &mut fills.p0() {
        node.width = Val::Percent(track);
    }
    for mut node in &mut fills.p2() {
        node.width = Val::Percent(share * 100.0);
    }
    // Jauge de la fiche : part du chemin vers le palier montré.
    let target = MILESTONE_XP[usize::from(shown)];
    let toward = if shown <= current { 1.0 } else { (p.xp() as f32 / target.max(1) as f32).clamp(0.0, 1.0) };
    for mut node in &mut fills.p1() {
        node.width = Val::Percent(toward * 100.0);
    }
    // --- textes
    let i = usize::from(shown);
    for (which, mut text) in &mut details {
        let value = match which {
            Detail::Current => texts.format("progress-current", &[("number", Arg::from(current)), ("name", Arg::from(texts.text(milestone_key(current))))]),
            Detail::Xp => next.map_or_else(
                || number(p.xp()),
                |next| texts.format("progression-xp-value", &[("xp", Arg::from(number(p.xp()))), ("next", Arg::from(number(next)))]),
            ),
            Detail::Number => texts.format("progress-milestone-number", &[("number", Arg::from(shown))]).to_uppercase(),
            Detail::Name => texts.text(milestone_key(shown)),
            Detail::Status if shown <= current => texts.text("progress-reached"),
            Detail::Status => texts.format("progress-requires", &[("xp", Arg::from(number(p.xp()))), ("next", Arg::from(number(target)))]),
            Detail::Reward => texts.format("progress-reward", &[("reward", Arg::from(text::money(&texts, MILESTONE_REWARD_CENTS[i])))]),
            Detail::Points => texts.format("progress-points", &[("points", Arg::from(MILESTONE_POINTS[i]))]),
            Detail::Permits => texts.format("progress-permits", &[("permits", Arg::from(MILESTONE_PERMITS[i]))]),
        };
        if text.0 != value {
            text.0 = value;
        }
    }
    // --- déblocages du palier montré (reconstruits au changement)
    for (entity, mut list) in &mut lists {
        if list.0 == Some(shown) {
            continue;
        }
        list.0 = Some(shown);
        let u = unlocks_under(shown, world.rules());
        let font_handle = HudFont(hud_font.0.clone());
        let mut entity_commands = commands.entity(entity);
        entity_commands.despawn_children();
        let texts = &texts;
        entity_commands.with_children(|chips| {
            chips.spawn((
                Text::new(texts.text("progress-unlocks").to_uppercase()),
                font(&font_handle, 10.0, 800),
                TextColor(TEXT_DIM),
                Node { align_self: AlignSelf::Center, margin: UiRect::right(Val::Px(4.0)), ..default() },
            ));
            if u.is_empty() {
                unlock_chip(chips, &font_handle, "land", texts.text("progression-permits-only"));
            }
            for f in &u.features {
                unlock_chip(chips, &font_handle, feature_icon(*f), texts.text(f.message_key()));
            }
            for r in &u.roads {
                let index = sim_core::RoadSpec::CATALOGUE.iter().position(|(_, s)| s == r).unwrap_or(0);
                unlock_chip(chips, &font_handle, action_icon(Action::Road(index)).unwrap_or("roads"), text::road_type(texts, *r));
            }
            for k in &u.services {
                unlock_chip(chips, &font_handle, group_icon(k.group()), texts.text(k.message_key()));
            }
            for up in &u.upgrades {
                unlock_chip(chips, &font_handle, group_icon(up.service().group()), texts.text(up.message_key()));
            }
        });
    }
    // --- nœuds de l'arbre
    let (_, available) = p.points();
    let state = |action: Action| -> (bool, bool) {
        match action {
            Action::Develop(k) => (p.developed(k), p.check_node(k).is_ok()),
            Action::Upgrade(u) => (p.upgraded(u), p.check_upgrade(u).is_ok()),
            _ => (false, false),
        }
    };
    for (cost, mut text, mut color) in &mut costs {
        let (done, _) = state(cost.0);
        let points = match cost.0 {
            Action::Develop(k) => k.node().map_or(0, |n| n.cost),
            Action::Upgrade(u) => u.cost(),
            _ => 0,
        };
        let (value, tint) = if done {
            ("✓".to_owned(), Color::WHITE)
        } else if points > available {
            (points.to_string(), TEXT_DIM)
        } else {
            (points.to_string(), XP_COLOR)
        };
        if text.0 != value {
            text.0 = value;
        }
        if color.0 != tint {
            color.0 = tint;
        }
    }
    for (node, mut image) in &mut states {
        let (done, _) = state(node.0);
        let wanted = if done { Color::WHITE } else { TEXT };
        if image.color != wanted {
            image.color = wanted;
        }
    }
    for (link, mut color) in &mut links {
        let (done, _) = state(link.0);
        let wanted = if done { LINE_DONE } else { LINE };
        if color.0 != wanted {
            color.0 = wanted;
        }
    }
    // Nœud achetable : liseré doré.
    for (button, mut edge) in &mut cards {
        if !matches!(button.action, Action::Develop(_) | Action::Upgrade(_)) {
            continue;
        }
        let (done, ready) = state(button.action);
        if ready && !done && !button.hovered {
            let gold = XP_COLOR.with_alpha(0.8);
            if edge.top != gold {
                *edge = BorderColor::all(gold);
            }
        }
    }
}

/// Molette sur la page : défilement (et pas de zoom).
pub(super) fn scroll_page(
    tools: Res<Tools>,
    scroll: Res<AccumulatedMouseScroll>,
    windows: Query<&Window>,
    mut areas: Query<(&mut ScrollPosition, &ComputedNode, &UiGlobalTransform), With<PageScroll>>,
) {
    if !tools.development_open || scroll.delta.y == 0.0 {
        return;
    }
    let Some(cursor) = windows.iter().next().and_then(Window::physical_cursor_position) else { return };
    let step = match scroll.unit {
        bevy::input::mouse::MouseScrollUnit::Line => 48.0,
        bevy::input::mouse::MouseScrollUnit::Pixel => 1.0,
    };
    for (mut position, node, transform) in &mut areas {
        if node.contains_point(*transform, cursor) {
            position.y = (position.y - scroll.delta.y * step).max(0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn children_follow_their_parent_and_lanes_never_overlap() {
        let world = crate::scene::large_map_world(sim_core::MapType::Plain, 1);
        let nodes = tree_nodes(&world);
        for group in ServiceGroup::ALL {
            let family: Vec<TreeNode> = nodes.iter().copied().filter(|n| n.group == group).collect();
            let lane_of = lanes(&family);
            for (i, a) in family.iter().enumerate() {
                for (j, b) in family.iter().enumerate() {
                    if i != j && lane_of[i] == lane_of[j] {
                        assert_ne!(a.milestone, b.milestone, "{group:?} : {} et {} se recouvrent", a.name, b.name);
                    }
                }
            }
            assert!(lane_of.iter().max().map_or(0, |l| l + 1) <= 3, "{group:?}");
            // Un coude ne croise aucune carte de son couloir.
            for i in 0..family.len() {
                if let Some(p) = elbow(&family, &lane_of, i) {
                    let (lo, hi) = (family[p].milestone, family[i].milestone);
                    assert!(
                        (0..family.len()).all(|o| o == i || lane_of[o] != lane_of[i] || family[o].milestone < lo || family[o].milestone > hi),
                        "{group:?} : {}",
                        family[i].name
                    );
                }
            }
        }
    }
}

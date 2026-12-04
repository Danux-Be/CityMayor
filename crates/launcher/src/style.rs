//! Le style du lanceur : celui des menus du jeu (`render::screens`), fond
//! sombre, texte clair, ambre pour l'accent, police Inter.

use std::sync::Arc;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};

pub const TEXT: Color32 = Color32::from_rgb(245, 247, 252);
pub const DIM: Color32 = Color32::from_rgb(178, 189, 204);
pub const FAINT: Color32 = Color32::from_rgb(118, 128, 142);
pub const ACCENT: Color32 = Color32::from_rgb(250, 184, 56);
pub const ACCENT_DARK: Color32 = Color32::from_rgb(28, 22, 10);
pub const OK: Color32 = Color32::from_rgb(110, 214, 140);
pub const WARN: Color32 = Color32::from_rgb(250, 184, 56);
pub const BAD: Color32 = Color32::from_rgb(255, 128, 115);
/// Fonds : barre de titre et colonne, cartes, contrôles.
pub const BACK: Color32 = Color32::from_rgb(12, 14, 18);
pub const SIDE: Color32 = Color32::from_rgb(17, 19, 24);
pub const CARD: Color32 = Color32::from_rgba_premultiplied(14, 16, 21, 225);
pub const CONTROL: Color32 = Color32::from_rgb(32, 36, 44);
pub const CONTROL_HOVER: Color32 = Color32::from_rgb(44, 49, 59);
pub const LINE: Color32 = Color32::from_rgb(42, 46, 55);

const INTER: &[u8] = include_bytes!("../../render/assets/fonts/InterVariable.ttf");

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert("inter".to_owned(), Arc::new(FontData::from_static(INTER)));
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        fonts.families.entry(family).or_default().insert(0, "inter".to_owned());
    }
    ctx.set_fonts(fonts);
    ctx.global_style_mut(|style| {
        style.visuals = egui::Visuals::dark();
        style.visuals.override_text_color = Some(TEXT);
        style.visuals.panel_fill = BACK;
        style.visuals.hyperlink_color = ACCENT;
        style.visuals.selection.bg_fill = ACCENT;
        style.spacing.item_spacing = vec2(8.0, 8.0);
        style.spacing.scroll.bar_width = 6.0;
    });
}

pub fn font(size: f32) -> FontId {
    FontId::proportional(size)
}

/// Texte posé à la main.
pub fn label(ui: &mut Ui, text: impl Into<String>, size: f32, color: Color32) -> Response {
    ui.label(egui::RichText::new(text.into()).font(font(size)).color(color))
}

/// Titre de section : petites capitales espacées.
pub fn section(ui: &mut Ui, text: &str) {
    ui.add_space(6.0);
    label(ui, text.to_uppercase(), 12.5, FAINT);
    ui.add_space(2.0);
}

/// Carte : panneau sombre translucide sur l'image de fond.
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, LINE))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(26, 22))
        .show(ui, add)
        .inner
}

/// Trait fin entre deux lignes.
pub fn separator(ui: &mut Ui) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, 9.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, LINE));
}

/// Ligne « libellé … contrôle » : le libellé à gauche, `right` aligné à droite.
pub fn row(ui: &mut Ui, title: &str, hint: Option<&str>, right: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(34.0);
        let r = label(ui, title, 15.0, TEXT);
        if let Some(hint) = hint {
            r.on_hover_text(hint);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), right);
    });
}

/// Bouton plein, ambre.
pub fn primary(ui: &mut Ui, text: &str, size: Vec2, enabled: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    let fill = if !enabled {
        Color32::from_rgb(80, 72, 52)
    } else if response.is_pointer_button_down_on() {
        Color32::from_rgb(222, 160, 40)
    } else if response.hovered() {
        Color32::from_rgb(255, 200, 90)
    } else {
        ACCENT
    };
    ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
    let size = (size.y * 0.42).clamp(13.0, 26.0);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, font(size), if enabled { ACCENT_DARK } else { FAINT });
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// Bouton sombre.
pub fn secondary(ui: &mut Ui, text: &str) -> Response {
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font(14.5), TEXT);
    let size = vec2(galley.size().x + 30.0, 34.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let fill = if response.hovered() { CONTROL_HOVER } else { CONTROL };
    ui.painter().rect(rect, CornerRadius::same(6), fill, Stroke::new(1.0, LINE), StrokeKind::Inside);
    ui.painter().galley(rect.center() - galley.size() * 0.5, galley, TEXT);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Interrupteur.
pub fn toggle(ui: &mut Ui, on: &mut bool) -> Response {
    let size = vec2(38.0, 21.0);
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let t = ui.ctx().animate_bool(response.id, *on);
    let fill = lerp(CONTROL, ACCENT, t);
    ui.painter().rect_filled(rect, CornerRadius::same(11), fill);
    let x = egui::lerp(rect.left() + 10.5..=rect.right() - 10.5, t);
    ui.painter().circle_filled(pos2(x, rect.center().y), 7.5, if *on { ACCENT_DARK } else { DIM });
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Choix parmi quelques valeurs, côte à côte ; rend le nouvel indice choisi.
pub fn segmented(ui: &mut Ui, options: &[String], selected: usize, marked: Option<usize>) -> Option<usize> {
    let galleys: Vec<_> = options.iter().map(|o| ui.painter().layout_no_wrap(o.clone(), font(14.0), TEXT)).collect();
    let widths: Vec<f32> = galleys.iter().map(|g| g.size().x + 26.0).collect();
    let size = vec2(widths.iter().sum::<f32>() + 6.0, 36.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect(rect, CornerRadius::same(7), BACK, Stroke::new(1.0, LINE), StrokeKind::Inside);
    let mut x = rect.left() + 3.0;
    let mut chosen = None;
    for (k, (galley, w)) in galleys.into_iter().zip(widths).enumerate() {
        let cell = Rect::from_min_size(pos2(x, rect.top() + 3.0), vec2(w, rect.height() - 6.0));
        x += w;
        let response = ui.interact(cell, ui.scope_id().with(("segment", k, options.len())), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if k == selected {
            ui.painter().rect_filled(cell, CornerRadius::same(5), Color32::from_rgb(64, 70, 84));
        } else if response.hovered() {
            ui.painter().rect_filled(cell, CornerRadius::same(5), CONTROL);
        }
        let color = if k == selected { TEXT } else { DIM };
        ui.painter().galley(cell.center() - galley.size() * 0.5, galley, color);
        if marked == Some(k) {
            ui.painter().circle_filled(pos2(cell.right() - 6.0, cell.top() + 6.0), 3.0, ACCENT);
        }
        if response.clicked() {
            chosen = Some(k);
        }
    }
    chosen.filter(|k| *k != selected)
}

/// Petites icônes dessinées au trait (la police n'en a pas).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Home,
    Screen,
    Download,
    Sliders,
    Minimise,
    Maximise,
    Close,
}

pub fn icon(painter: &egui::Painter, icon: Icon, c: egui::Pos2, color: Color32) {
    let s = Stroke::new(1.6, color);
    let p = |x: f32, y: f32| pos2(c.x + x, c.y + y);
    match icon {
        Icon::Home => {
            painter.line(vec![p(-8.0, -0.5), p(0.0, -7.5), p(8.0, -0.5)], s);
            painter.line(vec![p(-5.5, -2.5), p(-5.5, 7.0), p(5.5, 7.0), p(5.5, -2.5)], s);
            painter.line(vec![p(-1.8, 7.0), p(-1.8, 2.5), p(1.8, 2.5), p(1.8, 7.0)], s);
        }
        Icon::Screen => {
            painter.rect_stroke(Rect::from_min_max(p(-8.5, -6.5), p(8.5, 4.5)), CornerRadius::same(2), s, StrokeKind::Middle);
            painter.line_segment([p(-4.0, 8.0), p(4.0, 8.0)], s);
            painter.line_segment([p(0.0, 4.5), p(0.0, 8.0)], s);
        }
        Icon::Download => {
            painter.line_segment([p(0.0, -8.0), p(0.0, 3.0)], s);
            painter.line(vec![p(-4.5, -1.5), p(0.0, 3.0), p(4.5, -1.5)], s);
            painter.line(vec![p(-8.0, 3.5), p(-8.0, 7.5), p(8.0, 7.5), p(8.0, 3.5)], s);
        }
        Icon::Sliders => {
            for (y, x) in [(-5.0, 3.0), (0.0, -3.0), (5.0, 1.5)] {
                painter.line_segment([p(-8.0, y), p(8.0, y)], s);
                painter.circle(p(x, y), 2.4, Color32::from_rgb(17, 19, 24), s);
            }
        }
        Icon::Minimise => {
            painter.line_segment([p(-5.0, 0.0), p(5.0, 0.0)], Stroke::new(1.2, color));
        }
        Icon::Maximise => {
            painter.rect_stroke(Rect::from_min_max(p(-5.0, -5.0), p(5.0, 5.0)), CornerRadius::ZERO, Stroke::new(1.2, color), StrokeKind::Middle);
        }
        Icon::Close => {
            let s = Stroke::new(1.2, color);
            painter.line_segment([p(-5.0, -5.0), p(5.0, 5.0)], s);
            painter.line_segment([p(-5.0, 5.0), p(5.0, -5.0)], s);
        }
    }
}

/// Élément de la colonne de navigation.
pub fn nav_item(ui: &mut Ui, glyph: Icon, text: &str, selected: bool, dot: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::click());
    if selected {
        ui.painter().rect(rect, CornerRadius::same(7), Color32::from_rgb(30, 27, 18), Stroke::new(1.0, ACCENT), StrokeKind::Inside);
    } else if response.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(7), CONTROL);
    }
    let color = if selected { TEXT } else { DIM };
    icon(ui.painter(), glyph, pos2(rect.left() + 24.0, rect.center().y), if selected { ACCENT } else { DIM });
    ui.painter().text(pos2(rect.left() + 44.0, rect.center().y), Align2::LEFT_CENTER, text, font(15.5), color);
    if dot {
        ui.painter().circle_filled(pos2(rect.right() - 16.0, rect.center().y), 4.0, ACCENT);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Barre d'avancement.
pub fn progress_bar(ui: &mut Ui, fraction: Option<f32>, width: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 6.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(3), CONTROL);
    let (from, to) = match fraction {
        Some(f) => (0.0, f.clamp(0.0, 1.0)),
        // Sans durée connue : un segment qui va et vient.
        None => {
            let t = (ui.input(|i| i.time) as f32 * 0.6).fract();
            ((t * 1.3 - 0.3).max(0.0), (t * 1.3).min(1.0))
        }
    };
    let bar = Rect::from_x_y_ranges(egui::lerp(rect.x_range(), from)..=egui::lerp(rect.x_range(), to), rect.y_range());
    ui.painter().rect_filled(bar, CornerRadius::same(3), ACCENT);
}

pub fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    let mix = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgba_premultiplied(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()), mix(a.a(), b.a()))
}

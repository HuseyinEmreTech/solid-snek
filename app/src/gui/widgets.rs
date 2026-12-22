//! Pencerenin kendi denetimleri. Hepsi klavyeyle gezilir ve ekran okuyucuda adıyla okunur.

use eframe::egui::accesskit::Role;
use eframe::egui::{
    Align2, Button, Color32, CornerRadius, FontId, Rect, Response, RichText, Sense, Stroke,
    StrokeKind, Ui, WidgetInfo, color_picker, pos2, vec2,
};

use crate::preview::{self, Light};
use crate::theme;

/// Hazır renkler: ışıkta birbirinden net ayrılanlar.
const SWATCHES: [([u8; 3], &str); 8] = [
    ([0xFF, 0xFF, 0xFF], "#FFFFFF"),
    ([0xFF, 0x00, 0x00], "#FF0000"),
    ([0xFF, 0x5A, 0x00], "#FF5A00"),
    ([0xFF, 0xD0, 0x00], "#FFD000"),
    ([0x00, 0xFF, 0x00], "#00FF00"),
    ([0x00, 0xE5, 0xFF], "#00E5FF"),
    ([0x00, 0x00, 0xFF], "#0000FF"),
    ([0xB0, 0x00, 0xFF], "#B000FF"),
];

pub fn focus_ring(ui: &Ui, response: &Response, rect: Rect, radius: u8) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(2.0),
            CornerRadius::same(radius + 2),
            Stroke::new(2.0, theme::YELLOW),
            StrokeKind::Outside,
        );
    }
}

pub fn rail_item(ui: &mut Ui, selected: bool, title: &str, hint: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(Role::Button, true, selected, format!("{title}, {hint}"))
    });
    let (fill, ink, muted) = if selected {
        (theme::INK, theme::INK_ON_LIGHT, theme::INK_ON_LIGHT)
    } else if response.hovered() {
        (theme::RAIL_HOVER, theme::INK, theme::INK)
    } else {
        (Color32::TRANSPARENT, theme::INK, theme::MUTED)
    };
    let painter = ui.painter_at(rect.expand(6.0));
    painter.rect_filled(rect, 8.0, fill);
    let text = rect.shrink2(vec2(12.0, 10.0));
    // Uzun cihaz adı çubuktan taşmasın, sonuna üç nokta gelsin.
    let mut job =
        eframe::egui::text::LayoutJob::simple_singleline(title.to_owned(), theme::bold(16.0), ink);
    job.wrap = eframe::egui::text::TextWrapping::truncate_at_width(text.width());
    painter.galley(text.left_top(), painter.layout_job(job), ink);
    painter.text(
        text.left_bottom(),
        Align2::LEFT_BOTTOM,
        hint,
        FontId::new(13.5, theme::body()),
        muted,
    );
    focus_ring(ui, &response, rect, 8);
    response
}

pub fn tab(ui: &mut Ui, selected: bool, label: &str) -> bool {
    let ink = if selected { theme::INK } else { theme::MUTED };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), theme::bold(17.0), ink);
    let (rect, response) = ui.allocate_exact_size(galley.size() + vec2(4.0, 16.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Tab, true, selected, label));
    let ink = if response.hovered() { theme::INK } else { ink };
    ui.painter()
        .galley_with_override_text_color(rect.min + vec2(2.0, 6.0), galley, ink);
    if selected {
        let line = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 3.0), rect.max);
        ui.painter().rect_filled(line, 1.5, theme::YELLOW);
    }
    focus_ring(ui, &response, rect, 4);
    response.clicked()
}

/// Seçenek düğmesi; seçiliyken açık zeminlidir.
pub fn chip(ui: &mut Ui, selected: bool, label: &str) -> bool {
    ui.add(Button::new(label).selected(selected)).clicked()
}

/// `ground` karonun durduğu zeminin rengidir.
pub fn tile(
    ui: &mut Ui,
    width: f32,
    selected: bool,
    label: &str,
    light: &Light<'_>,
    ground: Color32,
) -> Response {
    const HEIGHT: f32 = 68.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width, HEIGHT + 26.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, selected, label));
    let bars = Rect::from_min_size(rect.min, vec2(width, HEIGHT));
    let live = selected || response.hovered();
    let light = Light {
        time: light.time.filter(|_| live),
        ..*light
    };
    if live && light.time.is_some() && light.moves() {
        ui.ctx().request_repaint_after(super::FRAME);
    }
    preview::raster_tile(ui.painter(), bars, &light, ground);
    if selected {
        ui.painter().rect_stroke(
            bars.expand(3.0),
            8.0,
            Stroke::new(3.0, theme::INK),
            StrokeKind::Middle,
        );
    } else if response.hovered() {
        ui.painter().rect_stroke(
            bars,
            6.0,
            Stroke::new(1.5, theme::MUTED),
            StrokeKind::Outside,
        );
    }
    let (font, ink) = if selected {
        (theme::bold(14.5), theme::INK)
    } else {
        (FontId::new(14.5, theme::body()), theme::INK)
    };
    ui.painter()
        .text(rect.left_bottom(), Align2::LEFT_BOTTOM, label, font, ink);
    focus_ring(ui, &response, bars.expand(3.0), 8);
    response
}

/// Hazır renkler ve istenen her rengi veren seçici. Renk değiştiyse doğru döner.
pub fn color_field(ui: &mut Ui, label: &str, color: &mut [u8; 3]) -> bool {
    let before = *color;
    // Etiket ve renkler tek satırda kalan bir bütündür.
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let name = ui.label(label);
        ui.scope(|ui| {
            ui.spacing_mut().interact_size = vec2(40.0, 28.0);
            color_picker::color_edit_button_srgb(ui, color).labelled_by(name.id);
        });
        for (swatch, name) in SWATCHES {
            let (rect, response) = ui.allocate_exact_size(vec2(20.0, 28.0), Sense::click());
            let selected = *color == swatch;
            response.widget_info(|| WidgetInfo::selected(Role::Button, true, selected, name));
            let [r, g, b] = swatch;
            ui.painter()
                .rect_filled(rect, 5.0, Color32::from_rgb(r, g, b));
            if selected || response.hovered() {
                let width = if selected { 2.5 } else { 1.5 };
                ui.painter().rect_stroke(
                    rect.expand(1.0),
                    6.0,
                    Stroke::new(width, theme::INK),
                    StrokeKind::Outside,
                );
            }
            focus_ring(ui, &response, rect.expand(2.0), 7);
            if response.clicked() {
                *color = swatch;
            }
        }
    });
    *color != before
}

pub fn switch(ui: &mut Ui, on: &mut bool, label: &str, hint: &str) -> Response {
    let text_width = ui.available_width() - 24.0;
    let hint = ui.painter().layout(
        hint.to_owned(),
        FontId::new(13.5, theme::body()),
        theme::MUTED,
        text_width,
    );
    let size = vec2(ui.available_width(), 24.0 + 24.0 + hint.size().y);
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| WidgetInfo::selected(Role::Switch, true, *on, label));
    if response.hovered() {
        ui.painter().rect_filled(rect, 8.0, theme::RAIL_HOVER);
    }
    let inner = rect.shrink(12.0);
    ui.painter().text(
        inner.left_top(),
        Align2::LEFT_TOP,
        label,
        theme::bold(15.0),
        theme::INK,
    );
    let track = Rect::from_min_size(
        pos2(inner.right() - 38.0, inner.top() - 1.0),
        vec2(38.0, 20.0),
    );
    let (fill, knob, x) = if *on {
        (theme::INK, theme::INK_ON_LIGHT, track.right() - 10.0)
    } else {
        (theme::GROUND, theme::MUTED, track.left() + 10.0)
    };
    ui.painter().rect_filled(track, 10.0, fill);
    ui.painter()
        .circle_filled(pos2(x, track.center().y), 6.5, knob);
    ui.painter()
        .galley(inner.left_top() + vec2(0.0, 26.0), hint, theme::MUTED);
    focus_ring(ui, &response, rect, 8);
    response
}

pub fn heading(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(theme::bold(18.0)));
}

pub fn hint(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).color(theme::MUTED));
}

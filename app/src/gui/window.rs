//! Pencere çerçevesinin yerini tutan şerit: sürükleme, boyutlandırma ve pencere düğmeleri.

use eframe::egui::accesskit::Role;
use eframe::egui::{
    Color32, Context, CursorIcon, Frame, Id, Panel, PointerButton, Pos2, Rect, ResizeDirection,
    Response, Sense, Stroke, StrokeKind, Ui, ViewportCommand, WidgetInfo, vec2,
};

use super::widgets::focus_ring;
use crate::lang::t;
use crate::theme;

const BAR_HEIGHT: f32 = 34.0;
const BUTTON_WIDTH: f32 = 46.0;
const EDGE: f32 = 5.0;
/// Köşeden tutmak kenardan zordur, payı daha geniştir.
const CORNER: f32 = 14.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Glyph {
    Minimize,
    Maximize,
    Restore,
    Close,
}

pub fn title_bar(ui: &mut Ui) {
    Panel::top("window")
        .exact_size(BAR_HEIGHT)
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::new().fill(theme::GROUND))
        .show(ui, |ui| {
            let bar = ui.max_rect();
            drag_area(ui, bar, "window-bar");
            let maximized = maximized(ui.ctx());
            let buttons = [
                (
                    Glyph::Minimize,
                    t("Simge durumuna küçült", "Minimize"),
                    ViewportCommand::Minimized(true),
                ),
                if maximized {
                    (
                        Glyph::Restore,
                        t("Önceki boyuta getir", "Restore"),
                        ViewportCommand::Maximized(false),
                    )
                } else {
                    (
                        Glyph::Maximize,
                        t("Ekranı kapla", "Maximize"),
                        ViewportCommand::Maximized(true),
                    )
                },
                (Glyph::Close, t("Kapat", "Close"), ViewportCommand::Close),
            ];
            let left = bar.right() - BUTTON_WIDTH * buttons.len() as f32;
            for (index, (glyph, label, command)) in buttons.into_iter().enumerate() {
                let corner = Pos2::new(left + BUTTON_WIDTH * index as f32, bar.top());
                let rect = Rect::from_min_size(corner, vec2(BUTTON_WIDTH, bar.height()));
                if button(ui, rect, glyph, label).clicked() {
                    ui.ctx().send_viewport_cmd(command);
                }
            }
        });
}

/// Pencereyi taşıyan boş alan; çift tıklama ekranı kaplatır.
pub fn drag_area(ui: &Ui, rect: Rect, id: &str) {
    let response = ui.interact(rect, Id::unique(id), Sense::click_and_drag());
    if response.double_clicked() {
        let maximized = maximized(ui.ctx());
        ui.ctx()
            .send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    } else if response.drag_started_by(PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        // Bırakma olayı pencere yöneticisinde kalır; sürükleme burada bitmezse bir daha başlamaz.
        ui.ctx().stop_dragging();
    }
}

/// Kenarlardan boyutlandırma. İmleci denetimlerin seçtiğinin üstüne yazsın diye en son çağrılır.
pub fn resize_edges(ctx: &Context) {
    if maximized(ctx) {
        return;
    }
    let (pointer, pressed) =
        ctx.input(|input| (input.pointer.hover_pos(), input.pointer.primary_pressed()));
    let Some((direction, cursor)) = pointer.and_then(|at| edge(ctx.content_rect(), at)) else {
        return;
    };
    if pressed {
        ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
        ctx.stop_dragging();
    }
    // Kaydırıcı sürüklenirken kenara gelen imleç değişmesin.
    if ctx.dragged_id().is_none() {
        ctx.set_cursor_icon(cursor);
    }
}

fn edge(window: Rect, at: Pos2) -> Option<(ResizeDirection, CursorIcon)> {
    use ResizeDirection as To;
    if !window.contains(at) || window.shrink(EDGE).contains(at) {
        return None;
    }
    let north = at.y - window.top() < CORNER;
    let south = window.bottom() - at.y < CORNER;
    let west = at.x - window.left() < CORNER;
    let east = window.right() - at.x < CORNER;
    Some(match (north, south, west, east) {
        (true, _, true, _) => (To::NorthWest, CursorIcon::ResizeNorthWest),
        (true, _, _, true) => (To::NorthEast, CursorIcon::ResizeNorthEast),
        (_, true, true, _) => (To::SouthWest, CursorIcon::ResizeSouthWest),
        (_, true, _, true) => (To::SouthEast, CursorIcon::ResizeSouthEast),
        (true, ..) => (To::North, CursorIcon::ResizeNorth),
        (_, true, ..) => (To::South, CursorIcon::ResizeSouth),
        (_, _, true, _) => (To::West, CursorIcon::ResizeWest),
        _ => (To::East, CursorIcon::ResizeEast),
    })
}

fn maximized(ctx: &Context) -> bool {
    ctx.input(|input| input.viewport().maximized.unwrap_or(false))
}

fn button(ui: &Ui, rect: Rect, glyph: Glyph, label: &str) -> Response {
    let response = ui.interact(rect, Id::unique(("window-button", label)), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    let (fill, ink) = match (response.hovered(), glyph) {
        (true, Glyph::Close) => (theme::WARNING, theme::INK_ON_LIGHT),
        (true, _) => (theme::CONTROL, theme::INK),
        (false, _) => (Color32::TRANSPARENT, theme::MUTED),
    };
    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, fill);
    let stroke = Stroke::new(1.5, ink);
    let shape = Rect::from_center_size(rect.center(), vec2(10.0, 10.0));
    let square = |rect: Rect| painter.rect_stroke(rect, 1.0, stroke, StrokeKind::Middle);
    match glyph {
        Glyph::Minimize => {
            painter.line_segment([shape.left_center(), shape.right_center()], stroke);
        }
        Glyph::Maximize => {
            square(shape);
        }
        Glyph::Restore => {
            let back = Rect::from_min_max(shape.min + vec2(3.0, 0.0), shape.max - vec2(0.0, 3.0));
            painter.line_segment([back.left_top(), back.right_top()], stroke);
            painter.line_segment([back.right_top(), back.right_bottom()], stroke);
            square(Rect::from_min_max(
                shape.min + vec2(0.0, 3.0),
                shape.max - vec2(3.0, 0.0),
            ));
        }
        Glyph::Close => {
            painter.line_segment([shape.left_top(), shape.right_bottom()], stroke);
            painter.line_segment([shape.right_top(), shape.left_bottom()], stroke);
        }
    }
    focus_ring(ui, &response, rect.shrink(4.0), 2);
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Event, Modifiers, RawInput, ViewportId, pos2};

    #[test]
    fn only_the_rim_resizes_and_corners_go_both_ways() {
        let window = Rect::from_min_size(Pos2::ZERO, vec2(900.0, 620.0));
        let at = |x, y| edge(window, pos2(x, y)).map(|(direction, _)| direction);
        assert_eq!(at(450.0, 300.0), None);
        assert_eq!(at(10.0, 10.0), None);
        assert_eq!(at(1.0, 300.0), Some(ResizeDirection::West));
        assert_eq!(at(899.0, 300.0), Some(ResizeDirection::East));
        assert_eq!(at(450.0, 1.0), Some(ResizeDirection::North));
        assert_eq!(at(450.0, 619.0), Some(ResizeDirection::South));
        assert_eq!(at(899.0, 610.0), Some(ResizeDirection::SouthEast));
        assert_eq!(at(2.0, 2.0), Some(ResizeDirection::NorthWest));
    }

    /// Taşıma başlayınca fareyi pencere yöneticisi alır, bırakma olayı uygulamaya gelmez.
    #[test]
    fn the_window_can_be_dragged_again_without_a_release() {
        let ctx = Context::default();
        let bar = Rect::from_min_size(Pos2::ZERO, vec2(400.0, 34.0));
        let press = Event::PointerButton {
            pos: pos2(100.0, 15.0),
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        };
        let mut time = 0.0;
        let mut frame = |event: Option<Event>| {
            time += 0.1;
            let input = RawInput {
                time: Some(time),
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0))),
                events: event.into_iter().collect(),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| drag_area(ui, bar, "bar"));
            output.textures_delta.clear();
            output.viewport_output[&ViewportId::ROOT]
                .commands
                .iter()
                .filter(|command| **command == ViewportCommand::StartDrag)
                .count()
        };
        for _ in 0..2 {
            let started: usize = [
                None,
                Some(Event::PointerMoved(pos2(100.0, 15.0))),
                Some(press.clone()),
                Some(Event::PointerMoved(pos2(130.0, 15.0))),
                Some(Event::PointerGone),
                None,
            ]
            .into_iter()
            .map(&mut frame)
            .sum();
            assert_eq!(started, 1);
        }
    }
}

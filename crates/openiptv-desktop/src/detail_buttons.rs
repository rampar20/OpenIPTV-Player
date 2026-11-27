//! The round buttons of a movie or series page (#66). Each shows only its icon until it is the
//! active one, when its word slides out to the right and pushes the rest along. The active one is
//! the one the keyboard is on, as on a TV (`RevealButton`), or the one the pointer last rested on.
//! That one stays open until the pointer reaches another button or leaves the row: closing as the
//! pointer left it slid the next button away from the pointer on its way there.

use eframe::egui::{self, Color32, FontId, Pos2, Sense, Stroke, Vec2};

use crate::{assets, catalog_view, nav, theme};

pub enum Icon {
    Play,
    Restart,
    /// Struck through until the title is watched, then teal.
    Eye(bool),
    Favourite(bool),
    Lock(bool),
    Check(bool),
}

const ROUND_FILL: Color32 = Color32::from_rgb(32, 42, 64);
const ROUND_HOVER: Color32 = Color32::from_rgb(45, 55, 72);
const TEAL_HOVER: Color32 = Color32::from_rgb(0, 150, 150);
/// The row's height: the smaller Restart button sits in its middle.
pub const ROW: f32 = 44.0;

fn pointed_id() -> egui::Id {
    egui::Id::new("detail-buttons-pointed")
}

/// After the row: once the pointer is off it, no button stays open for the pointer.
pub fn end_row(ctx: &egui::Context, row: egui::Rect) {
    let inside = ctx.pointer_hover_pos().is_some_and(|pos| row.expand(6.0).contains(pos));
    if !inside && ctx.data(|data| data.get_temp::<egui::Id>(pointed_id()).is_some()) {
        ctx.data_mut(|data| data.remove::<egui::Id>(pointed_id()));
        ctx.request_repaint();
    }
}

/// A round button whose label slides out while it has the keyboard's focus or the pointer.
pub fn reveal_button(ui: &mut egui::Ui, id: egui::Id, label: &str, icon: Icon, primary: bool, small: bool) -> egui::Response {
    let size = if small { 34.0 } else { ROW };
    let ctx = ui.ctx().clone();
    let pointed = ctx.data(|data| data.get_temp::<egui::Id>(pointed_id())) == Some(id);
    let active = ctx.memory(|memory| memory.has_focus(id)) || pointed;
    let open = ctx.animate_bool_with_time(id.with("reveal"), active, 0.16);
    let words = crate::tr::galley(ui, label, FontId::proportional(15.0), Color32::WHITE.gamma_multiply(open));
    let width = size + (words.size().x + 18.0) * open;
    let (slot, _) = ui.allocate_exact_size(Vec2::new(width, ROW), Sense::hover());
    let rect = egui::Rect::from_min_size(Pos2::new(slot.left(), slot.center().y - size / 2.0), Vec2::new(width, size));
    let response = ui.interact(rect, id, Sense::click());
    let hovered = response.hovered();
    if hovered && !pointed {
        ctx.data_mut(|data| data.insert_temp(pointed_id(), id));
        ctx.request_repaint();
    }
    let lit = hovered || response.has_focus();
    let fill = match (primary, lit) {
        (true, true) => TEAL_HOVER,
        (true, false) => theme::TEAL,
        (false, true) => ROUND_HOVER,
        (false, false) => ROUND_FILL,
    };
    let painter = ui.painter().with_clip_rect(rect.expand(1.0));
    painter.rect_filled(rect, size / 2.0, fill);
    let center = Pos2::new(rect.left() + size / 2.0, rect.center().y);
    paint_icon(ui, &painter, &icon, center);
    if open > 0.0 {
        painter.galley(Pos2::new(rect.left() + size - 2.0, rect.center().y - words.size().y / 2.0), words, Color32::WHITE);
    }
    nav::pill_ring(ui, &response);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    response
}

fn paint_icon(ui: &egui::Ui, painter: &egui::Painter, icon: &Icon, c: Pos2) {
    let white = Color32::WHITE;
    let at = |x: f32, y: f32| c + Vec2::new(x, y);
    match *icon {
        Icon::Play => {
            painter.add(egui::Shape::convex_polygon(vec![at(-4.0, -8.0), at(9.0, 0.0), at(-4.0, 8.0)], white, Stroke::NONE));
        }
        Icon::Restart => {
            // Anticlockwise from the top left, round the bottom, to the top, with an arrowhead
            // there pointing left, the way it goes.
            let radius = 7.0;
            let points: Vec<Pos2> = (0..=40)
                .map(|step| {
                    let angle = (210.0 - 300.0 * step as f32 / 40.0).to_radians();
                    at(radius * angle.cos(), radius * angle.sin())
                })
                .collect();
            let line = Stroke::new(1.8_f32, white);
            painter.add(egui::Shape::line(points, line));
            let tip = at(-1.4, -radius);
            painter.add(egui::Shape::line(vec![tip + Vec2::new(2.8, -2.8), tip, tip + Vec2::new(2.8, 2.8)], line));
            painter.add(egui::Shape::convex_polygon(vec![at(-1.8, -3.2), at(3.4, 0.0), at(-1.8, 3.2)], white, Stroke::NONE));
        }
        Icon::Eye(watched) => {
            let color = if watched { theme::TEAL } else { white };
            let curve = |control: f32| -> Vec<Pos2> {
                (0..=16)
                    .map(|step| {
                        let t = step as f32 / 16.0;
                        // A quadratic curve from (-10, 0) to (10, 0) pulled towards (0, control).
                        let x = -10.0 * (1.0 - t) * (1.0 - t) + 10.0 * t * t;
                        let y = 2.0 * (1.0 - t) * t * control;
                        at(x, y)
                    })
                    .collect()
            };
            let line = Stroke::new(1.8_f32, color);
            painter.add(egui::Shape::line(curve(-11.0), line));
            painter.add(egui::Shape::line(curve(11.0), line));
            painter.circle_filled(c, 3.4, color);
            if !watched {
                painter.line_segment([at(-7.5, -8.5), at(7.5, 8.5)], line);
            }
        }
        Icon::Favourite(on) => assets::paint_tinted_icon(ui, "Favorites", c, 21.0, if on { theme::TEAL } else { white }),
        Icon::Lock(on) => catalog_view::paint_padlock(painter, c, 24.0, if on { theme::TEAL } else { white }),
        Icon::Check(on) => {
            let tick = egui::Rect::from_center_size(c, Vec2::splat(18.0));
            if on {
                painter.rect_filled(tick, 4.0, theme::TEAL);
                let points = [tick.left_center() + Vec2::new(4.0, 0.0), tick.center_bottom() + Vec2::new(-1.5, -4.5), tick.right_top() + Vec2::new(-4.0, 4.5)];
                painter.line(points.to_vec(), Stroke::new(2.0_f32, white));
            } else {
                painter.rect_stroke(tick, 4.0, Stroke::new(1.5_f32, theme::TEXT_MUTED), egui::StrokeKind::Inside);
            }
        }
    }
}

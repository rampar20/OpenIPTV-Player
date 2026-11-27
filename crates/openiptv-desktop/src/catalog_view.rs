use std::collections::HashSet;

use eframe::egui::{self, Color32, CornerRadius, Sense, Stroke, Vec2};
use crate::tr::{tf, tr, AddSizedFit, RichText};
use openiptv_core::settings::CategoryMove;
use openiptv_core::{CatalogItem, ItemKind};

pub use openiptv_core::browse::{build_browse_index, neighbour, order_titles, IndexedCategory, TitleOrder, TitleSort};

use crate::assets;
use crate::nav;
use crate::parental::Locks;
use crate::theme::{self, CARD_EDGE, SURFACE_RAISED, TEAL, TEXT, TEXT_MUTED};

pub const CARD_SIZE: Vec2 = Vec2::new(156.0, 248.0);
pub const POSTER_SIZE: Vec2 = Vec2::new(156.0, 220.0);
pub const CARD_GAP: f32 = 12.0;
pub const LIST_ROW_H: f32 = 76.0;
pub const LIST_POSTER: Vec2 = Vec2::new(48.0, 64.0);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Grid,
    List,
}

/// What a favourite's reorder buttons asked for: its id, and the step.
pub type FavouriteMove = Option<(String, CategoryMove)>;

/// Which favourite's reorder panel is open, and whether its first button should take the
/// highlight, as when it was opened from the keyboard or a remote.
fn reorder_open_id() -> egui::Id {
    egui::Id::new("favourite-reorder-open")
}

/// A favourite's down, up, and to-the-top buttons, folded into a handle at the right end of its
/// row so they take no room from the title. Pressing the handle opens them over the row's end,
/// and they fold away again once the mouse and the highlight leave them. `moved` gets the step.
fn reorder_panel(ui: &mut egui::Ui, row: egui::Rect, id: &str, index: usize, last: usize, moved: &mut FavouriteMove) {
    use crate::settings::{arrow_button, RowGlyph};
    let open = ui.ctx().data(|data| data.get_temp::<(String, bool)>(reorder_open_id()));
    let inset = 4.0;
    let Some((_, focus_first)) = open.filter(|(open, _)| open == id) else {
        // Folded: a tab with an up and a down arrow, which reads as something to press.
        let handle = egui::Rect::from_min_max(egui::pos2(row.right() - 30.0, row.top() + inset), egui::pos2(row.right() - inset, row.bottom() - inset));
        let response = ui.interact(handle, ui.id().with(("reorder-handle", id)), Sense::click());
        let lit = response.hovered() || response.has_focus();
        ui.painter().rect(handle, CornerRadius::same(6), if lit { TEAL } else { Color32::from_rgb(40, 52, 74) }, Stroke::new(1.0_f32, CARD_EDGE), egui::StrokeKind::Inside);
        let c = handle.center();
        for (tip, base) in [(-8.0, -2.0), (8.0, 2.0)] {
            ui.painter().add(egui::Shape::convex_polygon(
                vec![c + Vec2::new(0.0, tip), c + Vec2::new(-4.5, base), c + Vec2::new(4.5, base)],
                Color32::WHITE,
                Stroke::NONE,
            ));
        }
        nav::ring(ui, &response);
        let keyboard = response.has_focus() && !response.clicked();
        if nav::activate(&response) {
            ui.ctx().data_mut(|data| data.insert_temp(reorder_open_id(), (id.to_string(), keyboard)));
        }
        response.on_hover_text(tr("Reorder"));
        return;
    };
    // Open: the buttons on a see-through panel over the row's end.
    let width = 3.0 * 28.0 + 2.0 * 4.0 + 16.0;
    let panel = egui::Rect::from_min_max(egui::pos2(row.right() - width, row.top() + inset), egui::pos2(row.right() - inset, row.bottom() - inset));
    ui.painter().rect(panel, CornerRadius::same(6), Color32::from_rgba_unmultiplied(10, 16, 28, 215), Stroke::new(1.0_f32, TEAL), egui::StrokeKind::Inside);
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(panel.shrink2(Vec2::new(8.0, 0.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center))
            // By the favourite, so a button keeps the highlight as its row moves.
            .id_salt(("reorder-panel", id)),
    );
    child.spacing_mut().item_spacing.x = 4.0;
    let mut responses = Vec::new();
    for (glyph, step, enabled) in [
        (RowGlyph::Down, CategoryMove::Down, index < last),
        (RowGlyph::Up, CategoryMove::Up, index > 0),
        (RowGlyph::ToTop, CategoryMove::Top, index > 0),
    ] {
        let response = arrow_button(&mut child, glyph, enabled);
        if response.clicked() {
            *moved = Some((id.to_string(), step));
            // So it stays open for the next press while the row moves away from the mouse.
            response.request_focus();
        }
        if enabled {
            responses.push(response);
        }
    }
    if focus_first {
        if let Some(first) = responses.first() {
            first.request_focus();
        }
        ui.ctx().data_mut(|data| data.insert_temp(reorder_open_id(), (id.to_string(), false)));
        return;
    }
    let inside = responses.iter().any(|response| response.has_focus()) || moved.is_some();
    if !inside && !ui.rect_contains_pointer(panel) {
        ui.ctx().data_mut(|data| data.remove::<(String, bool)>(reorder_open_id()));
    }
}

/// What a poster is marked with: the green tick when watched, and "Continue Watching" when
/// stopped part way through (#42).
#[derive(Default)]
pub struct PosterMarks {
    pub watched: HashSet<String>,
    pub continuing: HashSet<String>,
}

/// `reorder` gives each row reorder buttons, for favourites in rows. Posters have none.
pub fn show_catalog(
    ui: &mut egui::Ui,
    catalog: &[CatalogItem],
    indices: &[usize],
    mode: ViewMode,
    painted: &mut Vec<usize>,
    marks: &PosterMarks,
    locks: &Locks,
    reorder: Option<&mut FavouriteMove>,
) -> Option<CatalogItem> {
    if indices.is_empty() {
        let message = if catalog.is_empty() {
            "Nothing in this section yet. Add a playlist or stay on the demo catalog."
        } else {
            "This playlist did not include anything in this section."
        };
        ui.label(RichText::new(message).color(TEXT));
        return None;
    }
    match mode {
        ViewMode::Grid => show_grid(ui, catalog, indices, painted, marks, locks),
        ViewMode::List => show_list(ui, catalog, indices, painted, marks, locks, reorder),
    }
}

fn show_grid(
    ui: &mut egui::Ui,
    catalog: &[CatalogItem],
    indices: &[usize],
    painted: &mut Vec<usize>,
    marks: &PosterMarks,
    locks: &Locks,
) -> Option<CatalogItem> {
    let mut play = None;
    take_top(ui, "vod-grid");
    let stride_x = CARD_SIZE.x + CARD_GAP;
    let stride_y = CARD_SIZE.y + CARD_GAP;
    egui::ScrollArea::vertical()
        .id_salt("vod-grid")
        .show_viewport(ui, |ui, viewport| {
            let width = ui.available_width().max(CARD_SIZE.x);
            let cols = ((width + CARD_GAP) / stride_x).floor().max(1.0) as usize;
            let rows = indices.len().div_ceil(cols);
            ui.set_height(rows as f32 * stride_y);
            if indices.is_empty() {
                return;
            }
            let mut min_row = (viewport.min.y / stride_y).floor() as usize;
            let mut max_row = (viewport.max.y / stride_y).ceil() as usize + 1;
            min_row = min_row.saturating_sub(1);
            max_row = max_row.min(rows);
            let origin = ui.max_rect().min;
            ui.skip_ahead_auto_ids(min_row.saturating_mul(cols));
            for row in min_row..max_row {
                for col in 0..cols {
                    let index = row * cols + col;
                    if index >= indices.len() {
                        break;
                    }
                    let rect = egui::Rect::from_min_size(
                        origin + Vec2::new(col as f32 * stride_x, row as f32 * stride_y),
                        CARD_SIZE,
                    );
                    let item = &catalog[indices[index]];
                    painted.push(indices[index]);
                    if card(ui, item, rect, index == min_row.saturating_mul(cols), marks, locks) {
                        play = Some(item.clone());
                    }
                }
            }
        });
    play
}

fn show_list(
    ui: &mut egui::Ui,
    catalog: &[CatalogItem],
    indices: &[usize],
    painted: &mut Vec<usize>,
    marks: &PosterMarks,
    locks: &Locks,
    mut reorder: Option<&mut FavouriteMove>,
) -> Option<CatalogItem> {
    let mut play = None;
    take_top(ui, "vod-list");
    let row_h = LIST_ROW_H + 8.0;
    egui::ScrollArea::vertical()
        .id_salt("vod-list")
        .show_viewport(ui, |ui, viewport| {
            let total = indices.len();
            ui.set_height((row_h * total as f32).max(0.0));
            if total == 0 {
                return;
            }
            let mut min_row = (viewport.min.y / row_h).floor() as usize;
            let mut max_row = (viewport.max.y / row_h).ceil() as usize + 2;
            min_row = min_row.saturating_sub(1);
            max_row = max_row.min(total);
            let y_min = ui.max_rect().top() + min_row as f32 * row_h;
            let y_max = ui.max_rect().top() + max_row as f32 * row_h;
            let band = egui::Rect::from_x_y_ranges(ui.max_rect().x_range(), y_min..=y_max);
            ui.scope_builder(egui::UiBuilder::new().max_rect(band), |ui| {
                ui.skip_ahead_auto_ids(min_row);
                ui.spacing_mut().item_spacing.y = 8.0;
                for idx in min_row..max_row {
                    let item = &catalog[indices[idx]];
                    painted.push(indices[idx]);
                    let width = ui.available_width();
                    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, LIST_ROW_H), Sense::click());
                    let mut child = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(rect)
                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    );
                    egui::Frame::new()
                        .fill(SURFACE_RAISED)
                        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(71, 85, 105)))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(8)
                        .show(&mut child, |ui| {
                            ui.set_min_height(LIST_ROW_H - 8.0);
                            let (poster_rect, _) = ui.allocate_exact_size(LIST_POSTER, Sense::click());
                            poster_at(ui, item, poster_rect, locks);
                            ui.add_space(10.0);
                            ui.vertical(|ui| {
                                ui.label(RichText::new(&item.title).strong().color(TEXT).size(16.0));
                                ui.label(
                                    RichText::new(format!("{:?} · {}", item.kind, item.group)).color(TEXT_MUTED),
                                );
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                // Clear of the reorder handle at the far right.
                                if reorder.is_some() {
                                    ui.add_space(34.0);
                                }
                                let play_button = theme::play_button(ui, "Play", Vec2::new(88.0, 36.0));
                                if play_button.clicked() {
                                    play = Some(item.clone());
                                }
                                if marks.continuing.contains(&item.id) && !locks.blocked(item) {
                                    let (tag, _) = ui.allocate_exact_size(continue_size(ui), Sense::hover());
                                    paint_continue_at(ui, tag.left_top());
                                }
                            });
                        });
                    if idx == min_row {
                        nav::claim(&response);
                    }
                    nav::ring(ui, &response);
                    if response.clicked() {
                        play = Some(item.clone());
                    }
                    if let Some(moved) = reorder.as_deref_mut() {
                        reorder_panel(ui, rect, &item.id, idx, total - 1, moved);
                    }
                }
            });
        });
    play
}

fn card(ui: &mut egui::Ui, item: &CatalogItem, rect: egui::Rect, primary: bool, marks: &PosterMarks, locks: &Locks) -> bool {
    let response = ui.allocate_rect(rect, Sense::click());
    nav::ring(ui, &response);
    if primary {
        nav::claim(&response);
    }
    let poster = egui::Rect::from_min_size(rect.min, POSTER_SIZE);
    poster_at(ui, item, poster, locks);
    if marks.watched.contains(&item.id) {
        paint_watched_mark(ui, poster);
    }
    if marks.continuing.contains(&item.id) && !locks.blocked(item) {
        paint_continue(ui, poster);
    }
    // The panel's rating out of 10, when it gives one.
    if item.rating > 0 {
        ui.painter().rect_filled(
            egui::Rect::from_min_size(rect.min + Vec2::new(6.0, 6.0), Vec2::new(28.0, 18.0)),
            CornerRadius::same(9),
            TEAL,
        );
        ui.painter().text(
            rect.min + Vec2::new(20.0, 15.0),
            egui::Align2::CENTER_CENTER,
            format!("{:.1}", f32::from(item.rating) / 10.0),
            egui::FontId::proportional(10.0),
            Color32::WHITE,
        );
    }
    ui.painter().text(
        egui::pos2(rect.center().x, rect.max.y - 10.0),
        egui::Align2::CENTER_CENTER,
        truncate(&item.title, 22),
        egui::FontId::proportional(12.0),
        TEXT,
    );
    response.clicked()
}

/// Behind channel logos, which are often transparent and drawn for a light page. Kept in one
/// place while the right shade is found, with the TV's `LogoBackdrop`.
pub const LOGO_BACKDROP: Color32 = Color32::from_rgb(0x13, 0x7A, 0x80);

pub fn paint_poster(ui: &egui::Ui, item: &CatalogItem, rect: egui::Rect, radius: u8) {
    let logo = item.kind == ItemKind::Live && item.poster.as_deref().is_some_and(|url| !url.trim().is_empty());
    if logo {
        ui.painter().rect_filled(rect, CornerRadius::same(radius), LOGO_BACKDROP);
    }
    if paint_loaded_poster(ui, item, rect) {
        return;
    }
    let vod = matches!(item.kind, ItemKind::Movie | ItemKind::Series);
    let fill = if vod { TEAL } else { placeholder_color(&item.id) };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(radius), fill);
    if vod {
        let shorter = rect.width().min(rect.height());
        let icon = 128.0_f32.min(shorter);
        let name = if item.kind == ItemKind::Series {
            "Series"
        } else {
            "Movies"
        };
        assets::paint_white_icon(ui, name, rect.center(), icon);
    }
}

fn paint_loaded_poster(ui: &egui::Ui, item: &CatalogItem, rect: egui::Rect) -> bool {
    let Some(url) = item.poster.as_deref().filter(|url| !url.trim().is_empty()) else {
        return false;
    };
    let poll = match ui.ctx().try_load_texture(
        url,
        egui::TextureOptions::LINEAR,
        egui::SizeHint::Height(rect.height().round().max(1.0) as u32),
    ) {
        Ok(poll) => poll,
        Err(_) => return false,
    };
    let texture = match poll {
        egui::load::TexturePoll::Ready { texture } => texture,
        egui::load::TexturePoll::Pending { .. } => {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
            return false;
        }
    };
    let aspect = texture.size.x / texture.size.y.max(1.0);
    let mut width = rect.width();
    let mut height = width / aspect.max(0.01);
    if height > rect.height() {
        height = rect.height();
        width = height * aspect;
    }
    let dest = egui::Rect::from_center_size(rect.center(), Vec2::new(width, height));
    ui.painter().image(
        texture.id,
        dest,
        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        Color32::WHITE,
    );
    true
}

pub fn paint_backdrop(ui: &egui::Ui, url: &str, rect: egui::Rect) {
    let poll = match ui.ctx().try_load_texture(
        url,
        egui::TextureOptions::LINEAR,
        egui::SizeHint::Width(rect.width().round().max(1.0) as u32),
    ) {
        Ok(poll) => poll,
        Err(_) => return,
    };
    let texture = match poll {
        egui::load::TexturePoll::Ready { texture } => texture,
        egui::load::TexturePoll::Pending { .. } => {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
            return;
        }
    };
    let tex_aspect = texture.size.x / texture.size.y.max(1.0);
    let rect_aspect = rect.width() / rect.height().max(1.0);
    let (width, height) = if tex_aspect > rect_aspect {
        (rect.height() * tex_aspect, rect.height())
    } else {
        (rect.width(), rect.width() / tex_aspect.max(0.01))
    };
    let dest = egui::Rect::from_center_size(rect.center(), Vec2::new(width, height));
    let painter = ui.painter().with_clip_rect(rect);
    painter.image(
        texture.id,
        dest,
        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        Color32::WHITE,
    );
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, Color32::from_black_alpha(170));
}

pub struct EpisodeTile {
    pub code: String,
    pub title: String,
    pub duration: String,
    pub image: Option<String>,
    pub watched: bool,
    /// Stopped part way through, with more than a tenth left (#42).
    pub continuing: bool,
}

pub fn short_description(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= 280 {
        return flat;
    }
    let clipped: String = flat.chars().take(280).collect();
    let end = clipped.rfind(' ').filter(|index| *index > 180).unwrap_or(280);
    let mut short: String = flat.chars().take(end).collect();
    short.push('…');
    short
}

/// What happened in the episode row.
#[derive(Default)]
pub struct EpisodePick {
    /// The episode picked, by a click or its menu.
    pub picked: Option<usize>,
    /// Play the picked episode.
    pub play: bool,
    /// Mark this episode watched, or not watched, from its menu.
    pub toggle_watched: Option<usize>,
    /// The tile under the pointer, or with the keyboard's focus, whose plot shows (#43).
    pub highlighted: Option<usize>,
}

/// A click picks an episode and a double click plays it. A right click opens its menu: Play,
/// and Mark Watched or Mark Unwatched. `reveal` scrolls the picked one into view, as when the
/// page opens on it, and `focus` gives it focus, as when coming back from the player. Arrow
/// keys coming into the row land on the picked one, not the nearest tile (#52).
pub fn show_episodes(ui: &mut egui::Ui, episodes: &[EpisodeTile], selected: usize, reveal: bool, focus: bool) -> EpisodePick {
    ui.add_space(22.0);
    ui.label(
        RichText::new(tf!("Episodes ({episodes})", episodes = episodes.len()))
            .color(TEXT)
            .size(18.0),
    );
    ui.add_space(8.0);
    let (line, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(
        line.x_range(),
        line.center().y,
        Stroke::new(1.0_f32, CARD_EDGE),
    );
    if episodes.is_empty() {
        ui.add_space(12.0);
        ui.label(RichText::new("No episodes in this season.").color(TEXT_MUTED).size(15.0));
        return EpisodePick::default();
    }
    ui.add_space(12.0);
    let mut pick = EpisodePick::default();
    let focused_before_id = ui.id().with("episode-row-had-focus");
    let focused_before = ui.ctx().data(|data| data.get_temp::<bool>(focused_before_id)).unwrap_or(false);
    let mut tiles = Vec::with_capacity(episodes.len());
    egui::ScrollArea::horizontal()
        .id_salt("episode-row")
        .auto_shrink([false, true])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                for (index, episode) in episodes.iter().enumerate() {
                    let tile = episode_tile(ui, episode, index == selected);
                    if index == selected && focus {
                        tile.request_focus();
                        tile.scroll_to_me(Some(egui::Align::Center));
                    }
                    if tile.hovered() || tile.has_focus() {
                        pick.highlighted = Some(index);
                    }
                    if reveal && index == selected {
                        tile.scroll_to_me(Some(egui::Align::Center));
                    }
                    if tile.clicked() || tile.double_clicked() {
                        pick.picked = Some(index);
                    }
                    if tile.double_clicked() || (tile.has_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter))) {
                        pick.picked = Some(index);
                        pick.play = true;
                    }
                    tile.context_menu(|ui| {
                        ui.set_min_width(170.0);
                        if ui.add_sized_fit([170.0, 32.0], || theme::pill_button("Play", true)).clicked() {
                            pick.picked = Some(index);
                            pick.play = true;
                            ui.close();
                        }
                        let label = if episode.watched { "Mark Unwatched" } else { "Mark Watched" };
                        if ui.add_sized_fit([170.0, 32.0], || theme::pill_button(label, false)).clicked() {
                            pick.toggle_watched = Some(index);
                            ui.close();
                        }
                    });
                    tiles.push(tile);
                }
            });
        });
    // By what egui holds, not has_focus, which is false while the window itself is not focused.
    let holds = |tile: &egui::Response| ui.ctx().memory(|memory| memory.has_focus(tile.id));
    let focused_now = tiles.iter().any(holds);
    // Focus came into the row from the keyboard this frame: it goes to the picked episode.
    let by_pointer = ui.input(|input| input.pointer.any_pressed() || input.pointer.any_click());
    if focused_now && !focused_before && !by_pointer {
        if let Some(target) = tiles.get(selected).filter(|target| !holds(target)) {
            target.request_focus();
            target.scroll_to_me(Some(egui::Align::Center));
        }
    }
    ui.ctx().data_mut(|data| data.insert_temp(focused_before_id, focused_now));
    pick
}

fn episode_tile(ui: &mut egui::Ui, episode: &EpisodeTile, selected: bool) -> egui::Response {
    let size = Vec2::new(124.0, 176.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(8), Color32::from_rgb(18, 28, 46));
    let image = egui::Rect::from_min_max(rect.min, egui::pos2(rect.right(), rect.top() + 124.0));
    if let Some(url) = episode.image.as_deref() {
        paint_cover(ui, url, image);
    } else {
        ui.painter()
            .rect_filled(image, CornerRadius::same(8), TEAL);
    }
    if episode.watched {
        paint_watched_mark(ui, image);
    }
    if episode.continuing {
        paint_continue(ui, image);
    }
    if !episode.duration.is_empty() {
        let galley = ui.fonts(|fonts| {
            fonts.layout_no_wrap(
                episode.duration.clone(),
                egui::FontId::proportional(11.0),
                Color32::WHITE,
            )
        });
        let badge = egui::Rect::from_min_size(
            image.right_top() + Vec2::new(-(galley.size().x + 14.0), 8.0),
            galley.size() + Vec2::new(10.0, 6.0),
        );
        ui.painter()
            .rect_filled(badge, CornerRadius::same(4), Color32::from_black_alpha(180));
        ui.painter().galley(
            badge.left_top() + Vec2::new(5.0, 3.0),
            galley,
            Color32::WHITE,
        );
    }
    let caption = egui::Rect::from_min_max(egui::pos2(rect.left(), image.bottom()), rect.right_bottom());
    ui.painter()
        .rect_filled(caption, CornerRadius::ZERO, Color32::from_rgb(12, 18, 32));
    let code_rect = caption.shrink2(Vec2::new(8.0, 4.0));
    ui.painter_at(code_rect).text(
        code_rect.left_top() + Vec2::new(0.0, 4.0),
        egui::Align2::LEFT_TOP,
        &episode.code,
        egui::FontId::proportional(12.0),
        Color32::WHITE,
    );
    let title = if episode.title.is_empty() {
        episode.code.clone()
    } else {
        episode.title.clone()
    };
    let title_rect = egui::Rect::from_min_max(
        code_rect.left_top() + Vec2::new(0.0, 18.0),
        code_rect.right_bottom(),
    );
    ui.painter_at(title_rect).text(
        title_rect.left_top(),
        egui::Align2::LEFT_TOP,
        title,
        egui::FontId::proportional(12.0),
        TEXT_MUTED,
    );
    let edge = if selected { TEAL } else { CARD_EDGE };
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(if selected { 2.0_f32 } else { 1.0_f32 }, edge),
        egui::StrokeKind::Inside,
    );
    nav::ring(ui, &response);
    response
}

const CONTINUE_TEXT: &str = "Continue Watching";

fn continue_galley(ui: &egui::Ui) -> std::sync::Arc<egui::Galley> {
    let (text, font) = crate::tr::fit_font(CONTINUE_TEXT, egui::FontId::proportional(10.0));
    ui.fonts(|fonts| fonts.layout_no_wrap(text, font, Color32::BLACK))
}

fn continue_size(ui: &egui::Ui) -> Vec2 {
    continue_galley(ui).size() + Vec2::new(10.0, 4.0)
}

/// "Continue Watching" in yellow, as Home's Catch Up star, with its top left corner here.
fn paint_continue_at(ui: &egui::Ui, at: egui::Pos2) {
    let galley = continue_galley(ui);
    let rect = egui::Rect::from_min_size(at, galley.size() + Vec2::new(10.0, 4.0));
    ui.painter().rect_filled(rect, CornerRadius::same(4), Color32::from_rgb(0xF5, 0xC5, 0x18));
    ui.painter().galley(rect.min + Vec2::new(5.0, 2.0), galley, Color32::BLACK);
}

/// On a movie, series, or episode stopped part way through with more than a tenth left (#42),
/// at the poster's bottom left.
pub fn paint_continue(ui: &egui::Ui, poster: egui::Rect) {
    let size = continue_size(ui);
    paint_continue_at(ui, egui::pos2(poster.left() + 6.0, poster.bottom() - size.y - 6.0));
}

pub fn paint_watched_mark(ui: &egui::Ui, poster: egui::Rect) {
    let center = poster.right_bottom() + Vec2::new(-16.0, -16.0);
    let painter = ui.painter();
    painter.circle_filled(center, 10.0, Color32::from_rgb(34, 197, 94));
    let mark = Stroke::new(2.0_f32, Color32::WHITE);
    painter.line_segment(
        [center + Vec2::new(-3.8, 0.4), center + Vec2::new(-1.0, 3.2)],
        mark,
    );
    painter.line_segment(
        [center + Vec2::new(-1.0, 3.2), center + Vec2::new(4.2, -3.2)],
        mark,
    );
}

pub fn paint_remaining_pill(ui: &egui::Ui, poster: egui::Rect, text: &str) {
    let galley = ui.fonts(|fonts| {
        fonts.layout_no_wrap(text.to_owned(), egui::FontId::proportional(10.0), Color32::WHITE)
    });
    let height = 18.0;
    let width = galley.size().x + 12.0;
    let rect = egui::Rect::from_min_size(
        egui::pos2(poster.right() - width - 6.0, poster.top() + 6.0),
        Vec2::new(width, height),
    );
    ui.painter()
        .rect_filled(rect, CornerRadius::same(9), Color32::from_rgb(234, 179, 8));
    ui.painter().galley(
        egui::pos2(rect.left() + 6.0, rect.center().y - galley.size().y * 0.5),
        galley,
        Color32::WHITE,
    );
}

#[derive(Clone)]
pub struct ResumeCard {
    pub item: CatalogItem,
    pub remaining: String,
    pub series_id: Option<String>,
    pub episode_code: Option<String>,
}

pub fn show_resume_grid(ui: &mut egui::Ui, cards: &[ResumeCard], locks: &Locks) -> Option<usize> {
    if cards.is_empty() {
        return None;
    }
    let mut chosen = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(CARD_GAP);
        for (index, card) in cards.iter().enumerate() {
            let (rect, _) = ui.allocate_exact_size(CARD_SIZE, Sense::hover());
            let response = ui.interact(rect, ui.id().with(("resume", index)), Sense::click());
            nav::ring(ui, &response);
            let poster = egui::Rect::from_min_size(rect.min, POSTER_SIZE);
            poster_at(ui, &card.item, poster, locks);
            ui.painter().rect_filled(
                egui::Rect::from_min_size(rect.min + Vec2::new(6.0, 6.0), Vec2::new(28.0, 18.0)),
                CornerRadius::same(9),
                TEAL,
            );
            ui.painter().text(
                rect.min + Vec2::new(20.0, 15.0),
                egui::Align2::CENTER_CENTER,
                "0.0",
                egui::FontId::proportional(10.0),
                Color32::WHITE,
            );
            paint_remaining_pill(ui, poster, &card.remaining);
            ui.painter().text(
                egui::pos2(rect.center().x, rect.max.y - 10.0),
                egui::Align2::CENTER_CENTER,
                truncate(&card.item.title, 22),
                egui::FontId::proportional(12.0),
                TEXT,
            );
            if response.clicked() {
                chosen = Some(index);
            }
        }
    });
    chosen
}

pub const TV_ARCHIVE: &str = "TV Archive";

pub fn show_catch_sections(
    ui: &mut egui::Ui,
    selected: &mut Option<String>,
    movies: usize,
    series: usize,
    channels: usize,
) {
    ui.label(theme::bold_text("Catch Up", 18.0));
    ui.add_space(8.0);
    let rows = [
        ("All", movies + series + channels, selected.is_none()),
        ("Movies", movies, selected.as_deref() == Some("Movies")),
        ("Series", series, selected.as_deref() == Some("Series")),
        (TV_ARCHIVE, channels, selected.as_deref() == Some(TV_ARCHIVE)),
    ];
    // Each row brings its own gap, as in the category rail.
    ui.spacing_mut().item_spacing.y = 0.0;
    for (label, count, picked) in rows {
        if !category_row(ui, label, count, picked) {
            continue;
        }
        *selected = if label == "All" {
            None
        } else {
            Some(label.to_string())
        };
    }
}

pub fn show_cast(ui: &mut egui::Ui, cast: &[crate::tmdb::CastCredit]) {
    if cast.is_empty() {
        return;
    }
    ui.add_space(18.0);
    ui.label(RichText::new("Cast").color(TEXT).size(16.0));
    ui.add_space(8.0);
    egui::ScrollArea::horizontal()
        .id_salt("cast-row")
        .auto_shrink([false, true])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                for person in cast {
                    cast_tile(ui, person);
                }
            });
        });
}

fn cast_tile(ui: &mut egui::Ui, person: &crate::tmdb::CastCredit) {
    let size = Vec2::new(112.0, 156.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(8), Color32::from_rgb(42, 36, 58));
    if let Some(url) = person.profile.as_deref() {
        paint_cover(ui, url, rect);
    } else {
        paint_person(ui, rect);
    }
    let bar = egui::Rect::from_min_max(
        egui::pos2(rect.left(), rect.bottom() - 36.0),
        rect.right_bottom(),
    );
    ui.painter().rect_filled(
        bar,
        CornerRadius {
            nw: 0,
            ne: 0,
            sw: 8,
            se: 8,
        },
        Color32::from_black_alpha(190),
    );
    let name_rect = bar.shrink2(Vec2::new(6.0, 2.0));
    ui.painter_at(name_rect).text(
        name_rect.center(),
        egui::Align2::CENTER_CENTER,
        &person.name,
        egui::FontId::proportional(12.0),
        Color32::WHITE,
    );
}

fn paint_cover(ui: &egui::Ui, url: &str, rect: egui::Rect) {
    let poll = match ui.ctx().try_load_texture(
        url,
        egui::TextureOptions::LINEAR,
        egui::SizeHint::Height(rect.height().round().max(1.0) as u32),
    ) {
        Ok(poll) => poll,
        Err(_) => return,
    };
    let texture = match poll {
        egui::load::TexturePoll::Ready { texture } => texture,
        egui::load::TexturePoll::Pending { .. } => {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
            return;
        }
    };
    let tex_aspect = texture.size.x / texture.size.y.max(1.0);
    let rect_aspect = rect.width() / rect.height().max(1.0);
    let (width, height) = if tex_aspect > rect_aspect {
        (rect.height() * tex_aspect, rect.height())
    } else {
        (rect.width(), rect.width() / tex_aspect.max(0.01))
    };
    let dest = egui::Rect::from_center_size(rect.center(), Vec2::new(width, height));
    ui.painter().with_clip_rect(rect).image(
        texture.id,
        dest,
        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        Color32::WHITE,
    );
}

fn paint_person(ui: &egui::Ui, rect: egui::Rect) {
    let painter = ui.painter();
    let head = rect.center() + Vec2::new(0.0, -18.0);
    painter.circle_filled(head, 16.0, Color32::from_rgb(196, 196, 206));
    painter.circle_filled(
        rect.center() + Vec2::new(0.0, 36.0),
        28.0,
        Color32::from_rgb(196, 196, 206),
    );
}

fn placeholder_color(id: &str) -> Color32 {
    let hash = id.bytes().fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
    Color32::from_rgb(
        40 + (hash as u8 % 80),
        60 + ((hash >> 8) as u8 % 90),
        90 + ((hash >> 16) as u8 % 100),
    )
}

pub const FAVOURITES: &str = "Favourites";
pub const RECENTLY_VIEWED: &str = "Recently Viewed";

/// The category a section opens on: Favourites, then Recently Viewed, then All.
pub fn opening_category(favourites: usize, recent: usize) -> Option<String> {
    if favourites > 0 {
        Some(FAVOURITES.into())
    } else if recent > 0 {
        Some(RECENTLY_VIEWED.into())
    } else {
        None
    }
}

pub fn show_category_rail(
    ui: &mut egui::Ui,
    category_search: &mut String,
    selected: &mut Option<String>,
    categories: &[IndexedCategory],
    // None leaves out All, for a panel whose section is fetched a category at a time.
    total: Option<usize>,
    favourite_count: usize,
    recent_count: usize,
    reveal: bool,
    kind: ItemKind,
    locks: &Locks,
    // The active category takes the highlight, as when a section opens from Home.
    focus: bool,
) {
    let search = theme::rounded_text_field(
        ui,
        category_search,
        ui.available_width(),
        "Search Category",
        false,
        true,
    );
    nav::note_typing(ui, &search);
    ui.add_space(10.0);
    let rows = rail_rows(categories, category_search, total.is_some());
    if rows.is_empty() {
        ui.label(crate::tr::RichText::new("No category matches.").color(TEXT_MUTED).size(14.0));
        return;
    }
    let row_h = 40.0;
    let total_rows = rows.len();
    let active_row = rows.iter().position(|row| row.is_selected(selected, categories)).unwrap_or(0);
    if reveal || focus {
        reveal_row(ui, "category-rail", active_row, row_h);
    }
    egui::ScrollArea::vertical()
        .id_salt("category-rail")
        .show_viewport(ui, |ui, viewport| {
            ui.set_height(row_h * total_rows as f32);
            let mut min_row = (viewport.min.y / row_h).floor() as usize;
            let mut max_row = (viewport.max.y / row_h).ceil() as usize + 3;
            min_row = min_row.saturating_sub(3).min(total_rows);
            max_row = max_row.min(total_rows);
            if min_row >= max_row {
                return;
            }
            let y_min = ui.max_rect().top() + min_row as f32 * row_h;
            let y_max = ui.max_rect().top() + max_row as f32 * row_h;
            let band = egui::Rect::from_x_y_ranges(ui.max_rect().x_range(), y_min..=y_max);
            ui.scope_builder(egui::UiBuilder::new().max_rect(band), |ui| {
                ui.skip_ahead_auto_ids(min_row);
                ui.spacing_mut().item_spacing.y = 0.0;
                for row in &rows[min_row..max_row] {
                    let label = row.label(categories);
                    let count = match row {
                        RailRow::Favourites => Some(favourite_count),
                        RailRow::Recent => Some(recent_count),
                        RailRow::All => total,
                        RailRow::Category(index) if categories[*index].pending => None,
                        RailRow::Category(index) => Some(categories[*index].count),
                    };
                    let picked = row.is_selected(selected, categories);
                    let locked = matches!(row, RailRow::Category(_)) && locks.category_marked(kind, label);
                    if !category_row_marked(ui, label, count, picked, locked, focus && picked) {
                        continue;
                    }
                    *selected = match row {
                        RailRow::Favourites => Some(FAVOURITES.into()),
                        RailRow::Recent => Some(RECENTLY_VIEWED.into()),
                        RailRow::All => None,
                        RailRow::Category(index) => Some(categories[*index].name.clone()),
                    };
                }
            });
        });
}

/// Favourites, Recently Viewed, All, then the categories. Every row narrows as the viewer
/// types, the first three too, so the list holds only names containing the text.
fn rail_rows(categories: &[IndexedCategory], search: &str, with_all: bool) -> Vec<RailRow> {
    let q = search.trim().to_lowercase();
    [RailRow::Favourites, RailRow::Recent, RailRow::All]
        .into_iter()
        .filter(|row| with_all || *row != RailRow::All)
        .chain((0..categories.len()).map(RailRow::Category))
        .filter(|row| q.is_empty() || row.label(categories).to_lowercase().contains(&q))
        .collect()
}

/// One row of the category rail.
#[derive(Clone, Copy, Debug, PartialEq)]
enum RailRow {
    Favourites,
    Recent,
    All,
    Category(usize),
}

impl RailRow {
    fn label<'a>(&self, categories: &'a [IndexedCategory]) -> &'a str {
        match self {
            RailRow::Favourites => FAVOURITES,
            RailRow::Recent => RECENTLY_VIEWED,
            RailRow::All => "All",
            RailRow::Category(index) => categories[*index].name.as_str(),
        }
    }

    fn is_selected(&self, selected: &Option<String>, categories: &[IndexedCategory]) -> bool {
        match self {
            RailRow::All => selected.is_none(),
            row => selected.as_deref() == Some(row.label(categories)),
        }
    }
}

/// Asked for by `start_at_top`: the next list drawn starts from its first title.
fn take_top(ui: &egui::Ui, salt: &str) {
    let flag = egui::Id::new("openiptv-catalog-top");
    if ui.ctx().data_mut(|data| data.remove_temp::<bool>(flag)).unwrap_or(false) {
        reveal_row(ui, salt, 0, 0.0);
    }
}

/// A new category starts from its first title rather than where the last one was scrolled to.
pub fn start_at_top(ctx: &egui::Context) {
    ctx.data_mut(|data| data.insert_temp(egui::Id::new("openiptv-catalog-top"), true));
}

fn reveal_row(ui: &egui::Ui, salt: &str, row: usize, row_h: f32) {
    let id = ui.make_persistent_id(egui::Id::new(salt));
    let mut state = egui::scroll_area::State::load(ui.ctx(), id).unwrap_or_default();
    state.offset.y = (row as f32 * row_h - row_h).max(0.0);
    state.store(ui.ctx(), id);
}

fn category_row(ui: &mut egui::Ui, name: &str, count: usize, selected: bool) -> bool {
    category_row_marked(ui, name, Some(count), selected, false, false)
}

/// One row of a category list, styled as on the TV: a 36-point slate row with rounded corners
/// and a gold edge on the one in use, then a 4-point gap, so each takes 40 points.
fn category_row_marked(ui: &mut egui::Ui, name: &str, count: Option<usize>, selected: bool, locked: bool, focus: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 36.0), Sense::click());
    ui.add_space(4.0);
    let fill = if response.hovered() { Color32::from_rgb(0x22, 0x2E, 0x42) } else { Color32::from_rgb(0x1A, 0x24, 0x34) };
    ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
    if selected {
        ui.painter()
            .rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0_f32, Color32::from_rgb(0xE2, 0xB3, 0x3C)), egui::StrokeKind::Inside);
    }
    // A long name stops short of the count, and the padlock when there is one.
    let name_width = (rect.width() - if locked { 92.0 } else { 62.0 }).max(0.0);
    let (name, font) = crate::tr::fit_font_to(name, egui::FontId::proportional(14.0), name_width);
    let mut job = egui::text::LayoutJob::simple_singleline(name, font, TEXT);
    job.wrap = egui::text::TextWrapping::truncate_at_width(name_width);
    let galley = ui.fonts(|fonts| fonts.layout_job(job));
    let name_top = rect.center().y - galley.size().y / 2.0;
    ui.painter().galley(egui::pos2(rect.left() + 10.0, name_top), galley, TEXT);
    if let Some(count) = count {
        ui.painter().text(
            rect.right_center() - Vec2::new(10.0, 0.0),
            egui::Align2::RIGHT_CENTER,
            count.to_string(),
            egui::FontId::proportional(12.0),
            TEXT_MUTED,
        );
    }
    if locked {
        paint_padlock(ui.painter(), rect.right_center() - Vec2::new(48.0, 0.0), 16.0, TEXT_MUTED);
    }
    if focus {
        response.request_focus();
    }
    nav::ring_with(ui, &response, 6.0);
    nav::activate(&response)
}

/// Switches Movies and Series between posters and rows. It shows the layout it switches to.
pub fn view_toggle(ui: &mut egui::Ui, as_list: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(36.0, 36.0), Sense::click());
    let fill = if response.hovered() { Color32::from_rgb(40, 52, 74) } else { theme::HOME_CARD };
    ui.painter().circle_filled(rect.center(), 18.0, fill);
    let c = rect.center();
    if as_list {
        // Four squares: back to posters.
        for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            let square = egui::Rect::from_center_size(c + Vec2::new(dx * 4.5, dy * 4.5), Vec2::splat(7.0));
            ui.painter().rect_filled(square, CornerRadius::same(1), Color32::WHITE);
        }
    } else {
        // Three rows, each with a small poster at its start.
        for dy in [-6.0, 0.0, 6.0] {
            ui.painter().rect_filled(
                egui::Rect::from_center_size(c + Vec2::new(-6.5, dy), Vec2::new(4.0, 4.0)),
                CornerRadius::same(1),
                Color32::WHITE,
            );
            ui.painter().rect_filled(
                egui::Rect::from_min_max(c + Vec2::new(-3.0, dy - 1.2), c + Vec2::new(9.0, dy + 1.2)),
                CornerRadius::same(1),
                Color32::WHITE,
            );
        }
    }
    nav::pill_ring(ui, &response);
    response.on_hover_text(tr(if as_list { "Show as posters" } else { "Show as a list" }))
}

/// The order of Movies' and Series' titles: a pill with a sort mark and the order's name.
/// Pressing it shows the choices beside it.
pub fn order_button(ui: &mut egui::Ui, label: &str, open: bool) -> egui::Response {
    let text = ui.fonts(|fonts| fonts.layout_no_wrap(label.to_string(), egui::FontId::proportional(14.0), Color32::WHITE).size().x);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(text + 54.0, 36.0), Sense::click());
    let fill = if open || response.hovered() { Color32::from_rgb(40, 52, 74) } else { theme::HOME_CARD };
    ui.painter().rect(rect, CornerRadius::same(18), fill, Stroke::new(1.0_f32, CARD_EDGE), egui::StrokeKind::Inside);
    // Three bars, longest first, as a sort mark.
    let left = rect.left_center() + Vec2::new(14.0, 0.0);
    for (row, length) in [(-5.0, 14.0), (0.0, 10.0), (5.0, 6.0)] {
        ui.painter().rect_filled(egui::Rect::from_min_size(left + Vec2::new(0.0, row - 1.2), Vec2::new(length, 2.4)), CornerRadius::same(1), Color32::WHITE);
    }
    let (label, font) = crate::tr::fit_font(label, egui::FontId::proportional(14.0));
    ui.painter().text(left + Vec2::new(22.0, 0.0), egui::Align2::LEFT_CENTER, label, font, Color32::WHITE);
    nav::pill_ring(ui, &response);
    response.on_hover_text(tr("Order"))
}

/// Movies' and Series' Genre choice (#78), beside the order: the genre shown, and a mark that
/// it opens a list.
pub fn genre_button(ui: &mut egui::Ui, label: &str, open: bool) -> egui::Response {
    let text = ui.fonts(|fonts| fonts.layout_no_wrap(label.to_string(), egui::FontId::proportional(14.0), Color32::WHITE).size().x);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(text + 50.0, 36.0), Sense::click());
    let fill = if open || response.hovered() { Color32::from_rgb(40, 52, 74) } else { theme::HOME_CARD };
    ui.painter().rect(rect, CornerRadius::same(18), fill, Stroke::new(1.0_f32, CARD_EDGE), egui::StrokeKind::Inside);
    let (label, font) = crate::tr::fit_font(label, egui::FontId::proportional(14.0));
    ui.painter().text(rect.left_center() + Vec2::new(16.0, 0.0), egui::Align2::LEFT_CENTER, label, font, Color32::WHITE);
    // A small chevron, pointing up while the list is open.
    let tip = rect.right_center() - Vec2::new(18.0, 0.0);
    let (rise, fall) = if open { (3.0, -3.0) } else { (-3.0, 3.0) };
    let stroke = Stroke::new(2.0_f32, Color32::WHITE);
    ui.painter().line_segment([tip + Vec2::new(-5.0, rise), tip + Vec2::new(0.0, fall)], stroke);
    ui.painter().line_segment([tip + Vec2::new(0.0, fall), tip + Vec2::new(5.0, rise)], stroke);
    nav::pill_ring(ui, &response);
    response.on_hover_text(tr("Genre"))
}

/// One section in Home's search list, with how many titles it found.
pub fn found_row(ui: &mut egui::Ui, icon: &str, label: &str, count: usize) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::click());
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect, CornerRadius::same(6), SURFACE_RAISED);
    }
    assets::paint_white_icon(ui, icon, rect.left_center() + Vec2::new(22.0, 0.0), 20.0);
    let (label, font) = crate::tr::fit_font_to(label, egui::FontId::proportional(15.0), rect.width() - 42.0 - 56.0);
    ui.painter().text(rect.left_center() + Vec2::new(42.0, 0.0), egui::Align2::LEFT_CENTER, label, font, TEXT);
    ui.painter().text(
        rect.right_center() - Vec2::new(12.0, 0.0),
        egui::Align2::RIGHT_CENTER,
        count.to_string(),
        egui::FontId::proportional(13.0),
        TEXT_MUTED,
    );
    nav::ring_with(ui, &response, 6.0);
    response
}

pub fn show_favourite_sections(
    ui: &mut egui::Ui,
    selected: &mut Option<String>,
    live: usize,
    movies: usize,
    series: usize,
) {
    ui.label(theme::bold_text("Favourites", 18.0));
    ui.add_space(8.0);
    let rows = [
        ("All", live + movies + series, selected.is_none()),
        ("LiveTV", live, selected.as_deref() == Some("LiveTV")),
        ("Movies", movies, selected.as_deref() == Some("Movies")),
        ("Series", series, selected.as_deref() == Some("Series")),
    ];
    // Each row brings its own gap, as in the category rail.
    ui.spacing_mut().item_spacing.y = 0.0;
    for (label, count, picked) in rows {
        if !category_row(ui, label, count, picked) {
            continue;
        }
        *selected = if label == "All" {
            None
        } else {
            Some(label.to_string())
        };
    }
}

pub fn show_favourite_mix(
    ui: &mut egui::Ui,
    catalog: &[CatalogItem],
    live: &[usize],
    movies: &[usize],
    series: &[usize],
    active_title: Option<&str>,
    marks: &PosterMarks,
    locks: &Locks,
) -> Option<CatalogItem> {
    if live.is_empty() && movies.is_empty() && series.is_empty() {
        ui.add_space(28.0);
        ui.label(
            RichText::new("No favourites yet. Use the favourite button on a channel, movie, or series.")
                .color(TEXT_MUTED)
                .size(16.0),
        );
        return None;
    }
    let mut chosen = None;
    egui::ScrollArea::vertical()
        .id_salt("favourite-board")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if !live.is_empty() {
                favourite_heading(ui, "LiveTV", live.len());
                for (row, index) in live.iter().copied().enumerate() {
                    if favourite_channel(ui, &catalog[index], row, active_title, locks) {
                        chosen = Some(catalog[index].clone());
                    }
                }
                ui.add_space(18.0);
            }
            if !movies.is_empty() {
                favourite_heading(ui, "Movies", movies.len());
                if let Some(item) = favourite_posters(ui, catalog, movies, marks, locks) {
                    chosen = Some(item);
                }
                ui.add_space(18.0);
            }
            if !series.is_empty() {
                favourite_heading(ui, "Series", series.len());
                if let Some(item) = favourite_posters(ui, catalog, series, marks, locks) {
                    chosen = Some(item);
                }
            }
        });
    chosen
}

fn favourite_heading(ui: &mut egui::Ui, title: &str, count: usize) {
    ui.label(theme::bold_text(&format!("{title}  {count}"), 18.0));
    ui.add_space(8.0);
}

fn favourite_channel(ui: &mut egui::Ui, item: &CatalogItem, row: usize, active_title: Option<&str>, locks: &Locks) -> bool {
    let selected = active_title == Some(item.title.as_str());
    let fill = if selected {
        Color32::from_rgb(32, 40, 62)
    } else {
        Color32::from_rgb(24, 28, 48)
    };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.0), Sense::click());
    if row == 0 {
        nav::claim(&response);
    }
    ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
    ui.painter().text(
        rect.left_center() + Vec2::new(12.0, 0.0),
        egui::Align2::LEFT_CENTER,
        format!("{}", row + 1),
        egui::FontId::proportional(13.0),
        TEXT_MUTED,
    );
    poster_at(
        ui,
        item,
        egui::Rect::from_min_size(rect.min + Vec2::new(36.0, 8.0), Vec2::new(28.0, 28.0)),
        locks,
    );
    ui.painter().text(
        rect.left_center() + Vec2::new(74.0, 0.0),
        egui::Align2::LEFT_CENTER,
        truncate(&item.title, 48),
        egui::FontId::proportional(15.0),
        TEXT,
    );
    nav::ring_with(ui, &response, 6.0);
    ui.add_space(4.0);
    response.clicked()
}

fn favourite_posters(
    ui: &mut egui::Ui,
    catalog: &[CatalogItem],
    indices: &[usize],
    marks: &PosterMarks,
    locks: &Locks,
) -> Option<CatalogItem> {
    let mut chosen = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(CARD_GAP);
        for (pos, index) in indices.iter().copied().enumerate() {
            let item = &catalog[index];
            let (rect, _) = ui.allocate_exact_size(CARD_SIZE, Sense::hover());
            if card_in(ui, item, rect, pos == 0, marks, locks) {
                chosen = Some(item.clone());
            }
        }
    });
    chosen
}

fn card_in(ui: &mut egui::Ui, item: &CatalogItem, rect: egui::Rect, primary: bool, marks: &PosterMarks, locks: &Locks) -> bool {
    let response = ui.interact(rect, ui.id().with(&item.id), Sense::click());
    nav::ring(ui, &response);
    if primary {
        nav::claim(&response);
    }
    let poster = egui::Rect::from_min_size(rect.min, POSTER_SIZE);
    poster_at(ui, item, poster, locks);
    if marks.watched.contains(&item.id) {
        paint_watched_mark(ui, poster);
    }
    if marks.continuing.contains(&item.id) && !locks.blocked(item) {
        paint_continue(ui, poster);
    }
    ui.painter().text(
        egui::pos2(rect.center().x, rect.max.y - 10.0),
        egui::Align2::CENTER_CENTER,
        truncate(&item.title, 22),
        egui::FontId::proportional(12.0),
        TEXT,
    );
    response.clicked()
}

/// `reorder` gives each row reorder buttons at its right, for favourites.
pub fn show_numbered_list(
    ui: &mut egui::Ui,
    catalog: &[CatalogItem],
    indices: &[usize],
    active_title: Option<&str>,
    reveal: bool,
    locks: &Locks,
    mut reorder: Option<&mut FavouriteMove>,
) -> Option<CatalogItem> {
    let mut play = None;
    let row_h = 40.0;
    ui.spacing_mut().item_spacing.y = 0.0;
    if reveal {
        reveal_row(ui, "live-channels", 0, row_h);
    }
    egui::ScrollArea::vertical()
        .id_salt("live-channels")
        .show_viewport(ui, |ui, viewport| {
            let total = indices.len();
            ui.set_height((row_h * total as f32).max(0.0));
            if total == 0 {
                return;
            }
            let mut min_row = (viewport.min.y / row_h).floor() as usize;
            let mut max_row = (viewport.max.y / row_h).ceil() as usize + 3;
            min_row = min_row.saturating_sub(3);
            max_row = max_row.min(total);
            let y_min = ui.max_rect().top() + min_row as f32 * row_h;
            let y_max = ui.max_rect().top() + max_row as f32 * row_h;
            let band = egui::Rect::from_x_y_ranges(ui.max_rect().x_range(), y_min..=y_max);
            ui.scope_builder(egui::UiBuilder::new().max_rect(band), |ui| {
                ui.skip_ahead_auto_ids(min_row);
                ui.spacing_mut().item_spacing.y = 0.0;
                for idx in min_row..max_row {
                    let item = &catalog[indices[idx]];
                    let selected = active_title == Some(item.title.as_str());
                    let fill = if selected {
                        Color32::from_rgb(32, 40, 62)
                    } else {
                        Color32::from_rgb(24, 28, 48)
                    };
                    let (rect, response) =
                        ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::click());
                    if idx == min_row {
                        nav::claim(&response);
                    }
                    ui.painter().rect_filled(rect, CornerRadius::same(4), fill);
                    // The channel in the preview gets the highlight ring, as on the TV.
                    if selected {
                        ui.painter().rect_stroke(rect.shrink(1.5), CornerRadius::same(4), Stroke::new(2.5_f32, nav::RING), egui::StrokeKind::Inside);
                    }
                    ui.painter().text(
                        rect.left_center() + Vec2::new(8.0, 0.0),
                        egui::Align2::LEFT_CENTER,
                        format!("{}", idx + 1),
                        egui::FontId::proportional(13.0),
                        TEXT_MUTED,
                    );
                    poster_at(
                        ui,
                        item,
                        egui::Rect::from_min_size(rect.min + Vec2::new(32.0, 8.0), Vec2::new(24.0, 24.0)),
                        locks,
                    );
                    ui.painter().text(
                        rect.left_center() + Vec2::new(64.0, 0.0),
                        egui::Align2::LEFT_CENTER,
                        truncate(&item.title, if reorder.is_some() { 36 } else { 42 }),
                        egui::FontId::proportional(14.0),
                        TEXT,
                    );
                    // A name too long for the row shows whole while the mouse rests on it.
                    let limit = if reorder.is_some() { 36 } else { 42 };
                    let response = if item.title.chars().count() > limit { response.on_hover_text(&item.title) } else { response };
                    nav::ring_with(ui, &response, 4.0);
                    if nav::activate(&response) {
                        play = Some(item.clone());
                    }
                    if let Some(moved) = reorder.as_deref_mut() {
                        reorder_panel(ui, rect, &item.id, idx, total - 1, moved);
                    }
                }
            });
        });
    play
}

/// A locked title shows a padlock instead of its artwork until the PIN is entered.
fn poster_at(ui: &egui::Ui, item: &CatalogItem, rect: egui::Rect, locks: &Locks) {
    let shorter = rect.width().min(rect.height());
    if locks.blocked(item) {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(3), Color32::from_rgb(38, 44, 66));
        paint_padlock(ui.painter(), rect.center(), (shorter * 0.6).min(48.0), TEXT_MUTED);
        return;
    }
    paint_poster(ui, item, rect, 3);
    if locks.marked(item) {
        let size = (shorter * 0.4).clamp(12.0, 20.0);
        let center = rect.right_top() + Vec2::new(-size * 0.6, size * 0.6);
        ui.painter().circle_filled(center, size * 0.6, Color32::from_black_alpha(190));
        paint_padlock(ui.painter(), center, size * 0.8, Color32::WHITE);
    }
}

/// Drawn with shapes, so it does not depend on what the installed fonts include.
pub fn paint_padlock(painter: &egui::Painter, center: egui::Pos2, size: f32, color: Color32) {
    let body = egui::Rect::from_center_size(
        center + Vec2::new(0.0, size * 0.18),
        Vec2::new(size * 0.72, size * 0.54),
    );
    let radius = size * 0.22;
    let arch: Vec<egui::Pos2> = (0..=12)
        .map(|step| {
            let angle = std::f32::consts::PI * step as f32 / 12.0;
            egui::pos2(center.x - radius * angle.cos(), body.top() - radius * angle.sin())
        })
        .collect();
    painter.add(egui::Shape::line(arch, Stroke::new((size * 0.11).max(1.2), color)));
    painter.rect_filled(body, CornerRadius::same(2), color);
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let clipped: String = s.chars().take(max.saturating_sub(1)).collect();
        format!("{clipped}…")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_section_opens_on_favourites_then_recent_then_all() {
        assert_eq!(opening_category(2, 3).as_deref(), Some(FAVOURITES));
        assert_eq!(opening_category(0, 3).as_deref(), Some(RECENTLY_VIEWED));
        assert_eq!(opening_category(0, 0), None);
    }

    fn categories(names: &[&str]) -> Vec<IndexedCategory> {
        names.iter().map(|name| IndexedCategory { name: name.to_string(), start: 0, count: 1, pending: false }).collect()
    }

    #[test]
    fn the_rail_lists_favourites_then_recent_then_all() {
        let listed = categories(&["News", "Sports"]);
        let rows = rail_rows(&listed, "", true);
        assert_eq!(rows, vec![RailRow::Favourites, RailRow::Recent, RailRow::All, RailRow::Category(0), RailRow::Category(1)]);
        assert!(rows[2].is_selected(&None, &listed));
        assert!(rows[4].is_selected(&Some("Sports".into()), &listed));
    }

    #[test]
    fn searching_categories_leaves_only_names_holding_the_text() {
        let listed = categories(&["Sports HD", "News", "eSports", "Kids"]);
        assert_eq!(rail_rows(&listed, " SPORT ", true), vec![RailRow::Category(0), RailRow::Category(2)]);
        assert_eq!(rail_rows(&listed, "fav", true), vec![RailRow::Favourites]);
        assert!(rail_rows(&listed, "opera", true).is_empty());
    }

    #[test]
    fn a_partly_fetched_section_has_no_all_row() {
        let listed = categories(&["Action"]);
        assert_eq!(rail_rows(&listed, "", false), vec![RailRow::Favourites, RailRow::Recent, RailRow::Category(0)]);
    }
}

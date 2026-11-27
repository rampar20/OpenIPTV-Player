//! The TV guide grid: a Live TV category's channels down the left, time across, and a line at
//! now, as on the TV (`GuideScreen.kt`). The arrow keys move a highlight from programme to
//! programme, and the strip at the top describes it. Enter, or a double click, plays the
//! channel, or a past programme from its archive.

use eframe::egui::{self, Color32, CornerRadius, Key, Sense};
use crate::tr::{tf, tr, AddSizedFit, RichText};
use openiptv_core::Programme;

use crate::catalog_view;
use crate::guide;
use crate::theme::{HOME_CARD, SURFACE_RAISED, TEAL, TEXT, TEXT_MUTED};
use crate::OpenIptvApp;

const HALF_HOUR: i64 = 1800;
/// The time the grid shows across at once.
const SPAN: i64 = 2 * 3600;
/// How far the grid goes from now, either way.
const REACH: i64 = 24 * 3600;
const CHANNEL_WIDTH: f32 = 230.0;
const ROW_HEIGHT: f32 = 46.0;
const ROW_GAP: f32 = 3.0;
const NOW_LINE: Color32 = Color32::from_rgb(0xE2, 0xB3, 0x3C);
const AIRING: Color32 = Color32::from_rgb(0x1E, 0x33, 0x46);
const EDGE: Color32 = Color32::from_rgb(0x3A, 0x4A, 0x66);
const RING: Color32 = Color32::from_rgb(0xAA, 0xF5, 0xF5);

fn half_hour_of(seconds: i64) -> i64 {
    seconds - seconds.rem_euclid(HALF_HOUR)
}

/// The guide while it is open.
pub struct TvGuide {
    pub heading: String,
    /// The channels, as indices into the catalog.
    pub channels: Vec<usize>,
    row: usize,
    /// The highlight's time, in seconds since 1970.
    at: i64,
    window_start: i64,
    /// Scrolls the highlighted row into view on the next frame.
    reveal: bool,
}

impl TvGuide {
    pub fn new(heading: String, channels: Vec<usize>, row: usize) -> Self {
        let now = guide::now();
        Self { heading, row: row.min(channels.len().saturating_sub(1)), channels, at: now, window_start: half_hour_of(now), reveal: true }
    }

    /// Keeps the highlight's time inside the grid, moving the grid by half hours. It never goes
    /// back before now (#81): past programmes are in Catch Up.
    fn show(&mut self, seconds: i64, now: i64) {
        self.at = seconds.clamp(now, now + REACH);
        if self.at < self.window_start {
            self.window_start = half_hour_of(self.at);
        }
        while self.at >= self.window_start + SPAN - HALF_HOUR / 2 {
            self.window_start += HALF_HOUR;
        }
    }

    fn move_row(&mut self, to: isize) {
        let last = self.channels.len().saturating_sub(1) as isize;
        self.row = to.clamp(0, last) as usize;
        self.reveal = true;
    }
}

/// The keys the guide takes before egui sees them, so they move its highlight and not egui's.
pub const KEYS: [Key; 8] = [Key::ArrowUp, Key::ArrowDown, Key::ArrowLeft, Key::ArrowRight, Key::Enter, Key::Escape, Key::PageUp, Key::PageDown];

fn airing(programme: &Programme, at: i64) -> bool {
    programme.start <= at && at < programme.stop
}

impl OpenIptvApp {
    pub(crate) fn ui_tv_guide(&mut self, ui: &mut egui::Ui) {
        let Some(mut grid) = self.tv_guide.take() else {
            return;
        };
        let now = guide::now();
        let twenty_four = self.persist.time_format_24h;
        let time = |seconds: i64| guide::time_label(seconds, twenty_four);
        let channel = grid.channels.get(grid.row).and_then(|&index| self.catalog.get(index)).cloned();
        let rows = channel.as_ref().map(|item| self.guide.programmes(item)).unwrap_or_default();
        let chosen = rows.iter().find(|programme| airing(programme, grid.at)).cloned();
        let mut close = false;
        let mut play = false;

        for key in std::mem::take(&mut self.guide_keys) {
            match key {
                Key::ArrowRight => grid.show(chosen.as_ref().map_or(half_hour_of(grid.at) + HALF_HOUR, |programme| programme.stop), now),
                Key::ArrowLeft => {
                    let from = chosen.as_ref().map_or(grid.at, |programme| programme.start);
                    let previous = rows.iter().rev().find(|programme| programme.stop <= from && programme.stop > from - 6 * HALF_HOUR);
                    grid.show(previous.map_or(chosen.as_ref().map_or(half_hour_of(grid.at), |programme| programme.start) - HALF_HOUR, |programme| programme.start), now);
                }
                Key::ArrowUp => grid.move_row(grid.row as isize - 1),
                Key::ArrowDown => grid.move_row(grid.row as isize + 1),
                Key::PageUp => grid.move_row(grid.row as isize - 8),
                Key::PageDown => grid.move_row(grid.row as isize + 8),
                Key::Enter => play = true,
                Key::Escape => close = true,
                _ => {}
            }
        }

        // The way back, the heading, and what the highlight is on.
        ui.horizontal(|ui| {
            let back = ui.add_sized_fit([110.0, 32.0], || crate::theme::nav_button("Live TV", false)).on_hover_text(tr("Back to Live TV (Esc)"));
            crate::nav::ring(ui, &back);
            if back.clicked() {
                close = true;
            }
            ui.add_space(8.0);
            ui.label(RichText::new(tf!("TV Guide  |  {heading}", heading = grid.heading)).color(TEXT).size(18.0));
        });
        ui.add_space(8.0);
        let title = chosen.as_ref().map(|programme| programme.title.clone()).unwrap_or_else(|| match &channel {
            Some(item) if self.locks.blocked(item) => "Locked channel".into(),
            _ => "No programme information".into(),
        });
        ui.label(RichText::new(title).strong().color(Color32::WHITE).size(19.0));
        let mut line = channel.as_ref().map(|item| item.title.clone()).unwrap_or_default();
        if let Some(programme) = &chosen {
            line.push_str(&format!("   {} - {}", time(programme.start), time(programme.stop)));
        }
        ui.label(RichText::new(line).color(TEAL).size(14.0));
        let description = chosen.as_ref().map(|programme| programme.description.clone()).unwrap_or_default();
        ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 36.0), egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_min_height(36.0);
            ui.add(egui::Label::new(RichText::new(description).color(TEXT_MUTED).size(13.0)).wrap());
        });
        ui.add_space(6.0);

        let grid_width = (ui.available_width() - CHANNEL_WIDTH).max(200.0);
        let per_second = grid_width / SPAN as f32;
        // The half hours across the top.
        let (ruler, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 22.0), Sense::hover());
        for step in 0..(SPAN / HALF_HOUR) {
            let mark = grid.window_start + step * HALF_HOUR;
            let x = ruler.left() + CHANNEL_WIDTH + per_second * (mark - grid.window_start) as f32 + 6.0;
            ui.painter().text(egui::pos2(x, ruler.center().y), egui::Align2::LEFT_CENTER, time(mark), egui::FontId::proportional(13.0), TEXT_MUTED);
        }

        let window_end = grid.window_start + SPAN;
        let mut clicked: Option<(usize, i64, bool)> = None;
        let total = grid.channels.len();
        let mut scroll = egui::ScrollArea::vertical().auto_shrink([false, false]);
        if grid.reveal {
            // Keeps the highlighted row two from the top once it leaves the view.
            scroll = scroll.vertical_scroll_offset(((grid.row as f32 - 2.0).max(0.0)) * (ROW_HEIGHT + ROW_GAP));
            grid.reveal = false;
        }
        let output = scroll.show_rows(ui, ROW_HEIGHT, total, |ui, range| {
            ui.spacing_mut().item_spacing.y = ROW_GAP;
            for row in range {
                let Some(item) = grid.channels.get(row).and_then(|&index| self.catalog.get(index)).cloned() else {
                    continue;
                };
                let blocked = self.locks.blocked(&item);
                let programmes = if blocked { Vec::new() } else { self.guide.programmes(&item) };
                let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW_HEIGHT), Sense::hover());
                let selected = row == grid.row;
                let painter = ui.painter();
                // The channel: number, logo, and name.
                let cell = egui::Rect::from_min_size(rect.min, egui::vec2(CHANNEL_WIDTH - 4.0, ROW_HEIGHT));
                painter.rect_filled(cell, CornerRadius::same(6), if selected { crate::theme::SURFACE } else { SURFACE_RAISED });
                painter.text(cell.left_center() + egui::vec2(8.0, 0.0), egui::Align2::LEFT_CENTER, (row + 1).to_string(), egui::FontId::proportional(13.0), TEXT_MUTED);
                let logo = egui::Rect::from_center_size(cell.left_center() + egui::vec2(54.0, 0.0), egui::vec2(32.0, 32.0));
                if !blocked {
                    catalog_view::paint_poster(ui, &item, logo, 4);
                }
                let name = ui.painter().layout(item.title.clone(), egui::FontId::proportional(14.0), Color32::WHITE, CHANNEL_WIDTH - 90.0);
                ui.painter().galley(egui::pos2(logo.right() + 8.0, cell.center().y - name.size().y / 2.0), name, Color32::WHITE);
                let lane = egui::Rect::from_min_max(egui::pos2(rect.left() + CHANNEL_WIDTH, rect.top()), rect.max);
                let painter = ui.painter().with_clip_rect(lane);
                let block = |from: i64, to: i64, text: &str, highlighted: bool, on_now: bool| {
                    let left = lane.left() + per_second * (from - grid.window_start) as f32;
                    let width = (per_second * (to - from) as f32 - 3.0).max(2.0);
                    let r = egui::Rect::from_min_size(egui::pos2(left, lane.top()), egui::vec2(width, ROW_HEIGHT));
                    let fill = if highlighted { TEAL } else if on_now { AIRING } else { HOME_CARD };
                    painter.rect_filled(r, CornerRadius::same(5), fill);
                    let edge = if highlighted { egui::Stroke::new(2.0_f32, RING) } else { egui::Stroke::new(1.0_f32, EDGE) };
                    painter.rect_stroke(r, CornerRadius::same(5), edge, egui::StrokeKind::Inside);
                    let galley = ui.painter().layout(text.to_string(), egui::FontId::proportional(13.0), Color32::WHITE, (width - 14.0).max(10.0));
                    painter.with_clip_rect(r.intersect(lane)).galley(egui::pos2(r.left() + 7.0, r.center().y - galley.size().y / 2.0), galley, Color32::WHITE);
                    r
                };
                let shown: Vec<&Programme> = programmes.iter().filter(|programme| programme.stop > grid.window_start && programme.start < window_end).collect();
                if shown.is_empty() {
                    let text = if blocked { "Locked" } else if self.guide.loading() { "Loading..." } else { "No information" };
                    block(grid.window_start, window_end, text, selected, false);
                } else if selected && !shown.iter().any(|programme| airing(programme, grid.at)) {
                    let from = half_hour_of(grid.at).max(grid.window_start);
                    block(from, (half_hour_of(grid.at) + HALF_HOUR).min(window_end), "No information", true, false);
                }
                for programme in &shown {
                    let from = programme.start.max(grid.window_start);
                    let to = programme.stop.min(window_end);
                    block(from, to, &programme.title, selected && airing(programme, grid.at), airing(programme, now));
                }
                // A click picks the programme under it, and a double click plays it.
                let response = ui.interact(lane, ui.id().with(("guide-lane", row)), Sense::CLICK);
                if let Some(pointer) = response.interact_pointer_pos().filter(|_| response.clicked() || response.double_clicked()) {
                    let at = grid.window_start + ((pointer.x - lane.left()) / per_second) as i64;
                    clicked = Some((row, at, response.double_clicked()));
                }
            }
        });
        // Now, as a line through every row.
        if (grid.window_start..window_end).contains(&now) {
            let x = output.inner_rect.left() + CHANNEL_WIDTH + per_second * (now - grid.window_start) as f32;
            let top = ruler.bottom();
            ui.painter().line_segment([egui::pos2(x, top), egui::pos2(x, output.inner_rect.bottom())], egui::Stroke::new(2.0_f32, NOW_LINE));
        }
        if let Some((row, at, twice)) = clicked {
            grid.row = row;
            let picked = grid.channels.get(row).and_then(|&index| self.catalog.get(index)).cloned();
            let start = picked
                .map(|item| self.guide.programmes(&item))
                .and_then(|rows| rows.iter().find(|programme| airing(programme, at)).map(|programme| programme.start));
            grid.at = start.unwrap_or(at);
            play = twice;
        }

        if play {
            let channel = grid.channels.get(grid.row).and_then(|&index| self.catalog.get(index)).cloned();
            let chosen = channel.as_ref().and_then(|item| self.guide.programmes(item).into_iter().find(|programme| airing(programme, grid.at)));
            if let Some(item) = channel {
                match chosen {
                    Some(programme) if programme.start > now => {
                        self.status = tf!("{title} starts at {time}.", title = programme.title, time = time(programme.start));
                        self.notify_player(&tf!("{title} starts at {time}.", title = programme.title, time = time(programme.start)));
                    }
                    Some(programme) if programme.stop <= now => {
                        let days = item.catchup_info.as_ref().map_or(0, |catchup| catchup.days.max(1));
                        let archived = item.catchup && programme.start >= now - i64::from(days) * 86_400;
                        if archived {
                            self.play_archive(&item, &programme);
                        } else {
                            self.notify_player("This channel keeps no archive of past programmes.");
                        }
                    }
                    _ => {
                        let blocked = self.locks.blocked(&item);
                        if self.playing_live_item().is_none_or(|showing| showing.id != item.id) {
                            self.play_preview(&item);
                        }
                        if !blocked {
                            self.select_live_player();
                        }
                    }
                }
            }
        }
        if !close {
            self.tv_guide = Some(grid);
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(30));
    }
}

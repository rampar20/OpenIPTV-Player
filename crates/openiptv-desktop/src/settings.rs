use eframe::egui::{self, Align2, Color32, CornerRadius, Sense, Vec2};
use crate::tr::{tf, tr, AddSizedFit, RichText};
use openiptv_core::about;
use openiptv_core::ItemKind;

use crate::persist::{
    AutoUpdate, CategoryPref, ChannelSort, DateFormat, HubSettings, StreamFormat, SubtitleSettings, SyncRole,
};
use crate::nav;
use crate::sync_host::SyncView;
use crate::theme::{self, SURFACE_RAISED, TEAL, TEXT, TEXT_MUTED};

const POPUP_TEAL: Color32 = Color32::from_rgb(10, 52, 56);
const POPUP_BOX: Color32 = Color32::from_rgb(6, 36, 40);
const FIELD_TEAL: Color32 = Color32::from_rgb(18, 84, 88);
const FIELD_TEAL_HOT: Color32 = Color32::from_rgb(24, 104, 108);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HistoryKind {
    Channels,
    Movies,
    Series,
}

#[derive(Clone, PartialEq)]
pub enum Modal {
    None,
    TimeFormat,
    LiveChannel,
    Automatic,
    Subtitles,
    Parental,
    Language,
    OrderHide(ItemKind),
    ClearCache,
    ClearHistory(HistoryKind),
    ConfirmClearHistory(HistoryKind),
    AddPlaylist,
    EditPlaylist(usize),
    ConfirmDelete { index: usize, from_edit: bool },
    Tmdb,
    PinPrompt,
    Sync,
    /// The hub has a new list this device has not agreed to follow. Only an answer closes this.
    NewList,
    /// This device takes the setting from the Sync Hub.
    Managed,
    About,
    /// Back up to a file, or restore from one (#29).
    Backup,
    /// Only the demo playlist is saved: add one? Asked at every launch (#75).
    FirstPlaylist,
    /// The options of the Sync Hub this PC runs, from the Sync window (#77).
    HubSettings,
    /// Everything about a movie or series, from its details page's text (#79).
    TitleInfo,
}

impl Modal {
    pub fn is_open(&self) -> bool {
        !matches!(self, Modal::None)
    }

    pub fn sticky(&self) -> bool {
        matches!(self, Modal::AddPlaylist | Modal::EditPlaylist(_) | Modal::NewList)
    }

    pub fn title(&self) -> &'static str {
        match self {
            Modal::None => "",
            Modal::TimeFormat => "Date & Time",
            Modal::LiveChannel => "Live Channel Settings",
            Modal::Automatic => "Refresh Playlists",
            Modal::Subtitles => "Subtitle Settings",
            Modal::Parental => "Parental Control",
            Modal::Language => "Language",
            // One window each, with a tab per section (#45). The same title keeps the
            // highlight on the tab when switching.
            Modal::OrderHide(_) => "Hide & Reorder Categories",
            Modal::ClearCache => "Clear Cache",
            Modal::ClearHistory(_) => "Watch History",
            Modal::ConfirmClearHistory(HistoryKind::Channels) => "Clear LiveTV History",
            Modal::ConfirmClearHistory(HistoryKind::Movies) => "Clear Movie History",
            Modal::ConfirmClearHistory(HistoryKind::Series) => "Clear Series History",
            Modal::AddPlaylist => "Add Playlist",
            Modal::EditPlaylist(_) => "Edit Playlist",
            Modal::ConfirmDelete { .. } => "Delete Playlist",
            Modal::Tmdb => "TMDB API",
            Modal::PinPrompt => "Enter PIN",
            Modal::Sync => "Sync",
            Modal::NewList => "New Playlists on the Sync Hub",
            Modal::Managed => "Managed by Sync",
            Modal::About => "About",
            Modal::Backup => "Backup",
            Modal::FirstPlaylist => "Add a Playlist",
            Modal::HubSettings => "Sync Hub Settings",
            Modal::TitleInfo => "Information",
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct ModalDraft {
    pub time_24h: bool,
    pub date_format: DateFormat,
    pub stream_format: StreamFormat,
    pub channel_sort: ChannelSort,
    pub auto_update: AutoUpdate,
    pub subtitles: SubtitleSettings,
    pub parental_enabled: bool,
    pub pin_set: bool,
    pub new_pin: String,
    pub repeat_pin: String,
    pub pin_entry: String,
    pub pin_error: String,
    pub pin_wait: u64,
    /// Offer to lock these when the first PIN is set.
    pub adult_categories: Vec<String>,
    pub lock_adult: bool,
    /// Locked names among `categories`.
    pub locked_categories: Vec<String>,
    pub language: String,
    pub categories: Vec<CategoryPref>,
    pub playlist_name: String,
    pub kind_xtream: bool,
    pub host: String,
    pub username: String,
    pub password: String,
    pub m3u_url: String,
    pub epg_url: String,
    pub tmdb_api_key: String,
    pub sync_host: String,
    pub sync_port: String,
    pub sync_pin: String,
    pub sync_error: String,
    /// The Sync Hub this PC runs, as the Sync window edits it (#77).
    pub hub: HubSettings,
    pub hub_admin_port: String,
    pub hub_problem: String,
    /// The information window's title, lines, and whole plot (#79).
    pub info_title: String,
    pub info_facts: Vec<openiptv_core::xtream::Fact>,
    pub info_plot: String,
    /// For the open playlist's categories: the hub they come from, when they do.
    pub categories_from: Option<String>,
    /// The viewer has reordered or hidden them here, so the hub's order no longer replaces theirs.
    pub categories_own: bool,
    pub backup_password: String,
    pub backup_repeat: String,
    pub restore_password: String,
    /// Which found backup to restore, by its place in the list.
    pub restore_pick: Option<usize>,
    /// Restore was pressed once, and now asks before replacing everything.
    pub restore_confirm: bool,
    /// Removing the Sync Hub for good is being asked (#98).
    pub sync_remove_confirm: bool,
}

impl Default for ModalDraft {
    fn default() -> Self {
        Self {
            time_24h: false,
            date_format: DateFormat::Long,
            stream_format: StreamFormat::Default,
            channel_sort: ChannelSort::Default,
            auto_update: AutoUpdate::Daily,
            subtitles: SubtitleSettings::default(),
            parental_enabled: false,
            pin_set: false,
            new_pin: String::new(),
            repeat_pin: String::new(),
            pin_entry: String::new(),
            pin_error: String::new(),
            pin_wait: 0,
            adult_categories: Vec::new(),
            lock_adult: true,
            locked_categories: Vec::new(),
            language: "English".into(),
            categories: Vec::new(),
            playlist_name: String::new(),
            kind_xtream: true,
            host: String::new(),
            username: String::new(),
            password: String::new(),
            m3u_url: String::new(),
            epg_url: String::new(),
            tmdb_api_key: String::new(),
            sync_host: String::new(),
            sync_port: String::new(),
            sync_pin: String::new(),
            sync_error: String::new(),
            hub: HubSettings::default(),
            hub_admin_port: String::new(),
            hub_problem: String::new(),
            info_title: String::new(),
            info_facts: Vec::new(),
            info_plot: String::new(),
            categories_from: None,
            categories_own: false,
            backup_password: String::new(),
            backup_repeat: String::new(),
            restore_password: String::new(),
            restore_pick: None,
            restore_confirm: false,
            sync_remove_confirm: false,
        }
    }
}

pub enum SyncAction {
    SetRole(SyncRole),
    Pair,
    Refresh,
    AcceptList,
    DeclineList,
    OpenAdminPage(String),
    /// Open the Sync Hub's options (#77).
    HubSettings,
    /// Go back to the hub's order and hiding for the open playlist's categories.
    UseHubCategories,
    /// Remove the Sync Hub for good, with the playlists it sent, even while it is offline (#98).
    RemoveHub,
}

/// What the Backup window shows: backups found here, and how the last step went.
#[derive(Default)]
pub struct BackupView {
    pub found: Vec<crate::backups::FoundBackup>,
    /// Each found backup's day, in the viewer's date format.
    pub days: Vec<String>,
    pub folder: String,
    /// The last outcome: whether it went well, what to say, and whether it was a save, shown
    /// under Save, or a restore, shown under Restore.
    pub status: Option<(bool, String, bool)>,
    pub busy: bool,
}

pub enum BackupAction {
    Save,
    Restore(std::path::PathBuf),
    OpenFolder,
}

pub enum ModalAction {
    Backup(BackupAction),
    Sync(SyncAction),
    None,
    Dismiss,
    Save,
    SelectAll,
    RequestDelete,
    RequestClear,
    /// Another section's tab in Hide & Reorder Categories or Watch History.
    Tab(Modal),
}

/// The section tabs atop Hide & Reorder Categories and Watch History, or none.
fn section_tabs(modal: &Modal) -> Option<[(&'static str, Modal); 3]> {
    match modal {
        Modal::OrderHide(_) => Some([
            ("LiveTV", Modal::OrderHide(ItemKind::Live)),
            ("Movies", Modal::OrderHide(ItemKind::Movie)),
            ("Series", Modal::OrderHide(ItemKind::Series)),
        ]),
        Modal::ClearHistory(_) => Some([
            ("LiveTV", Modal::ClearHistory(HistoryKind::Channels)),
            ("Movies", Modal::ClearHistory(HistoryKind::Movies)),
            ("Series", Modal::ClearHistory(HistoryKind::Series)),
        ]),
        _ => None,
    }
}

pub fn overlay(
    ctx: &egui::Context,
    modal: &Modal,
    draft: &mut ModalDraft,
    original: &ModalDraft,
    history_lines: &[String],
    sync: &SyncView,
    backup: &BackupView,
) -> ModalAction {
    if !modal.is_open() {
        ctx.data_mut(|data| data.remove::<String>(egui::Id::new("nav-modal-title")));
        return ModalAction::None;
    }

    let typing = nav::take_typing(ctx);
    if nav::back_pressed(ctx) {
        // The PIN field keeps focus, so leaving it would never let back close the prompt.
        if typing && *modal != Modal::PinPrompt {
            nav::leave_text(ctx);
        } else {
            return ModalAction::Dismiss;
        }
    }

    let screen = ctx.screen_rect();
    let mut action = ModalAction::None;
    let sticky = modal.sticky();
    let dirty = &*draft != original;
    let allow_ok = dirty
        || matches!(
            modal,
            Modal::ClearCache | Modal::ConfirmClearHistory(_) | Modal::ConfirmDelete { .. } | Modal::FirstPlaylist
        );

    let mut size = modal_size(modal);
    size.y = size.y.min(screen.height() - 16.0);
    let rect =Align2::CENTER_CENTER.align_size_within_rect(size, screen);

    egui::Area::new(egui::Id::new("settings_modal_dim"))
        .fixed_pos(screen.min)
        .order(egui::Order::Middle)
        .interactable(true)
        .show(ctx, |ui| {
            let dim = ui.allocate_rect(screen, Sense::click());
            ui.painter()
                .rect_filled(screen, CornerRadius::ZERO, Color32::from_black_alpha(180));
            if dim.clicked() && !sticky && !rect.contains(dim.interact_pointer_pos().unwrap_or(rect.center())) {
                action = ModalAction::Dismiss;
            }
            ui.memory_mut(|memory| memory.set_modal_layer(ui.layer_id()));
        });

    egui::Window::new(tr("Playlist and settings"))
        .id(egui::Id::new("settings_modal_window"))
        .title_bar(false)
        .resizable(false)
        .collapsible(false)
        .movable(false)
        .fixed_pos(rect.min)
        .fixed_size(size)
        .order(egui::Order::Foreground)
        .frame(
            egui::Frame::new()
                .fill(POPUP_TEAL)
                .stroke(egui::Stroke::new(1.0_f32, Color32::from_rgb(52, 118, 122)))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(16),
        )
        .show(ctx, |ui| {
                    style_modal_fields(ui);
                    ui.set_min_size(size - Vec2::new(40.0, 40.0));
                    ui.label(
                        RichText::new(modal.title())
                            .strong()
                            .size(18.0)
                            .color(if *modal == Modal::Managed { theme::HUB_YELLOW } else { TEXT }),
                    );
                    ui.add_space(10.0);
                    let mut body = (size.y - 130.0).max(120.0);
                    if let Some(tabs) = section_tabs(modal) {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            for (label, tab) in tabs {
                                // Teal marks the one showing, as a choice is marked elsewhere.
                                let fill = if tab == *modal { TEAL } else { theme::SURFACE };
                                let button = ui.add_sized_fit(
                                    [110.0, 32.0],
                                    || egui::Button::new(RichText::new(label).color(Color32::WHITE).size(15.0)).fill(fill).corner_radius(8),
                                );
                                nav::ring(ui, &button);
                                if button.clicked() && tab != *modal {
                                    action = ModalAction::Tab(tab);
                                }
                            }
                        });
                        ui.add_space(10.0);
                        body = (body - 42.0).max(120.0);
                    }
                    egui::ScrollArea::vertical()
                        .max_height(body)
                        .show(ui, |ui| {
                    match modal {
                        Modal::TimeFormat => choice_bool(ui, draft),
                        Modal::LiveChannel => live_channel(ui, draft),
                        Modal::Automatic => automatic(ui, draft),
                        Modal::Subtitles => subtitles(ui, draft),
                        Modal::Parental => parental(ui, draft),
                        Modal::Language => language(ui, draft),
                        Modal::OrderHide(_) => {
                            if let Some(picked) = order_hide(ui, draft) {
                                action = ModalAction::Sync(picked);
                            }
                        }
                        Modal::ClearHistory(kind) => history_panel(ui, *kind, history_lines),
                        Modal::ConfirmClearHistory(kind) => {
                            ui.label(RichText::new(clear_history_copy(*kind)).color(TEXT).size(16.0));
                        }
                        Modal::ClearCache => {
                            ui.label(RichText::new(clear_cache_copy()).color(TEXT).size(16.0));
                        }
                        Modal::AddPlaylist | Modal::EditPlaylist(_) => playlist_form(ui, draft),
                        Modal::Tmdb => tmdb_form(ui, draft),
                        Modal::Sync => {
                            // Keeps Close in one place as the panel changes.
                            ui.set_min_height((size.y - 130.0).max(120.0));
                            if let Some(picked) = sync_panel(ui, draft, sync) {
                                action = ModalAction::Sync(picked);
                            }
                        }
                        Modal::NewList => {
                            if let Some(picked) = new_list_prompt(ui, &draft.playlist_name) {
                                action = ModalAction::Sync(picked);
                            }
                        }
                        Modal::Managed => {
                            ui.label(RichText::new(&draft.playlist_name).color(theme::HUB_YELLOW).size(16.0));
                        }
                        Modal::About => about_panel(ui, (size.y - 130.0).max(120.0)),
                        Modal::TitleInfo => title_info_panel(ui, draft, (size.y - 130.0).max(120.0)),
                        Modal::Backup => {
                            // Keeps Close in one place as the panel changes.
                            ui.set_min_height((size.y - 130.0).max(120.0));
                            if let Some(picked) = backup_panel(ui, draft, backup) {
                                action = ModalAction::Backup(picked);
                            }
                        }
                        Modal::PinPrompt => {
                            if pin_prompt(ui, draft, modal) {
                                action = ModalAction::Save;
                            }
                        }
                        Modal::HubSettings => hub_settings_form(ui, draft),
                        Modal::FirstPlaylist => {
                            ui.label(
                                RichText::new("Only the demo playlist is here. Would you like to add your own playlist?")
                                    .color(TEXT)
                                    .size(16.0),
                            );
                        }
                        Modal::ConfirmDelete { .. } => {
                            ui.label(
                                RichText::new(tf!("Delete \"{playlist_name}\"?", playlist_name = draft.playlist_name))
                                    .color(TEXT)
                                    .size(16.0),
                            );
                        }
                        Modal::None => {}
                    }
                        });
                    ui.add_space(16.0);
                    let history = matches!(modal, Modal::ClearHistory(_));
                    let close_only = history || matches!(modal, Modal::Sync | Modal::Managed | Modal::About | Modal::Backup | Modal::TitleInfo);
                    let clear_cache = matches!(modal, Modal::ClearCache);
                    let confirm_history = matches!(modal, Modal::ConfirmClearHistory(_));
                    ui.horizontal(|ui| {
                        // Its own two buttons are the only way out.
                        if *modal == Modal::NewList {
                            return;
                        }
                        if let Modal::EditPlaylist(_) = modal {
                            let delete = ui.add_sized_fit([110.0, 36.0], || theme::danger_button("DELETE"));
                            nav::ring(ui, &delete);
                            if delete.clicked() {
                                action = ModalAction::RequestDelete;
                            }
                        }
                        if matches!(modal, Modal::OrderHide(_)) {
                            let select_all =
                                ui.add_sized_fit([120.0, 36.0], || theme::nav_button("SELECT ALL", false));
                            nav::ring(ui, &select_all);
                            if select_all.clicked() {
                                action = ModalAction::SelectAll;
                            }
                        }
                        if history {
                            let clear = ui.add_sized_fit([150.0, 36.0], || theme::danger_button("Clear History"));
                            nav::ring(ui, &clear);
                            if clear.clicked() {
                                action = ModalAction::RequestClear;
                            }
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let confirm_delete = matches!(modal, Modal::ConfirmDelete { .. } | Modal::FirstPlaylist);
                            let cancel = ui.add_sized_fit(
                                [100.0, 36.0],
                                || theme::nav_button(
                                    if confirm_delete {
                                        "NO"
                                    } else if close_only && !history {
                                        "CLOSE"
                                    } else {
                                        "CANCEL"
                                    },
                                    false,
                                ),
                            );
                            nav::ring(ui, &cancel);
                            if cancel.clicked() {
                                action = ModalAction::Dismiss;
                            }
                            if close_only {
                                // Its only way out takes the highlight as it opens, so the keys
                                // move inside it rather than staying on the button behind it.
                                if nav::first_frame(ui.ctx(), modal.title()) {
                                    cancel.request_focus();
                                }
                                // Up and Down scroll About's text.
                                if matches!(modal, Modal::About | Modal::TitleInfo) {
                                    nav::keep_arrows(&cancel, false, true);
                                }
                                nav::claim_and_stay(&cancel);
                                return;
                            }
                            // Adding a playlist is the choice offered, so Yes is teal and takes the highlight.
                            let destructive = clear_cache || confirm_history || (confirm_delete && *modal != Modal::FirstPlaylist);
                            let ok_label = if confirm_delete {
                                "YES"
                            } else if clear_cache {
                                "Clear Cache"
                            } else if confirm_history {
                                "Clear History"
                            } else if *modal == Modal::HubSettings {
                                "APPLY"
                            } else if matches!(modal, Modal::AddPlaylist | Modal::EditPlaylist(_)) {
                                "SAVE"
                            } else {
                                "OK"
                            };
                            let ok_width = if clear_cache || confirm_history { 150.0 } else { 100.0 };
                            let ok = ui.add_enabled(
                                allow_ok,
                                egui::Button::new(
                                    RichText::new(ok_label).color(Color32::WHITE).strong(),
                                )
                                .fill(if !allow_ok {
                                    Color32::from_rgb(12, 64, 68)
                                } else if destructive {
                                    theme::DANGER
                                } else {
                                    TEAL
                                })
                                .min_size(Vec2::new(ok_width, 36.0)),
                            );
                            if nav::first_frame(ui.ctx(), modal.title()) {
                                if destructive {
                                    cancel.request_focus();
                                } else if *modal != Modal::PinPrompt {
                                    if allow_ok {
                                        ok.request_focus();
                                    } else {
                                        // No key can move focus off a disabled button, or off the
                                        // button behind this window that opened it.
                                        nav::leave_text(ui.ctx());
                                    }
                                }
                            }
                            // Drawn last, so a choice already made in the form claims the first key.
                            nav::claim_and_stay(&cancel);
                            nav::ring(ui, &ok);
                            if ok.clicked() && allow_ok {
                                action = ModalAction::Save;
                            }
                        });
                    });
        });

    action
}

const INPUT_H: f32 = 36.0;
const INPUT_INDENT: f32 = 20.0;

fn field_width(ui: &egui::Ui) -> f32 {
    (ui.available_width() - INPUT_INDENT).max(160.0)
}

/// The words are in core's `about.md` and this crate's `about_licences.md`. Up and Down scroll too.
fn about_panel(ui: &mut egui::Ui, height: f32) {
    let blocks = about::page(include_str!("about_licences.md"));
    let keys = ui.input(|input| input.key_down(egui::Key::ArrowUp) as i8 - input.key_down(egui::Key::ArrowDown) as i8);
    egui::Frame::new()
        .fill(POPUP_BOX)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(12)
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("about")
                .auto_shrink(false)
                .max_height(height - 24.0)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    for block in &blocks {
                        about_block(ui, block);
                    }
                    if keys != 0 {
                        ui.scroll_with_delta(Vec2::new(0.0, f32::from(keys) * 6.0));
                        ui.ctx().request_repaint();
                    }
                });
        });
}

/// A movie's or series' title, what its panel says about it line by line, then its whole plot,
/// in a box that scrolls, by Up and Down too (#79).
fn title_info_panel(ui: &mut egui::Ui, draft: &ModalDraft, height: f32) {
    let keys = ui.input(|input| input.key_down(egui::Key::ArrowUp) as i8 - input.key_down(egui::Key::ArrowDown) as i8);
    egui::Frame::new()
        .fill(POPUP_BOX)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(14)
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("title-info")
                .auto_shrink(false)
                .max_height(height - 28.0)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    ui.add(egui::Label::new(RichText::new(&draft.info_title).size(20.0).strong().color(Color32::WHITE)).wrap());
                    ui.add_space(4.0);
                    for fact in &draft.info_facts {
                        let mut job = egui::text::LayoutJob::default();
                        job.wrap.max_width = ui.available_width();
                        job.append(&format!("{}:  ", tr(&fact.label)), 0.0, egui::TextFormat::simple(egui::FontId::new(15.0, theme::text_bold()), Color32::WHITE));
                        job.append(&fact.value, 0.0, egui::TextFormat::simple(egui::FontId::proportional(15.0), TEXT));
                        ui.label(job);
                    }
                    if !draft.info_plot.trim().is_empty() {
                        ui.add_space(6.0);
                        ui.add(egui::Label::new(RichText::new(draft.info_plot.trim()).size(15.0).color(TEXT)).wrap());
                    }
                    if keys != 0 {
                        ui.scroll_with_delta(Vec2::new(0.0, f32::from(keys) * 6.0));
                        ui.ctx().request_repaint();
                    }
                });
        });
}

fn about_block(ui: &mut egui::Ui, block: &about::Block) {
    let (size, color, always_bold) = match block.kind {
        about::BlockKind::Heading(1) => (20.0, Color32::WHITE, true),
        about::BlockKind::Heading(2) => (17.0, Color32::WHITE, true),
        about::BlockKind::Heading(_) => (15.0, Color32::WHITE, true),
        about::BlockKind::Paragraph | about::BlockKind::Bullet => (14.0, TEXT, false),
    };
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = ui.available_width();
    let plain = egui::TextFormat::simple(egui::FontId::proportional(size), color);
    if block.kind == about::BlockKind::Bullet {
        job.append("\u{2022}  ", 0.0, plain.clone());
    }
    for span in &block.spans {
        let format = if span.bold || always_bold {
            egui::TextFormat::simple(egui::FontId::new(size, theme::text_bold()), Color32::WHITE)
        } else {
            plain.clone()
        };
        job.append(&span.text, 0.0, format);
    }
    ui.label(job);
}

fn modal_size(modal: &Modal) -> Vec2 {
    match modal {
        Modal::OrderHide(_) => Vec2::new(640.0, 562.0),
        Modal::AddPlaylist | Modal::EditPlaylist(_) => Vec2::new(460.0, 690.0),
        Modal::Subtitles => Vec2::new(460.0, 400.0),
        Modal::LiveChannel => Vec2::new(460.0, 510.0),
        Modal::Automatic => Vec2::new(460.0, 350.0),
        Modal::TimeFormat => Vec2::new(460.0, 490.0),
        Modal::Language => Vec2::new(460.0, 430.0),
        Modal::Parental => Vec2::new(460.0, 400.0),
        Modal::PinPrompt => Vec2::new(460.0, 270.0),
        Modal::ConfirmClearHistory(_) | Modal::ClearCache => Vec2::new(520.0, 240.0),
        Modal::ClearHistory(_) => Vec2::new(560.0, 522.0),
        Modal::ConfirmDelete { .. } => Vec2::new(420.0, 200.0),
        Modal::FirstPlaylist => Vec2::new(460.0, 210.0),
        Modal::HubSettings => Vec2::new(560.0, 640.0),
        Modal::Tmdb => Vec2::new(460.0, 320.0),
        Modal::Sync => Vec2::new(600.0, 700.0),
        Modal::NewList => Vec2::new(560.0, 300.0),
        Modal::Managed => Vec2::new(460.0, 220.0),
        Modal::About => Vec2::new(560.0, 540.0),
        Modal::TitleInfo => Vec2::new(640.0, 600.0),
        Modal::Backup => Vec2::new(560.0, 660.0),
        _ => Vec2::new(460.0, 300.0),
    }
}

fn style_modal_fields(ui: &mut egui::Ui) {
    let visuals = ui.visuals_mut();
    visuals.extreme_bg_color = FIELD_TEAL;
    visuals.text_edit_bg_color = Some(FIELD_TEAL);
    visuals.selection.bg_fill = TEAL;
    visuals.selection.stroke = egui::Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.inactive.bg_fill = FIELD_TEAL;
    visuals.widgets.inactive.weak_bg_fill = FIELD_TEAL;
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, Color32::from_rgb(64, 140, 144));
    visuals.widgets.hovered.bg_fill = FIELD_TEAL_HOT;
    visuals.widgets.hovered.weak_bg_fill = FIELD_TEAL_HOT;
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, TEAL);
    visuals.widgets.active.bg_fill = TEAL;
    visuals.widgets.active.weak_bg_fill = TEAL;
}

fn form(ui: &mut egui::Ui, body: impl FnOnce(&mut egui::Ui)) {
    ui.scope(|ui| {
        ui.set_width(ui.available_width());
        ui.with_layout(egui::Layout::top_down(egui::Align::Min), body);
    });
}

fn field_label(ui: &mut egui::Ui, text: &str) {
    ui.label(theme::bold_text(text, 16.0));
    ui.add_space(4.0);
}

fn input_slot(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let width = field_width(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(INPUT_INDENT);
        ui.allocate_ui_with_layout(
            Vec2::new(width, INPUT_H),
            egui::Layout::left_to_right(egui::Align::Center),
            add,
        );
    });
    ui.add_space(8.0);
}

fn choice_bool(ui: &mut egui::Ui, draft: &mut ModalDraft) {
    form(ui, |ui| {
        field_label(ui, "Time Format");
        radio_row(ui, "12 hour format", !draft.time_24h, || draft.time_24h = false);
        radio_row(ui, "24 hour format", draft.time_24h, || draft.time_24h = true);
        ui.add_space(8.0);
        field_label(ui, "Date Format");
        for format in DateFormat::ALL {
            radio_row(ui, format.label(), draft.date_format == format, || draft.date_format = format);
        }
    });
}

fn live_channel(ui: &mut egui::Ui, draft: &mut ModalDraft) {
    form(ui, |ui| {
        field_label(ui, "Live Stream Format");
        for fmt in [StreamFormat::Default, StreamFormat::MpegTs, StreamFormat::Hls] {
            radio_row(ui, fmt.label(), draft.stream_format == fmt, || {
                draft.stream_format = fmt
            });
        }
        ui.label(
            RichText::new("Applies to Xtream playlists. M3U channels play the format the playlist lists.")
                .color(TEXT_MUTED)
                .size(14.0),
        );
        ui.add_space(8.0);
        field_label(ui, "Live Channel Sort");
        for sort in [ChannelSort::Default, ChannelSort::Az, ChannelSort::Za] {
            radio_row(ui, sort.label(), draft.channel_sort == sort, || {
                draft.channel_sort = sort
            });
        }
    });
}

fn automatic(ui: &mut egui::Ui, draft: &mut ModalDraft) {
    form(ui, |ui| {
        field_label(ui, "Refresh Settings");
        for opt in [AutoUpdate::EveryTime, AutoUpdate::Daily, AutoUpdate::TwoDays] {
            radio_row(ui, opt.label(), draft.auto_update == opt, || {
                draft.auto_update = opt
            });
        }
        ui.label(
            RichText::new("The list always updates when the app starts. This sets how often it updates while the app stays open.")
                .color(TEXT_MUTED)
                .size(14.0),
        );
    });
}

fn subtitles(ui: &mut egui::Ui, draft: &mut ModalDraft) {
    form(ui, |ui| {
        field_label(ui, "Subtitles");
        check_input(ui, "Enable Subtitle", &mut draft.subtitles.enabled);
        field_label(ui, "Subtitle Size");
        input_slot(ui, |ui| {
            let size = ui.add_sized_fit(
                [ui.available_width(), INPUT_H],
                || egui::Slider::new(&mut draft.subtitles.size, 12.0..=72.0).suffix("px"),
            );
            // Left and Right change the size.
            nav::keep_arrows(&size, true, false);
        });
        ui.label(
            RichText::new("Subtitle color and background use the saved RGB values.")
                .color(TEXT_MUTED)
                .size(14.0),
        );
    });
}

fn tmdb_form(ui: &mut egui::Ui, draft: &mut ModalDraft) {
    form(ui, |ui| {
        field_label(ui, "Access Token");
        text_input(ui, &mut draft.tmdb_api_key, false);
        ui.label(
            RichText::new(
                "Enter your own TMDB read access token or API key. Without one, posters, plots, and cast are not looked up.",
            )
            .color(TEXT_MUTED)
            .size(14.0),
        );
    });
}

fn sync_button(ui: &mut egui::Ui, label: &str, enabled: bool) -> bool {
    let button = ui.add_enabled_ui(enabled, |ui| ui.add_sized_fit([150.0, 36.0], || theme::nav_button(label, false))).inner;
    nav::ring(ui, &button);
    button.clicked()
}

/// Remove, or the question before it (#98): it cannot be undone without a new access token.
fn remove_hub_row(ui: &mut egui::Ui, draft: &mut ModalDraft, name: &str, label: &str, picked: &mut Option<SyncAction>) {
    if !draft.sync_remove_confirm {
        let width = ui.fonts(|fonts| fonts.layout_no_wrap(tr(label).to_string(), egui::FontId::proportional(15.0), TEXT).size().x) + 40.0;
        let button = ui.add_sized_fit([width.max(150.0), 36.0], || theme::nav_button(label, false));
        nav::ring(ui, &button);
        if button.clicked() {
            draft.sync_remove_confirm = true;
        }
        return;
    }
    ui.label(RichText::new(tf!("Remove {name}? Its playlists go from this PC, and using it again needs a new access token. Your own playlists stay.", name)).color(TEXT).size(15.0));
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if sync_button(ui, "Remove", true) {
            draft.sync_remove_confirm = false;
            *picked = Some(SyncAction::RemoveHub);
        }
        ui.add_space(8.0);
        let keep = ui.add_sized_fit([150.0, 36.0], || theme::nav_button("Keep", false));
        nav::ring(ui, &keep);
        if keep.clicked() {
            draft.sync_remove_confirm = false;
        }
    });
}

fn sync_note(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).color(TEXT_MUTED).size(14.0));
}

fn sync_error(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).color(theme::PROBLEM).size(15.0));
}

/// Make a backup of this computer's own playlists and settings, or restore one.
fn backup_panel(ui: &mut egui::Ui, draft: &mut ModalDraft, view: &BackupView) -> Option<BackupAction> {
    let mut picked = None;
    form(ui, |ui| {
        field_label(ui, "Make a Backup");
        sync_note(ui, "Saves the playlists added here with their logins, favourites, history, and locks, and your settings, in one file sealed with a password. A Sync Hub sends its own playlists again.");
        ui.add_space(8.0);
        text_field(ui, "Password, at least 6 characters", &mut draft.backup_password, true);
        text_field(ui, "Repeat the password", &mut draft.backup_repeat, true);
        ui.horizontal(|ui| {
            ui.add_space(INPUT_INDENT);
            if sync_button(ui, if view.busy { "Working..." } else { "Save Backup" }, !view.busy) {
                picked = Some(BackupAction::Save);
            }
            if sync_button(ui, "Open Folder", true) {
                picked = Some(BackupAction::OpenFolder);
            }
        });
        ui.add_space(4.0);
        backup_status(ui, view, true);
        sync_note(ui, &tf!("Saved in {folder}. Keep a copy somewhere else too.", folder = view.folder));
        ui.add_space(16.0);

        field_label(ui, "Restore a Backup");
        if view.found.is_empty() {
            sync_note(ui, "No backups found in that folder, Downloads, Documents, or on the Desktop. Put a backup file in one of them to restore it.");
        }
        for (index, found) in view.found.iter().enumerate() {
            let day = view.days.get(index).map(String::as_str).unwrap_or(&found.day);
            radio_row(ui, &format!("{day}   {}", found.name), draft.restore_pick == Some(index), || {
                draft.restore_pick = Some(index);
                draft.restore_confirm = false;
            });
        }
        if !view.found.is_empty() {
            ui.add_space(4.0);
            text_field(ui, "The backup's password", &mut draft.restore_password, true);
            let chosen = draft.restore_pick.and_then(|index| view.found.get(index));
            if !draft.restore_confirm {
                ui.horizontal(|ui| {
                    ui.add_space(INPUT_INDENT);
                    if sync_button(ui, "Restore", chosen.is_some() && !draft.restore_password.is_empty() && !view.busy) {
                        draft.restore_confirm = true;
                    }
                });
            } else if let Some(found) = chosen {
                sync_error(ui, "This replaces the playlists added here, their favourites and history, and your settings with the backup's.");
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add_space(INPUT_INDENT);
                    let replace = ui.add_enabled_ui(!view.busy, |ui| ui.add_sized_fit([170.0, 36.0], || theme::danger_button("Replace Everything"))).inner;
                    nav::ring(ui, &replace);
                    if replace.clicked() {
                        picked = Some(BackupAction::Restore(found.path.clone()));
                        draft.restore_confirm = false;
                    }
                    if sync_button(ui, "Keep What's Here", true) {
                        draft.restore_confirm = false;
                    }
                    // Below the window's fold otherwise.
                    replace.scroll_to_me(None);
                });
            }
        }
        // An earlier outcome would sit under a new question.
        if !draft.restore_confirm {
            backup_status(ui, view, false);
        }
    });
    picked
}

fn backup_status(ui: &mut egui::Ui, view: &BackupView, saving: bool) {
    if let Some((ok, text, _)) = view.status.as_ref().filter(|status| status.2 == saving) {
        ui.add_space(4.0);
        let said = ui.label(RichText::new(text).color(if *ok { TEXT } else { theme::PROBLEM }).size(15.0));
        said.scroll_to_me(None);
        ui.add_space(4.0);
    }
}

fn sync_panel(ui: &mut egui::Ui, draft: &mut ModalDraft, view: &SyncView) -> Option<SyncAction> {
    let mut picked = None;
    form(ui, |ui| {
        field_label(ui, "This device");
        for (role, label) in [
            (SyncRole::Off, "Standalone"),
            (SyncRole::Client, "Use Sync Hub: get playlists and settings from it"),
            (SyncRole::Hub, "Sync Hub: run one on this PC for other devices"),
        ] {
            radio_row(ui, label, view.role == role, || {
                if view.role != role {
                    picked = Some(SyncAction::SetRole(role));
                }
            });
        }
        ui.add_space(6.0);
        if !view.error.is_empty() {
            sync_error(ui, &view.error);
            ui.add_space(6.0);
        }
        match (view.role, &view.linked_with) {
            // A hub Standalone set aside can still be removed, as when it is gone for good (#98).
            (SyncRole::Off, _) => {
                if let Some(name) = &view.removable {
                    sync_note(ui, &tf!("{name} is set aside. Use Sync Hub connects to it again without pairing.", name));
                    ui.add_space(8.0);
                    remove_hub_row(ui, draft, name, &tf!("Remove {name}", name), &mut picked);
                }
            }
            (SyncRole::Hub, _) => hub_panel(ui, view, &mut picked),
            (SyncRole::Client, Some(hub)) => {
                field_label(ui, "Paired with");
                ui.label(RichText::new(hub).color(TEXT).size(16.0));
                if !view.status.is_empty() {
                    ui.add_space(4.0);
                    ui.label(RichText::new(&view.status).color(theme::HUB_YELLOW).size(14.0));
                }
                ui.add_space(8.0);
                if draft.sync_remove_confirm {
                    let name = view.removable.clone().unwrap_or_else(|| hub.clone());
                    remove_hub_row(ui, draft, &name, "Remove Sync Hub", &mut picked);
                } else {
                    ui.horizontal(|ui| {
                        if sync_button(ui, "Refresh Settings", !view.busy) {
                            picked = Some(SyncAction::Refresh);
                        }
                        ui.add_space(8.0);
                        if sync_button(ui, "Remove Sync Hub", true) {
                            draft.sync_remove_confirm = true;
                        }
                    });
                }
                ui.add_space(8.0);
                sync_note(ui, "Choosing Standalone or Sync Hub keeps a copy here to edit. Use Sync Hub then connects again without pairing, unless the hub removed this PC.");
            }
            (SyncRole::Client, None) => sync_pair_form(ui, draft, view, &mut picked),
        }
    });
    picked
}

/// The hub this PC runs (#77): whether it is running, its options, its admin page and setup
/// token, and how devices reach it.
fn hub_panel(ui: &mut egui::Ui, view: &SyncView, picked: &mut Option<SyncAction>) {
    let hub = &view.hub;
    let width = field_width(ui);
    // How it is, in a box of its own.
    ui.horizontal(|ui| {
        ui.add_space(INPUT_INDENT);
        egui::Frame::new().fill(POPUP_BOX).corner_radius(CornerRadius::same(8)).inner_margin(14).show(ui, |ui| {
          ui.vertical(|ui| {
            ui.set_width(width - 28.0);
            ui.horizontal(|ui| {
                let (colour, words) = if hub.running {
                    (Color32::from_rgb(64, 200, 120), "Running")
                } else if hub.starting {
                    (theme::HUB_YELLOW, "Starting...")
                } else {
                    (theme::PROBLEM, "Not running")
                };
                let (dot, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                ui.painter().circle_filled(dot.center(), 6.0, colour);
                ui.label(theme::bold_text(words, 16.0));
                if hub.running {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add(egui::Label::new(RichText::new(&hub.name).color(TEXT).size(16.0)).truncate());
                    });
                }
            });
            if hub.running {
                let playlists = if hub.playlists == 1 { "1 playlist".to_string() } else { tf!("{playlists} playlists", playlists = hub.playlists) };
                let devices = if hub.clients == 1 { "1 paired device".to_string() } else { tf!("{clients} paired devices", clients = hub.clients) };
                ui.add_space(2.0);
                sync_note(ui, &format!("{playlists}, {devices}."));
                ui.add_space(2.0);
                sync_note(ui, if hub.background {
                    "Runs in the background: it stays after OpenIPTV closes, and starts when you sign in."
                } else {
                    "Runs while OpenIPTV is open."
                });
            }
            if !hub.error.is_empty() {
                ui.add_space(4.0);
                ui.add(egui::Label::new(RichText::new(&hub.error).color(theme::PROBLEM).size(15.0)).wrap());
            }
          });
        });
    });
    ui.add_space(10.0);
    if hub.running {
        field_label(ui, "Admin page");
        button_row(ui, |ui| {
            ui.label(RichText::new(&hub.admin_url).color(TEXT).size(16.0));
            ui.add_space(6.0);
            if primary_button(ui, "Open Admin Page", 170.0, true) {
                *picked = Some(SyncAction::OpenAdminPage(hub.admin_url.clone()));
            }
            if sync_button(ui, "Hub Settings", true) {
                *picked = Some(SyncAction::HubSettings);
            }
        });
        if hub.watch {
            ui.add_space(4.0);
            field_label(ui, "Watch");
            button_row(ui, |ui| {
                let watch = format!("{}/watch/", hub.admin_url);
                ui.label(RichText::new(&watch).color(TEXT).size(16.0));
                ui.add_space(6.0);
                if sync_button(ui, "Open Watch", true) {
                    *picked = Some(SyncAction::OpenAdminPage(watch.clone()));
                }
            });
        }
        ui.add_space(4.0);
    } else {
        button_row(ui, |ui| {
            if sync_button(ui, "Hub Settings", true) {
                *picked = Some(SyncAction::HubSettings);
            }
        });
    }
    if hub.running {
        if let Some(token) = &hub.setup_token {
            field_label(ui, "Setup token");
            button_row(ui, |ui| {
                ui.label(RichText::new(token).color(TEXT).size(16.0).monospace());
                ui.add_space(10.0);
                if sync_button(ui, "Copy", true) {
                    ui.ctx().copy_text(token.clone());
                }
            });
            indented_note(ui, "The admin page asks for this once, to choose its login.");
            ui.add_space(8.0);
        }
        if !hub.addresses.is_empty() {
            let addresses: Vec<String> = hub.addresses.iter().map(|address| format!("{address}:{}", hub.sync_port)).collect();
            field_label(ui, "Devices");
            indented_note(ui, &tf!("TVs and desktops on this network find it by themselves, or can enter {addresses}. Pair them with an access token from the admin page.", addresses = addresses.join(" or ")));
        }
    }
}

/// The options of the hub this PC runs, which the hub run on its own takes from its environment
/// (#77). Apply saves them and restarts it.
fn hub_settings_form(ui: &mut egui::Ui, draft: &mut ModalDraft) {
    form(ui, |ui| {
        text_field(ui, "Name devices see (empty for this computer's name)", &mut draft.hub.name, false);
        let width = field_width(ui);
        ui.horizontal(|ui| {
            ui.add_space(INPUT_INDENT);
            ui.scope(|ui| {
                ui.set_width(width);
                ui.columns(2, |columns| {
                    small_field(&mut columns[0], "Admin page port", &mut draft.hub_admin_port);
                    small_field(&mut columns[1], "Device port", &mut draft.sync_port);
                });
            });
        });
        text_field(ui, "Address behind a reverse proxy, such as hub.example.com (optional)", &mut draft.hub.public_url, false);
        check_input(ui, "Watch: the player for browsers and phones, at /watch/", &mut draft.hub.watch);
        check_input(ui, "Offer app updates to paired Android devices", &mut draft.hub.updates);
        if draft.hub.updates {
            text_field(ui, "Repository address (empty for OpenIPTV's own)", &mut draft.hub.update_repo, false);
            text_field(ui, "Read-only token, for a private repository", &mut draft.hub.update_token, true);
        }
        check_input(ui, "Keep running after OpenIPTV closes, and start when I sign in", &mut draft.hub.background);
        indented_note(ui, "Profiles, playlists, devices, and Watch's logins are managed on the admin page. Apply restarts the hub, and paired devices reconnect by themselves.");
        if !draft.hub_problem.is_empty() {
            ui.add_space(6.0);
            sync_error(ui, &draft.hub_problem);
        }
    });
}

/// A row of a button's height, lined up with the fields, whose words and buttons share a centre line.
fn button_row(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    let width = field_width(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(INPUT_INDENT);
        ui.allocate_ui_with_layout(Vec2::new(width, 36.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            add(ui);
        });
    });
    ui.add_space(6.0);
}

/// A muted note lined up with the fields.
fn indented_note(ui: &mut egui::Ui, text: &str) {
    ui.horizontal(|ui| {
        ui.add_space(INPUT_INDENT);
        ui.scope(|ui| {
            ui.set_max_width(field_width(ui));
            ui.add(egui::Label::new(RichText::new(text).color(TEXT_MUTED).size(14.0)).wrap());
        });
    });
}

/// A labelled field that fills its column, as a port beside another.
fn small_field(ui: &mut egui::Ui, label: &str, value: &mut String) {
    ui.label(theme::bold_text(label, 15.0));
    ui.add_space(4.0);
    let width = ui.available_width();
    let field = theme::rounded_text_field(ui, value, width, "", false, false);
    nav::note_typing(ui, &field);
    ui.add_space(8.0);
}

/// The one teal button of a group, as Open Admin Page and Apply.
fn primary_button(ui: &mut egui::Ui, label: &str, width: f32, enabled: bool) -> bool {
    let fill = if enabled { TEAL } else { Color32::from_rgb(12, 64, 68) };
    let button = ui
        .add_enabled_ui(enabled, |ui| ui.add_sized_fit([width, 36.0], || egui::Button::new(RichText::new(label).color(Color32::WHITE).size(16.0)).fill(fill)))
        .inner;
    nav::ring(ui, &button);
    button.clicked()
}

fn sync_pair_form(ui: &mut egui::Ui, draft: &mut ModalDraft, view: &SyncView, picked: &mut Option<SyncAction>) {
    if view.found.is_empty() {
        sync_note(ui, "Looking for Sync Hubs on this network. You can also enter an address.");
    } else {
        field_label(ui, "Found on this network");
        let mut offered_urls: Vec<&str> = Vec::new();
        for server in &view.found {
            let chosen = draft.sync_host.trim() == server.host && draft.sync_port.trim() == server.port.to_string();
            radio_row(ui, &format!("{} ({})", server.name, server.host), chosen, || {
                draft.sync_host.clone_from(&server.host);
                draft.sync_port = server.port.to_string();
            });
            // Its address behind a reverse proxy, once a hub (#99), which works away from home too.
            if !server.url.is_empty() && !offered_urls.contains(&server.url.as_str()) {
                offered_urls.push(&server.url);
                let chosen = draft.sync_host.trim() == server.url;
                radio_row(ui, &format!("{} ({})", server.name, server.url), chosen, || {
                    draft.sync_host.clone_from(&server.url);
                });
            }
        }
    }
    ui.add_space(6.0);
    // Side by side, because the button below them has to fit a small window with hubs listed.
    // A whole address, as hub.example.com behind a reverse proxy, needs no port (#99).
    if openiptv_core::sync::client::is_whole_address(&draft.sync_host) {
        ui.columns(2, |columns| text_field(&mut columns[0], "Sync Hub address", &mut draft.sync_host, false));
    } else {
        ui.columns(2, |columns| {
            text_field(&mut columns[0], "Sync Hub address", &mut draft.sync_host, false);
            text_field(&mut columns[1], "Port", &mut draft.sync_port, false);
        });
    }
    text_field(ui, "Access token from the hub's admin page", &mut draft.sync_pin, false);
    let label = if view.busy { "Pairing..." } else { "Pair" };
    // Beside the button, because a line below it falls outside the window when hubs are listed.
    ui.horizontal(|ui| {
        ui.add_space(INPUT_INDENT - ui.spacing().item_spacing.x);
        if sync_button(ui, label, !view.busy && !draft.sync_host.trim().is_empty() && !draft.sync_pin.trim().is_empty()) {
            *picked = Some(SyncAction::Pair);
        }
        for message in [&draft.sync_error, &view.status] {
            if !message.is_empty() && !view.busy {
                ui.add(egui::Label::new(RichText::new(message).color(theme::PROBLEM).size(15.0)).wrap());
            }
        }
    });
}

fn new_list_prompt(ui: &mut egui::Ui, name: &str) -> Option<SyncAction> {
    let mut picked = None;
    ui.label(RichText::new(tf!("{name} has new playlists and settings for this device.", name)).color(TEXT).size(16.0));
    ui.add_space(10.0);
    ui.label(RichText::new("Accept & Sync").color(TEXT).strong().size(15.0));
    sync_note(ui, "Replaces this device's playlists and settings with the hub's, including any playlist you added here, and makes them read-only. Favourites and watch history stay.");
    ui.add_space(8.0);
    ui.label(RichText::new("Decline & Keep Local").color(TEXT).strong().size(15.0));
    sync_note(ui, "Keeps everything here as it is, and disconnects this device from the Sync Hub.");
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        let accept = ui.add_sized_fit([170.0, 36.0], || theme::danger_button("Accept & Sync"));
        nav::ring(ui, &accept);
        if accept.clicked() {
            picked = Some(SyncAction::AcceptList);
        }
        let decline = ui.add_sized_fit([190.0, 36.0], || theme::nav_button("Decline & Keep Local", false));
        nav::ring(ui, &decline);
        if decline.clicked() {
            picked = Some(SyncAction::DeclineList);
        }
        // Keeping things as they are is what Enter does by itself.
        let opened = ui.ctx().data(|data| data.get_temp::<String>(egui::Id::new("nav-modal-title"))) != Some(Modal::NewList.title().to_string());
        if opened {
            ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new("nav-modal-title"), Modal::NewList.title().to_string()));
            decline.request_focus();
        }
    });
    picked
}

fn parental(ui: &mut egui::Ui, draft: &mut ModalDraft) {
    form(ui, |ui| {
        if draft.pin_set {
            check_input(ui, "Enable parental lock", &mut draft.parental_enabled);
            text_field(ui, "New PIN (optional)", &mut draft.new_pin, true);
        } else {
            text_field(ui, "Choose a PIN (4 to 8 digits)", &mut draft.new_pin, true);
        }
        text_field(ui, "Repeat the PIN", &mut draft.repeat_pin, true);
        if !draft.pin_set && !draft.adult_categories.is_empty() {
            let names = draft.adult_categories.join(", ");
            let text = tf!("Also lock these categories: {names}", names);
            check_input(ui, &text, &mut draft.lock_adult);
        }
        ui.label(
            RichText::new("Lock categories under Hide & Reorder, and single channels or titles with their padlock button.")
                .color(TEXT_MUTED)
                .size(14.0),
        );
        pin_error(ui, draft);
    });
}

fn pin_error(ui: &mut egui::Ui, draft: &ModalDraft) {
    if !draft.pin_error.is_empty() {
        ui.add_space(6.0);
        ui.label(RichText::new(&draft.pin_error).color(theme::PROBLEM).size(15.0));
    }
}

/// True when Enter was pressed in the field.
fn pin_prompt(ui: &mut egui::Ui, draft: &mut ModalDraft, modal: &Modal) -> bool {
    let mut submit = false;
    form(ui, |ui| {
        field_label(ui, "This needs your PIN");
        let width = field_width(ui);
        let waiting = draft.pin_wait > 0;
        ui.add_enabled_ui(!waiting, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(INPUT_INDENT);
                let field = theme::rounded_text_field(ui, &mut draft.pin_entry, width, "", true, false);
                nav::note_typing(ui, &field);
                let opened = ui.ctx().data(|data| {
                    data.get_temp::<String>(egui::Id::new("nav-modal-title"))
                }) != Some(modal.title().to_string());
                submit = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                // Enter gives up the field, and a wrong PIN should be easy to retype.
                if opened || ui.memory(|memory| memory.focused().is_none()) {
                    field.request_focus();
                }
            });
        });
        if waiting {
            ui.add_space(6.0);
            let text = tf!("Too many wrong tries. Try again in {pin_wait} seconds.", pin_wait = draft.pin_wait);
            ui.label(RichText::new(text).color(TEXT_MUTED).size(15.0));
        } else {
            pin_error(ui, draft);
        }
    });
    submit
}

fn language(ui: &mut egui::Ui, draft: &mut ModalDraft) {
    form(ui, |ui| {
        field_label(ui, "Language");
        let chosen = openiptv_core::i18n::Language::from_setting(&draft.language);
        // Each language by its own name, which is not a translated word.
        for language in openiptv_core::i18n::Language::ALL {
            radio_row(ui, language.native_name(), chosen == language, || {
                draft.language = language.setting().to_string();
            });
        }
    });
}

enum RowMove {
    Up(usize),
    Down(usize),
    Top(usize),
}

fn order_hide(ui: &mut egui::Ui, draft: &mut ModalDraft) -> Option<SyncAction> {
    let mut picked = None;
    form(ui, |ui| {
        field_label(ui, "Categories");
        let lock_note = if let Some(hub) = &draft.categories_from {
            if draft.categories_own {
                tf!("Tick to hide. Your order stays when {hub} sends its settings again. Locks come from {hub}.", hub)
            } else {
                tf!("Tick to hide. These follow {hub} until you change them here. Locks come from {hub}.", hub)
            }
        } else if draft.pin_set {
            "Tick to hide. Use the padlock to lock a category behind your PIN.".to_string()
        } else {
            "Tick to hide. To lock categories, first set a PIN under Parental Control.".to_string()
        };
        let from_hub = draft.categories_from.is_some();
        ui.label(RichText::new(lock_note).color(if from_hub { theme::HUB_YELLOW } else { TEXT_MUTED }).size(14.0));
        if draft.categories_from.is_some() && draft.categories_own {
            ui.add_space(4.0);
            let reset = ui.add_sized_fit([220.0, 32.0], || theme::nav_button("Use the Sync Hub's Order", false));
            nav::ring(ui, &reset);
            if reset.clicked() {
                picked = Some(SyncAction::UseHubCategories);
            }
        }
        let can_lock = draft.pin_set && draft.categories_from.is_none();
        let mut toggle_lock = None;
        let mut action = None;
        let len = draft.categories.len();
        egui::Frame::new()
            .fill(Color32::from_rgb(6, 36, 40))
            .stroke(egui::Stroke::new(1.0_f32, Color32::from_rgb(48, 112, 116)))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(8)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::vertical()
                    .max_height(300.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if len == 0 {
                            ui.label(RichText::new("No categories in this list.").color(TEXT_MUTED));
                            return;
                        }
                        for i in 0..len {
                            let name = draft.categories[i].name.clone();
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                if arrow_button(ui, RowGlyph::Down, i + 1 < len).clicked() {
                                    action = Some(RowMove::Down(i));
                                }
                                if arrow_button(ui, RowGlyph::Up, i > 0).clicked() {
                                    action = Some(RowMove::Up(i));
                                }
                                if arrow_button(ui, RowGlyph::ToTop, i > 0).clicked() {
                                    action = Some(RowMove::Top(i));
                                }
                                ui.add_space(6.0);
                                ui.label(RichText::new(name.as_str()).strong().size(16.0).color(TEXT));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.checkbox(&mut draft.categories[i].hidden, "");
                                    let locked = draft.locked_categories.contains(&name);
                                    if lock_toggle(ui, locked, can_lock).clicked() {
                                        toggle_lock = Some(name.clone());
                                    }
                                });
                            });
                            ui.add_space(4.0);
                        }
                    });
            });
        if let Some(name) = toggle_lock {
            if let Some(at) = draft.locked_categories.iter().position(|locked| *locked == name) {
                draft.locked_categories.remove(at);
            } else {
                draft.locked_categories.push(name);
            }
        }
        match action {
            Some(RowMove::Up(i)) if i > 0 => draft.categories.swap(i, i - 1),
            Some(RowMove::Down(i)) if i + 1 < draft.categories.len() => {
                draft.categories.swap(i, i + 1);
            }
            Some(RowMove::Top(i)) if i > 0 => {
                let row = draft.categories.remove(i);
                draft.categories.insert(0, row);
            }
            _ => {}
        }
    });
    picked
}

fn lock_toggle(ui: &mut egui::Ui, locked: bool, enabled: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(
        Vec2::splat(28.0),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    let fill = if locked {
        TEAL
    } else if enabled && response.hovered() {
        FIELD_TEAL_HOT
    } else {
        FIELD_TEAL
    };
    ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
    nav::ring_with(ui, &response, 6.0);
    let color = if locked || enabled {
        Color32::WHITE
    } else {
        Color32::from_rgb(90, 100, 120)
    };
    crate::catalog_view::paint_padlock(ui.painter(), rect.center(), 18.0, color);
    response
}

pub(crate) enum RowGlyph {
    Down,
    Up,
    ToTop,
}

pub(crate) fn arrow_button(ui: &mut egui::Ui, glyph: RowGlyph, enabled: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(
        Vec2::splat(28.0),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    let fill = if enabled && response.hovered() {
        FIELD_TEAL_HOT
    } else {
        FIELD_TEAL
    };
    ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
    nav::ring_with(ui, &response, 6.0);
    let color = if enabled {
        Color32::WHITE
    } else {
        Color32::from_rgb(90, 100, 120)
    };
    paint_row_glyph(ui.painter(), rect, glyph, color);
    response
}

fn paint_row_glyph(painter: &egui::Painter, rect: egui::Rect, glyph: RowGlyph, color: Color32) {
    let stroke = egui::Stroke::new(1.7_f32, color);
    let center = rect.center();
    match glyph {
        RowGlyph::Down => paint_chevron(painter, center, 6.0, false, stroke),
        RowGlyph::Up => paint_chevron(painter, center, 6.0, true, stroke),
        RowGlyph::ToTop => {
            painter.line_segment(
                [
                    egui::pos2(center.x - 7.0, center.y - 8.0),
                    egui::pos2(center.x + 7.0, center.y - 8.0),
                ],
                stroke,
            );
            paint_chevron(painter, center + Vec2::new(0.0, -1.5), 5.5, true, stroke);
            paint_chevron(painter, center + Vec2::new(0.0, 5.5), 5.5, true, stroke);
        }
    }
}

fn paint_chevron(painter: &egui::Painter, center: egui::Pos2, half: f32, up: bool, stroke: egui::Stroke) {
    let tip = if up { center.y - 4.0 } else { center.y + 4.0 };
    let base = if up { center.y + 3.0 } else { center.y - 3.0 };
    painter.line_segment(
        [egui::pos2(center.x - half, base), egui::pos2(center.x, tip)],
        stroke,
    );
    painter.line_segment(
        [egui::pos2(center.x, tip), egui::pos2(center.x + half, base)],
        stroke,
    );
}

fn playlist_form(ui: &mut egui::Ui, draft: &mut ModalDraft) {
    form(ui, |ui| {
        field_label(ui, "Playlist Type");
        let m3u = choice_button(ui, "ADD M3U URL", !draft.kind_xtream);
        let xt = choice_button(ui, "XTREAM-CODES-API", draft.kind_xtream);
        if m3u {
            draft.kind_xtream = false;
        }
        if xt {
            draft.kind_xtream = true;
        }
        text_field(ui, "Playlist Name", &mut draft.playlist_name, false);
        if draft.kind_xtream {
            text_field(ui, "Host", &mut draft.host, false);
            text_field(ui, "Username", &mut draft.username, false);
            text_field(ui, "Password", &mut draft.password, true);
        } else {
            text_field(ui, "Enter M3U", &mut draft.m3u_url, false);
        }
        text_field(ui, "EPG URL (optional)", &mut draft.epg_url, false);
        ui.label(
            RichText::new("An XMLTV guide (.xml or .xml.gz). Leave empty to use the guide the playlist provides.")
                .color(TEXT_MUTED)
                .size(14.0),
        );
    });
}

fn choice_button(ui: &mut egui::Ui, label: &str, selected: bool) -> bool {
    let mut clicked = false;
    let width = field_width(ui);
    input_slot(ui, |ui| {
        let fill = if selected { TEAL } else { FIELD_TEAL };
        let mut face = egui::Button::new(RichText::new(label).color(Color32::WHITE).size(16.0)).fill(fill);
        if selected {
            face = face.stroke(egui::Stroke::new(2.0_f32, Color32::WHITE));
        }
        let button = ui.add_sized_fit([width, INPUT_H], || face);
        // Starting on the choice already made. Anywhere else, the ring looks like the selection.
        if selected {
            nav::claim_and_stay(&button);
        }
        nav::ring(ui, &button);
        clicked = button.clicked();
    });
    clicked
}

fn text_field(ui: &mut egui::Ui, label: &str, value: &mut String, password: bool) {
    field_label(ui, label);
    text_input(ui, value, password);
}

fn text_input(ui: &mut egui::Ui, value: &mut String, password: bool) {
    let width = field_width(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(INPUT_INDENT);
        let field = theme::rounded_text_field(ui, value, width, "", password, false);
        nav::note_typing(ui, &field);
    });
    ui.add_space(8.0);
}

fn check_input(ui: &mut egui::Ui, text: &str, value: &mut bool) {
    input_slot(ui, |ui| {
        let response = ui.checkbox(value, RichText::new(text).color(TEXT).size(15.0));
        nav::ring(ui, &response);
    });
}

fn radio_row(ui: &mut egui::Ui, label: &str, selected: bool, on: impl FnOnce()) {
    let width = field_width(ui);
    let fill = if selected { TEAL } else { FIELD_TEAL };
    let (rect, response) = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(INPUT_INDENT);
            ui.allocate_exact_size(Vec2::new(width, INPUT_H), Sense::click())
        })
        .inner;
    ui.add_space(6.0);
    ui.painter()
        .rect_filled(rect, CornerRadius::same(4), fill);
    if selected {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(4),
            egui::Stroke::new(1.0_f32, Color32::from_rgb(150, 220, 220)),
            egui::StrokeKind::Inside,
        );
    }
    let (label, font) = crate::tr::fit_font_to(label, egui::FontId::proportional(15.0), rect.width() - 52.0);
    ui.painter().text(rect.left_center() + Vec2::new(12.0, 0.0), Align2::LEFT_CENTER, label, font, TEXT);
    let mark = if selected { "☑" } else { "☐" };
    ui.painter().text(
        rect.right_center() - Vec2::new(12.0, 0.0),
        Align2::RIGHT_CENTER,
        mark,
        egui::FontId::proportional(16.0),
        TEXT,
    );
    if selected {
        nav::claim_and_stay(&response);
    }
    nav::ring(ui, &response);
    if response.clicked() {
        on();
    }
}

fn history_panel(ui: &mut egui::Ui, kind: HistoryKind, lines: &[String]) {
    let note = match kind {
        HistoryKind::Channels => "Channels watched for more than 10 minutes.",
        HistoryKind::Movies => "Movies watched for more than 10% of their duration.",
        HistoryKind::Series => "Series and episodes watched for more than 10% of their duration.",
    };
    ui.label(RichText::new(note).color(TEXT_MUTED).size(15.0));
    ui.add_space(8.0);
    egui::Frame::new()
        .fill(Color32::from_rgb(6, 36, 40))
        .stroke(egui::Stroke::new(1.0_f32, Color32::from_rgb(48, 112, 116)))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(8)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::ScrollArea::vertical()
                .max_height(260.0)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if lines.is_empty() {
                        ui.label(RichText::new("Nothing in this history yet.").color(TEXT_MUTED));
                        return;
                    }
                    for line in lines {
                        ui.label(RichText::new(line).color(TEXT).size(15.0));
                        ui.add_space(4.0);
                    }
                });
        });
}

fn clear_history_copy(kind: HistoryKind) -> &'static str {
    match kind {
        HistoryKind::Channels => {
            "This clears channel history, Catch Up, and Favourites for Live TV. This cannot be undone."
        }
        HistoryKind::Movies => {
            "This clears movie history, Catch Up, and Favourites for Movies. This cannot be undone."
        }
        HistoryKind::Series => {
            "This clears series history, Catch Up, and Favourites for Series. This cannot be undone."
        }
    }
}

fn clear_cache_copy() -> &'static str {
    "This clears the artwork cache and all history for Channels, Movies, and Series. Catch Up and Favourites are removed as well. This cannot be undone."
}

/// `skip_profiles` is "Skip profiles screen", shown while a Sync Hub profile is open.
/// `managed` shows the settings the Sync Hub sets in its yellow. `update` is a newer release's
/// version, whose page the button under the grid opens; without one it opens the releases.
pub fn settings_hub_full(ui: &mut egui::Ui, note: Option<&str>, skip_profiles: Option<bool>, managed: bool, update: Option<&str>) -> SettingsPick {
    let mut pick = SettingsPick::None;
    // Read across, as on the TV (#44, #45). `columns` fills a column at a time, so the
    // list goes down each column in turn.
    let items = [
        ("Language", SettingsPick::Modal(Modal::Language)),
        ("Parental Control", SettingsPick::Modal(Modal::Parental)),
        ("Watch History", SettingsPick::Modal(Modal::ClearHistory(HistoryKind::Channels))),
        ("Date & Time", SettingsPick::Modal(Modal::TimeFormat)),
        ("Subtitle Settings", SettingsPick::Modal(Modal::Subtitles)),
        ("Hide & Reorder Categories", SettingsPick::Modal(Modal::OrderHide(ItemKind::Live))),
        ("Change Playlists", SettingsPick::ChangePlaylist),
        ("Live Channel Settings", SettingsPick::Modal(Modal::LiveChannel)),
        ("Clear Cache", SettingsPick::Modal(Modal::ClearCache)),
        ("Refresh Playlists", SettingsPick::Modal(Modal::Automatic)),
        ("TMDB API", SettingsPick::Modal(Modal::Tmdb)),
        ("Update Now", SettingsPick::UpdateNow),
    ];
    let gap = 12.0;
    let height = 78.0;
    ui.add_space(12.0);
    let mut claimed = false;
    ui.columns(4, |columns| {
        for (column, chunk) in columns.iter_mut().zip(items.chunks(3)) {
            column.spacing_mut().item_spacing.y = gap;
            let width = column.available_width();
            for (label, choice) in chunk {
                let from_hub = managed
                    && matches!(
                        choice,
                        SettingsPick::Modal(
                            Modal::Language | Modal::Parental | Modal::TimeFormat | Modal::Automatic | Modal::LiveChannel | Modal::Subtitles | Modal::Tmdb
                        )
                    );
                let button = column.add_sized_fit(
                    [width, height],
                    || egui::Button::new(RichText::new(*label).color(if from_hub { theme::HUB_YELLOW } else { Color32::WHITE }).size(15.0))
                        .fill(SURFACE_RAISED)
                        .corner_radius(12)
                        .wrap_mode(egui::TextWrapMode::Wrap),
                );
                nav::ring_with(column, &button, 12.0);
                if !claimed {
                    nav::claim(&button);
                    claimed = true;
                }
                if button.clicked() {
                    pick = choice.clone();
                }
            }
        }
    });
    // Below the grid, which keeps the same twelve tiles on every platform. About and Sync share
    // the first column, so together they are a tile's width, with the sync note beside them, as
    // on the TV. `columns` puts the item spacing between its columns.
    ui.add_space(gap);
    let column_gap = ui.spacing().item_spacing.x;
    let column = (ui.available_width() - 3.0 * column_gap) / 4.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        for (label, modal) in [("About", Modal::About), ("Sync", Modal::Sync), ("Backup", Modal::Backup)] {
            let button = ui.add_sized_fit(
                [(column - 20.0) / 3.0, 40.0],
                || egui::Button::new(RichText::new(label).color(Color32::WHITE).size(15.0))
                    .fill(theme::SURFACE)
                    .corner_radius(8),
            );
            nav::ring(ui, &button);
            if button.clicked() {
                pick = SettingsPick::Modal(modal);
            }
        }
        if let Some(note) = note {
            // Starts where the second column does.
            ui.add_space((column_gap - 10.0).max(0.0));
            // Only the width left of the check box, wrapping onto a second line, so a long note,
            // as when the hub is away, never runs under it (#55).
            let reserved = if skip_profiles.is_some() { skip_profiles_width(ui) + 16.0 } else { 0.0 };
            let width = (ui.available_width() - reserved).max(80.0);
            ui.allocate_ui(egui::vec2(width, 40.0), |ui| {
                ui.add(egui::Label::new(RichText::new(note).color(theme::HUB_YELLOW).size(14.0)).wrap());
            });
        }
        if let Some(on) = skip_profiles {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if skip_profiles_box(ui, on).clicked() {
                    pick = SettingsPick::SkipProfiles(!on);
                }
            });
        }
    });
    if crate::persist::secrets_in_file() {
        ui.add_space(6.0);
        ui.label(
            RichText::new("Passwords are saved in this app's settings file, because this computer's credential store did not accept them.")
                .color(TEXT_MUTED)
                .size(14.0),
        );
    }
    ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
        ui.add_space(10.0);
        ui.label(RichText::new(about::version_label()).color(TEXT_MUTED).size(14.0));
        ui.add_space(4.0);
        // The desktop does not update itself: this opens the release's page to download it.
        let (text, color) = match update {
            Some(version) => (tf!("Update to {version}", version), Color32::WHITE),
            None => ("Releases".to_string(), TEXT_MUTED),
        };
        let button = ui.add(
            egui::Button::new(RichText::new(text).color(color).size(14.0))
                .fill(if update.is_some() { theme::TEAL } else { theme::SURFACE })
                .corner_radius(8)
                .min_size(egui::vec2(140.0, 30.0)),
        );
        nav::ring(ui, &button);
        if button.clicked() {
            pick = SettingsPick::OpenReleases;
        }
        button.on_hover_text(tr("Opens the release's page in the browser"));
    });
    pick
}

const SKIP_BOX: f32 = 18.0;

/// How wide "Skip profiles screen" draws, so the note beside it can leave the room.
fn skip_profiles_width(ui: &egui::Ui) -> f32 {
    labelled_box_width(ui, "Skip profiles screen")
}

fn labelled_box_width(ui: &egui::Ui, label: &str) -> f32 {
    let galley = crate::tr::galley(ui, label, egui::FontId::proportional(15.0), Color32::WHITE);
    14.0 + SKIP_BOX + 10.0 + galley.size().x + 16.0
}

/// "Skip profiles screen": a check box inside a button's outline, level with About and Sync.
fn skip_profiles_box(ui: &mut egui::Ui, on: bool) -> egui::Response {
    labelled_box(ui, "Skip profiles screen", on)
        .on_hover_text(tr("Open this profile by itself at launch. The profile button at the top right still shows every profile."))
}

/// A check box and its words inside a button's outline, 40 points tall like the buttons beside it.
pub fn labelled_box(ui: &mut egui::Ui, label: &str, on: bool) -> egui::Response {
    const BOX: f32 = SKIP_BOX;
    let galley = crate::tr::galley(ui, label, egui::FontId::proportional(15.0), Color32::WHITE);
    let size = Vec2::new(labelled_box_width(ui, label), 40.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter();
    let edge = if response.hovered() || response.has_focus() { TEAL } else { theme::CARD_EDGE };
    painter.rect_stroke(rect, CornerRadius::same(8), egui::Stroke::new(1.5_f32, edge), egui::StrokeKind::Inside);
    let tick = egui::Rect::from_min_size(egui::pos2(rect.left() + 14.0, rect.center().y - BOX / 2.0), Vec2::splat(BOX));
    if on {
        painter.rect_filled(tick, CornerRadius::same(4), TEAL);
        let points = [tick.left_center() + Vec2::new(4.0, 0.0), tick.center_bottom() + Vec2::new(-1.5, -4.5), tick.right_top() + Vec2::new(-4.0, 4.5)];
        painter.line(points.to_vec(), egui::Stroke::new(2.0_f32, Color32::WHITE));
    } else {
        painter.rect_stroke(tick, CornerRadius::same(4), egui::Stroke::new(1.5_f32, TEXT_MUTED), egui::StrokeKind::Inside);
    }
    painter.galley(egui::pos2(tick.right() + 10.0, rect.center().y - galley.size().y / 2.0), galley, Color32::WHITE);
    nav::ring(ui, &response);
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, label));
    response
}

#[derive(Clone, PartialEq)]
pub enum SettingsPick {
    None,
    SkipProfiles(bool),
    Modal(Modal),
    ChangePlaylist,
    UpdateNow,
    /// The newer release's page, or the list of releases (#53).
    OpenReleases,
}



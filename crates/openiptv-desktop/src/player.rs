use openiptv_core::tf;
use std::sync::mpsc::{self, Receiver, Sender};

use dpi::{LogicalPosition, LogicalSize};
use eframe::egui;
use raw_window_handle::HasWindowHandle;
use wry::{Rect, WebView, WebViewBuilder};

use crate::playback;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PlayerLayout {
    /// Channel list stays visible and the picture sits in the preview pane.
    Preview,
    /// Picture covers the application window. The monitor is unchanged.
    AppFill,
    /// Picture covers the whole monitor.
    Monitor,
}

/// Linux setup for the webview. Call first in `main`, before any other thread starts.
#[cfg(target_os = "linux")]
pub fn init_linux() {
    // wry can only embed a child webview in an X11 window, so a Wayland session
    // runs through XWayland. With no X server, the UI still runs without video.
    if std::env::var_os("DISPLAY").is_some() {
        std::env::remove_var("WAYLAND_DISPLAY");
        std::env::remove_var("WAYLAND_SOCKET");
        std::env::set_var("GDK_BACKEND", "x11");
    }
    match gtk::init() {
        Ok(()) => {
            let _ = GTK_READY.set(());
        }
        Err(err) => eprintln!("GTK did not start, so video is unavailable: {err}"),
    }
}

/// Keep GTK's X errors away from winit. GDK expects some errors and normally traps
/// them, but winit's handler replaces GDK's for the whole process. It would store them,
/// then panic at its next unrelated check, such as when the window regains focus.
#[cfg(target_os = "linux")]
pub fn isolate_x_errors(cc: &eframe::CreationContext<'_>) {
    use raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
    let Ok(handle) = cc.display_handle() else { return };
    let RawDisplayHandle::Xlib(xlib) = handle.as_raw() else { return };
    let Some(winit_display) = xlib.display else { return };
    let winit_display = winit_display.as_ptr() as usize;
    winit::platform::x11::register_xlib_error_hook(Box::new(move |display, _event| {
        display as usize != winit_display
    }));
}

#[cfg(target_os = "linux")]
static GTK_READY: std::sync::OnceLock<()> = std::sync::OnceLock::new();

/// Run pending GTK work. WebKitGTK loads pages, draws, and answers scripts from this.
#[cfg(target_os = "linux")]
pub fn pump_gtk() {
    if GTK_READY.get().is_none() {
        return;
    }
    // A cap, so a busy page cannot hold up the egui frame.
    for _ in 0..256 {
        if !gtk::events_pending() {
            break;
        }
        gtk::main_iteration_do(false);
    }
}

/// How much of a live channel the desktop keeps for going back: half an hour, within 1 GB.
const TIMESHIFT_MAX_SECS: f64 = 30.0 * 60.0;
const TIMESHIFT_MAX_BYTES: u64 = 1024 * 1024 * 1024;

pub struct EmbeddedPlayer {
    webview: Option<WebView>,
    /// The live channel being recorded for pause and rewind (#27), by its own address.
    timeshift: Option<(String, openiptv_core::timeshift::Timeshift)>,
    pending: Option<(String, String, bool, f64)>,
    /// Keep calling play() after the preview grows, so the resize does not leave the picture paused.
    resume_frames: u8,
    playing: bool,
    layout: PlayerLayout,
    last_rect: Option<egui::Rect>,
    last_zoom: f32,
    /// Keep pushing bounds for a few frames so the page lays out at the real preview size.
    bounds_refresh: u8,
    page: PlayerPage,
    active_url: Option<String>,
    event_tx: Sender<String>,
    event_rx: Receiver<String>,
    exit_monitor: bool,
    focus_next: bool,
    /// Show Previous and Next, for movies and episodes.
    step_controls: bool,
    /// The webview draws over egui, so a dialog needs it out of the way.
    covered: bool,
    pub error: Option<String>,
}

impl Default for EmbeddedPlayer {
    fn default() -> Self {
        let (event_tx, event_rx) = mpsc::channel();
        Self {
            webview: None,
            timeshift: None,
            pending: None,
            resume_frames: 0,
            playing: false,
            layout: PlayerLayout::Preview,
            last_rect: None,
            last_zoom: 1.0,
            bounds_refresh: 0,
            page: PlayerPage::Idle,
            active_url: None,
            event_tx,
            event_rx,
            exit_monitor: false,
            focus_next: false,
            step_controls: false,
            covered: false,
            error: None,
        }
    }
}

impl EmbeddedPlayer {
    pub fn is_playing(&self) -> bool {
        self.playing
    }

    pub fn layout(&self) -> PlayerLayout {
        self.layout
    }

    pub fn fills_window(&self) -> bool {
        self.playing && matches!(self.layout, PlayerLayout::AppFill | PlayerLayout::Monitor)
    }

    pub fn play(
        &mut self,
        url: String,
        title: String,
        layout: PlayerLayout,
        live: bool,
        start_at: f64,
        user_agent: Option<String>,
        referrer: Option<String>,
    ) {
        if url.is_empty() {
            self.error = Some("This title has no stream URL yet (series need an episode).".into());
            return;
        }
        self.error = None;
        let start_at = if start_at.is_finite() && start_at > 0.0 { start_at } else { 0.0 };
        let source = self.recorded(&url, live, user_agent.as_deref(), referrer.as_deref());
        self.pending = Some((
            crate::stream_proxy::media_url(&source, user_agent.as_deref(), referrer.as_deref()),
            title,
            live,
            start_at,
        ));
        self.playing = true;
        if self.layout == PlayerLayout::Monitor && layout != PlayerLayout::Monitor {
            self.exit_monitor = true;
        }
        self.layout = layout;
        self.last_rect = None;
        self.bounds_refresh = 24;
        self.focus_next = matches!(layout, PlayerLayout::AppFill | PlayerLayout::Monitor);
    }

    /// What the page opens for this stream: a live MPEG-TS channel through its recording, kept
    /// while the same channel plays on, as the preview grows or the window changes.
    fn recorded(&mut self, url: &str, live: bool, user_agent: Option<&str>, referrer: Option<&str>) -> String {
        use openiptv_core::timeshift::{recordable, Limits, Timeshift};
        if !live || !recordable(url) {
            self.timeshift = None;
            return url.to_string();
        }
        if self.timeshift.as_ref().map(|(source, _)| source.as_str()) != Some(url) {
            self.timeshift = None;
            let folder = dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join(crate::persist::APP_DIR).join("timeshift");
            let limits = Limits { max_bytes: TIMESHIFT_MAX_BYTES, max_secs: TIMESHIFT_MAX_SECS };
            match Timeshift::start(url, user_agent, referrer, &folder, limits) {
                Ok(shift) => self.timeshift = Some((url.to_string(), shift)),
                Err(err) => eprintln!("Could not record the channel, so it plays without going back: {err}"),
            }
        }
        self.timeshift.as_ref().map_or_else(|| url.to_string(), |(_, shift)| shift.playlist_url())
    }

    pub fn set_step_controls(&mut self, enabled: bool) {
        self.step_controls = enabled;
    }

    #[cfg(feature = "dev-mcp")]
    pub fn eval(&self, script: &str, reply: impl Fn(String) + Send + 'static) -> bool {
        self.webview
            .as_ref()
            .is_some_and(|webview| webview.evaluate_script_with_callback(script, reply).is_ok())
    }

    /// A short message on the picture, for when the window behind it cannot be seen.
    pub fn toast(&self, text: &str) {
        if let Some(webview) = &self.webview {
            let _ = webview.evaluate_script(&playback::toast_script(text));
        }
    }

    /// The centred Up next box: shown with this text, or hidden when it is empty.
    pub fn up_next(&self, text: &str) {
        if let Some(webview) = &self.webview {
            let _ = webview.evaluate_script(&playback::up_next_script(text));
        }
    }

    pub fn set_covered(&mut self, covered: bool) {
        self.covered = covered;
    }

    pub fn set_layout(&mut self, layout: PlayerLayout) {
        if self.layout == PlayerLayout::Monitor && layout != PlayerLayout::Monitor {
            self.exit_monitor = true;
        }
        self.layout = layout;
        self.last_rect = None;
        self.bounds_refresh = 24;
        if matches!(layout, PlayerLayout::AppFill | PlayerLayout::Monitor) {
            self.focus_next = true;
        }
    }

    pub fn hold_playback(&mut self) {
        self.resume_frames = 30;
    }

    pub fn poll_events(&mut self) -> Vec<String> {
        let mut events = Vec::new();
        while let Ok(event) = self.event_rx.try_recv() {
            if event == "player-ready" {
                self.page = PlayerPage::Ready;
                continue;
            }
            events.push(event);
        }
        events
    }

    pub fn take_exit_monitor(&mut self) -> bool {
        std::mem::take(&mut self.exit_monitor)
    }

    pub fn stop(&mut self) {
        self.timeshift = None;
        self.pending = None;
        self.active_url = None;
        self.page = PlayerPage::Idle;
        self.resume_frames = 0;
        self.playing = false;
        self.layout = PlayerLayout::Preview;
        if let Some(webview) = &self.webview {
            let _ = webview.load_html(&playback::idle_html());
            let _ = webview.set_visible(false);
        }
    }

    pub fn sync(
        &mut self,
        ctx: &egui::Context,
        frame: &eframe::Frame,
        rect: Option<egui::Rect>,
        ui_zoom: f32,
    ) {
        if !self.playing {
            if let Some(webview) = &self.webview {
                let _ = webview.set_visible(false);
            }
            return;
        }

        // GTK only runs from the egui frame, so frames must keep coming during playback.
        #[cfg(target_os = "linux")]
        ctx.request_repaint_after(std::time::Duration::from_millis(16));

        let Some(rect) = rect else {
            if self.playing {
                ctx.request_repaint();
            }
            return;
        };

        if self.webview.is_none() {
            let document = match &self.pending {
                Some((url, title, live, start_at)) => crate::stream_proxy::page_url(url, title, *live, *start_at),
                None => playback::idle_html(),
            };
            match create_webview(ctx, frame, rect, ui_zoom, &document, self.event_tx.clone()) {
                Ok(webview) => {
                    if let Some((url, _, _, _)) = self.pending.take() {
                        self.active_url = Some(url);
                        self.page = PlayerPage::Booting;
                    }
                    self.webview = Some(webview);
                }
                Err(err) => {
                    self.error = Some(tf!("Could not create the in-app player: {err}", err));
                    self.playing = false;
                    return;
                }
            }
        }

        if let Some(webview) = &self.webview {
            let refresh = self.bounds_refresh > 0;
            if refresh {
                self.bounds_refresh -= 1;
            }
            if refresh
                || self.last_rect.map(|r| r != rect).unwrap_or(true)
                || (self.last_zoom - ui_zoom).abs() > 0.01
            {
                let _ = webview.set_bounds(to_wry_rect(rect, ui_zoom));
                self.last_rect = Some(rect);
                self.last_zoom = ui_zoom;
            }
            let _ = webview.set_visible(self.bounds_refresh < 20 && !self.covered);
            if refresh {
                let _ = webview.evaluate_script(playback::fit_script());
                ctx.request_repaint();
            }
            if self.resume_frames > 0 {
                self.resume_frames -= 1;
                let _ = webview.evaluate_script(playback::resume_script());
            }
            let _ = webview.evaluate_script(&playback::chrome_script(
                matches!(self.layout, PlayerLayout::AppFill | PlayerLayout::Monitor),
                self.step_controls,
                self.layout == PlayerLayout::Monitor,
            ));
            if matches!(self.layout, PlayerLayout::Preview) {
                let _ = webview.focus_parent();
            } else if self.focus_next {
                let _ = webview.focus();
                self.focus_next = false;
            }
            if let Some((url, title, live, start_at)) = self.pending.clone() {
                match self.page {
                    PlayerPage::Idle => {
                        let page = crate::stream_proxy::page_url(&url, &title, live, start_at);
                        if let Err(err) = webview.load_url(&page) {
                            self.error = Some(err.to_string());
                        } else {
                            self.active_url = Some(url);
                            self.pending = None;
                            self.page = PlayerPage::Booting;
                        }
                    }
                    PlayerPage::Booting => {
                        if self.active_url.as_deref() == Some(url.as_str()) {
                            self.pending = None;
                        } else {
                            let page = crate::stream_proxy::page_url(&url, &title, live, start_at);
                            if let Err(err) = webview.load_url(&page) {
                                self.error = Some(err.to_string());
                            } else {
                                self.active_url = Some(url);
                                self.pending = None;
                            }
                        }
                    }
                    PlayerPage::Ready => {
                        if let Err(err) = webview.evaluate_script(&playback::switch_script(&url, &title, live, start_at)) {
                            self.error = Some(err.to_string());
                        }
                        self.active_url = Some(url);
                        self.pending = None;
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PlayerPage {
    Idle,
    Booting,
    Ready,
}

fn create_webview(
    ctx: &egui::Context,
    frame: &eframe::Frame,
    rect: egui::Rect,
    ui_zoom: f32,
    html: &str,
    tx: Sender<String>,
) -> Result<WebView, String> {
    let _ = frame.window_handle().map_err(|e| e.to_string())?;
    #[cfg(target_os = "linux")]
    if GTK_READY.get().is_none() {
        return Err("GTK did not start".into());
    }
    let ctx = ctx.clone();
    let builder = WebViewBuilder::new()
        .with_bounds(to_wry_rect(rect, ui_zoom))
        .with_transparent(false)
        // The default is white, which flashes before the first page loads.
        .with_background_color((0, 0, 0, 255))
        .with_autoplay(true)
        .with_focused(false);
    let builder = if html.starts_with("http://") || html.starts_with("https://") {
        builder.with_url(html)
    } else {
        builder.with_html(html)
    };
    builder
        .with_ipc_handler(move |req: wry::http::Request<String>| {
            let _ = tx.send(req.body().clone());
            ctx.request_repaint();
        })
        .build_as_child(frame)
        .map_err(|e| e.to_string())
}

fn to_wry_rect(rect: egui::Rect, ui_zoom: f32) -> Rect {
    let zoom = ui_zoom.max(0.5) as f64;
    Rect {
        position: LogicalPosition::new(rect.min.x as f64 * zoom, rect.min.y as f64 * zoom).into(),
        size: LogicalSize::new(rect.width() as f64 * zoom, rect.height() as f64 * zoom).into(),
    }
}

//! The desktop's words in the language chosen (core's `i18n`).
//!
//! `RichText` stands in for egui's: it translates its text, and when a short label's translation
//! is wider than the English, it shrinks the font so the label takes the English width. So no
//! button, pill, or card changes size with the language. Text painted directly goes through
//! `fit_font`.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use eframe::egui::{self, Color32, FontFamily, FontId};
use openiptv_core::i18n::{self, Language};

pub use openiptv_core::i18n::tr;
pub use openiptv_core::tf;

static CONTEXT: OnceLock<egui::Context> = OnceLock::new();

/// Called once the window has its context, so labels can be measured.
pub fn init(ctx: &egui::Context) {
    let _ = CONTEXT.set(ctx.clone());
}

/// A label measured: its language, whether in the monospace font, and its English.
type Measured = (Language, bool, String);

/// Widths measured: the share of the font size each translation keeps.
fn scales() -> &'static Mutex<HashMap<Measured, f32>> {
    static SCALES: OnceLock<Mutex<HashMap<Measured, f32>>> = OnceLock::new();
    SCALES.get_or_init(Mutex::default)
}

/// How much of its size a translated label keeps, so it is as wide as the English.
fn scale_for(english: &str, translated: &str, family: &FontFamily) -> f32 {
    if !i18n::may_need_fitting(english, translated) {
        return 1.0;
    }
    let Some(ctx) = CONTEXT.get() else {
        return 1.0;
    };
    let language = i18n::language();
    let mono = matches!(family, FontFamily::Monospace);
    let key = (language, mono, english.to_string());
    if let Some(scale) = scales().lock().expect("label scales").get(&key) {
        return *scale;
    }
    let font = FontId::new(20.0, family.clone());
    let width = |text: &str| ctx.fonts(|fonts| fonts.layout_no_wrap(text.to_string(), font.clone(), Color32::WHITE).size().x);
    let scale = i18n::fits(english, width(english), width(translated));
    scales().lock().expect("label scales").insert(key, scale);
    scale
}

/// A painted label's text in the language shown, and the font to paint it in so it is no wider
/// than the English. For a label whose shape follows its text.
pub fn fit_font(english: &str, font: FontId) -> (String, FontId) {
    let translated = tr(english);
    let scale = scale_for(english, translated, &font.family);
    (translated.to_string(), FontId::new(font.size * scale, font.family))
}

/// The share of its size a translation keeps to fit `room` points, in a space of fixed size.
fn scale_to(english: &str, translated: &str, font: &FontId, room: f32) -> f32 {
    if english == translated || room <= 0.0 {
        return 1.0;
    }
    let Some(ctx) = CONTEXT.get() else {
        return 1.0;
    };
    let width = ctx.fonts(|fonts| fonts.layout_no_wrap(translated.to_string(), font.clone(), Color32::WHITE).size().x);
    if width <= room {
        1.0
    } else {
        (room / width).max(i18n::FIT_SMALLEST)
    }
}

/// A painted label in a space of fixed width: translated, and smaller only when it would not
/// fit `room` points.
pub fn fit_font_to(english: &str, font: FontId, room: f32) -> (String, FontId) {
    let translated = tr(english);
    let scale = scale_to(english, translated, &font, room);
    (translated.to_string(), FontId::new(font.size * scale, font.family))
}

/// `galley`, for a space of fixed width.
pub fn galley_to(ui: &egui::Ui, english: &str, font: FontId, color: Color32, room: f32) -> std::sync::Arc<egui::Galley> {
    let (text, font) = fit_font_to(english, font, room);
    ui.fonts(|fonts| fonts.layout_no_wrap(text, font, color))
}

thread_local! {
    /// Room for the words of a widget being made for a space of fixed size, by `add_sized_fit`.
    static ROOM: std::cell::Cell<Option<f32>> = const { std::cell::Cell::new(None) };
}

/// `add_sized` for a widget whose words should fit its size: a translation shrinks only when it
/// would not fit, rather than to the English width.
pub trait AddSizedFit {
    fn add_sized_fit<W: egui::Widget>(&mut self, size: impl Into<egui::Vec2>, widget: impl FnOnce() -> W) -> egui::Response;
}

impl AddSizedFit for egui::Ui {
    fn add_sized_fit<W: egui::Widget>(&mut self, size: impl Into<egui::Vec2>, widget: impl FnOnce() -> W) -> egui::Response {
        let size = size.into();
        let padding = self.spacing().button_padding.x * 2.0 + 4.0;
        ROOM.with(|room| room.set(Some(size.x - padding)));
        let widget = widget();
        ROOM.with(|room| room.set(None));
        self.add_sized(size, widget)
    }
}

/// egui's body size, for a label given none.
fn body_size() -> f32 {
    CONTEXT.get().map_or(14.0, |ctx| ctx.style().text_styles.get(&egui::TextStyle::Body).map_or(14.0, |font| font.size))
}

/// egui's `RichText`, translated, and fitted to the English width when it is a short label.
#[derive(Clone)]
pub struct RichText {
    english: String,
    text: String,
    size: Option<f32>,
    color: Option<Color32>,
    strong: bool,
    underline: bool,
    family: FontFamily,
}

impl RichText {
    pub fn new(text: impl Into<String>) -> Self {
        let english = text.into();
        let translated = tr(&english).to_string();
        Self { english, text: translated, size: None, color: None, strong: false, underline: false, family: FontFamily::Proportional }
    }

    /// Text that is shown as it is, as a channel's or person's name.
    pub fn plain(text: impl Into<String>) -> Self {
        let text = text.into();
        Self { english: text.clone(), text, size: None, color: None, strong: false, underline: false, family: FontFamily::Proportional }
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = Some(size);
        self
    }

    pub fn color(mut self, color: impl Into<Color32>) -> Self {
        self.color = Some(color.into());
        self
    }

    pub fn strong(mut self) -> Self {
        self.strong = true;
        self
    }

    pub fn underline(mut self) -> Self {
        self.underline = true;
        self
    }

    pub fn monospace(mut self) -> Self {
        self.family = FontFamily::Monospace;
        self
    }

    pub fn family(mut self, family: FontFamily) -> Self {
        self.family = family;
        self
    }

    pub fn font(mut self, font: FontId) -> Self {
        self.size = Some(font.size);
        self.family = font.family;
        self
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    fn build(self) -> egui::RichText {
        let size = self.size.unwrap_or_else(body_size);
        // In a widget of fixed size, the words shrink only to fit it; else to the English width.
        let scale = match ROOM.with(std::cell::Cell::get) {
            Some(room) => scale_to(&self.english, &self.text, &FontId::new(size, self.family.clone()), room),
            None => scale_for(&self.english, &self.text, &self.family),
        };
        let mut rich = egui::RichText::new(self.text);
        if self.size.is_some() || scale < 1.0 || !matches!(self.family, FontFamily::Proportional | FontFamily::Monospace) {
            rich = rich.font(FontId::new(size * scale, self.family));
        } else if matches!(self.family, FontFamily::Monospace) {
            rich = rich.monospace();
        }
        if let Some(color) = self.color {
            rich = rich.color(color);
        }
        if self.strong {
            rich = rich.strong();
        }
        if self.underline {
            rich = rich.underline();
        }
        rich
    }
}

impl From<RichText> for egui::RichText {
    fn from(text: RichText) -> Self {
        text.build()
    }
}

impl From<RichText> for egui::WidgetText {
    fn from(text: RichText) -> Self {
        egui::WidgetText::RichText(std::sync::Arc::new(text.build()))
    }
}

/// A label laid out in the language shown, no wider than the English, for painting.
pub fn galley(ui: &egui::Ui, english: &str, font: FontId, color: Color32) -> std::sync::Arc<egui::Galley> {
    let (text, font) = fit_font(english, font);
    ui.fonts(|fonts| fonts.layout_no_wrap(text, font, color))
}

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Sense, Stroke, Vec2,
};

pub const TEXT: Color32 = Color32::from_rgb(245, 248, 255);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(186, 198, 214);
pub const ACCENT: Color32 = Color32::from_rgb(37, 99, 235);
pub const ACCENT_HOVER: Color32 = Color32::from_rgb(59, 130, 246);
pub const SURFACE: Color32 = Color32::from_rgb(45, 55, 72);
pub const SURFACE_RAISED: Color32 = Color32::from_rgb(26, 36, 52);
pub const TEAL: Color32 = Color32::from_rgb(0, 128, 128);
pub const DANGER: Color32 = Color32::from_rgb(186, 42, 50);
pub const PROBLEM: Color32 = Color32::from_rgb(255, 160, 150);
pub const HOME_CARD: Color32 = Color32::from_rgb(22, 32, 52);
pub const CARD_EDGE: Color32 = Color32::from_rgb(58, 74, 102);
pub const PANEL: Color32 = Color32::from_rgb(11, 18, 32);
/// What the Sync Hub decides: its notes, and the settings it manages, in this yellow (#35).
pub const HUB_YELLOW: Color32 = Color32::from_rgb(0xF5, 0xC5, 0x18);

pub fn impact() -> FontFamily {
    FontFamily::Name("Impact".into())
}

pub fn footer_font() -> FontFamily {
    FontFamily::Name("FranklinGothic".into())
}

pub fn text_bold() -> FontFamily {
    FontFamily::Name("TextBold".into())
}

pub fn bold_text(text: &str, size: f32) -> crate::tr::RichText {
    crate::tr::RichText::new(text)
        .color(TEXT)
        .font(FontId::new(size, text_bold()))
}

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    // Phonetic letters such as ᴿᴬᵂ and ᵁᴴᴰ are missing from the bundled UI font.
    if let Some(data) = load_font(&[
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\arial.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/opentype/noto/NotoSans-Regular.ttf",
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        "/Library/Fonts/Arial.ttf",
    ]) {
        fonts
            .font_data
            .insert("TextFallback".into(), FontData::from_owned(data).into());
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .push("TextFallback".into());
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .push("TextFallback".into());
    }
    let proportional = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    if let Some(data) = load_font(&[
        r"C:\Windows\Fonts\segoeuib.ttf",
        r"C:\Windows\Fonts\arialbd.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
        "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
        "/Library/Fonts/Arial Bold.ttf",
    ]) {
        fonts
            .font_data
            .insert("TextBold".into(), FontData::from_owned(data).into());
        let mut chain = vec!["TextBold".into()];
        chain.extend(
            fonts
                .families
                .get(&FontFamily::Proportional)
                .cloned()
                .unwrap_or_default(),
        );
        fonts.families.insert(text_bold(), chain);
    }
    if let Some(data) = load_font(&[
        r"C:\Windows\Fonts\impact.ttf",
        "/usr/share/fonts/truetype/msttcorefonts/Impact.ttf",
        "/Library/Fonts/Impact.ttf",
        "/System/Library/Fonts/Supplemental/Impact.ttf",
    ]) {
        fonts.font_data.insert("Impact".into(), FontData::from_owned(data).into());
        let mut chain = vec!["Impact".into()];
        chain.extend(proportional.clone());
        fonts.families.insert(impact(), chain);
    }
    if let Some(data) = load_font(&[
        r"C:\Windows\Fonts\FRADMCN.TTF",
        r"C:\Windows\Fonts\fradmcn.ttf",
        "/usr/share/fonts/truetype/msttcorefonts/FranklinGothic-DemiCond.ttf",
        "/Library/Fonts/Franklin Gothic Demi Cond.ttf",
    ]) {
        fonts
            .font_data
            .insert("FranklinGothic".into(), FontData::from_owned(data).into());
        let mut chain = vec!["FranklinGothic".into()];
        chain.extend(proportional);
        fonts.families.insert(footer_font(), chain);
    }
    // egui panics on a named family with no fonts, and these depend on what the
    // system has installed. Impact and Franklin Gothic are often missing on Linux.
    let bold = fonts.families.get(&text_bold()).cloned();
    let heavy = bold.unwrap_or_else(|| {
        fonts
            .families
            .get(&FontFamily::Proportional)
            .cloned()
            .unwrap_or_default()
    });
    for family in [text_bold(), impact(), footer_font()] {
        fonts.families.entry(family).or_insert_with(|| heavy.clone());
    }
    ctx.set_fonts(fonts);
}

fn load_font(candidates: &[&str]) -> Option<Vec<u8>> {
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            return Some(bytes);
        }
    }
    None
}

pub fn apply(ctx: &egui::Context) {
    ctx.options_mut(|o| o.theme_preference = egui::ThemePreference::Dark);

    let mut visuals = egui::Visuals::dark();
    let fg = Stroke::new(1.0_f32, TEXT);
    visuals.dark_mode = true;
    visuals.panel_fill = PANEL;
    visuals.window_fill = PANEL;
    visuals.faint_bg_color = SURFACE_RAISED;
    visuals.extreme_bg_color = SURFACE;
    visuals.override_text_color = Some(TEXT);
    visuals.hyperlink_color = ACCENT_HOVER;
    visuals.selection.bg_fill = ACCENT;
    visuals.selection.stroke = Stroke::new(1.0_f32, TEXT);

    visuals.widgets.noninteractive.bg_fill = SURFACE_RAISED;
    visuals.widgets.noninteractive.weak_bg_fill = SURFACE_RAISED;
    visuals.widgets.noninteractive.fg_stroke = fg;

    visuals.widgets.inactive.bg_fill = SURFACE;
    visuals.widgets.inactive.weak_bg_fill = SURFACE;
    visuals.widgets.inactive.fg_stroke = fg;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(71, 85, 105));

    visuals.widgets.hovered.bg_fill = ACCENT_HOVER;
    visuals.widgets.hovered.weak_bg_fill = ACCENT_HOVER;
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::WHITE);

    visuals.widgets.active.bg_fill = ACCENT;
    visuals.widgets.active.weak_bg_fill = ACCENT;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);

    visuals.widgets.open.bg_fill = SURFACE;
    visuals.widgets.open.weak_bg_fill = SURFACE;
    visuals.widgets.open.fg_stroke = fg;

    // Every control's corners match the keyboard highlight's (`nav::ring`, #48).
    for widgets in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widgets.corner_radius = CornerRadius::same(8);
    }

    ctx.set_visuals(visuals);
}

pub fn nav_button(label: &str, selected: bool) -> egui::Button<'static> {
    let bg = if selected { ACCENT } else { SURFACE };
    egui::Button::new(crate::tr::RichText::new(label).color(Color32::WHITE).size(16.0)).fill(bg)
}

pub fn danger_button(label: &str) -> egui::Button<'static> {
    egui::Button::new(crate::tr::RichText::new(label).color(Color32::WHITE).size(16.0)).fill(DANGER)
}

/// Season menu beside Play. The closed control matches the play button's height
/// and text inset. The open list uses teal for the highlight and scrolls when a
/// series has more seasons than fit.
pub fn season_select(ui: &mut egui::Ui, id: impl std::hash::Hash, current: &str, seasons: &[(usize, u32)], selected: &mut usize) {
    let teal_popup = egui::style::StyleModifier::new(|style| {
        style.spacing.button_padding = egui::vec2(16.0, 11.0);
        style.spacing.item_spacing.y = 2.0;
        style.visuals.selection.bg_fill = TEAL;
        style.visuals.selection.stroke = Stroke::new(1.0_f32, TEAL);
        style.visuals.override_text_color = Some(Color32::WHITE);
        for widgets in [
            &mut style.visuals.widgets.hovered,
            &mut style.visuals.widgets.active,
            &mut style.visuals.widgets.open,
        ] {
            widgets.bg_fill = TEAL;
            widgets.weak_bg_fill = TEAL;
            widgets.bg_stroke = Stroke::NONE;
            widgets.fg_stroke.color = Color32::WHITE;
        }
        style.visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        style.visuals.widgets.inactive.bg_stroke = Stroke::NONE;
    });
    ui.scope(|ui| {
        ui.spacing_mut().button_padding = egui::vec2(16.0, 11.0);
        ui.spacing_mut().interact_size.y = 40.0;
        let visuals = ui.visuals_mut();
        for widgets in [
            &mut visuals.widgets.inactive,
            &mut visuals.widgets.hovered,
            &mut visuals.widgets.active,
            &mut visuals.widgets.open,
        ] {
            widgets.corner_radius = CornerRadius::same(8);
        }
        visuals.widgets.inactive.bg_fill = SURFACE;
        visuals.widgets.inactive.weak_bg_fill = SURFACE;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, CARD_EDGE);
        for widgets in [
            &mut visuals.widgets.hovered,
            &mut visuals.widgets.active,
            &mut visuals.widgets.open,
        ] {
            widgets.bg_fill = TEAL;
            widgets.weak_bg_fill = TEAL;
            widgets.bg_stroke = Stroke::new(1.0_f32, TEAL);
            widgets.fg_stroke.color = Color32::WHITE;
        }
        egui::ComboBox::from_id_salt(id)
            .width(176.0)
            .height(280.0)
            .selected_text(crate::tr::RichText::new(current).size(16.0).color(Color32::WHITE))
            .popup_style(teal_popup)
            .show_ui(ui, |ui| {
                for (index, number) in seasons {
                    ui.selectable_value(selected, *index, format!("Season {number}"));
                }
            });
    });
}

pub fn play_button(ui: &mut egui::Ui, label: &str, size: Vec2) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let fill = if response.hovered() {
        Color32::from_rgb(0, 150, 150)
    } else {
        TEAL
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(8), fill);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(16.0),
        Color32::WHITE,
    );
    crate::nav::ring(ui, &response);
    response
}

#[allow(dead_code)]
pub fn tile_button(label: &str) -> egui::Button<'static> {
    egui::Button::new(crate::tr::RichText::new(label).color(Color32::WHITE).size(18.0).strong()).fill(SURFACE)
}

pub fn pill_button(label: &str, selected: bool) -> egui::Button<'static> {
    let bg = if selected { TEAL } else { SURFACE };
    egui::Button::new(crate::tr::RichText::new(label).color(Color32::WHITE).size(15.0))
        .fill(bg)
        .corner_radius(18)
}

const FIELD_FILL: Color32 = Color32::from_rgb(24, 34, 54);
const FIELD_H: f32 = 36.0;

/// Home search, category search, and settings fields share this pill.
pub fn rounded_text_field(
    ui: &mut egui::Ui,
    text: &mut String,
    width: f32,
    hint: &str,
    password: bool,
    search_icon: bool,
) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, FIELD_H), Sense::hover());
    ui.painter().rect(
        rect,
        CornerRadius::same((FIELD_H / 2.0) as u8),
        FIELD_FILL,
        Stroke::new(1.0_f32, CARD_EDGE),
        egui::StrokeKind::Inside,
    );
    let inner = rect.shrink2(Vec2::new(14.0, 6.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner));
    let response = child
        .with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            if search_icon {
                search_glyph(ui);
                ui.add_space(6.0);
            }
            let font = FontId::proportional(15.0);
            // A search with text in it has a clear button at its right (#82).
            let clearable = search_icon && !text.is_empty();
            let room = ui.available_width() - if clearable { CLEAR_SIZE + 6.0 } else { 0.0 };
            let field = ui.add(
                egui::TextEdit::singleline(text)
                    .hint_text(crate::tr::RichText::new(hint).color(TEXT_MUTED).font(font.clone()))
                    .password(password)
                    .frame(false)
                    .desired_width(room)
                    .font(font)
                    .text_color(TEXT),
            );
            if clearable && clear_button(ui).clicked() {
                text.clear();
                field.request_focus();
            }
            field
        })
        .inner;
    if response.has_focus() {
        response.scroll_to_me(Some(egui::Align::Center));
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same((FIELD_H / 2.0) as u8),
            Stroke::new(2.5_f32, Color32::from_rgb(170, 245, 245)),
            egui::StrokeKind::Outside,
        );
    }
    response
}

const CLEAR_SIZE: f32 = 18.0;

/// A round × that empties a search field.
fn clear_button(ui: &mut egui::Ui) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(CLEAR_SIZE), Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(openiptv_core::i18n::tr("Clear"));
    let painter = ui.painter();
    let fill = if response.hovered() || response.has_focus() { TEXT } else { TEXT_MUTED };
    painter.circle_filled(rect.center(), CLEAR_SIZE / 2.0, fill);
    let arm = CLEAR_SIZE * 0.2;
    let stroke = Stroke::new(1.8_f32, FIELD_FILL);
    painter.line_segment([rect.center() + Vec2::new(-arm, -arm), rect.center() + Vec2::new(arm, arm)], stroke);
    painter.line_segment([rect.center() + Vec2::new(-arm, arm), rect.center() + Vec2::new(arm, -arm)], stroke);
    response
}

fn search_glyph(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(16.0, 16.0), Sense::hover());
    let painter = ui.painter();
    let center = rect.center() - Vec2::new(1.5, 1.5);
    painter.circle_stroke(center, 5.0, Stroke::new(1.4_f32, TEXT_MUTED));
    painter.line_segment(
        [center + Vec2::new(3.6, 3.6), center + Vec2::new(7.0, 7.0)],
        Stroke::new(1.6_f32, TEXT_MUTED),
    );
}

pub fn icon_button(label: &str) -> egui::Button<'static> {
    egui::Button::new(crate::tr::RichText::new(label).color(Color32::WHITE).size(16.0))
        .fill(HOME_CARD)
        .stroke(Stroke::new(1.0_f32, CARD_EDGE))
        .corner_radius(18)
}

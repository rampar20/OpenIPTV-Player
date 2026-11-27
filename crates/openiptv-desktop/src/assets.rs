use eframe::egui::{self, Image, Vec2};

const LIVE: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/home_icons/LiveTV.svg"
));
const MOVIES: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/home_icons/Movies.svg"
));
const SERIES: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/home_icons/Series.svg"
));
const PLAYLIST: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/home_icons/Playlist.svg"
));
const CLEAR: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/home_icons/Clear.svg"
));
const CATCHUP: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/home_icons/Catchup.svg"
));
const FAVORITES: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/home_icons/Favorites.svg"
));
const LOGO: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/home_icons/OpenIPTV_logo.svg"
));
/// The logo icon inside the app, in every section.
const MARK: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/home_icons/OpenIPTV_icon.svg"
));
/// The icon outside the app: the window, the executable, and shortcuts.
const SHORTCUT: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/home_icons/OpenIPTV_shortcut_icon.svg"
));

/// Wordmark SVG is 1200×512 and already includes the OpenIPTV text.
pub const LOGO_ASPECT: f32 = 1200.0 / 512.0;

pub fn window_icon() -> Option<egui::IconData> {
    let image = raster_svg(SHORTCUT, 256, false)?;
    // Window icons take straight alpha, and resvg draws premultiplied.
    let rgba = image.pixels.iter().flat_map(|pixel| pixel.to_srgba_unmultiplied()).collect();
    Some(egui::IconData {
        rgba,
        width: image.width() as u32,
        height: image.height() as u32,
    })
}

pub fn logo_image(size: Vec2) -> Image<'static> {
    Image::from_bytes("bytes://openiptv/logo.svg", LOGO).fit_to_exact_size(size)
}

pub fn logo_wordmark(height: f32) -> Image<'static> {
    logo_image(Vec2::new(height * LOGO_ASPECT, height))
}

fn icon_svg(name: &str) -> &'static [u8] {
    match name {
        "LiveTV" => LIVE,
        "Movies" => MOVIES,
        "Series" => SERIES,
        "Playlist" => PLAYLIST,
        "Catchup" => CATCHUP,
        "Favorites" => FAVORITES,
        "Clear" => CLEAR,
        _ => LOGO,
    }
}

pub fn home_icon(name: &str, size: Vec2) -> Image<'static> {
    let uri = match name {
        "LiveTV" => "bytes://openiptv/LiveTV.svg",
        "Movies" => "bytes://openiptv/Movies.svg",
        "Series" => "bytes://openiptv/Series.svg",
        "Playlist" => "bytes://openiptv/Playlist.svg",
        "Catchup" => "bytes://openiptv/Catchup.svg",
        "Favorites" => "bytes://openiptv/Favorites.svg",
        "Clear" => "bytes://openiptv/Clear.svg",
        _ => "bytes://openiptv/logo.svg",
    };
    Image::from_bytes(uri, icon_svg(name)).fit_to_exact_size(size)
}

/// Home-screen icon painted white and centered, so it stays visible on a teal poster.
pub fn paint_white_icon(ui: &egui::Ui, name: &str, center: egui::Pos2, size: f32) {
    let Some(texture) = sharp_texture(ui.ctx(), ("openiptv-white-icon", name), size, || white_icon(icon_svg(name), pixels(ui.ctx(), size))) else {
        return;
    };
    let rect = egui::Rect::from_center_size(center, Vec2::splat(size));
    ui.painter().image(
        texture.id(),
        rect,
        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        egui::Color32::WHITE,
    );
}

/// The same in any colour, as a favourite's teal star.
pub fn paint_tinted_icon(ui: &egui::Ui, name: &str, center: egui::Pos2, size: f32, tint: egui::Color32) {
    let Some(texture) = sharp_texture(ui.ctx(), ("openiptv-white-icon", name), size, || white_icon(icon_svg(name), pixels(ui.ctx(), size))) else {
        return;
    };
    let rect = egui::Rect::from_center_size(center, Vec2::splat(size));
    ui.painter().image(texture.id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), tint);
}

/// Button icon painted white so it matches the Playlists, Catch Up, and Favourites labels.
pub fn show_home_icon(ui: &mut egui::Ui, name: &str, size: Vec2) {
    let height = size.y;
    let Some(texture) = sharp_texture(ui.ctx(), ("openiptv-home-icon", name), height, || white_icon(icon_svg(name), pixels(ui.ctx(), height))) else {
        ui.add(home_icon(name, size));
        return;
    };
    ui.add(egui::Image::from_texture(&texture).fit_to_exact_size(size));
}

/// The mark from `OpenIPTV_icon.svg`, as tall as `height`. Its frame fits the drawing (#72), so
/// it is wider than tall.
pub fn show_mark(ui: &mut egui::Ui, height: f32) {
    let Some(texture) = sharp_texture(ui.ctx(), "openiptv-app-icon", height, || raster_svg(MARK, pixels(ui.ctx(), height), false)) else {
        return;
    };
    let [width, tex_h] = texture.size();
    let aspect = width as f32 / (tex_h as f32).max(1.0);
    ui.add(egui::Image::from_texture(&texture).fit_to_exact_size(Vec2::new(height * aspect, height)));
}

/// Full wordmark from `OpenIPTV_logo.svg`, including the Franklin Gothic text.
pub fn show_logo(ui: &mut egui::Ui, height: f32) {
    let Some(texture) = sharp_texture(ui.ctx(), "openiptv-logo-wordmark", height, || logo_with_text(pixels(ui.ctx(), height))) else {
        ui.add(logo_wordmark(height));
        return;
    };
    let [width, tex_h] = texture.size();
    let aspect = width as f32 / (tex_h as f32).max(1.0);
    ui.add(
        egui::Image::from_texture(&texture)
            .fit_to_exact_size(Vec2::new(height * aspect, height)),
    );
}

/// The screen pixels a height in points takes.
fn pixels(ctx: &egui::Context, height: f32) -> u32 {
    ((height * ctx.pixels_per_point()).round() as u32).clamp(1, 2048)
}

/// How many sizes of one SVG stay drawn: an icon can show at two sizes at once, and the
/// window resizing would otherwise keep every size it passed through.
const SIZES_KEPT: usize = 4;

/// An SVG drawn at the size it shows, in screen pixels, so it stays sharp (#47). Scaling one
/// drawing down, as these were from 256 pixels, left rough edges.
fn sharp_texture(
    ctx: &egui::Context,
    key: impl std::hash::Hash,
    height: f32,
    draw: impl FnOnce() -> Option<egui::ColorImage>,
) -> Option<egui::TextureHandle> {
    let id = egui::Id::new(("openiptv-sharp", key));
    let wanted = pixels(ctx, height);
    let mut drawn = ctx.data(|data| data.get_temp::<Vec<(u32, egui::TextureHandle)>>(id)).unwrap_or_default();
    if let Some(at) = drawn.iter().position(|(size, _)| *size == wanted) {
        let entry = drawn.remove(at);
        let texture = entry.1.clone();
        drawn.insert(0, entry);
        ctx.data_mut(|data| data.insert_temp(id, drawn));
        return Some(texture);
    }
    let texture = ctx.load_texture(format!("openiptv-sharp-{id:?}-{wanted}"), draw()?, egui::TextureOptions::LINEAR);
    drawn.insert(0, (wanted, texture.clone()));
    drawn.truncate(SIZES_KEPT);
    ctx.data_mut(|data| data.insert_temp(id, drawn));
    Some(texture)
}

fn white_icon(svg: &[u8], height: u32) -> Option<egui::ColorImage> {
    let mut image = raster_svg(svg, height, false)?;
    for pixel in &mut image.pixels {
        let alpha = pixel.a();
        *pixel = egui::Color32::from_rgba_premultiplied(alpha, alpha, alpha, alpha);
    }
    Some(image)
}

fn logo_with_text(height: u32) -> Option<egui::ColorImage> {
    raster_svg(LOGO, height, true)
}

fn raster_svg(svg: &[u8], height: u32, with_fonts: bool) -> Option<egui::ColorImage> {
    #[cfg(target_os = "linux")]
    let substitute;
    #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
    let mut svg = svg;
    let mut options = resvg::usvg::Options::default();
    if with_fonts {
        let fonts = options.fontdb_mut();
        for path in [
            r"C:\Windows\Fonts\FRADM.TTF",
            r"C:\Windows\Fonts\fradm.ttf",
            "/usr/share/fonts/truetype/msttcorefonts/FranklinGothic-Demi.ttf",
            "/Library/Fonts/Franklin Gothic Demi.ttf",
            "/System/Library/Fonts/Supplemental/Franklin Gothic Demi.ttf",
        ] {
            let _ = fonts.load_font_file(path);
        }
        fonts.set_sans_serif_family("Franklin Gothic Demi");
        // Franklin Gothic is rarely on Linux, and without it the wordmark draws nothing.
        #[cfg(target_os = "linux")]
        if fonts.is_empty() {
            fonts.load_system_fonts();
            substitute = String::from_utf8_lossy(svg).replace(
                "font-size:172.202px;font-family:'Franklin Gothic Demi'",
                // These are wider than Franklin Gothic, so the wordmark needs a smaller size to fit.
                "font-size:128px;font-weight:bold;font-family:'DejaVu Sans','Liberation Sans','Noto Sans'",
            );
            svg = substitute.as_bytes();
        }
    }
    let tree = resvg::usvg::Tree::from_data(svg, &options).ok()?;
    let size = tree.size();
    let scale = height as f32 / size.height().max(1.0);
    let width = ((size.width() * scale).ceil() as u32).max(1);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    Some(egui::ColorImage::from_rgba_premultiplied(
        [width as usize, height as usize],
        pixmap.data(),
    ))
}

#[cfg(test)]
mod tests {
    use super::{egui, logo_with_text, raster_svg, white_icon, LIVE, LOGO, MARK, SHORTCUT};

    #[test]
    fn home_icons_are_white() {
        let image = white_icon(LIVE, 256).expect("icon");
        let ink = image
            .pixels
            .iter()
            .find(|pixel| pixel.a() > 20)
            .expect("painted pixel");
        assert_eq!(ink.r(), ink.a());
        assert_eq!(ink.g(), ink.a());
        assert_eq!(ink.b(), ink.a());
    }

    #[test]
    fn logo_svg_includes_the_wordmark() {
        let image = logo_with_text(256).expect("logo");
        let width = image.size[0];
        // The mark stays in the left part of the logo, so ink here is the text.
        let painted = image
            .pixels
            .chunks(width)
            .any(|row| row[width * 2 / 3..].iter().any(|pixel| pixel.a() > 0));
        assert!(painted, "wordmark text did not rasterize");
        let clipped = image
            .pixels
            .chunks(width)
            .any(|row| row[width - 1].a() > 0);
        assert!(!clipped, "wordmark ran off the right edge");
    }

    #[test]
    fn icon_mark_is_square() {
        let image = raster_svg(SHORTCUT, 128, false).expect("icon");
        assert_eq!(image.size[0], image.size[1]);
        assert!(image.pixels.iter().any(|pixel| pixel.a() > 20));
    }

    /// The mark's frame fits its drawing, with no empty margin round it (#72).
    #[test]
    fn mark_fills_its_frame() {
        let image = raster_svg(MARK, 128, false).expect("mark");
        let [width, height] = image.size;
        let drawn = |x: usize, y: usize| image.pixels[y * width + x].a() > 20;
        assert!((0..width).any(|x| drawn(x, 2)) || (0..width).any(|x| drawn(x, 3)), "empty band at the top");
        assert!((0..width).any(|x| drawn(x, height - 3)), "empty band at the bottom");
        assert!((0..height).any(|y| drawn(3, y)), "empty band at the left");
        assert!((0..height).any(|y| drawn(width - 4, y)), "empty band at the right");
    }

    /// Android needs its launcher and splash images as PNGs. Run this after changing the shortcut icon or logo:
    /// `cargo test -p openiptv-desktop export_android_launcher_images -- --ignored`
    #[test]
    #[ignore]
    fn export_android_launcher_images() {
        let res = concat!(env!("CARGO_MANIFEST_DIR"), "/../../android/app/src/main/res");
        // The launcher draws its own shape, so only the white mark is kept, without the teal tile.
        let svg = std::str::from_utf8(SHORTCUT).unwrap();
        let tile_start = svg.find("<rect").expect("the icon's tile");
        let tile_end = tile_start + svg[tile_start..].find("/>").expect("the tile's end") + 2;
        let mark = format!("{}{}", &svg[..tile_start], &svg[tile_end..]);
        let mark_at = |size: u32| raster_svg(mark.as_bytes(), size, false).unwrap();
        // 108dp at 4x. The mark stays inside the 66dp circle that no launcher shape clips.
        draw_png(432, 432, mark_at(250), None, format!("{res}/mipmap-xxxhdpi/app_icon_foreground.png"));
        // For Android 7, which has no adaptive icons.
        draw_png(320, 320, mark_at(250), teal_fill(), format!("{res}/mipmap-xxxhdpi/app_icon.png"));
        export_android_logo_images();
    }

    /// The Sync Hub's Watch app, installed from a browser, needs PNG icons: an iPhone takes no
    /// SVG for its home screen. The whole tile is teal, since iOS and Android round the corners
    /// themselves, and the mark (its drawing has its own margin) stays inside the middle 80% that Android's masks never cut.
    /// Run after changing the shortcut icon:
    /// `cargo test -p openiptv-desktop export_web_app_icons -- --ignored`
    #[test]
    #[ignore = "writes the Sync Hub's Watch icons"]
    fn export_web_app_icons() {
        let out = concat!(env!("CARGO_MANIFEST_DIR"), "/../openiptv-sync-hub/www/watch");
        let svg = std::str::from_utf8(SHORTCUT).unwrap();
        let tile_start = svg.find("<rect").expect("the icon's tile");
        let tile_end = tile_start + svg[tile_start..].find("/>").expect("the tile's end") + 2;
        let mark = format!("{}{}", &svg[..tile_start], &svg[tile_end..]);
        for size in [180, 192, 512] {
            let art = raster_svg(mark.as_bytes(), size * 88 / 100, false).unwrap();
            draw_png(size, size, art, teal_fill(), format!("{out}/icon-{size}.png"));
        }
    }

    fn teal_fill() -> Option<resvg::tiny_skia::Color> {
        Some(resvg::tiny_skia::Color::from_rgba8(0, 128, 128, 255))
    }

    /// The TV banner and the splash logo, from the logo alone, so they can be drawn again
    /// without touching the launcher's mark.
    #[test]
    #[ignore = "writes the Android logo images"]
    fn export_android_logo_images() {
        let res = concat!(env!("CARGO_MANIFEST_DIR"), "/../../android/app/src/main/res");
        // Google asks for the app's name on the banner, so this is the whole logo, in white for
        // the teal. 320x180dp at 4x: a smaller one is stretched by the launcher and looks soft (#47).
        let white_logo = std::str::from_utf8(LOGO).unwrap().replace("#008080", "#ffffff");
        let logo = raster_svg(white_logo.as_bytes(), 460, true).unwrap();
        draw_png(1280, 720, logo, teal_fill(), format!("{res}/drawable-xxxhdpi/banner.png"));
        // The splash screen, on a clear background because the app supplies its own colour. It
        // shows 420dp wide, so this is enough for 4x screens without enlarging it.
        let splash = raster_svg(LOGO, 720, true).unwrap();
        draw_png(splash.size[0] as u32, 720, splash, None, format!("{res}/drawable-nodpi/splash_logo.png"));
    }

    fn draw_png(width: u32, height: u32, image: egui::ColorImage, fill: Option<resvg::tiny_skia::Color>, path: String) {
        use resvg::tiny_skia::{IntSize, Pixmap, PixmapPaint, Transform};
        let mut canvas = Pixmap::new(width, height).unwrap();
        if let Some(fill) = fill {
            canvas.fill(fill);
        }
        let [art_w, art_h] = [image.size[0] as u32, image.size[1] as u32];
        let bytes: Vec<u8> = image.pixels.iter().flat_map(|pixel| pixel.to_array()).collect();
        let art = Pixmap::from_vec(bytes, IntSize::from_wh(art_w, art_h).unwrap()).unwrap();
        let (x, y) = (((width - art_w) / 2) as i32, ((height - art_h) / 2) as i32);
        canvas.draw_pixmap(x, y, art.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
        std::fs::create_dir_all(std::path::Path::new(&path).parent().unwrap()).unwrap();
        canvas.save_png(&path).unwrap();
    }
}

//! Puts OpenIPTV_shortcut_icon.svg into the Windows executable, which is where Explorer
//! and desktop shortcuts take their icon from.

use std::path::{Path, PathBuf};

const SHORTCUT: &str = "../../assets/home_icons/OpenIPTV_shortcut_icon.svg";

fn main() {
    println!("cargo:rerun-if-changed={SHORTCUT}");
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let ico = out.join("openiptv.ico");
    write_ico(Path::new(SHORTCUT), &ico);
    // A build machine without the Windows resource compiler still gets a working app.
    if let Err(err) = winresource::WindowsResource::new().set_icon(ico.to_str().expect("path")).compile() {
        println!("cargo:warning=The executable has no icon: {err}");
    }
}

fn write_ico(svg: &Path, ico: &Path) {
    let data = std::fs::read(svg).expect("shortcut icon");
    let tree = resvg::usvg::Tree::from_data(&data, &resvg::usvg::Options::default()).expect("shortcut icon is valid SVG");
    let mut dir = ico::IconDir::new(ico::ResourceType::Icon);
    for size in [16u32, 24, 32, 48, 64, 128, 256] {
        let mut pixmap = resvg::tiny_skia::Pixmap::new(size, size).expect("icon size");
        let scale = size as f32 / tree.size().width().max(tree.size().height());
        resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
        // Icons store straight alpha, and resvg draws premultiplied.
        let rgba = pixmap.pixels().iter().flat_map(|pixel| {
            let color = pixel.demultiply();
            [color.red(), color.green(), color.blue(), color.alpha()]
        });
        let image = ico::IconImage::from_rgba_data(size, size, rgba.collect());
        dir.add_entry(ico::IconDirEntry::encode(&image).expect("icon image"));
    }
    dir.write(std::fs::File::create(ico).expect("icon file")).expect("icon file");
}

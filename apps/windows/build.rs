//! Build script that rasterizes the repository root `logo.svg` into:
//! - `OUT_DIR/logo.png` (256x256 full-color RGBA PNG embedded for titlebar & tray icon)
//! - `OUT_DIR/logo.ico` (Windows taskbar / `.exe` icon embedded via `winresource`)

use std::{
    env, fs,
    path::{Path, PathBuf},
};

use image::{ImageBuffer, Rgba};
use resvg::{tiny_skia, usvg};

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let logo_svg_path = manifest_dir.join("../../logo.svg");
    println!("cargo:rerun-if-changed={}", logo_svg_path.display());

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let png_path = out_dir.join("logo.png");
    let ico_path = out_dir.join("logo.ico");

    let svg_data = fs::read(&logo_svg_path).expect("failed to read repository root logo.svg");
    let tree = usvg::Tree::from_data(&svg_data, &usvg::Options::default())
        .expect("failed to parse logo.svg");

    let png_256 = render_svg_rgba(&tree, 256);
    png_256
        .save(&png_path)
        .expect("failed to save rasterized logo.png");

    write_windows_ico(&tree, &ico_path);

    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon(ico_path.to_str().expect("ico path is utf-8"));
        res.compile()
            .expect("failed to embed Windows application icon resource");
    }
}

fn render_svg_rgba(tree: &usvg::Tree, size: u32) -> ImageBuffer<Rgba<u8>, Vec<u8>> {
    let mut pixmap = tiny_skia::Pixmap::new(size, size).expect("valid pixmap size");
    let svg_size = tree.size();
    let sx = size as f32 / svg_size.width().max(1.0);
    let sy = size as f32 / svg_size.height().max(1.0);
    let scale = sx.min(sy);
    let tx = (size as f32 - svg_size.width() * scale) * 0.5;
    let ty = (size as f32 - svg_size.height() * scale) * 0.5;
    let transform = tiny_skia::Transform::from_scale(scale, scale).post_translate(tx, ty);
    resvg::render(tree, transform, &mut pixmap.as_mut());

    // Convert premultiplied RGBA from tiny-skia back to straight RGBA for PNG/ICO.
    let mut straight = Vec::with_capacity((size * size * 4) as usize);
    for px in pixmap.pixels() {
        let a = px.alpha();
        if a == 0 {
            straight.extend_from_slice(&[0, 0, 0, 0]);
        } else {
            let af = f32::from(a) / 255.0;
            let r = (f32::from(px.red()) / af).round().clamp(0.0, 255.0) as u8;
            let g = (f32::from(px.green()) / af).round().clamp(0.0, 255.0) as u8;
            let b = (f32::from(px.blue()) / af).round().clamp(0.0, 255.0) as u8;
            straight.extend_from_slice(&[r, g, b, a]);
        }
    }
    ImageBuffer::from_raw(size, size, straight).expect("buffer size matches dimensions")
}

fn write_windows_ico(tree: &usvg::Tree, ico_path: &Path) {
    // Save a crisp 256x256 PNG-compressed ICO entry supported natively by Windows Vista+.
    let img_256 = render_svg_rgba(tree, 256);
    img_256
        .save_with_format(ico_path, image::ImageFormat::Ico)
        .expect("failed to save logo.ico");
}

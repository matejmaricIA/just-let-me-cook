//! Writes the app icon to `assets/` (SPEC.md 7.2): `cook.ico` (the same
//! file the build embeds in `cook.exe`) and `cook.png` (256 px), for the
//! README and the Ubuntu menu entry. The drawing is `src/icon.rs`.
//!
//! ```text
//! cargo run -p cook --example icon            # writes assets\cook.ico and assets\cook.png
//! cargo run -p cook --example icon -- <dir>   # somewhere else, plus a PNG per size
//! ```

#[path = "../src/icon.rs"]
#[allow(dead_code)]
mod icon;
#[path = "../build/res.rs"]
#[allow(dead_code)]
mod res;

fn main() {
    let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let dir = std::env::args().nth(1).map_or(assets.clone(), Into::into);
    std::fs::create_dir_all(&dir).unwrap();
    let images = res::images();
    std::fs::write(dir.join("cook.ico"), res::ico(&images)).unwrap();
    let big = icon::pixels(256, icon::APP);
    std::fs::write(dir.join("cook.png"), res::png(256, &big)).unwrap();
    if dir != assets {
        // Every size and the grey "no timer" tray icon, for looking at.
        for &size in &res::SIZES {
            let px = icon::pixels(size, icon::APP);
            std::fs::write(dir.join(format!("pan-{size}.png")), res::png(size, &px)).unwrap();
        }
        let grey = icon::pixels(64, [0x9a, 0x9a, 0x9a]);
        std::fs::write(dir.join("pan-64-grey.png"), res::png(64, &grey)).unwrap();
    }
    println!("wrote {}", dir.display());
}

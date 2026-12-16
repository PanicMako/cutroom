use resvg::{tiny_skia, usvg};
use std::{env, fs, path::PathBuf};

fn main() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let config = root.join("branding.toml");
    println!("cargo:rerun-if-changed={}", config.display());
    let brand: toml::Value = toml::from_str(&fs::read_to_string(config).unwrap()).unwrap();
    let icon = root.join(brand["icon"].as_str().expect("icon path"));
    println!("cargo:rerun-if-changed={}", icon.display());
    let svg = usvg::Tree::from_data(&fs::read(icon).unwrap(), &usvg::Options::default()).unwrap();
    let dest = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for (name, pixels) in [("window-icon", 256), ("app-icon", 1024)] {
        let mut pixmap = tiny_skia::Pixmap::new(pixels, pixels).unwrap();
        let scale = pixels as f32 / svg.size().width();
        resvg::render(
            &svg,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut pixmap.as_mut(),
        );
        pixmap.save_png(dest.join(format!("{name}.png"))).unwrap();
    }
}

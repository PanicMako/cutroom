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
    let strip = root.join("assets/launch-strip.png");
    println!("cargo:rerun-if-changed={}", strip.display());
    let sample = tiny_skia::Pixmap::load_png(strip).unwrap();
    assert_eq!((sample.width(), sample.height()), (960, 108));
    fs::write(dest.join("launch-strip.rgba"), sample.data()).unwrap();
    build_icons(&root.join("assets/icons"), &dest);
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

/// Compile the licensed SVGs into monochrome alpha atlases. The application
/// never needs an SVG decoder and a single draw texture serves a whole row.
fn build_icons(source: &std::path::Path, dest: &std::path::Path) {
    use std::fmt::Write;
    println!("cargo:rerun-if-changed={}", source.display());
    let mut icons: Vec<_> = fs::read_dir(source)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "svg"))
        .collect();
    icons.sort_by(|a, b| a.file_stem().cmp(&b.file_stem()));
    let mut table = String::from("const NAMES: &[&str] = &[");
    let drawings: Vec<_> = icons
        .iter()
        .map(|path| {
            let svg =
                usvg::Tree::from_data(&fs::read(path).unwrap(), &usvg::Options::default()).unwrap();
            assert_eq!([svg.size().width(), svg.size().height()], [24., 24.]);
            write!(table, "{:?},", path.file_stem().unwrap()).unwrap();
            svg
        })
        .collect();
    const COLS: usize = 12;
    let rows = icons.len().div_ceil(COLS);
    writeln!(table, "];\nconst GRID: [usize;2] = [{COLS},{rows}];").unwrap();
    table.push_str("const RASTERS: &[(usize, &[u8])] = &[\n");
    for n in [14usize, 16, 18, 20, 24, 28, 32, 36, 40, 48, 54, 64, 72] {
        let stride = n + 2;
        let width = stride * COLS;
        let mut atlas = vec![0_u8; width * stride * rows];
        // Four samples per axis preserve Lucide's rounded joins at 1x.
        let mut pixmap = tiny_skia::Pixmap::new((n * 4) as _, (n * 4) as _).unwrap();
        let s = (n * 4) as f32 / 24.;
        for (i, drawing) in drawings.iter().enumerate() {
            pixmap.fill(tiny_skia::Color::TRANSPARENT);
            resvg::render(
                drawing,
                tiny_skia::Transform::from_scale(s, s),
                &mut pixmap.as_mut(),
            );
            let x0 = 1 + i % COLS * stride;
            let y0 = 1 + i / COLS * stride;
            for y in 0..n {
                for x in 0..n {
                    let mut alpha = 0u16;
                    for v in 0..4 {
                        let start = (4 * y + v) * 4 * n + 4 * x;
                        for pixel in &pixmap.pixels()[start..start + 4] {
                            alpha += u16::from(pixel.alpha());
                        }
                    }
                    atlas[(y0 + y) * width + x0 + x] = ((alpha + 8) / 16) as u8;
                }
            }
        }
        fs::write(dest.join(format!("lucide-{n}.mask")), atlas).unwrap();
        writeln!(table, r#"({n}, include_bytes!("lucide-{n}.mask")),"#).unwrap();
    }
    table.push_str("];\n");
    fs::write(dest.join("lucide.rs"), table).unwrap();
}

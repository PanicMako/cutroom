//! Validate a live eframe window and the project it authored.
use crate::{root, verify};
use anyhow::{Context, Result, ensure};
use image::RgbImage;
use serde_json::Value;
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

pub fn executable(name: &str) -> PathBuf {
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join("target"));
    target
        .join("release")
        .join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
}
pub fn build_shell() -> Result<()> {
    ensure!(
        Command::new("cargo")
            .args([
                "build",
                "--release",
                "-p",
                "shell",
                "-p",
                "media-brain",
                "-p",
                "mcp-hub",
                "-p",
                "mock-agent"
            ])
            .status()?
            .success(),
        "The desktop build failed."
    );
    Ok(())
}
pub fn run(cmd: &mut Command, seconds: u64) -> Result<()> {
    let mut process = cmd.spawn()?;
    let start = Instant::now();
    loop {
        if let Some(code) = process.try_wait()? {
            ensure!(code.success(), "The application exited with {code}.");
            return Ok(());
        }
        if start.elapsed() > Duration::from_secs(seconds) {
            let _ = process.kill();
            let _ = process.wait();
            anyhow::bail!("The application did not finish the requested checks within {seconds}s.")
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
pub fn fresh(name: &str) -> Result<PathBuf> {
    let parent = root().join("out").join(name);
    fs::create_dir_all(&parent)?;
    Ok(tempfile::Builder::new()
        .prefix("run-")
        .tempdir_in(&parent)?
        .keep())
}
pub fn smoke() -> Result<()> {
    build_shell()?;
    let dir = fresh("ui-smoke")?;
    println!("Native screenshots in {}", dir.display());
    run(
        Command::new(executable("shell"))
            .arg("--smoke")
            .arg(&dir)
            .arg("--output")
            .arg(dir.join("projects")),
        450,
    )?;
    check(&dir)
}
pub fn contrast(image: &RgbImage, [x0, y0, x1, y1]: [u32; 4]) -> u16 {
    let (mut min, mut max) = (765u16, 0u16);
    for y in y0..y1.min(image.height()) {
        for x in x0..x1.min(image.width()) {
            let value = image.get_pixel(x, y).0.into_iter().map(u16::from).sum();
            min = min.min(value);
            max = max.max(value);
        }
    }
    max.saturating_sub(min)
}
pub fn has_label(shot: &Value, image: &RgbImage, expected: &str) -> bool {
    let scale = shot["scale"].as_f64().unwrap_or_default();
    shot["labels"].as_array().is_some_and(|labels| {
        labels.iter().any(|entry| {
            if entry["text"] != expected {
                return false;
            }
            let r = std::array::from_fn(|i| {
                (entry["rect"][i].as_f64().unwrap_or_default() * scale).round() as u32
            });
            r[2] <= image.width() && r[3] <= image.height() && contrast(image, r) > 90
        })
    })
}
const SHOTS: &[(&str, u8, u8, &[&str])] = &[
    (
        "welcome",
        0,
        0,
        &[
            "Start an edit",
            "Drop your footage here",
            "Choose files",
            "Choose folder",
            "Try demo",
        ],
    ),
    (
        "studio",
        0,
        0,
        &["Drop", "Brief", "Versions", "Review", "Start an edit"],
    ),
    (
        "video",
        1,
        0,
        &["Timeline", "Video timeline", "Find a take"],
    ),
    (
        "motion",
        2,
        0,
        &["Compositions", "Motion graphics", "Missing shots"],
    ),
    (
        "photo",
        3,
        0,
        &["Photo covers", "Apply brand kit", "Thumbnails (3)"],
    ),
    ("sound", 4, 0, &["Sound mix", "Check levels", "Duck music"]),
    ("light", 0, 0, &["Start an edit", "Drop your footage here"]),
    (
        "footage",
        0,
        0,
        &[
            "Your footage",
            "11 files",
            "Hide flagged",
            "Line 4 needs a shot",
            "Continue to brief",
        ],
    ),
    (
        "brief",
        0,
        1,
        &[
            "Set the brief",
            "Product launch",
            "Cut on beats",
            "Plan versions",
        ],
    ),
    (
        "versions",
        0,
        2,
        &[
            "Storyboards",
            "5 versions",
            "Approve and preview",
            "V1",
            "V5",
        ],
    ),
    (
        "review",
        0,
        3,
        &["Review cuts", "Compare", "Add comment", "Choose export"],
    ),
    ("export", 0, 4, &["Export your cuts", "Export movies"]),
    (
        "finished",
        0,
        4,
        &["Your exports are ready", "Show exports"],
    ),
];
fn check(dir: &Path) -> Result<()> {
    let report: Value = serde_json::from_slice(&fs::read(dir.join("smoke.json"))?)?;
    ensure!(
        report["error"].is_null(),
        "The shell reported {}",
        report["error"]
    );
    ensure!(report["agent"] == "mock", "Expected a scripted ACP run.");
    let mut distinct = HashSet::new();
    for &(name, tab, step, expected) in SHOTS {
        let shot = &report["shots"][name];
        let path = dir.join(format!("{name}.png"));
        let image = image::open(&path)?.to_rgb8();
        let (w, h) = image.dimensions();
        ensure!(
            w >= 960
                && h >= 640
                && contrast(&image, [w / 10, h / 5, w * 7 / 10, h * 9 / 10]) > 150
                && contrast(&image, [0, 0, w, h / 8]) > 150,
            "Blank or clipped {name} capture."
        );
        ensure!(
            distinct.insert(media_brain::hash(&path)?),
            "Duplicate capture on {name}."
        );
        ensure!(
            shot["tab"] == tab && shot["step"] == step && shot["light"] == (name == "light"),
            "Failed to navigate to {name}."
        );
        let pro = matches!(name, "studio" | "video" | "motion" | "photo" | "sound");
        ensure!(shot["pro"] == pro, "Mode switch failed at {name}.");
        let mut labels = vec![
            "Studio",
            "Export",
            "Agent",
            "Scripted agent",
            "Simple",
            "Pro",
        ];
        if pro {
            labels.extend(["Video", "Motion", "Photo", "Sound", "Live"]);
        } else {
            ensure!(
                !has_label(shot, &image, "Video"),
                "Pro tabs visible in Simple mode."
            );
        }
        labels.extend_from_slice(expected);
        for text in labels {
            ensure!(
                has_label(shot, &image, text),
                "Missing visible text {text:?} in {name}.png."
            );
        }
        println!(
            "{name:10} {w}×{h}  tab {}  studio step {}  labels and pixels checked",
            tab + 1,
            step + 1
        );
    }
    let shots = &report["shots"];
    ensure!(
        shots["footage"]["media"] == 11
            && shots["footage"]["missing"] == serde_json::json!([4])
            && shots["versions"]["plans"] == 5
            && shots["review"]["approved"] == true
            && shots["finished"]["exported"] == true,
        "Incomplete Studio workflow."
    );
    println!(
        "First UI frame in {:.2} ms",
        report["first_frame_ms"]
            .as_f64()
            .context("Missing startup time.")?
    );
    for key in ["index_frames_ms", "integration_cpu_ms"] {
        let times = report[key]
            .as_array()
            .context("Missing indexing timings.")?;
        let slowest = times
            .iter()
            .map(|v| v.as_f64().unwrap_or(f64::INFINITY))
            .fold(0.0f64, f64::max);
        println!("{key}  {} frames, max {slowest:.3} ms", times.len());
        ensure!(
            times.len() >= 3 && slowest > 0. && slowest < 16.,
            "Frame budget exceeded or no indexer activity."
        );
    }
    let project = Path::new(report["project"].as_str().context("No project.")?).canonicalize()?;
    ensure!(
        project.starts_with(dir.join("projects")),
        "This project was not made by this run."
    );
    verify::verify(&project)
}
#[test]
fn hidden_text_and_empty_pixels_fail() {
    let mut image = RgbImage::new(24, 16);
    let shot = serde_json::json!({"scale":2.,"labels":[{"text":"Studio","rect":[2,2,4,4]}]});
    assert!(!has_label(&shot, &image, "Studio"));
    image.put_pixel(2, 2, image::Rgb([255; 3]));
    assert!(!has_label(&shot, &image, "Studio"));
    image.put_pixel(5, 5, image::Rgb([255; 3]));
    assert!(has_label(&shot, &image, "Studio"));
    assert!(!has_label(&shot, &image, "Video"));
}

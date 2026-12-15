#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
mod app;
mod chrome;
mod editors;
mod embed_check;
mod modules;
mod player;
mod smoke;
mod studio;
mod worker;
use clap::Parser;
use std::{path::PathBuf, time::Instant};
#[derive(Parser, Debug)]
#[command(version)]
struct Options {
    /// Open an existing project or import a folder.
    path: Option<PathBuf>,
    #[arg(long)]
    pro: bool,
    #[arg(long)]
    light: bool,
    #[arg(long, hide = true)]
    smoke: Option<PathBuf>,
    #[arg(long, hide = true)]
    default_check: Option<PathBuf>,
    #[arg(long, hide = true)]
    embed_check: Option<PathBuf>,
    #[arg(long)]
    output: Option<PathBuf>,
}
fn title(persona: &str) -> String {
    format!("{} · {persona}", project::BRAND.name)
}
fn main() {
    let start = Instant::now();
    let args = Options::parse();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_time()
        .build()
        .expect("Worker runtime");
    let _runtime = runtime.enter();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(title("Studio"))
            .with_inner_size([1300., 820.])
            .with_min_inner_size([980., 660.]),
        // XWayland is required for physical positioning on a Wayland desktop.
        #[cfg(target_os = "linux")]
        event_loop_builder: Some(Box::new(|events| {
            use winit::platform::x11::EventLoopBuilderExtX11;
            if std::env::var_os("DISPLAY").is_some() {
                events.with_x11();
            }
        })),
        renderer: eframe::Renderer::Wgpu,
        centered: true,
        ..Default::default()
    };
    let result = eframe::run_native(
        &project::BRAND.name,
        options,
        Box::new(move |cc| Ok(Box::new(app::Studio::new(cc, args, start)))),
    );
    if result.is_err() {
        eprintln!(
            "{} could not open a graphics window. Check your display and GPU driver, then retry.",
            project::BRAND.name
        );
        std::process::exit(1);
    }
    runtime.shutdown_timeout(std::time::Duration::from_secs(2));
}
#[test]
fn title_tracks_current_persona() {
    assert!(title("Studio").contains(&project::BRAND.name));
    assert_ne!(title("Video"), title("Photo"));
}

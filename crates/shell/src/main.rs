#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
mod app;
mod appearance;
mod audio;
mod brief;
mod chrome;
mod creative;
mod editors;
mod embed_check;
mod exports;
#[cfg(feature = "gpu-tests")]
mod gpu_test;
mod modules;
mod narration;
mod player;
mod projects;
mod review;
mod smoke;
mod storyboards;
mod studio;
mod worker;
mod workspace;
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
    tools_check: Option<PathBuf>,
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
    let isolated =
        args.smoke.is_some() || args.default_check.is_some() || args.tools_check.is_some();
    #[cfg(feature = "gpu-tests")]
    if isolated && std::env::var_os("CUTROOM_NATIVE_TEST").is_none() {
        if let Err(error) = gpu_test::run(args, start) {
            eprintln!(
                "The offscreen GPU test failed. Check the graphics driver and retry. {error:#}"
            );
            std::process::exit(1);
        }
        return;
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(title(if isolated { "Interface test" } else { "Studio" }))
            .with_icon(
                eframe::icon_data::from_png_bytes(ui_kit::WINDOW_ICON).expect("built-in app icon"),
            )
            .with_maximize_button(!isolated)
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
        // A decoded 8-bit preview and the active theme must keep their exact
        // channel values as the playhead, panels and window move.
        dithering: false,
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

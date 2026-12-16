#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
mod agent_setup;
mod app;
mod appearance;
mod audio;
mod brief;
mod chat;
mod chrome;
mod commands;
mod compositor;
mod creative;
mod documents;
mod editors;
mod embed_check;
mod exports;
mod footage;
#[cfg(feature = "gpu-tests")]
mod gpu_test;
mod modules;
mod narration;
mod panels;
mod player;
mod projects;
mod review;
mod sheets;
mod single_window;
mod smoke;
mod start;
mod storyboards;
mod studio;
mod toolbar;
mod worker;
mod workspace;
use clap::Parser;
use std::{path::PathBuf, time::Instant};
#[derive(Parser, Debug)]
#[command(version)]
struct Options {
    /// Open an existing project or import a folder.
    path: Option<PathBuf>,
    #[arg(long, hide = true)]
    update_health: Option<String>,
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
    #[arg(long, hide = true)]
    single_window_check: Option<PathBuf>,
    /// Use lightweight project tools and load professional editors on demand.
    #[arg(long)]
    on_demand: bool,
    #[arg(long)]
    output: Option<PathBuf>,
}
fn title(persona: &str) -> String {
    format!("{} · {persona}", project::BRAND.name)
}
fn main() {
    let start = Instant::now();
    let args = Options::parse();
    if let Some(version) = &args.update_health {
        if version != env!("CARGO_PKG_VERSION") || module_manager::self_update::health().is_err() {
            std::process::exit(1);
        }
        return;
    }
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
    let diagnostic = isolated || args.embed_check.is_some() || args.single_window_check.is_some();
    let mut wgpu_options = eframe::egui_wgpu::WgpuConfiguration::default();
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut wgpu_options.wgpu_setup {
        setup.instance_descriptor.backends = craft_host::BACKENDS;
    }
    let options = eframe::NativeOptions {
        wgpu_options,
        viewport: egui::ViewportBuilder::default()
            .with_title(title(if isolated { "Interface test" } else { "Studio" }))
            .with_icon(
                eframe::icon_data::from_png_bytes(ui_kit::WINDOW_ICON).expect("built-in app icon"),
            )
            .with_maximize_button(!isolated)
            .with_active(!diagnostic)
            .with_window_level(if diagnostic && cfg!(target_os = "macos") {
                // Background tests must never cover the user’s work.
                egui::WindowLevel::AlwaysOnBottom
            } else {
                egui::WindowLevel::Normal
            })
            .with_inner_size([1300., 820.])
            .with_min_inner_size([980., 660.]),
        renderer: eframe::Renderer::Wgpu,
        #[cfg(target_os = "macos")]
        event_loop_builder: Some(Box::new(move |events| {
            use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
            if diagnostic {
                events
                    .with_activation_policy(ActivationPolicy::Accessory)
                    .with_activate_ignoring_other_apps(false);
            }
        })),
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
    modules::updates::commit_on_exit();
}
#[test]
fn title_tracks_current_persona() {
    assert!(title("Studio").contains(&project::BRAND.name));
    assert_ne!(title("Video"), title("Photo"));
}

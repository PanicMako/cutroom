//! Offscreen integration for the screenshot suite. Desktop compositors suspend
//! drawing in covered windows. Keep using the real shell, rendering a full wgpu
//! pass every frame, and present to a texture instead of occupying the desktop.
//! The docking suite always uses the native winit event loop.
use crate::{
    Options,
    app::{Busy, Studio},
};
use anyhow::Result;
use eframe::{
    App,
    egui_wgpu::{RenderState, RendererOptions, ScreenDescriptor},
    wgpu,
};
use egui::{ColorImage, Context, Pos2, RawInput, Rect, ViewportCommand, ViewportId, vec2};
use egui_kittest::{
    TestRenderer,
    wgpu::{WgpuTestRenderer, create_render_state, default_wgpu_setup},
};
use std::time::{Duration, Instant};

struct Display {
    gpu: RenderState,
    target: Option<wgpu::Texture>,
}
impl Display {
    fn paint(&mut self, ctx: &Context, frame: &egui::FullOutput) {
        let gpu = &self.gpu;
        let scale = ctx.pixels_per_point();
        let size = ctx.content_rect().size() * scale;
        let width = size.x.round() as u32;
        let height = size.y.round() as u32;
        if self
            .target
            .as_ref()
            .is_none_or(|t| t.width() != width || t.height() != height)
        {
            self.target = Some(gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Interface test"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                dimension: wgpu::TextureDimension::D2,
                format: gpu.target_format,
                sample_count: 1,
                mip_level_count: 1,
                view_formats: &[],
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            }));
        }
        let view = self
            .target
            .as_ref()
            .unwrap()
            .create_view(&Default::default());
        let screen = ScreenDescriptor {
            size_in_pixels: [width, height],
            pixels_per_point: scale,
        };
        let primitives = ctx.tessellate(frame.shapes.clone(), scale);
        let mut renderer = gpu.renderer.write();
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let before =
            renderer.update_buffers(&gpu.device, &gpu.queue, &mut encoder, &primitives, &screen);
        {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Studio"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                })
                .forget_lifetime();
            renderer.render(&mut pass, &primitives, &screen);
        }
        gpu.queue
            .submit(before.into_iter().chain([encoder.finish()]));
    }
}

pub fn run(args: Options, start: Instant) -> Result<()> {
    let gpu = create_render_state(
        default_wgpu_setup(),
        RendererOptions {
            dithering: false,
            ..Default::default()
        },
    );
    eprintln!(
        "egui_kittest · {:?} · full-resolution offscreen window",
        gpu.adapter.get_info().backend
    );
    let mut snapshots = WgpuTestRenderer::from_render_state(gpu.clone());
    let mut display = Display {
        gpu: gpu.clone(),
        target: None,
    };
    let ctx = desktop_context();
    let mut creation = eframe::CreationContext::_new_kittest(ctx.clone());
    creation.wgpu_render_state = Some(gpu.clone());
    let mut frame = eframe::Frame::_new_kittest();
    frame.wgpu_render_state = Some(gpu);
    let mut window = Studio::new(&creation, args, start);
    let mut size = vec2(1300., 820.);
    loop {
        let tick = Instant::now();
        let indexing = window.busy == Some(Busy::Index);
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            time: Some(start.elapsed().as_secs_f64()),
            focused: true,
            ..Default::default()
        };
        input
            .viewports
            .get_mut(&ViewportId::ROOT)
            .unwrap()
            .native_pixels_per_point = Some(2.);
        window.raw_input_hook(&ctx, &mut input);
        window.logic(&ctx, &mut frame);
        let mut output = ctx.run_ui(input, |ui| window.ui(ui, &mut frame));
        snapshots.handle_delta(&mut output.textures_delta);
        display.paint(&ctx, &output);
        // Include egui's input, layout, tessellation, texture uploads and actual
        // GPU submission. Disk writes and synchronous test readbacks are separate.
        if indexing && let Some(smoke) = &mut window.smoke {
            smoke.record_gpu_frame(tick.elapsed());
        }
        for command in &output.viewport_output[&ViewportId::ROOT].commands {
            match command {
                ViewportCommand::Close => {
                    window.on_exit();
                    return Ok(());
                }
                ViewportCommand::InnerSize(next) => size = *next,
                ViewportCommand::Screenshot(cb) => {
                    let shot = snapshots
                        .render(&ctx, &output)
                        .map_err(anyhow::Error::msg)?;
                    cb.clone()
                        .complete(std::sync::Arc::new(ColorImage::from_rgba_unmultiplied(
                            [shot.width() as usize, shot.height() as usize],
                            shot.as_raw(),
                        )));
                }
                _ => {}
            }
        }
        // Drive the same 60 Hz presentation cadence when there is no swapchain.
        std::thread::sleep(Duration::from_secs_f64(1. / 60.).saturating_sub(tick.elapsed()));
    }
}

fn desktop_context() -> Context {
    let ctx = Context::default();
    // Match eframe's native fallback for scripts outside the bundled Inter faces.
    ctx.add_font_provider(std::sync::Arc::new(
        egui_system_font_provider::SystemFontProvider::new(),
    ));
    ctx
}

// macOS ships the Indic system faces. Minimal Linux desktops may have no
// Devanagari fonts installed, so this is a CoreText integration test.
#[cfg(target_os = "macos")]
#[test]
fn filenames_in_both_interface_weights_use_system_fallback() {
    let ctx = desktop_context();
    ui_kit::fonts(&ctx);
    ctx.set_missing_glyph_policy(egui::epaint::text::MissingGlyphPolicy::Panic);
    let filenames = ["पहली झलक.mov", "मुंबई यात्रा ०१.mp4", "বাংলা.srt"];
    let mut output = ctx.run_ui(RawInput::default(), |ui| {
        for name in filenames {
            for font in [ui_kit::regular(14.), ui_kit::bold(18.)] {
                assert!(ui.fonts_mut(|fonts| fonts.has_glyphs(&font, name)));
                ui.label(egui::RichText::new(name).font(font));
            }
        }
    });
    output.textures_delta.clear();
    assert!(!output.shapes.is_empty());
}

//! A windowless eframe backend. Use the editor's own AppCreator, device
//! preferences, callbacks and renderer. No editor model is visible here.
use crate::{
    Bounds, Clipboard, Gpu, Input, Output, Picture, Reply, Turn, native, read, readback, send,
    validate,
};
#[cfg(target_os = "macos")]
use anyhow::Context as _;
use anyhow::{Result, ensure};
use eframe::{
    AppCreator, Frame, NativeOptions,
    egui_wgpu::{RenderState, RendererOptions, ScreenDescriptor},
};
use egui::{Context, RawInput, ViewportCommand, ViewportId};
use std::{
    io::{BufReader, Write},
    net::{Ipv4Addr, TcpStream},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

pub fn enabled() -> bool {
    std::env::var_os("CUTROOM_EMBED").is_some()
}

pub fn run_native(name: &str, options: NativeOptions, creator: AppCreator<'_>) -> eframe::Result {
    if !enabled() {
        return eframe::run_native(name, options, creator);
    }
    // A failed connection must never fall through to an independent window.
    run(options, creator).map_err(|e| eframe::Error::AppCreation(e.into()))
}

#[derive(Debug)]
struct File(PathBuf);
impl egui::DroppedFile for File {
    fn path(&self) -> &Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0)
            .map_err(|_| "The dropped file could not be read. Check its location.".into())
    }
}

fn raw(ctx: &Context, input: Input, size: [u32; 2], elapsed: f64, max_texture: u32) -> RawInput {
    let zoom = ctx.zoom_factor();
    let scale = input.scale * zoom;
    let area = egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(size[0] as f32, size[1] as f32) / scale,
    );
    let mut events = input.events;
    if !events
        .iter()
        .any(|e| matches!(e, egui::Event::ModifiersChanged(_)))
        && ctx.input(|i| i.modifiers) != input.modifiers
    {
        events.insert(0, egui::Event::ModifiersChanged(input.modifiers));
    }
    for event in &mut events {
        match event {
            egui::Event::PointerMoved(p)
            | egui::Event::PointerButton { pos: p, .. }
            | egui::Event::Touch { pos: p, .. }
            | egui::Event::MiddleClickPaste { pos: p, .. } => *p = (*p) / zoom,
            egui::Event::MouseMoved(v) => *v /= zoom,
            egui::Event::MouseWheel {
                delta,
                unit: egui::MouseWheelUnit::Point,
                ..
            } => *delta /= zoom,
            _ => {}
        }
    }
    let mut raw = RawInput {
        screen_rect: Some(area),
        time: Some(elapsed),
        max_texture_side: Some(max_texture as usize),
        focused: input.focus,
        events,
        hovered_files: input.hovered,
        dropped_files: input
            .dropped
            .into_iter()
            .map(|p| Arc::new(File(p)) as egui::DroppedFileHandle)
            .collect(),
        ..Default::default()
    };
    let root = raw.viewports.get_mut(&ViewportId::ROOT).unwrap();
    if input.close_requested {
        root.events.push(egui::ViewportEvent::Close);
    }
    root.inner_rect = Some(area);
    root.outer_rect = Some(area);
    root.monitor_size = Some(area.size());
    root.native_pixels_per_point = Some(input.scale);
    root.focused = Some(input.focus);
    root.minimized = Some(false);
    root.occluded = Some(false);
    raw
}

struct Display {
    state: RenderState,
    gpu: Gpu,
    target: Option<native::Surface>,
    count: u64,
    nonce: String,
}

impl Display {
    fn paint(
        &mut self,
        ctx: &Context,
        size: [u32; 2],
        output: &mut egui::FullOutput,
        clear: [f32; 4],
    ) -> Result<Picture> {
        let gpu = &self.gpu;
        let mut handle = None;
        if self
            .target
            .as_ref()
            .is_none_or(|s| [s.texture.width(), s.texture.height()] != size)
        {
            let (surface, key) = native::Surface::export(gpu, &self.nonce, size)?;
            self.target = Some(surface);
            handle = Some(key);
        }
        let target = self.target.as_ref().unwrap();
        let view = target.texture.create_view(&Default::default());
        let screen = ScreenDescriptor {
            size_in_pixels: size,
            pixels_per_point: output.pixels_per_point,
        };
        let primitives =
            ctx.tessellate(std::mem::take(&mut output.shapes), output.pixels_per_point);
        let mut renderer = self.state.renderer.write();
        for (id, image) in output.textures_delta.set.drain() {
            for delta in image {
                renderer.update_texture(&gpu.device, &gpu.queue, id, &delta);
            }
        }
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let before =
            renderer.update_buffers(&gpu.device, &gpu.queue, &mut encoder, &primitives, &screen);
        {
            let [r, g, b, a] = clear.map(f64::from);
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Embedded editor"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                })
                .forget_lifetime();
            renderer.render(&mut pass, &primitives, &screen);
        }
        let index = gpu
            .queue
            .submit(before.into_iter().chain([encoder.finish()]));
        for id in output.textures_delta.free.drain() {
            renderer.free_texture(&id);
        }
        drop(renderer);
        gpu.wait(index)?;
        target.publish(gpu)?;
        self.count += 1;
        Ok(Picture {
            id: self.count,
            size,
            handle,
        })
    }
}

fn run(options: NativeOptions, creator: AppCreator<'_>) -> Result<()> {
    ensure!(
        std::env::var("CUTROOM_SURFACE").as_deref() == Ok(crate::ABI),
        "Incompatible editor surface."
    );
    let port = std::env::var("CUTROOM_EMBED")?.parse::<u16>()?;
    let nonce = std::env::var("CUTROOM_EMBED_NONCE")?;
    let mut channel = BufReader::new(TcpStream::connect((Ipv4Addr::LOCALHOST, port))?);
    channel.get_ref().set_nodelay(true)?;
    channel
        .get_ref()
        .set_write_timeout(Some(Duration::from_secs(10)))?;
    writeln!(channel.get_mut(), "{nonce}")?;
    let bounds: Bounds = read(&mut channel)?;
    #[cfg(target_os = "macos")]
    let accessory = {
        use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy as Policy};
        let app = NSApplication::sharedApplication(
            objc2::MainThreadMarker::new().context("The editor needs the main thread.")?,
        );
        app.setActivationPolicy(Policy::Accessory);
        Some(app.activationPolicy() == Policy::Accessory)
    };
    #[cfg(not(target_os = "macos"))]
    let accessory = None;
    let ack = |Bounds(serial, visible, x, y, w, h, focus): Bounds, scale: f32| Reply {
        exiting: false,
        close_allowed: None,
        serial,
        accessory,
        visible: Some(visible),
        decorated: false,
        position: Some([x, y]),
        size: [w, h],
        focus: focus && visible,
        scale: scale.into(),
        shortcut: 0,
        picture: None,
        output: None,
    };
    send(channel.get_mut(), &ack(bounds, 1.))?;
    let mut config = options.wgpu_options;
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup {
        setup.instance_descriptor.backends = crate::BACKENDS;
    }
    let instance = pollster::block_on(config.wgpu_setup.new_instance());
    let state = pollster::block_on(RenderState::create(
        &config,
        &instance,
        None,
        RendererOptions::default(),
    ))?;
    ensure!(
        state.target_format == wgpu::TextureFormat::Rgba8Unorm,
        "The editor requires an RGBA render target."
    );
    let gpu = Gpu {
        device: state.device.clone(),
        queue: state.queue.clone(),
    };
    let mut display = Display {
        gpu,
        state: state.clone(),
        target: None,
        count: 0,
        nonce,
    };
    let ctx = Context::default();
    ctx.set_embed_viewports(true);
    let start = Instant::now();
    let repaint = Arc::new(Mutex::new(start));
    let wake = repaint.clone();
    ctx.set_request_repaint_callback(move |req| {
        if let Some(deadline) = Instant::now().checked_add(req.delay) {
            let mut next = wake.lock().unwrap();
            *next = (*next).min(deadline);
        }
    });
    // eframe 0.37 exposes its empty headless constructors, but no public
    // constructor taking a target. Supply the actual wgpu state to both.
    let mut cc = eframe::CreationContext::_new_kittest(ctx.clone());
    cc.wgpu_render_state = Some(state.clone());
    let mut frame = Frame::_new_kittest();
    frame.wgpu_render_state = Some(state.clone());
    let mut app = creator(&cc).map_err(anyhow::Error::from_boxed)?;
    let mut last = None;
    let mut serial = bounds.0;
    let mut requested = false;
    loop {
        #[cfg(target_os = "macos")]
        let result = objc2::rc::autoreleasepool(|_| {
            process(
                &mut channel,
                &mut display,
                &ctx,
                &mut *app,
                &mut frame,
                start,
                &repaint,
                &mut last,
                &mut serial,
                &mut requested,
                &ack,
            )
        });
        #[cfg(not(target_os = "macos"))]
        let result = process(
            &mut channel,
            &mut display,
            &ctx,
            &mut *app,
            &mut frame,
            start,
            &repaint,
            &mut last,
            &mut serial,
            &mut requested,
            &ack,
        );
        if !result? {
            break;
        }
    }
    ctx.on_exit();
    #[cfg(any(
        feature = "guest-glow",
        all(target_os = "macos", feature = "guest-mac-glow")
    ))]
    app.on_exit(None);
    #[cfg(not(any(
        feature = "guest-glow",
        all(target_os = "macos", feature = "guest-mac-glow")
    )))]
    app.on_exit();
    Ok(())
}

type Last = (
    bool,
    [u32; 2],
    f32,
    bool,
    egui::Modifiers,
    Vec<egui::HoveredFile>,
);

#[allow(clippy::too_many_arguments)]
fn process(
    channel: &mut BufReader<TcpStream>,
    display: &mut Display,
    ctx: &Context,
    app: &mut dyn eframe::App,
    frame: &mut Frame,
    start: Instant,
    repaint: &Mutex<Instant>,
    last: &mut Option<Last>,
    serial: &mut u64,
    requested: &mut bool,
    ack: &impl Fn(Bounds, f32) -> Reply,
) -> Result<bool> {
    let Turn { bounds, mut input } = read(channel)?;
    ensure!(
        bounds.0 == *serial + 1 && (0.25..=8.).contains(&input.scale),
        "Invalid pane request."
    );
    *serial = bounds.0;
    let size = [bounds.4, bounds.5];
    validate(size)?;
    let visible = bounds.1;
    input.focus &= visible;
    let mut reply = ack(bounds, input.scale);
    if input.exit {
        send(channel.get_mut(), &reply)?;
        return Ok(false);
    }
    reply.focus = input.focus;
    let current = (
        visible,
        size,
        input.scale,
        input.focus,
        input.modifiers,
        input.hovered.clone(),
    );
    let asked = input.close_requested;
    // As in egui-winit, ViewportCommand::Close creates a *request* on
    // the following turn. Exiting immediately would bypass a save dialog.
    let from_menu = std::mem::take(requested);
    input.close_requested |= from_menu;
    let mut cancelled = false;
    reply.close_allowed = asked.then_some(true);
    if input.close_requested
        || last.as_ref() != Some(&current)
        || !input.events.is_empty()
        || !input.dropped.is_empty()
        || Instant::now() >= *repaint.lock().unwrap()
    {
        *repaint.lock().unwrap() = Instant::now() + Duration::from_secs(1);
        *last = Some(current);
        let mut raw = raw(
            ctx,
            input,
            size,
            start.elapsed().as_secs_f64(),
            display.gpu.device.limits().max_texture_dimension_2d,
        );
        app.raw_input_hook(ctx, &mut raw);
        ctx.set_embed_viewports(true);
        let mut output = ctx.run_ui(raw, |ui| {
            app.logic(ui.ctx(), frame);
            app.ui(ui, frame);
        });
        let clear = app.clear_color(&ctx.global_style().visuals);
        reply.picture = Some(display.paint(ctx, size, &mut output, clear)?);
        let mut platform = Output {
            commands: std::mem::take(&mut output.platform_output.commands),
            cursor: output.platform_output.cursor_icon,
            ime: output.platform_output.ime,
            text_input: ctx.egui_wants_keyboard_input(),
            zoom: ctx.zoom_factor(),
            ..Default::default()
        };
        if let Some(root) = output.viewport_output.get_mut(&ViewportId::ROOT) {
            if let Some(when) = Instant::now().checked_add(root.repaint_delay) {
                let mut next = repaint.lock().unwrap();
                *next = when.min(*next);
            }
            for command in root.commands.drain(..) {
                match command {
                    ViewportCommand::Close => *requested = true,
                    ViewportCommand::CancelClose => {
                        cancelled = true;
                        if asked {
                            reply.close_allowed = Some(false);
                        }
                    }
                    ViewportCommand::Screenshot(done) => {
                        let bytes =
                            readback(&display.gpu, &display.target.as_ref().unwrap().texture)?;
                        done.complete(Arc::new(egui::ColorImage::from_rgba_premultiplied(
                            size.map(|n| n as usize),
                            &bytes,
                        )));
                    }
                    ViewportCommand::RequestCopy => platform.clipboard.push(Clipboard::Copy),
                    ViewportCommand::RequestCut => platform.clipboard.push(Clipboard::Cut),
                    ViewportCommand::RequestPaste => platform.clipboard.push(Clipboard::Paste),
                    _ => {}
                }
            }
        }
        reply.output = Some(platform);
    }
    reply.exiting = from_menu && !cancelled;
    send(channel.get_mut(), &reply)?;
    Ok(!reply.exiting)
}

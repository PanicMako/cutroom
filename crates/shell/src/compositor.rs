//! Input is translated against the last presented pane. System commands and
//! IME output travel in the other direction. The editor never receives a
//! native handle to the shell or input aimed at another shell control.
use craft_host::{Clipboard, Editor, Gpu, Input, Output, Texture};
use eframe::{egui_wgpu::RenderState, wgpu};
use egui::{Color32, Context, Event, Key, Pos2, RawInput, Rect, TextureId, Ui, ViewportCommand};

// The upstream Video header has a fixed-width menu between its modes and
// right-hand actions. Render at the physical pixel size even on a small pane,
// but give those controls enough logical room to avoid overlapping hit areas.
pub fn fit(tab: usize, width: f32) -> f32 {
    let minimum = match tab {
        1 => 1216.,
        2 | 4 => 944.,
        _ => 824.,
    };
    (width / minimum).clamp(0.5, 1.)
}

fn adjust(mut input: Input, factor: f32) -> Input {
    input.scale *= factor;
    for event in &mut input.events {
        match event {
            Event::PointerMoved(p)
            | Event::PointerButton { pos: p, .. }
            | Event::Touch { pos: p, .. }
            | Event::MiddleClickPaste { pos: p, .. } => *p = *p / factor,
            Event::MouseMoved(v)
            | Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: v,
                ..
            } => *v /= factor,
            _ => {}
        }
    }
    input
}

struct Binding {
    state: RenderState,
    texture: Texture,
    id: TextureId,
}
impl Binding {
    fn new(state: &RenderState, texture: Texture) -> Self {
        let id = state.renderer.write().register_native_texture(
            &state.device,
            &texture.create_view(&Default::default()),
            wgpu::FilterMode::Linear,
        );
        Self {
            state: state.clone(),
            texture,
            id,
        }
    }
}
impl Drop for Binding {
    fn drop(&mut self) {
        self.state.renderer.write().free_texture(&self.id);
    }
}

#[derive(Default)]
struct Routing {
    pointer: Option<Pos2>,
    over: bool,
    buttons: u8,
    focus: bool,
    touches: Vec<egui::TouchId>,
}

fn reserved(key: Key, modifiers: egui::Modifiers) -> bool {
    (modifiers.command || modifiers.ctrl)
        && !modifiers.alt
        && (matches!(
            key,
            Key::Num1
                | Key::Num2
                | Key::Num3
                | Key::Num4
                | Key::Num5
                | Key::Num6
                | Key::Num7
                | Key::Num8
                | Key::Num9
                | Key::Slash
                | Key::Comma
                | Key::Q
                | Key::M
        ) || (modifiers.shift && matches!(key, Key::L | Key::O | Key::A | Key::E)))
}

impl Routing {
    fn route(
        &mut self,
        raw: &mut RawInput,
        rect: Rect,
        scale: f32,
        modifiers: egui::Modifiers,
    ) -> Input {
        let mut input = Input {
            scale,
            modifiers,
            ..Default::default()
        };
        let local = |p: Pos2| (p - rect.min).to_pos2();
        let mut events = Vec::new();
        for event in std::mem::take(&mut raw.events) {
            let at = self.pointer.is_some_and(|p| rect.contains(p));
            let captured = self.buttons != 0;
            let mut keep = false;
            let send = match &event {
                Event::PointerMoved(p) => {
                    self.pointer = Some(*p);
                    keep = !captured;
                    let inside = rect.contains(*p);
                    if !inside && self.over && !captured {
                        events.push(Event::PointerGone);
                    }
                    self.over = inside;
                    if inside || captured {
                        events.push(Event::PointerMoved(local(*p)));
                    }
                    false
                }
                Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers,
                } => {
                    self.pointer = Some(*pos);
                    let mask = 1u8 << (*button as u8);
                    let deliver = if *pressed {
                        self.focus = rect.contains(*pos);
                        if self.focus {
                            self.buttons |= mask;
                        }
                        self.focus
                    } else {
                        let was = self.buttons & mask != 0;
                        self.buttons &= !mask;
                        was
                    };
                    if deliver {
                        events.push(Event::PointerButton {
                            pos: local(*pos),
                            button: *button,
                            pressed: *pressed,
                            modifiers: *modifiers,
                        });
                        if self.buttons == 0 && !rect.contains(*pos) {
                            events.push(Event::PointerGone);
                        }
                    }
                    keep = !deliver;
                    false
                }
                Event::Touch {
                    device_id,
                    id,
                    phase,
                    pos,
                    force,
                } => {
                    if *phase == egui::TouchPhase::Start && rect.contains(*pos) {
                        self.touches.push(*id);
                    }
                    let deliver = self.touches.contains(id);
                    if deliver {
                        events.push(Event::Touch {
                            device_id: *device_id,
                            id: *id,
                            phase: *phase,
                            pos: local(*pos),
                            force: *force,
                        });
                        if matches!(phase, egui::TouchPhase::Cancel | egui::TouchPhase::End) {
                            self.touches.retain(|t| t != id);
                        }
                    }
                    keep = !deliver;
                    false
                }
                Event::MiddleClickPaste { pos, text } => {
                    keep = !rect.contains(*pos);
                    if !keep {
                        events.push(Event::MiddleClickPaste {
                            pos: local(*pos),
                            text: text.clone(),
                        });
                    }
                    false
                }
                Event::PointerGone => {
                    self.pointer = None;
                    keep = true;
                    let was = self.over;
                    self.over = false;
                    was || captured
                }
                Event::ModifiersChanged(m) => {
                    keep = true;
                    input.modifiers = *m;
                    true
                }
                Event::WindowFocused(focused) => {
                    keep = true;
                    if !focused {
                        self.buttons = 0;
                        self.touches.clear();
                    }
                    self.focus
                }
                Event::MouseWheel { .. }
                | Event::MouseMoved(_)
                | Event::Zoom(_)
                | Event::Rotate(_) => at || captured,
                Event::Key { key, modifiers, .. } => self.focus && !reserved(*key, *modifiers),
                Event::Ime(_)
                | Event::Text(_)
                | Event::Copy
                | Event::Cut
                | Event::Paste(_)
                | Event::PasteImage(_) => self.focus,
                _ => false,
            };
            if send {
                events.push(event.clone());
            }
            let translated = matches!(
                event,
                Event::PointerButton { .. }
                    | Event::PointerMoved(_)
                    | Event::Touch { .. }
                    | Event::MiddleClickPaste { .. }
            );
            if keep || (!send && !translated) {
                raw.events.push(event);
            }
        }
        if self.pointer.is_some_and(|p| rect.contains(p)) {
            input.dropped = raw
                .dropped_files
                .drain(..)
                .map(|f| f.path().to_owned())
                .collect();
            input.hovered = std::mem::take(&mut raw.hovered_files);
        }
        input.events = events;
        input.focus = raw.focused && self.focus;
        input
    }
}

pub struct Compositor {
    gpu: Option<RenderState>,
    binding: Option<Binding>,
    active: Option<(usize, Rect)>,
    routing: Routing,
}
impl Compositor {
    pub fn new(gpu: Option<RenderState>) -> Self {
        Self {
            gpu,
            binding: None,
            active: None,
            routing: Routing::default(),
        }
    }
    pub fn device(&self) -> Option<Gpu> {
        self.gpu.as_ref().map(|s| Gpu {
            device: s.device.clone(),
            queue: s.queue.clone(),
        })
    }
    pub fn clear(&mut self) {
        self.binding = None;
        self.active = None;
        self.routing = Routing::default();
    }
    pub fn presented(&self, tab: usize) -> Option<Rect> {
        self.active
            .filter(|(n, _)| *n == tab && self.binding.is_some())
            .map(|(_, r)| r)
    }
    pub fn texture_pixels(&self) -> Option<[u32; 2]> {
        let texture = &self.binding.as_ref()?.texture;
        Some([texture.width(), texture.height()])
    }
    pub fn route(&mut self, tab: usize, editor: &Editor, raw: &mut RawInput, ctx: &Context) {
        if let Some((active, rect)) = self.active
            && active == tab
        {
            let scale = raw
                .viewport()
                .native_pixels_per_point
                .unwrap_or(ctx.native_pixels_per_point().unwrap_or(1.))
                * ctx.zoom_factor();
            let modifiers = ctx.input(|i| i.modifiers);
            editor.input(adjust(
                self.routing.route(raw, rect, scale, modifiers),
                fit(tab, rect.width()),
            ));
        }
    }
    pub fn paint(&mut self, ui: &mut Ui, tab: usize, editor: &Editor, interactive: bool) -> bool {
        let Some(gpu) = &self.gpu else {
            return false;
        };
        let rect = ui.max_rect();
        if self.active.map(|(n, _)| n) != Some(tab) {
            self.routing = Routing {
                focus: true,
                pointer: ui.ctx().pointer_latest_pos(),
                ..Default::default()
            };
        }
        if self.active != Some((tab, rect)) {
            editor.input(Input {
                focus: interactive,
                scale: ui.ctx().pixels_per_point() * fit(tab, rect.width()),
                ..Default::default()
            });
        }
        let Some((texture, _, output)) = editor.frame() else {
            return false;
        };
        self.active = Some((tab, rect));
        if self
            .binding
            .as_ref()
            .is_none_or(|old| old.texture != texture)
        {
            self.binding = Some(Binding::new(gpu, texture));
        }
        ui.painter()
            .with_clip_rect(rect.intersect(ui.clip_rect()))
            .image(
                self.binding.as_ref().unwrap().id,
                rect,
                Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)),
                Color32::WHITE,
            );
        ui.allocate_rect(rect, egui::Sense::hover());
        if interactive {
            self.system_output(ui.ctx(), rect, output, fit(tab, rect.width()));
        }
        true
    }

    fn system_output(&self, ctx: &Context, rect: Rect, mut output: Output, factor: f32) {
        if self.routing.over || self.routing.buttons != 0 {
            ctx.set_cursor_icon(output.cursor);
        }
        if self.routing.focus {
            let map = |r: Rect| {
                Rect::from_min_max(
                    rect.min + r.min.to_vec2() * output.zoom * factor,
                    rect.min + r.max.to_vec2() * output.zoom * factor,
                )
            };
            ctx.output_mut(|o| {
                o.commands.append(&mut output.commands);
                if let Some(mut ime) = output.ime {
                    ime.rect = map(ime.rect);
                    ime.cursor_rect = map(ime.cursor_rect);
                    o.ime = Some(ime);
                }
            });
            for cmd in output.clipboard {
                ctx.send_viewport_cmd(match cmd {
                    Clipboard::Copy => ViewportCommand::RequestCopy,
                    Clipboard::Paste => ViewportCommand::RequestPaste,
                    Clipboard::Cut => ViewportCommand::RequestCut,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{DroppedFile, Modifiers, PointerButton, pos2, vec2};
    use std::{path::Path, sync::Arc};
    #[derive(Debug)]
    struct Drop;
    impl egui::DroppedFile for Drop {
        fn path(&self) -> &Path {
            Path::new("अनुक्रम/clip.mp4")
        }
        fn bytes(&self) -> Result<Vec<u8>, String> {
            panic!("Input forwarding must not read the file")
        }
    }

    #[test]
    fn narrow_pane_preserves_physical_input_and_consumes_drops_once() {
        let area = Rect::from_min_size(pos2(24., 50.), vec2(912., 640.));
        let p = area.min + vec2(120., 75.);
        let wheel = |unit| Event::MouseWheel {
            unit,
            delta: vec2(6., -12.),
            modifiers: Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
        };
        let mut raw = RawInput {
            focused: true,
            hovered_files: vec![egui::HoveredFile {
                path: Some(Drop.path().into()),
                ..Default::default()
            }],
            dropped_files: vec![Arc::new(Drop)],
            events: vec![
                Event::PointerMoved(p),
                button(p, true),
                button(p, false),
                wheel(egui::MouseWheelUnit::Point),
                wheel(egui::MouseWheelUnit::Line),
                Event::Zoom(1.4),
                Event::Copy,
                Event::Cut,
                Event::Paste("परीक्षण".into()),
            ],
            ..Default::default()
        };
        let mut routing = Routing::default();
        let input = adjust(
            routing.route(&mut raw, area, 2., Modifiers::NONE),
            fit(1, area.width()),
        );
        assert!(raw.hovered_files.is_empty() && raw.dropped_files.is_empty());
        assert_eq!(input.hovered[0].path.as_deref(), Some(Drop.path()));
        assert_eq!(input.dropped, [Drop.path().to_owned()]);
        assert_eq!(input.scale, 1.5);
        assert_eq!(input.events[0], Event::PointerMoved(pos2(160., 100.)));
        assert_eq!(input.events[2], button(pos2(160., 100.), false));
        assert!(
            matches!(input.events[3], Event::MouseWheel {delta, ..} if delta == vec2(8., -16.))
        );
        assert_eq!(input.events[4], wheel(egui::MouseWheelUnit::Line));
        assert_eq!(input.events[5], Event::Zoom(1.4));
        assert_eq!(
            &input.events[6..],
            &[Event::Copy, Event::Cut, Event::Paste("परीक्षण".into())]
        );
        assert_eq!(raw.events, [Event::PointerMoved(p)]);
        raw.events = vec![Event::PointerMoved(Pos2::ZERO)];
        raw.dropped_files.push(Arc::new(Drop));
        let outside = routing.route(&mut raw, area, 2., Modifiers::NONE);
        assert!(outside.dropped.is_empty());
        assert_eq!(raw.dropped_files.len(), 1);
    }
    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }
    #[test]
    fn minimize_is_always_routed_to_the_shell() {
        for modifiers in [Modifiers::COMMAND, Modifiers::CTRL] {
            assert!(reserved(Key::M, modifiers));
            assert!(reserved(Key::M, modifiers | Modifiers::SHIFT));
            assert!(!reserved(Key::M, modifiers | Modifiers::ALT));
        }
        assert!(!reserved(Key::M, Modifiers::NONE));
    }
    #[test]
    fn pointer_capture_and_shortcut_scope() {
        let area = Rect::from_min_max(pos2(100., 50.), pos2(800., 600.));
        let p = pos2(120., 80.);
        let mut raw = RawInput {
            events: vec![
                Event::PointerMoved(p),
                button(p, true),
                Event::PointerMoved(Pos2::ZERO),
                button(Pos2::ZERO, false),
                Event::Ime(egui::ImeEvent::Commit("हिंदी".into())),
                Event::Key {
                    key: Key::Num1,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::COMMAND,
                },
            ],
            ..Default::default()
        };
        let mut routing = Routing::default();
        let input = routing.route(&mut raw, area, 2., Modifiers::NONE);
        assert_eq!(input.events[0], Event::PointerMoved(pos2(20., 30.)));
        assert_eq!(input.events[3], button(pos2(-100., -50.), false));
        assert!(input.events.contains(&Event::PointerGone));
        assert!(matches!(input.events.last(), Some(Event::Ime(_))));
        assert!(matches!(
            raw.events.last(),
            Some(Event::Key { key: Key::Num1, .. })
        ));
        assert_eq!(routing.buttons, 0);
        raw.events = vec![
            button(Pos2::ZERO, true),
            Event::Text("private comment".into()),
        ];
        let input = routing.route(&mut raw, area, 2., Modifiers::NONE);
        assert!(input.events.is_empty() && !input.focus);
        assert_eq!(raw.events.len(), 2);
    }
}

//! A frame exchange has a single owner at a time. The editor finishes its GPU
//! submission before sending a frame. A host worker copies it to a persistent
//! local texture and waits for that copy before sending the next input. The UI
//! only samples the local texture. No window, framebuffer polling or pixel IPC.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    io::{BufRead, Read, Write},
    path::PathBuf,
    time::Duration,
};
pub use wgpu::Texture;
use wgpu::{TextureDescriptor, TextureUsages as Uses};

#[cfg(target_os = "macos")]
#[path = "metal.rs"]
mod native;
#[cfg(target_os = "linux")]
#[path = "vulkan.rs"]
mod native;
#[cfg(windows)]
#[path = "dx12.rs"]
mod native;

#[cfg(test)]
mod process_test;

pub mod dialog;
#[cfg(feature = "guest")]
pub mod guest;
pub use native::{BACKEND, Inbox};

#[cfg(target_os = "macos")]
pub const BACKENDS: wgpu::Backends = wgpu::Backends::METAL;
#[cfg(windows)]
pub const BACKENDS: wgpu::Backends = wgpu::Backends::DX12;
#[cfg(target_os = "linux")]
pub const BACKENDS: wgpu::Backends = wgpu::Backends::VULKAN;

pub const ABI: &str = "cutroom-offscreen-v1";
pub const MAX_BYTES: u64 = 128 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bounds(
    pub u64,
    pub bool,
    pub i32,
    pub i32,
    pub u32,
    pub u32,
    pub bool,
);

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Input {
    /// A real window-close event, with the editor's own unsaved-work veto.
    #[serde(default)]
    pub close_requested: bool,
    /// Only after a clean close, explicit discard, or host shutdown.
    #[serde(default)]
    pub exit: bool,
    pub events: Vec<egui::Event>,
    pub hovered: Vec<egui::HoveredFile>,
    pub dropped: Vec<PathBuf>,
    pub modifiers: egui::Modifiers,
    pub focus: bool,
    pub scale: f32,
}

impl Input {
    pub fn merge(&mut self, mut other: Self) {
        self.close_requested |= other.close_requested;
        self.exit |= other.exit;
        self.events.append(&mut other.events);
        self.dropped.append(&mut other.dropped);
        self.hovered = other.hovered;
        self.modifiers = other.modifiers;
        self.focus = other.focus;
        self.scale = other.scale;
    }
    pub fn take(&mut self) -> Self {
        Self {
            close_requested: std::mem::take(&mut self.close_requested),
            exit: std::mem::take(&mut self.exit),
            events: std::mem::take(&mut self.events),
            dropped: std::mem::take(&mut self.dropped),
            ..self.clone()
        }
    }
}

#[derive(Serialize, Deserialize)]
pub struct Turn {
    pub bounds: Bounds,
    pub input: Input,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Output {
    pub commands: Vec<egui::OutputCommand>,
    pub cursor: egui::CursorIcon,
    pub ime: Option<egui::output::IMEOutput>,
    pub clipboard: Vec<Clipboard>,
    pub zoom: f32,
    pub text_input: bool,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub enum Clipboard {
    Cut,
    Copy,
    Paste,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug)]
pub struct Picture {
    pub id: u64,
    pub size: [u32; 2],
    /// Present only on allocation. Never reuse a handle sent by an earlier process.
    pub handle: Option<u64>,
}

#[derive(Serialize, Deserialize)]
pub struct Reply {
    /// The user chose Quit within an editor and its own close handler agreed.
    #[serde(default)]
    pub exiting: bool,
    #[serde(default)]
    pub close_allowed: Option<bool>,
    pub serial: u64,
    pub accessory: Option<bool>,
    pub visible: Option<bool>,
    pub decorated: bool,
    pub position: Option<[i32; 2]>,
    pub size: [u32; 2],
    pub focus: bool,
    pub scale: f64,
    pub shortcut: u8,
    pub picture: Option<Picture>,
    pub output: Option<Output>,
}

pub fn send(stream: &mut impl Write, msg: &impl Serialize) -> Result<()> {
    let mut data = serde_json::to_vec(msg)?;
    ensure!(
        (data.len() as u64) < MAX_BYTES,
        "The pane message is too large."
    );
    data.push(b'\n');
    stream.write_all(&data)?;
    Ok(())
}

pub fn read<T: serde::de::DeserializeOwned>(stream: &mut impl BufRead) -> Result<T> {
    let mut data = Vec::new();
    stream.take(MAX_BYTES).read_until(b'\n', &mut data)?;
    ensure!(
        data.last() == Some(&b'\n'),
        "The pane disconnected or sent an incomplete message."
    );
    Ok(serde_json::from_slice(&data)?)
}

pub fn validate(size: [u32; 2]) -> Result<()> {
    ensure!(
        size.into_iter().all(|n| (1..=16384).contains(&n)) && size[0] * size[1] <= 67_108_864,
        "The pane dimensions are invalid."
    );
    Ok(())
}

fn descriptor(size: [u32; 2]) -> TextureDescriptor<'static> {
    TextureDescriptor {
        label: Some("Editor exchange"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: Uses::RENDER_ATTACHMENT | Uses::COPY_SRC | Uses::COPY_DST | Uses::TEXTURE_BINDING,
        view_formats: &[],
    }
}

#[derive(Clone)]
pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
}

impl Gpu {
    pub fn wait(&self, index: wgpu::SubmissionIndex) -> Result<()> {
        self.device.poll(wgpu::PollType::Wait {
            submission_index: Some(index),
            timeout: Some(Duration::from_secs(10)),
        })?;
        Ok(())
    }

    pub fn offscreen() -> Result<Self> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = BACKENDS;
        let instance = wgpu::Instance::new(desc);
        let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
        Ok(Self { device, queue })
    }
}

/// The host owns the receive right and the local copy. The guest can never
/// change the shell's texture binding, even while resizing or exiting.
pub struct Importer {
    gpu: Gpu,
    inbox: Inbox,
    shared: Option<native::Import>,
    local: Option<Texture>,
    pid: u32,
    last_id: u64,
}

impl Importer {
    pub fn new(gpu: Gpu, inbox: Inbox, pid: u32) -> Self {
        Self {
            gpu,
            inbox,
            shared: None,
            local: None,
            pid,
            last_id: 0,
        }
    }
    pub fn receive(&mut self, frame: Picture) -> Result<Texture> {
        validate(frame.size)?;
        ensure!(frame.id > self.last_id, "Repeated editor frame.");
        if let Some(handle) = frame.handle {
            let shared = self
                .inbox
                .receive(&self.gpu, self.pid, frame.size, handle)?;
            self.local = Some(self.gpu.device.create_texture(&descriptor(frame.size)));
            self.shared = Some(shared);
        }
        let shared = self
            .shared
            .as_ref()
            .context("The editor omitted the texture handle.")?;
        let local = self.local.as_ref().context("No editor texture.")?;
        ensure!(
            [local.width(), local.height()] == frame.size,
            "Stale pane dimensions."
        );
        shared.copy_to(&self.gpu, local)?;
        self.last_id = frame.id;
        Ok(local.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_oversize_and_incomplete_frames() {
        for size in [[0, 1], [u32::MAX, 1], [10000, 10000]] {
            assert!(validate(size).is_err());
        }
        assert!(validate([7680, 4320]).is_ok());
        assert!(read::<u8>(&mut &b"1"[..]).is_err());
        assert_eq!(read::<u8>(&mut &b"1\n2"[..]).unwrap(), 1);
    }
    #[test]
    fn forwards_composition_and_drop_once() {
        let mut input = Input::default();
        input.merge(Input {
            events: vec![egui::Event::Ime(egui::ImeEvent::Commit("नमस्ते".into()))],
            dropped: vec!["clip.mov".into()],
            scale: 2.,
            focus: true,
            ..Default::default()
        });
        let mut data = vec![];
        send(&mut data, &input.take()).unwrap();
        let decoded: Input = read(&mut &data[..]).unwrap();
        assert_eq!(decoded.events.len(), 1);
        assert_eq!(decoded.dropped.len(), 1);
        assert!(input.events.is_empty() && input.dropped.is_empty() && input.focus);
    }
}

/// Only explicit screenshot callbacks and integration checks read back pixels.
pub fn readback(gpu: &Gpu, texture: &Texture) -> Result<Vec<u8>> {
    let width = texture.width() * 4;
    let stride = width.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let size = u64::from(stride) * u64::from(texture.height());
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Requested editor capture"),
        size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: None,
            },
        },
        texture.size(),
    );
    let submission = gpu.queue.submit([enc.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    gpu.wait(submission)?;
    rx.recv_timeout(Duration::from_secs(5))??;
    let view = buffer.slice(..).get_mapped_range()?;
    let mut pixels = Vec::with_capacity((width * texture.height()) as usize);
    for row in view.chunks_exact(stride as usize) {
        pixels.extend_from_slice(&row[..width as usize]);
    }
    drop(view);
    buffer.unmap();
    Ok(pixels)
}

#[cfg(test)]
#[test]
fn repeated_gpu_turns_preserve_pixels_and_reject_stale_frames() -> Result<()> {
    let gpu = Gpu::offscreen()?;
    let nonce = format!("f{:063x}", std::process::id());
    let mut importer = Importer::new(gpu.clone(), Inbox::new(&nonce)?, std::process::id());
    let mut id = 0;
    for size in [[257, 133], [63, 126]] {
        let (surface, key) = native::Surface::export(&gpu, &nonce, size)?;
        for color in [[18, 60, 99, 255], [130, 82, 17, 255]] {
            let pixels = color.repeat((size[0] * size[1]) as usize);
            gpu.queue.write_texture(
                surface.texture.as_image_copy(),
                &pixels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(size[0] * 4),
                    rows_per_image: None,
                },
                surface.texture.size(),
            );
            gpu.wait(gpu.queue.submit([]))?;
            surface.publish(&gpu)?;
            id += 1;
            let frame = Picture {
                id,
                size,
                handle: (id % 2 == 1).then_some(key),
            };
            let local = importer.receive(frame)?;
            assert_eq!(readback(&gpu, &local)?, pixels);
            assert!(importer.receive(frame).is_err());
        }
    }
    Ok(())
}

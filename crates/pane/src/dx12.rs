//! A single committed D3D12 render target, shared as an unnamed NT handle.
//! The sender owns the handle for the texture's entire lifetime. Only the
//! host duplicates it, and only from its own authenticated child process.
use super::{Gpu, Texture, descriptor, validate};
use anyhow::{Context, Result, ensure};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use wgpu::{
    hal::{api::Dx12, dx12},
    wgt::TextureUses,
};
use windows::Win32::{
    Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE},
    Graphics::{Direct3D12::*, Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM},
    System::Threading::{GetCurrentProcess, OpenProcess, PROCESS_DUP_HANDLE},
};
#[cfg(any(feature = "guest", test))]
use windows::{
    Win32::{Foundation::GENERIC_ALL, Graphics::Dxgi::Common::DXGI_SAMPLE_DESC},
    core::PCWSTR,
};

pub const BACKEND: &str = "D3D12 / DXGI NT handle";
pub struct Inbox;
pub(super) type Import = Surface;
pub(super) struct Surface {
    pub texture: Texture,
    _owner: Option<OwnedHandle>,
}

impl Inbox {
    pub fn new(_nonce: &str) -> Result<Self> {
        Ok(Self)
    }
    pub(super) fn receive(
        &self,
        gpu: &Gpu,
        pid: u32,
        size: [u32; 2],
        handle: u64,
    ) -> Result<Surface> {
        validate(size)?;
        ensure!(
            pid != 0 && handle > 0 && handle <= isize::MAX as u64,
            "Invalid D3D12 handle."
        );
        // SAFETY: the handle number has meaning only in the supervised
        // child's process. RAII closes both local handles on every exit.
        let resource = unsafe {
            let process =
                OwnedHandle::from_raw_handle(OpenProcess(PROCESS_DUP_HANDLE, false, pid)?.0);
            let mut local = HANDLE::default();
            DuplicateHandle(
                HANDLE(process.as_raw_handle()),
                HANDLE(handle as usize as *mut _),
                GetCurrentProcess(),
                &mut local,
                0,
                false,
                DUPLICATE_SAME_ACCESS,
            )?;
            let local = OwnedHandle::from_raw_handle(local.0);
            let hal = gpu
                .device
                .as_hal::<Dx12>()
                .context("A Direct3D 12 device is required.")?;
            let mut object: Option<ID3D12Resource> = None;
            hal.raw_device()
                .OpenSharedHandle(HANDLE(local.as_raw_handle()), &mut object)?;
            object.context("The editor did not provide a D3D12 resource.")?
        };
        wrap(gpu, resource, size, None)
    }
}

impl Surface {
    #[cfg(any(feature = "guest", test))]
    pub fn export(gpu: &Gpu, _nonce: &str, size: [u32; 2]) -> Result<(Self, u64)> {
        validate(size)?;
        let heap = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            CreationNodeMask: 1,
            VisibleNodeMask: 1,
            ..Default::default()
        };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: size[0].into(),
            Height: size[1],
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ..Default::default()
        };
        // SAFETY: create a shareable, unnamed 2D RGBA texture on this exact
        // device and retain the returned handle until the sender retires it.
        let (resource, handle) = unsafe {
            let hal = gpu
                .device
                .as_hal::<Dx12>()
                .context("A Direct3D 12 device is required.")?;
            let device = hal.raw_device();
            let mut resource: Option<ID3D12Resource> = None;
            device.CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_SHARED,
                &desc,
                D3D12_RESOURCE_STATE_COMMON,
                None,
                &mut resource,
            )?;
            let resource = resource.context("Could not allocate an editor texture.")?;
            let handle =
                device.CreateSharedHandle(&resource, None, GENERIC_ALL.0, PCWSTR::null())?;
            (resource, OwnedHandle::from_raw_handle(handle.0))
        };
        let key = handle.as_raw_handle() as usize as u64;
        Ok((wrap(gpu, resource, size, Some(handle))?, key))
    }
    /// PRESENT maps to D3D12_RESOURCE_STATE_COMMON. Each peer returns
    /// ownership in the same state, with the submission fully completed.
    fn release(&self, gpu: &Gpu, mut encoder: wgpu::CommandEncoder) -> Result<()> {
        encoder.transition_resources(
            std::iter::empty(),
            std::iter::once(wgpu::wgt::TextureTransition {
                texture: &self.texture,
                selector: None,
                state: TextureUses::PRESENT,
            }),
        );
        gpu.wait(gpu.queue.submit([encoder.finish()]))
    }
    #[cfg(any(feature = "guest", test))]
    pub fn publish(&self, gpu: &Gpu) -> Result<()> {
        self.release(gpu, gpu.device.create_command_encoder(&Default::default()))
    }
    pub fn copy_to(&self, gpu: &Gpu, local: &Texture) -> Result<()> {
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_texture(
            self.texture.as_image_copy(),
            local.as_image_copy(),
            local.size(),
        );
        self.release(gpu, encoder)
    }
}
fn wrap(
    gpu: &Gpu,
    resource: ID3D12Resource,
    size: [u32; 2],
    owner: Option<OwnedHandle>,
) -> Result<Surface> {
    let desc = descriptor(size);
    // SAFETY: the COM object is live. Reject all incompatible resources
    // before transferring the reference to wgpu-hal.
    let raw = unsafe { resource.GetDesc() };
    ensure!(
        raw.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
            && raw.Width == u64::from(size[0])
            && raw.Height == size[1]
            && raw.DepthOrArraySize == 1
            && raw.MipLevels == 1
            && raw.Format == DXGI_FORMAT_R8G8B8A8_UNORM
            && raw.SampleDesc.Count == 1
            && raw.Flags == D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
        "Unexpected shared D3D12 texture descriptor."
    );
    // SAFETY: both the initial resource and the other process's completed
    // submission use COMMON. The guest clears every attachment on first use.
    let texture = unsafe {
        let texture =
            dx12::Device::texture_from_raw(resource, desc.format, desc.dimension, desc.size, 1, 1);
        gpu.device
            .create_texture_from_hal::<Dx12>(texture, &desc, TextureUses::PRESENT)
    };
    Ok(Surface {
        texture,
        _owner: owner,
    })
}

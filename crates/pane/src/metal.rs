//! One private receive right for each supervised process. Launchd only owns
//! a send right. Destroying the receiver invalidates every outstanding sender
//! and removes the bootstrap name. Never publish a globally visible IOSurface.
use super::{Gpu, descriptor, validate};
use anyhow::{Context, Result, ensure};
#[cfg(any(feature = "guest", test))]
use mach2::{bootstrap::bootstrap_look_up, mach_port::mach_port_deallocate};
use mach2::{
    bootstrap::{bootstrap_port, bootstrap_register},
    mach_port::{mach_port_allocate, mach_port_destroy, mach_port_insert_right},
    message::*,
    port::MACH_PORT_RIGHT_RECEIVE,
    traps::mach_task_self,
};
use objc2_io_surface::IOSurfaceRef;
use objc2_metal::{
    MTLDevice, MTLPixelFormat, MTLStorageMode, MTLTextureDescriptor, MTLTextureType,
    MTLTextureUsage,
};
use std::ffi::CString;
use wgpu::{
    Texture,
    hal::{api::Metal, metal},
};

pub const BACKEND: &str = "Metal / IOSurface";
pub(super) type Import = Surface;
const FORMAT: i32 = i32::from_be_bytes(*b"RGBA");
const TAG: i32 = 0x43524d31;
#[repr(C)]
#[derive(Default)]
struct Message {
    header: mach_msg_header_t,
    body: mach_msg_body_t,
    right: mach_msg_port_descriptor_t,
    trailer: mach_msg_audit_trailer_t,
}
const LENGTH: u32 = std::mem::offset_of!(Message, trailer) as u32;

fn name(nonce: &str) -> Result<CString> {
    ensure!(
        nonce.len() == 64 && nonce.bytes().all(|c| c.is_ascii_hexdigit()),
        "Invalid service name."
    );
    Ok(CString::new(format!("io.cutroom.pane.{nonce}"))?)
}

fn check(status: i32) -> Result<()> {
    ensure!(
        status == 0,
        "The local graphics port was unavailable ({status})."
    );
    Ok(())
}

pub struct Inbox(u32);
impl Drop for Inbox {
    fn drop(&mut self) {
        // SAFETY: this struct always owns its one receive right, including
        // any send references still present in the receiving task.
        unsafe {
            mach_port_destroy(mach_task_self(), self.0);
        }
    }
}

impl Inbox {
    pub fn new(nonce: &str) -> Result<Self> {
        let service = name(nonce)?;
        let mut port = 0;
        // SAFETY: the destination is valid and the service is a unique,
        // bounded NUL-terminated string. Cleanup also runs on setup errors.
        unsafe {
            check(mach_port_allocate(
                mach_task_self(),
                MACH_PORT_RIGHT_RECEIVE,
                &mut port,
            ))?;
            let inbox = Self(port);
            check(mach_port_insert_right(
                mach_task_self(),
                port,
                port,
                MACH_MSG_TYPE_MAKE_SEND,
            ))?;
            check(bootstrap_register(
                bootstrap_port,
                service.as_ptr().cast_mut(),
                port,
            ))?;
            Ok(inbox)
        }
    }

    pub(super) fn receive(
        &self,
        gpu: &Gpu,
        pid: u32,
        size: [u32; 2],
        handle: u64,
    ) -> Result<Surface> {
        let mut msg = Message::default();
        // MACH_RCV_TRAILER_ELEMENTS(MACH_RCV_TRAILER_AUDIT), as defined in
        // mach/message.h. Verify the sender independently of the TCP handshake.
        let opts = MACH_RCV_MSG | MACH_RCV_TIMEOUT | (3 << 24);
        // SAFETY: Message is C-layout, sized for one port and audit trailer.
        // Destroy the received rights on both success and validation failure.
        unsafe {
            check(mach_msg(
                &mut msg.header,
                opts,
                0,
                size_of::<Message>() as u32,
                self.0,
                2000,
                0,
            ))?;
            let valid = msg.header.msgh_id == TAG
                && handle == TAG as u64
                && msg.header.msgh_bits & MACH_MSGH_BITS_COMPLEX != 0
                && msg.header.msgh_size == LENGTH
                && msg.body.msgh_descriptor_count == 1
                && msg.right.type_ == MACH_MSG_PORT_DESCRIPTOR as u8
                && msg.trailer.msgh_trailer_size as usize >= size_of::<mach_msg_audit_trailer_t>()
                && msg.trailer.msgh_audit.val[5] == pid;
            let surface = valid
                .then(|| IOSurfaceRef::lookup_from_mach_port(msg.right.name))
                .flatten();
            mach_msg_destroy(&mut msg.header);
            let surface = surface.context("Rejected an invalid or foreign graphics port.")?;
            wrap(gpu, &surface, size, true)
        }
    }
}

#[cfg(any(feature = "guest", test))]
struct SendRight(u32);
#[cfg(any(feature = "guest", test))]
impl Drop for SendRight {
    fn drop(&mut self) {
        // SAFETY: each lookup/create granted a single user reference.
        unsafe {
            mach_port_deallocate(mach_task_self(), self.0);
        }
    }
}

pub(super) struct Surface {
    pub texture: Texture,
}

impl Surface {
    #[cfg(any(feature = "guest", test))]
    pub fn publish(&self, _gpu: &Gpu) -> Result<()> {
        Ok(())
    }
    #[cfg(any(feature = "guest", test))]
    pub fn export(gpu: &Gpu, nonce: &str, size: [u32; 2]) -> Result<(Self, u64)> {
        use objc2_core_foundation::{CFDictionary, CFNumber};
        use objc2_io_surface::{
            kIOSurfaceBytesPerElement, kIOSurfaceHeight, kIOSurfacePixelFormat, kIOSurfaceWidth,
        };
        validate(size)?;
        let service = name(nonce)?;
        let dims = [size[0] as i32, size[1] as i32, 4, FORMAT].map(CFNumber::new_i32);
        // SAFETY: the keys are IOSurface property constants and the dictionary
        // retains all four numbers through construction of the surface.
        let surface = unsafe {
            let keys = [
                kIOSurfaceWidth,
                kIOSurfaceHeight,
                kIOSurfaceBytesPerElement,
                kIOSurfacePixelFormat,
            ];
            let dict = CFDictionary::from_slices(&keys, &dims.each_ref().map(|v| &**v));
            IOSurfaceRef::new(dict.as_opaque()).context("Cannot allocate editor surface.")?
        };
        let shared = wrap(gpu, &surface, size, false)?;
        let mut dest = 0;
        // SAFETY: bootstrap_look_up returns a send right. The kernel copies
        // both send rights, so our RAII guards release the originals.
        unsafe {
            check(bootstrap_look_up(
                bootstrap_port,
                service.as_ptr(),
                &mut dest,
            ))?;
            let dest = SendRight(dest);
            let right = SendRight(surface.create_mach_port());
            let mut msg = Message {
                header: mach_msg_header_t {
                    msgh_bits: MACH_MSGH_BITS_COMPLEX | MACH_MSG_TYPE_COPY_SEND,
                    msgh_remote_port: dest.0,
                    msgh_id: TAG,
                    msgh_size: LENGTH,
                    ..Default::default()
                },
                body: mach_msg_body_t {
                    msgh_descriptor_count: 1,
                },
                right: mach_msg_port_descriptor_t::new(right.0, MACH_MSG_TYPE_COPY_SEND),
                ..Default::default()
            };
            check(mach_msg(
                &mut msg.header,
                MACH_SEND_MSG | MACH_SEND_TIMEOUT,
                LENGTH,
                0,
                0,
                2000,
                0,
            ))?;
        }
        Ok((shared, TAG as u64))
    }
    pub fn copy_to(&self, gpu: &Gpu, local: &Texture) -> Result<()> {
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_texture(
            self.texture.as_image_copy(),
            local.as_image_copy(),
            local.size(),
        );
        gpu.wait(gpu.queue.submit([enc.finish()]))
    }
}

fn wrap(gpu: &Gpu, surface: &IOSurfaceRef, size: [u32; 2], import: bool) -> Result<Surface> {
    validate(size)?;
    ensure!(
        surface.width() == size[0] as usize
            && surface.height() == size[1] as usize
            && surface.bytes_per_element() == 4
            && surface.pixel_format() == FORMAT as u32
            && surface.bytes_per_row() >= surface.width() * 4,
        "Unexpected IOSurface format."
    );
    let desc = descriptor(size);
    // SAFETY: create the Metal resource on exactly this wgpu device. Both
    // descriptors cover the same plane, extent, sample count and mip levels.
    // MTLTexture keeps the IOSurface alive after we release the Mach right.
    let texture = unsafe {
        let raw = {
            let dev = gpu
                .device
                .as_hal::<Metal>()
                .context("The editor needs a Metal device.")?;
            let device = dev.raw_device();
            let props =
                MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                    MTLPixelFormat::RGBA8Unorm,
                    surface.width(),
                    surface.height(),
                    false,
                );
            props.setUsage(MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead);
            props.setStorageMode(if device.hasUnifiedMemory() {
                MTLStorageMode::Shared
            } else {
                MTLStorageMode::Managed
            });
            device
                .newTextureWithDescriptor_iosurface_plane(&props, surface, 0)
                .context("Metal could not attach the surface.")?
        };
        let tex = metal::Device::texture_from_raw(
            raw,
            desc.format,
            MTLTextureType::Type2D,
            1,
            1,
            desc.size.into(),
            None,
        );
        let state = if import {
            wgpu::wgt::TextureUses::COPY_SRC
        } else {
            wgpu::wgt::TextureUses::UNINITIALIZED
        };
        gpu.device
            .create_texture_from_hal::<Metal>(tex, &desc, state)
    };
    Ok(Surface { texture })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn metal_port_lifetime_and_pixels() -> Result<()> {
        let gpu = Gpu::offscreen()?;
        let nonce = format!("{:064x}", std::process::id());
        let size = [257, 131];
        let inbox = Inbox::new(&nonce)?;
        let (shared, handle) = Surface::export(&gpu, &nonce, size)?;
        let pixels = [11, 80, 140, 255].repeat((size[0] * size[1]) as usize);
        gpu.queue.write_texture(
            shared.texture.as_image_copy(),
            &pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size[0] * 4),
                rows_per_image: None,
            },
            shared.texture.size(),
        );
        gpu.wait(gpu.queue.submit([]))?;
        let imported = inbox.receive(&gpu, std::process::id(), size, handle)?;
        drop(shared);
        drop(inbox);
        let local = gpu.device.create_texture(&descriptor(size));
        imported.copy_to(&gpu, &local)?;
        assert!(crate::readback(&gpu, &local)? == pixels);
        // A second receiver can reuse the exact name after launchd processes
        // its dead-name notification. No deprecated NULL registration.
        for _ in 0..100 {
            if let Ok(next) = Inbox::new(&nonce) {
                drop(next);
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        anyhow::bail!("Mach service remained registered after the last receiver exited.")
    }
}

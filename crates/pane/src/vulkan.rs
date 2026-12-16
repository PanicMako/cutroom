//! A display-server-independent Vulkan exchange. Store a tightly packed
//! RGBA image in device-local external memory. Transfer buffer operations
//! avoid assumptions about DRM modifiers, row pitch or tiling. No mapping.
//! Both peers finish and release to VK_QUEUE_FAMILY_EXTERNAL before handing
//! the turn back. The shell's sampling texture is always locally owned.
use super::{Gpu, Texture, validate};
use anyhow::{Context, Result, ensure};
use ash::{khr::external_memory_fd, vk};
#[cfg(any(feature = "guest", test))]
use std::io::Write;
use std::{
    io::Read,
    os::{
        fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd},
        linux::net::SocketAddrExt,
        unix::net::{SocketAddr, UnixListener, UnixStream},
    },
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use wgpu::{
    hal::api::Vulkan,
    wgt::{TextureTransition, TextureUses},
};

pub const BACKEND: &str = "Vulkan / DMA-BUF or opaque external fd";
type Flags = vk::ExternalMemoryHandleTypeFlags;
const USAGE: vk::BufferUsageFlags = vk::BufferUsageFlags::from_raw(
    vk::BufferUsageFlags::TRANSFER_SRC.as_raw() | vk::BufferUsageFlags::TRANSFER_DST.as_raw(),
);
fn address(nonce: &str) -> Result<SocketAddr> {
    ensure!(
        nonce.len() == 64 && nonce.bytes().all(|b| b.is_ascii_hexdigit()),
        "Invalid graphics service."
    );
    Ok(SocketAddr::from_abstract_name(format!("cutroom-{nonce}"))?)
}

pub struct Inbox(UnixListener);
impl Inbox {
    pub fn new(nonce: &str) -> Result<Self> {
        let listener = UnixListener::bind_addr(&address(nonce)?)?;
        listener.set_nonblocking(true)?;
        Ok(Self(listener))
    }
    pub(super) fn receive(
        &self,
        gpu: &Gpu,
        pid: u32,
        size: [u32; 2],
        handle: u64,
    ) -> Result<Import> {
        validate(size)?;
        // The guest connects and sends the descriptor before reporting a frame.
        let (mut stream, _) = self.0.accept()?;
        stream.set_read_timeout(Some(Duration::from_secs(2)))?;
        let mut credentials = libc::ucred {
            pid: 0,
            uid: 0,
            gid: 0,
        };
        let mut len = size_of::<libc::ucred>() as libc::socklen_t;
        // SAFETY: both destinations are valid and the peer address is a
        // connected Linux socket. The kernel supplies these credentials.
        let status = unsafe {
            libc::getsockopt(
                stream.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&raw mut credentials).cast(),
                &mut len,
            )
        };
        ensure!(
            status == 0 && credentials.pid as u32 == pid,
            "Unexpected graphics sender."
        );
        let fd = receive_fd(&stream)?;
        let mut identity = [0; 32];
        stream.read_exact(&mut identity)?;
        let (shared, _) = Import::allocate(gpu, size, Some((fd, handle, identity)))?;
        Ok(shared)
    }
}

fn receive_fd(stream: &UnixStream) -> Result<OwnedFd> {
    let mut marker = 0u8;
    let mut data = libc::iovec {
        iov_base: (&raw mut marker).cast(),
        iov_len: 1,
    };
    let mut control = [0usize; 4];
    // SAFETY: the msghdr points only into these live stack buffers. The
    // ancillary buffer is word-aligned. Take ownership of each received fd
    // before validating the count so a malformed message cannot leak one.
    unsafe {
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_iov = &mut data;
        msg.msg_iovlen = 1;
        msg.msg_control = control.as_mut_ptr().cast();
        msg.msg_controllen = size_of_val(&control);
        ensure!(
            libc::recvmsg(stream.as_raw_fd(), &mut msg, libc::MSG_CMSG_CLOEXEC) == 1,
            "No graphics descriptor was received."
        );
        let mut header = libc::CMSG_FIRSTHDR(&msg);
        let mut fds = Vec::new();
        while !header.is_null() {
            if (*header).cmsg_level == libc::SOL_SOCKET && (*header).cmsg_type == libc::SCM_RIGHTS {
                let bytes = (*header)
                    .cmsg_len
                    .saturating_sub(libc::CMSG_LEN(0) as usize);
                for n in 0..bytes / size_of::<i32>() {
                    let fd = libc::CMSG_DATA(header)
                        .cast::<i32>()
                        .add(n)
                        .read_unaligned();
                    fds.push(OwnedFd::from_raw_fd(fd));
                }
            }
            header = libc::CMSG_NXTHDR(&msg, header);
        }
        ensure!(
            marker == 1 && msg.msg_flags & libc::MSG_CTRUNC == 0 && fds.len() == 1,
            "Expected exactly one graphics descriptor."
        );
        Ok(fds.pop().unwrap())
    }
}

#[cfg(any(feature = "guest", test))]
fn transfer(nonce: &str, fd: OwnedFd, identity: [u8; 32]) -> Result<()> {
    let mut stream = UnixStream::connect_addr(&address(nonce)?)?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let mut marker = 1u8;
    let mut data = libc::iovec {
        iov_base: (&raw mut marker).cast(),
        iov_len: 1,
    };
    let mut control = [0usize; 4];
    // SAFETY: CMSG_SPACE for a single fd fits into four aligned words on
    // both supported 64-bit targets. sendmsg duplicates the fd on success.
    unsafe {
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_iov = &mut data;
        msg.msg_iovlen = 1;
        msg.msg_control = control.as_mut_ptr().cast();
        msg.msg_controllen = libc::CMSG_SPACE(size_of::<i32>() as u32) as usize;
        ensure!(
            msg.msg_controllen <= size_of_val(&control),
            "Descriptor too large."
        );
        let header = libc::CMSG_FIRSTHDR(&msg);
        ensure!(!header.is_null(), "Invalid descriptor header.");
        (*header).cmsg_level = libc::SOL_SOCKET;
        (*header).cmsg_type = libc::SCM_RIGHTS;
        (*header).cmsg_len = libc::CMSG_LEN(size_of::<i32>() as u32) as usize;
        libc::CMSG_DATA(header)
            .cast::<i32>()
            .write_unaligned(fd.as_raw_fd());
        ensure!(
            libc::sendmsg(stream.as_raw_fd(), &msg, libc::MSG_NOSIGNAL) == 1,
            "Could not send the editor image."
        );
    }
    stream.write_all(&identity)?;
    Ok(())
}

pub(super) struct Import {
    device: ash::Device,
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    family: u32,
    first: AtomicBool,
    // Retain the owning wgpu device until after the raw allocations are gone.
    _owner: wgpu::Device,
}
impl Drop for Import {
    fn drop(&mut self) {
        // SAFETY: the exchange is synchronous on this worker. No command
        // referencing this allocation survives its completed turn.
        unsafe {
            self.device.destroy_buffer(self.buffer, None);
            self.device.free_memory(self.memory, None);
        }
    }
}
type Export = (OwnedFd, u64, [u8; 32]);
impl Import {
    fn allocate(
        gpu: &Gpu,
        size: [u32; 2],
        incoming: Option<Export>,
    ) -> Result<(Self, Option<Export>)> {
        validate(size)?;
        // SAFETY: all handles originate from this live Vulkan device. The
        // pNext inputs are stack values kept alive until the relevant call.
        unsafe {
            let hal = gpu
                .device
                .as_hal::<Vulkan>()
                .context("Vulkan is required for editor surfaces.")?;
            let instance = hal.shared_instance().raw_instance();
            let physical = hal.raw_physical_device();
            let device = hal.raw_device();
            let extensions = hal.enabled_device_extensions();
            ensure!(
                extensions.contains(&external_memory_fd::NAME),
                "External GPU memory is unavailable."
            );
            let api = external_memory_fd::Device::new(instance, device);
            let mut id = vk::PhysicalDeviceIDProperties::default();
            instance.get_physical_device_properties2(
                physical,
                &mut vk::PhysicalDeviceProperties2::default().push_next(&mut id),
            );
            let mut identity = [0; 32];
            identity[..16].copy_from_slice(&id.device_uuid);
            identity[16..].copy_from_slice(&id.driver_uuid);
            if let Some((_, _, sender)) = &incoming {
                ensure!(
                    *sender == identity,
                    "Both panes need the same Vulkan GPU and driver."
                );
            }
            let mode = [Flags::DMA_BUF_EXT, Flags::OPAQUE_FD]
                .into_iter()
                .find(|&m| {
                    if incoming
                        .as_ref()
                        .is_some_and(|(_, key, _)| *key >> 32 != u64::from(m.as_raw()))
                        || (m == Flags::DMA_BUF_EXT
                            && !extensions.contains(&ash::ext::external_memory_dma_buf::NAME))
                    {
                        return false;
                    }
                    let query = vk::PhysicalDeviceExternalBufferInfo::default()
                        .usage(USAGE)
                        .handle_type(m);
                    let mut props = vk::ExternalBufferProperties::default();
                    instance.get_physical_device_external_buffer_properties(
                        physical, &query, &mut props,
                    );
                    props
                        .external_memory_properties
                        .external_memory_features
                        .contains(
                            vk::ExternalMemoryFeatureFlags::IMPORTABLE
                                | vk::ExternalMemoryFeatureFlags::EXPORTABLE,
                        )
                })
                .context("The Vulkan driver cannot share external GPU allocations.")?;
            let mut external = vk::ExternalMemoryBufferCreateInfo::default().handle_types(mode);
            let desc = vk::BufferCreateInfo::default()
                .size(u64::from(size[0]) * u64::from(size[1]) * 4)
                .usage(USAGE)
                .sharing_mode(vk::SharingMode::EXCLUSIVE)
                .push_next(&mut external);
            let buffer = device.create_buffer(&desc, None)?;
            let mut shared = Self {
                device: device.clone(),
                buffer,
                memory: vk::DeviceMemory::null(),
                family: hal.queue_family_index(),
                first: AtomicBool::new(true),
                _owner: gpu.device.clone(),
            };
            let requirements = device.get_buffer_memory_requirements(buffer);
            let mut mask = requirements.memory_type_bits;
            let properties = instance.get_physical_device_memory_properties(physical);
            let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().buffer(buffer);
            let info = vk::MemoryAllocateInfo::default()
                .allocation_size(requirements.size)
                .push_next(&mut dedicated);
            let export = if let Some((fd, key, _)) = incoming {
                let index = key as u32;
                if mode == Flags::DMA_BUF_EXT {
                    let mut types = vk::MemoryFdPropertiesKHR::default();
                    api.get_memory_fd_properties(mode, fd.as_raw_fd(), &mut types)?;
                    mask &= types.memory_type_bits;
                }
                ensure!(
                    index < properties.memory_type_count && mask & (1 << index) != 0,
                    "Incompatible memory type."
                );
                let mut import = vk::ImportMemoryFdInfoKHR::default()
                    .handle_type(mode)
                    .fd(fd.as_raw_fd());
                shared.memory = device
                    .allocate_memory(&info.memory_type_index(index).push_next(&mut import), None)?;
                // Vulkan takes ownership only on successful import.
                let _ = fd.into_raw_fd();
                None
            } else {
                let index = (0..properties.memory_type_count)
                    .filter(|i| mask & (1 << i) != 0)
                    .max_by_key(|&i| {
                        properties.memory_types[i as usize]
                            .property_flags
                            .contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
                    })
                    .context("No compatible Vulkan memory type.")?;
                let mut export = vk::ExportMemoryAllocateInfo::default().handle_types(mode);
                shared.memory = device
                    .allocate_memory(&info.memory_type_index(index).push_next(&mut export), None)?;
                let fd = api.get_memory_fd(
                    &vk::MemoryGetFdInfoKHR::default()
                        .memory(shared.memory)
                        .handle_type(mode),
                )?;
                let key = (u64::from(mode.as_raw()) << 32) | u64::from(index);
                Some((OwnedFd::from_raw_fd(fd), key, identity))
            };
            device.bind_buffer_memory(buffer, shared.memory, 0)?;
            Ok((shared, export))
        }
    }

    fn copy(&self, gpu: &Gpu, texture: &Texture, publish: bool) -> Result<()> {
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let first = self.first.swap(false, Ordering::AcqRel);
        if first && !publish {
            // Record an initialized attachment with wgpu before the first raw write.
            let view = texture.create_view(&Default::default());
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
        }
        encoder.transition_resources(
            std::iter::empty(),
            std::iter::once(TextureTransition {
                texture,
                selector: None,
                state: if publish {
                    TextureUses::COPY_SRC
                } else {
                    TextureUses::COPY_DST
                },
            }),
        );
        // wgpu 30 forbids mixing native commands and tracked commands on
        // one encoder. Submit both buffers together so no other queue user
        // can sample the image between its transition and the Vulkan copy.
        let transition = encoder.finish();
        let mut transfer = gpu.device.create_command_encoder(&Default::default());
        // SAFETY: wgpu records the image transition and retains the texture.
        // The external buffer is exclusively owned during this turn. All
        // recorded commands finish before returning its ownership to the peer.
        unsafe {
            let image = texture
                .as_hal::<Vulkan>()
                .context("Missing Vulkan image.")?
                .raw_handle();
            transfer.as_hal_mut::<Vulkan, _, _>(|raw| -> Result<()> {
                let cmd = raw.context("Missing Vulkan encoder.")?.raw_handle();
                let access = if publish {
                    vk::AccessFlags::TRANSFER_WRITE
                } else {
                    vk::AccessFlags::TRANSFER_READ
                };
                let barrier = vk::BufferMemoryBarrier::default()
                    .buffer(self.buffer)
                    .offset(0)
                    .size(vk::WHOLE_SIZE);
                if !publish || !first {
                    let acquire = barrier
                        .src_queue_family_index(vk::QUEUE_FAMILY_EXTERNAL)
                        .dst_queue_family_index(self.family)
                        .dst_access_mask(access);
                    self.device.cmd_pipeline_barrier(
                        cmd,
                        vk::PipelineStageFlags::TOP_OF_PIPE,
                        vk::PipelineStageFlags::TRANSFER,
                        vk::DependencyFlags::empty(),
                        &[],
                        &[acquire],
                        &[],
                    );
                }
                let region = vk::BufferImageCopy::default()
                    .image_subresource(
                        vk::ImageSubresourceLayers::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .layer_count(1),
                    )
                    .image_extent(vk::Extent3D {
                        width: texture.width(),
                        height: texture.height(),
                        depth: 1,
                    });
                if publish {
                    self.device.cmd_copy_image_to_buffer(
                        cmd,
                        image,
                        vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                        self.buffer,
                        &[region],
                    );
                } else {
                    self.device.cmd_copy_buffer_to_image(
                        cmd,
                        self.buffer,
                        image,
                        vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                        &[region],
                    );
                }
                let release = barrier
                    .src_queue_family_index(self.family)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_EXTERNAL)
                    .src_access_mask(access);
                self.device.cmd_pipeline_barrier(
                    cmd,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[release],
                    &[],
                );
                Ok(())
            })?;
        }
        gpu.wait(gpu.queue.submit([transition, transfer.finish()]))
    }
    pub fn copy_to(&self, gpu: &Gpu, local: &Texture) -> Result<()> {
        self.copy(gpu, local, false)
    }
}

#[cfg(any(feature = "guest", test))]
pub(super) struct Surface {
    pub texture: Texture,
    shared: Import,
}
#[cfg(any(feature = "guest", test))]
impl Surface {
    pub fn export(gpu: &Gpu, nonce: &str, size: [u32; 2]) -> Result<(Self, u64)> {
        let (shared, metadata) = Import::allocate(gpu, size, None)?;
        let (fd, key, id) = metadata.context("The driver did not export a descriptor.")?;
        transfer(nonce, fd, id)?;
        Ok((
            Self {
                texture: gpu.device.create_texture(&super::descriptor(size)),
                shared,
            },
            key,
        ))
    }
    pub fn publish(&self, gpu: &Gpu) -> Result<()> {
        self.shared.copy(gpu, &self.texture, true)
    }
}

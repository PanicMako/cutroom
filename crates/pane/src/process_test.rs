//! Exercise real kernel handle passing. Two instances of the test executable
//! have independent devices and queues, just like a host and an editor.
use super::*;
use std::{
    hash::{BuildHasher, RandomState},
    io::BufReader,
    net::{TcpListener, TcpStream},
    process::{self, Command},
    time::Instant,
};

const CHILD: &str = "CUTROOM_TEST_SURFACE_PEER";
const SIZES: [[u32; 2]; 3] = [[257, 133], [63, 126], [513, 97]];
const TIMEOUT: Duration = Duration::from_secs(30);

fn pixels([width, height]: [u32; 2], id: u64) -> Vec<u8> {
    (0..width * height)
        .flat_map(|n| [(n % width) as u8, (n / width) as u8, id as u8, 255])
        .collect()
}

fn channel(stream: TcpStream) -> Result<BufReader<TcpStream>> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    Ok(BufReader::new(stream))
}

fn editor(peer: &str) -> Result<()> {
    let (port, nonce) = peer.split_once('/').context("Missing test channel.")?;
    let mut socket = channel(TcpStream::connect(("127.0.0.1", port.parse::<u16>()?))?)?;
    send(socket.get_mut(), &nonce)?;
    let gpu = Gpu::offscreen()?;
    let mut id = 0;
    for size in SIZES {
        let (surface, handle) = native::Surface::export(&gpu, nonce, size)?;
        for n in 0..3 {
            id += 1;
            gpu.queue.write_texture(
                surface.texture.as_image_copy(),
                &pixels(size, id),
                wgpu::TexelCopyBufferLayout {
                    bytes_per_row: Some(size[0] * 4),
                    ..Default::default()
                },
                surface.texture.size(),
            );
            gpu.wait(gpu.queue.submit([]))?;
            surface.publish(&gpu)?;
            send(
                socket.get_mut(),
                &Picture {
                    id,
                    size,
                    handle: (n == 0).then_some(handle),
                },
            )?;
            ensure!(
                read::<u64>(&mut socket)? == id,
                "Out of order acknowledgment."
            );
        }
    }
    Ok(())
}

fn host(
    listener: TcpListener,
    nonce: &str,
    inbox: Inbox,
    child: &mut process::Child,
) -> Result<()> {
    listener.set_nonblocking(true)?;
    let start = Instant::now();
    let mut socket = loop {
        match listener.accept() {
            Ok((stream, _)) => break channel(stream)?,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                ensure!(
                    child.try_wait()?.is_none() && start.elapsed() < TIMEOUT,
                    "The surface test process did not connect."
                );
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(e) => return Err(e.into()),
        }
    };
    ensure!(read::<String>(&mut socket)? == nonce, "Unexpected peer.");
    let gpu = Gpu::offscreen()?;
    let mut importer = Importer::new(gpu.clone(), inbox, child.id());
    let mut retained = Vec::new();
    let mut id = 0;
    for size in SIZES {
        for n in 0..3 {
            id += 1;
            let frame: Picture = read(&mut socket)?;
            ensure!(frame.size == size && frame.id == id && frame.handle.is_some() == (n == 0));
            #[cfg(target_os = "linux")]
            if let Some(handle) = frame.handle {
                let kind = ash::vk::ExternalMemoryHandleTypeFlags::from_raw((handle >> 32) as u32);
                println!("Vulkan {kind:?} · {size:?}");
            }
            let local = importer.receive(frame)?;
            ensure!(
                readback(&gpu, &local)? == pixels(size, id),
                "Frame {id} differs."
            );
            ensure!(importer.receive(frame).is_err(), "Accepted replay.");
            ensure!(
                importer
                    .receive(Picture {
                        id: id + 1,
                        size: [size[0] + 1, size[1]],
                        handle: None
                    })
                    .is_err(),
                "Accepted a resize without a handle."
            );
            if n == 2 {
                retained.push((local, id, size));
            }
            send(socket.get_mut(), &id)?;
        }
    }
    ensure!(child.wait()?.success(), "Editor process failed.");
    drop(importer);
    for (texture, id, size) in retained {
        ensure!(
            readback(&gpu, &texture)? == pixels(size, id),
            "Lost frame {id} after editor exit."
        );
    }
    println!(
        "{BACKEND} · {id} frames · host {} · editor {}",
        process::id(),
        child.id()
    );
    Ok(())
}

#[test]
fn exchange_between_processes() -> Result<()> {
    if let Ok(peer) = std::env::var(CHILD) {
        return editor(&peer);
    }
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let nonce: String = (0..4)
        .map(|n| format!("{:016x}", RandomState::new().hash_one(n)))
        .collect();
    let inbox = Inbox::new(&nonce)?;
    let mut child = Command::new(std::env::current_exe()?)
        .args([
            "--exact",
            "process_test::exchange_between_processes",
            "--nocapture",
        ])
        .env(CHILD, format!("{}/{nonce}", listener.local_addr()?.port()))
        .spawn()?;
    let result = host(listener, &nonce, inbox, &mut child);
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

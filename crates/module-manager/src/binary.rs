//! Check the OS and CPU of each program independently of its filename and
//! signed catalog entry. Read only fixed-size headers, never load a library
//! or launch an editor on the signing host.
use crate::{Error, Result};
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
};

pub fn verify_executable(path: &Path, target: &str) -> Result<()> {
    let mut file = File::open(path)?;
    if matches_target(&mut file, target).unwrap_or(false) {
        Ok(())
    } else {
        Err(Error::Target)
    }
}

fn header<const N: usize>(file: &mut (impl Read + Seek), offset: u64) -> io::Result<[u8; N]> {
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = [0; N];
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn matches_target(file: &mut (impl Read + Seek), target: &str) -> io::Result<bool> {
    let (os, arm) = match target.split_once('-') {
        Some((os, "aarch64")) => (os, true),
        Some((os, "x86_64")) => (os, false),
        _ => return Ok(false),
    };
    let h = header::<32>(file, 0)?;
    match os {
        "linux" => {
            // ELF64, little endian, ET_EXEC or position-independent ET_DYN.
            let cpu: u16 = if arm { 183 } else { 62 };
            Ok(h.starts_with(b"\x7fELF\x02\x01\x01")
                && matches!(u16::from_le_bytes([h[16], h[17]]), 2 | 3)
                && h[18..20] == cpu.to_le_bytes())
        }
        "windows" if h.starts_with(b"MZ") => {
            let offset = u32::from_le_bytes(header(file, 0x3c)?);
            let pe = header::<26>(file, offset.into())?;
            let cpu: u16 = if arm { 0xaa64 } else { 0x8664 };
            let flags = u16::from_le_bytes([pe[22], pe[23]]);
            Ok(offset >= 64
                && pe.starts_with(b"PE\0\0")
                && pe[4..6] == cpu.to_le_bytes()
                && flags & 0x2002 == 2 // executable, not a DLL
                && pe[24..26] == 0x20bu16.to_le_bytes()) // PE32+
        }
        "macos" => {
            let cpu: u32 = if arm { 0x0100000c } else { 0x01000007 };
            let thin = |h: &[u8; 32]| {
                h.starts_with(b"\xcf\xfa\xed\xfe")
                    && h[4..8] == cpu.to_le_bytes()
                    && h[12..16] == 2u32.to_le_bytes() // MH_EXECUTE
            };
            // The released Mac CLIs are universal, while the locally built
            // desktops are thin. Verify the slice itself as well as the table.
            let stride = match &h[..4] {
                b"\xca\xfe\xba\xbe" => 20,
                b"\xca\xfe\xba\xbf" => 32,
                _ => return Ok(thin(&h)),
            };
            let count = u32::from_be_bytes(header(file, 4)?);
            if !(1..=32).contains(&count) {
                return Ok(false);
            }
            let len = file.seek(SeekFrom::End(0))?;
            for i in 0..u64::from(count) {
                let pos = 8 + i * stride;
                if u32::from_be_bytes(header(file, pos)?) != cpu {
                    continue;
                }
                let (offset, size) = if stride == 20 {
                    (
                        u64::from(u32::from_be_bytes(header(file, pos + 8)?)),
                        u64::from(u32::from_be_bytes(header(file, pos + 12)?)),
                    )
                } else {
                    (
                        u64::from_be_bytes(header(file, pos + 8)?),
                        u64::from_be_bytes(header(file, pos + 16)?),
                    )
                };
                return Ok(offset >= 8 + u64::from(count) * stride
                    && size >= 32
                    && offset.checked_add(size).is_some_and(|end| end <= len)
                    && thin(&header(file, offset)?));
            }
            Ok(false)
        }
        _ => Ok(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    #[test]
    fn native_program_matches_its_running_target_only() -> Result<()> {
        let path = std::env::current_exe()?;
        for target in crate::TARGETS {
            assert_eq!(
                verify_executable(&path, target).is_ok(),
                target == crate::platform(),
                "{target}"
            );
        }
        Ok(())
    }

    #[test]
    fn universal_executables_need_a_real_matching_slice_and_bounded_range() {
        let mut bytes = [0; 128];
        bytes[..8].copy_from_slice(b"\xca\xfe\xba\xbe\0\0\0\x01");
        bytes[8..12].copy_from_slice(&0x0100000cu32.to_be_bytes());
        bytes[16..20].copy_from_slice(&64u32.to_be_bytes());
        bytes[20..24].copy_from_slice(&64u32.to_be_bytes());
        bytes[64..68].copy_from_slice(b"\xcf\xfa\xed\xfe");
        bytes[68..72].copy_from_slice(&0x0100000cu32.to_le_bytes());
        bytes[76..80].copy_from_slice(&2u32.to_le_bytes());
        let valid =
            |data: &[u8]| matches_target(&mut Cursor::new(data), "macos-aarch64").unwrap_or(false);
        assert!(valid(&bytes));
        for i in 0..bytes.len() {
            assert!(!valid(&bytes[..i]));
        }
        bytes[68] = 7;
        assert!(!valid(&bytes));
        bytes[68] = 12;
        bytes[20..24].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(!valid(&bytes));
    }
}

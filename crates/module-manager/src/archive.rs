//! Bundles have a deliberately small, closed layout. The signed catalog carries
//! the archive digest. Its inner manifest contains the same release metadata
//! without any self-referential archive URLs or digests.
use crate::{Artifact, Error, Manifest, Result};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Component, Path},
};

const NOTICES: [&str; 4] = ["LICENSE-MIT", "LICENSE-APACHE", "ATTRIBUTION.md", "NOTICE"];
pub struct Inputs<'a> {
    pub cli: &'a Path,
    pub desktop: &'a Path,
    pub upstream: &'a Path,
}

fn item(
    out: &mut tar::Builder<impl Write>,
    name: &Path,
    data: impl Read,
    size: u64,
    mode: u32,
) -> io::Result<()> {
    let mut h = tar::Header::new_gnu();
    h.set_size(size);
    h.set_mode(mode);
    h.set_entry_type(tar::EntryType::Regular);
    h.set_cksum();
    out.append_data(&mut h, name, data)
}
fn add(out: &mut tar::Builder<impl Write>, name: &Path, path: &Path, mode: u32) -> io::Result<()> {
    let file = File::open(path)?;
    let len = file.metadata()?.len();
    item(out, name, file, len, mode)
}
fn notices(out: &mut tar::Builder<impl Write>, root: &Path, relative: &Path) -> io::Result<()> {
    let mut paths = fs::read_dir(root.join(relative))?.collect::<io::Result<Vec<_>>>()?;
    paths.sort_by_key(|e| e.file_name());
    for entry in paths {
        let path = relative.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            notices(out, root, &path)?;
        } else if entry.file_type()?.is_file() {
            add(out, &path, &entry.path(), 0o644)?;
        }
    }
    Ok(())
}
pub fn package(
    manifest: &Manifest,
    inputs: Inputs<'_>,
    dest: &Path,
    url: String,
) -> Result<Artifact> {
    manifest.validate()?;
    let folder = dest.parent().ok_or(Error::Storage)?;
    fs::create_dir_all(folder)?;
    let mut temp = tempfile::NamedTempFile::new_in(folder)?;
    let encoder = zstd::stream::Encoder::new(&mut temp, 3)?;
    let mut out = tar::Builder::new(encoder);
    let metadata = toml::to_string_pretty(&manifest.metadata()).map_err(|_| Error::Catalog)?;
    item(
        &mut out,
        Path::new("module.toml"),
        metadata.as_bytes(),
        metadata.len() as u64,
        0o644,
    )?;
    let paths = [
        "M5 4L20 12L5 20Z",
        "M3 13L11 4M3 20L20 3M12 20L20 12",
        "M3 4H21V20H3ZM3 16L9 10L14 15L17 12L21 16",
        "M4 10V14M8 6V18M12 3V21M16 7V17M20 10V14",
        "M3 20Q6 3 21 4M4 16L8 20L4 23Z",
        "M4 6H16V18H4ZM8 3H20V15",
    ];
    let path = paths[craft_adapter::APPS
        .iter()
        .position(|v| *v == manifest.id)
        .unwrap()];
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="{path}" stroke="#4ba48b" stroke-width="2" fill="none" stroke-linejoin="round" stroke-linecap="round"/></svg>"##
    );
    item(
        &mut out,
        Path::new(&manifest.icon),
        svg.as_bytes(),
        svg.len() as u64,
        0o644,
    )?;
    for name in NOTICES {
        add(
            &mut out,
            Path::new(name),
            &inputs.upstream.join(name),
            0o644,
        )?;
    }
    if inputs.upstream.join("licenses").is_dir() {
        notices(&mut out, inputs.upstream, Path::new("licenses"))?;
    }
    for (cli, file) in [(true, inputs.cli), (false, inputs.desktop)] {
        add(
            &mut out,
            &Path::new("bin").join(manifest.id.executable(cli)),
            file,
            0o755,
        )?;
    }
    out.into_inner()?.finish()?.as_file().sync_all()?;
    let mut sha = Sha256::new();
    let size = io::copy(&mut temp.reopen()?, &mut sha)?;
    temp.persist(dest).map_err(|_| Error::Storage)?;
    Ok(Artifact {
        url,
        size,
        sha256: hex::encode(sha.finalize()),
    })
}

/// Validate the byte length, SHA-256, archive layout and embedded manifest
/// before using an installer payload. The destination must be a fresh stage.
pub fn receive(
    input: impl Read,
    descriptor: &Artifact,
    stage: &Path,
    manifest: &Manifest,
) -> Result<()> {
    receive_with_progress(input, descriptor, stage, manifest, |_, _| true)
}

pub(crate) fn receive_with_progress(
    input: impl Read,
    descriptor: &Artifact,
    stage: &Path,
    manifest: &Manifest,
    progress: impl FnMut(u64, u64) -> bool,
) -> Result<()> {
    let mut file = tempfile::tempfile_in(stage)?;
    copy_verified(input, descriptor, &mut file, progress)?;
    use io::Seek;
    file.rewind()?;
    extract(file, stage, manifest).map_err(|_| Error::Archive)
}

pub(crate) fn copy_verified(
    mut input: impl Read,
    descriptor: &Artifact,
    mut file: impl Write,
    mut progress: impl FnMut(u64, u64) -> bool,
) -> Result<()> {
    if !progress(0, descriptor.size) {
        return Err(Error::Cancelled);
    }
    let mut sha = Sha256::new();
    let mut buf = [0u8; 65536];
    let mut size = 0;
    loop {
        let n = input.read(&mut buf).map_err(|_| Error::Integrity)?;
        if n == 0 {
            break;
        }
        size += n as u64;
        if size > descriptor.size {
            return Err(Error::Integrity);
        }
        sha.update(&buf[..n]);
        file.write_all(&buf[..n])?;
        if !progress(size, descriptor.size) {
            return Err(Error::Cancelled);
        }
    }
    if size != descriptor.size
        || !hex::encode(sha.finalize()).eq_ignore_ascii_case(&descriptor.sha256)
    {
        return Err(Error::Integrity);
    }
    Ok(())
}
fn safe(path: &Path) -> bool {
    path.components().all(|p| matches!(p, Component::Normal(_)))
        && path.to_str().is_some_and(|s| {
            !s.is_empty()
                && s.len() <= 300
                && !s.contains(['\\', ':', '\0'])
                && s.split('/').all(|p| !p.is_empty() && p != "." && p != "..")
        })
}
fn extract(file: File, stage: &Path, manifest: &Manifest) -> Result<()> {
    extract_for(file, stage, manifest, cfg!(windows))
}

/// Check a foreign worker's inner metadata, members and notices without
/// executing any files on the signing host. The caller also checks its digest.
pub fn verify_payload(file: File, manifest: &Manifest, target: &str) -> Result<()> {
    if !crate::TARGETS.contains(&target) {
        return Err(Error::Target);
    }
    let dir = tempfile::tempdir()?;
    let windows = target.starts_with("windows-");
    extract_for(file, dir.path(), manifest, windows)?;
    for cli in [true, false] {
        let binary = dir
            .path()
            .join("bin")
            .join(manifest.id.executable_for(cli, windows));
        crate::verify_executable(&binary, target)?;
    }
    Ok(())
}

fn extract_for(file: File, stage: &Path, manifest: &Manifest, windows: bool) -> Result<()> {
    let mut decoder = zstd::stream::Decoder::new(file)?;
    decoder.window_log_max(27)?;
    let mut tar = tar::Archive::new(decoder.take(8 * 1024 * 1024 * 1024u64));
    let bin =
        [true, false].map(|cli| Path::new("bin").join(manifest.id.executable_for(cli, windows)));
    let mut required = NOTICES
        .into_iter()
        .map(std::path::PathBuf::from)
        .chain(bin.iter().cloned())
        .collect::<HashSet<_>>();
    required.insert("module.toml".into());
    required.insert(manifest.icon.clone().into());
    let mut seen = HashSet::new();
    for entry in tar.entries()? {
        let mut entry = entry?;
        let path = entry.path()?.into_owned();
        if !safe(&path)
            || !entry.header().entry_type().is_file()
            || !seen.insert(path.clone())
            || seen.len() > 10000
            || (!required.remove(&path) && !path.starts_with("licenses"))
        {
            return Err(Error::Archive);
        }
        let executable = bin.contains(&path);
        let size = entry.size();
        if size
            > if executable {
                3 * 1024 * 1024 * 1024u64
            } else {
                16 * 1024 * 1024
            }
            || (size == 0 && !path.starts_with("licenses"))
        {
            return Err(Error::Archive);
        }
        let target = stage.join(&path);
        fs::create_dir_all(target.parent().ok_or(Error::Archive)?)?;
        let mut writer = File::create_new(&target)?;
        if io::copy(&mut entry, &mut writer)? != size {
            return Err(Error::Archive);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            writer.set_permissions(fs::Permissions::from_mode(if executable {
                0o755
            } else {
                0o644
            }))?;
        }
        writer.sync_data()?;
    }
    if !required.is_empty() {
        return Err(Error::Archive);
    }
    let inner: Manifest = toml::from_str(&fs::read_to_string(stage.join("module.toml"))?)
        .map_err(|_| Error::Archive)?;
    if inner != manifest.metadata() {
        return Err(Error::Archive);
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_relative_regular_package_members() {
        for path in [
            "../modules",
            "/bin/x",
            "licenses/a/../../x",
            "C:/bin",
            "icons\\x",
            "./foo",
            "licenses/./foo",
            "bin//x",
        ] {
            assert!(!safe(Path::new(path)), "{path}");
        }
        assert!(safe(Path::new("licenses/tool.txt")));
    }
    #[test]
    fn rejects_link_entries_before_writing() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("bad.tar.zst");
        let mut out = tar::Builder::new(zstd::stream::Encoder::new(File::create(&path)?, 1)?);
        let mut h = tar::Header::new_gnu();
        h.set_entry_type(tar::EntryType::Symlink);
        h.set_size(0);
        h.set_mode(0o644);
        out.append_link(&mut h, "module.toml", "../outside")?;
        out.into_inner()?.finish()?;
        assert_eq!(
            extract(
                File::open(path)?,
                dir.path(),
                &Manifest::pinned(crate::App::Sound, 1)
            ),
            Err(Error::Archive)
        );
        assert!(!dir.path().join("module.toml").is_symlink());
        Ok(())
    }
}

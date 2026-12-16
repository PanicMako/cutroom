//! Materialize installers from the same validated editor archives as the store.
use crate::{bundle, root, ui};
use anyhow::{Context, Result, ensure};
use craft_adapter::{APPS, App};
use image::imageops::FilterType;
use module_manager::{Manifest, Repository, platform};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
};

pub fn module(id: &str, output: &Path, bin: &Path) -> Result<Manifest> {
    let app = APPS
        .iter()
        .find(|app| app.id() == id)
        .context("Unknown editor")?;
    let mut m = bundle::manifest(
        *app,
        module_manager::pins().bundle_revision,
        output,
        bin,
        None,
    )?;
    // GitHub normalizes some punctuation in uploaded asset names.
    let asset = m.artifacts.get_mut(&platform()).unwrap();
    let filename = asset.url.replace('+', "_");
    fs::rename(output.join(&asset.url), output.join(&filename))?;
    asset.url = filename;
    project::save_json(&output.join(format!("{id}-{}.json", platform())), &m)?;
    Ok(m)
}

fn copy_folder(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let dst = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_folder(&entry.path(), &dst)?;
        } else {
            ensure!(
                entry.file_type()?.is_file(),
                "Only regular files can be packaged."
            );
            fs::copy(entry.path(), dst)?;
        }
    }
    Ok(())
}

fn icons(dir: &Path) -> Result<()> {
    let image = image::load_from_memory(ui_kit::APP_ICON)?;
    let set = dir.join("App.iconset");
    fs::create_dir_all(&set)?;
    for size in [16, 32, 128, 256, 512] {
        for (suffix, pixels) in [("", size), ("@2x", size * 2)] {
            image
                .resize_exact(pixels, pixels, FilterType::Lanczos3)
                .save(set.join(format!("icon_{size}x{size}{suffix}.png")))?;
        }
    }
    image
        .resize_exact(256, 256, FilterType::Lanczos3)
        .save(dir.join("App.ico"))?;
    Ok(())
}

fn copy_catalog(catalog: &Path, destination: &Path) -> Result<()> {
    let key = Repository::trusted_key();
    ensure!(
        fs::read_to_string(catalog.join("index.pub"))?.trim() == key.trim(),
        "The offline catalog and app must have the same trusted publisher."
    );
    let source = Repository::local(&catalog.join("index.json"), key)?.fetch()?;
    fs::create_dir_all(destination)?;
    for name in ["index.json", "index.json.minisig", "index.pub"] {
        fs::copy(catalog.join(name), destination.join(name))?;
    }
    for app in APPS {
        let m = source.select(
            app,
            None,
            &module_manager::pins().shell_api.parse()?,
            &platform(),
        )?;
        let file = &m.artifacts[&platform()];
        let filename = format!("{}-{}-{}.tar.zst", app.id(), m.version, platform());
        ensure!(
            file.url == filename
                && m.metadata()
                    == Manifest::pinned(app, module_manager::pins().bundle_revision).metadata(),
            "The offline store needs a local archive for the pinned {app:?} release."
        );
        let output = destination.join(&filename);
        let n = fs::copy(catalog.join(filename), &output)?;
        ensure!(
            n == file.size && media_brain::hash(&output)? == file.sha256,
            "The {app:?} archive failed the integrity check."
        );
    }
    Repository::local(&destination.join("index.json"), key)?.fetch()?;
    Ok(())
}

/// `dest` is a fresh work directory. The outer installer wrapper gives the
/// staged directory its final name after signing and verification.
pub fn stage(dest: &Path, catalog: Option<PathBuf>) -> Result<()> {
    fs::create_dir_all(dest)?;
    ensure!(
        fs::read_dir(dest)?.next().is_none(),
        "Choose an empty staging directory."
    );
    let dest = dest.canonicalize()?;
    let content = dest.join("payload");
    let bin = content.join(if cfg!(target_os = "macos") {
        "MacOS"
    } else {
        "bin"
    });
    let resources = content.join("Resources");
    fs::create_dir_all(&bin)?;
    fs::create_dir_all(&resources)?;
    icons(&dest)?;

    let suffix = std::env::consts::EXE_SUFFIX;
    let brand = &project::BRAND;
    ensure!(
        !brand.name.is_empty()
            && brand
                .name
                .chars()
                .all(|c| c.is_alphanumeric() || c == ' ' || c == '-'),
        "Check the display name before packaging."
    );
    fs::copy(
        ui::executable("shell"),
        bin.join(format!("{}{suffix}", brand.name)),
    )?;
    for name in [
        "cutroom-cli",
        "cutroom-brain",
        "cutroom-index",
        "cutroom-mcp",
        "cutroom-updater",
    ] {
        fs::copy(ui::executable(name), bin.join(format!("{name}{suffix}")))
            .with_context(|| format!("Build the release workspace to include {name}."))?;
    }
    let tools = root().join("dist/media-tools");
    for tool in ["ffmpeg", "ffprobe"] {
        let name = format!("{tool}{suffix}");
        fs::copy(tools.join("bin").join(&name), bin.join(&name))
            .context("Run scripts/build-media-tools.sh before packaging.")?;
    }
    copy_folder(
        &tools.join("sources"),
        &resources.join("licenses/media-tools"),
    )?;
    copy_folder(
        &root().join("fixtures/licenses"),
        &resources.join("licenses/demo"),
    )?;
    for (source, notice) in [
        ("fonts/OFL.txt", "Inter-OFL.txt"),
        ("fonts/Noto-OFL.txt", "Noto-OFL.txt"),
        ("icons/LICENSE", "Lucide-ISC.txt"),
        ("icons/LICENSE-Feather", "Feather-MIT.txt"),
    ] {
        fs::copy(
            root().join("assets").join(source),
            resources.join("licenses").join(notice),
        )?;
    }
    copy_folder(
        &root().join("fixtures/launch-demo"),
        &resources.join("launch-demo"),
    )?;
    fs::copy(
        root().join("branding.toml"),
        resources.join("branding.toml"),
    )?;
    fs::copy(root().join(&brand.icon), resources.join("mark.svg"))?;
    fs::copy(
        root().join("templates/launch-brief.json"),
        resources.join("launch-brief.json"),
    )?;

    if let Some(source) = catalog {
        copy_catalog(&source.canonicalize()?, &resources.join("catalog"))?;
    }
    for app in [App::Video, App::Motion] {
        let folder = dest.join("editors");
        let m = module(app.id(), &folder, &root().join("third_party/bin"))?;
        let asset = &m.artifacts[&platform()];
        let sub = resources.join("modules").join(app.id());
        fs::create_dir_all(&sub)?;
        module_manager::unpack(File::open(folder.join(&asset.url))?, asset, &sub, &m)?;
    }
    println!(
        "Staged {} for {} with Video, Motion and the demo shoot",
        brand.name,
        platform()
    );
    Ok(())
}

/// Local watcher rehearsal. Exercise the new native artifact and a temporary
/// publisher key without reading release credentials or the user's profile.
pub fn check_candidate(id: &str, assets: &Path, dest: &Path) -> Result<()> {
    use module_manager::{Action, Catalog, Manager, ModuleHome};
    let app = *APPS
        .iter()
        .find(|a| a.id() == id)
        .context("Unknown editor")?;
    let m: Manifest = serde_json::from_reader(File::open(
        assets.join(format!("{id}-{}.json", platform())),
    )?)?;
    ensure!(
        m.metadata() == Manifest::pinned(app, module_manager::pins().bundle_revision).metadata()
            && m.artifacts.len() == 1,
        "Unexpected build."
    );
    let file = &m
        .artifacts
        .get(&platform())
        .context("Missing host build.")?
        .url;
    ensure!(
        file == &format!(
            "{}-{}-{}.tar.zst",
            id,
            m.version.to_string().replace('+', "_"),
            platform()
        ),
        "Unexpected asset filename."
    );
    fs::create_dir_all(dest)?;
    ensure!(
        fs::read_dir(dest)?.next().is_none(),
        "Use an empty test directory."
    );
    let dest = dest.canonicalize()?;
    let base = dest.join("public");
    fs::create_dir(&base)?;
    fs::copy(assets.join(file), base.join(file))?;
    let keys = minisign::KeyPair::generate_unencrypted_keypair()?;
    let catalog = Catalog {
        schema: 1,
        revision: 2,
        modules: vec![m],
        shell: None,
    };
    for dir in [&dest, &base] {
        bundle::write_catalog(dir, &catalog, &keys)?;
    }
    let issuer = Repository::local(&base.join("index.json"), &keys.pk.to_base64())?;
    let profile = tempfile::tempdir()?;
    let manager = Manager::new(ModuleHome::isolated(profile.path()), Some(issuer));
    let installed = manager.apply(app, Action::Install)?;
    ensure!(
        installed.enabled && installed.version.as_ref() == Some(&catalog.modules[0].version),
        "The candidate did not pass its installation health check."
    );
    println!(
        "{app:?} · verified the signed test catalog, installed the new build and checked its command catalog."
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_package_uses_the_brand_artwork() -> Result<()> {
        let folder = tempfile::tempdir()?;
        icons(folder.path())?;
        assert_eq!(
            image::image_dimensions(folder.path().join("App.ico"))?,
            (256, 256)
        );
        let artwork = image::open(folder.path().join("App.iconset/icon_512x512@2x.png"))?;
        assert_eq!(artwork.width(), 1024);
        assert_eq!(artwork.to_rgba8().get_pixel(0, 0)[3], 0);
        assert_eq!(artwork.to_rgba8().get_pixel(512, 512)[3], 255);
        Ok(())
    }
}

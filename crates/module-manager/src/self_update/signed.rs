//! Windows Installer may discard embedded cabinets from its local cache.
//! Preserve both original publisher-signed MSI files for a complete recovery.
use super::*;
use minisign_verify::{PublicKey, Signature};
use url::Url;

pub(super) fn name(version: &Version, target: &str) -> String {
    format!(
        "{}-{version}-{target}.msi",
        project::BRAND.name.replace(' ', "-")
    )
}

/// Only derive a release URL from the signed GitHub release convention.
/// A different publisher must provide its own compatible manual installer.
pub(super) fn release_url(offer: &Installer, version: &Version, target: &str) -> Result<Url> {
    let url = Url::parse(&offer.artifact.url).map_err(|_| Error::UnsafeUpdate)?;
    let components: Vec<_> = url.path_segments().ok_or(Error::UnsafeUpdate)?.collect();
    if url.scheme() != "https"
        || url.host_str() != Some("github.com")
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || components.len() != 6
        || components[2..4] != ["releases", "download"]
        || components[4] != format!("shell-v{}", offer.version)
        || components[5] != name(&offer.version, target)
        || components[..2].iter().any(|s| {
            s.is_empty()
                || !s
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        })
    {
        return Err(Error::UnsafeUpdate);
    }
    url.join(&format!("../shell-v{version}/{}", name(version, target)))
        .map_err(|_| Error::UnsafeUpdate)
}

pub(super) fn verify(file: &Path, signature: &Path, public: &str, expected: &str) -> Result<()> {
    let key = public.trim();
    let key = PublicKey::from_base64(key.lines().nth(1).unwrap_or(key).trim())
        .map_err(|_| Error::Signature)?;
    if !file.symlink_metadata()?.is_file()
        || !signature.symlink_metadata()?.is_file()
        || signature.metadata()?.len() > 65536
        || file.metadata()?.len() > 2 * 1024 * 1024 * 1024u64
    {
        return Err(Error::UnsafeUpdate);
    }
    let sig = Signature::from_file(signature).map_err(|_| Error::Signature)?;
    if sig.trusted_comment() != format!("file:{expected}") {
        return Err(Error::Signature);
    }
    let mut verifier = key.verify_stream(&sig).map_err(|_| Error::Signature)?;
    let mut input = File::open(file)?;
    let mut buffer = [0u8; 65536];
    loop {
        let n = input.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        verifier.update(&buffer[..n]);
    }
    verifier.finalize().map_err(|_| Error::Signature)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn windows_rollback_binds_the_release_version_and_cpu_to_the_uploaded_signature()
    -> anyhow::Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path().canonicalize()?;
        let image = dir.join("installer.msi");
        let sigfile = dir.join("installer.minisig");
        fs::write(&image, b"local installer")?;
        let version = Version::new(5, 2, 1);
        let (mut manager, _) = super::super::tests::fixture(&dir, &image, &version)?;
        let target = "windows-x86_64";
        manager.target = target.into();
        let mut offer = manager.check_updates()?.installers.remove(0);
        let old = Version::new(4, 2, 1);
        let file = name(&version, target);
        assert_eq!(release_url(&offer, &old, target), Err(Error::UnsafeUpdate));
        offer.artifact.url =
            format!("https://github.com/owner/suite/releases/download/shell-v{version}/{file}");
        assert_eq!(
            release_url(&offer, &old, target)?.as_str(),
            format!(
                "https://github.com/owner/suite/releases/download/shell-v{old}/{}",
                name(&old, target)
            )
        );
        assert_eq!(
            release_url(&offer, &old, "windows-aarch64"),
            Err(Error::UnsafeUpdate)
        );
        let keys = minisign::KeyPair::generate_unencrypted_keypair()?;
        let key = keys.pk.to_base64();
        let sig = minisign::sign(
            Some(&keys.pk),
            &keys.sk,
            File::open(&image)?,
            Some(&format!("file:{file}")),
            None,
        )?;
        fs::write(&sigfile, sig.to_bytes())?;
        verify(&image, &sigfile, &key, &file)?;
        assert_eq!(
            verify(&image, &sigfile, &key, &name(&old, target)),
            Err(Error::Signature)
        );
        fs::write(&image, b"modified after signing")?;
        assert_eq!(verify(&image, &sigfile, &key, &file), Err(Error::Signature));
        Ok(())
    }
}

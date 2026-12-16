//! Managed color looks. The editor gets a project-local, validated 3D LUT.
use anyhow::{Context, Result, ensure};
use planner::{BrandKit, Grade};
use project::Project;
use std::{
    fmt::Write,
    fs,
    path::{Path, PathBuf},
};

fn validate(bytes: &[u8]) -> Result<()> {
    ensure!(
        bytes.len() <= 24 * 1024 * 1024,
        "Choose a 3D color table smaller than 24 MB."
    );
    let mut side = None;
    let mut count = 0;
    for line in std::str::from_utf8(bytes)?.lines() {
        let s = line.split('#').next().unwrap_or_default().trim();
        if s.is_empty() || s.starts_with("TITLE ") {
            continue;
        }
        if let Some(n) = s.strip_prefix("LUT_3D_SIZE ") {
            let n = n.trim().parse::<usize>()?;
            ensure!(
                side.is_none() && (2..=65).contains(&n),
                "Choose a 2–65 point 3D LUT."
            );
            side = Some(n);
            continue;
        }
        let domain = s.starts_with("DOMAIN_MIN ") || s.starts_with("DOMAIN_MAX ");
        let values = s
            .split_whitespace()
            .skip(usize::from(domain))
            .map(|v| v.parse::<f64>())
            .collect::<Result<Vec<_>, _>>()?;
        ensure!(
            values.len() == 3 && values.iter().all(|&v| (-16.0..=16.).contains(&v)),
            "Check the color values in the LUT."
        );
        if !domain {
            count += 1;
        }
    }
    ensure!(
        side.is_some_and(|n| count == n.pow(3)),
        "The color table is incomplete. Export it again as a .cube file."
    );
    Ok(())
}
pub fn import_lut(project: &Project, source: &Path, library: &Path) -> Result<String> {
    ensure!(
        media_brain::can_import(source)
            && source.is_file()
            && source.metadata()?.len() <= 24 * 1024 * 1024,
        "Choose a .cube file smaller than 24 MB."
    );
    let data = fs::read(source)?;
    validate(&data)?;
    let key = media_brain::hash(source)?;
    let folder = library.join("luts");
    fs::create_dir_all(&folder)?;
    project::atomic_write(&folder.join(format!("{key}.cube")), &data)?;
    attach_lut(project, &key, library)?;
    Ok(key)
}
pub fn attach_lut(project: &Project, key: &str, library: &Path) -> Result<()> {
    ensure!(
        key.len() == 64 && key.bytes().all(|v| v.is_ascii_hexdigit()),
        "Choose a saved look."
    );
    let folder = project.scoped(Path::new("craft/grade"))?;
    fs::create_dir_all(&folder)?;
    let name = format!("{key}.cube");
    let stored = library.join("luts").join(&name);
    let path = project.scoped(&Path::new("craft/grade").join(&name))?;
    if path.is_file() && media_brain::hash(&path)? == key {
        return Ok(());
    }
    ensure!(
        media_brain::hash(&stored)? == key,
        "The saved look changed. Import this LUT again."
    );
    let bytes = fs::read(stored)?;
    validate(&bytes)?;
    project::atomic_write(&path, &bytes)
}
fn make(grade: Grade) -> String {
    let mut lut = String::from("LUT_3D_SIZE 17\n");
    let (gain, contrast) = match grade {
        Grade::Warm => ([1.045, 1.008, 0.925], 1.02),
        Grade::Cool => ([0.93, 0.99, 1.05], 1.015),
        Grade::Contrast => ([1., 1., 1.], 1.15),
        _ => ([1., 1., 1.], 1.),
    };
    for b in 0..17 {
        for g in 0..17 {
            for r in 0..17 {
                let mut rgb = [0.; 3];
                for (i, v) in [r, g, b].into_iter().enumerate() {
                    rgb[i] = (((v as f64 / 16. - 0.5) * contrast + 0.5) * gain[i]).clamp(0., 1.);
                }
                writeln!(lut, "{:.6} {:.6} {:.6}", rgb[0], rgb[1], rgb[2]).unwrap();
            }
        }
    }
    lut
}
pub fn for_kit(project: &Project, kit: &BrandKit) -> Result<Option<PathBuf>> {
    kit.validate()?;
    if kit.grade == Grade::Original {
        return Ok(None);
    }
    let folder = project.scoped(Path::new("craft/grade"))?;
    fs::create_dir_all(&folder)?;
    if kit.grade == Grade::Imported {
        let key = kit.lut.as_ref().context("Choose a grade.")?;
        let path = project.scoped(&Path::new("craft/grade").join(format!("{key}.cube")))?;
        ensure!(
            media_brain::hash(&path)? == *key,
            "This LUT changed. Import the color look again."
        );
        validate(&fs::read(&path)?)?;
        return Ok(Some(path));
    }
    let path = folder.join(format!("{:?}.cube", kit.grade));
    let cube = make(kit.grade);
    if fs::read(&path).ok().as_deref() != Some(cube.as_bytes()) {
        project::atomic_write(&path, cube.as_bytes())?;
    }
    Ok(Some(path))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn color_tables_require_complete_finite_grids() -> Result<()> {
        for grade in [Grade::Warm, Grade::Cool, Grade::Contrast] {
            validate(make(grade).as_bytes())?;
        }
        assert!(validate(b"LUT_3D_SIZE 17\n0 0 0").is_err());
        assert!(validate(b"LUT_3D_SIZE 2\nNaN 0 0").is_err());
        let tmp = tempfile::tempdir()?;
        let p = Project::create(tmp.path().join("one"), Default::default())?;
        let p2 = Project::create(tmp.path().join("two"), Default::default())?;
        let file = tmp.path().join("look.cube");
        fs::write(&file, make(Grade::Cool))?;
        let hash = import_lut(&p, &file, tmp.path())?;
        attach_lut(&p2, &hash, tmp.path())?;
        let kit = BrandKit {
            grade: Grade::Imported,
            lut: Some(hash),
            ..Default::default()
        };
        let path = for_kit(&p2, &kit)?.unwrap();
        assert_eq!(fs::read(&path)?, fs::read(file)?);
        fs::write(path, "changed")?;
        assert!(for_kit(&p2, &kit).is_err());
        assert!(attach_lut(&p2, "../", tmp.path()).is_err());
        Ok(())
    }
}

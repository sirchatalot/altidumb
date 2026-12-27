//! Writes files without ever leaving a half-written one, and keeps what they replace.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// How many earlier versions of a file are kept.
const VERSIONS: usize = 20;

/// Replaces a file. Its previous version goes to a `History` folder beside it, as in Altium.
pub fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let folder = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    // Written next to the file, because moving it into place only works on the same disk.
    let mut temporary = folder.join(name);
    temporary.as_mut_os_string().push(".saving");
    let written = write_and_check(&temporary, bytes).and_then(|()| {
        if path.exists() {
            fs::set_permissions(&temporary, fs::metadata(path)?.permissions())?;
            keep(path, folder)?;
        }
        fs::rename(&temporary, path)
    });
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

fn write_and_check(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = File::create(path)?;
    file.write_all(bytes)?;
    // Onto the disk itself, so that a crash right after can't lose it.
    file.sync_all()?;
    if fs::read(path)? != bytes {
        return Err(io::Error::other(
            "the file on the disk differs from what was written",
        ));
    }
    Ok(())
}

/// Copies the current version to `History/<name>.~(<number>).<extension>`.
fn keep(path: &Path, folder: &Path) -> io::Result<()> {
    let history = folder.join("History");
    fs::create_dir_all(&history)?;
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    let (start, end) = (format!("{stem}.~("), format!(").{extension}"));
    let mut versions: Vec<(u32, PathBuf)> = fs::read_dir(&history)?
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let name = entry.file_name().into_string().ok()?;
            Some((
                name.strip_prefix(&start)?
                    .strip_suffix(&end)?
                    .parse()
                    .ok()?,
                entry.path(),
            ))
        })
        .collect();
    versions.sort();
    let next = versions.last().map_or(1, |(number, _)| number + 1);
    fs::copy(path, history.join(format!("{start}{next}{end}")))?;
    let extra = (versions.len() + 1).saturating_sub(VERSIONS);
    for (_, old) in versions.into_iter().take(extra) {
        fs::remove_file(old)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_earlier_versions() {
        let folder = std::env::temp_dir().join(format!("altidumb-save-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("My.Parts.SchLib");
        for version in 0..25u8 {
            replace(&file, &[version]).unwrap();
        }
        assert_eq!(fs::read(&file).unwrap(), [24]);
        let history = folder.join("History");
        assert_eq!(fs::read_dir(&history).unwrap().count(), VERSIONS);
        assert_eq!(
            fs::read(history.join("My.Parts.~(24).SchLib")).unwrap(),
            [23]
        );
        assert_eq!(
            fs::read_dir(&folder).unwrap().count(),
            2,
            "nothing else is left behind"
        );
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_failed_save_leaves_the_file_alone() {
        let missing = Path::new("/no/such/folder/A.SchLib");
        assert!(replace(missing, b"x").is_err());
    }
}

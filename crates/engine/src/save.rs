//! Writes files without ever leaving a half-written one, and keeps what they replace.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// How many earlier versions of a file are kept.
const VERSIONS: usize = 20;

/// Replaces a file. Its previous version goes to a `History` folder beside it, as in Altium.
pub fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    put(path, bytes, true)
}

/// Replaces a file that is made again each time, so nothing is kept of it. If a link is in its place, the link is replaced,
/// not what it leads to.
pub fn replace_output(path: &Path, bytes: &[u8]) -> io::Result<()> {
    put(path, bytes, false)
}

fn put(path: &Path, bytes: &[u8], is_kept: bool) -> io::Result<()> {
    let folder = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    // Written next to the file, because moving it into place only works on the same disk.
    let mut temporary = folder.join(name);
    temporary.as_mut_os_string().push(".saving");
    // One can be left from a crash. Somebody could also have put a link there that leads to another file, so it goes first.
    if fs::symlink_metadata(&temporary).is_ok() {
        fs::remove_file(&temporary)?;
    }
    let written = write_and_check(&temporary, bytes).and_then(|()| {
        if path.exists() {
            fs::set_permissions(&temporary, fs::metadata(path)?.permissions())?;
            if is_kept {
                keep(path, folder)?;
            }
        }
        fs::rename(&temporary, path)
    });
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

fn write_and_check(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = File::create_new(path)?;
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
    // A project that comes from others can have a link here, and old versions would be removed where it leads.
    if fs::symlink_metadata(&history).is_ok_and(|m| m.is_symlink()) {
        return Err(io::Error::other(
            "the History folder is a link to another place, so the previous version can't be kept there",
        ));
    }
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
    let last = versions.last().map_or(0, |(number, _)| *number);
    let next = last.checked_add(1).ok_or(io::ErrorKind::InvalidData)?;
    let mut copy = File::create_new(history.join(format!("{start}{next}{end}")))?;
    io::copy(&mut File::open(path)?, &mut copy)?;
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

    /// A project from others can have links in it. Nothing outside of it may change (#75).
    #[cfg(unix)]
    #[test]
    fn links_lead_nowhere() {
        use std::os::unix::fs::symlink;
        let folder = std::env::temp_dir().join(format!("altidumb-links-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let (own, other) = (folder.join("own"), folder.join("other"));
        fs::create_dir_all(&own).unwrap();
        fs::create_dir_all(&other).unwrap();
        let outside = other.join("outside");
        fs::write(&outside, "mine").unwrap();

        let file = own.join("a.SchDoc");
        symlink(&outside, own.join("a.SchDoc.saving")).unwrap();
        replace(&file, b"1").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"1");
        assert!(!fs::symlink_metadata(&file).unwrap().is_symlink());

        symlink(&other, own.join("History")).unwrap();
        assert!(replace(&file, b"2").is_err());
        assert_eq!(fs::read(&file).unwrap(), b"1");

        let output = own.join("a.PDF");
        symlink(&outside, &output).unwrap();
        replace_output(&output, b"3").unwrap();
        assert_eq!(fs::read(&output).unwrap(), b"3");

        assert_eq!(fs::read(&outside).unwrap(), b"mine");
        assert_eq!(fs::read_dir(&other).unwrap().count(), 1);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_failed_save_leaves_the_file_alone() {
        let missing = Path::new("/no/such/folder/A.SchLib");
        assert!(replace(missing, b"x").is_err());
    }
}

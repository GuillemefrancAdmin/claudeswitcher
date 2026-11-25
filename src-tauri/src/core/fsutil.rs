//! Safe file handling: tolerant reads, timestamped backups and atomic writes
//! (design D5).

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Number of backups kept per file.
pub const DEFAULT_KEEP: usize = 20;

/// Read a UTF-8 file, returning `None` when it does not exist. A leading BOM
/// is stripped because some editors write one.
pub fn read_optional(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(s) => Ok(Some(s.strip_prefix('\u{feff}').map(str::to_owned).unwrap_or(s))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Write `contents` to `path` atomically: write a sibling temp file, flush it
/// to disk, then rename over the target. On Windows `fs::rename` uses
/// `MoveFileExW` with `MOVEFILE_REPLACE_EXISTING`, so readers see either the
/// old or the new file, never a partial one.
pub fn atomic_write(path: &Path, contents: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = temp_path(path);
    let result = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(contents.as_bytes())?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if result.is_err() && tmp.is_file() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Sibling temp file used by [`atomic_write`].
pub fn temp_path(path: &Path) -> PathBuf {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    path.with_file_name(format!("{name}.claudeswitcher.tmp"))
}

/// Creates backups and performs atomic writes for target files.
#[derive(Debug, Clone)]
pub struct SafeWriter {
    backups_dir: PathBuf,
    keep: usize,
}

impl SafeWriter {
    pub fn new(backups_dir: PathBuf) -> Self {
        Self { backups_dir, keep: DEFAULT_KEEP }
    }

    pub fn with_keep(backups_dir: PathBuf, keep: usize) -> Self {
        Self { backups_dir, keep }
    }

    pub fn backups_dir(&self) -> &Path {
        &self.backups_dir
    }

    /// Back up `path` (if it exists) under `backups/<target_key>/`, then write
    /// `contents` atomically. The write is not attempted if the backup fails.
    pub fn write(&self, target_key: &str, path: &Path, contents: &str) -> io::Result<Option<PathBuf>> {
        let backup = self.backup(target_key, path)?;
        atomic_write(path, contents)?;
        Ok(backup)
    }

    /// Copy `path` to `backups/<target_key>/<file>.<timestamp>.bak` and prune
    /// older backups of the same file. Returns `None` if `path` does not exist.
    pub fn backup(&self, target_key: &str, path: &Path) -> io::Result<Option<PathBuf>> {
        if !path.is_file() {
            return Ok(None);
        }
        let dir = self.backups_dir.join(sanitize(target_key));
        fs::create_dir_all(&dir)?;
        let file_name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S%.3f").to_string().replace('.', "-");
        let mut dest = dir.join(format!("{file_name}.{stamp}.bak"));
        let mut n = 1;
        while dest.exists() {
            dest = dir.join(format!("{file_name}.{stamp}-{n}.bak"));
            n += 1;
        }
        fs::copy(path, &dest)?;
        self.prune(&dir, &file_name)?;
        Ok(Some(dest))
    }

    fn prune(&self, dir: &Path, file_name: &str) -> io::Result<()> {
        let prefix = format!("{file_name}.");
        let mut backups: Vec<PathBuf> = fs::read_dir(dir)?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .map(|n| {
                        let n = n.to_string_lossy();
                        n.starts_with(&prefix) && n.ends_with(".bak")
                    })
                    .unwrap_or(false)
            })
            .collect();
        // Timestamps are zero-padded, so lexical order is chronological.
        backups.sort();
        if backups.len() > self.keep {
            for old in &backups[..backups.len() - self.keep] {
                fs::remove_file(old)?;
            }
        }
        Ok(())
    }
}

/// Make a target key safe to use as a folder name.
fn sanitize(key: &str) -> String {
    key.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(dir: &Path) -> Vec<PathBuf> {
        let mut v: Vec<_> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
        v.sort();
        v
    }

    #[test]
    fn read_optional_missing_and_bom() {
        let t = tempfile::tempdir().unwrap();
        assert_eq!(read_optional(&t.path().join("nope.json")).unwrap(), None);
        let p = t.path().join("bom.json");
        fs::write(&p, "\u{feff}{}").unwrap();
        assert_eq!(read_optional(&p).unwrap().as_deref(), Some("{}"));
    }

    #[test]
    fn backup_created_before_write() {
        let t = tempfile::tempdir().unwrap();
        let target = t.path().join("settings.json");
        fs::write(&target, "old").unwrap();
        let w = SafeWriter::new(t.path().join("backups"));

        let backup = w.write("claude-code", &target, "new").unwrap().expect("backup path");

        assert_eq!(fs::read_to_string(&target).unwrap(), "new");
        assert_eq!(fs::read_to_string(&backup).unwrap(), "old");
        assert!(backup.starts_with(t.path().join("backups").join("claude-code")));
        let name = backup.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with("settings.json.") && name.ends_with(".bak"), "{name}");
    }

    #[test]
    fn missing_file_written_without_backup() {
        let t = tempfile::tempdir().unwrap();
        let target = t.path().join("sub").join("settings.json");
        let w = SafeWriter::new(t.path().join("backups"));
        assert_eq!(w.write("x", &target, "{}").unwrap(), None);
        assert_eq!(fs::read_to_string(&target).unwrap(), "{}");
    }

    #[test]
    fn original_intact_when_write_fails() {
        let t = tempfile::tempdir().unwrap();
        let target = t.path().join("settings.json");
        fs::write(&target, "original").unwrap();
        // Block the temp file location with a directory so the write fails.
        fs::create_dir(temp_path(&target)).unwrap();
        let w = SafeWriter::new(t.path().join("backups"));

        assert!(w.write("x", &target, "new").is_err());
        assert_eq!(fs::read_to_string(&target).unwrap(), "original");
    }

    #[test]
    fn pruning_keeps_newest() {
        let t = tempfile::tempdir().unwrap();
        let target = t.path().join("settings.json");
        let w = SafeWriter::with_keep(t.path().join("backups"), 20);
        for i in 0..25 {
            fs::write(&target, format!("v{i}")).unwrap();
            w.backup("k", &target).unwrap();
        }
        let files = list(&t.path().join("backups").join("k"));
        assert_eq!(files.len(), 20);
        // The newest backup holds the last content written.
        assert_eq!(fs::read_to_string(files.last().unwrap()).unwrap(), "v24");
        // The oldest five (v0..v4) were pruned.
        assert_eq!(fs::read_to_string(&files[0]).unwrap(), "v5");
    }

    #[test]
    fn pruning_is_per_file() {
        let t = tempfile::tempdir().unwrap();
        let a = t.path().join("a.json");
        let b = t.path().join("b.json");
        fs::write(&a, "a").unwrap();
        fs::write(&b, "b").unwrap();
        let w = SafeWriter::with_keep(t.path().join("backups"), 2);
        for _ in 0..3 {
            w.backup("k", &a).unwrap();
        }
        w.backup("k", &b).unwrap();
        let files = list(&t.path().join("backups").join("k"));
        let count = |p: &str| files.iter().filter(|f| f.file_name().unwrap().to_string_lossy().starts_with(p)).count();
        assert_eq!(count("a.json."), 2);
        assert_eq!(count("b.json."), 1);
    }
}

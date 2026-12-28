//! The host filesystem seam (ADR 0015, ST1/ST2).
//!
//! The compile entry points never read files: every import, case, machine
//! file and vocabulary snapshot arrives as text through the input bundles.
//! *Gathering* that text is the host's job, and the gatherers in
//! [`crate::workspace_imports`] and the language server do it through this
//! trait rather than through `std::fs` directly. A native host passes
//! [`DiskFs`]; a host without a disk (the browser worker, a test) passes a
//! [`MemoryFs`] it has filled itself.
//!
//! [`DiskFs`] exists only with the default `fs` feature. Building the driver
//! with `default-features = false` (the `wasm32-unknown-unknown` build)
//! therefore leaves no code path that can reach the disk.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Component, Path, PathBuf};

/// Read-only access to a host's files.
///
/// Every method mirrors the `std::fs` / `std::path::Path` call of the same
/// name, including its error values, so a gatherer's diagnostics read the
/// same whichever implementation backs it.
pub trait HostFs: Send + Sync + std::fmt::Debug {
    /// The file's bytes (`std::fs::read`).
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;

    /// The file's text (`std::fs::read_to_string`): a file that is not
    /// UTF-8 is an [`io::ErrorKind::InvalidData`] error.
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        String::from_utf8(self.read(path)?).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "stream did not contain valid UTF-8",
            )
        })
    }

    /// The full paths of the directory's entries, files and directories
    /// alike, in no particular order (`std::fs::read_dir`).
    fn read_dir(&self, path: &Path) -> io::Result<Vec<PathBuf>>;

    /// `true` when `path` names a file (`Path::is_file`).
    fn is_file(&self, path: &Path) -> bool;

    /// `true` when `path` names a directory (`Path::is_dir`).
    fn is_dir(&self, path: &Path) -> bool;

    /// The absolute, normalized form of an existing path
    /// (`std::fs::canonicalize`).
    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf>;
}

/// The real filesystem: each method is the `std` call it is named after.
#[cfg(feature = "fs")]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DiskFs;

#[cfg(feature = "fs")]
impl HostFs for DiskFs {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        std::fs::read(path)
    }

    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        std::fs::read_to_string(path)
    }

    fn read_dir(&self, path: &Path) -> io::Result<Vec<PathBuf>> {
        Ok(std::fs::read_dir(path)?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .collect())
    }

    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        std::fs::canonicalize(path)
    }
}

/// An in-memory file tree: the files a host put in it, and the directories
/// their paths imply.
///
/// Paths are normalized lexically (`.` dropped, `..` popped) on the way in
/// and on every lookup, so `/app/./x/../support.mox` and
/// `/app/support.mox` name the same file. [`HostFs::canonicalize`] is that
/// normalization, and succeeds only for a path that exists. There are no
/// symlinks and no working directory: a relative path is looked up as
/// written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemoryFs {
    files: BTreeMap<PathBuf, Vec<u8>>,
}

impl MemoryFs {
    /// An empty tree.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds or replaces one file.
    pub fn insert(&mut self, path: impl AsRef<Path>, contents: impl Into<Vec<u8>>) {
        self.files.insert(normalize(path.as_ref()), contents.into());
    }

    /// Adds or replaces one file, builder style.
    #[must_use]
    pub fn with(mut self, path: impl AsRef<Path>, contents: impl Into<Vec<u8>>) -> Self {
        self.insert(path, contents);
        self
    }

    /// Removes one file; `true` when it existed.
    pub fn remove(&mut self, path: impl AsRef<Path>) -> bool {
        self.files.remove(&normalize(path.as_ref())).is_some()
    }

    /// Every file path in the tree, sorted.
    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        self.files.keys().map(PathBuf::as_path)
    }
}

impl HostFs for MemoryFs {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.files
            .get(&normalize(path))
            .cloned()
            .ok_or_else(not_found)
    }

    fn read_dir(&self, path: &Path) -> io::Result<Vec<PathBuf>> {
        let dir = normalize(path);
        let mut children = BTreeSet::new();
        for file in self.files.keys() {
            let Ok(rest) = file.strip_prefix(&dir) else {
                continue;
            };
            if let Some(first) = rest.components().next() {
                children.insert(dir.join(first.as_os_str()));
            }
        }
        if children.is_empty() {
            return Err(not_found());
        }
        Ok(children.into_iter().collect())
    }

    fn is_file(&self, path: &Path) -> bool {
        self.files.contains_key(&normalize(path))
    }

    fn is_dir(&self, path: &Path) -> bool {
        let dir = normalize(path);
        self.files
            .keys()
            .any(|file| file != &dir && file.starts_with(&dir))
    }

    fn canonicalize(&self, path: &Path) -> io::Result<PathBuf> {
        let normalized = normalize(path);
        if self.is_file(&normalized) || self.is_dir(&normalized) {
            Ok(normalized)
        } else {
            Err(not_found())
        }
    }
}

/// The `NotFound` error `std::fs` reports for a missing path.
fn not_found() -> io::Error {
    io::Error::from(io::ErrorKind::NotFound)
}

/// Lexical normalization, the one rule every host shares: `.` components
/// dropped, `..` popping the previous normal component. A `..` with nothing
/// to pop stays at a relative path's start (`../../a` names a different file
/// than `a`) and is dropped at the root. The filesystem is never consulted.
#[must_use]
pub fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                let popped =
                    matches!(out.components().next_back(), Some(Component::Normal(_))) && out.pop();
                if !popped && !out.has_root() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> MemoryFs {
        MemoryFs::new()
            .with("/app/support.mox", "package a")
            .with("/app/vocab/iso-4217@1.json", "{}")
            .with("/app/tables/t.md", "| x |")
    }

    #[test]
    fn normalize_keeps_the_parents_a_relative_path_climbs() {
        for (written, normalized) in [
            ("a/./b", "a/b"),
            ("a/x/../b", "a/b"),
            ("../m.mox", "../m.mox"),
            ("../../m.mox", "../../m.mox"),
            ("a/../../m.mox", "../m.mox"),
            ("/../m.mox", "/m.mox"),
        ] {
            assert_eq!(
                normalize(Path::new(written)),
                Path::new(normalized),
                "{written}"
            );
        }
    }

    #[test]
    fn reads_files_through_normalized_paths() {
        let fs = tree();
        assert_eq!(
            fs.read_to_string(Path::new("/app/./tables/../support.mox"))
                .unwrap(),
            "package a"
        );
        assert_eq!(
            fs.read(Path::new("/app/missing.mox")).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
    }

    #[test]
    fn read_to_string_rejects_non_utf8_like_std() {
        let fs = MemoryFs::new().with("/bin", vec![0xff, 0xfe]);
        assert_eq!(
            fs.read_to_string(Path::new("/bin")).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn read_dir_lists_files_and_implied_directories() {
        let fs = tree();
        let mut entries = fs.read_dir(Path::new("/app")).unwrap();
        entries.sort();
        assert_eq!(
            entries,
            [
                PathBuf::from("/app/support.mox"),
                PathBuf::from("/app/tables"),
                PathBuf::from("/app/vocab"),
            ]
        );
        assert!(fs.is_dir(Path::new("/app/vocab")));
        assert!(!fs.is_file(Path::new("/app/vocab")));
        assert!(fs.is_file(Path::new("/app/vocab/iso-4217@1.json")));
        assert_eq!(
            fs.read_dir(Path::new("/nowhere")).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
    }

    #[test]
    fn canonicalize_normalizes_existing_paths_only() {
        let fs = tree();
        assert_eq!(
            fs.canonicalize(Path::new("/app/vocab/../support.mox"))
                .unwrap(),
            PathBuf::from("/app/support.mox")
        );
        assert_eq!(
            fs.canonicalize(Path::new("/app/tables/.")).unwrap(),
            PathBuf::from("/app/tables")
        );
        assert!(fs.canonicalize(Path::new("/app/nope")).is_err());
    }

    #[test]
    fn relative_parent_components_survive_normalization() {
        assert_eq!(normalize(Path::new("../a/./b")), PathBuf::from("../a/b"));
        assert_eq!(normalize(Path::new("a/../../b")), PathBuf::from("../b"));
        assert_eq!(normalize(Path::new("/../a")), PathBuf::from("/a"));
    }

    #[cfg(feature = "fs")]
    #[test]
    fn disk_fs_reports_std_errors() {
        let error = DiskFs
            .read_to_string(Path::new("/definitely/not/here.mox"))
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }
}

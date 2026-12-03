//! Host-side workspace import collection: `import schema` and `import
//! rune` resolution from disk, relative to the declaring `.mox` file. The
//! driver core stays filesystem-free — every compile entry point receives
//! texts through [`crate::DomainImports`] — and this module is the
//! sanctioned bridge for hosts (the CLI, the LSP) that own filesystem
//! access: give it the sources you are about to compile and it gathers the
//! import content the compile needs.
//!
//! Every gatherer reads through a [`HostFs`] (ADR 0015): the `*_with`
//! functions take the filesystem explicitly, so a host without a disk (the
//! browser worker) gathers from a [`crate::host_fs::MemoryFs`]. The
//! unsuffixed functions are the same gatherers over `DiskFs` and exist only
//! with the default `fs` feature.

use std::path::{Path, PathBuf};

#[cfg(feature = "fs")]
use crate::host_fs::DiskFs;
use crate::host_fs::HostFs;
use crate::{DomainImports, RuneImports, SchemaImports, VocabImports};

/// Collects the JSON content of every `import schema` declaration across
/// `sources`, resolving each import path **relative to the declaring `.mox`
/// file's directory** (the `.actor` import-resolution precedent: the CLI
/// owns filesystem access, the driver receives texts only). A missing
/// import file is a clean error naming the resolved path. Syntax errors in
/// a source surface later as compile diagnostics, so they are not fatal
/// here.
#[cfg(feature = "fs")]
pub fn collect_schema_imports(sources: &[(String, String)]) -> anyhow::Result<SchemaImports> {
    collect_schema_imports_with(&DiskFs, sources)
}

/// [`collect_schema_imports`] over an explicit [`HostFs`].
pub fn collect_schema_imports_with(
    fs: &dyn HostFs,
    sources: &[(String, String)],
) -> anyhow::Result<SchemaImports> {
    let mut imports = SchemaImports::new();
    for (path, source) in sources {
        let Some(ast) = &phero_syntax::parse(source).ast else {
            continue;
        };
        let dir = crate::engine_common::dir_of(path);
        for decl in &ast.declarations {
            let phero_syntax::ast::Decl::ImportSchema(import) = decl else {
                continue;
            };
            let resolved = dir.join(&import.path);
            let json = fs.read_to_string(&resolved).map_err(|error| {
                anyhow::anyhow!(
                    "cannot read imported schema {} (imported by {}): {error}",
                    resolved.display(),
                    path
                )
            })?;
            imports.insert(path.clone(), import.path.clone(), json);
        }
    }
    Ok(imports)
}

/// The rosetta sources a compilation's `import rune` declarations resolve
/// to: every file handed to the driver, as `(tag path, source text)`. The
/// tag path is what Rune diagnostics are labeled with.
pub struct RuneSources {
    /// The provider entries keyed `(mox path, import path)` — the named
    /// imports plus the discovered candidates.
    pub imports: RuneImports,
    /// Every provided rosetta source keyed by its tag path, for rendering
    /// Rune diagnostics against their own text.
    pub sources: Vec<(String, String)>,
}

/// Collects the rosetta content of every `import rune` declaration across
/// `sources`, resolving each import path **relative to the declaring `.mox`
/// file's directory** (the `.actor` import-resolution precedent: the CLI
/// owns filesystem access, the driver receives texts only). A missing import
/// file is a clean error naming the resolved path. Syntax errors in a source
/// surface later as compile diagnostics, so they are not fatal here.
///
/// Rosetta-internal namespace imports are satisfied transitively: every
/// `*.rosetta` file under the named file's directory is read as a candidate
/// (mirroring sigil's project discovery: dot and `target` directories are
/// skipped, depth-capped), keyed by its resolved path. The driver lowers
/// only the namespace closure the named file actually needs, so unrelated
/// siblings never leak into the artifact.
#[cfg(feature = "fs")]
pub fn collect_rune_imports(sources: &[(String, String)]) -> anyhow::Result<RuneSources> {
    collect_rune_imports_with(&DiskFs, sources)
}

/// [`collect_rune_imports`] over an explicit [`HostFs`].
pub fn collect_rune_imports_with(
    fs: &dyn HostFs,
    sources: &[(String, String)],
) -> anyhow::Result<RuneSources> {
    let mut sigil = RuneSources {
        imports: RuneImports::new(),
        sources: Vec::new(),
    };
    for (path, source) in sources {
        let Some(ast) = &phero_syntax::parse(source).ast else {
            continue;
        };
        let dir = crate::engine_common::dir_of(path);
        for decl in &ast.declarations {
            let phero_syntax::ast::Decl::ImportSchema(import) = decl else {
                continue;
            };
            if import.kind != phero_syntax::ast::ImportKind::Rune {
                continue;
            }
            let resolved = dir.join(&import.path);
            let text = fs.read_to_string(&resolved).map_err(|error| {
                anyhow::anyhow!(
                    "cannot read imported rune {} (imported by {}): {error}",
                    resolved.display(),
                    path
                )
            })?;
            sigil
                .imports
                .insert(path.clone(), import.path.clone(), text.clone());
            sigil.sources.push((import.path.clone(), text));
            // Candidate pool: every rosetta file next to the named import.
            for candidate in rosetta_candidates_with(fs, &resolved) {
                let candidate_path = candidate.display().to_string();
                if sigil
                    .sources
                    .iter()
                    .any(|(existing, _)| *existing == candidate_path)
                {
                    continue;
                }
                let text = fs.read_to_string(&candidate).map_err(|error| {
                    anyhow::anyhow!(
                        "cannot read imported rune {} (discovered for {} imported by {}): {error}",
                        candidate.display(),
                        import.path,
                        path
                    )
                })?;
                sigil
                    .imports
                    .insert(path.clone(), candidate_path.clone(), text.clone());
                sigil.sources.push((candidate_path, text));
            }
        }
    }
    Ok(sigil)
}

/// The deepest directory [`discover_rosetta_files`] descends to: the root is
/// depth 0, and a directory deeper than this is not read. The cap also bounds
/// symlink cycles.
pub const ROSETTA_MAX_DEPTH: usize = 16;

/// Every `*.rosetta` file under `roots`: the one `.rosetta` discovery walk
/// the CLI, `verify`, the LSP and the Rune tools share (RN11).
///
/// - A root that is a directory is walked; a root that is a file is taken
///   as-is when its name ends in `.rosetta`.
/// - An entry whose name starts with `.` or is exactly `target` is skipped
///   with its whole subtree, files and directories alike.
/// - The walk follows symlinks and stops below [`ROSETTA_MAX_DEPTH`].
/// - Names are matched case-sensitively; a name that is not UTF-8 is skipped,
///   and so is a directory or entry that cannot be read.
/// - The result is sorted and deduplicated, so it never depends on the order
///   the file system returns entries in.
#[cfg(feature = "fs")]
pub fn discover_rosetta_files(roots: &[PathBuf]) -> Vec<PathBuf> {
    discover_rosetta_files_with(&DiskFs, roots)
}

/// [`discover_rosetta_files`] over an explicit [`HostFs`].
pub fn discover_rosetta_files_with(fs: &dyn HostFs, roots: &[PathBuf]) -> Vec<PathBuf> {
    fn walk(fs: &dyn HostFs, dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        if depth > ROSETTA_MAX_DEPTH {
            return;
        }
        let Ok(entries) = fs.read_dir(dir) else {
            return;
        };
        for path in entries {
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if name.starts_with('.') || name == "target" {
                continue;
            }
            if fs.is_dir(&path) {
                walk(fs, &path, depth + 1, out);
            } else if name.ends_with(".rosetta") {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    for root in roots {
        if fs.is_dir(root) {
            walk(fs, root, 0, &mut out);
        } else if root
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(".rosetta"))
        {
            out.push(root.clone());
        }
    }
    out.sort();
    out.dedup();
    out
}

/// The `import rune` candidate pool for the named rosetta file: every
/// [`discover_rosetta_files`] result under its directory except the named
/// file itself. A candidate changes the lowering, so `verify` counts each one
/// as a source.
#[cfg(feature = "fs")]
pub fn rosetta_candidates(named: &Path) -> Vec<PathBuf> {
    rosetta_candidates_with(&DiskFs, named)
}

/// [`rosetta_candidates`] over an explicit [`HostFs`].
pub fn rosetta_candidates_with(fs: &dyn HostFs, named: &Path) -> Vec<PathBuf> {
    let base = crate::engine_common::dir_of(named);
    discover_rosetta_files_with(fs, &[base])
        .into_iter()
        .filter(|path| path != named)
        .collect()
}

/// The compile pool of one `.rosetta` file: the file itself, then its
/// [`rosetta_candidates`], each keyed by `path.display()` (the key
/// `crate::rune::compile_rune` names files by). The host supplies the text
/// through `read`, so an editor's unsaved buffer wins over the disk; a file
/// `read` cannot supply is left out.
#[cfg(feature = "fs")]
pub fn rosetta_pool(named: &Path, read: impl Fn(&Path) -> Option<String>) -> Vec<(String, String)> {
    rosetta_pool_with(&DiskFs, named, read)
}

/// [`rosetta_pool`] with the candidates discovered through an explicit
/// [`HostFs`].
pub fn rosetta_pool_with(
    fs: &dyn HostFs,
    named: &Path,
    read: impl Fn(&Path) -> Option<String>,
) -> Vec<(String, String)> {
    std::iter::once(named.to_path_buf())
        .chain(rosetta_candidates_with(fs, named))
        .filter_map(|path| read(&path).map(|text| (path.display().to_string(), text)))
        .collect()
}

/// The `.rosetta` files a `.mox` compile's `import rune` lowering read, as
/// the graph's import list (RN14): every named file, plus each pool
/// candidate whose namespace is one of the lowered `packages`. With these
/// imports the `.mox` and its Rune files are one application, which the
/// `lowersFrom` edge and application-scoped resolution need.
///
/// `sources` are the compiled `.mox` files' `(path, text)` pairs; `read`
/// supplies a candidate's text (the CLI reads disk, the editor prefers an
/// open buffer).
#[cfg(feature = "fs")]
pub fn rune_graph_imports<'a>(
    sources: &[(String, String)],
    packages: impl IntoIterator<Item = &'a str>,
    read: impl Fn(&Path) -> Option<String>,
) -> Vec<String> {
    rune_graph_imports_with(&DiskFs, sources, packages, read)
}

/// [`rune_graph_imports`] with the candidates discovered through an explicit
/// [`HostFs`].
pub fn rune_graph_imports_with<'a>(
    fs: &dyn HostFs,
    sources: &[(String, String)],
    packages: impl IntoIterator<Item = &'a str>,
    read: impl Fn(&Path) -> Option<String>,
) -> Vec<String> {
    let packages: std::collections::BTreeSet<&str> = packages.into_iter().collect();
    let mut imports = std::collections::BTreeSet::new();
    for (path, text) in sources {
        let Some(ast) = phero_syntax::parse(text).ast else {
            continue;
        };
        let directory = crate::engine_common::dir_of(Path::new(path));
        for declaration in &ast.declarations {
            let phero_syntax::ast::Decl::ImportSchema(import) = declaration else {
                continue;
            };
            if import.kind != phero_syntax::ast::ImportKind::Rune {
                continue;
            }
            let named = directory.join(&import.path);
            imports.insert(named.display().to_string());
            for candidate in rosetta_candidates_with(fs, &named) {
                let lowered = read(&candidate).and_then(|text| {
                    let unit = phero_syntax::rune::parse_rune(&text).ast?;
                    Some(packages.contains(unit.namespace.name.0.as_str()))
                });
                if lowered == Some(true) {
                    imports.insert(candidate.display().to_string());
                }
            }
        }
    }
    imports.into_iter().collect()
}

/// The graph imports of a compiled `.rosetta` file (RN14): the other user
/// files of its resolved closure, which are the model's `files[].name`
/// entries that are pool keys but not the named files. Builtins are never
/// carried, so they never appear.
pub fn rune_closure_imports(
    model: &phero_ir::rune::RuneModel,
    pool: &[(String, String)],
    named: &[String],
) -> Vec<String> {
    model
        .files
        .iter()
        .map(|entry| entry.name.as_str())
        .filter(|name| {
            pool.iter().any(|(key, _)| key == name) && !named.iter().any(|own| own == name)
        })
        .map(str::to_string)
        .collect()
}

/// Collects the import content for one source whose **driver key** differs
/// from its disk location — the LSP case: documents key by URI, imports
/// resolve relative to the file on disk. The bundle is gathered from disk
/// under the disk path, then re-keyed under `driver_key` so the driver
/// matches it against the compiling source. The Rune candidate pool comes
/// along: every discovered rosetta sibling re-keys too, and so do the
/// vocabulary snapshots next to the file ([`collect_vocab_imports_with`]).
#[cfg(feature = "fs")]
pub fn collect_for_source(
    driver_key: &str,
    disk_path: &Path,
    source: &str,
) -> anyhow::Result<DomainImports> {
    collect_for_source_with(&DiskFs, driver_key, disk_path, source)
}

/// [`collect_for_source`] over an explicit [`HostFs`].
pub fn collect_for_source_with(
    fs: &dyn HostFs,
    driver_key: &str,
    disk_path: &Path,
    source: &str,
) -> anyhow::Result<DomainImports> {
    let disk_key = disk_path.display().to_string();
    let schemas = collect_schema_imports_with(fs, &[(disk_key.clone(), source.to_string())])?;
    let sigil = collect_rune_imports_with(fs, &[(disk_key.clone(), source.to_string())])?;
    let mut vocab = VocabImports::new();
    if declares_vocabulary(source) {
        vocab.gather(
            fs,
            &crate::engine_common::dir_of(driver_key)
                .display()
                .to_string(),
            &crate::engine_common::dir_of(disk_path),
        );
    }

    let declared = phero_syntax::parse(source)
        .ast
        .map(|ast| {
            ast.declarations
                .iter()
                .filter_map(|decl| match decl {
                    phero_syntax::ast::Decl::ImportSchema(import) => {
                        Some((import.path.clone(), import.kind))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let mut rekeyed_schemas = SchemaImports::new();
    let mut rekeyed_rune = RuneImports::new();
    for (import_path, kind) in declared {
        let is_rune = kind == phero_syntax::ast::ImportKind::Rune;
        if is_rune {
            for (tag, _) in &sigil.sources {
                if let Some(text) = sigil.imports.get(&disk_key, tag) {
                    rekeyed_rune.insert(driver_key.to_string(), tag.clone(), text.to_string());
                }
            }
        } else if let Some(json) = schemas.get(&disk_key, &import_path) {
            rekeyed_schemas.insert(
                driver_key.to_string(),
                import_path.clone(),
                json.to_string(),
            );
        }
    }
    Ok(DomainImports {
        schemas: rekeyed_schemas,
        rune: rekeyed_rune,
        vocab,
    })
}

/// Gathers the vendored vocabulary snapshots and `model.lock` of every
/// `.mox` source that declares a `vocabulary`, keyed by the source's
/// directory exactly as the driver derives it (see [`VocabImports`]).
/// Sources without a vocabulary contribute nothing, so a host can pass its
/// whole compile set.
#[cfg(feature = "fs")]
pub fn collect_vocab_imports(sources: &[(String, String)]) -> VocabImports {
    collect_vocab_imports_with(&DiskFs, sources)
}

/// [`collect_vocab_imports`] over an explicit [`HostFs`].
pub fn collect_vocab_imports_with(fs: &dyn HostFs, sources: &[(String, String)]) -> VocabImports {
    let mut vocab = VocabImports::new();
    for (path, source) in sources {
        if declares_vocabulary(source) {
            let dir = crate::engine_common::dir_of(path);
            vocab.gather(fs, &dir.display().to_string(), &dir);
        }
    }
    vocab
}

/// `true` when the `.mox` source parses to at least one `vocabulary`
/// declaration — the only sources whose directory the driver reads.
fn declares_vocabulary(source: &str) -> bool {
    phero_syntax::parse(source).ast.is_some_and(|ast| {
        ast.declarations
            .iter()
            .any(|decl| matches!(decl, phero_syntax::ast::Decl::Vocabulary(_)))
    })
}

#[cfg(all(test, feature = "fs"))]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    static NEXT_ID: AtomicU32 = AtomicU32::new(0);

    /// A fresh directory, removed again on drop.
    struct TempTree(PathBuf);

    impl TempTree {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "phero-driver-rosetta-{}-{}-{name}",
                std::process::id(),
                NEXT_ID.fetch_add(1, Ordering::SeqCst),
            ));
            std::fs::create_dir_all(&dir).expect("create temp dir");
            TempTree(dir)
        }

        fn write(&self, relative: &str) -> PathBuf {
            let path = self.0.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).expect("create parent dirs");
            std::fs::write(&path, "namespace test\n").expect("write file");
            path
        }

        fn root(&self) -> Vec<PathBuf> {
            vec![self.0.clone()]
        }
    }

    impl Drop for TempTree {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn discovery_is_sorted_and_recursive() {
        let tree = TempTree::new("sorted");
        let z = tree.write("z.rosetta");
        let e = tree.write("b/d/e.rosetta");
        let a = tree.write("a.rosetta");
        let c = tree.write("b/c.rosetta");
        tree.write("b/notes.txt");
        tree.write("b/upper.ROSETTA");
        assert_eq!(discover_rosetta_files(&tree.root()), [a, c, e, z]);
    }

    #[test]
    fn discovery_skips_dot_entries_and_target() {
        let tree = TempTree::new("skips");
        let kept = tree.write("kept.rosetta");
        let nested = tree.write("nested/also_kept.rosetta");
        tree.write(".hidden/dropped.rosetta");
        tree.write(".dotfile.rosetta");
        tree.write("target/dropped.rosetta");
        tree.write("nested/target/dropped.rosetta");
        tree.write("nested/.hidden/dropped_too.rosetta");
        // A name that merely contains `target` is not skipped.
        let targets = tree.write("targets/kept.rosetta");
        assert_eq!(
            discover_rosetta_files(&tree.root()),
            [kept, nested, targets]
        );
    }

    #[test]
    fn discovery_stops_below_the_depth_cap() {
        let tree = TempTree::new("depth");
        let at_cap = "d/".repeat(ROSETTA_MAX_DEPTH);
        let reached = tree.write(&format!("{at_cap}at_cap.rosetta"));
        tree.write(&format!("{at_cap}d/too_deep.rosetta"));
        assert_eq!(discover_rosetta_files(&tree.root()), [reached]);
    }

    #[test]
    fn discovery_is_deterministic_across_runs() {
        let tree = TempTree::new("deterministic");
        for relative in [
            "m/n/o/deep.rosetta",
            "m/p/q/deep.rosetta",
            "m/p/deep.rosetta",
            "m/deep.rosetta",
            "sibling.rosetta",
        ] {
            tree.write(relative);
        }
        let first = discover_rosetta_files(&tree.root());
        for _ in 0..4 {
            assert_eq!(discover_rosetta_files(&tree.root()), first);
        }
    }

    #[test]
    fn file_and_directory_roots_are_merged_and_deduplicated() {
        let tree = TempTree::new("roots");
        let one = tree.write("a/one.rosetta");
        let two = tree.write("b/two.rosetta");
        let loose = tree.write("loose.rosetta");
        let other = tree.write("b/other.txt");
        let roots = [
            tree.0.join("b"),
            loose.clone(),
            tree.0.join("a"),
            one.clone(),
            other,
            tree.0.join("missing"),
        ];
        assert_eq!(discover_rosetta_files(&roots), [one, two, loose]);
    }

    #[test]
    fn candidates_are_the_named_files_siblings_without_it() {
        let tree = TempTree::new("candidates");
        let named = tree.write("model/main.rosetta");
        let sibling = tree.write("model/dep.rosetta");
        let nested = tree.write("model/extra/extra.rosetta");
        tree.write("model/target/built.rosetta");
        tree.write("elsewhere.rosetta");
        assert_eq!(rosetta_candidates(&named), [sibling, nested]);
    }
}

//! Imports in two halves: [`walker`], the one import-closure walker every
//! surface's gatherer is a policy over; and the [`SchemaImports`]/[`RuneImports`]
//! content providers bundled in [`DomainImports`], which every compile entry
//! point takes.

pub(crate) mod walker;

/// The private `(mox path, import path, content)` entry store behind
/// [`SchemaImports`] and [`RuneImports`]: entries in first-appearance
/// order, a re-provided pair replacing its earlier content in place.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct ImportEntries {
    entries: Vec<(String, String, String)>,
}

impl ImportEntries {
    /// Inserts one `(mox path, import path)` pair, replacing any earlier
    /// entry for the same pair in place.
    fn insert(
        &mut self,
        mox_path: impl Into<String>,
        import_path: impl Into<String>,
        content: impl Into<String>,
    ) {
        let mox_path = mox_path.into();
        let import_path = import_path.into();
        let content = content.into();
        match self
            .entries
            .iter_mut()
            .find(|(mox, import, _)| *mox == mox_path && *import == import_path)
        {
            Some(entry) => entry.2 = content,
            None => self.entries.push((mox_path, import_path, content)),
        }
    }

    /// The provided content for the `(mox path, import path)` pair, if any.
    fn get(&self, mox_path: &str, import_path: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(mox, import, _)| mox == mox_path && import == import_path)
            .map(|(_, _, content)| content.as_str())
    }

    /// `true` when no content is provided at all.
    fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// The JSON content of the `import schema` declarations of a compilation.
///
/// The driver is filesystem-free: a host that reads `.mox` files from disk
/// (the CLI) or embeds them (tests, language servers) provides each
/// import's JSON text through this type. Keys are the **(mox file path,
/// import path)** pair, both exactly as the host names them — the mox path
/// must match the path the file is compiled under, and the import path must
/// match the string written in the `import schema "<path>"` declaration.
/// Content provided for another mox file does not satisfy an import; a
/// declared import without provided content is the error diagnostic
/// ``imported schema '<path>' was not provided``.
///
/// Re-providing a `(mox, import)` pair replaces the earlier entry (last
/// wins).
///
/// ```
/// use phero_driver::{DomainImports, SchemaImports, RuneImports, compile_files};
///
/// let imports = DomainImports {
///     schemas: SchemaImports::new()
///         .provide("demo.mox", "schemas/todo_item.json", r#"{"title": "Todo item"}"#),
///     rune: RuneImports::new(),
///     vocab: Default::default(),
/// };
/// let compilation = compile_files(
///     &[("demo.mox".to_string(),
///        "package demo\n\nimport schema \"schemas/todo_item.json\" as TodoItem\n\nclass C { refers TodoItem t }\n".to_string())],
///     &imports,
/// );
/// assert!(compilation.diagnostics.is_empty());
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SchemaImports {
    entries: ImportEntries,
}

impl SchemaImports {
    /// Creates an empty provider.
    pub fn new() -> Self {
        Self::default()
    }

    /// Provides the JSON text for one `(mox path, import path)` pair.
    pub fn provide(
        mut self,
        mox_path: impl Into<String>,
        import_path: impl Into<String>,
        json: impl Into<String>,
    ) -> Self {
        self.insert(mox_path, import_path, json);
        self
    }

    /// Inserts one `(mox path, import path)` pair, replacing any earlier
    /// entry for the same pair.
    pub fn insert(
        &mut self,
        mox_path: impl Into<String>,
        import_path: impl Into<String>,
        json: impl Into<String>,
    ) {
        self.entries.insert(mox_path, import_path, json);
    }

    /// The provided JSON text for the `(mox path, import path)` pair, if any.
    pub fn get(&self, mox_path: &str, import_path: &str) -> Option<&str> {
        self.entries.get(mox_path, import_path)
    }

    /// `true` when no content is provided at all.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// The rosetta source texts of the `import rune` declarations of a
/// compilation.
///
/// Mirrors [`SchemaImports`]: the driver is filesystem-free, so a host that
/// reads `.mox` files from disk (the CLI) or embeds them (tests, language
/// servers) provides each import's rosetta text through this type. Keys are
/// the **(mox file path, import path)** pair, both exactly as the host names
/// them — the mox path must match the path the file is compiled under, and
/// the import path must match the string written in the
/// `import rune "<path>"` declaration. Content provided for another mox
/// file does not satisfy an import; a declared import without provided
/// content is the error diagnostic
/// ``imported rune '<path>' was not provided``.
///
/// Additional entries for the same mox path (a different import path each)
/// are **candidate files**: the CLI provides every `*.rosetta` file next to
/// the named import so rosetta-internal namespace imports resolve
/// transitively, and the driver lowers only the closure the named file
/// actually needs (see the crate-internal `sigil` lowering module for the
/// selection rule). Candidate files that end up unselected are never
/// diagnosed.
///
/// Re-providing a `(mox, import)` pair replaces the earlier entry (last
/// wins).
///
/// ```
/// use phero_driver::{DomainImports, RuneImports, compile_str};
///
/// let rune = RuneImports::new().provide(
///     "demo.mox",
///     "oracle/trade.rosetta",
///     "namespace oracle.basic\n\ntype Trade:\n    id string (1..1)\n",
/// );
/// let compilation = compile_str(
///     "demo.mox",
///     "package demo\n\nimport rune \"oracle/trade.rosetta\"\n\nclass Book { refers oracle.basic.Trade about }\n",
///     &DomainImports {
///         schemas: phero_driver::SchemaImports::new(),
///         rune,
///         vocab: Default::default(),
///     },
/// );
/// assert!(compilation.diagnostics.is_empty());
/// let model = compilation.model.unwrap();
/// assert_eq!(model.packages.len(), 2);
/// assert_eq!(model.packages[1].name, "oracle.basic");
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuneImports {
    entries: ImportEntries,
}

impl RuneImports {
    /// Creates an empty provider.
    pub fn new() -> Self {
        Self::default()
    }

    /// Provides the rosetta text for one `(mox path, import path)` pair.
    pub fn provide(
        mut self,
        mox_path: impl Into<String>,
        import_path: impl Into<String>,
        rosetta: impl Into<String>,
    ) -> Self {
        self.insert(mox_path, import_path, rosetta);
        self
    }

    /// Inserts one `(mox path, import path)` pair, replacing any earlier
    /// entry for the same pair.
    pub fn insert(
        &mut self,
        mox_path: impl Into<String>,
        import_path: impl Into<String>,
        rosetta: impl Into<String>,
    ) {
        self.entries.insert(mox_path, import_path, rosetta);
    }

    /// The provided rosetta text for the `(mox path, import path)` pair, if
    /// any.
    pub fn get(&self, mox_path: &str, import_path: &str) -> Option<&str> {
        self.entries.get(mox_path, import_path)
    }

    /// Every provided entry as `(mox path, import path, rosetta text)`, in
    /// insertion order.
    pub fn entries(&self) -> &[(String, String, String)] {
        &self.entries.entries
    }

    /// `true` when no content is provided at all.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}
/// The import content provided to a compilation: the JSON of `import
/// schema` declarations and the rosetta of `import rune` declarations,
/// each keyed by (declaring file path, import path as written). The driver
/// stays filesystem-free — hosts read the files and thread the bundle
/// through. Every public compile entry point takes one.
///
/// The empty bundle ([`DomainImports::default`]) is the no-import
/// compilation: a declaration without a provider entry is the
/// ``imported ... '<path>' was not provided`` error.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DomainImports {
    /// The `import schema` content of the compilation's files.
    pub schemas: SchemaImports,
    /// The `import rune` content of the compilation's files.
    pub rune: RuneImports,
    /// The vendored vocabulary snapshots and `model.lock` pins of the
    /// compilation's files (ADR 0015).
    pub vocab: VocabImports,
}

/// What a host found at a model's `model.lock`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum LockfileState {
    /// No lockfile: the vocabularies are unpinned (a warning, not an error).
    #[default]
    Absent,
    /// A lockfile exists but could not be read (an error).
    Unreadable,
    /// The lockfile's bytes, parsed at lowering time.
    Bytes(Vec<u8>),
}

/// The vocabulary files of one model directory: its `model.lock` and the
/// entries of its `vocab/` directory.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VocabDir {
    pub(crate) lockfile: LockfileState,
    /// `vocab/` entry name → its bytes, or `None` when the entry is listed
    /// but cannot be read (it then reports as a missing snapshot).
    pub(crate) snapshots: std::collections::BTreeMap<String, Option<Vec<u8>>>,
}

impl VocabDir {
    /// An empty directory: no lockfile, no snapshots.
    pub fn new() -> Self {
        Self::default()
    }

    /// Provides the `model.lock` bytes.
    #[must_use]
    pub fn with_lockfile(mut self, bytes: impl Into<Vec<u8>>) -> Self {
        self.lockfile = LockfileState::Bytes(bytes.into());
        self
    }

    /// Provides one `vocab/<file name>` snapshot, e.g.
    /// `iso-4217@2024-01-01.json`.
    #[must_use]
    pub fn with_snapshot(
        mut self,
        file_name: impl Into<String>,
        bytes: impl Into<Vec<u8>>,
    ) -> Self {
        self.snapshots.insert(file_name.into(), Some(bytes.into()));
        self
    }

    /// Reads one directory through `fs`: `model.lock` (a missing file is
    /// absent, any other failure unreadable) and
    /// every entry of `vocab/`.
    pub fn read(fs: &dyn crate::host_fs::HostFs, dir: &std::path::Path) -> Self {
        let lockfile = match fs.read(&dir.join("model.lock")) {
            Ok(bytes) => LockfileState::Bytes(bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => LockfileState::Absent,
            Err(_) => LockfileState::Unreadable,
        };
        let mut snapshots = std::collections::BTreeMap::new();
        if let Ok(entries) = fs.read_dir(&dir.join("vocab")) {
            for path in entries {
                let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                    continue;
                };
                let bytes = fs.is_file(&path).then(|| fs.read(&path).ok()).flatten();
                snapshots.insert(name.to_string(), bytes);
            }
        }
        Self {
            lockfile,
            snapshots,
        }
    }
}

/// The vocabulary files of a compilation, keyed by model directory.
///
/// A `vocabulary` declaration resolves its snapshot against the directory
/// of the `.mox` file that declares it: `<dir>/model.lock` pins the version
/// and digest, and `<dir>/vocab/<source>@<version>.json` is the snapshot.
/// The key is that directory exactly as the driver derives it from the
/// compiled path: the path's parent, or `.` for a bare file name (so a file
/// compiled as `models/currency.mox` keys `models`).
///
/// A host provides the directories it read
/// ([`crate::workspace_imports::collect_vocab_imports_with`] does it for a
/// compile set). For a directory the bundle does not provide, a driver built
/// with the default `fs` feature reads the disk instead, which keeps hosts
/// that predate this bundle working unchanged; without `fs` (the wasm build)
/// the directory is empty and a declaration reports its missing snapshot.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VocabImports {
    dirs: std::collections::BTreeMap<String, VocabDir>,
}

impl VocabImports {
    /// An empty bundle.
    pub fn new() -> Self {
        Self::default()
    }

    /// Provides one model directory under its driver key, replacing any
    /// earlier entry.
    #[must_use]
    pub fn provide(mut self, dir_key: impl Into<String>, dir: VocabDir) -> Self {
        self.insert(dir_key, dir);
        self
    }

    /// Inserts one model directory under its driver key, replacing any
    /// earlier entry.
    pub fn insert(&mut self, dir_key: impl Into<String>, dir: VocabDir) {
        self.dirs.insert(dir_key.into(), dir);
    }

    /// Reads `disk_dir` through `fs` and provides it under `dir_key` (the
    /// LSP re-keys a URI-named document onto its disk directory).
    pub fn gather(
        &mut self,
        fs: &dyn crate::host_fs::HostFs,
        dir_key: &str,
        disk_dir: &std::path::Path,
    ) {
        self.insert(dir_key, VocabDir::read(fs, disk_dir));
    }

    /// The provided directory for `dir_key`, if any.
    pub fn get(&self, dir_key: &str) -> Option<&VocabDir> {
        self.dirs.get(dir_key)
    }

    /// `true` when no directory is provided.
    pub fn is_empty(&self) -> bool {
        self.dirs.is_empty()
    }

    /// The directory a declaration in `base_dir` resolves against: the
    /// provided one, else (with `fs`) the disk, else nothing.
    pub(crate) fn resolve(&self, base_dir: &std::path::Path) -> std::borrow::Cow<'_, VocabDir> {
        match self.get(&base_dir.display().to_string()) {
            Some(dir) => std::borrow::Cow::Borrowed(dir),
            #[cfg(feature = "fs")]
            None => std::borrow::Cow::Owned(VocabDir::read(&crate::host_fs::DiskFs, base_dir)),
            #[cfg(not(feature = "fs"))]
            None => std::borrow::Cow::Owned(VocabDir::default()),
        }
    }
}

/// The TypeScript/XState source texts of the `.ddd` machine *references* of
/// a compilation (issue pherolang#388).
///
/// Mirrors [`SchemaImports`]: the driver is filesystem-free, so a host that
/// reads files from disk (the CLI, the language servers) provides each
/// referenced machine's source text through this type. Keys are the
/// **(design file path, machine path)** pair, both exactly as the host
/// names them — the design path must match the path the `.ddd` file is
/// compiled under (a fragment is keyed under its *own* path, the file that
/// declares the reference), and the machine path must match the string
/// written in the `machine … from "<path>";` declaration. Content provided
/// for another design file does not satisfy a reference; a declared
/// reference without provided content is the error diagnostic
/// ``referenced machine file '<path>' was not provided``.
///
/// Re-providing a `(design, machine)` pair replaces the earlier entry (last
/// wins).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MachineSources {
    entries: ImportEntries,
}

impl MachineSources {
    /// Creates an empty provider.
    pub fn new() -> Self {
        Self::default()
    }

    /// Provides the TypeScript text for one `(design path, machine path)`
    /// pair.
    pub fn provide(
        mut self,
        design_path: impl Into<String>,
        machine_path: impl Into<String>,
        source: impl Into<String>,
    ) -> Self {
        self.entries.insert(design_path, machine_path, source);
        self
    }

    /// Inserts one `(design path, machine path)` pair, replacing any earlier
    /// entry for the same pair.
    pub fn insert(
        &mut self,
        design_path: impl Into<String>,
        machine_path: impl Into<String>,
        source: impl Into<String>,
    ) {
        self.entries.insert(design_path, machine_path, source);
    }

    /// The provided TypeScript text for the `(design path, machine path)`
    /// pair, if any.
    pub fn get(&self, design_path: &str, machine_path: &str) -> Option<&str> {
        self.entries.get(design_path, machine_path)
    }

    /// `true` when no content is provided at all.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

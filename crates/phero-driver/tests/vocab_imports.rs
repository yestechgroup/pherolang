//! Vocabulary snapshots as host input (ADR 0015, ST1): a `vocabulary`
//! declaration resolves against the `VocabImports` bundle, and a host
//! without a disk gathers that bundle through a `MemoryFs`.

use std::path::{Path, PathBuf};

use phero_driver::host_fs::{HostFs, MemoryFs};
use phero_driver::workspace_imports::{collect_for_source_with, collect_vocab_imports_with};
use phero_driver::{compile_str, Compilation, DomainImports, VocabDir, VocabImports};

/// The workspace root, so the fixture path is the one the goldens use.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

const CURRENCY: &str = "tests/conformance/models/currency.mox";
const SNAPSHOT: &str = "iso-4217@2024-01-01.json";

fn fixture(relative: &str) -> Vec<u8> {
    std::fs::read(root().join(relative)).expect("fixture exists")
}

/// The currency model's directory copied into memory under `/m`.
fn memory_tree() -> MemoryFs {
    MemoryFs::new()
        .with("/m/currency.mox", fixture(CURRENCY))
        .with(
            "/m/model.lock",
            fixture("tests/conformance/models/model.lock"),
        )
        .with(
            format!("/m/vocab/{SNAPSHOT}"),
            fixture(&format!("tests/conformance/models/vocab/{SNAPSHOT}")),
        )
}

fn messages(compilation: &Compilation) -> Vec<String> {
    compilation
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.message.clone())
        .collect()
}

fn source() -> String {
    String::from_utf8(fixture(CURRENCY)).expect("utf-8")
}

#[test]
fn provided_snapshots_compile_like_the_disk_read() {
    let path = root().join(CURRENCY).display().to_string();
    let from_disk = compile_str(&path, &source(), &DomainImports::default());
    assert!(from_disk.model.is_some(), "{:?}", messages(&from_disk));

    // The same directory, provided under the same key, from memory.
    let dir = root().join("tests/conformance/models");
    let provided = VocabImports::new().provide(
        dir.display().to_string(),
        VocabDir::new()
            .with_lockfile(fixture("tests/conformance/models/model.lock"))
            .with_snapshot(
                SNAPSHOT,
                fixture(&format!("tests/conformance/models/vocab/{SNAPSHOT}")),
            ),
    );
    let from_bundle = compile_str(
        &path,
        &source(),
        &DomainImports {
            vocab: provided,
            ..DomainImports::default()
        },
    );
    assert_eq!(from_bundle, from_disk);
}

#[test]
fn a_memory_fs_host_gathers_the_bundle() {
    let fs = memory_tree();
    let text = fs.read_to_string(Path::new("/m/currency.mox")).unwrap();
    let sources = [("/m/currency.mox".to_string(), text.clone())];
    let vocab = collect_vocab_imports_with(&fs, &sources);
    assert!(vocab.get("/m").is_some());

    let compilation = compile_str(
        "/m/currency.mox",
        &text,
        &DomainImports {
            vocab,
            ..DomainImports::default()
        },
    );
    assert!(
        compilation.diagnostics.is_empty(),
        "{:?}",
        messages(&compilation)
    );
    let model = compilation.model.expect("lowers");
    let currency = &model.packages[0].vocabularies[0];
    assert_eq!(currency.version.as_deref(), Some("2024-01-01"));
    assert!(!currency.entries.is_empty());
}

#[test]
fn a_provided_directory_wins_over_the_disk() {
    // The directory exists on disk with a valid snapshot, but the host
    // provided it empty: the bundle is authoritative, so the declaration
    // reports its missing snapshot instead of reading the disk.
    let path = root().join(CURRENCY).display().to_string();
    let dir = root()
        .join("tests/conformance/models")
        .display()
        .to_string();
    let compilation = compile_str(
        &path,
        &source(),
        &DomainImports {
            vocab: VocabImports::new().provide(dir, VocabDir::new()),
            ..DomainImports::default()
        },
    );
    assert!(compilation.model.is_none());
    let messages = messages(&compilation);
    assert!(
        messages
            .iter()
            .any(|message| message.starts_with("E0333 missing snapshot file '")),
        "{messages:?}"
    );
}

#[test]
fn a_digest_mismatch_is_reported_from_provided_bytes() {
    let mut fs = memory_tree();
    fs.insert(
        format!("/m/vocab/{SNAPSHOT}"),
        br#"{"vocabulary":"iso:4217","version":"2024-01-01","entries":[]}"#.to_vec(),
    );
    let text = source();
    let vocab = collect_vocab_imports_with(&fs, &[("/m/currency.mox".to_string(), text.clone())]);
    let compilation = compile_str(
        "/m/currency.mox",
        &text,
        &DomainImports {
            vocab,
            ..DomainImports::default()
        },
    );
    let messages = messages(&compilation);
    assert!(
        messages.iter().any(|message| message
            .starts_with("E0334 snapshot digest mismatch for vocabulary 'Currency'")),
        "{messages:?}"
    );
}

#[test]
fn an_invalid_lockfile_keeps_its_message() {
    let mut fs = memory_tree();
    fs.insert("/m/model.lock", "{ not json");
    let text = source();
    let vocab = collect_vocab_imports_with(&fs, &[("/m/currency.mox".to_string(), text.clone())]);
    let compilation = compile_str(
        "/m/currency.mox",
        &text,
        &DomainImports {
            vocab,
            ..DomainImports::default()
        },
    );
    assert!(
        messages(&compilation)
            .contains(&"E0336 cannot read model.lock: invalid lockfile /m/model.lock".to_string()),
        "{:?}",
        messages(&compilation)
    );
}

#[test]
fn a_uri_keyed_document_resolves_its_disk_directory() {
    // The language server compiles a document under its URI; the snapshots
    // live next to the file on disk. `collect_for_source_with` gathers from
    // the disk directory and keys the bundle under the URI's directory.
    let fs = memory_tree();
    let text = source();
    let key = "file:///m/currency.mox";
    let imports =
        collect_for_source_with(&fs, key, Path::new("/m/currency.mox"), &text).expect("gathers");
    let compilation = compile_str(key, &text, &imports);
    assert!(
        compilation.diagnostics.is_empty(),
        "{:?}",
        messages(&compilation)
    );
}

#[test]
fn sources_without_a_vocabulary_read_nothing() {
    let fs = memory_tree();
    let vocab = collect_vocab_imports_with(
        &fs,
        &[(
            "/m/plain.mox".to_string(),
            "package p\n\nclass C { String s }\n".to_string(),
        )],
    );
    assert!(vocab.is_empty());
}

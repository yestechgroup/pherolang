//! Vocabulary lowering: resolving a declaration against the vendored
//! `vocab/` snapshots and `model.lock` pins of its model directory, and the
//! facet vocabulary's primitive mapping. The files arrive through
//! [`crate::VocabImports`]; only its `fs`-gated fallback reads the disk.

use std::path::Path;

use phero_diagnostics::domain::{
    E_LOCKFILE_UNREADABLE, E_VOCABULARY_DIGEST, E_VOCABULARY_FACET_TYPE, E_VOCABULARY_KEY_MISSING,
    E_VOCABULARY_NOT_LOCKED, E_VOCABULARY_SNAPSHOT, E_VOCABULARY_VERSION,
};
use phero_ir as ir;
use phero_syntax::ast as mox;
use phero_syntax::Span;

use crate::diagnostic::Diagnostic;
use crate::imports::{LockfileState, VocabDir};

use super::*;
/// Lowers a `vocabulary` declaration: checks its shape, resolves the
/// snapshot version, reads the vendored snapshot, verifies the `model.lock`
/// digest, and validates the entries.
///
/// Returns `None` (with diagnostics) when the declaration cannot be lowered.
pub(crate) fn lower_vocabulary(
    decl: &mox::VocabularyDecl,
    base_dir: &Path,
    files: &VocabDir,
    diags: &mut Vec<Diagnostic>,
) -> Option<ir::VocabularyDef> {
    let name = &decl.name.text;

    // `key` is required.
    let Some(key) = &decl.key else {
        diags.push(
            Diagnostic::error(
                format!("vocabulary '{name}' is missing its `key` declaration"),
                Some(decl.name.span),
            )
            .numbered(E_VOCABULARY_KEY_MISSING)
            .with_help(
                "add `key <facetName>` naming the field that uniquely identifies each entry",
            ),
        );
        return None;
    };

    // Facet types must be primitives.
    let mut facets = Vec::new();
    let mut facets_ok = true;
    for facet in &decl.facets {
        match primitive_facet_type(&facet.type_ref) {
            // Date facets are out of scope in this milestone (issue #9):
            // snapshot validation and facet codegen are keyed to the
            // numeric/string value spaces.
            Some(ir::PrimitiveType::Date) => {
                facets_ok = false;
                diags.push(
                    Diagnostic::error(
                        format!(
                            "facet '{}' of vocabulary '{name}' declares 'date'; \
                         date facets are not supported in this milestone",
                            facet.name.text
                        ),
                        Some(facet.type_ref.span),
                    )
                    .numbered(E_VOCABULARY_FACET_TYPE),
                );
            }
            Some(type_) => facets.push(ir::VocabularyFacet {
                name: facet.name.text.clone(),
                type_,
            }),
            None => {
                facets_ok = false;
                diags.push(
                    Diagnostic::error(
                        format!(
                            "facet '{}' of vocabulary '{name}' must have a primitive type, found '{}'",
                            facet.name.text,
                            facet.type_ref.name.full_name()
                        ),
                        Some(facet.type_ref.span),
                    )
                    .numbered(E_VOCABULARY_FACET_TYPE)
                    .with_help(
                        "facet types must be primitives (String/int/long/short/float/double/boolean/byte/char)",
                    ),
                );
            }
        }
    }
    if !facets_ok {
        return None;
    }

    // Resolve the snapshot version: declared version, else the lockfile pin,
    // else a unique vendored snapshot.
    let sanitized = phero_vocab::sanitize_source(&decl.source);
    let vocab_dir = base_dir.join("vocab");
    let lockfile = read_lockfile(base_dir, files, diags);
    let version = match &decl.version {
        Some(version) => version.clone(),
        None => match lockfile
            .as_ref()
            .and_then(|lockfile| lockfile.entry_for(&decl.source))
            .map(|entry| entry.version.clone())
        {
            Some(version) => version,
            None => match glob_snapshot_version(files, &sanitized) {
                GlobVersion::Unique(version) => version,
                GlobVersion::Missing => {
                    diags.push(
                        Diagnostic::error(
                            format!("cannot determine the version of vocabulary '{name}'"),
                            Some(decl.name.span),
                        )
                        .numbered(E_VOCABULARY_VERSION)
                        .with_help(
                            "pin `version \"...\"` in the vocabulary declaration, or run `pherolang vocab fetch`",
                        ),
                    );
                    return None;
                }
                GlobVersion::Ambiguous(candidates) => {
                    diags.push(
                        Diagnostic::error(
                            format!(
                                "multiple snapshots found for vocabulary '{name}': {}; pin `version` in the declaration or run `pherolang vocab fetch`",
                                candidates.join(", ")
                            ),
                            Some(decl.name.span),
                        )
                        .numbered(E_VOCABULARY_VERSION)
                        .with_help(
                            "vendoring one snapshot per version keeps builds reproducible",
                        ),
                    );
                    return None;
                }
            },
        },
    };

    // Read the vendored snapshot. Builds stay hermetic: never fetched at
    // compile time, only read from the vendored files.
    let file_name = format!("{sanitized}@{version}.json");
    let snapshot_path = vocab_dir.join(&file_name);
    let bytes = match files.snapshots.get(&file_name) {
        Some(Some(bytes)) => bytes.clone(),
        _ => {
            diags.push(
                Diagnostic::error(
                    format!(
                        "missing snapshot file '{}' for vocabulary '{name}'",
                        snapshot_path.display()
                    ),
                    Some(decl.name.span),
                )
                .numbered(E_VOCABULARY_SNAPSHOT)
                .with_help(
                    "run `pherolang vocab fetch <model>` to vendor it (builds stay hermetic — never fetched at compile time)",
                ),
            );
            return None;
        }
    };

    // Verify the lockfile digest, or warn about the missing pin.
    match &lockfile {
        Some(lockfile) => match lockfile.entry_for(&decl.source) {
            Some(entry) if entry.version == version => {
                let found = phero_vocab::digest(&bytes);
                if entry.digest != found {
                    diags.push(Diagnostic::error(
                        format!(
                            "snapshot digest mismatch for vocabulary '{name}' ({file_name}): model.lock records {}, but the vendored snapshot hashes to {}",
                            entry.digest, found
                        ),
                        Some(decl.name.span),
                    ).numbered(E_VOCABULARY_DIGEST));
                    return None;
                }
            }
            Some(entry) => {
                diags.push(Diagnostic::warning(
                    format!(
                        "vocabulary '{name}' uses version '{version}', but model.lock pins '{}'; run `pherolang vocab fetch` to reconcile",
                        entry.version
                    ),
                    Some(decl.name.span),
                ).numbered(E_VOCABULARY_NOT_LOCKED));
            }
            None => push_unpinned_warning(name, decl.name.span, diags),
        },
        None => push_unpinned_warning(name, decl.name.span, diags),
    }

    // Parse and validate the snapshot entries.
    let parsed = match phero_vocab::parse_snapshot(&bytes) {
        Ok(parsed) => parsed,
        Err(error) => {
            diags.push(
                Diagnostic::error(
                    format!("vocabulary '{name}' snapshot {file_name} is invalid: {error}"),
                    Some(decl.name.span),
                )
                .numbered(E_VOCABULARY_SNAPSHOT),
            );
            return None;
        }
    };
    let declaration = phero_vocab::VocabularyDeclaration {
        source: decl.source.clone(),
        version: Some(version.clone()),
        key: key.text.clone(),
        facets: facets.clone(),
    };
    let entries = match phero_vocab::validate_entries(&parsed, &declaration) {
        Ok(entries) => entries,
        Err(error) => {
            diags.push(
                Diagnostic::error(
                    format!("vocabulary '{name}' snapshot {file_name} is invalid: {error}"),
                    Some(decl.name.span),
                )
                .numbered(E_VOCABULARY_SNAPSHOT),
            );
            return None;
        }
    };

    Some(ir::VocabularyDef {
        name: name.clone(),
        description: decl.doc.clone(),
        source: decl.source.clone(),
        version: Some(version),
        key: key.text.clone(),
        facets,
        entries,
    })
}

/// The "not pinned" warning shown when no lockfile records the vocabulary.
fn push_unpinned_warning(name: &str, span: Span, diags: &mut Vec<Diagnostic>) {
    diags.push(
        Diagnostic::warning(
            format!(
            "vocabulary '{name}' is not pinned; run `pherolang vocab fetch` to generate model.lock"
        ),
            Some(span),
        )
        .numbered(E_VOCABULARY_NOT_LOCKED),
    );
}

/// Parses the model directory's `model.lock`. A missing lockfile is not an
/// error (an "unpinned" warning is emitted later); an unreadable or invalid
/// one is. The messages match `phero_vocab::Lockfile::read` on the same
/// path.
pub(crate) fn read_lockfile(
    base_dir: &Path,
    files: &VocabDir,
    diags: &mut Vec<Diagnostic>,
) -> Option<phero_vocab::Lockfile> {
    let path = base_dir.join("model.lock");
    let error = match &files.lockfile {
        LockfileState::Absent => return None,
        LockfileState::Unreadable => format!("cannot read {}", path.display()),
        LockfileState::Bytes(bytes) => match phero_vocab::Lockfile::parse(bytes, &path) {
            Ok(lockfile) => return Some(lockfile),
            Err(error) => error.to_string(),
        },
    };
    diags.push(
        Diagnostic::error(format!("cannot read model.lock: {error}"), None)
            .numbered(E_LOCKFILE_UNREADABLE),
    );
    None
}

/// The outcome of scanning `vocab/` for `<sanitized>@<version>.json` files.
pub(crate) enum GlobVersion {
    /// No snapshot (or no `vocab/` directory).
    Missing,
    /// Exactly one snapshot; the version parsed from its file name.
    Unique(String),
    /// Several snapshots; the user must pin the version.
    Ambiguous(Vec<String>),
}

pub(crate) fn glob_snapshot_version(files: &VocabDir, sanitized: &str) -> GlobVersion {
    let prefix = format!("{sanitized}@");
    let mut versions: Vec<String> = files
        .snapshots
        .keys()
        .filter_map(|file_name| {
            file_name
                .strip_prefix(&prefix)
                .and_then(|rest| rest.strip_suffix(".json"))
                .map(str::to_string)
        })
        .collect();
    versions.sort();
    match versions.len() {
        0 => GlobVersion::Missing,
        1 => GlobVersion::Unique(versions.pop().expect("len checked")),
        _ => GlobVersion::Ambiguous(versions),
    }
}

/// The primitive type of a facet type reference, when it names one.
pub(crate) fn primitive_facet_type(type_ref: &mox::TypeRef) -> Option<ir::PrimitiveType> {
    match type_ref.name.segments.as_slice() {
        [segment] => primitive_type(&segment.text),
        _ => None,
    }
}

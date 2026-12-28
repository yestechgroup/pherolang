//! phero-diagnostics — the central diagnostic-code registry.
//!
//! Every diagnostic code any pherolang surface emits is defined **here**
//! and nowhere else: a code is a documented `&str` constant plus an
//! [`Entry`] in its band module, and a band is claimed by a row in the
//! allocation ledger ([`ledger`]). Surfaces re-export the constants they
//! own (`phero_ifml::resolve` re-exports the `ifml.resolver` band) or look
//! them up dynamically ([`lookup`]); the CLI's `pherolang explain` command
//! renders any entry, and `docs/DIAGNOSTICS.md` is generated from this
//! registry (byte-pinned by a test).
//!
//! # Two code schemes, one registry
//!
//! Numeric bands (`E####` errors, `W####` warnings, `X####` cross-surface
//! integrity) are **human-facing codes**: the driver leads its messages
//! with them ([`Diagnostic::numbered`]) and humans quote them in issues.
//! Most are surface-local; `driver.domain` also holds the codes every
//! surface shares (syntax, imports, type names, conditions). The driver's
//! camelCase names (`attributeWithClassType` and friends) are
//! **payload-carrying LSP codes**: they travel as
//! `phero_driver::DiagnosticCode` values whose serialization is pinned by
//! goldens, so structured tooling can consume the payload. Both schemes
//! are first-class registry entries — the numeric bands by range, the
//! camelCase names by registration in the `driver.payload` band — and
//! `pherolang explain` resolves both.
//!
//! # Allocation contract
//!
//! To allocate a code: claim (or find) your band in [`ledger`], add a
//! documented constant plus its [`Entry`] to the owning band module's
//! `ENTRIES`, and add the band's ledger row if it is new. A numeric
//! band's next-free pointer is one past its highest registered code (or
//! the band start when empty); the registry tests pin ledger honesty and
//! regenerate `docs/DIAGNOSTICS.md`.
//!
//! # What this crate may depend on
//!
//! This crate carries two things: the code registry ([`Entry`], [`Band`],
//! [`Severity`]) and the one diagnostic record every surface emits
//! ([`Diagnostic`], SK2 of epic pherolang#328). A record must carry a byte
//! span, so the crate depends on `phero-parser` for
//! [`Span`](phero_parser::Span), plus `serde` for [`Severity`]'s
//! `Serialize` (the Rune model JSON carries severities), and nothing
//! else: `phero-parser` is the span/token substrate every surface already
//! sits on and has no dependency back on any surface, so every surface can
//! keep depending on this crate without a cycle ([record] has the full
//! decision, including why the code payload is a type parameter).
//!

use std::sync::LazyLock;

pub mod actor;
pub mod cmmn;
pub mod ddd;
pub mod deploy;
pub mod design;
pub mod dmn;
pub mod domain;
pub mod driver;
pub mod evt;
pub mod ifml_check;
pub mod ifml_lints;
pub mod ifml_resolver;
pub mod integrity;
pub mod intents;
pub mod record;
pub mod rune;
pub mod suggest;
pub mod usecase;

pub use actor::*;
pub use cmmn::*;
pub use ddd::*;
pub use deploy::*;
pub use design::*;
pub use dmn::*;
pub use domain::*;
pub use driver::*;
pub use evt::*;
pub use ifml_check::*;
pub use ifml_lints::*;
pub use ifml_resolver::*;
pub use integrity::*;
pub use record::{Diagnostic, Label};
pub use rune::*;
pub use suggest::*;
pub use usecase::*;

/// How severe a diagnostic is — each registry entry's severity class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    /// A problem that prevents compilation.
    Error,
    /// A suspicious construct that does not prevent compilation.
    Warning,
    /// Advice: a construct worth a second look that is neither wrong nor
    /// suspicious (miette's `Advice` tier, pherolang#369). Never blocks
    /// compilation; the LSP publishes it as `Hint`.
    Hint,
}

impl Severity {
    /// `true` when the severity is [`Severity::Error`].
    pub fn is_error(self) -> bool {
        matches!(self, Severity::Error)
    }

    /// The lowercase class name the CLI prints (`error` / `warning` /
    /// `hint`).
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Hint => "hint",
        }
    }
}

impl std::fmt::Display for Severity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Serializes as the lowercase name ([`Severity::as_str`]): the shape the
/// Rune toolchain's canonical model JSON has always used.
impl serde::Serialize for Severity {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

/// One registered diagnostic code: its identity, its band, and the
/// human-facing documentation `pherolang explain` and `docs/DIAGNOSTICS.md`
/// render.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    /// The stable code string users quote (`E0104`,
    /// `attributeWithClassType`).
    pub code: &'static str,
    /// The id of the band this code belongs to ([`Band::id`]).
    pub band: &'static str,
    /// The severity class every diagnostic carrying this code has.
    pub severity: Severity,
    /// Short noun phrase naming the problem.
    pub title: &'static str,
    /// What the diagnostic means (message shape included).
    pub meaning: &'static str,
    /// How to fix it.
    pub fix: &'static str,
}

/// Where `docs/DIAGNOSTICS.md` is published: the base of every
/// [`Entry::docs_url`]. The page is the generated registry itself, so the
/// link always names the entry `pherolang explain` prints.
pub const DOCS_BASE_URL: &str =
    "https://github.com/yestechgroup/pherolang/blob/main/docs/DIAGNOSTICS.md";

impl Entry {
    /// The anchor of this entry's row in `docs/DIAGNOSTICS.md`: the code,
    /// ASCII-lowercased (`e0104`, `attributewithclasstype`).
    pub fn anchor(&self) -> String {
        self.code.to_ascii_lowercase()
    }

    /// The documentation URL of this code, derived by convention from
    /// [`DOCS_BASE_URL`] and [`Entry::anchor`] — never a per-entry field,
    /// so no entry can point anywhere but its own generated row. Surfaced
    /// as the LSP `codeDescription.href` and by `pherolang explain`.
    pub fn docs_url(&self) -> String {
        format!("{DOCS_BASE_URL}#{}", self.anchor())
    }
}

/// The documentation URL of a registered code ([`Entry::docs_url`]);
/// `None` for an unregistered one.
pub fn docs_url(code: &str) -> Option<String> {
    lookup(code).map(Entry::docs_url)
}

/// One allocated band of the ledger: a range a surface owns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Band {
    /// The registry id entries reference (`ifml.resolver`).
    pub id: &'static str,
    /// The human-readable range (`E0001–E0099`); camelCase bands carry a
    /// name instead of a numeric range.
    pub range: &'static str,
    /// The surface that owns the band.
    pub owner: &'static str,
    /// The severity classes this band's diagnostics use.
    pub severity_note: &'static str,
    /// The next free code of a numeric band (one past its highest
    /// registered code, or the band start when empty); `n/a` for the
    /// camelCase band.
    pub next_free: &'static str,
}

/// Every band's entries, inner order = ledger order.
const BAND_ENTRIES: &[&[Entry]] = &[
    ifml_resolver::ENTRIES,
    ifml_check::ENTRIES,
    ifml_lints::ENTRIES,
    driver::ENTRIES,
    integrity::ENTRIES,
    dmn::ENTRIES,
    domain::ENTRIES,
    ddd::ENTRIES,
    intents::ENTRIES,
    rune::ENTRIES,
    cmmn::ENTRIES,
    evt::ENTRIES,
    deploy::ENTRIES,
    actor::ENTRIES,
    usecase::ENTRIES,
    design::ENTRIES,
];

/// All registered entries, flattened once.
static ALL_ENTRIES: LazyLock<Vec<Entry>> = LazyLock::new(|| {
    BAND_ENTRIES
        .iter()
        .copied()
        .flatten()
        .copied()
        .collect::<Vec<Entry>>()
});

/// Every registered entry, in band order (ledger order within bands).
pub fn all() -> &'static [Entry] {
    &ALL_ENTRIES
}

/// Looks up one registered entry by its code string — numeric
/// (`E0104`) or camelCase (`attributeWithClassType`).
pub fn lookup(code: &str) -> Option<&'static Entry> {
    all().iter().find(|entry| entry.code == code)
}

/// The registered numeric code a driver message leads with (`E0600 unknown
/// …`), or `None` when the message leads with no registered code.
///
/// The driver's numeric-code convention puts the code first in the message
/// text, because its record's `code` field carries the payload codes. This
/// is the one reader of that convention: a host that wants the code as a
/// field asks here, and the registry decides what counts as one.
pub fn leading_code(message: &str) -> Option<&'static Entry> {
    lookup(message.split_whitespace().next()?)
        .filter(|entry| entry.code.ends_with(|last: char| last.is_ascii_digit()))
}

/// The allocation ledger: one row per band. A numeric band's `next_free`
/// is one past its highest registered code (its range start while
/// empty); the registry tests pin the pointers.
const BANDS: &[Band] = &[
    Band {
        id: "ifml.resolver",
        range: "E0001–E0099",
        owner: "phero-ifml resolver",
        severity_note: "error",
        next_free: "E0010",
    },
    Band {
        id: "ifml.check",
        range: "E0100–E0149",
        owner: "phero-ifml typed checker",
        severity_note: "error",
        next_free: "E0113",
    },
    Band {
        id: "ifml.lints",
        range: "W0150–W0199",
        owner: "phero-ifml lints",
        severity_note: "warning",
        next_free: "W0155",
    },
    Band {
        id: "driver.payload",
        range: "camelCase names",
        owner: "phero-driver DiagnosticCode",
        severity_note: "error",
        next_free: "n/a",
    },
    Band {
        id: "driver.integrity",
        range: "X0001–X0099",
        owner: "phero-driver integrity pass",
        severity_note: "error, warning",
        next_free: "X0019",
    },
    Band {
        id: "dmn.check",
        range: "E0200–E0299",
        owner: "phero-driver .dmn surface and .ddd decision/event links",
        severity_note: "error",
        next_free: "E0262",
    },
    Band {
        id: "driver.domain",
        range: "E0300–E0349",
        owner: "phero-driver `.mox` checks and the checks every surface shares",
        severity_note: "error, warning",
        next_free: "E0343",
    },
    Band {
        id: "driver.ddd",
        range: "E0350–E0449",
        owner: "phero-driver `.ddd` design checks",
        severity_note: "error, warning",
        next_free: "E0442",
    },
    Band {
        id: "driver.intent",
        range: "E0450–E0499",
        owner: "phero-driver `.intent` surface checks",
        severity_note: "error",
        next_free: "E0455",
    },
    Band {
        id: "rune.syntax",
        range: "E0500–E0519",
        owner: "the Rune (`.rosetta`) parser (`phero_syntax::rune`)",
        severity_note: "error",
        next_free: "E0501",
    },
    Band {
        id: "rune.resolve",
        range: "E0520–E0579",
        owner: "Rune name resolution (`phero-rune-resolve`)",
        severity_note: "error",
        next_free: "E0527",
    },
    Band {
        id: "rune.lints",
        range: "W0580–W0599",
        owner: "Rune resolution warnings (`phero-rune-resolve`)",
        severity_note: "warning",
        next_free: "W0581",
    },
    Band {
        id: "driver.cmmn",
        range: "E0600–E0649",
        owner: "phero-driver `.cmmn` case-management checks",
        severity_note: "error, warning",
        next_free: "E0636",
    },
    Band {
        id: "driver.evt",
        range: "E0650–E0699",
        owner: "phero-driver `.evt` event-contract checks",
        severity_note: "error",
        next_free: "E0662",
    },
    Band {
        id: "driver.deploy",
        range: "E0700–E0749",
        owner: "phero-driver `.deploy` checks",
        severity_note: "error, warning",
        next_free: "E0722",
    },
    Band {
        id: "driver.actor",
        range: "E0750–E0799",
        owner: "phero-driver `.actor` policy checks",
        severity_note: "error, warning",
        next_free: "E0776",
    },
    Band {
        id: "driver.usecase",
        range: "E0800–E0849",
        owner: "phero-driver `.uc` use case checks",
        severity_note: "error",
        next_free: "E0814",
    },
    Band {
        id: "driver.design",
        range: "E0850–E0899",
        owner: "phero-driver structural `.ddd` checks",
        severity_note: "error",
        next_free: "E0880",
    },
];

/// The allocation ledger: one row per band — a new band is a row here,
/// and a new code is an entry in its band module, never a local constant.
pub fn ledger() -> &'static [Band] {
    BANDS
}

/// The intro of the generated `docs/DIAGNOSTICS.md`.
const DOC_INTRO: &str = "Every diagnostic a pherolang surface emits carries a stable string code. \
The codes live in one place — the `phero-diagnostics` crate — and this page \
is generated from that registry: a new code is a table row in \
`phero-diagnostics`, never a local constant. Two schemes are registered side \
by side: the numeric bands (`E####` errors, `W####` warnings, `X####` \
cross-surface integrity) are surface-local, human-facing codes the CLI \
prints, while the driver's camelCase names are payload-carrying LSP \
diagnostic codes (`phero_driver::DiagnosticCode`); both are first-class \
registry entries, cross-referenced by band. To allocate a code, claim (or \
find) your band in the ledger and add the constant plus its entry to the \
band module. A code's class is `error`, `warning`, or `hint` (advice that \
never blocks compilation). Every code row carries an anchor named by the \
lowercased code: it is the link `pherolang explain` prints and the editor's \
`codeDescription` opens. Run `pherolang explain <code>` for one entry, or \
`pherolang explain --list` for everything.";

/// Renders the registry as the markdown of `docs/DIAGNOSTICS.md`: title,
/// intro, the allocation ledger, and one table per band (`Code | Class |
/// Title | Meaning | Fix`). Each code cell opens with an `<a id>` anchor
/// ([`Entry::anchor`]) — table rows get no automatic heading anchor — so
/// [`Entry::docs_url`] lands on the row.
pub fn render_markdown() -> String {
    let mut out = String::new();
    out.push_str("# Diagnostic codes\n\n");
    out.push_str(DOC_INTRO);
    out.push_str("\n\n## Allocation ledger\n\n");
    out.push_str("| Band | Range | Owner | Severity | Next free |\n");
    out.push_str("|------|-------|-------|----------|-----------|\n");
    for band in ledger() {
        out.push_str(&format!(
            "| `{}` | {} | {} | {} | {} |\n",
            band.id, band.range, band.owner, band.severity_note, band.next_free
        ));
    }
    for band in ledger() {
        out.push_str(&format!("\n## Band `{}` ({})\n\n", band.id, band.range));
        let entries: Vec<&Entry> = all().iter().filter(|entry| entry.band == band.id).collect();
        if entries.is_empty() {
            out.push_str(&format!(
                "No codes allocated yet — the next free code is `{}`.\n",
                band.next_free
            ));
            continue;
        }
        out.push_str("| Code | Class | Title | Meaning | Fix |\n");
        out.push_str("|------|-------|-------|---------|-----|\n");
        for entry in entries {
            out.push_str(&format!(
                "| <a id=\"{}\"></a>`{}` | {} | {} | {} | {} |\n",
                entry.anchor(),
                entry.code,
                entry.severity.as_str(),
                cell(entry.title),
                cell(entry.meaning),
                cell(entry.fix)
            ));
        }
    }
    out
}

/// Escapes a cell's text for a markdown table row.
fn cell(text: &str) -> String {
    text.replace('|', "\\|")
}

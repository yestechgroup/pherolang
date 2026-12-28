//! The one diagnostic record every surface emits.
//!
//! Before SK2 (epic pherolang#328) each surface family carried its own
//! shape: `phero-driver`'s record with an `Option<DiagnosticCode>` payload
//! and `.ifml`'s own record with a `&'static str` code, a `(usize, usize)`
//! span, and its own `file` string — which forced a field-by-field
//! conversion at every host (the CLI reporter, the LSP publish path).
//! [`Diagnostic`] is the single record they both use now;
//! [`Severity`] was already the registry's one severity
//! class and stays the only one in the workspace.
//!
//! # The code carrier (ADR 0005, option (a))
//!
//! The record is generic over its code payload, because the code cannot
//! move into this crate: `phero-driver` depends on `phero-diagnostics`
//! (the registry), so naming `phero_driver::DiagnosticCode` here would be
//! a cycle ([ADR 0005](https://github.com/yestechgroup/pherolang/blob/main/docs/adr/0005-shared-surface-kernel-layering.md),
//! Consequences, "SK2 — record and code carrier"). So the record owns
//! severity, message, span and help — everything every surface spells
//! identically — and `C` carries the surface's own code:
//!
//! - `phero_driver::Diagnostic` is `Diagnostic<DiagnosticCode>`: the
//!   payload-carrying camelCase codes, serializable for LSP quick fixes.
//! - `.ifml` results carry `Diagnostic<&'static str>`: the registry's
//!   stable numeric code (`E0002`), still the string the CLI prints and the
//!   LSP publishes.
//!
//! A surface that emits no code payload spells `Diagnostic<()>` (the
//! default).
//!
//! # The file tag (ADR 0005, option (c), declined)
//!
//! The file a diagnostic belongs to stays **outside** the record: every
//! multi-file surface tags its results `(path, Diagnostic<_>)` — the shape
//! the driver's compilation structs already used, now shared by `.ifml`
//! too. The record holds a byte span only, so the span's coordinate system
//! is unambiguous: it indexes the source the tag names, never a record
//! field that could disagree with it.
//!
//! # Secondary labels (pherolang#369)
//!
//! `span` + `message` stay the diagnostic's **primary** locus (and its sort
//! key). [`Diagnostic::labels`] adds any number of **secondary** spans in
//! the same source, each with its own text — "declared here", "first
//! defined here" — rendered as extra ariadne labels and published as
//! same-document LSP `relatedInformation`. A label is a byte span in the
//! file the tag names, exactly like the primary span, so the file stays
//! outside the record; cross-file related diagnostics are a separate,
//! deliberately deferred design (they would need a path in the record,
//! which option (c) declined).

//!
//! # Suggested renames
//!
//! [`Diagnostic::with_suggestion`] is the one way an unknown-name
//! diagnostic gains a did-you-mean: it writes the help line and records the
//! [`Rename`] behind it, so an editor offers the fix without reading prose.

use phero_parser::Span;

use crate::{Rename, Severity};

/// A secondary location of a [`Diagnostic`]: a byte span in the same
/// source as the primary span, with the text shown at it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    /// The byte span the label points at.
    pub span: Span,
    /// What the label says about that span ("first declared here").
    pub text: String,
}

/// A single compiler diagnostic: a severity, a message, an optional span,
/// an optional help hint, and an optional machine-readable code.
///
/// `C` is the surface's code payload — see the module docs for why it is a
/// parameter and not a field of this crate's own vocabulary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic<C = ()> {
    /// How severe the diagnostic is.
    pub severity: Severity,
    /// Human-readable description of the problem.
    pub message: String,
    /// Byte span the diagnostic refers to, if any. The span indexes the
    /// source the result's `(path, Diagnostic)` tag names.
    pub span: Option<Span>,
    /// Optional actionable hint shown below the report.
    pub help: Option<String>,
    /// Optional machine-readable code for structured tooling (LSP quick
    /// fixes and stable printing). Absent unless explicitly attached.
    pub code: Option<C>,
    /// Secondary locations in the same source, in attachment order. Empty
    /// unless explicitly attached ([`Diagnostic::with_label`]).
    pub labels: Vec<Label>,
    /// The rename that would fix the diagnostic, when the unknown name is a
    /// plausible typo of a declared one. The help text (or, for an
    /// expression error, the message) already says it in words.
    pub rename: Option<Rename>,
}

impl<C> Diagnostic<C> {
    /// Creates a diagnostic of the given severity.
    pub fn new(severity: Severity, message: impl Into<String>, span: Option<Span>) -> Self {
        Self {
            severity,
            message: message.into(),
            span,
            help: None,
            code: None,
            labels: Vec::new(),
            rename: None,
        }
    }

    /// Creates an error diagnostic.
    pub fn error(message: impl Into<String>, span: Option<Span>) -> Self {
        Self::new(Severity::Error, message, span)
    }

    /// Creates a warning diagnostic.
    pub fn warning(message: impl Into<String>, span: Option<Span>) -> Self {
        Self::new(Severity::Warning, message, span)
    }

    /// Creates a hint diagnostic ([`Severity::Hint`]).
    pub fn hint(message: impl Into<String>, span: Option<Span>) -> Self {
        Self::new(Severity::Hint, message, span)
    }

    /// Attaches a secondary label: `span` in the same source, shown with
    /// `text`.
    pub fn with_label(mut self, span: Span, text: impl Into<String>) -> Self {
        self.labels.push(Label {
            span,
            text: text.into(),
        });
        self
    }

    /// Attaches a help hint to this diagnostic.
    pub fn with_help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }

    /// Leads the message with its registered numeric code (`E0303 unknown
    /// type …`), the driver's numeric-code convention: its `code` field
    /// carries the payload codes, and [`crate::leading_code`] reads this one
    /// back. `code` is a constant of this registry.
    pub fn numbered(mut self, code: &'static str) -> Self {
        debug_assert!(
            crate::lookup(code).is_some() && crate::leading_code(&self.message).is_none(),
            "one registered code per message: {code} on {:?}",
            self.message
        );
        self.message = format!("{code} {}", self.message);
        self
    }

    /// [`Diagnostic::numbered`] for a message another crate wrote: one that
    /// already leads with a registered code (a parser error naming the rule
    /// it refused, `E0379 …`) keeps it.
    pub fn numbered_unless_led(self, code: &'static str) -> Self {
        if crate::leading_code(&self.message).is_some() {
            self
        } else {
            self.numbered(code)
        }
    }

    /// Suggests the declared name closest to the unknown name `written`
    /// ([`Rename::closest`]): the help becomes `did you mean '<name>'?` and
    /// the rename is recorded for the editor. With no plausible candidate
    /// the diagnostic is unchanged, so attach the exhaustive help first.
    pub fn with_suggestion<I>(self, written: &str, declared: I) -> Self
    where
        I: IntoIterator,
        I::Item: AsRef<str>,
    {
        self.suggesting(Rename::closest(written, declared))
    }

    /// [`Diagnostic::with_suggestion`] over an already computed rename.
    pub fn suggesting(mut self, rename: Option<Rename>) -> Self {
        if let Some(rename) = rename {
            self.help = Some(format!("did you mean '{}'?", rename.to));
            self.rename = Some(rename);
        }
        self
    }

    /// Records a rename whose words the message or help already carries.
    pub fn with_rename(mut self, rename: Option<Rename>) -> Self {
        self.rename = rename;
        self
    }

    /// Attaches a machine-readable code to this diagnostic.
    pub fn with_code(mut self, code: C) -> Self {
        self.code = Some(code);
        self
    }

    /// `true` when the severity is [`Severity::Error`].
    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }
}

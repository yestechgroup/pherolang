//! The registry's honesty tests: lookup completeness, code uniqueness,
//! band-range containment, ledger next-free pointers, and the generated
//! `docs/DIAGNOSTICS.md` golden. Regenerate the doc with
//! `PHERO_UPDATE_FIXTURES=1 cargo test -p phero-diagnostics`.

use std::collections::BTreeSet;
use std::path::Path;

use phero_diagnostics::{all, ledger, lookup, render_markdown, Severity};

/// Splits a numeric code into its letter prefix and number
/// (`"E0104"` → `("E", 104)`); `None` for camelCase names.
fn parse_code(code: &str) -> Option<(&str, u32)> {
    let digits = code
        .rfind(|c: char| !c.is_ascii_digit())
        .map_or(0, |index| index + 1);
    let (prefix, number) = code.split_at(digits);
    if prefix.is_empty() || number.is_empty() {
        return None;
    }
    Some((prefix, number.parse().ok()?))
}

/// Parses a numeric band range (`"E0001–E0099"` → `("E", 1, 99)`);
/// `None` for the camelCase band, whose range is a name.
fn parse_range(range: &str) -> Option<(&str, u32, u32)> {
    let (low, high) = range.split_once('–')?;
    let (low_prefix, low_number) = parse_code(low)?;
    let (high_prefix, high_number) = parse_code(high)?;
    if low_prefix != high_prefix {
        return None;
    }
    Some((low_prefix, low_number, high_number))
}

#[test]
fn lookup_returns_the_registered_entry() {
    for entry in all() {
        assert_eq!(lookup(entry.code), Some(entry), "{}", entry.code);
    }
    assert_eq!(lookup("E9999"), None);
    let attribute = lookup("attributeWithClassType").expect("the driver scheme is registered");
    assert_eq!(attribute.band, phero_diagnostics::driver::DRIVER_BAND);
}

#[test]
fn registry_codes_are_unique_and_within_band_ranges() {
    let mut seen = BTreeSet::new();
    for entry in all() {
        assert!(seen.insert(entry.code), "duplicate code {}", entry.code);
        let band = ledger()
            .iter()
            .find(|band| band.id == entry.band)
            .unwrap_or_else(|| panic!("entry {} names no registered band", entry.code));
        if let Some((prefix, low, high)) = parse_range(band.range) {
            let (code_prefix, number) =
                parse_code(entry.code).unwrap_or_else(|| panic!("{} must be numeric", entry.code));
            assert_eq!(code_prefix, prefix, "{} outside its band", entry.code);
            assert!(
                (low..=high).contains(&number),
                "{} outside {}",
                entry.code,
                band.range
            );
        } else {
            assert_eq!(
                band.id,
                phero_diagnostics::driver::DRIVER_BAND,
                "camelCase names ride in the driver band"
            );
        }
    }
}

#[test]
fn ledger_next_free_pointers_are_correct() {
    for band in ledger() {
        let Some((prefix, low, _high)) = parse_range(band.range) else {
            continue;
        };
        let width = band
            .range
            .split_once('–')
            .map_or(4, |(low, _)| low.len() - prefix.len());
        let highest = all()
            .iter()
            .filter_map(|entry| {
                let (code_prefix, number) = parse_code(entry.code)?;
                (entry.band == band.id && code_prefix == prefix).then_some(number)
            })
            .max();
        let expected = match highest {
            Some(number) => format!("{prefix}{:0width$}", number + 1, width = width),
            None => format!("{prefix}{:0width$}", low, width = width),
        };
        assert_eq!(band.next_free, expected, "band {}", band.id);
    }
    let lints = ledger()
        .iter()
        .find(|band| band.id == phero_diagnostics::ifml_lints::LINTS_BAND)
        .expect("the lints band is in the ledger");
    assert_eq!(lints.next_free, "W0155");
}

#[test]
fn entries_are_internally_consistent() {
    assert!(!all().is_empty(), "the registry is not empty");
    for entry in all() {
        let band = ledger()
            .iter()
            .find(|band| band.id == entry.band)
            .expect("every entry names a registered band");
        assert!(
            band.severity_note
                .split(", ")
                .any(|class| class == entry.severity.as_str()),
            "{}'s class `{}` is one its band `{}` declares ({})",
            entry.code,
            entry.severity,
            band.id,
            band.severity_note
        );
        assert!(!entry.title.is_empty(), "{} has a title", entry.code);
        assert!(!entry.meaning.is_empty(), "{} has a meaning", entry.code);
        assert!(!entry.fix.is_empty(), "{} has a fix", entry.code);
    }
}

#[test]
fn docs_urls_land_on_unique_generated_anchors() {
    // The anchor is the lowercased code, so two codes differing only by
    // case would share a row link: the registry must never allow that.
    let mut anchors = BTreeSet::new();
    let rendered = render_markdown();
    for entry in all() {
        let anchor = entry.anchor();
        assert!(
            anchors.insert(anchor.clone()),
            "{} shares anchor `{anchor}`",
            entry.code
        );
        assert!(
            rendered.contains(&format!("<a id=\"{anchor}\"></a>`{}`", entry.code)),
            "{}'s row carries its anchor",
            entry.code
        );
        assert_eq!(
            entry.docs_url(),
            format!("{}#{anchor}", phero_diagnostics::DOCS_BASE_URL)
        );
        assert_eq!(
            phero_diagnostics::docs_url(entry.code).as_deref(),
            Some(entry.docs_url().as_str())
        );
    }
    assert_eq!(phero_diagnostics::docs_url("NOPE9999"), None);
}

#[test]
fn severity_classes_name_themselves() {
    assert_eq!(
        [Severity::Error, Severity::Warning, Severity::Hint].map(Severity::as_str),
        ["error", "warning", "hint"]
    );
    assert!(Severity::Error.is_error());
    assert!(!Severity::Hint.is_error() && !Severity::Warning.is_error());
}

#[test]
fn retired_codes_are_unknown() {
    // E0387 was `E_DEPRECATED_EXTEND`, the `extend`-alias deprecation
    // warning. The alias was removed from the grammar in 0.5 (DF4, issue
    // pherolang#359, #327), so the code burned with it: lookup reports an
    // unknown code and the number is reserved against reuse
    // (`crates/phero-diagnostics/src/ddd.rs`).
    assert!(lookup("E0387").is_none());
}

#[test]
fn docs_file_matches_the_registry() {
    let rendered = render_markdown();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/DIAGNOSTICS.md");
    if std::env::var("PHERO_UPDATE_FIXTURES").is_ok() {
        std::fs::write(&path, rendered).expect("write docs/DIAGNOSTICS.md");
        return;
    }
    let on_disk = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("missing {}: {error}", path.display()));
    assert_eq!(rendered, on_disk, "regenerate with PHERO_UPDATE_FIXTURES=1");
}

#[test]
fn a_message_leads_with_a_registered_numeric_code_or_none() {
    let code = |message| phero_diagnostics::leading_code(message).map(|entry| entry.code);
    assert_eq!(code("E0209 decision table was not provided"), Some("E0209"));
    assert_eq!(code("X0006 dead action"), Some("X0006"));
    // Not at the front, not registered, and a payload name: no code.
    assert_eq!(code("the model reports E0209"), None);
    assert_eq!(code("E9999 no such code"), None);
    assert_eq!(code("attributeWithClassType is a payload code"), None);
    assert_eq!(code(""), None);
}

#[test]
fn a_numbered_message_leads_with_its_code_once() {
    use phero_diagnostics::domain::E_SYNTAX_ERROR;
    let numbered = |message: &str| {
        phero_diagnostics::Diagnostic::<()>::error(message, None)
            .numbered_unless_led(E_SYNTAX_ERROR)
            .message
    };
    assert_eq!(numbered("expected `}`"), "E0302 expected `}`");
    // The parser names the rule it refused; the code stays its own.
    assert_eq!(numbered("E0379 two boundaries"), "E0379 two boundaries");
}

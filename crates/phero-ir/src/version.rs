//! The one strict `MAJOR.MINOR.PATCH` reading every versioned artifact
//! shares — `.dmn` version pins, `.cmmn` case versions (CM7), and `.evt`
//! event versions (pherolang#462) — so a version the compiler accepts is a
//! version every compatibility check can compare.

/// Parses a **strict** `X.Y.Z` version: three non-empty dot-separated
/// parts of ASCII digits only. Anything else — `draft-3`, `1.5`,
/// `1.5.0-beta`, `+1.0.0` — is no usable version.
///
/// ```
/// assert_eq!(phero_ir::version::strict_version("1.10.0"), Some((1, 10, 0)));
/// assert_eq!(phero_ir::version::strict_version("1.5"), None);
/// assert_eq!(phero_ir::version::strict_version("1.5.0-beta"), None);
/// ```
pub fn strict_version(text: &str) -> Option<(u64, u64, u64)> {
    let mut parts = text.split('.');
    let mut next = || {
        let part = parts.next()?;
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        part.parse::<u64>().ok()
    };
    let version = (next()?, next()?, next()?);
    parts.next().is_none().then_some(version)
}

/// Renders a parsed version back as `X.Y.Z`.
pub fn format_version((major, minor, patch): (u64, u64, u64)) -> String {
    format!("{major}.{minor}.{patch}")
}

/// Parses a **strict** ISO-8601 calendar date `YYYY-MM-DD` (real month
/// lengths, real leap years) — the reading a `.dmn` model's `effective`
/// metadata must satisfy when an `invokes ... effective <field>` selection
/// joins against it (pherolang#512). The tuple orders as the date does.
///
/// ```
/// assert_eq!(phero_ir::version::iso_date("2026-04-01"), Some((2026, 4, 1)));
/// assert_eq!(phero_ir::version::iso_date("2025-02-29"), None);
/// assert_eq!(phero_ir::version::iso_date("1 April 2026"), None);
/// ```
pub fn iso_date(text: &str) -> Option<(u32, u32, u32)> {
    let bytes = text.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    if !bytes
        .iter()
        .enumerate()
        .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit())
    {
        return None;
    }
    let year: u32 = text[..4].parse().ok()?;
    let month: u32 = text[5..7].parse().ok()?;
    let day: u32 = text[8..10].parse().ok()?;
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    (1..=days).contains(&day).then_some((year, month, day))
}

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

//! Integration tests for machine-readable diagnostic codes: the flagship
//! "feature has class type" diagnostic carries a structured code, other
//! diagnostics leave it empty, and codes serialize for LSP data payloads.

use phero_driver::{compile_str, render, DiagnosticCode};

#[test]
fn class_typed_attribute_carries_a_structured_code() {
    let source = "package demo\nclass Book { String t }\nclass Shelf { Book oops }";
    let compilation = compile_str("shelf.mox", source, &phero_driver::DomainImports::default());
    let error = compilation
        .diagnostics
        .iter()
        .find(|d| d.message.contains("has class type"))
        .expect("flagship diagnostic");
    // The offending type reference `Book` on the Shelf line, for quick fixes.
    let (type_start, _) = source
        .match_indices("Book")
        .nth(1)
        .expect("second Book occurrence");
    assert_eq!(
        error.code,
        Some(DiagnosticCode::AttributeWithClassType {
            feature: "oops".to_string(),
            class: "Book".to_string(),
            type_span: (type_start..type_start + "Book".len()).into(),
        })
    );
    // The diagnostic's own span is the offending type reference too.
    assert_eq!(
        error.span,
        Some((type_start..type_start + "Book".len()).into())
    );
}

#[test]
fn diagnostics_without_codes_default_to_none() {
    let compilation = compile_str(
        "x.mox",
        "package p\n\nclass C { Mystery f }",
        &phero_driver::DomainImports::default(),
    );
    let unknown = compilation
        .diagnostics
        .iter()
        .find(|d| d.message == "E0303 unknown type 'Mystery'")
        .expect("unknown-type diagnostic");
    assert_eq!(unknown.code, None);
}

#[test]
fn diagnostic_codes_serialize_to_camel_case_with_the_type_span() {
    let code = DiagnosticCode::AttributeWithClassType {
        feature: "oops".to_string(),
        class: "Book".to_string(),
        type_span: (10..14).into(),
    };
    let json = serde_json::to_value(&code).expect("serialize");
    assert_eq!(
        json,
        serde_json::json!({ "attributeWithClassType": {
            "feature": "oops",
            "class": "Book",
            "typeSpan": [10, 14],
        } })
    );
}

#[test]
fn rendering_is_unaffected_by_codes() {
    let source = "package demo\nclass Book { String t }\nclass Shelf { Book oops }";
    let compilation = compile_str("shelf.mox", source, &phero_driver::DomainImports::default());
    let rendered = render("shelf.mox", source, &compilation.diagnostics);
    assert!(rendered.contains("has class type"));
    assert!(rendered.contains("did you mean `contains Book[..] oops`"));
}

#[test]
fn codes_expose_a_stable_lsp_name() {
    let code = DiagnosticCode::AttributeWithClassType {
        feature: "oops".to_string(),
        class: "Book".to_string(),
        type_span: (10..14).into(),
    };
    assert_eq!(code.name(), "attributeWithClassType");
}

/// The end of the bracket opened at `open`, one past its match. String
/// literals and line comments are skipped, so a bracket in a message does
/// not count.
fn closing(text: &str, open: usize) -> usize {
    let bytes = text.as_bytes();
    let (mut at, mut depth) = (open, 0usize);
    while at < bytes.len() {
        match bytes[at] {
            b'"' => {
                at += 1;
                while bytes[at] != b'"' {
                    at += if bytes[at] == b'\\' { 2 } else { 1 };
                }
            }
            b'/' if bytes[at + 1] == b'/' => {
                at += text[at..].find('\n').expect("a comment line ends");
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth == 0 {
                    return at + 1;
                }
            }
            _ => {}
        }
        at += 1;
    }
    panic!("unbalanced brackets from byte {open}");
}

fn rust_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read a source directory") {
        let path = entry.expect("read a directory entry").path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            out.push(path);
        }
    }
}

/// Every diagnostic the driver builds names a registered code: `.numbered(…)`
/// right after the constructor, a registry constant or `{code}` in its
/// message, or a payload `.with_code(…)` on the same expression.
#[test]
fn every_driver_diagnostic_is_built_with_a_code() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&root, &mut files);
    files.sort();
    let (mut seen, mut uncoded) = (0usize, Vec::new());
    for file in files {
        let text = std::fs::read_to_string(&file).expect("read a source file");
        let text = text
            .split("#[cfg(test)]\nmod tests {")
            .next()
            .unwrap_or_default();
        for constructor in [
            "Diagnostic::error(",
            "Diagnostic::warning(",
            "Diagnostic::hint(",
        ] {
            for (start, _) in text.match_indices(constructor) {
                let end = closing(text, start + constructor.len() - 1);
                let arguments = &text[start..end];
                let mut chain = end;
                let mut coded = arguments.contains("{code}")
                    || ["E_", "W_", "X_"].iter().any(|prefix| {
                        arguments.match_indices(prefix).any(|(at, _)| {
                            !arguments[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_')
                        })
                    });
                // The builder chain: `.name(…)` calls after the constructor.
                while !coded {
                    let rest = text[chain..].trim_start();
                    let Some(call) = rest.strip_prefix('.') else {
                        break;
                    };
                    coded = call.starts_with("numbered") || call.starts_with("with_code(");
                    let Some(open) = call.find('(') else { break };
                    let offset = text.len() - call.len() + open;
                    chain = closing(text, offset);
                }
                seen += 1;
                if !coded {
                    let line = text[..start].matches('\n').count() + 1;
                    uncoded.push(format!("{}:{line}", file.display()));
                }
            }
        }
    }
    assert!(seen > 300, "the scan reads the driver's sources: {seen}");
    assert!(
        uncoded.is_empty(),
        "allocate a code in phero-diagnostics and lead the message with it \
         (`.numbered(E_…)`):\n{}",
        uncoded.join("\n")
    );
}

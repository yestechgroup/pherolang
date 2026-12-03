//! Hover rendering: turns a navigation-index
//! [`Definition`](phero_driver::navigation::Definition) into markdown.

use phero_driver::navigation::{DefId, FeatureSymbolKind, NavigationIndex, SymbolKind};
use phero_highlight::{metadata_for, Surface};

/// The repository-relative URL prefix every provenance footer links into.
const DOCS_URL_PREFIX: &str = "https://github.com/yestechgroup/pherolang/blob/main/";

/// Where a hover's definition lives: its surface and the file it was
/// declared in.
#[derive(Debug, Clone, Copy)]
pub struct HoverProvenance<'a> {
    /// The surface the definition belongs to (selects the docs page).
    pub surface: Surface,
    /// The declaring file, as the editor should show it.
    pub file: &'a str,
}

/// Renders the hover markdown for the definition `def_id` of `index`.
/// Shapes (see the tests for the exact contract):
///
/// * `**class Book**` / `**class Shelf**` + `\nextends Base, Other`
/// * `**interface Named**`, `**enum Mood**`, `**datatype Date**`,
///   `**vocabulary Currency**`; a datatype carrying Tier 1 bodies appends
///   e.g. `\ncreate [rust], convert [rust]` (only what is present)
/// * features: `**books**: Book[]` plus a kind line, e.g.
///   `contains — opposite: `library`` / `refers — opposite: `books`` /
///   `container` / `attribute` / `derived`; features carrying the
///   `id`/`readonly` modifiers prefix the kind line with `[id]`/`[readonly]`
///   tags, e.g. `[id] [readonly] attribute`
/// * operations: body-less ops render `**find**: Book\nop (abstract)`; ops
///   with target-tagged bodies render the full signature plus the target
///   list, e.g. `**getBook**(title: String) -> Book\n[rust] operation`
/// * enum literals: `**Mystery** = 0 (BookCategory)`
/// * a declaration carrying a doc comment appends its description as a
///   final paragraph: `\n\n<description>`
///
/// No provenance footer: this is the surface-agnostic rendering. See
/// [`hover_markdown_with`].
pub fn hover_markdown(index: &NavigationIndex, def_id: DefId) -> String {
    render_hover(index, def_id, None, HoverContext::default())
}

/// Renders [`hover_markdown`]'s markdown plus the provenance footer naming
/// the definition's surface, file, and documentation page:
///
/// `` \n\n`.actor` · `app.actor` · [Authorisation](<docs URL>) ``
pub fn hover_markdown_with(
    index: &NavigationIndex,
    def_id: DefId,
    provenance: HoverProvenance<'_>,
) -> String {
    render_hover(index, def_id, Some(provenance), HoverContext::default())
}

/// What the host knows beyond the navigation index (ST7, pherolang#493):
/// the document text an `expr` body is sliced from, and fact lines read
/// from other artifacts (a design's invariants on the class).
#[derive(Debug, Clone, Copy, Default)]
pub struct HoverContext<'a> {
    /// The text the index was built from; `None` renders no `expr` body.
    pub source: Option<&'a str>,
    /// Lines that follow the kind line, verbatim.
    pub facts: &'a [String],
}

/// [`hover_markdown_with`] plus the host context: an operation's or derived
/// feature's `expr` body as a fenced block, and the context's fact lines
/// after the kind line:
///
/// `**needsRefund**: boolean\nderived\n\n```mox\nrefundCents > 0\n``` `
pub fn hover_markdown_in(
    index: &NavigationIndex,
    def_id: DefId,
    provenance: HoverProvenance<'_>,
    context: HoverContext<'_>,
) -> String {
    render_hover(index, def_id, Some(provenance), context)
}

/// The one renderer: the base shape, the context's facts and `expr` body,
/// the doc paragraph when present, and — only when the caller knows where
/// the definition lives — the provenance footer.
fn render_hover(
    index: &NavigationIndex,
    def_id: DefId,
    provenance: Option<HoverProvenance<'_>>,
    context: HoverContext<'_>,
) -> String {
    let definition = index.definition(def_id);
    let mut out = hover_base_markdown(index, definition);
    for fact in context.facts {
        out.push('\n');
        out.push_str(fact);
    }
    if let (Some(source), Some(span)) = (context.source, definition.expr_body_span) {
        if let Some(body) = expr_body(source, span) {
            out.push_str("\n\n```mox\n");
            out.push_str(&body);
            out.push_str("\n```");
        }
    }
    if let Some(doc) = &definition.doc {
        out.push_str("\n\n");
        out.push_str(doc);
    }
    if let Some(provenance) = provenance {
        out.push_str(&provenance_footer(provenance.surface, provenance.file));
    }
    out
}

/// The expression inside an `expr { … }` body's braces: trimmed, and with
/// the common indentation of its continuation lines removed. `None` when
/// the span does not slice the source (a stale index) or the body is empty.
fn expr_body(source: &str, span: phero_syntax::Span) -> Option<String> {
    let block = source.get(span.start..span.end)?;
    let inner = block.strip_prefix('{')?.strip_suffix('}')?.trim();
    if inner.is_empty() {
        return None;
    }
    let mut lines = inner.lines();
    let first = lines.next()?.to_string();
    let rest: Vec<&str> = lines.collect();
    let indent = rest
        .iter()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start().len())
        .min()
        .unwrap_or(0);
    let mut out = first;
    for line in rest {
        out.push('\n');
        out.push_str(line.get(indent..).unwrap_or(line.trim_start()));
    }
    Some(out)
}

/// The provenance footer appended to a hover: the surface id, the file, and
/// a link to the surface's documentation page.
pub(crate) fn provenance_footer(surface: Surface, file: &str) -> String {
    let metadata = metadata_for(surface);
    format!(
        "\n\n`.{id}` · `{file}` · [{display}]({DOCS_URL_PREFIX}{documentation})",
        id = metadata.id,
        display = metadata.display_name,
        documentation = metadata.documentation,
    )
}

/// The signature/kind rendering, without the doc-comment paragraph.
fn hover_base_markdown(
    index: &NavigationIndex,
    definition: &phero_driver::navigation::Definition,
) -> String {
    match definition.kind {
        SymbolKind::Class => match &definition.extends_text {
            Some(extends) => format!("**class {}**\nextends {extends}", definition.name),
            None => format!("**class {}**", definition.name),
        },
        SymbolKind::Interface => format!("**interface {}**", definition.name),
        SymbolKind::Enum => format!("**enum {}**", definition.name),
        SymbolKind::Datatype => {
            let mut out = format!("**datatype {}**", definition.name);
            if !definition.create_targets.is_empty() {
                out.push_str(&format!(
                    "\ncreate [{}]",
                    definition.create_targets.join(", ")
                ));
            }
            if !definition.convert_targets.is_empty() {
                if !definition.create_targets.is_empty() {
                    out.push_str(", ");
                }
                out.push_str(&format!(
                    "convert [{}]",
                    definition.convert_targets.join(", ")
                ));
            }
            out
        }
        SymbolKind::Vocabulary => format!("**vocabulary {}**", definition.name),
        SymbolKind::Actors => format!("**actors {}**", definition.name),
        SymbolKind::EnumLiteral => {
            let value = definition.value_text.as_deref();
            let owner = definition
                .owner
                .map(|owner| index.definition(owner).name.as_str());
            match (value, owner) {
                (Some(value), Some(owner)) => {
                    format!("**{}** = {value} ({owner})", definition.name)
                }
                (_, Some(owner)) => format!("**{}** ({owner})", definition.name),
                _ => format!("**{}**", definition.name),
            }
        }
        SymbolKind::Feature(feature_kind) => {
            // Tier 1: an operation with target-tagged bodies shows its full
            // signature and the body targets; body-less operations stay the
            // abstract-hook shape.
            if feature_kind == FeatureSymbolKind::Operation && !definition.body_targets.is_empty() {
                return format!(
                    "**{name}**({params}) -> {type_}\n[{targets}] operation",
                    name = definition.name,
                    params = definition.params_text.as_deref().unwrap_or_default(),
                    type_ = definition.type_text.as_deref().unwrap_or_default(),
                    targets = definition.body_targets.join(", "),
                );
            }
            let mut out = format!("**{}**", definition.name);
            if let Some(type_text) = &definition.type_text {
                out.push_str(": ");
                out.push_str(type_text);
                if let Some(multiplicity_text) = &definition.multiplicity_text {
                    out.push_str(multiplicity_text);
                }
            }
            out.push('\n');
            // Modifier tags prefix the kind line, in canonical (`id` then
            // `readonly`) order regardless of source order.
            if definition.modifiers.is_id() {
                out.push_str("[id] ");
            }
            if definition.modifiers.is_read_only() {
                out.push_str("[readonly] ");
            }
            out.push_str(match feature_kind {
                FeatureSymbolKind::Attribute => "attribute",
                FeatureSymbolKind::Operation => "op (abstract)",
                FeatureSymbolKind::Derived => "derived",
                FeatureSymbolKind::Containment => "contains",
                FeatureSymbolKind::CrossReference => "refers",
                FeatureSymbolKind::Container => "container",
            });
            if let Some(opposite) = &definition.opposite_text {
                match feature_kind {
                    FeatureSymbolKind::Containment
                    | FeatureSymbolKind::CrossReference
                    | FeatureSymbolKind::Container => {
                        out.push_str(" — opposite: `");
                        out.push_str(opposite);
                        out.push('`');
                    }
                    _ => {}
                }
            }
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def_id_of(index: &NavigationIndex, name: &str) -> DefId {
        index
            .definitions()
            .find(|(_, definition)| definition.name == name)
            .map(|(id, _)| id)
            .unwrap_or_else(|| panic!("no definition named '{name}'"))
    }

    fn hover_of(source: &str, name: &str) -> String {
        let index = NavigationIndex::build_or_empty(source);
        hover_markdown(&index, def_id_of(&index, name))
    }

    #[test]
    fn classes_render_with_optional_extends_clause() {
        assert_eq!(
            hover_of("package demo\n\nclass Book {}", "Book"),
            "**class Book**"
        );
        assert_eq!(
            hover_of(
                "package demo\n\nclass Base {}\nclass Shelf extends Base, Other {}",
                "Shelf"
            ),
            "**class Shelf**\nextends Base, Other"
        );
    }

    #[test]
    fn other_top_level_kinds_render_with_their_keyword() {
        assert_eq!(
            hover_of("package demo\n\ninterface Named {}", "Named"),
            "**interface Named**"
        );
        assert_eq!(
            hover_of("package demo\n\nenum Mood { Happy = 0 }", "Mood"),
            "**enum Mood**"
        );
        assert_eq!(
            hover_of("package demo\n\ntype Date wraps opaque", "Date"),
            "**datatype Date**"
        );
        assert_eq!(
            hover_of(
                "package demo\n\nvocabulary Currency from \"iso:4217\" { key code }",
                "Currency"
            ),
            "**vocabulary Currency**"
        );
    }

    #[test]
    fn features_render_type_multiplicity_and_kind_line() {
        let source = "package demo\n\n\
            class Library {\n\
            \x20   String name\n\
            \x20   int[3] stars\n\
            \x20   contains Book[] books opposite library\n\
            \x20   refers Writer[] authors opposite books\n\
            \x20   container Room room opposite occupants\n\
            \x20   op Book find(String title)\n\
            \x20   derived String summary\n\
            }\n\n\
            class Book {}\nclass Writer {}\nclass Room {}\n";
        assert_eq!(hover_of(source, "name"), "**name**: String\nattribute");
        assert_eq!(hover_of(source, "stars"), "**stars**: int[3]\nattribute");
        assert_eq!(
            hover_of(source, "books"),
            "**books**: Book[]\ncontains — opposite: `library`"
        );
        assert_eq!(
            hover_of(source, "authors"),
            "**authors**: Writer[]\nrefers — opposite: `books`"
        );
        assert_eq!(
            hover_of(source, "room"),
            "**room**: Room\ncontainer — opposite: `occupants`"
        );
        assert_eq!(hover_of(source, "find"), "**find**: Book\nop (abstract)");
        assert_eq!(hover_of(source, "summary"), "**summary**: String\nderived");
    }

    #[test]
    fn containment_and_reference_without_opposite_show_a_plain_kind_line() {
        let source = "package demo\n\n\
            class Library {\n\
            \x20   contains Book[] books\n\
            \x20   refers Writer[] authors\n\
            }\n\n\
            class Book {}\nclass Writer {}\n";
        assert_eq!(hover_of(source, "books"), "**books**: Book[]\ncontains");
        assert_eq!(hover_of(source, "authors"), "**authors**: Writer[]\nrefers");
    }

    #[test]
    fn features_render_modifier_tags_before_the_kind_line() {
        let source = "package demo\n\n\
            class Person {\n\
            \x20   id String email\n\
            \x20   readonly String name\n\
            \x20   readonly id String handle\n\
            \x20   readonly op Book find(String title)\n\
            \x20   String plain\n\
            }\n\n\
            class Book {}\n";
        assert_eq!(
            hover_of(source, "email"),
            "**email**: String\n[id] attribute"
        );
        assert_eq!(
            hover_of(source, "name"),
            "**name**: String\n[readonly] attribute"
        );
        assert_eq!(
            hover_of(source, "handle"),
            "**handle**: String\n[id] [readonly] attribute"
        );
        assert_eq!(
            hover_of(source, "find"),
            "**find**: Book\n[readonly] op (abstract)"
        );
        // Unmodified features keep their exact previous rendering.
        assert_eq!(hover_of(source, "plain"), "**plain**: String\nattribute");
    }

    #[test]
    fn enum_literals_render_value_and_owner() {
        assert_eq!(
            hover_of(
                "package demo\n\nenum BookCategory { Mystery as \"M\" = 0 }",
                "Mystery"
            ),
            "**Mystery** = 0 (BookCategory)"
        );
        // A literal without an `=` clause has no value part.
        assert_eq!(
            hover_of("package demo\n\nenum Mood { Happy }", "Happy"),
            "**Happy** (Mood)"
        );
    }

    // --- Tier 1: operations with bodies and datatype create/convert ----------

    #[test]
    fn operations_with_bodies_show_signature_and_targets() {
        let source = "package demo\n\n\
            class Library {\n\
            \x20   op Book getBook(String title) {\n\
            \x20       rust { books.iter().find_map(|b| { (b.title == title).then_some(*b) }) }\n\
            \x20   }\n\
            }\n\n\
            class Book {}\n";
        assert_eq!(
            hover_of(source, "getBook"),
            "**getBook**(title: String) -> Book\n[rust] operation"
        );
    }

    #[test]
    fn operations_with_multiple_bodies_list_all_targets() {
        let source = "package demo\n\n\
            class Library {\n\
            \x20   op Book get(String t) { rust { a } java { b } }\n\
            }\n\n\
            class Book {}\n";
        assert_eq!(
            hover_of(source, "get"),
            "**get**(t: String) -> Book\n[rust, java] operation"
        );
    }

    #[test]
    fn datatype_hover_appends_create_and_convert_targets() {
        let source = "package demo\n\n\
            type Date wraps opaque {\n\
            \x20   rust \"chrono::NaiveDate\"\n\
            \x20   create { rust { Date(it) } }\n\
            \x20   convert { rust { self.0.clone() } }\n\
            }";
        assert_eq!(
            hover_of(source, "Date"),
            "**datatype Date**\ncreate [rust], convert [rust]"
        );
    }

    #[test]
    fn doc_comments_append_a_description_paragraph() {
        assert_eq!(
            hover_of("package demo\n\n/// A book.\nclass Book {}", "Book"),
            "**class Book**\n\nA book."
        );
        assert_eq!(
            hover_of(
                "package demo\n\nclass Book {\n    /// The title.\n    id readonly String title\n}",
                "title"
            ),
            "**title**: String\n[id] [readonly] attribute\n\nThe title."
        );
        // Descriptions are absent when no doc comment exists — the existing
        // shapes above stay byte-identical.
        assert!(!hover_of("package demo\n\nclass Book {}", "Book").contains('\n'));
    }

    #[test]
    fn hover_markdown_without_provenance_carries_no_footer() {
        // The surface-agnostic rendering stays byte-for-byte what it was:
        // no file context, no docs link.
        let value = hover_of("package demo\n\n/// A book.\nclass Book {}", "Book");
        assert_eq!(value, "**class Book**\n\nA book.");
        assert!(!value.contains("github.com/yestechgroup/pherolang"));

        let index = NavigationIndex::build_or_empty("package demo\n\nclass Book {}");
        let value = hover_markdown(&index, def_id_of(&index, "Book"));
        assert_eq!(value, "**class Book**");
    }

    #[test]
    fn hover_markdown_with_provenance_appends_the_footer() {
        let index = NavigationIndex::build_or_empty("package demo\n\n/// A book.\nclass Book {}");
        let value = hover_markdown_with(
            &index,
            def_id_of(&index, "Book"),
            HoverProvenance {
                surface: Surface::Actor,
                file: "app.actor",
            },
        );
        assert_eq!(
            value,
            "**class Book**\n\nA book.\n\n`.actor` · `app.actor` · \
             [Authorisation](https://github.com/yestechgroup/pherolang/blob/main/docs/LANGUAGE.md)"
        );
        assert!(value.ends_with(&provenance_footer(Surface::Actor, "app.actor")));
    }

    #[test]
    fn provenance_footer_names_the_surface_file_and_docs_page() {
        assert_eq!(
            provenance_footer(Surface::Ifml, "lib/checkout.ifml"),
            "\n\n`.ifml` · `lib/checkout.ifml` · \
             [Interaction flow](https://github.com/yestechgroup/pherolang/blob/main/docs/IFML.md)"
        );
        // Every surface has a docs page, so no footer can render a dead link.
        for surface in Surface::ALL {
            let footer = provenance_footer(surface, "model.file");
            assert!(
                footer.contains("](https://github.com/yestechgroup/pherolang/blob/main/docs/"),
                "footers are markdown links: {footer}"
            );
            assert!(footer.contains(metadata_for(surface).documentation));
            assert!(footer.contains(surface.display_name()));
        }
    }

    #[test]
    fn datatype_hover_appends_only_what_is_present() {
        let source = "package demo\n\n\
            type Money wraps opaque {\n\
            \x20   create { csharp { new Money(it) } rust { Money(it) } }\n\
            }";
        assert_eq!(
            hover_of(source, "Money"),
            "**datatype Money**\ncreate [csharp, rust]"
        );

        // Without create/convert the hover is unchanged.
        assert_eq!(
            hover_of("package demo\n\ntype Bare wraps opaque", "Bare"),
            "**datatype Bare**"
        );
    }
}

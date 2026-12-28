//! Search lowering and the rule-11 binding subchecks: text fields,
//! filter/sort, and document fields.

use phero_diagnostics::ddd::{
    E_DOCUMENT_FORM_CONFLICT, E_DOCUMENT_REF, E_DOCUMENT_SOURCE_MISMATCH,
};
use phero_diagnostics::design::{
    E_DUPLICATE_DESIGN_NAME, E_ENTITY_DESIGN_REQUIRED, E_INVALID_DOCUMENT_EXPRESSION,
    E_INVALID_SEARCH_FIELD, E_INVALID_SEARCH_OPTION, E_INVALID_SEARCH_PAGINATION,
    E_SEARCH_WITHOUT_ENTITY,
};
use phero_ir::ddd::{
    Boost, DocumentField, Pagination, RankingStrategy, SearchDef, SearchField, SearchFilter,
    SearchSort,
};
use phero_syntax::ast as dsl;

use crate::diagnostic::Diagnostic;
use crate::lower::{self, DomainPackage};

use super::dtos::DtoForm;
use super::*;

/// Rule 11 — the search→entity binding: the entity design must exist in
/// the search's own module. Deferred so a search may reference an entity
/// designed later in the file.
pub(crate) fn rule_11_bind_searches(
    search_bindings: &[SearchBindingCheck<'_>],
    entity_designs: &[EntityDesign],
) -> Vec<Diagnostic> {
    let mut local: Vec<Diagnostic> = Vec::new();
    for check in search_bindings {
        let designed_here = entity_designs.iter().any(|design| {
            design.package == check.package
                && design.class == check.class
                && design.module == check.module
        });
        if designed_here {
            continue;
        }
        let help = match entity_designs
            .iter()
            .find(|design| design.package == check.package && design.class == check.class)
        {
            Some(design) => format!(
                "'{0}' is designed as an entity in module '{1}'; move the search \
                 there, or drop that design",
                check.class, design.module
            ),
            None => format!(
                "add an `entity {0}` design to module '{1}' first",
                check.class, check.module
            ),
        };
        local.push(
            Diagnostic::error(
                format!(
                    "search '{}' targets '{}', which has no entity design in module '{}'",
                    check.search, check.class, check.module
                ),
                Some(check.entity.span),
            )
            .numbered(E_ENTITY_DESIGN_REQUIRED)
            .with_help(help),
        );
    }
    local
}
/// Stage 6 — one module's search projections (rule 11): the name is unique
/// application-wide, the entity line resolves like a design target and
/// queues the same-module binding check, members resolve against the
/// entity class's features, document expressions type-check with the
/// entity as `self`, and the capability queue feeds rule 10. Returns the
/// lowered searches and the stage's diagnostics.
#[allow(clippy::too_many_arguments)]
pub(crate) fn lower_module_searches<'a>(
    module: &'a dsl::DddModule,
    design_source: &str,
    packages: &[DomainPackage],
    base: Option<&str>,
    union: Option<&phero_ir::Model>,
    design_prep: &DesignPrep,
    registries: &mut Registries<'a>,
) -> (Vec<SearchDef>, Vec<Diagnostic>) {
    let mut local: Vec<Diagnostic> = Vec::new();
    let mut searches_out = Vec::new();
    for search in &module.searches {
        // Rule 2 — search names are unique application-wide.
        if registries
            .searches
            .iter()
            .any(|(name, _)| *name == search.name.text)
        {
            local.push(
                Diagnostic::error(
                    format!("duplicate search '{}'", search.name.text),
                    Some(search.name.span),
                )
                .numbered(E_DUPLICATE_DESIGN_NAME)
                .with_help(format!(
                    "'{}' is already declared in this application",
                    search.name.text
                )),
            );
        }

        // The entity line: required, resolving like a design target, and
        // bound to an entity design of the same module.
        let mut resolved_entity: Option<(String, String)> = None;
        match &search.entity {
            None => local.push(
                Diagnostic::error(
                    format!("search '{}' does not declare an entity", search.name.text),
                    Some(search.span),
                )
                .numbered(E_SEARCH_WITHOUT_ENTITY)
                .with_help("add `entity <Class>` to the search body"),
            ),
            Some(entity) => {
                let help = format!(
                    "the search '{}' in module '{}' must target a class declared \
                     in the imported domains",
                    search.name.text, module.name.text
                );
                let resolved = lower::resolve_ddd_class(
                    &dsl::TypeRef {
                        name: entity.clone(),
                        span: entity.span,
                    },
                    packages,
                    base,
                    &help,
                    &mut local,
                );
                if let Some((package, class)) = resolved {
                    registries.search_bindings.push(SearchBindingCheck {
                        search: &search.name.text,
                        module: &module.name.text,
                        package: package.clone(),
                        class: class.clone(),
                        entity,
                    });
                    resolved_entity = Some((package, class));
                }
            }
        }

        // Feature-level checks run only against a fully lowered union (a
        // failed domain may hide features; its diagnostics already block
        // the artifact). Inherited features resolve too.
        let entity_features = resolved_entity.as_ref().and_then(|(package, class)| {
            union
                .as_ref()
                .and_then(|union| class_features(union, package, class))
        });

        let mut search_out = SearchDef::new(
            search.name.text.clone(),
            search
                .entity
                .as_ref()
                .map(|entity| entity.full_name())
                .unwrap_or_default(),
        );
        search_out.description = search.doc.clone();
        // The resolved companion (DD1): the searched class. Absent only when
        // the entity line failed to resolve (the artifact drops).
        search_out.entity_ref =
            resolved_entity
                .as_ref()
                .map(|(package, class)| phero_ir::TypeRef::Class {
                    package: package.clone(),
                    name: class.clone(),
                });
        for capability in &search.capabilities {
            search_out.capabilities.push(capability.text.clone());
            registries.capability_checks.push(CapabilityCheck {
                context: format!("search '{}'", search.name.text),
                capability,
            });
        }

        // The named document boundary (DF3, issue pherolang#326): a
        // same-module mirror/projection DTO whose source is the search
        // entity. The artifact carries the reference only — the boundary's
        // members are the document shape.
        if let Some(document_ref) = &search.document_ref {
            if !search.document.is_empty() {
                local.push(
                    Diagnostic::error(
                        format!(
                            "{E_DOCUMENT_FORM_CONFLICT} search '{}' declares both an inline \
                             document block and a named document reference",
                            search.name.text
                        ),
                        Some(document_ref.span),
                    )
                    .with_help(
                        "keep `document DtoName;` or the inline `document { ... }` block, not both",
                    ),
                );
            } else {
                let name = document_ref.full_name();
                match design_prep.dtos.iter().find(|dto| dto.name == name) {
                    None => local.push(
                        Diagnostic::error(
                            format!(
                                "{E_DOCUMENT_REF} invalid document reference '{name}' in search \
                                 '{}': no dto design with that name",
                                search.name.text
                            ),
                            Some(document_ref.span),
                        )
                        .with_help(
                            "declare the boundary (`dto Name { ... }` or `dto Name from Source { ... }`) \
                             in this module, or use an inline `document { ... }` block",
                        ),
                    ),
                    Some(dto) if dto.module != module.name.text => local.push(
                        Diagnostic::error(
                            format!(
                                "{E_DOCUMENT_REF} invalid document reference '{name}' in search \
                                 '{}': the dto is declared in module '{}', not '{}'",
                                search.name.text, dto.module, module.name.text
                            ),
                            Some(document_ref.span),
                        )
                        .with_help("a search document boundary must be declared in the search's own module"),
                    ),
                    Some(dto) if dto.form == DtoForm::Standalone || dto.source.is_none() => {
                        local.push(
                            Diagnostic::error(
                                format!(
                                    "{E_DOCUMENT_REF} invalid document reference '{name}' in search \
                                     '{}': a standalone dto has no source class",
                                    search.name.text
                                ),
                                Some(document_ref.span),
                            )
                            .with_help(
                                "a document boundary is a mirror or projection of the search entity, \
                                 not a source-less transport shape",
                            ),
                        )
                    }
                    Some(dto) => {
                        if let (Some(source), Some(entity)) = (&dto.source, &resolved_entity) {
                            if source != entity {
                                local.push(
                                    Diagnostic::error(
                                        format!(
                                            "{E_DOCUMENT_SOURCE_MISMATCH} document reference \
                                             '{name}' of search '{}' projects '{}.{}', but the \
                                             search targets '{}.{}'",
                                            search.name.text, source.0, source.1, entity.0, entity.1
                                        ),
                                        Some(document_ref.span),
                                    )
                                    .with_help(
                                        "name a boundary projected from the search's entity, or use \
                                         an inline `document { ... }` block",
                                    ),
                                );
                            } else {
                                search_out.document_ref =
                                    Some(phero_ir::ddd::DddTypeRef::Dto { dto: name.clone() });
                            }
                        }
                    }
                }
            }
        }

        if let Some(features) = entity_features {
            let union = union.as_ref().expect("checked above");
            let (text, stage_diags) =
                rule_11_search_text_fields(search, &features, union, &search_out.entity);
            local.extend(stage_diags);
            search_out.text = text;
            let (filters, sort, stage_diags) =
                rule_11_search_filter_sort(search, &features, &search_out.entity);
            local.extend(stage_diags);
            search_out.filters = filters;
            search_out.sort = sort;
            let (document, stage_diags) = rule_11_search_document_fields(
                search,
                resolved_entity.as_ref(),
                union,
                design_source,
            );
            local.extend(stage_diags);
            search_out.document = document;
        }

        // Ranking, analyzer, and pagination lower as authored; the
        // value-range rules are validation, not rewriting.
        search_out.ranking = search.ranking.as_ref().map(|ranking| match ranking {
            dsl::DddRanking::Bm25 => RankingStrategy::Bm25,
            dsl::DddRanking::TfIdf => RankingStrategy::TfIdf,
            dsl::DddRanking::Exact => RankingStrategy::Exact,
            dsl::DddRanking::Custom(name) => RankingStrategy::Custom(name.clone()),
        });
        search_out.analyzer = search.analyzer.clone();
        if let Some(pagination) = &search.pagination {
            for (value, label) in [(pagination.limit, "limit"), (pagination.max, "max")] {
                if value.is_some_and(|value| value < 1) {
                    local.push(
                        Diagnostic::error(
                            format!("pagination {label} must be at least 1"),
                            Some(pagination.span),
                        )
                        .numbered(E_INVALID_SEARCH_PAGINATION),
                    );
                }
            }
            if let (Some(limit), Some(max)) = (pagination.limit, pagination.max) {
                if limit > max {
                    local.push(
                        Diagnostic::error(
                            format!("pagination limit {limit} exceeds the max {max}"),
                            Some(pagination.span),
                        )
                        .numbered(E_INVALID_SEARCH_PAGINATION),
                    );
                }
            }
            search_out.pagination = Some(Pagination {
                limit: pagination.limit.map(|value| value.max(0) as u32),
                max_limit: pagination.max.map(|value| value.max(0) as u32),
                cursor: pagination.cursor,
            });
        }

        if !registries
            .searches
            .iter()
            .any(|(name, _)| *name == search.name.text)
        {
            registries.searches.push((
                search.name.text.clone(),
                SearchEntry {
                    module: module.name.text.clone(),
                },
            ));
        }
        searches_out.push(search_out);
    }
    (searches_out, local)
}
/// Rule 11 — text fields: a direct, text-like feature of the entity, with
/// a boost of at least 1 and a non-empty analyzer. `union` is the fully
/// lowered union the features were read from (guaranteed by the caller).
fn rule_11_search_text_fields(
    search: &dsl::DddSearch,
    features: &[&phero_ir::Feature],
    union: &phero_ir::Model,
    entity: &str,
) -> (Vec<SearchField>, Vec<Diagnostic>) {
    let mut local: Vec<Diagnostic> = Vec::new();
    let mut fields = Vec::new();
    for field in &search.text {
        let Some(name) = single_segment(&field.property) else {
            local.push(
                Diagnostic::error(
                    format!(
                        "text field '{}' must name a feature of '{}' directly",
                        field.property.full_name(),
                        entity
                    ),
                    Some(field.property.span),
                )
                .numbered(E_INVALID_SEARCH_FIELD)
                .with_help("path projections are not carried by the artifact"),
            );
            continue;
        };
        let Some(feature) = features.iter().find(|f| f.name == name) else {
            local.push(
                Diagnostic::error(
                    format!("unknown text field '{name}' on '{entity}'"),
                    Some(field.property.span),
                )
                .numbered(E_INVALID_SEARCH_FIELD)
                .with_help(format!("'{entity}' declares: {}", feature_list(features)))
                .with_suggestion(name, features.iter().map(|feature| &feature.name)),
            );
            continue;
        };
        if !text_indexable(&feature.type_, union) {
            local.push(
                Diagnostic::error(
                    format!(
                        "text field '{name}' is not text-like; only string, \
                     enum, datatype, and text-keyed vocabulary features may \
                     be indexed"
                    ),
                    Some(field.property.span),
                )
                .numbered(E_INVALID_SEARCH_FIELD),
            );
        }
        if let Some(boost) = field.boost {
            if boost < 1 {
                local.push(
                    Diagnostic::error(
                        format!("boost of text field '{name}' must be at least 1"),
                        Some(field.property.span),
                    )
                    .numbered(E_INVALID_SEARCH_OPTION),
                );
            }
        }
        if field
            .analyzer
            .as_ref()
            .is_some_and(|analyzer| analyzer.is_empty())
        {
            local.push(
                Diagnostic::error(
                    format!("analyzer of text field '{name}' must not be empty"),
                    Some(field.property.span),
                )
                .numbered(E_INVALID_SEARCH_OPTION),
            );
        }
        let mut field_out = SearchField::new(field.property.full_name());
        // The resolved companion (DD1): the indexed feature's declared type.
        field_out.type_ref = Some(feature.type_.clone());
        field_out.boost = field.boost.map(|boost| Boost::new(boost as f32));
        field_out.analyzer = field.analyzer.clone();
        fields.push(field_out);
    }
    (fields, local)
}
/// Rule 11 — filters and sorts: direct, non-class features of the entity.
fn rule_11_search_filter_sort(
    search: &dsl::DddSearch,
    features: &[&phero_ir::Feature],
    entity: &str,
) -> (Vec<SearchFilter>, Vec<SearchSort>, Vec<Diagnostic>) {
    let mut local: Vec<Diagnostic> = Vec::new();
    let mut filters = Vec::new();
    let mut sort = Vec::new();
    for (names, label, kind) in [
        (&search.filters, "filter", "filter"),
        (&search.sort, "sort", "sort"),
    ] {
        for property in names.iter() {
            let Some(name) = single_segment(property) else {
                local.push(
                    Diagnostic::error(
                        format!(
                            "{label} '{0}' must name a feature of '{1}' directly",
                            property.full_name(),
                            entity
                        ),
                        Some(property.span),
                    )
                    .numbered(E_INVALID_SEARCH_FIELD)
                    .with_help("path projections are not carried by the artifact"),
                );
                continue;
            };
            let Some(feature) = features.iter().find(|f| f.name == name) else {
                local.push(
                    Diagnostic::error(
                        format!("unknown {label} '{name}' on '{entity}'"),
                        Some(property.span),
                    )
                    .numbered(E_INVALID_SEARCH_FIELD)
                    .with_suggestion(name, features.iter().map(|feature| &feature.name)),
                );
                continue;
            };
            if matches!(
                feature.type_,
                phero_ir::TypeRef::Class { .. } | phero_ir::TypeRef::Interface { .. }
            ) {
                local.push(
                    Diagnostic::error(
                        format!(
                            "{kind} '{name}' is a class reference; only value \
                         features may {kind}"
                        ),
                        Some(property.span),
                    )
                    .numbered(E_INVALID_SEARCH_FIELD),
                );
                continue;
            }
            // The resolved companion (DD1): the filter/sort key's declared
            // feature type.
            match kind {
                "filter" => {
                    let mut filter = SearchFilter::new(property.full_name());
                    filter.type_ref = Some(feature.type_.clone());
                    filters.push(filter);
                }
                _ => {
                    let mut sort_key = SearchSort::new(property.full_name());
                    sort_key.type_ref = Some(feature.type_.clone());
                    sort.push(sort_key);
                }
            }
        }
    }
    (filters, sort, local)
}
/// Rule 11 — document entries: unique names, expressions parsed and
/// type-checked with the entity as `self` (any value type is legal; the
/// consumer decides the rendered form).
fn rule_11_search_document_fields(
    search: &dsl::DddSearch,
    resolved_entity: Option<&(String, String)>,
    union: &phero_ir::Model,
    design_source: &str,
) -> (Vec<DocumentField>, Vec<Diagnostic>) {
    let mut local: Vec<Diagnostic> = Vec::new();
    let mut document = Vec::new();
    let mut document_names: Vec<&str> = Vec::new();
    for entry in &search.document {
        // The shared projection AST also models a DTO's `name;` selection;
        // search syntax is assignment-only (the parser refuses the select
        // shorthand inside `document`), so anything else is unreachable.
        let dsl::DddProjectionMember::Assign { name, expr, .. } = entry else {
            continue;
        };
        if document_names.contains(&name.text.as_str()) {
            local.push(
                Diagnostic::error(
                    format!(
                        "duplicate document field '{}' in search '{}'",
                        name.text, search.name.text
                    ),
                    Some(name.span),
                )
                .numbered(E_DUPLICATE_DESIGN_NAME)
                .with_help("a document field is declared once per search"),
            );
        } else {
            document_names.push(&name.text);
        }
        let text = design_source[expr.start..expr.end].trim();
        let parsed = phero_expr::parse(text);
        for error in &parsed.errors {
            let start = expr.start.saturating_add(error.span.start).min(expr.end);
            let end = expr
                .start
                .saturating_add(error.span.end)
                .clamp(start, expr.end);
            local.push(
                Diagnostic::error(
                    format!(
                        "invalid document expression in field '{}': {}",
                        name.text, error.message
                    ),
                    Some((start..end).into()),
                )
                .numbered(E_INVALID_DOCUMENT_EXPRESSION),
            );
        }
        if let (Some(ast), Some((package, class))) = (&parsed.ast, resolved_entity) {
            let types = phero_expr::DomainTypes::from_model(union);
            let checker = phero_expr::TypeChecker::new(types).with_self(package, class);
            if let Err(errors) = checker.type_of(ast) {
                for error in errors {
                    let start = expr.start.saturating_add(error.span.start).min(expr.end);
                    let end = expr
                        .start
                        .saturating_add(error.span.end)
                        .clamp(start, expr.end);
                    local.push(
                        Diagnostic::error(
                            format!(
                                "invalid document expression in field '{}': {}",
                                name.text, error.message
                            ),
                            Some((start..end).into()),
                        )
                        .numbered(E_INVALID_DOCUMENT_EXPRESSION)
                        .with_rename(error.rename),
                    );
                }
            }
        }
        document.push(DocumentField::new(name.text.clone(), text.to_string()));
    }
    (document, local)
}
/// The single segment of a name that must reference a feature directly;
/// `None` for a multi-segment (path) reference.
fn single_segment(name: &dsl::QualifiedName) -> Option<&str> {
    match name.segments.as_slice() {
        [segment] => Some(segment.text.as_str()),
        _ => None,
    }
}
/// The comma-joined feature names of a class, for "did you mean" help.
fn feature_list(features: &[&phero_ir::Feature]) -> String {
    features
        .iter()
        .map(|feature| feature.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}
/// Whether a feature's type is text-like and may be indexed: the string
/// primitives, enums (literal names are text), datatypes (the string-family
/// default the constraint rules use), and vocabularies whose key facet is a
/// string primitive. Class references, numerics, booleans, and dates are
/// filter/sort facets, not indexed prose.
fn text_indexable(type_: &phero_ir::TypeRef, union: &phero_ir::Model) -> bool {
    match type_ {
        phero_ir::TypeRef::Primitive(primitive) => matches!(
            primitive,
            phero_ir::PrimitiveType::String | phero_ir::PrimitiveType::Char
        ),
        phero_ir::TypeRef::Enum { .. } => true,
        phero_ir::TypeRef::Datatype { .. } => true,
        phero_ir::TypeRef::Vocabulary { package, name } => union
            .packages
            .iter()
            .find(|candidate| candidate.name == *package)
            .and_then(|candidate| candidate.vocabularies.iter().find(|v| v.name == *name))
            .and_then(|vocabulary| {
                vocabulary
                    .facets
                    .iter()
                    .find(|facet| facet.name == vocabulary.key)
            })
            .is_some_and(|key| {
                matches!(
                    key.type_,
                    phero_ir::PrimitiveType::String | phero_ir::PrimitiveType::Char
                )
            }),
        phero_ir::TypeRef::Class { .. } | phero_ir::TypeRef::Interface { .. } => false,
    }
}

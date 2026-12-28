use std::fs;
use std::path::Path;

use super::cross_page::{check_language_coverage, check_template_drift};
use super::fences::check_fences;
use super::frontmatter::{split_frontmatter, FieldValue};
use super::glossary::{parse_glossary, Glossary, GlossaryTerm};
use super::prose::{check_history, check_terminology};
use super::structure::{check_headings, scan_structure};
use super::{analyze_page, collect_markdown, Finding};

const GOOD_OVERVIEW: &str = "---\n\
title: Test\n\
description: A test page.\n\
type: overview\n\
language: mox\n\
section: start\n\
order: 10\n\
status: stable\n\
docStatus: complete\n\
audience: [application developer]\n\
lastReviewed: 2026-11-21\n\
---\n\
# Test\n\
\n\
## What is it?\n\nText.\n\n\
## What problems does it solve?\n\nText.\n\n\
## Key capabilities\n\nText.\n\n\
## A simple example\n\nText.\n\n\
## How it fits into Phero Lang\n\nText.\n\n\
## Getting started\n\nText.\n\n\
## Further reading\n\nText.\n";

#[test]
fn frontmatter_parses_scalars_and_inline_lists() {
    let (fields, body, start) = split_frontmatter(GOOD_OVERVIEW).unwrap();
    assert_eq!(
        fields.get("title").and_then(FieldValue::scalar),
        Some("Test")
    );
    assert_eq!(
        fields.get("audience").and_then(FieldValue::list),
        Some(&["application developer".to_string()][..])
    );
    assert!(body.starts_with("# Test"));
    assert_eq!(start, 13);
}

#[test]
fn frontmatter_rejects_block_lists_and_duplicates() {
    let bad = "---\ntitle: A\n  nested: b\n---\n# A\n";
    assert!(split_frontmatter(bad).is_err());
    let duplicate = "---\ntitle: A\ntitle: B\n---\n# A\n";
    assert!(split_frontmatter(duplicate).is_err());
}

#[test]
fn overview_headings_must_match_exactly() {
    let mut findings = Vec::new();
    let structure = scan_structure(GOOD_OVERVIEW, 1);
    check_headings(
        Path::new("page.md"),
        "overview",
        &structure.headings,
        &mut findings,
    );
    assert!(findings.is_empty(), "{findings:?}");
}

#[test]
fn an_extra_heading_is_a_finding() {
    let mut findings = Vec::new();
    let structure = scan_structure("# T\n\n## What is it?\n\n## What problems does it solve?\n\n## Key capabilities\n\n## A simple example\n\n## How it fits into Phero Lang\n\n## Getting started\n\n## Further reading\n\n## Extra\n", 1);
    check_headings(
        Path::new("page.md"),
        "overview",
        &structure.headings,
        &mut findings,
    );
    assert_eq!(findings.len(), 1);
    assert!(findings[0].message.contains("unexpected extra heading"));
}

#[test]
fn tutorial_steps_must_be_numbered_in_order() {
    let body = "# T\n\n## What you'll learn\n\n## Prerequisites\n\n## What we're building\n\n## Step 1 — A\n\n## Step 3 — C\n\n## Complete example\n\n## Expected result\n\n## Next steps\n";
    let mut findings = Vec::new();
    check_headings(
        Path::new("page.md"),
        "tutorial",
        &scan_structure(body, 1).headings,
        &mut findings,
    );
    assert_eq!(findings.len(), 1);
    assert!(findings[0].message.contains("numbered from 1"));
}

#[test]
fn fences_are_classified_and_compiled() {
    let body = "# T\n\n## A simple example\n\n```mox\npackage nz.example.a\n\nclass A {\n    String name\n}\n```\n";
    let structure = scan_structure(body, 1);
    let mut findings = Vec::new();
    check_fences(
        Path::new("."),
        Path::new("page.md"),
        &structure,
        &mut findings,
    );
    assert!(findings.is_empty(), "{findings:?}");
}

#[test]
fn a_broken_example_is_a_finding() {
    let body = "# T\n\n```mox\npackage nz.example.a\n\nclass A {\n    Missing name\n}\n```\n";
    let mut findings = Vec::new();
    check_fences(
        Path::new("."),
        Path::new("page.md"),
        &scan_structure(body, 1),
        &mut findings,
    );
    assert_eq!(findings.len(), 1);
    assert!(findings[0].message.contains("does not compile"));
}

#[test]
fn an_invalid_example_must_fail_with_the_named_code() {
    let body = "# T\n\n```mox,invalid=E0300\npackage nz.example.a\n\nclass PayRun {\n    String a\n}\n\nclass PayRunType {\n    String b\n}\n```\n";
    let mut findings = Vec::new();
    check_fences(
        Path::new("."),
        Path::new("page.md"),
        &scan_structure(body, 1),
        &mut findings,
    );
    assert!(findings.is_empty(), "{findings:?}");
}

#[test]
fn a_fragment_needs_a_complete_example() {
    let body = "# T\n\n## Syntax\n\n```mox,fragment\nclass A { }\n```\n";
    let mut findings = Vec::new();
    check_fences(
        Path::new("."),
        Path::new("page.md"),
        &scan_structure(body, 1),
        &mut findings,
    );
    assert!(findings
        .iter()
        .any(|finding| finding.message.contains("at least one complete")));
}

#[test]
fn indented_phero_fences_are_rejected() {
    let body = "# T\n\n1. step\n\n   ```mox\n   package nz.example.a\n   ```\n";
    let mut findings = Vec::new();
    check_fences(
        Path::new("."),
        Path::new("page.md"),
        &scan_structure(body, 1),
        &mut findings,
    );
    assert!(findings
        .iter()
        .any(|finding| finding.message.contains("is indented")));
}

#[test]
fn issue_numbers_are_rejected_in_prose() {
    let mut findings = Vec::new();
    check_history(
        Path::new("page.md"),
        &[(10, "See issue #373 for the rationale.".to_string())],
        &mut findings,
    );
    assert_eq!(findings.len(), 1);
}

#[test]
fn glossary_parses_terms_aliases_and_scopes() {
    let text = "formatVersion: 1\nterms:\n  - term: Phero Lang\n    definition: x\n    aliases: [Phero]\nacronyms:\n  - acronym: IR\n    expansion: x\n    scope: engineering\nimplementation_vocabulary:\n  words:\n    - parser\n  identifiers:\n    - DddModel\n  patterns:\n    - phero-\n";
    let glossary = parse_glossary(text).unwrap();
    assert_eq!(glossary.terms.len(), 1);
    assert_eq!(glossary.terms[0].aliases, vec!["Phero".to_string()]);
    assert!(glossary.implementation_words.contains("parser"));
    assert!(glossary.implementation_identifiers.contains("DddModel"));
    assert_eq!(glossary.implementation_patterns, vec!["phero-".to_string()]);
}

#[test]
fn aliases_are_not_matched_inside_canonical_terms() {
    let glossary = Glossary {
        terms: vec![GlossaryTerm {
            term: "Phero Lang".to_string(),
            aliases: vec!["Phero".to_string()],
        }],
        canonical_terms: vec!["Phero Lang".to_string()],
        ..Glossary::default()
    };
    let mut findings = Vec::new();
    check_terminology(
        Path::new("page.md"),
        &[(1, "Phero Lang is a modelling ecosystem.".to_string())],
        &glossary,
        Some("overview"),
        &mut findings,
    );
    assert!(findings.is_empty(), "{findings:?}");

    let mut findings = Vec::new();
    check_terminology(
        Path::new("page.md"),
        &[(1, "Phero is a modelling ecosystem.".to_string())],
        &glossary,
        Some("overview"),
        &mut findings,
    );
    assert_eq!(findings.len(), 1);
}

fn repo_root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

#[test]
fn a_ddd_example_compiles_against_its_fixture() {
    let body = "# T\n\n## A simple example\n\n```ddd,fixture=examples/support/support.mox\nimport \"support.mox\";\n\napplication SupportDesk {\n    base nz.example.support\n    module desk {\n        entity Ticket repository TicketRepository {\n            findById;\n            findAll;\n            save;\n            delete;\n        }\n        machine state: TicketState {\n            initial Open;\n            Open -> InProgress via Claim;\n            InProgress -> Resolved via Resolve;\n            terminal Resolved;\n        }\n    }\n}\n```\n";
    let mut findings = Vec::new();
    check_fences(
        &repo_root(),
        Path::new("docs/guide/ddd/tutorials/page.md"),
        &scan_structure(body, 1),
        &mut findings,
    );
    assert!(findings.is_empty(), "{findings:?}");
}

#[test]
fn a_ddd_example_without_a_fixture_is_a_finding() {
    let body = "# T\n\n```ddd\nimport \"support.mox\";\n\napplication A {\n    base a.b\n}\n```\n";
    let mut findings = Vec::new();
    check_fences(
        &repo_root(),
        Path::new("docs/guide/ddd/tutorials/page.md"),
        &scan_structure(body, 1),
        &mut findings,
    );
    assert!(
        findings
            .iter()
            .any(|finding| finding.message.contains("must name its domain")),
        "{findings:?}"
    );
}

#[test]
fn a_ddd_invalid_example_must_fail_with_the_named_code() {
    let body = "# T\n\n```ddd,invalid=E0364,fixture=examples/support/support.mox\nimport \"support.mox\";\n\napplication SupportDesk {\n    base nz.example.support\n    module desk {\n        abstract value RefundDecision\n    }\n}\n```\n";
    let mut findings = Vec::new();
    check_fences(
        &repo_root(),
        Path::new("docs/guide/ddd/how-to/page.md"),
        &scan_structure(body, 1),
        &mut findings,
    );
    assert!(findings.is_empty(), "{findings:?}");
}

#[test]
fn an_ifml_example_compiles_against_its_fixture() {
    let body = "# T\n\n## A simple example\n\n```ifml,fixture=examples/support\nimport \"support.mox\";\n\nview \"Inbox\" {\n    component \"list\" {\n        type: list;\n        data: Ticket;\n        fields: [ticketNo, title];\n    }\n}\n```\n";
    let mut findings = Vec::new();
    check_fences(
        &repo_root(),
        Path::new("docs/guide/ifml/tutorials/page.md"),
        &scan_structure(body, 1),
        &mut findings,
    );
    assert!(findings.is_empty(), "{findings:?}");
}

#[test]
fn an_ifml_authorization_reference_compiles_with_its_actor_policy() {
    let body = "# T\n\n```ifml,fixture=examples/support\nimport \"support.mox\";\nimport \"support.actor\";\n\nview \"Queue\" {\n    requires: [ResolveTicket];\n    component \"details\" {\n        type: details;\n        data: Ticket;\n    }\n}\n```\n";
    let mut findings = Vec::new();
    check_fences(
        &repo_root(),
        Path::new("docs/guide/ifml/how-to/page.md"),
        &scan_structure(body, 1),
        &mut findings,
    );
    assert!(findings.is_empty(), "{findings:?}");
}

#[test]
fn an_ifml_invalid_example_must_fail_with_the_named_code() {
    let body = "# T\n\n```ifml,invalid=E0100,fixture=examples/support\nimport \"support.mox\";\n\nview \"Home\" {\n    component \"list\" {\n        type: list;\n        data: Unknown;\n    }\n}\n```\n";
    let mut findings = Vec::new();
    check_fences(
        &repo_root(),
        Path::new("docs/guide/ifml/how-to/page.md"),
        &scan_structure(body, 1),
        &mut findings,
    );
    assert!(findings.is_empty(), "{findings:?}");
}

#[test]
fn a_dmn_example_compiles_with_its_external_table() {
    let body = "# T\n\n```dmn,fixture=examples/support\nimport \"support.mox\";\n\ndecision_model RefundDecisions {\n    namespace nz.example.support.decisions;\n    inputs {\n        requested_cents: int;\n    }\n    decisions {\n        decision RefundAuthority {\n            outputs {\n                requires_approval: boolean;\n                approver_role: string;\n                maximum_amount: int;\n            }\n            logic table \"./tables/refund-authority.md\"\n        }\n    }\n    requirements {\n        information {\n            RefundAuthority requires requested_cents;\n        }\n    }\n}\n```\n";
    let mut findings = Vec::new();
    check_fences(
        &repo_root(),
        Path::new("docs/guide/dmn/tutorials/page.md"),
        &scan_structure(body, 1),
        &mut findings,
    );
    assert!(findings.is_empty(), "{findings:?}");
}

#[test]
fn a_dmn_missing_decision_table_is_a_finding() {
    let body = "# T\n\n```dmn,fixture=examples/support\nimport \"support.mox\";\n\ndecision_model M {\n    namespace nz.example.m;\n    inputs {\n        requested_cents: int;\n    }\n    decisions {\n        decision D {\n            output boolean;\n            logic table \"./tables/nope.md\"\n        }\n    }\n}\n```\n";
    let mut findings = Vec::new();
    check_fences(
        &repo_root(),
        Path::new("docs/guide/dmn/how-to/page.md"),
        &scan_structure(body, 1),
        &mut findings,
    );
    assert!(
        findings
            .iter()
            .any(|finding| finding.message.contains("cannot read the decision table")),
        "{findings:?}"
    );
}

#[test]
fn a_dmn_invalid_example_must_fail_with_the_named_code() {
    let body = "# T\n\n```dmn,invalid=E0204,fixture=examples/support\nimport \"support.mox\";\n\ndecision_model Bad {\n    namespace nz.example.bad;\n    inputs {\n        ticket: Ticket;\n        ticket: Ticket;\n    }\n}\n```\n";
    let mut findings = Vec::new();
    check_fences(
        &repo_root(),
        Path::new("docs/guide/dmn/how-to/page.md"),
        &scan_structure(body, 1),
        &mut findings,
    );
    assert!(findings.is_empty(), "{findings:?}");
}

#[test]
fn a_dmn_example_loads_its_event_contract_for_the_emits_rule() {
    let body = "# T\n\n```dmn,fixture=examples/support\nimport \"support.mox\";\nimport \"support.evt\";\n\ndecision_model RefundEvents {\n    namespace nz.example.support.decisions;\n    inputs {\n        requested_cents: int;\n    }\n    decisions {\n        decision Raise {\n            output boolean;\n            logic expression \"requested_cents > 0\"\n            emits {\n                TicketRaised;\n            }\n        }\n    }\n}\n```\n";
    let mut findings = Vec::new();
    check_fences(
        &repo_root(),
        Path::new("docs/guide/dmn/concepts/page.md"),
        &scan_structure(body, 1),
        &mut findings,
    );
    assert!(findings.is_empty(), "{findings:?}");
}

fn check_fence_body(path: &str, body: &str) -> Vec<Finding> {
    let mut findings = Vec::new();
    check_fences(
        &repo_root(),
        Path::new(path),
        &scan_structure(body, 1),
        &mut findings,
    );
    findings
}

#[test]
fn an_evt_example_compiles_without_a_fixture() {
    let body = "# T\n\n```evt\nevent Ping version \"1.0.0\" {\n    name: String;\n}\n```\n";
    assert!(check_fence_body("docs/guide/evt/overview.md", body).is_empty());
}

#[test]
fn an_intent_example_compiles_without_a_fixture() {
    let body = "# T\n\n```intent\nintent SUPPORT-001 \"A refund needs a human.\" {\n}\n```\n";
    assert!(check_fence_body("docs/guide/intent/overview.md", body).is_empty());
}

#[test]
fn a_uc_example_compiles_against_its_domain_fixture() {
    let body = "# T\n\n```uc,fixture=examples/support\nimport \"support.mox\"\n\nusecase ResolveTicket {\n    subject Ticket: Ticket\n    actor Agent: User\n}\n```\n";
    assert!(check_fence_body("docs/guide/uc/overview.md", body).is_empty());
}

#[test]
fn a_cmmn_example_compiles_against_its_domain_fixture() {
    let body = "# T\n\n```cmmn,fixture=examples/support\nimport \"support.mox\"\n\ncase SupportCase {\n    case_file {\n        Ticket[0..1] ticket;\n    }\n    stage Intake {\n        milestone Ready {\n            entry on ticket.create;\n        }\n    }\n}\n```\n";
    assert!(check_fence_body("docs/guide/cmmn/overview.md", body).is_empty());
}

#[test]
fn a_deploy_example_compiles_without_its_companion_surfaces() {
    let body = "# T\n\n```deploy\napplication Svc {\n    component api: api {\n        port: 8080\n    }\n    component db: database {\n        engine: postgres\n    }\n    connects api -> db\n}\n```\n";
    assert!(check_fence_body("docs/guide/deploy/overview.md", body).is_empty());
}

#[test]
fn real_guide_tree_passes_the_gate() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let root = root.canonicalize().unwrap();
    let glossary_path = root.join("docs/documentation/glossary.yaml");
    let glossary = parse_glossary(&fs::read_to_string(glossary_path).unwrap()).unwrap();

    let mut findings = Vec::new();
    let mut pages = Vec::new();
    let mut files = Vec::new();
    collect_markdown(&root.join("docs/guide"), &mut files).unwrap();
    assert!(!files.is_empty());
    for file in files {
        if let Some(facts) = analyze_page(&root, &file, &glossary, &mut findings) {
            pages.push(facts);
        }
    }
    check_language_coverage(&pages, &mut findings);
    check_template_drift(&root, &mut findings).unwrap();
    assert!(findings.is_empty(), "{findings:#?}");
}

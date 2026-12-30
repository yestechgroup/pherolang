use phero_ifml::*;

#[test]
fn test_command_declaration_with_members_and_subcommands() {
    let input = r#"
command "customers" {
    description: "Manage customers";
    requires: [ManageCustomers];

    argument id: Uuid;

    option status: String;
    option limit: Int = 20;

    prompt confirm: confirm;

    on run -> action("CreateCustomer");

    command "list" {
        option sort: String = "desc";
        output: table;
    }
}
"#;
    let model = parse_ifml(input).unwrap();
    assert_eq!(model.commands.len(), 1);
    let command = &model.commands[0];
    assert_eq!(command.name, "customers");
    assert_eq!(
        command.description.as_deref(),
        Some("Manage customers"),
        "description is extracted from the property bag"
    );
    assert_eq!(command.requires, vec!["ManageCustomers"]);
    assert!(
        !command
            .properties
            .iter()
            .any(|p| p.key == "description" || p.key == "requires"),
        "extracted bag entries don't stay in the bag"
    );
    assert_eq!(command.arguments.len(), 1);
    assert_eq!(command.arguments[0].name, "id");
    assert_eq!(command.arguments[0].type_ref, "Uuid");
    assert_eq!(command.options.len(), 2);
    assert_eq!(command.options[0].name, "status");
    assert!(command.options[0].default.is_none());
    assert_eq!(command.options[1].name, "limit");
    assert_eq!(command.options[1].type_ref, "Int");
    assert_eq!(
        command.options[1].default,
        Some(ValueExpression::Number(20.0.into()))
    );
    assert_eq!(command.prompts.len(), 1);
    assert_eq!(command.prompts[0].name, "confirm");
    assert_eq!(command.prompts[0].kind, PromptKind::Confirm);
    assert_eq!(command.events.len(), 1);
    match &command.events[0].action {
        EventAction::ActionInvocation { name, .. } => {
            assert_eq!(name, "CreateCustomer");
        }
        other => panic!("expected an action invocation, got {other:?}"),
    }
    assert_eq!(command.subcommands.len(), 1);
    let list = &command.subcommands[0];
    assert_eq!(list.name, "list");
    assert_eq!(
        list.options[0].default,
        Some(ValueExpression::String("desc".to_string()))
    );
    assert_eq!(
        list.output,
        Some(CommandOutput::Table),
        "an identifier `output:` is extracted (pherolang#514)"
    );
    assert!(
        !list.properties.iter().any(|p| p.key == "output"),
        "the extracted output does not stay in the bag"
    );
    assert_eq!(command.output, None, "no `output:`, no field");
}

/// pherolang#514: output kinds lower case-insensitively; an unknown word is
/// preserved as `Custom`, and a non-identifier value stays in the bag.
#[test]
fn test_command_output_kinds_lower_into_the_typed_field() {
    let input = r#"
command "a" { output: Details; }
command "b" { output: json; }
command "c" { output: none; }
command "d" { output: banana; }
command "e" { output: "table"; }
"#;
    let model = parse_ifml(input).unwrap();
    let outputs: Vec<Option<CommandOutput>> =
        model.commands.iter().map(|c| c.output.clone()).collect();
    assert_eq!(
        outputs,
        vec![
            Some(CommandOutput::Details),
            Some(CommandOutput::Json),
            Some(CommandOutput::None),
            Some(CommandOutput::Custom("banana".to_string())),
            None,
        ]
    );
    assert!(model.commands[3].properties.is_empty());
    assert_eq!(model.commands[4].properties.len(), 1);
    assert_eq!(model.commands[4].properties[0].key, "output");
}

fn checked(input: &str) -> Vec<(String, Diagnostic<&'static str>)> {
    let compilation =
        compile_ifml_str("cli.ifml", input, &IfmlImports::default()).expect("compiles");
    check_ifml(&compilation, None)
}

/// pherolang#514: an unknown or non-identifier `output:` is E0112, named at
/// the command (nested subcommands by their joined path), with no domain
/// union provided — the pass is structural.
#[test]
fn test_unknown_command_output_is_e0112() {
    let input = r#"command "tickets" {
    output: banana;
    command "show" {
        output: "table";
    }
    command "list" {
        output: TABLE;
    }
}
"#;
    let diagnostics = checked(input);
    let seen: Vec<(&str, &str)> = diagnostics
        .iter()
        .map(|(_, d)| (d.code.unwrap(), d.message.as_str()))
        .collect();
    assert_eq!(
        seen,
        vec![
            (
                "E0112",
                "command 'tickets': unknown command output kind 'banana' (expected table, details, json or none)"
            ),
            (
                "E0112",
                "command 'tickets show': command output must be a bare identifier (table, details, json or none), found '\"table\"'"
            ),
        ],
        "{diagnostics:#?}"
    );
    let span = diagnostics[1].1.span.expect("spanned at the command");
    assert_eq!(&input[span.start..span.end], "\"show\"");
}

#[test]
fn test_builtin_command_outputs_check_clean() {
    let input = r#"command "a" {
    output: table;
    command "b" { output: details; }
    command "c" { output: json; }
    command "d" { output: none; }
    command "e" { }
}
"#;
    assert!(checked(input).is_empty());
}

const DESCRIBED: &str = r#"command "refund" {
    argument ticketNo: String {
        description: "The number in the customer's email";
    }
    option notify: Boolean = true { description: "Email the customer"; }
    prompt amount: number { description: "In cents"; }
    prompt confirm: confirm = false;
    argument note: String { }
}
"#;

/// pherolang#537: each input kind takes a body, and its description reaches
/// the artifact. The `;` form and an empty body carry none.
#[test]
fn test_command_inputs_carry_their_description() {
    let command = &parse_ifml(DESCRIBED).unwrap().commands[0];
    assert_eq!(
        command.arguments[0].description.as_deref(),
        Some("The number in the customer's email")
    );
    assert_eq!(command.arguments[1].description, None);
    assert_eq!(
        command.options[0].description.as_deref(),
        Some("Email the customer")
    );
    assert_eq!(
        command.options[0].default,
        Some(ValueExpression::Bool(true))
    );
    assert_eq!(command.prompts[0].description.as_deref(), Some("In cents"));
    assert_eq!(command.prompts[1].description, None);
    assert!(checked(DESCRIBED).is_empty());
}

/// pherolang#537: the manifest is what CLI generators read.
#[test]
fn test_manifest_carries_input_descriptions() {
    let compilation =
        compile_ifml_str("cli.ifml", DESCRIBED, &IfmlImports::default()).expect("compiles");
    let manifest = manifest_ifml(&compilation, &IfmlImports::default(), None);
    let command = &manifest.commands[0];
    assert_eq!(
        command.arguments[0].description.as_deref(),
        Some("The number in the customer's email")
    );
    assert_eq!(
        command.options[0].description.as_deref(),
        Some("Email the customer")
    );
    assert_eq!(command.prompts[0].description.as_deref(), Some("In cents"));
}

/// pherolang#537: an input body holds one string `description:`; anything
/// else is E0113, naming the input and its command.
#[test]
fn test_invalid_input_properties_are_e0113() {
    let input = r#"command "tickets" {
    command "refund" {
        argument ticketNo: String { description: 5; }
        option notify: Boolean { descripton: "Email them"; }
        prompt amount: number { description: "a"; description: "b"; min: 1; }
    }
}
"#;
    let diagnostics = checked(input);
    let seen: Vec<(&str, &str, Option<&str>)> = diagnostics
        .iter()
        .map(|(_, d)| (d.code.unwrap(), d.message.as_str(), d.help.as_deref()))
        .collect();
    assert_eq!(
        seen,
        vec![
            (
                "E0113",
                "argument 'ticketNo' of command 'tickets refund': `description:` must be a string, found '5'",
                None
            ),
            (
                "E0113",
                "option 'notify' of command 'tickets refund': unknown property 'descripton' (only `description:` is allowed)",
                Some("did you mean 'description'?")
            ),
            (
                "E0113",
                "prompt 'amount' of command 'tickets refund': `description:` is written twice",
                None
            ),
            (
                "E0113",
                "prompt 'amount' of command 'tickets refund': unknown property 'min' (only `description:` is allowed)",
                None
            ),
        ],
        "{diagnostics:#?}"
    );
    let span = diagnostics[0].1.span.expect("spanned at the property");
    assert_eq!(&input[span.start..span.end], "description: 5;");
}

/// pherolang#537: junk in an input body, or a body never closed, is a
/// reported error, and the members after a closed one still parse.
#[test]
fn test_malformed_input_bodies_are_parse_errors() {
    assert!(
        parse_ifml(r#"command "a" { argument x: String { description "no colon"; } }"#).is_err()
    );
    assert!(parse_ifml(r#"command "a" { argument x: String { description: "open"; "#).is_err());
    let (lenient, _) = compile_ifml_lenient(
        "cli.ifml",
        "command \"a\" {\n    argument x: String { desc }\n    option y: Int;\n}\n",
        &IfmlImports::default(),
    );
    let command = &lenient.model.commands[0];
    assert_eq!(command.arguments.len(), 1);
    assert_eq!(command.options.len(), 1);
}

#[test]
fn test_argument_outside_command_body_is_a_parse_error() {
    assert!(parse_ifml("argument id: Uuid;").is_err());
    assert!(parse_ifml("option limit: Int = 20;").is_err());
    assert!(parse_ifml("prompt name: text;").is_err());
}

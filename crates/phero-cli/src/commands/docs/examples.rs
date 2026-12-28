//! The compile adapters: each surface's example runs through the entry point
//! `pherolang check` uses, with the imports its fixture supplies.

use std::fs;
use std::path::Path;

/// One compiled fence: its errors (messages only) and a rendered diagnostic
/// document for the expected-code assertion.
pub(super) struct FenceOutcome {
    errors: Vec<String>,
    pub(super) rendered: String,
}

impl FenceOutcome {
    /// The outcome of a compile that reports path-tagged diagnostics. The
    /// messages lead with their codes, so rendering them is enough for the
    /// expected-code assertion.
    fn from_tagged(diagnostics: &[(String, phero_driver::Diagnostic)]) -> Self {
        let message = |(path, diagnostic): &(String, phero_driver::Diagnostic)| {
            format!("{path}: {}", diagnostic.message)
        };
        FenceOutcome {
            errors: diagnostics
                .iter()
                .filter(|(_, diagnostic)| diagnostic.is_error())
                .map(message)
                .collect(),
            rendered: diagnostics
                .iter()
                .map(message)
                .collect::<Vec<_>>()
                .join("\n"),
        }
    }

    pub(super) fn ok(&self) -> bool {
        self.errors.is_empty()
    }

    pub(super) fn first_error(&self) -> &str {
        self.errors.first().map_or("", String::as_str)
    }
}

/// Compiles one complete fence through its surface's own entry point. `Err`
/// is a problem with the fence itself (a missing fixture, an import the gate
/// cannot supply), not a diagnostic of the example.
pub(super) fn compile_fence(
    root: &Path,
    page: &Path,
    surface: &str,
    body: &str,
    fixture: Option<&str>,
) -> Result<FenceOutcome, String> {
    match surface {
        "mox" | "rosetta" if fixture.is_some() => Err(format!(
            "`{surface}` examples are self-contained; `fixture` is for `.ddd` fences"
        )),
        "mox" => Ok(compile_mox_example(body)),
        "rosetta" => Ok(compile_rune_example(body)),
        "ddd" => compile_ddd_example(root, page, body, fixture),
        "evt" | "intent" | "uc" | "cmmn" | "deploy" => {
            compile_engine_example(root, surface, body, fixture)
        }
        "dmn" => compile_dmn_example(root, body, fixture),
        "ifml" => compile_ifml_example(root, body, fixture),
        _ => Err(format!(
            "the documentation gate does not compile `{surface}` fences yet; teach `{surface}` from its own guide tree"
        )),
    }
}

fn compile_mox_example(body: &str) -> FenceOutcome {
    let compilation =
        phero_driver::compile_str("fence.mox", body, &phero_driver::DomainImports::default());
    let errors: Vec<String> = compilation
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.is_error())
        .map(|diagnostic| diagnostic.message.clone())
        .collect();
    let rendered = phero_driver::render("fence.mox", body, &compilation.diagnostics);
    FenceOutcome { errors, rendered }
}

/// Compiles one `.ddd` fence. A `.ddd` file resolves its imports against the
/// design's directory, so the gate supplies the named fixture domain under the
/// path the fence's single `import` line names.
fn compile_ddd_example(
    root: &Path,
    page: &Path,
    body: &str,
    fixture: Option<&str>,
) -> Result<FenceOutcome, String> {
    let design_dir = repo_relative_dir(root, page);
    let mut imports = Vec::new();
    for line in body.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with("import ") {
            continue;
        }
        match parse_ddd_import(trimmed) {
            Some(path) => imports.push(path),
            None => {
                return Err(format!(
                    "unsupported `.ddd` import `{trimmed}` — the gate supplies one domain import (`import \"<file>.mox\";`)"
                ))
            }
        }
    }

    let domains = match (fixture, imports.as_slice()) {
        (Some(fixture), [import]) => {
            let text = fs::read_to_string(root.join(fixture)).map_err(|error| {
                format!("cannot read the fixture domain `{fixture}`: {error}")
            })?;
            vec![(join_posix(&design_dir, import), text)]
        }
        (Some(_), []) => {
            return Err(
                "a `fixture` needs an `import` line naming the domain file".to_string(),
            )
        }
        (Some(_), _) => {
            return Err(
                "one fixture per fence — a `.ddd` example imports exactly one domain".to_string(),
            )
        }
        (None, []) => Vec::new(),
        (None, _) => {
            return Err(
                "a `.ddd` example must name its domain: add `fixture=<repository-root path>` to the fence"
                    .to_string(),
            )
        }
    };

    let inputs = phero_driver::CompileInputs::from_domains(&domains);
    let design_path = join_posix(&design_dir, "fence.ddd");
    let compilation = phero_driver::compile_ddd_str(&design_path, body, &inputs);
    let errors: Vec<String> = compilation
        .diagnostics
        .iter()
        .filter(|(_, diagnostic)| diagnostic.is_error())
        .map(|(path, diagnostic)| format!("{path}: {}", diagnostic.message))
        .collect();
    let rendered = errors.join("\n");
    Ok(FenceOutcome { errors, rendered })
}

/// Compiles one `.ifml` fence. The fixture names a directory (for example
/// `examples/support`) that the fence's imports resolve against; the gate
/// supplies the domain (`.mox`) and any `.actor` policies, then runs the
/// interaction, authorization, and binding passes.
fn compile_ifml_example(
    root: &Path,
    body: &str,
    fixture: Option<&str>,
) -> Result<FenceOutcome, String> {
    let Some(fixture) = fixture else {
        return Err(
            "an `.ifml` example must name its fixture directory: `ifml,fixture=<dir>`".to_string(),
        );
    };
    let fixture_dir = fixture.trim_end_matches('/');
    let mut imports = Vec::new();
    for line in body.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with("import ") {
            continue;
        }
        match parse_ddd_import(trimmed) {
            Some(path) => imports.push(path),
            None => {
                return Err(format!(
                    "unsupported `.ifml` import `{trimmed}` — the gate supplies a `.mox` domain and `.actor` policies"
                ))
            }
        }
    }
    if imports.is_empty() {
        return Err(
            "an `.ifml` example must import its domain: `import \"support.mox\";`".to_string(),
        );
    }

    let design_path = join_posix(fixture_dir, "fence.ifml");
    let mut provided = Vec::new();
    let mut domain = None;
    let mut actor_sources = Vec::new();
    for import in &imports {
        let resolved = join_posix(fixture_dir, import);
        let text = read_import(root, &resolved)?;
        match Path::new(&resolved)
            .extension()
            .and_then(|extension| extension.to_str())
        {
            Some("mox") => {
                if domain.is_some() {
                    return Err(
                        "one domain per `.ifml` example — import exactly one `.mox` file".to_string(),
                    );
                }
                domain = Some((resolved.clone(), text.clone()));
            }
            Some("actor") => actor_sources.push((resolved.clone(), text.clone())),
            _ => {
                return Err(format!(
                    "the documentation gate compiles `.ifml` examples with a `.mox` domain and `.actor` policies; `{import}` is not supported yet"
                ))
            }
        }
        provided.push((import.clone(), text));
    }
    let (domain_path, domain_text) =
        domain.ok_or_else(|| "an `.ifml` example must import one `.mox` domain".to_string())?;

    let domain_compilation = phero_driver::compile_str(
        &domain_path,
        &domain_text,
        &phero_driver::DomainImports::default(),
    );
    if let Some(error) = domain_compilation
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.is_error())
    {
        return Err(format!(
            "the fixture domain does not compile: {}",
            error.message
        ));
    }
    let domain_model = domain_compilation
        .model
        .ok_or_else(|| "the fixture domain did not produce a model".to_string())?;

    let actor_inputs =
        phero_driver::CompileInputs::from_domains(&[(domain_path.clone(), domain_text)]);
    let mut actors = Vec::new();
    for (path, source) in actor_sources {
        let compilation = phero_driver::compile_actors_str(&path, &source, &actor_inputs);
        if let Some((_, error)) = compilation
            .diagnostics
            .iter()
            .find(|(_, diagnostic)| diagnostic.is_error())
        {
            return Err(format!(
                "actor policy `{path}` does not compile: {}",
                error.message
            ));
        }
        let Some(model) = compilation.model else {
            return Err(format!("actor policy `{path}` did not produce a model"));
        };
        actors.push(model);
    }

    let mut ifml_imports = phero_ifml::IfmlImports::default();
    for (import, text) in provided {
        ifml_imports.provide(&design_path, &import, text);
    }

    let compilation = match phero_ifml::compile_ifml_str(&design_path, body, &ifml_imports) {
        Ok(compilation) => compilation,
        Err(diagnostics) => {
            let rendered = diagnostics
                .iter()
                .map(|(path, diagnostic)| format_ifml_diagnostic(path, diagnostic))
                .collect::<Vec<_>>()
                .join("\n");
            return Ok(FenceOutcome {
                errors: vec![rendered.clone()],
                rendered,
            });
        }
    };
    let diagnostics =
        phero_ifml::check_ifml_with_actors(&compilation, Some(&domain_model), &actors);
    let rendered = diagnostics
        .iter()
        .map(|(path, diagnostic)| format_ifml_diagnostic(path, diagnostic))
        .collect::<Vec<_>>()
        .join("\n");
    let errors = diagnostics
        .iter()
        .filter(|(_, diagnostic)| diagnostic.is_error())
        .map(|(path, diagnostic)| format_ifml_diagnostic(path, diagnostic))
        .collect();
    Ok(FenceOutcome { errors, rendered })
}

fn format_ifml_diagnostic(
    path: &str,
    diagnostic: &phero_diagnostics::Diagnostic<&'static str>,
) -> String {
    match diagnostic.code {
        Some(code) => format!("{path}: {code} {}", diagnostic.message),
        None => format!("{path}: {}", diagnostic.message),
    }
}

/// Compiles one fence for a driver surface with no dedicated adapter: `.evt`,
/// `.intent`, `.uc`, `.cmmn`, and `.deploy`. A `.mox` fixture directory is
/// optional for contracts/intents and required when the example imports a
/// domain; imports of any other surface fail closed.
fn compile_engine_example(
    root: &Path,
    surface: &str,
    body: &str,
    fixture: Option<&str>,
) -> Result<FenceOutcome, String> {
    let fixture_dir = fixture.map(|fixture| fixture.trim_end_matches('/'));

    let mut imports = Vec::new();
    for line in body.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("import ") {
            match parse_quoted_path(rest) {
                Some(path) => imports.push(path),
                None => {
                    return Err(format!(
                        "unsupported import line `{trimmed}` — expected `import \"<file>\"`"
                    ))
                }
            }
        }
    }

    if surface == "deploy" && !imports.is_empty() {
        return Err(
            "the documentation gate compiles self-contained `.deploy` examples; design/flow bindings are not compiled yet"
                .to_string(),
        );
    }
    if !imports.is_empty() && fixture_dir.is_none() {
        return Err(format!(
            "a `.mox`-importing `{surface}` example must name its fixture directory: `{surface},fixture=<dir>`"
        ));
    }
    if imports.is_empty() && fixture_dir.is_some() {
        return Err(format!(
            "a `fixture` on a `{surface}` example needs an `import` line naming the domain"
        ));
    }

    let mut domains = Vec::new();
    for import in &imports {
        let dir = fixture_dir.unwrap_or("");
        let resolved = join_posix(dir, import);
        let text = read_import(root, &resolved)?;
        match Path::new(&resolved)
            .extension()
            .and_then(|extension| extension.to_str())
        {
            Some("mox") => {
                check_fixture_domain(&resolved, &text)?;
                domains.push((resolved, text));
            }
            _ => {
                return Err(format!(
                    "the documentation gate compiles `{surface}` examples with a `.mox` domain; `{import}` is not supported yet"
                ))
            }
        }
    }

    let design_path = match fixture_dir {
        Some(dir) => join_posix(dir, &format!("fence.{surface}")),
        None => format!("fence.{surface}"),
    };
    let inputs = phero_driver::CompileInputs::from_domains(&domains);
    let diagnostics = match surface {
        "evt" => phero_driver::compile_evt_str(&design_path, body, &inputs).diagnostics,
        "intent" => phero_driver::compile_intent_str(&design_path, body, &inputs).diagnostics,
        "uc" => phero_driver::compile_usecase_str(&design_path, body, &inputs).diagnostics,
        "cmmn" => phero_driver::compile_cmmn_str(&design_path, body, &inputs).diagnostics,
        "deploy" => phero_driver::compile_deploy_str(&design_path, body, &inputs).diagnostics,
        other => return Err(format!("unsupported engine surface `{other}`")),
    };

    Ok(FenceOutcome::from_tagged(&diagnostics))
}

/// Compiles one `.rosetta` fence on its own: a fence has no sibling files, so
/// it resolves against the Rune builtins only (RN10).
fn compile_rune_example(body: &str) -> FenceOutcome {
    use phero_driver::rune::{compile_rune, RuneSelection};

    let pool = vec![("fence.rosetta".to_string(), body.to_string())];
    let compilation = compile_rune(&["fence.rosetta"], &pool, RuneSelection::Closure);
    let mut outcome = FenceOutcome::from_tagged(&compilation.diagnostics);
    if compilation.model.is_none() && outcome.ok() {
        outcome
            .errors
            .push("fence.rosetta: the Rune model did not compile".to_string());
    }
    outcome
}

/// Compiles one `.dmn` fence. The fixture names a directory; imports (`.mox`,
/// `.evt`) resolve against it, and every `logic table "<path>"` markdown file is
/// read from the same directory and supplied keyed by the path as written.
fn compile_dmn_example(
    root: &Path,
    body: &str,
    fixture: Option<&str>,
) -> Result<FenceOutcome, String> {
    let Some(fixture) = fixture else {
        return Err(
            "a `.dmn` example must name its fixture directory: `dmn,fixture=<dir>`".to_string(),
        );
    };
    let fixture_dir = fixture.trim_end_matches('/');
    let design_path = join_posix(fixture_dir, "fence.dmn");

    let mut imports = Vec::new();
    for line in body.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("import ") {
            match parse_quoted_path(rest) {
                Some(path) => imports.push(path),
                None => {
                    return Err(format!(
                        "unsupported `.dmn` import `{trimmed}` — expected `import \"<file>\";`"
                    ))
                }
            }
        }
    }

    let mut domains: Vec<(String, String)> = Vec::new();
    let mut events: Vec<(String, phero_ir::events::EventModel)> = Vec::new();
    for import in &imports {
        let resolved = join_posix(fixture_dir, import);
        let text = read_import(root, &resolved)?;
        match Path::new(&resolved)
            .extension()
            .and_then(|extension| extension.to_str())
        {
            Some("mox") => {
                check_fixture_domain(&resolved, &text)?;
                domains.push((resolved, text));
            }
            Some("evt") => {
                let inputs = phero_driver::CompileInputs::from_domains(&domains);
                let compilation = phero_driver::compile_evt_str(&resolved, &text, &inputs);
                if let Some((_, error)) = compilation
                    .diagnostics
                    .iter()
                    .find(|(_, diagnostic)| diagnostic.is_error())
                {
                    return Err(format!(
                        "the fixture event contract `{resolved}` does not compile: {}",
                        error.message
                    ));
                }
                let Some(model) = compilation.model else {
                    return Err(format!(
                        "the fixture event contract `{resolved}` did not produce a model"
                    ));
                };
                // `.dmn` matches `.evt` imports by the path as written; the
                // contract itself was compiled with its resolved path so its
                // own domain import resolves.
                events.push((import.clone(), model));
            }
            _ => {
                return Err(format!(
                    "the documentation gate compiles `.dmn` examples with a `.mox` domain and `.evt` contracts; `{import}` is not supported yet"
                ))
            }
        }
    }

    let mut tables = Vec::new();
    for line in body.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("logic table ") {
            let Some(path) = parse_quoted_path(rest) else {
                return Err(format!(
                    "a `logic table` needs a quoted path, found `{trimmed}`"
                ));
            };
            let resolved = join_posix(fixture_dir, &path);
            let text = fs::read_to_string(root.join(&resolved)).map_err(|error| {
                format!("cannot read the decision table `{path}` under `{fixture}`: {error}")
            })?;
            tables.push((path, text));
        }
    }

    let inputs = phero_driver::CompileInputs::from_domains(&domains)
        .with_events(events)
        .with_tables(tables);
    let compilation = phero_driver::compile_dmn_str(&design_path, body, &inputs);
    Ok(FenceOutcome::from_tagged(&compilation.diagnostics))
}

fn read_import(root: &Path, resolved: &str) -> Result<String, String> {
    fs::read_to_string(root.join(resolved))
        .map_err(|error| format!("cannot read the imported file `{resolved}`: {error}"))
}

/// A fixture domain compiles on its own before an example may import it.
fn check_fixture_domain(resolved: &str, text: &str) -> Result<(), String> {
    let compilation =
        phero_driver::compile_str(resolved, text, &phero_driver::DomainImports::default());
    match compilation
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.is_error())
    {
        Some(error) => Err(format!(
            "the fixture domain `{resolved}` does not compile: {}",
            error.message
        )),
        None => Ok(()),
    }
}

fn parse_quoted_path(rest: &str) -> Option<String> {
    let rest = rest.trim().trim_end_matches(';').trim();
    let inner = rest.strip_prefix('"')?.strip_suffix('"')?;
    Some(inner.to_string())
}

fn parse_ddd_import(line: &str) -> Option<String> {
    let rest = line.strip_prefix("import ")?;
    let rest = rest.trim_end().strip_suffix(';')?;
    let rest = rest.trim();
    let inner = rest.strip_prefix('"')?.strip_suffix('"')?;
    Some(inner.to_string())
}

fn repo_relative_dir(root: &Path, path: &Path) -> String {
    let parent = path.parent().unwrap_or_else(|| Path::new(""));
    let relative = parent.strip_prefix(root).unwrap_or(parent);
    relative
        .components()
        .filter_map(|component| component.as_os_str().to_str())
        .collect::<Vec<_>>()
        .join("/")
}

fn join_posix(base: &str, relative: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in base.split('/').chain(relative.split('/')) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

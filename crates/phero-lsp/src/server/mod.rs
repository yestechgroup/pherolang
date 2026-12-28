//! The language-server backend: document state, compilation, and LSP
//! plumbing on top of the phero-driver session.

use phero_driver::host_fs::HostFs;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Mutex};

use phero_driver::navigation::{Lookup, SymbolKind};
use phero_driver::{Database, SourceFile, SurfaceKind};
use salsa::Setter as _;
use tower_lsp_server::ls_types::*;
use tower_lsp_server::{Client, ClientSocket, LanguageServer, LspService};

use crate::position::{PositionEncoding, PositionMap};

pub(crate) mod explain;
mod graph;
mod ifml;
mod inlay;
mod mox;
mod pipeline;
mod rosetta;
mod rune;
mod semantic_tokens;
pub mod studio;
#[cfg(test)]
mod tests;

use graph::*;
use ifml::*;
use mox::*;

/// The `source` field stamped on every diagnostic this server publishes.
const SOURCE_NAME: &str = "pherolang";

/// Which surface an open document belongs to, decided by URI extension at
/// open time.
///
/// `.mox` drives the salsa session and its rich [`phero_driver::NavigationIndex`];
/// every other supported surface is compiled one-shot by the driver and
/// navigated through the cross-surface [`graph::GraphSnapshot`] (the
/// directory's compiled artifacts plus one spanned surface index per file).
/// The publish pipeline stays per surface: `.ifml` through phero-ifml,
/// `.ddd`/`.actor`/`.dmn` with their sibling-artifact joins (pherolang#128,
/// pherolang#78). `.evt`/`.deploy`/`.uc`/`.cmmn` compile only inside
/// [`graph::GraphSnapshot`]'s builder, so they publish the diagnostics that
/// memoized compile stored (pherolang#255) rather than compiling twice; an
/// unknown file kind publishes nothing (it must never produce bogus `.mox`
/// errors).
///
/// This is a **host classifier**, not a second taxonomy: [`SurfaceKind`] is
/// the workspace's one surface identity (`phero_parser::Surface`, re-exported
/// by the driver), and this wrapper only adds the "not a pherolang surface"
/// case the LSP must handle (the CLI has no equivalent — it compiles an
/// unknown extension as a domain, its historical default).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DocumentSurface {
    Known(SurfaceKind),
    Other,
}

/// The filesystem path a document URI names, percent-decoded.
///
/// A `file:` URI's path may be percent-encoded (`%20`, …); this is the one
/// place the server turns a document URI into a path for surface decoding.
fn uri_path(uri: &Uri) -> PathBuf {
    PathBuf::from(uri.path().decode().to_string_lossy().into_owned())
}

/// `file:` URI for a host path — [`Uri::from_file_path`], made total for the
/// Studio worker. On `wasm32-unknown-unknown` (neither unix nor wasi)
/// `Path::is_absolute` demands a drive prefix, so a rooted
/// `/studio/support/x.ddd` counts as relative and `from_file_path` tries to
/// canonicalize it, fails, and returns `None` — every lookup keyed through it
/// then silently misses (an open buffer read from the seeded copy instead).
/// A rooted path is encoded directly there; native hosts are unchanged.
pub(crate) fn file_uri(path: &Path) -> Option<Uri> {
    #[cfg(target_arch = "wasm32")]
    if path.has_root() {
        let mut encoded = String::from("file://");
        for byte in path.to_str()?.bytes() {
            if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
                encoded.push(char::from(byte));
            } else {
                encoded.push_str(&format!("%{byte:02X}"));
            }
        }
        return encoded.parse().ok();
    }
    Uri::from_file_path(path)
}

/// The one path → surface decode in the server: [`SurfaceKind::of_path`]'s
/// exact extension rule. The document classifier and the semantic-token layer
/// both go through it, so an extension names the same surface everywhere in
/// the server (and the same one `pherolang check` compiles).
fn surface_of_path(path: &Path) -> Option<SurfaceKind> {
    SurfaceKind::of_path(path)
}

fn surface_for(uri: &Uri) -> DocumentSurface {
    surface_of_path(&uri_path(uri)).map_or(DocumentSurface::Other, DocumentSurface::Known)
}

/// The short file label a hover provenance footer names (the file name of
/// the document's URI).
fn file_label(uri: &Uri) -> String {
    uri.to_file_path()
        .and_then(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| uri.as_str().to_string())
}

/// One open document as the server sees it.
#[derive(Clone)]
struct Document {
    surface: DocumentSurface,
    text: String,
    version: i32,
    /// The salsa-tracked `.mox` source; `None` for every other surface.
    file: Option<SourceFile>,
}

/// The cross-surface graph snapshot cache: the directory it covers, the
/// `(uri, version)` signature of every open document in it, and the built
/// snapshot.
///
/// [`PheroBackend`] clears the cache on open, change, and close, so an edit
/// can never be served from a stale snapshot; the signature makes a hit
/// explicit (and would keep the cache honest if a future edit path forgot
/// to clear it).
struct GraphCache {
    directory: PathBuf,
    open: Vec<(String, i32)>,
    snapshot: Arc<graph::GraphSnapshot>,
}

/// Builds the language service every host runs — `pherolang lsp`, the
/// Studio worker, and the tests — with the Studio panels' custom requests
/// ([`studio::IMPACT`], [`studio::GENERATED`]) registered beside the LSP.
pub fn service(
    backend: impl FnOnce(Client) -> PheroBackend,
) -> (LspService<PheroBackend>, ClientSocket) {
    LspService::build(backend)
        .custom_method(studio::IMPACT, PheroBackend::impact)
        .custom_method(studio::GENERATED, PheroBackend::generated)
        .finish()
}

/// The pherolang language server backend.
pub struct PheroBackend {
    client: Client,
    documents: Mutex<HashMap<Uri, Document>>,
    db: Mutex<Database>,
    graph_cache: Mutex<Option<GraphCache>>,
    /// The per-file compile memo behind the graph snapshot (pherolang#254):
    /// a rebuild recompiles only the candidates whose content key moved.
    graph_memo: Mutex<graph::GraphMemo>,
    /// How many snapshot candidates have actually been compiled (memo
    /// misses only). Tests observe it to prove incremental invalidation;
    /// it is otherwise inert.
    compile_count: Arc<AtomicUsize>,
    /// The semantic-token answer per document, keyed by URI and stamped with
    /// the document version it was encoded from. Every open/change/close
    /// clears the entry, so a stale answer is never served; the version check
    /// is the second guard (and makes a repeated request cheap).
    semantic_cache: Mutex<HashMap<Uri, (i32, SemanticTokens)>>,
    /// The `import rune` content diagnostics published on `.rosetta`
    /// URIs, per owning `.mox` document (pherolang#398).
    rosetta_diagnostics: Mutex<rosetta::RosettaDiagnostics>,
    /// The position encoding `initialize` negotiated (RN15): UTF-8 when the
    /// client offers it, UTF-16 otherwise, and UTF-16 before `initialize`.
    encoding: std::sync::OnceLock<PositionEncoding>,
    /// The diagnostics last published per URI (ST7, pherolang#493): hover
    /// explains the coded diagnostic under the cursor from exactly what
    /// the editor shows, never a second compile.
    published: Mutex<HashMap<Uri, Vec<Diagnostic>>>,
    /// Whether the client opted into type inlay hints at `initialize` (ST7;
    /// off by default).
    inlay_hints: std::sync::OnceLock<bool>,
    /// Every file the server reads that is not an open document — imports,
    /// sibling candidates, decision tables, machine files, vocabulary
    /// snapshots — comes through this (ADR 0015, ST2): the disk for
    /// `pherolang lsp`, an in-memory tree for the browser worker.
    fs: Arc<dyn HostFs>,
}

impl PheroBackend {
    /// Creates a backend that talks to `client` and reads the disk.
    #[cfg(feature = "fs")]
    pub fn new(client: Client) -> Self {
        Self::with_fs(client, Arc::new(phero_driver::host_fs::DiskFs))
    }

    /// Creates a backend that talks to `client` and reads every file that is
    /// not an open document through `fs` (a host without a disk passes a
    /// [`phero_driver::host_fs::MemoryFs`]).
    pub fn with_fs(client: Client, fs: Arc<dyn HostFs>) -> Self {
        Self::with_compile_count(client, fs, Arc::new(AtomicUsize::new(0)))
    }

    /// Creates a backend with an externally observable compile counter
    /// (the incremental-snapshot tests, pherolang#254).
    #[cfg(test)]
    fn new_counted(client: Client, compile_count: Arc<AtomicUsize>) -> Self {
        Self::with_compile_count(
            client,
            Arc::new(phero_driver::host_fs::DiskFs),
            compile_count,
        )
    }

    fn with_compile_count(
        client: Client,
        fs: Arc<dyn HostFs>,
        compile_count: Arc<AtomicUsize>,
    ) -> Self {
        PheroBackend {
            client,
            documents: Mutex::new(HashMap::new()),
            db: Mutex::new(Database::new()),
            graph_cache: Mutex::new(None),
            graph_memo: Mutex::new(graph::GraphMemo::default()),
            compile_count,
            semantic_cache: Mutex::new(HashMap::new()),
            rosetta_diagnostics: Mutex::new(rosetta::RosettaDiagnostics::default()),
            encoding: std::sync::OnceLock::new(),
            published: Mutex::new(HashMap::new()),
            inlay_hints: std::sync::OnceLock::new(),
            fs,
        }
    }

    /// The filesystem every non-document read goes through.
    pub(super) fn fs(&self) -> &dyn HostFs {
        &*self.fs
    }

    /// The negotiated position encoding (UTF-16 until `initialize`).
    pub(super) fn encoding(&self) -> PositionEncoding {
        self.encoding.get().copied().unwrap_or_default()
    }

    /// A position map over `text` in the negotiated encoding — the one way
    /// the server converts positions (RN15).
    pub(super) fn positions(&self, text: &str) -> PositionMap {
        PositionMap::with_encoding(text, self.encoding())
    }

    /// Drops the cached graph snapshot: the open-document set or one
    /// document's text moved.
    fn invalidate_graph(&self) {
        *self.graph_cache.lock().unwrap() = None;
    }
}

/// The exact capability set pherolang declares, positions counted in
/// `encoding`.
fn capabilities(encoding: PositionEncoding) -> ServerCapabilities {
    ServerCapabilities {
        position_encoding: Some(encoding.kind()),
        // Ranged edits are applied in order against the text the previous
        // one left (RN15, sigil-lsp's sync).
        text_document_sync: Some(TextDocumentSyncCapability::Kind(
            TextDocumentSyncKind::INCREMENTAL,
        )),
        completion_provider: Some(CompletionOptions {
            // `[` and space are `.rosetta`'s (annotation names, attribute
            // types, RN15); the other surfaces ignore them.
            trigger_characters: Some(vec![".".to_string(), "[".to_string(), " ".to_string()]),
            ..CompletionOptions::default()
        }),
        hover_provider: Some(HoverProviderCapability::Simple(true)),
        document_symbol_provider: Some(OneOf::Left(true)),
        workspace_symbol_provider: Some(OneOf::Left(true)),
        code_action_provider: Some(CodeActionProviderCapability::Options(CodeActionOptions {
            code_action_kinds: Some(vec![CodeActionKind::QUICKFIX]),
            ..CodeActionOptions::default()
        })),
        definition_provider: Some(OneOf::Left(true)),
        references_provider: Some(OneOf::Left(true)),
        rename_provider: Some(OneOf::Left(true)),
        document_formatting_provider: Some(OneOf::Left(true)),
        semantic_tokens_provider: Some(SemanticTokensServerCapabilities::SemanticTokensOptions(
            SemanticTokensOptions {
                legend: semantic_tokens::legend(),
                full: Some(SemanticTokensFullOptions::Bool(true)),
                range: None,
                work_done_progress_options: WorkDoneProgressOptions::default(),
            },
        )),
        ..ServerCapabilities::default()
    }
}

impl LanguageServer for PheroBackend {
    async fn initialize(
        &self,
        params: InitializeParams,
    ) -> tower_lsp_server::jsonrpc::Result<InitializeResult> {
        // UTF-8 when the client offers it, else the protocol's UTF-16; the
        // first `initialize` fixes it for the session.
        let encoding = *self
            .encoding
            .get_or_init(|| PositionEncoding::negotiate(&params.capabilities));
        // Type inlay hints are opt-in (ST7): the capability is advertised
        // only to a client that asked for it.
        let inlay_hints = *self
            .inlay_hints
            .get_or_init(|| inlay::opted_in(params.initialization_options.as_ref()));
        let mut capabilities = capabilities(encoding);
        if inlay_hints {
            capabilities.inlay_hint_provider = Some(OneOf::Left(true));
        }
        Ok(InitializeResult {
            capabilities,
            // The standard `positionEncoding` capability carries the
            // choice; the clangd `offsetEncoding` extension stays off.
            offset_encoding: None,
            server_info: None,
        })
    }

    async fn did_open(&self, params: DidOpenTextDocumentParams) {
        let text_document = params.text_document;
        let uri = text_document.uri;
        let surface = surface_for(&uri);
        let file = match surface {
            DocumentSurface::Known(SurfaceKind::Mox) => {
                let db = self.db.lock().unwrap();
                Some(SourceFile::new(
                    &*db,
                    uri.to_string(),
                    text_document.text.clone(),
                ))
            }
            _ => None,
        };
        self.invalidate_graph();
        self.semantic_cache.lock().unwrap().remove(&uri);
        self.documents.lock().unwrap().insert(
            uri.clone(),
            Document {
                surface,
                text: text_document.text,
                version: text_document.version,
                file,
            },
        );
        self.publish(&uri, Some(text_document.version)).await;
    }

    async fn did_change(&self, params: DidChangeTextDocumentParams) {
        let uri = params.text_document.uri;
        if params.content_changes.is_empty() {
            return;
        }
        {
            let mut documents = self.documents.lock().unwrap();
            let Some(document) = documents.get_mut(&uri) else {
                return;
            };
            // Changes apply in order, each ranged one against the text the
            // previous left; a range-less change replaces the whole text.
            for change in params.content_changes {
                match change.range {
                    Some(range) => {
                        let span = self.positions(&document.text).span_for(range);
                        document
                            .text
                            .replace_range(span.start..span.end, &change.text);
                    }
                    None => document.text = change.text,
                }
            }
            let version = params.text_document.version;
            document.version = version;
            if let Some(file) = &mut document.file {
                let mut db = self.db.lock().unwrap();
                file.set_text(&mut *db).to(document.text.clone());
            }
        }
        self.invalidate_graph();
        self.semantic_cache.lock().unwrap().remove(&uri);
        self.publish(&uri, Some(params.text_document.version)).await;
    }

    async fn did_close(&self, params: DidCloseTextDocumentParams) {
        self.documents
            .lock()
            .unwrap()
            .remove(&params.text_document.uri);
        self.semantic_cache
            .lock()
            .unwrap()
            .remove(&params.text_document.uri);
        self.invalidate_graph();
        // A closed `.mox` stops owning its imported rosetta files'
        // diagnostics (pherolang#398).
        self.publish_rosetta(&params.text_document.uri, Vec::new())
            .await;
        self.send_diagnostics(params.text_document.uri, vec![], None)
            .await;
    }

    async fn shutdown(&self) -> tower_lsp_server::jsonrpc::Result<()> {
        Ok(())
    }

    async fn formatting(
        &self,
        params: DocumentFormattingParams,
    ) -> tower_lsp_server::jsonrpc::Result<Option<Vec<TextEdit>>> {
        let uri = params.text_document.uri;
        // Per-surface formatter dispatch; a surface without a formatter
        // (or a `.dmn` that no longer parses) yields no edit.
        let formatted = {
            let documents = self.documents.lock().unwrap();
            match documents.get(&uri) {
                Some(document) => match document.surface {
                    DocumentSurface::Known(SurfaceKind::Ifml) => {
                        Some(phero_ifml::format_ifml(&document.text))
                    }
                    DocumentSurface::Known(SurfaceKind::Dmn) => {
                        phero_syntax::format_dmn(&document.text).ok()
                    }
                    // RN17: a `.rosetta` with an unlexable region yields no
                    // edit.
                    DocumentSurface::Known(SurfaceKind::Rune) => {
                        phero_syntax::format_rune(&document.text).ok()
                    }
                    _ => None,
                },
                None => None,
            }
        };
        let Some(formatted) = formatted else {
            return Ok(None);
        };
        let documents = self.documents.lock().unwrap();
        let Some(document) = documents.get(&uri) else {
            return Ok(None);
        };
        let map = self.positions(&document.text);
        let end = map.position_for(document.text.len());
        if formatted == document.text {
            return Ok(None);
        }
        Ok(Some(vec![TextEdit {
            range: Range {
                start: Position {
                    line: 0,
                    character: 0,
                },
                end,
            },
            new_text: formatted,
        }]))
    }

    /// The whole document's semantic tokens, projected from the same
    /// compiler-backed highlighter every other rendering uses.
    ///
    /// The document snapshot is taken under the lock, the encoding runs
    /// outside it, and the answer is cached per `(uri, version)` until the
    /// next open/change/close clears it.
    async fn semantic_tokens_full(
        &self,
        params: SemanticTokensParams,
    ) -> tower_lsp_server::jsonrpc::Result<Option<SemanticTokensResult>> {
        let uri = params.text_document.uri;
        let Some((surface, text, version)) = ({
            let documents = self.documents.lock().unwrap();
            documents
                .get(&uri)
                .map(|document| (document.surface, document.text.clone(), document.version))
        }) else {
            return Ok(None);
        };
        if surface == DocumentSurface::Other {
            return Ok(None);
        }
        if let Some((cached_version, tokens)) = self.semantic_cache.lock().unwrap().get(&uri) {
            if *cached_version == version {
                return Ok(Some(SemanticTokensResult::Tokens(tokens.clone())));
            }
        }
        let Some(surface) = semantic_tokens::surface_of_uri(&uri) else {
            return Ok(None);
        };
        let result = phero_highlight::highlight(
            &text,
            surface,
            phero_highlight::HighlightOptions::default(),
        );
        let tokens = semantic_tokens::encode(&text, &result.spans, self.encoding());
        self.semantic_cache
            .lock()
            .unwrap()
            .insert(uri, (version, tokens.clone()));
        Ok(Some(SemanticTokensResult::Tokens(tokens)))
    }

    async fn goto_definition(
        &self,
        params: GotoDefinitionParams,
    ) -> tower_lsp_server::jsonrpc::Result<Option<GotoDefinitionResponse>> {
        let uri = params.text_document_position_params.text_document.uri;
        let position = params.text_document_position_params.position;
        if surface_for(&uri) == DocumentSurface::Known(SurfaceKind::Mox) {
            // `.mox` keeps its own index: it resolves typed references,
            // `opposite` ends, enum literals, and vocabulary facets the graph
            // deliberately does not model.
            let location = self.with_navigation(&uri, |map, index| {
                let offset = map.offset_for(position);
                let target = match index.at(offset) {
                    Lookup::Definition(_, definition) => definition,
                    Lookup::Reference(reference) => index.resolve(reference)?,
                    Lookup::None => return None,
                };
                Some(Location {
                    uri: uri.clone(),
                    range: map.range_for(target.name_span),
                })
            });
            return Ok(location.map(GotoDefinitionResponse::Scalar));
        }
        // Every other surface resolves through the cross-surface graph; an
        // unresolved reference answers "no location", never an error.
        if let Some(snapshot) = self.graph_snapshot(&uri) {
            if let Some(location) = graph_goto_definition(&snapshot, &uri, position) {
                return Ok(Some(GotoDefinitionResponse::Scalar(location)));
            }
        }
        // `.ifml` keeps its own declaration-to-declaration walk for the
        // free-string names (module uses, views) when the graph has no node
        // to bind.
        if surface_for(&uri) == DocumentSurface::Known(SurfaceKind::Ifml) {
            return Ok(self.with_ifml(&uri, |snapshot| {
                ifml_goto_definition(snapshot, uri.clone(), position)
            }));
        }
        Ok(None)
    }

    async fn hover(&self, params: HoverParams) -> tower_lsp_server::jsonrpc::Result<Option<Hover>> {
        let uri = params.text_document_position_params.text_document.uri;
        let position = params.text_document_position_params.position;
        let hover = self.symbol_hover(&uri, position)?;
        // A coded diagnostic under the cursor adds its `pherolang explain`
        // entry (ST7) — after the symbol's hover, or on its own.
        let explanations = self
            .published
            .lock()
            .unwrap()
            .get(&uri)
            .and_then(|diagnostics| explain::explanations(diagnostics, position));
        Ok(explain::with_explanations(hover, explanations))
    }

    async fn inlay_hint(
        &self,
        params: InlayHintParams,
    ) -> tower_lsp_server::jsonrpc::Result<Option<Vec<InlayHint>>> {
        let hints = self.type_hints(&params.text_document.uri, params.range);
        Ok((!hints.is_empty()).then_some(hints))
    }

    async fn symbol(
        &self,
        params: WorkspaceSymbolParams,
    ) -> tower_lsp_server::jsonrpc::Result<Option<WorkspaceSymbolResponse>> {
        Ok(Some(WorkspaceSymbolResponse::Flat(
            self.workspace_symbols(&params.query),
        )))
    }

    #[allow(deprecated)] // `DocumentSymbol::deprecated` must be set explicitly
    async fn document_symbol(
        &self,
        params: DocumentSymbolParams,
    ) -> tower_lsp_server::jsonrpc::Result<Option<DocumentSymbolResponse>> {
        let uri = params.text_document.uri;
        if surface_for(&uri) == DocumentSurface::Known(SurfaceKind::Mox) {
            let symbols = self.with_navigation(&uri, |map, index| {
                let roots: Vec<DocumentSymbol> = index
                    .definitions()
                    .filter(|(_, definition)| definition.owner.is_none())
                    .map(|(id, definition)| DocumentSymbol {
                        name: definition.name.clone(),
                        detail: None,
                        kind: lsp_symbol_kind(definition.kind),
                        tags: None,
                        deprecated: None,
                        range: map.range_for(definition.full_span),
                        selection_range: map.range_for(definition.name_span),
                        children: Some(
                            index
                                .definitions()
                                .filter(|(_, child)| child.owner == Some(id))
                                .map(|(child_id, _)| leaf_symbol(index, child_id, map))
                                .collect(),
                        ),
                    })
                    .collect();
                Some(DocumentSymbolResponse::Nested(roots))
            });
            return Ok(symbols);
        }
        // `.ifml`'s outline carries its module `use` sites nested under their
        // declarations — richer than the flat surface index.
        if surface_for(&uri) == DocumentSurface::Known(SurfaceKind::Ifml) {
            if let Some(symbols) = self.with_ifml(&uri, ifml_document_symbols) {
                return Ok(Some(symbols));
            }
        }
        // Every other surface: one symbol per `SurfaceIndex` declaration.
        let symbols = self
            .graph_snapshot(&uri)
            .and_then(|snapshot| graph_document_symbols(&snapshot, &uri));
        Ok(symbols)
    }

    async fn completion(
        &self,
        params: CompletionParams,
    ) -> tower_lsp_server::jsonrpc::Result<Option<CompletionResponse>> {
        let uri = params.text_document_position.text_document.uri;
        let position = params.text_document_position.position;
        let surface = surface_for(&uri);
        if surface == DocumentSurface::Known(SurfaceKind::Rune) {
            return Ok(self.rune_completion(&uri, position));
        }
        // `[` and space trigger `.rosetta` completion only.
        let rune_trigger = params
            .context
            .as_ref()
            .and_then(|context| context.trigger_character.as_deref())
            .is_some_and(|trigger| trigger == "[" || trigger == " ");
        if rune_trigger {
            return Ok(None);
        }
        if let Some(response) =
            self.with_ifml(&uri, |snapshot| ifml_completions(snapshot, position))
        {
            return Ok(Some(response));
        }
        // The navigation index's completions are `.mox`'s alone; another
        // surface must not be offered `.mox` keywords.
        if surface != DocumentSurface::Known(SurfaceKind::Mox) {
            return Ok(None);
        }
        let items = self.with_navigation(&uri, |map, index| {
            let text = map.text();
            let offset = map.offset_for(position);
            // (a) A type position: inside a reference, or with the caret
            // resting at the end of one.
            let lookup = if matches!(index.at(offset), Lookup::Reference(_)) {
                index.at(offset)
            } else {
                index.at(offset.saturating_sub(1))
            };
            if let Lookup::Reference(reference) = lookup {
                if !preceded_by_opposite(text, reference.span.start) {
                    return Some(CompletionResponse::Array(type_completions(index)));
                }
                return None;
            }
            // (b) A top-level line start: only whitespace so far on the
            // line, outside every declaration.
            let inside_declaration = index.definitions().any(|(_, definition)| {
                definition.full_span.start <= offset && offset <= definition.full_span.end
            });
            if at_line_start(text, offset) && !inside_declaration {
                return Some(CompletionResponse::Array(keyword_completions()));
            }
            // (c) Nothing to offer.
            None
        });
        Ok(items)
    }

    async fn code_action(
        &self,
        params: CodeActionParams,
    ) -> tower_lsp_server::jsonrpc::Result<Option<CodeActionResponse>> {
        let uri = params.text_document.uri;
        let requested = params.range;
        // `.ifml` quick fixes run over the compiled snapshot (its index
        // knows the interaction sites and the declaration layout); every
        // other surface needs only the document's text.
        let actions = if self.open_ifml_document(&uri) {
            self.with_ifml(&uri, |snapshot| {
                let mut actions = Vec::new();
                for diagnostic in &params.context.diagnostics {
                    // Only diagnostics that overlap the requested range.
                    let inside = diagnostic.range.start <= requested.end
                        && requested.start <= diagnostic.range.end;
                    if !inside {
                        continue;
                    }
                    actions.extend(ifml_quick_fix_actions(snapshot, &uri, diagnostic));
                }
                Some(CodeActionResponse::from(
                    actions
                        .into_iter()
                        .map(CodeActionOrCommand::CodeAction)
                        .collect::<Vec<_>>(),
                ))
            })
        } else {
            let text = self
                .documents
                .lock()
                .unwrap()
                .get(&uri)
                .map(|document| document.text.clone());
            text.map(|text| {
                let map = self.positions(&text);
                let mut actions = Vec::new();
                for diagnostic in &params.context.diagnostics {
                    // Only diagnostics that overlap the requested range.
                    let inside = diagnostic.range.start <= requested.end
                        && requested.start <= diagnostic.range.end;
                    if !inside {
                        continue;
                    }
                    actions.extend(quick_fix_actions(&uri, &text, &map, diagnostic));
                }
                CodeActionResponse::from(
                    actions
                        .into_iter()
                        .map(CodeActionOrCommand::CodeAction)
                        .collect::<Vec<_>>(),
                )
            })
        };
        Ok(actions)
    }

    async fn references(
        &self,
        params: ReferenceParams,
    ) -> tower_lsp_server::jsonrpc::Result<Option<Vec<Location>>> {
        let uri = params.text_document_position.text_document.uri;
        let position = params.text_document_position.position;
        let include_declaration = params.context.include_declaration;
        // `.ifml`'s free-string names are matched by name across every open
        // snapshot; the graph answers for every other surface (and for
        // `.ifml` sites outside its own walk).
        if self.open_ifml_document(&uri) {
            let snapshots = self.open_ifml_snapshots();
            if let Some(focused) = focused_snapshot(&snapshots, &uri) {
                if let Some(locations) =
                    ifml_references(focused, &snapshots, position, include_declaration)
                {
                    return Ok(locations);
                }
            }
        }
        // `.mox` references ride rename's resolver (the navigation index's
        // typed targets); the standalone handler declines rather than
        // answering from a second, partial table.
        if surface_for(&uri) == DocumentSurface::Known(SurfaceKind::Mox) {
            return Ok(None);
        }
        let locations = self
            .graph_snapshot(&uri)
            .and_then(|snapshot| graph_references(&snapshot, &uri, position, include_declaration));
        Ok(locations)
    }

    async fn prepare_rename(
        &self,
        params: TextDocumentPositionParams,
    ) -> tower_lsp_server::jsonrpc::Result<Option<PrepareRenameResponse>> {
        let uri = params.text_document.uri;
        let position = params.position;
        if self.open_ifml_document(&uri) {
            let snapshots = self.open_ifml_snapshots();
            if let Some(focused) = focused_snapshot(&snapshots, &uri) {
                if let Some(range) = ifml_prepare_rename(focused, position) {
                    return Ok(range.map(PrepareRenameResponse::Range));
                }
            }
        }
        if surface_for(&uri) == DocumentSurface::Known(SurfaceKind::Mox) {
            return Ok(None);
        }
        match self
            .graph_snapshot(&uri)
            .map(|snapshot| graph_prepare_rename(&snapshot, &uri, position))
        {
            Some(Ok(range)) => Ok(range.map(PrepareRenameResponse::Range)),
            Some(Err(message)) => Err(tower_lsp_server::jsonrpc::Error::invalid_params(message)),
            None => Ok(None),
        }
    }

    async fn rename(
        &self,
        params: RenameParams,
    ) -> tower_lsp_server::jsonrpc::Result<Option<WorkspaceEdit>> {
        if !is_identifier(&params.new_name) && !is_ifml_name(&params.new_name) {
            return Err(tower_lsp_server::jsonrpc::Error::invalid_params(
                "invalid identifier",
            ));
        }
        let uri = params.text_document_position.text_document.uri;
        let position = params.text_document_position.position;
        if self.open_ifml_document(&uri) {
            let snapshots = self.open_ifml_snapshots();
            if let Some(focused) = focused_snapshot(&snapshots, &uri) {
                if let Some(edit) =
                    ifml_rename(focused, &snapshots, uri.clone(), position, &params.new_name)
                {
                    return Ok(Some(edit));
                }
            }
        }
        if surface_for(&uri) == DocumentSurface::Known(SurfaceKind::Rune) {
            // A Rune name has its own shape and keyword list (RN15).
            if let Err(message) = rune::validate_new_name(&params.new_name) {
                return Err(tower_lsp_server::jsonrpc::Error::invalid_params(format!(
                    "cannot rename: {message}"
                )));
            }
        } else if !is_identifier(&params.new_name) {
            return Err(tower_lsp_server::jsonrpc::Error::invalid_params(
                "invalid identifier",
            ));
        }
        if surface_for(&uri) == DocumentSurface::Known(SurfaceKind::Mox) {
            let edit = self.with_navigation(&uri, |map, index| {
                let offset = map.offset_for(position);
                let target = match index.at(offset) {
                    Lookup::Definition(id, _) => id,
                    Lookup::Reference(reference) => index.resolve_id(reference)?,
                    Lookup::None => return None,
                };
                // The definition's name plus every mention that resolves to it,
                // latest source position first (safe for overlapping edits).
                let mut spans = index.references_to(target);
                spans.push(index.definition(target).name_span);
                spans.sort_unstable_by_key(|span| std::cmp::Reverse(span.start));
                let edits = spans
                    .into_iter()
                    .map(|span| TextEdit {
                        range: map.range_for(span),
                        new_text: params.new_name.clone(),
                    })
                    .collect();
                Some(WorkspaceEdit {
                    changes: Some([(uri.clone(), edits)].into_iter().collect()),
                    document_changes: None,
                    change_annotations: None,
                })
            });
            return Ok(edit);
        }
        match self
            .graph_snapshot(&uri)
            .map(|snapshot| graph_rename(&snapshot, &uri, position, &params.new_name))
        {
            Some(Ok(edit)) => Ok(edit),
            Some(Err(message)) => Err(tower_lsp_server::jsonrpc::Error::invalid_params(message)),
            None => Ok(None),
        }
    }
}

impl PheroBackend {
    /// The hover of the symbol under `position`: the `.mox` navigation
    /// rendering, `.ifml`'s own, or the cross-surface graph node's.
    fn symbol_hover(
        &self,
        uri: &Uri,
        position: Position,
    ) -> tower_lsp_server::jsonrpc::Result<Option<Hover>> {
        let uri = uri.clone();
        if surface_for(&uri) == DocumentSurface::Known(SurfaceKind::Mox) {
            let label = file_label(&uri);
            // An `actors { … }` member is a graph node (`actor`,
            // `capability`); the navigation index only knows it as a
            // generic feature, so prefer the graph hover when the snapshot
            // has one. Every other `.mox` definition keeps its rich
            // navigation rendering (signature, modifiers, doc comment).
            // ST7: an `expr` body is sliced from the document, and the
            // invariants the application's designs declare on the class (or
            // that mention the feature) come from the graph snapshot.
            let source = self
                .documents
                .lock()
                .unwrap()
                .get(&uri)
                .map(|document| document.text.clone());
            let facts = self
                .graph_snapshot(&uri)
                .and_then(|snapshot| {
                    let index = snapshot.index();
                    node_at(&snapshot, &index, &uri, position)
                        .map(|node| design_fact_lines(&snapshot, &index, node))
                })
                .unwrap_or_default();
            let found = self.with_navigation(&uri, |map, index| {
                let offset = map.offset_for(position);
                match index.at(offset) {
                    Lookup::Definition(def_id, definition) => {
                        let actor_member = definition.owner.is_some_and(|owner| {
                            index.definition(owner).kind == SymbolKind::Actors
                        });
                        Some((
                            actor_member,
                            crate::hover::hover_markdown_in(
                                index,
                                def_id,
                                crate::hover::HoverProvenance {
                                    surface: phero_highlight::Surface::Mox,
                                    file: &label,
                                },
                                crate::hover::HoverContext {
                                    source: source.as_deref(),
                                    facts: &facts,
                                },
                            ),
                        ))
                    }
                    _ => None,
                }
            });
            let Some((actor_member, markdown)) = found else {
                return Ok(None);
            };
            if actor_member {
                if let Some(hover) = self
                    .graph_snapshot(&uri)
                    .and_then(|snapshot| graph_hover(&snapshot, &uri, position))
                {
                    return Ok(Some(hover));
                }
            }
            return Ok(Some(Hover {
                contents: HoverContents::Markup(MarkupContent {
                    kind: MarkupKind::Markdown,
                    value: markdown,
                }),
                range: None,
            }));
        }
        // `.ifml`'s own hover (the module signature, the declaration kind)
        // wins where it has an answer; the graph enriches the rest.
        if surface_for(&uri) == DocumentSurface::Known(SurfaceKind::Ifml) {
            if let Some(hover) = self.with_ifml(&uri, |snapshot| ifml_hover(snapshot, position)) {
                return Ok(Some(hover));
            }
        }
        let snapshot = self.graph_snapshot(&uri);
        let hover = snapshot
            .as_ref()
            .and_then(|snapshot| graph_hover(snapshot, &uri, position));
        if hover.is_none() && surface_for(&uri) == DocumentSurface::Known(SurfaceKind::Rune) {
            // A reference into the Rune built-in library has no node, but
            // still hovers from the resolver (RN15).
            let builtin = snapshot
                .as_ref()
                .and_then(|snapshot| reference_at(snapshot, &uri, position))
                .and_then(|(written, annotation)| {
                    let state = self.rune_state(&uri)?;
                    rune::builtin_hover(
                        state.compilation.resolution.as_deref()?,
                        &state.key,
                        &written,
                        annotation,
                    )
                });
            return Ok(builtin.map(|value| Hover {
                contents: HoverContents::Markup(MarkupContent {
                    kind: MarkupKind::Markdown,
                    value,
                }),
                range: None,
            }));
        }
        Ok(hover)
    }
}

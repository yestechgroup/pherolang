# The Rune language server

`sigil-lsp`, the standalone Rune DSL language server, was retired in RN15
(pherolang#406, ADR 0012). `.rosetta` files are served by the one Phero Lang
server, `pherolang lsp`, from the same directory-scoped graph snapshot as
every other surface.

- Editor setup, VS Code included: [docs/EDITORS.md](../EDITORS.md).
- The editor contract (resolution, rename ownership, positions, the Rune
  rows): [docs/GRAPH.md](../GRAPH.md#the-lsp-contract).
- The VS Code extension: [editors/vscode](../../editors/vscode/README.md).

What changed for a sigil-lsp user:

- **Rename is document-scoped.** A rename edits the declaration and its uses
  in the document that declares it; renaming another file's declaration is
  refused, naming that file. sigil-lsp renamed across the workspace.
- **Document symbols are flat**, one per declaration with its namespace-
  qualified name, as for every graph surface.
- **The built-in library has no location.** A reference to `int` or
  `metadata` hovers with its kind and definition but go-to-definition answers
  nothing; sigil-lsp answered `builtin:` URIs editors could not open.
- **Workspace symbols** search the directories of open documents.
- **Positions** are UTF-8 when the client offers it, else UTF-16, as before.
- The test-only `sigil/textDocument` request is gone.

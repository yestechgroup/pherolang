# Phero Lang for VS Code

Language support for every Phero Lang surface, `.rosetta` (Rune) models
included:

- **Language server**: the `pherolang lsp` subcommand of the `pherolang`
  binary. It provides diagnostics, go-to-definition, references, rename,
  hover, document and workspace symbols, completion and semantic tokens. The
  editor contract is [docs/GRAPH.md](../../docs/GRAPH.md#the-lsp-contract).
- **Syntax highlighting** from the TextMate grammars the compiler generates
  (`pherolang grammar`, in `site/packages/highlighting/`).
- **Editing niceties**: comment toggling and bracket auto-closing, from the
  generated language configurations.

`npm run sync-grammar` copies the grammars and language configurations in
(`vsce package` also runs it); the copies are gitignored, so never edit them
by hand. It also writes the manifest's language list from
`site/data/surfaces.json`, the one surface table; `node sync-grammar.mjs
--check` fails when `package.json` drifts from it.

## The language server

The extension starts `pherolang lsp`. Build or install the binary from the
repository root:

```sh
cargo install --path crates/phero-cli
```

## Developing the extension

1. Run `npm install` and `npm run sync-grammar` in `editors/vscode`.
2. Open `editors/vscode` in VS Code and press F5 to start an Extension
   Development Host.
3. Point `pherolang.server.path` at a built binary if it is not on `PATH`:

```jsonc
// .vscode/settings.json
{
  "pherolang.server.path": "/absolute/path/to/target/release/pherolang"
}
```

## Packaging

```sh
cd editors/vscode
npm install
npx @vscode/vsce package
code --install-extension pherolang-0.1.0.vsix
```

## Settings

| Setting | Default | Meaning |
| --- | --- | --- |
| `pherolang.server.path` | `pherolang` | Binary path or command name |
| `pherolang.server.args` | `["lsp"]` | The arguments that start the server |
| `pherolang.trace.server` | `off` | LSP wire tracing in the output panel |

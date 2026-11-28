# Editors and the language server

`pherolang lsp` serves a language server over **stdin/stdout** — the standard
Language Server Protocol transport. It takes no flags and listens on no
port: your editor starts the process, speaks LSP to it over pipes, and owns
its lifetime. Any editor that can drive a stdio language server gets the same
server; for VS Code the repository ships a thin client extension,
[`editors/vscode`](../editors/vscode/README.md).

## What the server provides

Verified against `pherolang 0.4.0` by driving the `initialize` handshake by
hand — the server advertises:

| Capability | Notes |
|---|---|
| hover | types and documentation from the compiler's own resolution |
| go-to-definition / find-references | resolution is the graph index's; an unbindable reference yields no location, never an error |
| rename | declaration-owned and **document-scoped** — a cross-document rename is refused, naming the owning file |
| completions | triggered on `.`; `.rosetta` also on `[` and space (annotation names and attributes, attribute types, `displayName`, top-level keywords) |
| formatting | the per-surface formatter, preserving comments |
| document symbols | the file's outline |
| workspace symbols | a case-insensitive substring search over the declarations in every directory with an open document |
| semantic tokens | the compiler-backed highlighting taxonomy (`docs/HIGHLIGHTING.md`) |
| code actions (quickfix) | where the compiler knows the fix |
| text sync | incremental: ranged edits apply in order |
| position encoding | UTF-8 when the client offers it (`general.positionEncodings`), else the protocol's UTF-16 |

The scoping contract — one graph snapshot per directory, how surfaces
resolve, and what the editor shares with `pherolang graph build` — is owned
by [GRAPH.md](GRAPH.md#the-lsp-contract); this page deliberately does not
restate it. All eleven surfaces (`.mox`, `.actor`, `.ddd`, `.evt`, `.dmn`,
`.deploy`, `.uc`, `.cmmn`, `.ifml`, `.intent`, `.rosetta`) are served by the
one process. A `.rosetta` file compiles with the Rune files around it and
navigates through the same graph snapshot as the other surfaces (RN15); a
reference into the Rune built-in library hovers but has no location. The
diagnostics of a `.mox` file's `import sigil` content are published on the
rosetta file itself, and the `.mox` gets one error on the `import sigil` line
naming the broken file (pherolang#398).

A ten-second smoke test without an editor: start `pherolang lsp` in a
terminal, paste a framed `initialize` request, and read the capabilities
response; `shutdown` + `exit` terminates the process with code 0.

## Neovim

> **Untested.** The project has not executed this setup (no Neovim in the
> development environment). It uses only documented Neovim APIs
> (`vim.filetype.add`, `vim.lsp.start`) and is the standard shape for a
> stdio server — but verify against your Neovim version (≥ 0.8 for
> `vim.lsp.start`).

Neovim does not know the Phero Lang file extensions, so teach it the
filetypes first, then start the server per buffer:

```lua
-- ~/.config/nvim/lua/pherolang.lua, required from init.lua
vim.filetype.add({
  extension = {
    mox = 'mox', actor = 'actor', ddd = 'ddd', evt = 'evt', dmn = 'dmn',
    deploy = 'deploy', uc = 'uc', cmmn = 'cmmn', ifml = 'ifml',
    intent = 'intent', rosetta = 'rosetta',
  },
})

vim.api.nvim_create_autocmd('FileType', {
  pattern = {
    'mox', 'actor', 'ddd', 'evt', 'dmn', 'deploy', 'uc', 'cmmn', 'ifml',
    'intent', 'rosetta',
  },
  callback = function(args)
    vim.lsp.start({
      name = 'pherolang',
      cmd = { 'pherolang', 'lsp' },
      root_dir = vim.fs.root(args.file, { '.git' }),
    })
  end,
})
```

## VS Code

The extension in [`editors/vscode`](../editors/vscode/README.md) starts
`pherolang lsp` and contributes the eleven languages with the
compiler-generated grammars (it replaces sigil's `.rosetta`-only extension,
RN15). Its settings are `pherolang.server.path` (default `pherolang`),
`pherolang.server.args` (default `["lsp"]`) and `pherolang.trace.server`.

## Helix

> **Untested** against the full surface list; the `.rosetta` entry is the
> one sigil's documentation carried. Add one `[[language]]` table per
> surface you use.

```toml
# ~/.config/helix/languages.toml
[[language]]
name = "rosetta"
scope = "source.rosetta"
file-types = ["rosetta"]
language-servers = ["pherolang"]
comment-tokens = ["//"]
indent = { tab-width = 4, unit = "    " }

[language-server.pherolang]
command = "pherolang"
args = ["lsp"]
```

## Emacs (eglot)

> **Untested.** The mode below is the minimal one sigil's documentation
> carried for `.rosetta`; repeat the `auto-mode-alist` and
> `eglot-server-programs` entries for each surface you use.

```elisp
(define-derived-mode rosetta-mode prog-mode "Rosetta"
  (setq-local comment-start "// ")
  (setq-local comment-end ""))
(add-to-list 'auto-mode-alist '("\\.rosetta\\'" . rosetta-mode))
(add-to-list 'eglot-server-programs '(rosetta-mode . ("pherolang" "lsp")))
```

## Zed

> **Untested.** Zed runs custom language servers natively, but a server is
> only *attached to a file type* through a language definition, and Phero
> Lang is not one of Zed's built-in languages — so fully wiring it wants a
> small Zed extension that declares the languages. The server half alone is
> configured in user settings:

```json
// ~/.config/zed/settings.json
{
  "lsp": {
    "pherolang": {
      "binary": { "path": "/usr/local/bin/pherolang", "arguments": ["lsp"] }
    }
  }
}
```

Until a language extension maps the eleven extensions to the `pherolang`
server, Zed will start it for nothing; the extension is the remaining work,
and this repository does not ship one.

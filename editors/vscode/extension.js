// The Phero Lang client for VS Code: one language server, `pherolang lsp`,
// for every surface the manifest contributes (RN15). Dependency-light: only
// vscode-languageclient.
const { LanguageClient, TransportKind } = require("vscode-languageclient/node");
const vscode = require("vscode");
const manifest = require("./package.json");

let client;

function activate(context) {
  const config = vscode.workspace.getConfiguration("pherolang");
  const command = config.get("server.path", "pherolang");
  const args = config.get("server.args", ["lsp"]);

  const serverOptions = {
    run: { command, args, transport: TransportKind.stdio },
    debug: { command, args, transport: TransportKind.stdio },
  };

  // Every contributed language, from files and from unsaved buffers.
  const documentSelector = manifest.contributes.languages.flatMap((language) => [
    { language: language.id, scheme: "file" },
    { language: language.id, scheme: "untitled" },
  ]);

  const clientOptions = {
    documentSelector,
    synchronize: { configurationSection: "pherolang" },
    outputChannelName: "Phero Lang",
  };

  client = new LanguageClient("pherolang", "Phero Lang", serverOptions, clientOptions);
  context.subscriptions.push(client);
  return client.start();
}

function deactivate() {
  return client ? client.stop() : undefined;
}

module.exports = { activate, deactivate };

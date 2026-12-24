// Starts `tym lsp` for the .ty files of the workspace.
const { workspace } = require("vscode");
const { LanguageClient } = require("vscode-languageclient/node");

let client;

function activate() {
  const command = workspace.getConfiguration("tymaat").get("path") || "tym";
  const server = { command, args: ["lsp"] };
  client = new LanguageClient(
    "tymaat",
    "tymaat",
    { run: server, debug: server },
    { documentSelector: [{ language: "tymaat" }] },
  );
  return client.start();
}

function deactivate() {
  return client ? client.stop() : undefined;
}

module.exports = { activate, deactivate };

// Starts `tym lsp` for the .ty files of the workspace: colors, go to
// definition of [[...]], hover, references, outline, completion after [[,
// formatting and the errors of `tym check`.
const fs = require("fs");
const os = require("os");
const path = require("path");
const { window, workspace } = require("vscode");
const { LanguageClient } = require("vscode-languageclient/node");

let client;

// The binary: the setting, then tym or tymaat in PATH, then the folders
// where installers put it; an editor started from the desktop may not see
// the PATH of the shell.
function program() {
  const set = workspace.getConfiguration("tymaat").get("path");
  if (set) {
    return set;
  }
  const dirs = (process.env.PATH || "").split(path.delimiter).concat([
    path.join(os.homedir(), ".local", "bin"),
    path.join(os.homedir(), ".cargo", "bin"),
    path.join(os.homedir(), ".nix-profile", "bin"),
    "/opt/homebrew/bin",
    "/usr/local/bin",
    "/run/current-system/sw/bin",
  ]);
  for (const dir of dirs) {
    for (const name of ["tym", "tymaat"]) {
      const candidate = path.join(dir, name);
      try {
        fs.accessSync(candidate, fs.constants.X_OK);
        return candidate;
      } catch (_) {
        // not here
      }
    }
  }
  return "tym";
}

function activate(context) {
  const server = { command: program(), args: ["lsp"] };
  client = new LanguageClient(
    "tymaat",
    "tymaat",
    { run: server, debug: server },
    { documentSelector: [{ scheme: "file", language: "tymaat" }] },
  );
  return client.start().catch((error) => {
    window.showErrorMessage(
      `tymaat: cannot start "${server.command} lsp" (${error.message}). ` +
        "Install tymaat (https://github.com/x71c9/tymaat) or set tymaat.path.",
    );
  });
}

function deactivate() {
  return client ? client.stop() : undefined;
}

module.exports = { activate, deactivate };

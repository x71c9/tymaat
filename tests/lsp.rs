//! A whole session of `tym lsp`, in memory, on a copy of the minimal
//! fixture.

mod common;

use std::path::Path;
use std::thread;

use lsp_server::{Connection, Message, Notification, Request, RequestId};
use serde_json::{Value, json};
use url::Url;

use common::Project;

struct Client {
  connection: Connection,
  next: i32,
  /// The last diagnostics published, by URI.
  diagnostics: std::collections::BTreeMap<String, Value>,
  server: Option<thread::JoinHandle<Result<(), String>>>,
  /// The token types of the legend, by index.
  legend: Vec<String>,
}

impl Client {
  fn start(root: &Path) -> Self {
    let (server, connection) = Connection::memory();
    let handle = thread::spawn(move || tymaat::lsp::serve(server));
    let mut client = Self {
      connection,
      next: 0,
      diagnostics: Default::default(),
      server: Some(handle),
      legend: Vec::new(),
    };
    let uri = Url::from_file_path(root).unwrap().to_string();
    let init = client.request(
      "initialize",
      json!({ "capabilities": {}, "workspaceFolders": [{ "uri": uri, "name": "p" }] }),
    );
    client.legend =
      init["capabilities"]["semanticTokensProvider"]["legend"]["tokenTypes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t.as_str().unwrap().to_string())
        .collect();
    client.notify("initialized", json!({}));
    client
  }

  fn notify(&self, method: &str, params: Value) {
    self
      .connection
      .sender
      .send(Notification::new(method.into(), params).into())
      .unwrap();
  }

  fn request(&mut self, method: &str, params: Value) -> Value {
    self.next += 1;
    let id = RequestId::from(self.next);
    self
      .connection
      .sender
      .send(Request::new(id.clone(), method.into(), params).into())
      .unwrap();
    loop {
      match self.connection.receiver.recv().unwrap() {
        Message::Response(response) if response.id == id => {
          return response.response_result.expect("an error response");
        }
        Message::Notification(n)
          if n.method == "textDocument/publishDiagnostics" =>
        {
          let uri = n.params["uri"].as_str().unwrap().to_string();
          self
            .diagnostics
            .insert(uri, n.params["diagnostics"].clone());
        }
        _ => {}
      }
    }
  }

  /// Waits for the diagnostics that follow a change: a request is answered
  /// after them, since the server works in order.
  fn settle(&mut self) {
    self.request(
      "textDocument/documentSymbol",
      json!({ "textDocument": { "uri": "file:///none.ty" } }),
    );
  }

  fn stop(mut self) {
    self.request("shutdown", Value::Null);
    self.notify("exit", Value::Null);
    self.server.take().unwrap().join().unwrap().unwrap();
  }
}

fn uri(project: &Project, file: &str) -> String {
  Url::from_file_path(project.root.join(file))
    .unwrap()
    .to_string()
}

fn at(uri: &str, line: u32, character: u32) -> Value {
  json!({ "textDocument": { "uri": uri }, "position": { "line": line, "character": character } })
}

#[test]
fn colors_definition_hover_references_and_symbols() {
  let project = Project::new("minimal");
  let main = uri(&project, "spec/main.ty");
  let mut client = Client::start(&project.root);

  let tokens = client.request(
    "textDocument/semanticTokens/full",
    json!({ "textDocument": { "uri": main } }),
  );
  let data: Vec<u64> = tokens["data"]
    .as_array()
    .unwrap()
    .iter()
    .map(|v| v.as_u64().unwrap())
    .collect();
  // [greet]: line 0, column 0, 7 long, function, declaration
  assert_eq!(&data[..5], &[0, 0, 7, 0, 1]);
  assert_eq!(client.legend[0], "function");
  // the last token is [[greet]] on line 10, column 35, function
  assert_eq!(&data[data.len() - 5..], &[1, 35, 9, 0, 0]);
  // the text of the examples is an event
  let kinds: Vec<&str> = data
    .chunks(5)
    .map(|t| client.legend[t[3] as usize].as_str())
    .collect();
  assert!(kinds.contains(&"event"), "{kinds:?}");
  assert!(!kinds.contains(&"string"), "{kinds:?}");

  // [[greet]] in farewell, line 10
  let definition = client.request("textDocument/definition", at(&main, 10, 38));
  assert_eq!(definition["uri"], main);
  assert_eq!(definition["range"]["start"]["line"], 0);
  assert_eq!(definition["range"]["end"]["character"], 7);

  let hover = client.request("textDocument/hover", at(&main, 10, 38));
  let text = hover["contents"]["value"].as_str().unwrap();
  assert!(text.contains("**[greet]** · spec/main.ty:1"), "{text}");
  assert!(text.contains("An empty name gives"), "{text}");

  let hover = client.request("textDocument/hover", at(&main, 0, 2));
  let text = hover["contents"]["value"].as_str().unwrap();
  assert!(text.contains("cited by [farewell]"), "{text}");

  let references = client.request(
    "textDocument/references",
    json!({ "textDocument": { "uri": main }, "position": { "line": 0, "character": 1 },
            "context": { "includeDeclaration": true } }),
  );
  let lines: Vec<u64> = references
    .as_array()
    .unwrap()
    .iter()
    .map(|l| l["range"]["start"]["line"].as_u64().unwrap())
    .collect();
  assert_eq!(lines, [0, 10]);

  let symbols = client.request(
    "textDocument/documentSymbol",
    json!({ "textDocument": { "uri": main } }),
  );
  let names: Vec<&str> = symbols
    .as_array()
    .unwrap()
    .iter()
    .map(|s| s["name"].as_str().unwrap())
    .collect();
  assert_eq!(names, ["[greet]", "[farewell]"]);
  assert_eq!(symbols[0]["range"]["end"]["line"], 8);
  client.stop();
}

#[test]
fn unsaved_text_gives_errors_and_completion() {
  let project = Project::new("minimal");
  let main = uri(&project, "spec/main.ty");
  let mut client = Client::start(&project.root);
  let text = "[greet]\nHello è.\n\n[farewell]\nUses [[gret]] and [[gr\n";
  client.notify(
    "textDocument/didOpen",
    json!({ "textDocument": { "uri": main, "languageId": "tymaat", "version": 1, "text": text } }),
  );
  client.settle();
  let diagnostics = client.diagnostics[&main].as_array().unwrap().clone();
  assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
  let message = diagnostics[0]["message"].as_str().unwrap();
  assert!(message.contains("[[gret]] names no section"), "{message}");
  assert!(message.contains("did you mean [[greet]]?"), "{message}");
  assert_eq!(diagnostics[0]["range"]["start"]["character"], 5);
  assert_eq!(diagnostics[0]["range"]["end"]["character"], 13);

  let items = client.request("textDocument/completion", at(&main, 4, 22));
  let labels: Vec<&str> = items
    .as_array()
    .unwrap()
    .iter()
    .map(|i| i["label"].as_str().unwrap())
    .collect();
  assert_eq!(labels, ["greet", "farewell"]);
  assert_eq!(items[0]["textEdit"]["newText"], "greet]]");
  assert_eq!(items[0]["textEdit"]["range"]["start"]["character"], 20);

  // fixed: the diagnostics are cleared
  client.notify(
    "textDocument/didChange",
    json!({ "textDocument": { "uri": main, "version": 2 },
            "contentChanges": [{ "text": "[greet]\nHello.\n\n[farewell]\nUses [[greet]].\n" }] }),
  );
  client.settle();
  assert_eq!(client.diagnostics[&main], json!([]));
  client.stop();
}

#[test]
fn formatting_returns_one_edit_with_the_formatted_text() {
  let project = Project::new("minimal");
  let main = uri(&project, "spec/main.ty");
  let mut client = Client::start(&project.root);
  let text = "[greet]   \n\n\ngreet(name)   \n\n\n\n[farewell]\nbye\n\n";
  client.notify(
    "textDocument/didOpen",
    json!({ "textDocument": { "uri": main, "languageId": "tymaat", "version": 1, "text": text } }),
  );
  let edits = client.request(
    "textDocument/formatting",
    json!({ "textDocument": { "uri": main }, "options": { "tabSize": 2, "insertSpaces": true } }),
  );
  assert_eq!(
    edits[0]["newText"],
    "[greet]\ngreet(name)\n\n[farewell]\nbye\n\n"
  );
  assert_eq!(edits[0]["range"]["end"]["line"], 10);
  assert_eq!(edits[0]["range"]["end"]["character"], 0);
  client.notify(
    "textDocument/didChange",
    json!({ "textDocument": { "uri": main, "version": 2 },
            "contentChanges": [{ "text": "[greet]\ngreet(name)\n" }] }),
  );
  let edits = client.request(
    "textDocument/formatting",
    json!({ "textDocument": { "uri": main }, "options": { "tabSize": 2, "insertSpaces": true } }),
  );
  assert_eq!(edits, json!([]));
  client.stop();
}

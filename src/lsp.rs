//! `tym lsp`: the language server of the `.ty` files, over standard input
//! and output, for every editor that speaks the Language Server Protocol.
//!
//! - Colors: semantic tokens of standard types, chosen by meaning, so that
//!   every color theme colors them: titles and references `function`
//!   (titles also `declaration`), parts `keyword`, text of the examples
//!   `event`, list markers `operator`, numbers `number`, constants such as
//!   `CART_EMPTY` `enumMember`, labels before `:` `property`, code between
//!   backticks `string`.
//! - `[[path]]`: go to definition, hover with the text of the section, find
//!   references, completion after `[[`.
//! - Errors and warnings of `tym check`, on every change, saved or not.
//! - Outline: one symbol per section.
//!
//! The text of the files open in the editor replaces the disk, saved or not;
//! the other files are read from the disk at every request. No AI, no
//! writes.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use lsp_server::{
  Connection, ErrorCode, Message, Notification, Request, Response,
};
use serde_json::{Value, json};
use url::Url;

use crate::config::{self, Config};
use crate::outcome::{Kind as ProblemKind, Outcome, Problem, Res};
use crate::spec::{self, Parsed, Resolved, Section};
use crate::tokens::{self, Kind};

const TOKEN_TYPES: [&str; 9] = [
  "function",
  "keyword",
  "event",
  "operator",
  "number",
  "enumMember",
  "property",
  "string",
  "comment",
];
const TOKEN_MODIFIERS: [&str; 1] = ["declaration"];
/// Lines of a section shown in the hover of a reference.
const HOVER_LINES: usize = 12;

/// Runs the server on standard input and output until the editor exits.
pub fn run() -> Res<Outcome> {
  let (connection, threads) = Connection::stdio();
  serve(connection).map_err(|e| {
    crate::outcome::Fail::system("tym lsp", e, "restart the language server")
  })?;
  threads.join().map_err(|e| {
    crate::outcome::Fail::system(
      "tym lsp",
      e.to_string(),
      "restart the language server",
    )
  })?;
  Ok(Outcome::Ok)
}

fn capabilities() -> Value {
  json!({
    "textDocumentSync": { "openClose": true, "change": 1, "save": true },
    "semanticTokensProvider": {
      "legend": { "tokenTypes": TOKEN_TYPES, "tokenModifiers": TOKEN_MODIFIERS },
      "full": true
    },
    "definitionProvider": true,
    "referencesProvider": true,
    "hoverProvider": true,
    "documentSymbolProvider": true,
    "documentFormattingProvider": true,
    "completionProvider": { "triggerCharacters": ["["] }
  })
}

/// Serves one editor on `connection`.
pub fn serve(connection: Connection) -> Result<(), String> {
  let (id, params) =
    connection.initialize_start().map_err(|e| e.to_string())?;
  connection
    .initialize_finish(
      id,
      json!({
        "capabilities": capabilities(),
        "serverInfo": { "name": "tym", "version": env!("CARGO_PKG_VERSION") }
      }),
    )
    .map_err(|e| e.to_string())?;
  let start = params["workspaceFolders"][0]["uri"]
    .as_str()
    .or_else(|| params["rootUri"].as_str())
    .and_then(path_of);
  let mut server = Server {
    project: start.as_deref().and_then(find_project),
    open: BTreeMap::new(),
    published: BTreeSet::new(),
    sender: connection.sender.clone(),
  };
  for message in &connection.receiver {
    match message {
      Message::Request(request) => {
        if connection
          .handle_shutdown(&request)
          .map_err(|e| e.to_string())?
        {
          return Ok(());
        }
        server.request(request);
      }
      Message::Notification(notification) => server.notification(notification),
      Message::Response(_) => {}
    }
  }
  Ok(())
}

/// The root of a project and its configuration.
struct Project {
  root: PathBuf,
  config: Config,
}

impl Project {
  fn spec_dir(&self) -> PathBuf {
    self.root.join(&self.config.spec_dir)
  }
}

/// The first folder from `start` upwards with `tymaat.ini`.
fn find_project(start: &Path) -> Option<Project> {
  let mut dir = Some(start);
  while let Some(d) = dir {
    if d.join(config::FILE).is_file() {
      let mut ignored = Vec::new();
      let config = config::load(d, &mut ignored)
        .unwrap_or_else(|_| Config::defaults(d.to_path_buf()));
      return Some(Project {
        root: d.to_path_buf(),
        config,
      });
    }
    dir = d.parent();
  }
  None
}

/// A project without `tymaat.ini`: the folder above `spec/`, or the folder
/// of the file with every `.ty` below it.
fn loose_project(file: &Path) -> Option<Project> {
  let dir = file.parent()?;
  let (root, spec_dir) = match dir.file_name() {
    Some(name) if name == "spec" => (dir.parent()?.to_path_buf(), "spec"),
    _ => (dir.to_path_buf(), "."),
  };
  let mut config = Config::defaults(root.clone());
  config.spec_dir = spec_dir.to_string();
  Some(Project { root, config })
}

fn path_of(uri: &str) -> Option<PathBuf> {
  Url::parse(uri).ok()?.to_file_path().ok()
}

fn uri_of(path: &Path) -> String {
  Url::from_file_path(path)
    .map(|u| u.to_string())
    .unwrap_or_default()
}

/// The specification as the editor sees it.
struct View {
  /// `(label, path, text)`, label relative to the root, `/` separated.
  files: Vec<(String, PathBuf, String)>,
  parsed: Parsed,
}

impl View {
  fn text(&self, label: &str) -> Option<&str> {
    self
      .files
      .iter()
      .find(|(l, _, _)| l == label)
      .map(|(_, _, t)| t.as_str())
  }

  fn path(&self, label: &str) -> Option<&Path> {
    self
      .files
      .iter()
      .find(|(l, _, _)| l == label)
      .map(|(_, p, _)| p.as_path())
  }

  fn label_of(&self, path: &Path) -> Option<&str> {
    self
      .files
      .iter()
      .find(|(_, p, _)| p == path)
      .map(|(l, _, _)| l.as_str())
  }

  fn section(&self, path: &str) -> Option<&Section> {
    self.parsed.spec.get(path)
  }

  fn paths(&self) -> Vec<String> {
    self
      .parsed
      .spec
      .sections
      .iter()
      .map(|s| s.path.clone())
      .collect()
  }

  /// The section that a written reference names, when exactly one.
  fn target(&self, written: &str) -> Option<&Section> {
    match spec::resolve(written, &self.paths()) {
      Resolved::One(path) => self.section(&path),
      _ => None,
    }
  }

  /// The line of a file, from 0.
  fn line(&self, label: &str, line: usize) -> &str {
    self
      .text(label)
      .and_then(|t| t.lines().nth(line))
      .map(|l| l.strip_suffix('\r').unwrap_or(l))
      .unwrap_or("")
  }
}

struct Server {
  project: Option<Project>,
  /// Text of the documents open in the editor, by path.
  open: BTreeMap<PathBuf, String>,
  /// Files with diagnostics published, to clear them when they go away.
  published: BTreeSet<PathBuf>,
  sender: crossbeam_channel::Sender<Message>,
}

impl Server {
  fn send(&self, message: impl Into<Message>) {
    let _ = self.sender.send(message.into());
  }

  fn view(&self) -> Option<View> {
    let project = self.project.as_ref()?;
    let dir = project.spec_dir();
    let mut paths = Vec::new();
    if dir.is_dir() {
      let _ = spec::collect(&dir, &mut paths);
    }
    for path in self.open.keys() {
      if path.starts_with(&dir) && !paths.contains(path) {
        paths.push(path.clone());
      }
    }
    paths.sort();
    let mut files = Vec::new();
    for path in paths {
      let text = match self.open.get(&path) {
        Some(text) => text.clone(),
        None => fs::read_to_string(&path).unwrap_or_default(),
      };
      let label = path
        .strip_prefix(&project.root)
        .unwrap_or(&path)
        .to_string_lossy()
        .replace('\\', "/");
      let label = label.strip_prefix("./").unwrap_or(&label).to_string();
      files.push((label, path, text));
    }
    let texts: Vec<(String, String)> = files
      .iter()
      .map(|(l, _, t)| (l.clone(), t.clone()))
      .collect();
    let parsed = spec::parse_all(&texts);
    Some(View { files, parsed })
  }

  fn notification(&mut self, notification: Notification) {
    let params = &notification.params;
    let uri = params["textDocument"]["uri"].as_str().unwrap_or("");
    let Some(path) = path_of(uri) else {
      return;
    };
    match notification.method.as_str() {
      "textDocument/didOpen" => {
        let text = params["textDocument"]["text"].as_str().unwrap_or("");
        self.open.insert(path.clone(), text.to_string());
        let outside = self
          .project
          .as_ref()
          .is_none_or(|p| !path.starts_with(p.spec_dir()));
        if outside {
          self.project = path
            .parent()
            .and_then(find_project)
            .filter(|p| path.starts_with(p.spec_dir()))
            .or_else(|| loose_project(&path));
        }
      }
      "textDocument/didChange" => {
        if let Some(text) = params["contentChanges"]
          .as_array()
          .and_then(|c| c.last())
          .and_then(|c| c["text"].as_str())
        {
          self.open.insert(path, text.to_string());
        }
      }
      "textDocument/didClose" => {
        self.open.remove(&path);
      }
      "textDocument/didSave" => {}
      _ => return,
    }
    self.publish();
  }

  fn request(&mut self, request: Request) {
    let id = request.id.clone();
    let params = &request.params;
    let result = match request.method.as_str() {
      "textDocument/semanticTokens/full" => Some(self.semantic_tokens(params)),
      "textDocument/definition" => Some(self.definition(params)),
      "textDocument/references" => Some(self.references(params)),
      "textDocument/hover" => Some(self.hover(params)),
      "textDocument/documentSymbol" => Some(self.symbols(params)),
      "textDocument/completion" => Some(self.completion(params)),
      "textDocument/formatting" => Some(self.formatting(params)),
      _ => None,
    };
    let response = match result {
      Some(value) => Response::new_ok(id, value),
      None => Response::new_err(
        id,
        ErrorCode::MethodNotFound as i32,
        format!("tym lsp does not answer {}", request.method),
      ),
    };
    self.send(response);
  }

  /// Text of a document: open in the editor, or on disk.
  fn document(&self, uri: &str) -> Option<(PathBuf, String)> {
    let path = path_of(uri)?;
    let text = match self.open.get(&path) {
      Some(text) => text.clone(),
      None => fs::read_to_string(&path).ok()?,
    };
    Some((path, text))
  }

  fn semantic_tokens(&self, params: &Value) -> Value {
    let uri = params["textDocument"]["uri"].as_str().unwrap_or("");
    let Some((_, text)) = self.document(uri) else {
      return json!({ "data": [] });
    };
    let lines: Vec<&str> = text.lines().collect();
    let mut data = Vec::new();
    let (mut last_line, mut last_start) = (0, 0);
    for token in tokens::tokens(&text) {
      let line = lines[token.line]
        .strip_suffix('\r')
        .unwrap_or(lines[token.line]);
      let start = utf16(&line[..token.start]);
      let length = utf16(&line[token.start..token.end]);
      let (kind, modifiers) = match token.kind {
        Kind::Title => (0, 1),
        Kind::Reference => (0, 0),
        Kind::Part | Kind::ExamplesPart => (1, 0),
        Kind::Example => (2, 0),
        Kind::Bullet | Kind::Ordinal => (3, 0),
        Kind::Number => (4, 0),
        Kind::Constant => (5, 0),
        Kind::Label => (6, 0),
        Kind::Code => (7, 0),
        Kind::Comment => (8, 0),
      };
      let delta_line = token.line - last_line;
      let delta_start = if delta_line == 0 {
        start - last_start
      } else {
        start
      };
      data.extend([delta_line, delta_start, length, kind, modifiers]);
      last_line = token.line;
      last_start = start;
    }
    json!({ "data": data })
  }

  /// The section at the position: a reference under the cursor, or the
  /// title on the line of the cursor; with the label of the file.
  fn at(&self, view: &View, params: &Value) -> Option<(String, Target)> {
    let uri = params["textDocument"]["uri"].as_str()?;
    let path = path_of(uri)?;
    let label = view.label_of(&path)?.to_string();
    let line_number = params["position"]["line"].as_u64()? as usize;
    let character = params["position"]["character"].as_u64()? as usize;
    let line = view.line(&label, line_number);
    let byte = byte_at(line, character);
    for (start, end, written) in spec::reference_spans(line.trim_end()) {
      if (start..=end).contains(&byte) {
        let section = view.target(&written)?;
        return Some((label, Target::Reference(section.path.clone())));
      }
    }
    if let spec::Title::Valid(path) = spec::title(line.trim_end()) {
      return Some((label, Target::Title(path)));
    }
    None
  }

  fn definition(&self, params: &Value) -> Value {
    let Some(view) = self.view() else {
      return Value::Null;
    };
    match self.at(&view, params) {
      Some((_, Target::Reference(path))) => view
        .section(&path)
        .map(|s| title_location(&view, s))
        .unwrap_or(Value::Null),
      _ => Value::Null,
    }
  }

  fn references(&self, params: &Value) -> Value {
    let Some(view) = self.view() else {
      return json!([]);
    };
    let Some((_, target)) = self.at(&view, params) else {
      return json!([]);
    };
    let path = target.path().to_string();
    let mut found = Vec::new();
    if params["context"]["includeDeclaration"].as_bool() == Some(true)
      && let Some(section) = view.section(&path)
    {
      found.push(title_location(&view, section));
    }
    for (label, line, start, end) in citations(&view, &path) {
      found.push(location(&view, &label, line, start, end));
    }
    json!(found)
  }

  fn hover(&self, params: &Value) -> Value {
    let Some(view) = self.view() else {
      return Value::Null;
    };
    let Some((_, target)) = self.at(&view, params) else {
      return Value::Null;
    };
    let text = match &target {
      Target::Reference(path) => {
        let Some(section) = view.section(path) else {
          return Value::Null;
        };
        let body: Vec<&str> = section
          .text
          .lines()
          .skip(1)
          .skip_while(|l| l.trim().is_empty())
          .collect();
        let shown = body.len().min(HOVER_LINES);
        let mut text = format!(
          "**[{}]** · {}\n\n```\n{}\n```",
          section.path,
          section.location(),
          body[..shown].join("\n")
        );
        if body.len() > shown {
          text.push_str(&format!("\n\n{} more lines", body.len() - shown));
        }
        text
      }
      Target::Title(path) => {
        let citing: BTreeSet<String> = citations(&view, path)
          .into_iter()
          .filter_map(|(file, line, _, _)| {
            section_at(&view, &file, line).map(|s| s.path.clone())
          })
          .collect();
        if citing.is_empty() {
          format!("**[{path}]** · cited by no section")
        } else {
          let list: Vec<String> =
            citing.iter().map(|p| format!("[{p}]")).collect();
          format!("**[{path}]** · cited by {}", list.join(", "))
        }
      }
    };
    json!({ "contents": { "kind": "markdown", "value": text } })
  }

  fn symbols(&self, params: &Value) -> Value {
    let Some(view) = self.view() else {
      return json!([]);
    };
    let uri = params["textDocument"]["uri"].as_str().unwrap_or("");
    let Some(label) =
      path_of(uri).and_then(|p| view.label_of(&p).map(String::from))
    else {
      return json!([]);
    };
    let sections: Vec<&Section> = view
      .parsed
      .spec
      .sections
      .iter()
      .filter(|s| s.file == label)
      .collect();
    let total = view.text(&label).map(|t| t.lines().count()).unwrap_or(0);
    let mut symbols = Vec::new();
    for (i, section) in sections.iter().enumerate() {
      let first = section.line - 1;
      let last = sections
        .get(i + 1)
        .map(|next| next.line.saturating_sub(2))
        .unwrap_or(total.saturating_sub(1))
        .max(first);
      let title = view.line(&label, first);
      let end_text = view.line(&label, last);
      let detail = section
        .text
        .lines()
        .skip(1)
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .to_string();
      symbols.push(json!({
        "name": format!("[{}]", section.path),
        "detail": detail,
        "kind": 5,
        "range": range(first, 0, last, utf16(end_text)),
        "selectionRange": range(first, 0, first, utf16(title.trim_end())),
      }));
    }
    json!(symbols)
  }

  fn completion(&self, params: &Value) -> Value {
    let Some(view) = self.view() else {
      return json!([]);
    };
    let uri = params["textDocument"]["uri"].as_str().unwrap_or("");
    let Some(label) =
      path_of(uri).and_then(|p| view.label_of(&p).map(String::from))
    else {
      return json!([]);
    };
    let line_number = params["position"]["line"].as_u64().unwrap_or(0) as usize;
    let character =
      params["position"]["character"].as_u64().unwrap_or(0) as usize;
    let line = view.line(&label, line_number);
    let byte = byte_at(line, character);
    let before = &line[..byte];
    let Some(open) = before.rfind("[[") else {
      return json!([]);
    };
    let typed = &before[open + 2..];
    if !typed
      .chars()
      .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    {
      return json!([]);
    }
    let closed = line[byte..].starts_with("]]");
    let start = utf16(&line[..open + 2]);
    let end = utf16(&line[..byte]) + if closed { 2 } else { 0 };
    let items: Vec<Value> = view
      .parsed
      .spec
      .sections
      .iter()
      .map(|section| {
        let first = section
          .text
          .lines()
          .skip(1)
          .find(|l| !l.trim().is_empty())
          .unwrap_or("");
        json!({
          "label": section.path,
          "kind": 18,
          "detail": section.location(),
          "documentation": first,
          "filterText": section.path,
          "textEdit": {
            "range": range(line_number, start, line_number, end),
            "newText": format!("{}]]", section.path),
          },
        })
      })
      .collect();
    json!(items)
  }

  /// The whole document formatted with `[format]` of `tymaat.ini`, as one
  /// edit; no edit when it is already formatted.
  fn formatting(&self, params: &Value) -> Value {
    let uri = params["textDocument"]["uri"].as_str().unwrap_or("");
    let Some((path, text)) = self.document(uri) else {
      return json!([]);
    };
    let style = path
      .parent()
      .and_then(find_project)
      .map(|p| p.config.format)
      .unwrap_or_default();
    let formatted = crate::format::format(&text, &style);
    if formatted == text {
      return json!([]);
    }
    let line = text.matches('\n').count();
    let last = text.rsplit('\n').next().unwrap_or("");
    json!([{ "range": range(0, 0, line, utf16(last)), "newText": formatted }])
  }

  /// Errors and warnings of `tym check` for every file of the specification.
  fn publish(&mut self) {
    let Some(view) = self.view() else {
      return;
    };
    let mut by_file: BTreeMap<PathBuf, Vec<Value>> = BTreeMap::new();
    for (_, path, _) in &view.files {
      by_file.insert(path.clone(), Vec::new());
    }
    let problems = view.parsed.errors.iter().chain(&view.parsed.warnings);
    for problem in problems {
      if let Some((path, diagnostic)) = diagnostic(&view, problem) {
        by_file.entry(path).or_default().push(diagnostic);
      }
    }
    for path in std::mem::take(&mut self.published) {
      by_file.entry(path).or_default();
    }
    for (path, diagnostics) in by_file {
      if !diagnostics.is_empty() {
        self.published.insert(path.clone());
      }
      self.send(Notification::new(
        "textDocument/publishDiagnostics".to_string(),
        json!({ "uri": uri_of(&path), "diagnostics": diagnostics }),
      ));
    }
  }
}

enum Target {
  /// A `[[...]]` under the cursor, by the path of the section it names.
  Reference(String),
  /// The title on the line of the cursor.
  Title(String),
}

impl Target {
  fn path(&self) -> &str {
    match self {
      Target::Reference(path) | Target::Title(path) => path,
    }
  }
}

/// Every `[[...]]` that names `path`: file, line from 0, byte start and end.
fn citations(view: &View, path: &str) -> Vec<(String, usize, usize, usize)> {
  let mut found = Vec::new();
  for section in &view.parsed.spec.sections {
    for reference in &section.references {
      if reference.target != path {
        continue;
      }
      let line = reference.line - 1;
      let text = view.line(&section.file, line).trim_end().to_string();
      for (start, end, written) in spec::reference_spans(&text) {
        if written == reference.written {
          found.push((section.file.clone(), line, start, end));
        }
      }
    }
  }
  found.sort();
  found.dedup();
  found
}

/// The section that contains a line of a file.
fn section_at<'a>(
  view: &'a View,
  file: &str,
  line: usize,
) -> Option<&'a Section> {
  view
    .parsed
    .spec
    .sections
    .iter()
    .filter(|s| s.file == file && s.line - 1 <= line)
    .max_by_key(|s| s.line)
}

fn title_location(view: &View, section: &Section) -> Value {
  let line = section.line - 1;
  let length = view.line(&section.file, line).trim_end().len();
  location(view, &section.file, line, 0, length)
}

fn location(
  view: &View,
  label: &str,
  line: usize,
  start: usize,
  end: usize,
) -> Value {
  let text = view.line(label, line);
  let uri = view.path(label).map(uri_of).unwrap_or_default();
  json!({
    "uri": uri,
    "range": range(line, utf16(&text[..start]), line, utf16(&text[..end])),
  })
}

fn range(line: usize, start: usize, end_line: usize, end: usize) -> Value {
  json!({
    "start": { "line": line, "character": start },
    "end": { "line": end_line, "character": end },
  })
}

/// A problem as a diagnostic of its file; the range is the `[[...]]` it
/// names, or the whole line.
fn diagnostic(view: &View, problem: &Problem) -> Option<(PathBuf, Value)> {
  let (label, line) = match problem.location.rsplit_once(':') {
    Some((label, n)) if n.parse::<usize>().is_ok() => {
      (label.to_string(), n.parse::<usize>().ok()?.max(1) - 1)
    }
    _ => (problem.location.clone(), 0),
  };
  let path = view.path(&label)?.to_path_buf();
  let text = view.line(&label, line);
  let mut span = (0, text.trim_end().len());
  if let Some(rest) = problem.what.strip_prefix("[[")
    && let Some((written, _)) = rest.split_once("]]")
  {
    let needle = format!("[[{written}]]");
    if let Some(start) = text.find(&needle) {
      span = (start, start + needle.len());
    }
  }
  let severity = match problem.kind {
    ProblemKind::Error => 1,
    ProblemKind::Warning => 2,
  };
  let message = if problem.fix.is_empty() {
    problem.what.clone()
  } else {
    format!("{}\nfix: {}", problem.what, problem.fix)
  };
  Some((
    path,
    json!({
      "range": range(line, utf16(&text[..span.0]), line, utf16(&text[..span.1])),
      "severity": severity,
      "source": "tym",
      "message": message,
    }),
  ))
}

/// Length in UTF-16 code units, the unit of the columns of the protocol.
fn utf16(text: &str) -> usize {
  text.encode_utf16().count()
}

/// The byte offset of a UTF-16 column in a line.
fn byte_at(line: &str, column: usize) -> usize {
  let mut units = 0;
  for (byte, c) in line.char_indices() {
    if units >= column {
      return byte;
    }
    units += c.len_utf16();
  }
  line.len()
}

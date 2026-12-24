//! `tymaat.ini`, the configuration in the root of the repository.

use std::fs;
use std::path::{Path, PathBuf};

use crate::format::{Style, Wrap};
use crate::outcome::{Fail, Outcome, Problem, Res, closest};

pub const FILE: &str = "tymaat.ini";

/// Where the test command writes its JUnit report, by default: inside
/// `.tym/`, in a folder that git ignores.
pub const DEFAULT_JUNIT: &str = ".tym/results/junit.xml";

/// Tools always refused to the agent (patterns of `claude`): the git
/// commands that tym runs itself, and `git push`, which publishes.
pub const DEFAULT_DENY: [&str; 11] = [
  "Bash(git commit:*)",
  "Bash(git push:*)",
  "Bash(git checkout:*)",
  "Bash(git switch:*)",
  "Bash(git reset:*)",
  "Bash(git rebase:*)",
  "Bash(git merge:*)",
  "Bash(git branch:*)",
  "Bash(git worktree:*)",
  "Bash(git stash:*)",
  "Bash(git tag:*)",
];

/// Every key of `tymaat.ini`, as `section.key`.
/// Value of `[dependencies] command` when nothing has to be installed.
pub const NO_DEPENDENCIES: &str = "none";

pub const KEYS: [&str; 17] = [
  "test.command",
  "test.junit",
  "dependencies.command",
  "dependencies.files",
  "spec.dir",
  "code.dir",
  "decisions.dir",
  "agent.name",
  "agent.tools",
  "agent.deny",
  "agent.language",
  "agent.timeout",
  "build.scope",
  "format.width",
  "format.wrap",
  "format.blank-lines",
  "format.indent",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
  Minimal,
  Complete,
}

impl Scope {
  pub fn name(self) -> &'static str {
    match self {
      Scope::Minimal => "minimal",
      Scope::Complete => "complete",
    }
  }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
  /// Root of the repository, where `tymaat.ini` lives.
  pub root: PathBuf,
  /// Empty until the author sets it or accepts the agent's proposal.
  pub test_command: Option<String>,
  pub test_junit: String,
  /// Installs the dependencies, given by the agent; `Some("")`: nothing
  /// to install (`none` in `tymaat.ini`); `None`: not given yet.
  pub dependencies_command: Option<String>,
  /// Files that list the dependencies, relative to the folder of the code,
  /// given by the agent: the command runs again only when they change.
  /// Empty: the command runs after every accepted build.
  pub dependencies_files: Vec<String>,
  pub spec_dir: String,
  /// Folder of the code, the tests and the files of the tools, relative to
  /// the root; `None`: the root itself.
  pub code_dir: Option<String>,
  /// Folder of the ADRs, written by the author and the agent.
  pub decisions_dir: String,
  pub agent_name: String,
  /// Only these tools when set; otherwise the automatic permissions of the
  /// agent.
  pub agent_tools: Option<String>,
  /// Tools refused on top of [`DEFAULT_DENY`].
  pub agent_deny: Vec<String>,
  /// Empty: the language of the specification.
  pub agent_language: Option<String>,
  /// Minutes.
  pub agent_timeout: u64,
  pub build_scope: Scope,
  /// Layout of the `.ty` files for `tym format`.
  pub format: Style,
}

impl Config {
  pub fn defaults(root: PathBuf) -> Self {
    Self {
      root,
      test_command: None,
      test_junit: DEFAULT_JUNIT.to_string(),
      dependencies_command: None,
      dependencies_files: Vec::new(),
      spec_dir: "spec".to_string(),
      code_dir: None,
      decisions_dir: "adr".to_string(),
      agent_name: "claude".to_string(),
      agent_tools: None,
      agent_deny: Vec::new(),
      agent_language: None,
      agent_timeout: 30,
      build_scope: Scope::Minimal,
      format: Style::default(),
    }
  }
}

/// Reads `tymaat.ini` from the root of the repository.
pub fn load(root: &Path, warnings: &mut Vec<Problem>) -> Res<Config> {
  let path = root.join(FILE);
  let text = match fs::read_to_string(&path) {
    Ok(text) => text,
    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
      return Err(Fail::usage(
        path.display().to_string(),
        format!("no {FILE} in the root of the repository"),
        "run tym init in the root of the repository",
      ));
    }
    Err(e) => {
      return Err(Fail::system(
        path.display().to_string(),
        format!("cannot read {FILE}: {e}"),
        "check the permissions of the file",
      ));
    }
  };
  parse(&text, root.to_path_buf(), warnings)
}

/// Parses the text of `tymaat.ini`.
pub fn parse(
  text: &str,
  root: PathBuf,
  warnings: &mut Vec<Problem>,
) -> Res<Config> {
  let mut config = Config::defaults(root);
  let mut errors = Vec::new();
  let mut section: Option<String> = None;
  for (index, raw) in text.lines().enumerate() {
    let at = format!("{FILE}:{}", index + 1);
    let line = raw.trim();
    if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
      continue;
    }
    if line.starts_with('[') && line.ends_with(']') {
      let name = line[1..line.len() - 1].trim().to_string();
      let known = KEYS.iter().any(|k| k.split('.').next() == Some(&name));
      if !known {
        let sections = [
          "test",
          "dependencies",
          "spec",
          "code",
          "decisions",
          "agent",
          "build",
          "format",
        ];
        let fix = match closest(&name, sections, 2) {
          Some(near) => format!("did you mean [{near}]?"),
          None => "known sections: [test], [dependencies], [spec], [code], \
             [decisions], [agent], [build], [format]"
            .into(),
        };
        warnings.push(Problem::warning(
          &at,
          format!("unknown section [{name}], ignored"),
          fix,
        ));
      }
      section = Some(name);
      continue;
    }
    let Some((key, value)) = line.split_once('=') else {
      errors.push(Problem::error(
        &at,
        format!("unrecognized line: {line}"),
        "write key = value under a [section], or start a comment with ;",
      ));
      continue;
    };
    let key = key.trim();
    let value = unquote(value.trim());
    let Some(sec) = &section else {
      errors.push(Problem::error(
        &at,
        format!("key {key} outside any section"),
        "put it under its section, for example [test] for command",
      ));
      continue;
    };
    let full = format!("{sec}.{key}");
    if !KEYS.contains(&full.as_str()) {
      if KEYS.iter().any(|k| k.split('.').next() == Some(sec)) {
        let fix = match closest(&full, KEYS, 2) {
          Some(near) => format!("did you mean {near}?"),
          None => format!("known keys: {}", KEYS.join(", ")),
        };
        warnings.push(Problem::warning(
          &at,
          format!("unknown key {full}, ignored"),
          fix,
        ));
      }
      continue;
    }
    if value.is_empty() {
      errors.push(Problem::error(
        &at,
        format!("{full} has no value"),
        "write a value after =, or remove the line to use the default",
      ));
      continue;
    }
    if let Err(problem) = set(&mut config, &full, value, &at) {
      errors.push(problem);
    }
  }
  if errors.is_empty() {
    Ok(config)
  } else {
    Err(Fail::many(Outcome::Usage, errors))
  }
}

fn set(
  config: &mut Config,
  key: &str,
  value: &str,
  at: &str,
) -> Result<(), Problem> {
  match key {
    "test.command" => config.test_command = Some(value.to_string()),
    "test.junit" => config.test_junit = value.to_string(),
    "dependencies.command" => {
      let command = if value == NO_DEPENDENCIES { "" } else { value };
      config.dependencies_command = Some(command.to_string())
    }
    "dependencies.files" => config.dependencies_files = split_files(value),
    "spec.dir" => config.spec_dir = value.to_string(),
    "code.dir" => {
      let dir = value.trim().trim_end_matches('/');
      if dir.starts_with('/') || dir.split('/').any(|p| p == "..") {
        return Err(Problem::error(
          at,
          format!("code.dir = {value} is outside the repository"),
          "give a folder relative to the root, for example code",
        ));
      }
      config.code_dir =
        (!dir.is_empty() && dir != ".").then(|| dir.to_string());
    }
    "decisions.dir" => {
      config.decisions_dir = value.trim_end_matches('/').to_string()
    }
    "agent.name" => {
      if value != "claude" {
        return Err(Problem::error(
          at,
          format!("agent.name = {value} is not supported"),
          "the supported agent is claude",
        ));
      }
      config.agent_name = value.to_string();
    }
    "agent.tools" => {
      config.agent_tools = (!value.trim().is_empty()).then(|| value.to_string())
    }
    "agent.deny" => {
      config.agent_deny = value
        .split(',')
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(str::to_string)
        .collect()
    }
    "agent.language" => config.agent_language = Some(value.to_string()),
    "agent.timeout" => match value.parse::<u64>() {
      Ok(minutes) if minutes > 0 => config.agent_timeout = minutes,
      _ => {
        return Err(Problem::error(
          at,
          format!("agent.timeout = {value} is not a whole number of minutes"),
          "write a number greater than 0, for example agent.timeout = 30",
        ));
      }
    },
    "build.scope" => {
      config.build_scope = match value {
        "minimal" => Scope::Minimal,
        "complete" => Scope::Complete,
        _ => {
          return Err(Problem::error(
            at,
            format!("build.scope = {value} is not valid"),
            "use minimal or complete",
          ));
        }
      };
    }
    "format.width" => match value.parse::<usize>() {
      Ok(width) if width >= 20 => config.format.width = width,
      _ => {
        return Err(Problem::error(
          at,
          format!("format.width = {value} is not valid"),
          "write a number of columns of at least 20, for example format.width = 80",
        ));
      }
    },
    "format.wrap" => {
      config.format.wrap = match value {
        "split" => Wrap::Split,
        "reflow" => Wrap::Reflow,
        "off" => Wrap::Off,
        _ => {
          return Err(Problem::error(
            at,
            format!("format.wrap = {value} is not valid"),
            "use split, reflow or off",
          ));
        }
      };
    }
    "format.indent" => match value.parse::<usize>() {
      Ok(n) if n <= 8 => config.format.indent = n,
      _ => {
        return Err(Problem::error(
          at,
          format!("format.indent = {value} is not valid"),
          "write the spaces per open bracket, from 0 to 8, for example \
           format.indent = 2",
        ));
      }
    },
    "format.blank-lines" => match value.parse::<usize>() {
      Ok(n) if n >= 1 => config.format.blank_lines = n,
      _ => {
        return Err(Problem::error(
          at,
          format!("format.blank-lines = {value} is not valid"),
          "write a number of at least 1, for example format.blank-lines = 1",
        ));
      }
    },
    _ => {}
  }
  Ok(())
}

fn unquote(value: &str) -> &str {
  for q in ['"', '\''] {
    if value.len() >= 2 && value.starts_with(q) && value.ends_with(q) {
      return &value[1..value.len() - 1];
    }
  }
  value
}

/// Returns the text of `tymaat.ini` with `[test] command` set to `command`,
/// leaving every other line as it is.
pub fn with_test_command(text: &str, command: &str) -> String {
  with_key(text, "test", "command", command)
}

/// Returns the text of `tymaat.ini` with `key` of `[wanted]` set to
/// `value`, leaving every other line as it is: in place of the key or of
/// its commented slot, otherwise at the top of the section, or in a new
/// section at the end.
pub fn with_key(text: &str, wanted: &str, key: &str, value: &str) -> String {
  let line = format!("{key} = {value}");
  let mut out: Vec<String> = Vec::new();
  let mut section: Option<String> = None;
  let mut header: Option<usize> = None;
  let mut done = false;
  for raw in text.lines() {
    let trimmed = raw.trim();
    if trimmed.starts_with('[') && trimmed.ends_with(']') {
      section = Some(trimmed[1..trimmed.len() - 1].trim().to_string());
      out.push(raw.to_string());
      if section.as_deref() == Some(wanted) && header.is_none() {
        header = Some(out.len());
      }
      continue;
    }
    // the key, or its commented slot written by tym init
    let is_key = section.as_deref() == Some(wanted)
      && trimmed
        .trim_start_matches([';', '#'])
        .split_once('=')
        .is_some_and(|(k, _)| k.trim() == key);
    if is_key && !done {
      out.push(line.clone());
      done = true;
    } else {
      out.push(raw.to_string());
    }
  }
  if !done {
    match header {
      Some(at) => out.insert(at, line),
      None => {
        if out.last().is_some_and(|l| !l.trim().is_empty()) {
          out.push(String::new());
        }
        out.push(format!("[{wanted}]"));
        out.push(line);
      }
    }
  }
  let mut text = out.join("\n");
  text.push('\n');
  text
}

impl Config {
  /// The folder of the code with a final `/`; empty when the code is in the
  /// root of the repository.
  pub fn code_prefix(&self) -> String {
    self
      .code_dir
      .as_deref()
      .map(|d| format!("{d}/"))
      .unwrap_or_default()
  }

  /// A path relative to the root, written from the folder of the code:
  /// `.tym/results/junit.xml` becomes `../.tym/results/junit.xml`.
  pub fn from_code(&self, path: &str) -> String {
    let depth = self
      .code_dir
      .as_deref()
      .map(|d| d.split('/').filter(|p| !p.is_empty() && *p != ".").count())
      .unwrap_or(0);
    format!("{}{path}", "../".repeat(depth))
  }

  /// The folder of the JUnit report, with a final `/`; empty when the
  /// report is in the root of the repository.
  pub fn results_dir(&self) -> String {
    match self.test_junit.rsplit_once('/') {
      Some((dir, _)) => format!("{dir}/"),
      None => String::new(),
    }
  }

  /// The line of `.gitignore` that keeps the test results out of git.
  pub fn results_ignore(&self) -> String {
    let dir = self.results_dir();
    if dir.is_empty() {
      self.test_junit.clone()
    } else {
      dir
    }
  }
}

/// The files of `[dependencies] files`: separated by commas, without the
/// empty ones.
pub fn split_files(value: &str) -> Vec<String> {
  value
    .split(',')
    .map(|f| f.trim().trim_matches('`').trim().to_string())
    .filter(|f| !f.is_empty())
    .collect()
}

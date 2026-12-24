//! The tests of the project: the test command and its JUnit report.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;

use crate::config::{Config, FILE};
use crate::outcome::{Fail, Outcome, Problem, Res};

#[derive(
  Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize,
)]
pub enum Status {
  Pass,
  Fail,
  Skip,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Case {
  pub name: String,
  /// The section named by the `[path]` prefix of the name, case kept.
  pub section: Option<String>,
  pub status: Status,
  /// Why it failed: the `message` of `failure` or `error`, otherwise the
  /// first lines of their text.
  pub message: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TestRun {
  pub cases: Vec<Case>,
  /// Exit code of the test command; `None` when killed by a signal.
  pub exit: Option<i32>,
  /// Output of the test command.
  pub log: PathBuf,
}

impl TestRun {
  pub fn count(&self, status: Status) -> usize {
    self.cases.iter().filter(|c| c.status == status).count()
  }
}

/// Runs `test.command` in `dir` and reads the JUnit report.
pub fn run(dir: &Path, config: &Config, log: &Path) -> Res<TestRun> {
  let Some(command) = config.test_command.as_deref() else {
    return Err(Fail::usage(
      FILE,
      "no test command",
      "set it under [test] as command = <the command that runs every test \
       and writes a JUnit report>, or run tym build to let the agent propose \
       one",
    ));
  };
  let junit = dir.join(&config.test_junit);
  let workdir = match &config.code_dir {
    Some(code) => dir.join(code),
    None => dir.to_path_buf(),
  };
  if !workdir.is_dir() {
    return Err(Fail::usage(
      FILE,
      format!(
        "the folder of the code {} does not exist",
        config.code_prefix()
      ),
      "run tym build to let the agent create it, or fix [code] dir",
    ));
  }
  if let Some(parent) = junit.parent() {
    fs::create_dir_all(parent).map_err(|e| {
      Fail::system(
        parent.display().to_string(),
        format!("cannot create the folder of the JUnit report: {e}"),
        "check the permissions of the project",
      )
    })?;
  }
  let _ = fs::remove_file(&junit);
  let out = File::create(log).map_err(|e| {
    Fail::system(
      log.display().to_string(),
      format!("cannot write the log of the tests: {e}"),
      "check the permissions of the .git folder",
    )
  })?;
  let err = out
    .try_clone()
    .map_err(|e| Fail::system(log.display().to_string(), e.to_string(), ""))?;
  let status = Command::new("sh")
    .arg("-c")
    .arg(command)
    .current_dir(&workdir)
    .env(
      "TYM_JUNIT",
      std::path::absolute(&junit).unwrap_or(junit.clone()),
    )
    .stdin(Stdio::null())
    .stdout(out)
    .stderr(err)
    .status()
    .map_err(|e| {
      Fail::system("", format!("cannot run sh: {e}"), "install a POSIX shell")
    })?;
  let xml = match fs::read_to_string(&junit) {
    Ok(xml) => xml,
    Err(_) => {
      let last = last_line(log);
      if status.code() == Some(127) {
        return Err(Fail::many(
          Outcome::Usage,
          vec![not_found(config, &last, log)],
        ));
      }
      let exit = status
        .code()
        .map(|c| format!("exit code {c}"))
        .unwrap_or_else(|| "stopped by a signal".to_string());
      let ends = if last.is_empty() {
        String::new()
      } else {
        format!(", and its output ends with: {last}")
      };
      return Err(Fail::many(
        Outcome::Usage,
        vec![Problem::error(
          &config.test_junit,
          format!(
            "no JUnit report after the test command ({exit}){ends}; the \
             whole output is in {}",
            log.display()
          ),
          format!(
            "the command in {FILE} must write the report to {}; its \
             absolute path is also in the variable TYM_JUNIT",
            config.test_junit
          ),
        )],
      ));
    }
  };
  let cases = parse_junit(&xml).map_err(|e| {
    Fail::usage(
      &config.test_junit,
      format!("the JUnit report cannot be read: {e}"),
      "check that the test command writes a JUnit XML report",
    )
  })?;
  Ok(TestRun {
    cases,
    exit: status.code(),
    log: log.to_path_buf(),
  })
}

/// The section of a test: the `[path]` at the start of its name.
pub fn section_of(name: &str) -> Option<String> {
  let rest = name.trim_start().strip_prefix('[')?;
  let end = rest.find(']')?;
  let path = &rest[..end];
  crate::spec::check_path(path).ok()?;
  Some(path.to_string())
}

fn attribute(e: &BytesStart, key: &[u8]) -> Option<String> {
  e.attributes()
    .flatten()
    .find(|a| a.key.as_ref() == key)
    .and_then(|a| a.unescape_value().ok().map(|v| v.into_owned()))
}

/// Reads the `testcase` elements of a JUnit report.
pub fn parse_junit(xml: &str) -> Result<Vec<Case>, String> {
  let mut parser = Parser::default();
  let mut reader = Reader::from_str(xml);
  loop {
    let event = reader
      .read_event()
      .map_err(|e| format!("at byte {}: {e}", reader.error_position()))?;
    match event {
      Event::Eof => break,
      Event::Start(e) => parser.open(&e, false),
      Event::Empty(e) => parser.open(&e, true),
      Event::End(e) => parser.close(e.name().as_ref()),
      Event::Text(t) if parser.in_failure => {
        parser.text.push_str(&t.unescape().unwrap_or_default());
      }
      Event::CData(t) if parser.in_failure => {
        parser.text.push_str(&String::from_utf8_lossy(&t));
      }
      _ => {}
    }
  }
  if let Some(done) = parser.current.take() {
    parser.cases.push(done);
  }
  Ok(parser.cases)
}

#[derive(Default)]
struct Parser {
  cases: Vec<Case>,
  current: Option<Case>,
  in_failure: bool,
  text: String,
}

impl Parser {
  fn open(&mut self, e: &BytesStart, empty: bool) {
    match e.name().as_ref() {
      b"testcase" => {
        if let Some(done) = self.current.take() {
          self.cases.push(done);
        }
        let name = attribute(e, b"name").unwrap_or_default();
        let case = Case {
          section: section_of(&name),
          name,
          status: Status::Pass,
          message: String::new(),
        };
        if empty {
          self.cases.push(case);
        } else {
          self.current = Some(case);
        }
      }
      b"failure" | b"error" => {
        let Some(case) = self.current.as_mut() else {
          return;
        };
        case.status = Status::Fail;
        if case.message.is_empty() {
          case.message = attribute(e, b"message").unwrap_or_default();
        }
        self.in_failure = !empty;
        self.text.clear();
      }
      b"skipped" => {
        if let Some(case) = self.current.as_mut()
          && case.status != Status::Fail
        {
          case.status = Status::Skip;
        }
      }
      _ => {}
    }
  }

  fn close(&mut self, name: &[u8]) {
    match name {
      b"failure" | b"error" => {
        self.in_failure = false;
        if let Some(case) = self.current.as_mut()
          && case.message.trim().is_empty()
        {
          case.message = self
            .text
            .lines()
            .map(str::trim_end)
            .filter(|l| !l.trim().is_empty())
            .take(8)
            .collect::<Vec<_>>()
            .join("\n");
        }
      }
      b"testcase" => {
        if let Some(done) = self.current.take() {
          self.cases.push(done);
        }
      }
      _ => {}
    }
  }
}

/// The last line of the output of the test command that is not blank, cut
/// at 120 characters.
pub fn last_line(log: &Path) -> String {
  let text = fs::read_to_string(log).unwrap_or_default();
  let line = text.lines().rev().find(|l| !l.trim().is_empty());
  let line = line.unwrap_or_default().trim();
  if line.chars().count() > 120 {
    format!("{}...", line.chars().take(120).collect::<String>())
  } else {
    line.to_string()
  }
}

/// Exit code 127: the shell did not find a program of the test command,
/// most often because the dependencies of the project are not installed.
fn not_found(config: &Config, last: &str, log: &Path) -> Problem {
  let said = if last.is_empty() {
    String::new()
  } else {
    format!(": {last}")
  };
  let place = config
    .code_dir
    .as_ref()
    .map(|d| format!(" in {d}/"))
    .unwrap_or_default();
  let install = install_hint(config, &place);
  Problem::error(
    "",
    format!(
      "the test command did not run: a program it calls was not found (exit \
       code 127){said}"
    ),
    format!(
      "install the dependencies of the project{install}, then run tym test \
       again; if the program is not a dependency, change the command in \
       {FILE}. The whole output is in {}",
      log.display()
    ),
  )
}

/// How to install the dependencies, for the messages of exit code 127:
/// with the command of `tymaat.ini` when the agent gave one.
pub fn install_hint(config: &Config, place: &str) -> String {
  match config.dependencies_command.as_deref() {
    Some(command) if !command.trim().is_empty() => {
      format!(" with {command}{place}")
    }
    _ => place.to_string(),
  }
}

//! A fixture project copied into a temporary git repository, isolated from
//! the configuration of the machine, with the fake claude on the PATH.

#![allow(dead_code)]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

pub const TYM: &str = env!("CARGO_BIN_EXE_tymaat");

pub fn fixtures() -> PathBuf {
  Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn copy(from: &Path, to: &Path) {
  fs::create_dir_all(to).unwrap();
  for entry in fs::read_dir(from).unwrap().flatten() {
    let target = to.join(entry.file_name());
    if entry.path().is_dir() {
      copy(&entry.path(), &target);
    } else {
      fs::copy(entry.path(), target).unwrap();
    }
  }
}

pub struct Project {
  pub dir: tempfile::TempDir,
  pub root: PathBuf,
}

impl Project {
  pub fn new(fixture: &str) -> Self {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    copy(&fixtures().join(fixture), &root);
    let project = Self { dir, root };
    project.git(&["init", "-q", "-b", "master"]);
    project.commit("spec: first draft");
    project
  }

  pub fn home(&self) -> PathBuf {
    self.dir.path().join("home")
  }

  pub fn env(&self, command: &mut Command) {
    let home = self.home();
    fs::create_dir_all(&home).unwrap();
    let path = format!(
      "{}:{}",
      fixtures().join("agent").display(),
      std::env::var("PATH").unwrap_or_default()
    );
    command
      .env("HOME", &home)
      .env("XDG_CACHE_HOME", home.join(".cache"))
      .env("XDG_CONFIG_HOME", home.join(".config"))
      .env("GIT_CONFIG_NOSYSTEM", "1")
      .env("GIT_AUTHOR_NAME", "test")
      .env("GIT_AUTHOR_EMAIL", "test@example.com")
      .env("GIT_COMMITTER_NAME", "test")
      .env("GIT_COMMITTER_EMAIL", "test@example.com")
      .env("NO_COLOR", "1")
      .env("COLUMNS", "100")
      .env("PATH", path);
  }

  pub fn git(&self, args: &[&str]) -> String {
    let mut command = Command::new("git");
    command.args(args).current_dir(&self.root);
    self.env(&mut command);
    let out = command.output().unwrap();
    assert!(
      out.status.success(),
      "git {args:?}: {}",
      String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
  }

  pub fn commit(&self, message: &str) {
    self.git(&["add", "-A"]);
    self.git(&["commit", "-q", "-m", message]);
  }

  pub fn write(&self, file: &str, text: &str) {
    let path = self.root.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
  }

  pub fn read(&self, file: &str) -> String {
    fs::read_to_string(self.root.join(file)).unwrap_or_default()
  }

  pub fn tym(&self, args: &[&str]) -> Output {
    self.tym_with(args, "ok")
  }

  /// Runs tym with the fake agent in `scenario`.
  pub fn tym_with(&self, args: &[&str], scenario: &str) -> Output {
    let mut command = Command::new(TYM);
    command
      .args(args)
      .current_dir(&self.root)
      .env("TYM_FAKE", scenario)
      .env("TYM_FAKE_PROMPT", self.dir.path().join("prompt.md"));
    self.env(&mut command);
    command.output().unwrap()
  }

  /// Runs tym with the fake agent and presses Ctrl-C after `millis`.
  pub fn tym_interrupted(
    &self,
    args: &[&str],
    scenario: &str,
    millis: u64,
  ) -> Output {
    let mut command = Command::new(TYM);
    command
      .args(args)
      .current_dir(&self.root)
      .env("TYM_FAKE", scenario)
      .env("TYM_FAKE_PROMPT", self.dir.path().join("prompt.md"))
      .stdout(std::process::Stdio::piped())
      .stderr(std::process::Stdio::piped());
    self.env(&mut command);
    let child = command.spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(millis));
    // SAFETY: sends SIGINT to the child just started; no memory is touched.
    unsafe {
      libc::kill(child.id() as i32, libc::SIGINT);
    }
    child.wait_with_output().unwrap()
  }

  pub fn prompt(&self) -> String {
    fs::read_to_string(self.dir.path().join("prompt.md")).unwrap_or_default()
  }

  /// Runs tym in a terminal made by `script` of util-linux, with `input`
  /// typed in; `None` when that `script` is missing. The lines redrawn by
  /// the ticker keep only their last text.
  pub fn tym_in_terminal(
    &self,
    args: &[&str],
    input: &str,
  ) -> Option<(String, i32)> {
    let version = Command::new("script").arg("--version").output().ok()?;
    if !String::from_utf8_lossy(&version.stdout).contains("util-linux") {
      return None;
    }
    let mut command = Command::new("script");
    command
      .args(["-q", "-e", "-c", &format!("{TYM} {}", args.join(" "))])
      .arg("/dev/null")
      .current_dir(&self.root)
      .env("TYM_FAKE", "ok")
      .env("TYM_FAKE_PROMPT", self.dir.path().join("prompt.md"))
      .stdin(Stdio::piped())
      .stdout(Stdio::piped())
      .stderr(Stdio::piped());
    self.env(&mut command);
    let mut child = command.spawn().unwrap();
    child
      .stdin
      .take()
      .unwrap()
      .write_all(input.as_bytes())
      .unwrap();
    let out = child.wait_with_output().unwrap();
    let raw = String::from_utf8_lossy(&out.stdout)
      .replace("\x1b[2K", "")
      .replace("\x1b[2A", "")
      .replace("\x1b[J", "")
      .replace("\r\n", "\n");
    let all = raw
      .split('\n')
      .map(|l| l.rsplit('\r').next().unwrap_or(l))
      .collect::<Vec<_>>()
      .join("\n");
    // the input is typed before the questions appear: in a real terminal
    // the Enter of the answer ends the line of the question
    check_widths(&all.replace("]: ", "]:\n"));
    Some((all, out.status.code().unwrap_or(-1)))
  }

  /// As `tym_in_terminal`, with the scenario of the fake agent, extra
  /// variables and arguments quoted for the shell; the screens cleared by
  /// the review become plain text.
  pub fn tym_in_terminal_with(
    &self,
    args: &[&str],
    input: &str,
    scenario: &str,
    vars: &[(&str, &str)],
  ) -> Option<(String, i32)> {
    let version = Command::new("script").arg("--version").output().ok()?;
    if !String::from_utf8_lossy(&version.stdout).contains("util-linux") {
      return None;
    }
    // TYM_TEST_COLUMNS: a terminal of that many columns, and no check that
    // the lines fit in 80
    let columns = vars
      .iter()
      .find(|(name, _)| *name == "TYM_TEST_COLUMNS")
      .map(|(_, value)| (*value).to_string());
    let size = columns
      .as_ref()
      .map_or(String::new(), |c| format!("stty cols {c} rows 40; "));
    let quoted: Vec<String> = args
      .iter()
      .map(|a| format!("'{}'", a.replace('\'', "'\\''")))
      .collect();
    let mut command = Command::new("script");
    command
      // a test whose keys run out stops instead of waiting for ever
      .args([
        "-q",
        "-e",
        "-c",
        &format!("{size}timeout 60 {TYM} {}", quoted.join(" ")),
      ])
      .arg("/dev/null")
      .current_dir(&self.root)
      .env("TYM_FAKE", scenario)
      .env("TYM_FAKE_PROMPT", self.dir.path().join("prompt.md"))
      .stdin(Stdio::piped())
      .stdout(Stdio::piped())
      .stderr(Stdio::piped());
    self.env(&mut command);
    for (name, value) in vars {
      command.env(name, value);
    }
    let mut child = command.spawn().unwrap();
    // TYM_TEST_KEYS_AFTER: milliseconds before the keys, so that they reach
    // a terminal already in raw mode, as typed keys do
    if let Some((_, ms)) =
      vars.iter().find(|(n, _)| *n == "TYM_TEST_KEYS_AFTER")
    {
      std::thread::sleep(std::time::Duration::from_millis(
        ms.parse().unwrap_or(0),
      ));
    }
    child
      .stdin
      .take()
      .unwrap()
      .write_all(input.as_bytes())
      .unwrap();
    let out = child.wait_with_output().unwrap();
    let raw = String::from_utf8_lossy(&out.stdout)
      .replace("\x1b[2J", "\n")
      .replace("\x1b[H", "")
      .replace("\x1b[2K", "")
      .replace("\x1b[2A", "")
      .replace("\x1b[J", "")
      .replace("\r\n", "\n");
    let all = raw
      .split('\n')
      .map(|l| l.rsplit('\r').next().unwrap_or(l))
      .collect::<Vec<_>>()
      .join("\n");
    if columns.is_none() {
      check_widths(&all);
    }
    Some((all, out.status.code().unwrap_or(-1)))
  }

  pub fn branch(&self) -> String {
    self.git(&["rev-parse", "--abbrev-ref", "HEAD"])
  }

  pub fn builds(&self) -> Vec<String> {
    let out = self.git(&[
      "for-each-ref",
      "--format=%(refname:short)",
      "refs/heads/tym/build-*",
    ]);
    out.lines().map(str::to_string).collect()
  }
}

/// The whole output of a command: standard output, then standard error.
/// Every line must fit in 80 characters; only a line of a single word (a
/// long path) may be longer, since it cannot be split.
pub fn text(output: &Output) -> String {
  let all = format!(
    "{}{}",
    String::from_utf8_lossy(&output.stdout),
    String::from_utf8_lossy(&output.stderr)
  );
  check_widths(&all);
  all
}

/// Every line fits in 80 characters, apart from a line of a single word.
pub fn check_widths(all: &str) {
  let long: Vec<&str> = all
    .lines()
    .filter(|l| l.chars().count() > 80 && l.trim().contains(' '))
    .collect();
  assert!(
    long.is_empty(),
    "lines longer than 80 characters:\n{}\n\n{all}",
    long
      .iter()
      .map(|l| format!("LONG: {l}"))
      .collect::<Vec<_>>()
      .join("\n")
  );
}

/// Asserts the exit code and returns the whole output.
pub fn expect(output: &Output, code: i32) -> String {
  let all = text(output);
  assert_eq!(output.status.code(), Some(code), "{all}");
  all
}

/// The output with every run of spaces and line breaks turned into one
/// space, for the tests that look for a sentence that may be wrapped.
pub fn flat(text: &str) -> String {
  text.split_whitespace().collect::<Vec<_>>().join(" ")
}

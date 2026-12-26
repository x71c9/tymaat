//! Completion of the command line: the registration for each shell and the
//! values of the project offered while a command is typed.

mod common;

use std::process::Command;

use common::{Project, TYM, expect};

/// The candidates that the binary gives to fish for `words`, the last one
/// being the word under the cursor.
fn complete(project: &Project, words: &[&str]) -> Vec<String> {
  let mut command = Command::new(TYM);
  command
    .arg("--")
    .args(words)
    .current_dir(&project.root)
    .env("TYM_COMPLETE", "fish");
  project.env(&mut command);
  let out = command.output().unwrap();
  assert!(
    out.status.success(),
    "{}",
    String::from_utf8_lossy(&out.stderr)
  );
  String::from_utf8_lossy(&out.stdout)
    .lines()
    .map(|l| l.split('\t').next().unwrap_or_default().to_string())
    .collect()
}

/// The same, without the options.
fn values(project: &Project, words: &[&str]) -> Vec<String> {
  let mut all = complete(project, words);
  all.retain(|w| !w.starts_with('-'));
  all
}

#[test]
fn the_registration_covers_tym_and_tymaat_in_every_shell() {
  let project = Project::new("minimal");
  for shell in ["bash", "zsh", "fish"] {
    let out = project.tym(&["completion", shell]);
    assert!(out.status.success(), "{shell}");
    let all = String::from_utf8_lossy(&out.stdout);
    assert!(all.contains("TYM_COMPLETE"), "{shell}: {all}");
    assert!(all.contains("tymaat"), "{shell}: {all}");
  }
  let all = expect(&project.tym(&["completion", "sh"]), 2);
  assert!(all.contains("bash"), "{all}");
}

#[test]
fn commands_and_options_are_completed() {
  let project = Project::new("minimal");
  let words = complete(&project, &["tym", "se"]);
  assert_eq!(words, ["setup"], "{words:?}");
  let words = complete(&project, &["tym", "build", "--sc"]);
  assert_eq!(words, ["--scope"], "{words:?}");
  let words = complete(&project, &["tym", "build", "--scope", ""]);
  assert_eq!(words, ["minimal", "complete"], "{words:?}");
}

#[test]
fn the_names_of_tym_run_come_from_the_specification() {
  let project = Project::new("minimal");
  project.write(
    "spec/run.ty",
    "[run.deploy]\nDeploys the service.\n\n[run.seed]\nFills the database.\n",
  );
  let words = values(&project, &["tym", "run", ""]);
  assert_eq!(words, ["deploy", "seed"], "{words:?}");
  let words = complete(&project, &["tymaat", "run", "s"]);
  assert_eq!(words, ["seed"], "{words:?}");
}

#[test]
fn the_builds_of_show_and_rollback_are_the_latest_first() {
  let project = Project::new("minimal");
  project.write("a.txt", "1");
  project.commit("tym build 20261218-112940: greet");
  project.write("a.txt", "2");
  project.commit("tym build 20261219-090000: farewell");
  for command in ["show", "rollback"] {
    let words = complete(&project, &["tym", command, "2026"]);
    assert_eq!(
      words,
      ["20261219-090000", "20261218-112940"],
      "{command}: {words:?}"
    );
  }
}

#[test]
fn the_files_of_format_are_the_files_of_the_specification() {
  let project = Project::new("minimal");
  project.write("spec/more.ty", "[more]\nText.\n");
  let words = values(&project, &["tym", "format", ""]);
  assert_eq!(words, ["spec/main.ty", "spec/more.ty"], "{words:?}");
}

#[test]
fn outside_a_project_the_values_are_empty_and_nothing_fails() {
  let dir = tempfile::tempdir().unwrap();
  let mut command = Command::new(TYM);
  command
    .args(["--", "tym", "run", ""])
    .current_dir(dir.path())
    .env("TYM_COMPLETE", "fish");
  let out = command.output().unwrap();
  assert!(out.status.success());
  let words: Vec<String> = String::from_utf8_lossy(&out.stdout)
    .lines()
    .filter(|l| !l.starts_with('-'))
    .map(str::to_string)
    .collect();
  assert!(words.is_empty(), "{words:?}");
}

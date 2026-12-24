//! The `tym` binary on fixture projects copied into temporary git
//! repositories.

mod common;

use std::fs;
use std::process::Command;

use common::{Project, TYM, text};

#[test]
fn check_lists_the_sections_of_a_new_project() {
  let project = Project::new("minimal");
  let out = project.tym(&["check"]);
  let all = text(&out);
  assert_eq!(out.status.code(), Some(0), "{all}");
  assert!(all.contains("added    [farewell]"), "{all}");
  assert!(all.contains("added    [greet]"), "{all}");
  assert!(all.contains("next: tym build"), "{all}");
}

#[test]
fn check_works_from_a_subfolder() {
  let project = Project::new("minimal");
  let mut command = Command::new(TYM);
  command.arg("check").current_dir(project.root.join("spec"));
  project.env(&mut command);
  assert_eq!(command.output().unwrap().status.code(), Some(0));
}

#[test]
fn check_reports_errors_with_exit_3() {
  let project = Project::new("minimal");
  fs::write(project.root.join("spec/main.ty"), "[a]\nsee [[b]]\n").unwrap();
  let out = project.tym(&["check"]);
  let all = text(&out);
  assert_eq!(out.status.code(), Some(3), "{all}");
  assert!(
    all.contains("error spec/main.ty:2: [[b]] names no section"),
    "{all}"
  );
}

#[test]
fn empty_specification_is_exit_3() {
  let project = Project::new("minimal");
  fs::remove_file(project.root.join("spec/main.ty")).unwrap();
  let out = project.tym(&["check"]);
  assert_eq!(out.status.code(), Some(3), "{}", text(&out));
  assert!(text(&out).contains("the specification is empty"));
}

#[test]
fn missing_configuration_is_exit_2() {
  let project = Project::new("minimal");
  fs::remove_file(project.root.join("tymaat.ini")).unwrap();
  let out = project.tym(&["check"]);
  assert_eq!(out.status.code(), Some(2), "{}", text(&out));
  assert!(text(&out).contains("tym init"));
}

#[test]
fn outside_a_repository_is_exit_2() {
  let dir = tempfile::tempdir().unwrap();
  let out = Command::new(TYM)
    .arg("check")
    .current_dir(dir.path())
    .env("NO_COLOR", "1")
    .output()
    .unwrap();
  assert_eq!(out.status.code(), Some(2), "{}", text(&out));
}

#[test]
fn test_links_a_failure_to_its_section() {
  let project = Project::new("failing");
  let out = project.tym(&["test"]);
  let all = text(&out);
  assert_eq!(out.status.code(), Some(6), "{all}");
  assert!(all.contains("2 tests: 1 passed, 1 failed."), "{all}");
  assert!(all.contains("[farewell]  spec/main.ty:4"), "{all}");
  assert!(all.contains("- 'Bye, Ada!'"), "{all}");
  assert!(
    all.contains("files:     src/greet.mjs, test/greet.test.mjs"),
    "{all}"
  );
  assert!(all.contains("adr/0001-text-format.md"), "{all}");
}

#[test]
fn test_passes_after_the_fix() {
  let project = Project::new("failing");
  let source = project.root.join("src/greet.mjs");
  let fixed = fs::read_to_string(&source)
    .unwrap()
    .replace("Bye ${", "Bye, ${");
  fs::write(&source, fixed).unwrap();
  let out = project.tym(&["test"]);
  assert_eq!(out.status.code(), Some(0), "{}", text(&out));
  assert!(text(&out).contains("2 tests: 2 passed."));
}

#[test]
fn test_without_a_command_is_exit_2() {
  let project = Project::new("minimal");
  fs::write(
    project.root.join("tymaat.ini"),
    "[build]\nscope = minimal\n",
  )
  .unwrap();
  let out = project.tym(&["test"]);
  assert_eq!(out.status.code(), Some(2), "{}", text(&out));
  assert!(text(&out).contains("no test command"));
}

#[test]
fn test_without_a_junit_report_is_exit_2() {
  let project = Project::new("failing");
  fs::write(project.root.join("tymaat.ini"), "[test]\ncommand = true\n")
    .unwrap();
  let out = project.tym(&["test"]);
  assert_eq!(out.status.code(), Some(2), "{}", text(&out));
  assert!(text(&out).contains("no JUnit report"), "{}", text(&out));
}

#[test]
fn a_missing_program_of_the_test_command_is_explained() {
  let project = Project::new("failing");
  fs::write(
    project.root.join("tymaat.ini"),
    "[test]\ncommand = echo starting; no-such-test-runner run\n\n\
     [dependencies]\ncommand = make deps\n\n[code]\ndir = code\n",
  )
  .unwrap();
  fs::create_dir_all(project.root.join("code")).unwrap();
  // a lock file of a package manager means nothing to tym
  fs::write(project.root.join("code/package-lock.json"), "{}").unwrap();
  let all = common::flat(&common::expect(&project.tym(&["test"]), 2));
  assert!(all.contains("a program it calls was not found"), "{all}");
  assert!(all.contains("(exit code 127):"), "{all}");
  assert!(all.contains("no-such-test-runner"), "{all}");
  assert!(all.contains("with make deps in code/"), "{all}");
  assert!(!all.contains("npm"), "{all}");
  assert!(!all.contains("no JUnit report"), "{all}");
}

#[test]
fn long_lines_are_fitted_in_80_columns() {
  let text = tymaat::report::fit(
    "  citing   [process.category]  spec/main.ty:18  rebuilt because it \
     cites [errors], which changed",
  );
  let lines: Vec<&str> = text.lines().collect();
  assert_eq!(lines.len(), 2, "{text}");
  assert!(lines.iter().all(|l| l.chars().count() <= 80), "{text}");
  // the spaces that align the columns stay; the next line starts under
  // the text after the title
  assert!(
    lines[0].starts_with("  citing   [process.category]  spec"),
    "{text}"
  );
  assert!(lines[1].starts_with(&" ".repeat(11)), "{text}");
  assert!(!lines[1].starts_with(&" ".repeat(12)), "{text}");
  // without a title, at the indentation of the line
  let text =
    tymaat::report::fit(&format!("  {}", "word ".repeat(20).trim_end()));
  let lines: Vec<&str> = text.lines().collect();
  assert!(lines[1].starts_with("  w"), "{text}");
  // an item: under its text
  let text =
    tymaat::report::fit(&format!("  - {}", "word ".repeat(20).trim_end()));
  let lines: Vec<&str> = text.lines().collect();
  assert!(lines[1].starts_with("    w"), "{text}");
  // a word longer than the width stays whole
  let path = format!("/{}", "x".repeat(90));
  assert_eq!(tymaat::report::fit(&path), path);
  // the escape sequences of the styles take no room
  let styled = format!("\x1b[2m{}\x1b[0m", "a ".repeat(39).trim_end());
  assert_eq!(tymaat::report::fit(&styled), styled);
}

fn tym_in(dir: &std::path::Path, args: &[&str]) -> std::process::Output {
  Command::new(TYM)
    .args(args)
    .current_dir(dir)
    .env("NO_COLOR", "1")
    .env("GIT_CONFIG_NOSYSTEM", "1")
    .env("HOME", dir.join("..").join("home"))
    .output()
    .unwrap()
}

#[test]
fn init_prepares_an_empty_folder_and_keeps_what_exists() {
  let base = tempfile::tempdir().unwrap();
  let dir = base.path().join("app");
  fs::create_dir_all(&dir).unwrap();
  let out = tym_in(&dir, &["init"]);
  let all = text(&out);
  assert_eq!(out.status.code(), Some(0), "{all}");
  assert!(dir.join(".git").is_dir());
  let ini = fs::read_to_string(dir.join("tymaat.ini")).unwrap();
  // the guide in a comment, then only the values chosen at init
  assert!(
    ini.starts_with("; tymaat.ini: the configuration of tym."),
    "{ini}"
  );
  assert!(
    ini
      .ends_with("\n[agent]\nlanguage = English\n\n[build]\nscope = minimal\n"),
    "{ini}"
  );
  assert!(!ini.contains("\ncommand ="), "{ini}");
  assert!(!ini.contains("\n[spec]"), "{ini}");
  // a short comment that points to the documentation of every key
  assert!(ini.contains(tymaat::commands::init::INI_DOCS), "{ini}");
  assert_eq!(
    ini.lines().filter(|l| l.starts_with(';')).count(),
    3,
    "{ini}"
  );
  assert!(ini.contains("\n[code]\ndir = code\n"), "{ini}");
  let mut warnings = Vec::new();
  let config = tymaat::config::parse(&ini, dir.clone(), &mut warnings).unwrap();
  assert!(warnings.is_empty(), "{warnings:?}");
  assert_eq!(config.test_command, None);
  assert_eq!(config.agent_language.as_deref(), Some("English"));
  assert!(
    fs::read_to_string(dir.join("spec/main.ty"))
      .unwrap()
      .starts_with("[title]\napp\n\n[main]\n")
  );
  assert_eq!(
    fs::read_to_string(dir.join(".gitignore")).unwrap(),
    ".tym/results/\n"
  );
  // tym check accepts what init wrote
  assert_eq!(tym_in(&dir, &["check"]).status.code(), Some(0));
  // a second run changes nothing
  let all = text(&tym_in(&dir, &["init"]));
  assert!(all.contains("kept     tymaat.ini"), "{all}");
  assert!(all.contains("kept     spec/"), "{all}");
  assert_eq!(
    fs::read_to_string(dir.join(".gitignore")).unwrap(),
    ".tym/results/\n"
  );
}

#[test]
fn init_leaves_the_test_command_to_the_agent() {
  let base = tempfile::tempdir().unwrap();
  let dir = base.path().join("app");
  fs::create_dir_all(&dir).unwrap();
  fs::write(dir.join("package.json"), "{}").unwrap();
  fs::write(dir.join(".gitignore"), "node_modules/").unwrap();
  assert_eq!(tym_in(&dir, &["init"]).status.code(), Some(0));
  let ini = fs::read_to_string(dir.join("tymaat.ini")).unwrap();
  assert!(!ini.contains("\ncommand ="), "{ini}");
  // the command the agent proposes goes under a new [test]
  let written = tymaat::config::with_test_command(&ini, "npm test");
  assert!(
    written.ends_with("\n[test]\ncommand = npm test\n"),
    "{written}"
  );
  assert_eq!(
    fs::read_to_string(dir.join(".gitignore")).unwrap(),
    "node_modules/\n.tym/results/\n"
  );
}

#[test]
fn init_takes_the_test_command_from_the_option() {
  let base = tempfile::tempdir().unwrap();
  let dir = base.path().join("app");
  fs::create_dir_all(&dir).unwrap();
  let out = tym_in(&dir, &["init", "--test-command", "make test"]);
  assert_eq!(out.status.code(), Some(0), "{}", text(&out));
  let ini = fs::read_to_string(dir.join("tymaat.ini")).unwrap();
  assert!(ini.contains("\n[test]\ncommand = make test\n"), "{ini}");
}

#[test]
fn init_refuses_a_subfolder_of_a_repository() {
  let project = Project::new("minimal");
  let out = tym_in(&project.root.join("spec"), &["init"]);
  assert_eq!(out.status.code(), Some(2), "{}", text(&out));
  assert!(common::flat(&text(&out)).contains("tym init --yes"));
}

#[test]
fn init_with_yes_creates_a_repository_inside_another() {
  let project = Project::new("minimal");
  let dir = project.root.join("inner");
  fs::create_dir_all(&dir).unwrap();
  let out = tym_in(&dir, &["init", "--yes"]);
  assert_eq!(out.status.code(), Some(0), "{}", text(&out));
  assert!(dir.join(".git").exists());
  assert!(dir.join("tymaat.ini").exists());
}

#[test]
fn init_takes_title_and_language_from_the_options() {
  let base = tempfile::tempdir().unwrap();
  let dir = base.path().join("app");
  fs::create_dir_all(&dir).unwrap();
  let out =
    tym_in(&dir, &["init", "--title", "Cart", "--language", "italiano"]);
  assert_eq!(out.status.code(), Some(0), "{}", text(&out));
  let ini = fs::read_to_string(dir.join("tymaat.ini")).unwrap();
  assert!(ini.contains("\nlanguage = italiano\n"), "{ini}");
  let spec = fs::read_to_string(dir.join("spec/main.ty")).unwrap();
  assert!(spec.starts_with("[title]\nCart\n"), "{spec}");
}

#[test]
fn init_takes_the_code_folder_from_the_option() {
  for (given, expected) in [("app/", Some("app")), (".", None)] {
    let base = tempfile::tempdir().unwrap();
    let dir = base.path().join("p");
    fs::create_dir_all(&dir).unwrap();
    let out = tym_in(&dir, &["init", "--code-dir", given]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
    let ini = fs::read_to_string(dir.join("tymaat.ini")).unwrap();
    let mut warnings = Vec::new();
    let config =
      tymaat::config::parse(&ini, dir.clone(), &mut warnings).unwrap();
    assert_eq!(config.code_dir.as_deref(), expected, "{ini}");
  }
  let base = tempfile::tempdir().unwrap();
  let dir = base.path().join("p");
  fs::create_dir_all(&dir).unwrap();
  let out = tym_in(&dir, &["init", "--code-dir", "../elsewhere"]);
  assert_eq!(out.status.code(), Some(2), "{}", text(&out));
  assert!(
    text(&out).contains("outside the repository"),
    "{}",
    text(&out)
  );
  assert!(!dir.join("tymaat.ini").exists());
}

#[test]
fn init_adds_the_title_when_the_specification_has_none() {
  // spec/ with other files and no main.ty: a main.ty with the title only
  let base = tempfile::tempdir().unwrap();
  let dir = base.path().join("shop");
  fs::create_dir_all(dir.join("spec")).unwrap();
  fs::write(dir.join("spec/cart.ty"), "[cart]\nA cart.\n").unwrap();
  assert_eq!(tym_in(&dir, &["init"]).status.code(), Some(0));
  assert_eq!(
    fs::read_to_string(dir.join("spec/main.ty")).unwrap(),
    "[title]\nshop\n"
  );
  // a main.ty without a title: the title goes on top, the rest is kept
  let base = tempfile::tempdir().unwrap();
  let dir = base.path().join("shop");
  fs::create_dir_all(dir.join("spec")).unwrap();
  fs::write(dir.join("spec/main.ty"), "[main]\nSells.\n").unwrap();
  let all = text(&tym_in(&dir, &["init", "--title", "Shop"]));
  assert!(all.contains("[title] Shop added on top"), "{all}");
  assert_eq!(
    fs::read_to_string(dir.join("spec/main.ty")).unwrap(),
    "[title]\nShop\n\n[main]\nSells.\n"
  );
  // a title in any file: nothing changes
  let all = text(&tym_in(&dir, &["init", "--title", "Other"]));
  assert!(all.contains("kept     spec/ (it has a [title])"), "{all}");
  assert!(
    fs::read_to_string(dir.join("spec/main.ty"))
      .unwrap()
      .starts_with("[title]\nShop\n")
  );
}

#[test]
fn the_help_of_every_command_fits_in_80_columns() {
  for command in [
    "", "init", "check", "show", "build", "propose", "test", "run", "merge",
    "rollback", "discard", "format", "lsp",
  ] {
    let mut args = vec!["--help"];
    if !command.is_empty() {
      args.insert(0, command);
    }
    let output = Command::new(TYM)
      .args(&args)
      .env("COLUMNS", "200")
      .output()
      .unwrap();
    assert!(output.status.success(), "tym {command} --help");
    // text() fails when a line is longer than 80 characters
    let all = text(&output);
    assert!(all.contains("Usage: tym"), "{all}");
  }
}

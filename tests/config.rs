use std::path::PathBuf;

use tymaat::config::{Config, Scope, parse, with_test_command};
use tymaat::outcome::{Kind, Outcome};

fn read(text: &str) -> (Result<Config, Vec<String>>, Vec<String>) {
  let mut warnings = Vec::new();
  let result =
    parse(text, PathBuf::from("/repo"), &mut warnings).map_err(|f| {
      assert_eq!(f.outcome, Outcome::Usage);
      f.problems
        .iter()
        .map(|p| format!("{} {}", p.location, p.what))
        .collect()
    });
  let warnings = warnings
    .iter()
    .map(|p| {
      assert_eq!(p.kind, Kind::Warning);
      format!("{} {} ({})", p.location, p.what, p.fix)
    })
    .collect();
  (result, warnings)
}

#[test]
fn defaults() {
  let (config, warnings) = read("");
  let config = config.unwrap();
  assert!(warnings.is_empty());
  assert_eq!(config.test_command, None);
  assert_eq!(config.test_junit, ".tym/results/junit.xml");
  assert_eq!(config.decisions_dir, "adr");
  assert_eq!(config.results_ignore(), ".tym/results/");
  assert_eq!(config.spec_dir, "spec");
  assert_eq!(config.agent_name, "claude");
  assert_eq!(config.agent_tools, None);
  assert!(config.agent_deny.is_empty());
  assert_eq!(config.agent_language, None);
  assert_eq!(config.agent_timeout, 30);
  assert_eq!(config.build_scope, Scope::Minimal);
}

#[test]
fn values_quotes_and_comments() {
  let text = "; comment\n# comment\n[test]\ncommand = \"npm test\"\n\
    junit = 'out/j.xml'\n[agent]\nlanguage = italiano\ntimeout = 5\n\
    [build]\nscope = complete\n";
  let config = read(text).0.unwrap();
  assert_eq!(config.test_command.as_deref(), Some("npm test"));
  assert_eq!(config.test_junit, "out/j.xml");
  assert_eq!(config.agent_language.as_deref(), Some("italiano"));
  assert_eq!(config.agent_timeout, 5);
  assert_eq!(config.build_scope, Scope::Complete);
}

#[test]
fn unknown_keys_and_sections_are_warnings() {
  let (config, warnings) = read("[test]\ncomand = x\n[tset]\na = b\n");
  assert!(config.is_ok());
  assert_eq!(warnings.len(), 2, "{warnings:?}");
  assert!(warnings[0].contains("did you mean test.command?"));
  assert!(warnings[1].contains("did you mean [test]?"));
}

#[test]
fn invalid_values_are_errors() {
  let text = "[build]\nscope = full\n[agent]\nname = codex\ntimeout = 0\n\
    [test]\ncommand =\nnot a key\n";
  let errors = read(text).0.unwrap_err();
  assert_eq!(errors.len(), 5, "{errors:?}");
  assert!(errors[0].contains("build.scope = full"));
  assert!(errors[1].contains("agent.name = codex is not supported"));
  assert!(errors[2].contains("agent.timeout = 0"));
  assert!(errors[3].contains("test.command has no value"));
  assert!(errors[4].contains("unrecognized line"));
}

#[test]
fn key_outside_a_section() {
  let errors = read("command = x\n").0.unwrap_err();
  assert!(errors[0].contains("outside any section"));
}

#[test]
fn test_command_is_written_without_touching_the_rest() {
  let original = "; mine\n[build]\nscope = minimal\n";
  let written = with_test_command(original, "npm test");
  assert_eq!(
    written,
    "; mine\n[build]\nscope = minimal\n\n[test]\ncommand = npm test\n"
  );

  let with_section = "[test]\njunit = j.xml\n\n[build]\nscope = minimal\n";
  assert_eq!(
    with_test_command(with_section, "make test"),
    "[test]\ncommand = make test\njunit = j.xml\n\n[build]\nscope = minimal\n"
  );

  let replaced = with_test_command("[test]\ncommand = old\n", "new");
  assert_eq!(replaced, "[test]\ncommand = new\n");
  let config = read(&replaced).0.unwrap();
  assert_eq!(config.test_command.as_deref(), Some("new"));
}

#[test]
fn test_command_takes_the_place_of_the_commented_slot() {
  let text = "[test]\n; empty: proposed at the first build\n; command =\n\
    ; junit = test-results/junit.xml\n";
  assert_eq!(
    with_test_command(text, "npm test"),
    "[test]\n; empty: proposed at the first build\ncommand = npm test\n\
     ; junit = test-results/junit.xml\n"
  );
}

#[test]
fn code_folder() {
  let none = read("").0.unwrap();
  assert_eq!(none.code_dir, None);
  assert_eq!(none.code_prefix(), "");
  assert_eq!(none.from_code(".tym/examples/"), ".tym/examples/");
  let code = read("[code]\ndir = code/\n").0.unwrap();
  assert_eq!(code.code_dir.as_deref(), Some("code"));
  assert_eq!(code.code_prefix(), "code/");
  assert_eq!(
    code.from_code(".tym/results/junit.xml"),
    "../.tym/results/junit.xml"
  );
  let nested = read("[code]\ndir = apps/web\n").0.unwrap();
  assert_eq!(nested.from_code(".tym/"), "../../.tym/");
  assert_eq!(read("[code]\ndir = .\n").0.unwrap().code_dir, None);
  for bad in ["../code", "/srv/code", "code/../.."] {
    let errors = read(&format!("[code]\ndir = {bad}\n")).0.unwrap_err();
    assert!(
      errors[0].contains("is outside the repository"),
      "{errors:?}"
    );
  }
}

#[test]
fn the_dependencies_command_and_none() {
  let config = read("[dependencies]\ncommand = npm ci\n").0.unwrap();
  assert_eq!(config.dependencies_command.as_deref(), Some("npm ci"));
  let config = read("[dependencies]\ncommand = none\n").0.unwrap();
  assert_eq!(config.dependencies_command.as_deref(), Some(""));
  let config = read("").0.unwrap();
  assert_eq!(config.dependencies_command, None);
  // written in its own section, after the others
  let text = "[test]\ncommand = make test\n";
  let written =
    tymaat::config::with_key(text, "dependencies", "command", "make deps");
  assert_eq!(
    written,
    "[test]\ncommand = make test\n\n[dependencies]\ncommand = make deps\n"
  );
  assert_eq!(
    tymaat::config::with_key(&written, "dependencies", "command", "none"),
    "[test]\ncommand = make test\n\n[dependencies]\ncommand = none\n"
  );
}

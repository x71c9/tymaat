//! The prompt of the build agent: texts included in the binary, filled with
//! the sections to build.

use std::fs;
use std::path::Path;

use crate::config::{Config, Scope};
use crate::spec::Spec;
use crate::state::{Change, SectionChange};

const BUILD: &str = include_str!("../prompts/build.md");
const MINIMAL: &str = include_str!("../prompts/scope-minimal.md");
const COMPLETE: &str = include_str!("../prompts/scope-complete.md");
const CONTRADICTIONS: &str = include_str!("../prompts/contradictions.md");
const PROPOSE: &str = include_str!("../prompts/propose.md");

/// Sections whose examples the agent must read, with their location.
pub struct ToRead {
  pub path: String,
  pub location: String,
}

pub fn build(
  config: &Config,
  scope: Scope,
  spec: &Spec,
  changes: &[SectionChange],
  examples: &[ToRead],
) -> String {
  let changes_text = changes_text(spec, changes);
  let examples_text = if examples.is_empty() {
    "None: in this build do not create or edit any file in .tym/examples/."
      .to_string()
  } else {
    let list: Vec<String> = examples
      .iter()
      .map(|e| {
        format!(
          "- [{}] ({}) -> .tym/examples/{}.json",
          e.path, e.location, e.path
        )
      })
      .collect();
    format!(
      "{}\n\nFor each section listed above, read its `--- examples` parts \
       and write `.tym/examples/<section path>.json`: a JSON array with one \
       object per example, `{{\"id\": \"<section path>#<n>\", \"input\": \
       \"...\", \"output\": \"...\"}}`, with n from 1 in the order of the \
       text. `input` is the situation, `output` the expected result, both \
       strings, with the author's values kept exactly (numbers, codes, \
       texts, multi-line results). Do not add, merge or drop examples. The \
       other files in `.tym/examples/` are locked: never edit them.",
      list.join("\n")
    )
  };
  let code = config.code_prefix();
  let junit = config.from_code(&config.test_junit);
  let place = if code.is_empty() {
    String::new()
  } else {
    format!(" from `{code}`")
  };
  let (test_rule, test_line) = match &config.test_command {
    Some(command) => (
      format!(
        "`{command}` runs{place} all tests and writes a JUnit XML report to \
         `{junit}`. Make sure the tests you write are run by it. Do not \
         change this command. Run it before you finish; all tests must pass."
      ),
      String::new(),
    ),
    None => (
      format!(
        "There is no test command yet. Set up the project so that one \
         command, run{place}, runs all tests and writes a JUnit XML report \
         to `{junit}`, run it before you finish (all tests must pass), and \
         give it in your final reply with a `TEST-COMMAND:` line. Do not \
         write it in `tymaat.ini`: tym does."
      ),
      "    TEST-COMMAND: the command that runs all tests and writes the \
       JUnit report\n"
        .to_string(),
    ),
  };
  let code_rule = if code.is_empty() {
    String::new()
  } else {
    format!(
      "10. **Code folder.** Everything you write, except the decisions, goes \
       in `{code}`: code, tests, manifests and lock files (`package.json`, \
       `Cargo.toml`, ...), configuration and the dependencies they install. \
       Start your shell work with `cd {dir}` and run every tool from there, \
       so that nothing is created in the root of the repository. From \
       `{code}`, the examples are in `{examples}` and the JUnit report goes \
       to `{junit}`; tym also gives its absolute path in the environment \
       variable `TYM_JUNIT`. Write in the root only files that tools read \
       only from there, such as `.gitignore` or `.github/`.\n",
      dir = code.trim_end_matches('/'),
      examples = config.from_code(".tym/examples/"),
    )
  };
  let (dependencies_rule, dependencies_line) =
    dependencies_texts(config, &place);
  let (run_rule, run_line) = run_texts(changes, code_rule.is_empty(), &place);
  let language = language(config);
  BUILD
    .replace("{{SPEC_DIR}}", &config.spec_dir)
    .replace("{{DECISIONS_DIR}}", &config.decisions_dir)
    .replace("{{CHANGES}}", &changes_text)
    .replace("{{SCOPE}}", scope.name())
    .replace(
      "{{SCOPE_RULES}}",
      match scope {
        Scope::Minimal => MINIMAL.trim_end(),
        Scope::Complete => COMPLETE.trim_end(),
      },
    )
    .replace("{{EXAMPLES}}", &examples_text)
    .replace("{{TEST_RULE}}", &test_rule)
    .replace("{{CODE_RULE}}\n", &code_rule)
    .replace("{{RUN_RULE}}\n", &run_rule)
    .replace("{{RUN_LINE}}\n", &run_line)
    .replace("{{CODE_PREFIX}}", &code)
    .replace("{{TEST_COMMAND_LINE}}\n", &test_line)
    .replace("{{DEPENDENCIES_RULE}}", &dependencies_rule)
    .replace("{{DEPENDENCIES_LINE}}\n", &dependencies_line)
    .replace("{{LANGUAGE}}", &language)
}

fn changes_text(spec: &Spec, changes: &[SectionChange]) -> String {
  let mut lines = vec![
    "These sections changed since the last accepted build, or must be \
     rebuilt:"
      .to_string(),
    String::new(),
  ];
  for c in changes {
    let place = spec
      .get(&c.path)
      .map(|s| format!(" ({})", s.location()))
      .unwrap_or_default();
    let line = match &c.change {
      Change::Added => format!("- added: [{}]{place}", c.path),
      Change::Changed => format!("- changed: [{}]{place}", c.path),
      Change::Removed => format!("- removed: [{}]", c.path),
      Change::Citing(cites) => format!(
        "- cites a changed section: [{}]{place}; its text did not change, \
         but it refers to {}: adapt its code only where those changes \
         require it",
        c.path,
        cites
          .iter()
          .map(|p| format!("[{p}]"))
          .collect::<Vec<_>>()
          .join(", ")
      ),
    };
    lines.push(line);
  }
  lines.join("\n")
}

/// The prompt of the contradiction check: the sections to build and every
/// file of the specification, with the number of each line.
pub fn contradictions(
  config: &Config,
  spec: &Spec,
  changes: &[SectionChange],
  root: &Path,
) -> String {
  CONTRADICTIONS
    .replace("{{CHANGES}}", &changes_text(spec, changes))
    .replace("{{LANGUAGE}}", &language(config))
    .replace("{{SPEC}}", numbered(spec, root).trim_end())
}

/// The prompt of `tym propose`: the rules, the material of the author as
/// the command assembled it, and every file of the specification with the
/// number of each line.
pub fn propose(
  config: &Config,
  spec: &Spec,
  root: &Path,
  input: &str,
) -> String {
  use crate::proposal::{MAX_LINES, MAX_PROPOSALS};
  PROPOSE
    .replace("{{SPEC_DIR}}", &config.spec_dir)
    .replace("{{ADR_DIR}}", &config.decisions_dir)
    .replace("{{MAX_PROPOSALS}}", &MAX_PROPOSALS.to_string())
    .replace("{{MAX_LINES}}", &MAX_LINES.to_string())
    .replace("{{SPEC}}", numbered(spec, root).trim_end())
    .replace("{{INPUT}}", input.trim_end())
}

/// Every file of the specification, with the number of each line.
fn numbered(spec: &Spec, root: &Path) -> String {
  let mut files: Vec<&str> = Vec::new();
  for section in &spec.sections {
    if !files.contains(&section.file.as_str()) {
      files.push(&section.file);
    }
  }
  let mut text = String::new();
  for file in files {
    let body = fs::read_to_string(root.join(file)).unwrap_or_default();
    text.push_str(&format!("### {file}\n\n"));
    for (index, line) in body.lines().enumerate() {
      text.push_str(&format!("{:>4} | {line}\n", index + 1));
    }
    text.push('\n');
  }
  text
}

fn language(config: &Config) -> String {
  config
    .agent_language
    .clone()
    .unwrap_or_else(|| "the language of the specification".to_string())
}

/// The rule and the line of the final reply for the sections under `[run]`,
/// only when the build has one.
/// The rule on the dependencies and the line of the final reply: the agent
/// gives the command that installs them and the files that list them; tym
/// runs the command in the repository of the author once the build is
/// accepted, and again only when those files change. Nothing in tym depends
/// on the language or on the package manager.
fn dependencies_texts(config: &Config, place: &str) -> (String, String) {
  let ignored = "Keep the installed dependencies out of git: list their \
                 folders in `.gitignore`.";
  let after = "tym runs it in the repository of the author once the build is \
               accepted, because the dependencies you install here stay in \
               this copy.";
  let files_rule = format!(
    "Give also, with a `DEPENDENCIES-FILES:` line, the files that list the \
     dependencies (such as the manifest and its lock file), separated by \
     commas, as paths{place}: tym runs the command again only when one of \
     them changes."
  );
  let given = "    DEPENDENCIES-COMMAND: the command that installs the \
               dependencies, or none\n";
  let change = "    DEPENDENCIES-COMMAND: only when the command that installs \
                the dependencies must change\n";
  let files_line = "    DEPENDENCIES-FILES: the files that list the \
                    dependencies, separated by commas\n";
  let files_change = "    DEPENDENCIES-FILES: only when the files that list \
                      the dependencies change\n";
  match config.dependencies_command.as_deref() {
    None => (
      format!(
        "Install what the project needs to build, test and run (packages, \
         libraries, tools) the way its language expects. {ignored} There is \
         no command for the dependencies yet: give in your final reply, with \
         a `DEPENDENCIES-COMMAND:` line, the one command that installs them \
         all (tym runs it with `sh -c`{place}), or \
         `DEPENDENCIES-COMMAND: none` when nothing has to be installed. It \
         must be safe to run again. {after} {files_rule} \
         Do not write them in `tymaat.ini`: tym does."
      ),
      format!("{given}{files_line}"),
    ),
    Some("") => (
      format!(
        "So far nothing has to be installed. If you add dependencies, install \
         them the way the language of the project expects, keep them out of \
         git (list their folders in `.gitignore`), and give, with a \
         `DEPENDENCIES-COMMAND:` line, the command that installs them all (tym \
         runs it with `sh -c`{place}); it must be safe to run again. {after} \
         {files_rule}"
      ),
      format!("{change}{files_change}"),
    ),
    Some(command) if config.dependencies_files.is_empty() => (
      format!(
        "`{command}` installs{place} the dependencies of the project; {after} \
         {ignored} If you add or remove dependencies, keep this command \
         working; give a new one with a `DEPENDENCIES-COMMAND:` line only if \
         it must change. {files_rule}"
      ),
      format!("{change}{files_line}"),
    ),
    Some(command) => (
      format!(
        "`{command}` installs{place} the dependencies of the project; {after} \
         It runs again only when one of these files changes: {}. {ignored} \
         If you add or remove dependencies, keep this command working; give \
         a new one with a `DEPENDENCIES-COMMAND:` line only if it must change, \
         and the files with a `DEPENDENCIES-FILES:` line only if they change.",
        config.dependencies_files.join(", ")
      ),
      format!("{change}{files_change}"),
    ),
  }
}

fn run_texts(
  changes: &[SectionChange],
  first: bool,
  place: &str,
) -> (String, String) {
  let any = changes.iter().any(|c| {
    c.change != Change::Removed && c.path.starts_with(crate::reply::RUN_PREFIX)
  });
  if !any {
    return (String::new(), String::new());
  }
  let number = if first { 10 } else { 11 };
  let rule = format!(
    "{number}. **Commands of the project.** A section under `[run]`, such as \
     `[run.deploy]`, describes a command that the author starts with `tym \
     run deploy`. Write what it does as a script or as a script of the \
     package manager, and give the command that starts it in your final \
     reply with a `RUN [run.deploy]: <command>` line: tym runs it with `sh \
     -c`{place}, followed by the arguments the author gives. Never run these \
     commands yourself: they can deploy, change data or call external \
     services. Write tests for them only if their text asks for it.\n"
  );
  let line = "    RUN [run.name]: the command that tym run name starts, for a \
              section under [run]\n"
    .to_string();
  (rule, line)
}

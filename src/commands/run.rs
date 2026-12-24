//! `tym run`: runs a command of the project, described by the author in a
//! section under `[run]` and written by the agent, without AI.

use std::path::Path;
use std::process::Command;

use crate::commands::check;
use crate::config::FILE;
use crate::outcome::{self, Fail, Outcome, Problem, Res};
use crate::reply::RUN_PREFIX;
use crate::report::{self, COMMAND, HEADING, NOTE};
use crate::spec::Spec;
use crate::state::{self, Change};

/// A command of the project: its name, the first line of its section and
/// the command given by the agent, if built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
  pub name: String,
  pub summary: String,
  pub command: Option<String>,
  /// The section changed, or was added, after the last accepted build.
  pub changed: bool,
}

/// The sections under `[run]`, in the order of the specification.
pub fn entries(
  spec: &Spec,
  commands: &state::Commands,
  changes: &[state::SectionChange],
) -> Vec<Entry> {
  spec
    .sections
    .iter()
    .filter_map(|s| {
      let name = s.path.strip_prefix(RUN_PREFIX)?;
      let summary = s
        .text
        .lines()
        .skip(1)
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with("---"))
        .unwrap_or_default()
        .to_string();
      let changed = changes.iter().any(|c| {
        c.path == s.path && matches!(c.change, Change::Added | Change::Changed)
      });
      Some(Entry {
        name: name.to_string(),
        summary,
        command: commands.rows.get(&s.path).cloned(),
        changed,
      })
    })
    .collect()
}

pub fn run(dir: &Path, name: Option<&str>, args: &[String]) -> Res<Outcome> {
  let mut warnings = Vec::new();
  let project = check::load(dir, &mut warnings)?;
  let root = project.config.root.clone();
  let lock = state::read_lock(&root, &mut warnings)?;
  let commands = state::read_commands(&root, &mut warnings)?;
  report::problems(&warnings);
  let changes = state::changes(&project.spec, &lock);
  let list = entries(&project.spec, &commands, &changes);
  let Some(name) = name else {
    print_list(&list);
    return Ok(Outcome::Ok);
  };
  let Some(entry) = list.iter().find(|e| e.name == name) else {
    let names = list.iter().map(|e| e.name.as_str());
    let fix = match outcome::closest(name, names, 3) {
      Some(close) => format!("did you mean tym run {close}?"),
      None if list.is_empty() => format!(
        "describe it in a section [run.{name}] of the specification, then \
         run tym build"
      ),
      None => "tym run lists the commands of the project".to_string(),
    };
    return Err(Fail::usage(
      format!("[run.{name}]"),
      "no such section in the specification",
      fix,
    ));
  };
  let Some(command) = &entry.command else {
    return Err(Fail::usage(
      format!("[run.{name}]"),
      "not built yet: the agent has not written this command",
      "run tym build",
    ));
  };
  if entry.changed {
    report::problems(&[Problem::warning(
      format!("[run.{name}]"),
      "its text changed after the last build: this is the command of the \
       last build",
      "run tym build to update it",
    )]);
  }
  let workdir = match &project.config.code_dir {
    Some(code) => root.join(code),
    None => root.clone(),
  };
  if !workdir.is_dir() {
    return Err(Fail::usage(
      FILE,
      format!(
        "the folder of the code {} does not exist",
        project.config.code_prefix()
      ),
      "run tym build to let the agent create it, or fix [code] dir",
    ));
  }
  report::line(&format!("{NOTE}running: {command}{NOTE:#}"));
  let status = Command::new("sh")
    .arg("-c")
    .arg(format!("{command} \"$@\""))
    .arg(format!("tym run {name}"))
    .args(args)
    .current_dir(&workdir)
    .status()
    .map_err(|e| {
      Fail::system("", format!("cannot run sh: {e}"), "install a POSIX shell")
    })?;
  if status.code() == Some(127) {
    let place = project
      .config
      .code_dir
      .as_ref()
      .map(|d| format!(" in {d}/"))
      .unwrap_or_default();
    let install = crate::testrun::install_hint(&project.config, &place);
    report::problems(&[Problem::warning(
      format!("tym run {name}"),
      "a program of the command was not found (exit code 127)",
      format!(
        "if it is a dependency of the project, install the dependencies\
         {install}; tym installs them after each accepted build"
      ),
    )]);
  }
  match status.code() {
    Some(0) => Ok(Outcome::Ok),
    Some(code) => Ok(Outcome::Exit(u8::try_from(code).unwrap_or(1))),
    // stopped by a signal, as a shell reports it
    None => {
      use std::os::unix::process::ExitStatusExt;
      let signal = status.signal().unwrap_or(1);
      Ok(Outcome::Exit(u8::try_from(128 + signal).unwrap_or(1)))
    }
  }
}

fn print_list(list: &[Entry]) {
  if list.is_empty() {
    report::line("No command in the specification.");
    report::next(
      "tym build",
      "after describing a command in a section such as [run.deploy]",
    );
    return;
  }
  let width = report::width();
  let column = list.iter().map(|e| e.name.len()).max().unwrap_or(0) + 4;
  report::heading("Commands");
  for e in list {
    let summary = if e.summary.is_empty() {
      "(no description)".to_string()
    } else {
      e.summary.clone()
    };
    let body = report::wrap(&summary, column, column, width);
    let pad = " ".repeat(column - 2 - e.name.len());
    crate::outln!("  {COMMAND}{}{COMMAND:#}{pad}{body}", e.name);
    let indent = " ".repeat(column);
    let note = match (&e.command, e.changed) {
      (None, _) => "not built yet: tym build".to_string(),
      (Some(c), true) => format!("runs {c}; changed after the last build"),
      (Some(c), false) => format!("runs {c}"),
    };
    let note = report::wrap(&note, column, column, width);
    crate::outln!("{indent}{NOTE}{note}{NOTE:#}");
  }
  let first = &list[0].name;
  crate::outln!(
    "\n{HEADING}usage:{HEADING:#} tym run <name> [arguments], for example \
     tym run {first}"
  );
}

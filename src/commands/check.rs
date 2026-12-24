//! `tym check`: the specification and the sections to build, without AI.

use std::path::Path;

use crate::config;
use crate::gitops;
use crate::outcome::{Outcome, Problem, Res};
use crate::report::{self, ADDED, CHANGED, CITING, NOTE, REMOVED};
use crate::spec::{self, Spec};
use crate::state::{self, Change, SectionChange};

/// A project: its configuration and its specification, ready to use.
pub struct Project {
  pub config: config::Config,
  pub spec: Spec,
}

/// Finds the repository, reads `tymaat.ini` and the specification.
pub fn load(dir: &Path, warnings: &mut Vec<Problem>) -> Res<Project> {
  let root = gitops::toplevel(dir)?;
  let config = config::load(&root, warnings)?;
  let spec = spec::load(&root, &config, warnings)?;
  Ok(Project { config, spec })
}

pub fn run(dir: &Path) -> Res<Outcome> {
  let mut warnings = Vec::new();
  let project = match load(dir, &mut warnings) {
    Ok(project) => project,
    Err(mut fail) => {
      fail.problems.extend(warnings);
      if fail.outcome == Outcome::SpecErrors {
        print_spec_errors(&fail.problems);
        return Ok(Outcome::SpecErrors);
      }
      return Err(fail);
    }
  };
  let lock = state::read_lock(&project.config.root, &mut warnings)?;
  report::problems(&warnings);
  let changes = state::changes(&project.spec, &lock);
  let total = project.spec.sections.len();
  if changes.is_empty() {
    report::line(&format!(
      "{} checked: every section matches the last accepted build.",
      report::plural(total, "section", "sections")
    ));
    return Ok(Outcome::Ok);
  }
  report::line(&format!(
    "{} checked, no errors.",
    report::plural(total, "section", "sections")
  ));
  print_changes(&project.spec, &changes);
  report::next(
    "tym build",
    &format!(
      "build {}",
      report::plural(changes.len(), "section", "sections")
    ),
  );
  Ok(Outcome::Ok)
}

/// The word and the color of a change, the same in every report.
pub fn change_word(change: &Change) -> (anstyle::Style, &'static str) {
  match change {
    Change::Added => (ADDED, "added"),
    Change::Changed => (CHANGED, "changed"),
    Change::Removed => (REMOVED, "removed"),
    Change::Citing(_) => (CITING, "citing"),
  }
}

/// Why a section that did not change is rebuilt.
pub fn citing_why(cites: &[String]) -> String {
  let names: Vec<String> = cites.iter().map(|p| format!("[{p}]")).collect();
  format!(
    "rebuilt because it cites {}, which changed",
    names.join(", ")
  )
}

/// The list of the sections to build, with the reason and the place.
pub fn print_changes(spec: &Spec, changes: &[SectionChange]) {
  report::heading("Sections to build");
  let name_width = changes
    .iter()
    .map(|c| c.path.chars().count() + 2)
    .max()
    .unwrap_or(0);
  for c in changes {
    let (style, word) = change_word(&c.change);
    let name = format!("[{}]", c.path);
    let place = spec.get(&c.path).map(|s| s.location()).unwrap_or_default();
    // the reason follows the place, or goes under the name when it has
    // no room
    let used = 2
      + 8
      + 1
      + name_width.max(name.chars().count())
      + 2
      + place.chars().count();
    let why = match &c.change {
      Change::Citing(cites) => {
        let text = citing_why(cites);
        let fits = used + 2 + text.chars().count() <= report::width();
        let text = if fits {
          format!("  {text}")
        } else {
          format!(
            "\n{}{}",
            " ".repeat(11),
            report::wrap(&text, 11, 11, report::width())
          )
        };
        format!("{NOTE}{text}{NOTE:#}")
      }
      _ => String::new(),
    };
    let line = format!(
      "  {style}{word:<8}{style:#} {name:<name_width$}  {NOTE}{place}{NOTE:#}{why}"
    );
    // a removed section has no place: no blanks at the end of the line
    let line = if place.is_empty() && why.is_empty() {
      format!("  {style}{word:<8}{style:#} {name}")
    } else {
      line
    };
    crate::outln!("{line}");
  }
}

/// Errors of the specification, with their count and the next step.
pub fn print_spec_errors(problems: &[Problem]) {
  report::problems(problems);
  let (errors, _) = report::count(problems);
  crate::errln!(
    "\n{} in the specification.",
    report::plural(errors, "error", "errors")
  );
  report::next_err("tym check", "after fixing them");
}

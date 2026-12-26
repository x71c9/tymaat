//! `tym test`: runs the tests and links every failure to its section,
//! without AI.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::commands::check;
use crate::examples;
use crate::gitops;
use crate::outcome::{Outcome, Problem, Res};
use crate::report::{self, ERROR, GOOD, HEADING, NOTE};
use crate::spec::Spec;
use crate::state::{self, Files};
use crate::testrun::{self, Case, Status, TestRun};

/// An ADR of the project: file, title and the sections it names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
  pub file: String,
  pub title: String,
  pub sections: Vec<String>,
}

/// The ADRs in the folder of the decisions, with the sections of their
/// `Sections:` line.
pub fn decisions(root: &Path, dir: &str) -> Vec<Decision> {
  let Ok(entries) = fs::read_dir(root.join(dir)) else {
    return Vec::new();
  };
  let mut found: Vec<Decision> = entries
    .flatten()
    .filter(|e| e.path().extension().is_some_and(|x| x == "md"))
    .filter_map(|e| {
      let text = fs::read_to_string(e.path()).ok()?;
      Some(parse_decision(
        &format!("{dir}/{}", e.file_name().to_string_lossy()),
        &text,
      ))
    })
    .collect();
  found.sort_by(|a, b| a.file.cmp(&b.file));
  found
}

pub fn parse_decision(file: &str, text: &str) -> Decision {
  let title = text
    .lines()
    .find_map(|l| l.strip_prefix("# "))
    .unwrap_or("")
    .trim()
    .to_string();
  let sections = text
    .lines()
    .find_map(|l| {
      l.trim_start_matches(['-', '*', ' '])
        .strip_prefix("Sections:")
    })
    .map(|list| {
      list
        .split([',', ' '])
        .map(|s| s.trim().trim_start_matches('[').trim_end_matches(']'))
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
    })
    .unwrap_or_default();
  Decision {
    file: file.to_string(),
    title,
    sections,
  }
}

pub fn run(dir: &Path, sensitivity: bool) -> Res<Outcome> {
  let mut warnings = Vec::new();
  let project = check::load(dir, &mut warnings)?;
  let root = project.config.root.clone();
  // the sensitivity check changes files for a moment: only on a clean tree
  let clean = gitops::is_clean(&root)?;
  let files = state::read_files(&root, &mut warnings)?;
  let lock = state::read_examples_lock(&root, &mut warnings)?;
  let (lock_errors, lock_warnings) =
    examples::lock_check(&root, &project.spec, &lock);
  warnings.extend(lock_warnings);
  report::problems(&warnings);
  let command = project.config.test_command.clone().unwrap_or_default();
  if !command.is_empty() {
    report::line(&format!("{NOTE}running: {command}{NOTE:#}"));
  }
  let log = gitops::log_dir(&root)?.join("test.log");
  let run = testrun::run(&root, &project.config, &log)?;
  let mut outcome = show(
    &root,
    &project.config.decisions_dir,
    &project.spec,
    &files,
    &run,
  );

  // author examples
  let sections: Vec<String> = lock.sections.keys().cloned().collect();
  let all = examples::load_all(&root, &sections);
  let statuses = examples::status(&all, &run.cases);
  let mut problems = lock_errors;
  problems.extend(examples::status_problems(&statuses));
  let mut verified = false;
  let mut skipped: Option<&str> = None;
  if sensitivity && !all.is_empty() {
    if run.count(Status::Fail) > 0 || !problems.is_empty() {
      skipped = Some("it runs only when every test and example passes");
    } else if !clean {
      skipped = Some(
        "there are uncommitted changes, and the check changes files for a \
         moment: commit them to run it",
      );
    } else {
      report::line(&format!(
        "{NOTE}checking that the tests of the author examples depend on the \
         expected outputs...{NOTE:#}"
      ));
      let log = gitops::log_dir(&root)?.join("sensitivity.log");
      let found =
        examples::sensitivity(&root, &project.config, &sections, &log)?;
      problems.extend(examples::sensitivity_problems(&found));
      // the report of the last run must match the files as they are
      testrun::run(&root, &project.config, &log)?;
      verified = true;
    }
  }
  if !problems.is_empty() {
    report::problems(&problems);
    if problems
      .iter()
      .any(|p| p.kind == crate::outcome::Kind::Error)
    {
      outcome = Outcome::ChecksFailed;
    }
  }
  if !all.is_empty() && outcome == Outcome::Ok {
    let how = if verified {
      ", each test fails when its expected output changes"
    } else {
      ""
    };
    report::line(&format!(
      "{GOOD}author examples: {} passed{how}.{GOOD:#}",
      all.len()
    ));
  }
  if let Some(why) = skipped {
    report::line(&format!("{NOTE}sensitivity check skipped: {why}.{NOTE:#}"));
  }
  if outcome == Outcome::Ok {
    if !all.is_empty() && !verified && clean {
      report::next(
        "tym test",
        "without --fast, to check also that the example tests depend on the \
         expected outputs",
      );
    } else {
      report::next("tym check", "after the next change to the specification");
    }
  }
  Ok(outcome)
}

/// Prints the result of a test run and returns the outcome.
pub fn show(
  root: &Path,
  decisions_dir: &str,
  spec: &Spec,
  files: &Files,
  run: &TestRun,
) -> Outcome {
  let (pass, fail, skip) = (
    run.count(Status::Pass),
    run.count(Status::Fail),
    run.count(Status::Skip),
  );
  let mut summary = format!(
    "{}: {pass} passed",
    report::plural(run.cases.len(), "test", "tests")
  );
  if fail > 0 {
    summary.push_str(&format!(", {fail} failed"));
  }
  if skip > 0 {
    summary.push_str(&format!(", {skip} skipped"));
  }
  let without: Vec<&Case> =
    run.cases.iter().filter(|c| c.section.is_none()).collect();

  if fail == 0 {
    let failed_command = run.exit.is_some_and(|c| c != 0) || run.exit.is_none();
    if failed_command {
      report::problems(&[Problem::error(
        "tests",
        format!(
          "the test command failed ({}) but no test in the report failed",
          run
            .exit
            .map(|c| format!("exit code {c}"))
            .unwrap_or_else(|| "stopped by a signal".into())
        ),
        format!(
          "read its output in {}: a test file may not load or compile",
          run.log.display()
        ),
      )]);
      tail(&run.log);
      return Outcome::ChecksFailed;
    }
    report::line(&format!("{GOOD}{summary}.{GOOD:#}"));
    if !without.is_empty() {
      report::line(&format!(
        "{NOTE}{} without a [section] prefix in the name.{NOTE:#}",
        report::plural(without.len(), "test", "tests")
      ));
    }
    return Outcome::Ok;
  }

  report::line(&format!("{ERROR}{summary}.{ERROR:#}"));
  let decisions = decisions(root, decisions_dir);
  // failures grouped by section, sections in the order of the spec
  let mut groups: BTreeMap<(usize, String), Vec<&Case>> = BTreeMap::new();
  for case in run.cases.iter().filter(|c| c.status == Status::Fail) {
    let key = match &case.section {
      Some(path) => {
        let order = spec
          .sections
          .iter()
          .position(|s| &s.path == path)
          .unwrap_or(usize::MAX - 1);
        (order, path.clone())
      }
      None => (usize::MAX, String::new()),
    };
    groups.entry(key).or_default().push(case);
  }
  let width = report::width();
  for ((_, path), cases) in &groups {
    if path.is_empty() {
      report::heading("Tests without a section");
    } else {
      let place = match spec.get(path) {
        Some(s) => s.location(),
        None => "not in the specification".to_string(),
      };
      crate::outln!("\n{HEADING}[{path}]{HEADING:#}  {NOTE}{place}{NOTE:#}");
    }
    for case in cases {
      crate::outln!("  {ERROR}fails{ERROR:#}  {}", case.name);
      let message: Vec<&str> = case
        .message
        .lines()
        .filter(|l| !l.trim().is_empty())
        .take(8)
        .collect();
      for line in message {
        let shown: String =
          line.chars().take(width.saturating_sub(9)).collect();
        crate::outln!("         {shown}");
      }
    }
    if path.is_empty() {
      continue;
    }
    let own = files.of(path);
    if !own.is_empty() {
      crate::outln!("  {NOTE}files:{NOTE:#}     {}", own.join(", "));
    }
    for d in decisions.iter().filter(|d| d.sections.contains(path)) {
      crate::outln!("  {NOTE}decision:{NOTE:#}  {}  {}", d.file, d.title);
    }
  }
  crate::outln!(
    "\n{NOTE}output of the test command: {}{NOTE:#}",
    run.log.display()
  );
  report::next(
    "tym test",
    "after a human fix of the code, or of the section and then tym build",
  );
  Outcome::ChecksFailed
}

/// The last lines of a log.
fn tail(log: &Path) {
  let Ok(text) = fs::read_to_string(log) else {
    return;
  };
  let lines: Vec<&str> = text.lines().collect();
  let start = lines.len().saturating_sub(15);
  for line in &lines[start..] {
    crate::errln!("  {NOTE}|{NOTE:#} {line}");
  }
}

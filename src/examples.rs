//! The author examples: written in free text under `--- examples`, read by
//! the agent into `.tym/examples/<section>.json`, then locked.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::outcome::{Problem, Res};
use crate::spec::{Spec, fingerprint};
use crate::state::ExamplesLock;
use crate::testrun::{self, Case, Status};

pub const DIR: &str = ".tym/examples";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Example {
  pub id: String,
  pub input: String,
  pub output: String,
}

pub fn file_of(section: &str) -> String {
  format!("{DIR}/{section}.json")
}

/// What a build does with the examples of each section.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
  /// Examples whose text changed, or never read: the agent reads them.
  pub read: Vec<String>,
  /// Examples whose text did not change: locked.
  pub keep: Vec<String>,
  /// Sections that no longer have examples: their file is removed.
  pub drop: Vec<String>,
}

pub fn plan(spec: &Spec, lock: &ExamplesLock, root: &Path) -> Plan {
  let mut plan = Plan::default();
  for section in &spec.sections {
    if section.examples_fingerprint().is_none() {
      continue;
    }
    let locked = lock
      .sections
      .get(&section.path)
      .is_some_and(|(t, _)| section.examples_match(t))
      && root.join(file_of(&section.path)).exists();
    if locked {
      plan.keep.push(section.path.clone());
    } else {
      plan.read.push(section.path.clone());
    }
  }
  for path in lock.sections.keys() {
    let has = spec.get(path).is_some_and(|s| s.examples_text.is_some());
    if !has {
      plan.drop.push(path.clone());
    }
  }
  plan
}

/// Reads and checks the file of examples of a section.
pub fn validate(dir: &Path, section: &str) -> Result<Vec<Example>, String> {
  let file = file_of(section);
  let text = fs::read_to_string(dir.join(&file))
    .map_err(|_| format!("{file} was not written"))?;
  let shape = format!(
    "{file} must be a non-empty array of {{\"id\": \"{section}#<n>\", \
     \"input\": string, \"output\": string}}"
  );
  let examples: Vec<Example> =
    serde_json::from_str(&text).map_err(|_| shape.clone())?;
  if examples.is_empty() {
    return Err(shape);
  }
  for (index, example) in examples.iter().enumerate() {
    let expected = format!("{section}#{}", index + 1);
    if example.id != expected {
      return Err(format!(
        "{file}: example {} has id {}, expected {expected}",
        index + 1,
        example.id
      ));
    }
  }
  Ok(examples)
}

/// Fingerprint of the file of examples of a section.
pub fn file_fingerprint(dir: &Path, section: &str) -> Option<String> {
  fs::read_to_string(dir.join(file_of(section)))
    .ok()
    .map(|t| fingerprint(&t))
}

/// The lock after a build: for every section with examples, the fingerprint
/// of their text and of their file.
pub fn lock_after(spec: &Spec, dir: &Path) -> ExamplesLock {
  let mut lock = ExamplesLock::default();
  for section in &spec.sections {
    if let (Some(text), Some(file)) = (
      section.examples_fingerprint(),
      file_fingerprint(dir, &section.path),
    ) {
      lock.sections.insert(section.path.clone(), (text, file));
    }
  }
  lock
}

/// Locked files that were changed or removed after their acceptance, and
/// examples whose text changed since (to read again with tym build).
pub fn lock_check(
  root: &Path,
  spec: &Spec,
  lock: &ExamplesLock,
) -> (Vec<Problem>, Vec<Problem>) {
  let mut errors = Vec::new();
  let mut warnings = Vec::new();
  for (section, (text, file)) in &lock.sections {
    let path = file_of(section);
    match file_fingerprint(root, section) {
      None => errors.push(Problem::error(
        &path,
        "the locked examples are missing",
        format!(
          "only tym build writes them: restore them with git checkout -- {path}"
        ),
      )),
      Some(now) if now != *file => errors.push(Problem::error(
        &path,
        "the locked examples changed after they were accepted",
        format!(
          "only tym build writes them: restore them with git checkout -- {path}"
        ),
      )),
      Some(_) => {}
    }
    let changed = spec.get(section).is_none_or(|s| !s.examples_match(text));
    if changed {
      warnings.push(Problem::warning(
        &path,
        format!("the examples of [{section}] changed in the specification"),
        "run tym build, so that the agent reads them again",
      ));
    }
  }
  (errors, warnings)
}

/// Every example of the locked or read files of `sections`.
pub fn load_all(dir: &Path, sections: &[String]) -> Vec<Example> {
  sections
    .iter()
    .filter_map(|s| validate(dir, s).ok())
    .flatten()
    .collect()
}

/// Whether a test name contains the id, not followed by a digit:
/// `greet#1` matches `[greet] greet#1 Ada` but not `[greet] greet#10`.
pub fn matches(name: &str, id: &str) -> bool {
  let mut rest = name;
  while let Some(at) = rest.find(id) {
    let after = &rest[at + id.len()..];
    if !after.chars().next().is_some_and(|c| c.is_ascii_digit()) {
      return true;
    }
    rest = &rest[at + id.len()..];
  }
  false
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExampleStatus {
  Pass,
  Fail,
  Skip,
  Missing,
}

/// The status of every example in a test run.
pub fn status(
  examples: &[Example],
  cases: &[Case],
) -> Vec<(String, ExampleStatus)> {
  examples
    .iter()
    .map(|e| {
      let found: Vec<&Case> =
        cases.iter().filter(|c| matches(&c.name, &e.id)).collect();
      let status = if found.is_empty() {
        ExampleStatus::Missing
      } else if found.iter().any(|c| c.status == Status::Fail) {
        ExampleStatus::Fail
      } else if found.iter().any(|c| c.status == Status::Pass) {
        ExampleStatus::Pass
      } else {
        ExampleStatus::Skip
      };
      (e.id.clone(), status)
    })
    .collect()
}

/// Errors for the examples whose test is missing, skipped or failing.
pub fn status_problems(statuses: &[(String, ExampleStatus)]) -> Vec<Problem> {
  statuses
    .iter()
    .filter_map(|(id, s)| {
      let (what, fix) = match s {
        ExampleStatus::Pass => return None,
        ExampleStatus::Missing => (
          "has no test",
          "every example needs a test whose name contains its id",
        ),
        ExampleStatus::Skip => (
          "has only skipped tests",
          "an example test cannot be skipped",
        ),
        ExampleStatus::Fail => (
          "fails",
          "the code does not give the expected output of the author",
        ),
      };
      Some(Problem::error(id, format!("example {id} {what}"), fix))
    })
    .collect()
}

/// Changes one character of a value: the last digit; for an output without
/// digits the last letter or digit; incremented with wrap (`9` to `0`, `z` to
/// `a`, `Z` to `A`). An output without letters and digits gets an `x` at the
/// end. An input without digits is left as it is (`None`).
pub fn mutate(value: &str, is_output: bool) -> Option<String> {
  let has_digit = value.chars().any(|c| c.is_ascii_digit());
  let class = |c: char| {
    if has_digit {
      c.is_ascii_digit()
    } else {
      c.is_ascii_alphanumeric()
    }
  };
  if !is_output && !has_digit {
    return None;
  }
  let mut chars: Vec<char> = value.chars().collect();
  match chars.iter().rposition(|c| class(*c)) {
    Some(at) => {
      chars[at] = match chars[at] {
        '9' => '0',
        'z' => 'a',
        'Z' => 'A',
        c => (c as u8 + 1) as char,
      };
      Some(chars.into_iter().collect())
    }
    None => Some(format!("{value}x")),
  }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sensitivity {
  /// The test fails when the expected output changes.
  Ok,
  /// The test passes with a wrong expected output: it does not compare
  /// with the value of the file (copied, hard-coded or tautological).
  InsensitiveOutput,
  /// The test passes with a different input: the code under test may be
  /// replaced by a mock, or the output does not depend on that character.
  InsensitiveInput,
}

/// Puts the original file back when dropped, even on errors.
struct Restore<'a> {
  path: &'a Path,
  original: String,
}

impl Drop for Restore<'_> {
  fn drop(&mut self) {
    let _ = fs::write(self.path, &self.original);
  }
}

/// For every file of examples: runs the tests with the expected outputs
/// changed, then with the inputs changed, and reports the tests that still
/// pass. Two runs of the tests per file.
pub fn sensitivity(
  dir: &Path,
  config: &Config,
  sections: &[String],
  log: &Path,
) -> Res<Vec<(String, Sensitivity)>> {
  let mut result: BTreeMap<String, Sensitivity> = BTreeMap::new();
  for section in sections {
    let Ok(examples) = validate(dir, section) else {
      continue;
    };
    let path = dir.join(file_of(section));
    let original = fs::read_to_string(&path).unwrap_or_default();
    let _restore = Restore {
      path: &path,
      original: original.clone(),
    };
    for is_output in [true, false] {
      let mut changed: Vec<&str> = Vec::new();
      let mut mutated = examples.clone();
      for (original, e) in examples.iter().zip(mutated.iter_mut()) {
        let value = if is_output {
          &mut e.output
        } else {
          &mut e.input
        };
        if let Some(new) = mutate(value, is_output) {
          *value = new;
          changed.push(original.id.as_str());
        }
      }
      if changed.is_empty() {
        continue;
      }
      let text = serde_json::to_string_pretty(&mutated).unwrap_or_default();
      let _ = fs::write(&path, text);
      let run = testrun::run(dir, config, log)?;
      let _ = fs::write(&path, &original);
      for id in changed {
        let still_passes = run
          .cases
          .iter()
          .any(|c| matches(&c.name, id) && c.status == Status::Pass);
        let entry = result.entry(id.to_string()).or_insert(Sensitivity::Ok);
        if still_passes && *entry == Sensitivity::Ok {
          *entry = if is_output {
            Sensitivity::InsensitiveOutput
          } else {
            Sensitivity::InsensitiveInput
          };
        }
      }
    }
  }
  Ok(result.into_iter().collect())
}

/// Problems from a sensitivity check: errors for the outputs, warnings for
/// the inputs.
pub fn sensitivity_problems(found: &[(String, Sensitivity)]) -> Vec<Problem> {
  found
    .iter()
    .filter_map(|(id, s)| match s {
      Sensitivity::Ok => None,
      Sensitivity::InsensitiveOutput => Some(Problem::error(
        id,
        format!(
          "the test of example {id} still passes with a wrong expected output"
        ),
        "the test must load the expected output from the file of examples \
         and compare the result of the real code with it",
      )),
      Sensitivity::InsensitiveInput => Some(Problem::warning(
        id,
        format!("the test of example {id} still passes with a different input"),
        "check that the test runs the real code and not a mock",
      )),
    })
    .collect()
}

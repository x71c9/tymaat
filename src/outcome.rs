//! Problems and outcomes shared by every module.

/// How serious a problem is.
#[derive(
  Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize,
)]
pub enum Kind {
  Error,
  Warning,
}

/// One thing that went wrong: what, where, and how to fix it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Problem {
  pub kind: Kind,
  /// `file:line`, a file, or empty when the problem has no place.
  pub location: String,
  pub what: String,
  pub fix: String,
}

impl Problem {
  pub fn error(
    location: impl Into<String>,
    what: impl Into<String>,
    fix: impl Into<String>,
  ) -> Self {
    Self {
      kind: Kind::Error,
      location: location.into(),
      what: what.into(),
      fix: fix.into(),
    }
  }

  pub fn warning(
    location: impl Into<String>,
    what: impl Into<String>,
    fix: impl Into<String>,
  ) -> Self {
    Self {
      kind: Kind::Warning,
      ..Self::error(location, what, fix)
    }
  }
}

/// The class of result of a command, one exit code each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
  Ok,
  /// git or the agent missing, unreadable files.
  System,
  /// Wrong options, configuration or repository state.
  Usage,
  SpecErrors,
  Contradictions,
  AgentFailed,
  ChecksFailed,
  Discarded,
  /// The exit code of a command of the project run by `tym run`.
  Exit(u8),
}

impl Outcome {
  pub fn code(self) -> u8 {
    match self {
      Outcome::Ok => 0,
      Outcome::System => 1,
      Outcome::Usage => 2,
      Outcome::SpecErrors => 3,
      Outcome::Contradictions => 4,
      Outcome::AgentFailed => 5,
      Outcome::ChecksFailed => 6,
      Outcome::Discarded => 7,
      Outcome::Exit(code) => code,
    }
  }
}

/// A command that stopped, with the problems that explain why.
#[derive(Debug, Clone)]
pub struct Fail {
  pub outcome: Outcome,
  pub problems: Vec<Problem>,
}

impl Fail {
  pub fn new(outcome: Outcome, problem: Problem) -> Self {
    Self {
      outcome,
      problems: vec![problem],
    }
  }

  pub fn many(outcome: Outcome, problems: Vec<Problem>) -> Self {
    Self { outcome, problems }
  }

  pub fn usage(
    location: impl Into<String>,
    what: impl Into<String>,
    fix: impl Into<String>,
  ) -> Self {
    Self::new(Outcome::Usage, Problem::error(location, what, fix))
  }

  pub fn system(
    location: impl Into<String>,
    what: impl Into<String>,
    fix: impl Into<String>,
  ) -> Self {
    Self::new(Outcome::System, Problem::error(location, what, fix))
  }
}

pub type Res<T> = Result<T, Fail>;

/// Levenshtein distance, used to suggest the closest known name.
pub fn distance(a: &str, b: &str) -> usize {
  let b: Vec<char> = b.chars().collect();
  let mut row: Vec<usize> = (0..=b.len()).collect();
  for (i, ca) in a.chars().enumerate() {
    let mut prev = row[0];
    row[0] = i + 1;
    for (j, cb) in b.iter().enumerate() {
      let cur = row[j + 1];
      row[j + 1] = if ca == *cb {
        prev
      } else {
        1 + prev.min(row[j]).min(cur)
      };
      prev = cur;
    }
  }
  row[b.len()]
}

/// The candidate closest to `name`, if it is within `max` edits.
pub fn closest<'a>(
  name: &str,
  candidates: impl IntoIterator<Item = &'a str>,
  max: usize,
) -> Option<&'a str> {
  candidates
    .into_iter()
    .map(|c| (distance(name, c), c))
    .filter(|(d, _)| *d <= max)
    .min_by_key(|(d, _)| *d)
    .map(|(_, c)| c)
}

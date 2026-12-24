//! The `.tym/` folder: what the last accepted build was made of.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use crate::outcome::{Fail, Outcome, Problem, Res};
use crate::spec::Spec;

pub const DIR: &str = ".tym";
pub const LOCK: &str = "lock.tsv";
pub const FILES: &str = "files.tsv";
pub const EXAMPLES_LOCK: &str = "examples.lock";
pub const RUN: &str = "run.tsv";
/// Version of the format of the files of `.tym/` written by this binary.
pub const VERSION: u32 = 1;

/// `lock.tsv`: the fingerprint of every section of the last accepted build.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lock {
  pub sections: BTreeMap<String, String>,
}

/// `files.tsv`: the files of every section.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Files {
  pub rows: BTreeSet<(String, String)>,
}

/// `examples.lock`: for every section with examples, the fingerprint of the
/// text of its examples and of the file of examples read by the agent.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExamplesLock {
  pub sections: BTreeMap<String, (String, String)>,
}

/// `run.tsv`: the command of every section under `[run]`, given by the agent
/// and run by `tym run`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Commands {
  pub rows: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Change {
  Added,
  Changed,
  Removed,
  /// Unchanged, but it cites sections that were added or changed.
  Citing(Vec<String>),
}

impl Change {
  /// The order of the lists: what the author did (added, changed, removed),
  /// then what follows from it (citing).
  pub fn rank(&self) -> u8 {
    match self {
      Change::Added => 0,
      Change::Changed => 1,
      Change::Removed => 2,
      Change::Citing(_) => 3,
    }
  }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SectionChange {
  pub path: String,
  pub change: Change,
}

/// Sections to build: added, changed, removed and citing (one level), in
/// this order, each group sorted by path.
pub fn changes(spec: &Spec, lock: &Lock) -> Vec<SectionChange> {
  let mut out = Vec::new();
  let mut touched: BTreeSet<&str> = BTreeSet::new();
  for section in &spec.sections {
    let change = match lock.sections.get(&section.path) {
      None => Some(Change::Added),
      Some(old) if !section.matches(old) => Some(Change::Changed),
      Some(_) => None,
    };
    if let Some(change) = change {
      touched.insert(&section.path);
      out.push(SectionChange {
        path: section.path.clone(),
        change,
      });
    }
  }
  for section in &spec.sections {
    if touched.contains(section.path.as_str()) {
      continue;
    }
    let mut cites: Vec<String> = section
      .references
      .iter()
      .filter(|r| touched.contains(r.target.as_str()))
      .map(|r| r.target.clone())
      .collect();
    cites.sort();
    cites.dedup();
    if !cites.is_empty() {
      out.push(SectionChange {
        path: section.path.clone(),
        change: Change::Citing(cites),
      });
    }
  }
  for path in lock.sections.keys() {
    if spec.get(path).is_none() {
      out.push(SectionChange {
        path: path.clone(),
        change: Change::Removed,
      });
    }
  }
  out.sort_by(|a, b| {
    (a.change.rank(), &a.path).cmp(&(b.change.rank(), &b.path))
  });
  out
}

/// The lines of a file of `.tym/` after its version line, or `None` when the
/// file does not exist or was written by the trial scripts.
fn read_rows(
  root: &Path,
  name: &str,
  warnings: &mut Vec<Problem>,
) -> Res<Option<Vec<Vec<String>>>> {
  let path = root.join(DIR).join(name);
  let label = format!("{DIR}/{name}");
  let text = match fs::read_to_string(&path) {
    Ok(text) => text,
    Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
    Err(e) => {
      return Err(Fail::system(
        &label,
        format!("cannot read the file: {e}"),
        "check its permissions",
      ));
    }
  };
  let mut lines = text.lines();
  let header = lines.next().unwrap_or("");
  let version = header
    .strip_prefix("# tymaat ")
    .and_then(|rest| rest.split_whitespace().nth(1))
    .and_then(|v| v.parse::<u32>().ok());
  let Some(version) = version else {
    warnings.push(Problem::warning(
      &label,
      "written by the trial scripts or by hand, ignored",
      "the next tym build rebuilds every section",
    ));
    return Ok(None);
  };
  if version > VERSION {
    return Err(Fail::new(
      Outcome::Usage,
      Problem::error(
        &label,
        format!("written by a newer tym (format {version})"),
        "update tym to the version that wrote this project",
      ),
    ));
  }
  Ok(Some(
    lines
      .filter(|l| !l.trim().is_empty())
      .map(|l| l.split('\t').map(str::to_string).collect())
      .collect(),
  ))
}

fn write_rows(root: &Path, name: &str, rows: &[Vec<&str>]) -> Res<()> {
  let dir = root.join(DIR);
  let label = format!("{DIR}/{name}");
  fs::create_dir_all(&dir).map_err(|e| {
    Fail::system(DIR, format!("cannot create the folder: {e}"), "check it")
  })?;
  let kind = name.split('.').next().unwrap_or(name);
  let mut text = format!("# tymaat {kind} {VERSION}\n");
  for row in rows {
    text.push_str(&row.join("\t"));
    text.push('\n');
  }
  fs::write(dir.join(name), text).map_err(|e| {
    Fail::system(&label, format!("cannot write the file: {e}"), "check it")
  })
}

pub fn read_lock(root: &Path, warnings: &mut Vec<Problem>) -> Res<Lock> {
  let mut lock = Lock::default();
  if let Some(rows) = read_rows(root, LOCK, warnings)? {
    for row in rows {
      if let [path, print, ..] = row.as_slice() {
        lock.sections.insert(path.clone(), print.clone());
      }
    }
  }
  Ok(lock)
}

pub fn write_lock(root: &Path, lock: &Lock) -> Res<()> {
  let rows: Vec<Vec<&str>> = lock
    .sections
    .iter()
    .map(|(p, f)| vec![p.as_str(), f.as_str()])
    .collect();
  write_rows(root, LOCK, &rows)
}

/// The fingerprints of every section of the specification.
pub fn lock_of(spec: &Spec) -> Lock {
  Lock {
    sections: spec
      .sections
      .iter()
      .map(|s| (s.path.clone(), s.fingerprint()))
      .collect(),
  }
}

pub fn read_files(root: &Path, warnings: &mut Vec<Problem>) -> Res<Files> {
  let mut files = Files::default();
  if let Some(rows) = read_rows(root, FILES, warnings)? {
    for row in rows {
      if let [section, file, ..] = row.as_slice() {
        files.rows.insert((section.clone(), file.clone()));
      }
    }
  }
  Ok(files)
}

pub fn write_files(root: &Path, files: &Files) -> Res<()> {
  let rows: Vec<Vec<&str>> = files
    .rows
    .iter()
    .map(|(s, f)| vec![s.as_str(), f.as_str()])
    .collect();
  write_rows(root, FILES, &rows)
}

impl Files {
  /// The files of a section.
  pub fn of(&self, section: &str) -> Vec<&str> {
    self
      .rows
      .iter()
      .filter(|(s, _)| s == section)
      .map(|(_, f)| f.as_str())
      .collect()
  }
}

pub fn read_examples_lock(
  root: &Path,
  warnings: &mut Vec<Problem>,
) -> Res<ExamplesLock> {
  let mut lock = ExamplesLock::default();
  if let Some(rows) = read_rows(root, EXAMPLES_LOCK, warnings)? {
    for row in rows {
      if let [path, text, file, ..] = row.as_slice() {
        lock
          .sections
          .insert(path.clone(), (text.clone(), file.clone()));
      }
    }
  }
  Ok(lock)
}

pub fn write_examples_lock(root: &Path, lock: &ExamplesLock) -> Res<()> {
  let rows: Vec<Vec<&str>> = lock
    .sections
    .iter()
    .map(|(p, (t, f))| vec![p.as_str(), t.as_str(), f.as_str()])
    .collect();
  write_rows(root, EXAMPLES_LOCK, &rows)
}

pub fn read_commands(
  root: &Path,
  warnings: &mut Vec<Problem>,
) -> Res<Commands> {
  let mut commands = Commands::default();
  if let Some(rows) = read_rows(root, RUN, warnings)? {
    for row in rows {
      if let [section, command, ..] = row.as_slice() {
        commands.rows.insert(section.clone(), command.clone());
      }
    }
  }
  Ok(commands)
}

/// Writes `run.tsv`, or removes it when there is no command.
pub fn write_commands(root: &Path, commands: &Commands) -> Res<()> {
  if commands.rows.is_empty() {
    let _ = fs::remove_file(root.join(DIR).join(RUN));
    return Ok(());
  }
  let flat: Vec<(String, String)> = commands
    .rows
    .iter()
    .map(|(s, c)| (s.clone(), c.replace(['\t', '\n'], " ")))
    .collect();
  let rows: Vec<Vec<&str>> = flat
    .iter()
    .map(|(s, c)| vec![s.as_str(), c.as_str()])
    .collect();
  write_rows(root, RUN, &rows)
}

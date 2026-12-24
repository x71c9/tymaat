//! `tym show`: prints again the report of a build, saved by `tym build` in
//! `.tym/builds/<stamp>.json` inside the build commit.
//!
//! Without arguments, in a terminal, the builds are listed and one is chosen
//! with the arrows; `-1` (or `--latest`) is the latest build, `-2` the one
//! before, and a stamp names a build. Builds without a saved report, made
//! before `tym show` existed, are not listed.

use std::collections::BTreeMap;
use std::io::IsTerminal;
use std::path::Path;

use crate::choose;
use crate::commands::build::{self, BuildReport};
use crate::gitops;
use crate::outcome::{Fail, Outcome, Res};
use crate::report::{self, CHANGED, ERROR, GOOD, HEADING, LABEL, NOTE};

/// A build with a saved report.
struct Saved {
  stamp: String,
  commit: String,
  /// `accepted` (in the history of the current branch) or `kept` (on its
  /// own branch).
  state: &'static str,
  /// Time of the build commit, in seconds since the epoch.
  time: i64,
  report: BuildReport,
}

pub(crate) fn stamp_of(subject: &str) -> Option<String> {
  let rest = subject.strip_prefix("tym build ")?;
  let stamp = rest.split(':').next()?.trim();
  (!stamp.is_empty()).then(|| stamp.to_string())
}

fn load(root: &Path, commit: &str, stamp: &str) -> Option<BuildReport> {
  let object = format!("{commit}:{}", build::report_file(stamp));
  let text = gitops::git(root, &["show", &object]).ok()?;
  serde_json::from_str(&text).ok()
}

/// The builds with a saved report, the most recent first.
fn builds(root: &Path) -> Res<Vec<Saved>> {
  // tips of the kept builds
  let mut kept: BTreeMap<String, String> = BTreeMap::new();
  for branch in gitops::build_branches(root)? {
    let commit = gitops::git(root, &["rev-parse", &branch])?;
    kept.insert(commit, branch);
  }
  let mut found: Vec<Saved> = Vec::new();
  let mut add = |commit: &str, subject: &str| {
    let Some(stamp) = stamp_of(subject) else {
      return;
    };
    if found.iter().any(|s| s.stamp == stamp) {
      return;
    }
    if let Some(report) = load(root, commit, &stamp) {
      let state = if kept.contains_key(commit) {
        "kept"
      } else {
        "accepted"
      };
      let time = gitops::git(root, &["log", "-1", "--format=%ct", commit])
        .ok()
        .and_then(|t| t.parse().ok())
        .unwrap_or(0);
      found.push(Saved {
        stamp,
        commit: commit.to_string(),
        state,
        time,
        report,
      });
    }
  };
  if gitops::has_commit(root) {
    let log = gitops::git(root, &["log", "--format=%H%x09%s", "HEAD"])?;
    for line in log.lines() {
      if let Some((commit, subject)) = line.split_once('\t') {
        add(commit, subject);
      }
    }
  }
  for commit in kept.keys() {
    let subject = gitops::git(root, &["log", "-1", "--format=%s", commit])?;
    add(commit, &subject);
  }
  found.sort_by(|a, b| b.stamp.cmp(&a.stamp));
  Ok(found)
}

/// One line of the list, in colour: time of the build, how long ago,
/// state, sections, points to specify.
fn row(s: &Saved, now: i64) -> String {
  let ago = format!("({})", choose::ago(s.time, now));
  let state = if s.state == "kept" {
    format!("{CHANGED}{:<8}{CHANGED:#}", s.state)
  } else {
    format!("{GOOD}{:<8}{GOOD:#}", s.state)
  };
  let failed = if s.report.failed.is_empty() {
    String::new()
  } else {
    format!("  {ERROR}checks failed{ERROR:#}")
  };
  format!(
    "{HEADING}{}{HEADING:#}  {NOTE}{ago:<16}{NOTE:#}  {state}  \
     {LABEL}{}{LABEL:#}  {}{failed}",
    s.stamp,
    report::plural(s.report.changes.len(), "section", "sections"),
    report::plural(s.report.reply.to_specify.len(), "to specify", "to specify")
  )
}

/// The build named by `which`: `-1`, `-2`, ... or a stamp, whole or its
/// start.
fn pick(list: &[Saved], which: &str) -> Res<usize> {
  if let Some(n) = which
    .strip_prefix('-')
    .and_then(|n| n.parse::<usize>().ok())
  {
    if (1..=list.len()).contains(&n) {
      return Ok(n - 1);
    }
    return Err(Fail::usage(
      which,
      format!(
        "there is no build {which}: {} with a saved report",
        report::plural(list.len(), "build", "builds")
      ),
      format!(
        "use -1 to -{}, or tym show to choose from the list",
        list.len()
      ),
    ));
  }
  let matching: Vec<usize> = list
    .iter()
    .enumerate()
    .filter(|(_, s)| s.stamp.starts_with(which))
    .map(|(i, _)| i)
    .collect();
  match matching.as_slice() {
    [one] => Ok(*one),
    [] => Err(Fail::usage(
      which,
      format!("no build with a saved report matches {which}"),
      "run tym show to see the list",
    )),
    _ => Err(Fail::usage(
      which,
      format!("{which} matches more builds"),
      "write more of the time of the build, or run tym show to choose",
    )),
  }
}

pub fn run(dir: &Path, which: Option<String>, latest: bool) -> Res<Outcome> {
  let root = gitops::toplevel(dir)?;
  let list = builds(&root)?;
  if list.is_empty() {
    report::line("No build with a saved report yet.");
    report::next("tym build", "every build saves its report for tym show");
    return Ok(Outcome::Ok);
  }
  let now = choose::now();
  let index = if latest {
    0
  } else if let Some(which) = which {
    pick(&list, &which)?
  } else if std::io::stdin().is_terminal() && std::io::stderr().is_terminal() {
    let rows: Vec<String> = list.iter().map(|s| row(s, now)).collect();
    let chosen = choose::select(
      "Build (arrows, Enter; Esc to quit)",
      &rows,
      0,
      "use tym show -1 for the latest build, or tym show <time>",
    )?;
    match chosen {
      Some(i) => i,
      None => return Ok(Outcome::Ok),
    }
  } else {
    report::heading("Builds");
    let digits = list.len().to_string().len();
    for (i, s) in list.iter().enumerate() {
      report::line(&format!(
        "  {NOTE}-{:<digits$}{NOTE:#}  {}",
        i + 1,
        row(s, now)
      ));
    }
    report::next(
      "tym show -1",
      "the report of the latest build; -2 the one before, or the time of a \
       build",
    );
    return Ok(Outcome::Ok);
  };
  let s = &list[index];
  let short: String = s.commit.chars().take(7).collect();
  report::line(&format!(
    "{HEADING}Build {}{HEADING:#}  {}  {NOTE}commit {short}{NOTE:#}",
    s.stamp, s.state
  ));
  report::line(&format!("scope: {}", s.report.scope));
  build::print_report(&s.report, true);
  Ok(Outcome::Ok)
}

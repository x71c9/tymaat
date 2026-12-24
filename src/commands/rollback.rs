//! `tym rollback`: brings the specification, the code and `.tym/` back to
//! the state right after an accepted build, with a new commit. Building
//! again from the old specification would not give the same code: the agent
//! is not deterministic.
//!
//! The builds are the accepted ones in the history of the current branch:
//! a `tym build` commit, or the merge commit that accepted it. `-1` is the
//! latest build, `-2` the one before, and a time names a build. The commits
//! after the chosen build are undone, not removed: they stay in the history.

use std::io::IsTerminal;
use std::path::Path;

use crate::choose;
use crate::commands::{merge, show};
use crate::gitops;
use crate::outcome::{Fail, Outcome, Res};
use crate::report::{self, CHANGED, GOOD, HEADING, LABEL, NOTE};

/// How to choose without a terminal.
const WITHOUT_TERMINAL: &str =
  "use tym rollback -2 --yes, or tym rollback <time> --yes";

/// An accepted build, as a state of the project to go back to.
struct Target {
  stamp: String,
  /// The commit whose files are the state after the build: the build
  /// commit, or the merge commit that accepted it.
  commit: String,
  /// Sections named in the subject of the build commit.
  sections: String,
  /// Subjects of the commits of the author before the build, since the
  /// build before it, the most recent first: why the build was made.
  messages: Vec<String>,
  /// Time of the commit, in seconds since the epoch.
  time: i64,
  /// The files of the project are already those of this build.
  current: bool,
}

fn sections_of(subject: &str) -> String {
  subject
    .split_once(':')
    .map(|(_, rest)| rest.trim().to_string())
    .unwrap_or_default()
}

/// The accepted builds of the current branch, the most recent first.
fn targets(root: &Path) -> Res<Vec<Target>> {
  if !gitops::has_commit(root) {
    return Ok(Vec::new());
  }
  let head_tree = gitops::git(root, &["rev-parse", "HEAD^{tree}"])?;
  let log = gitops::git(
    root,
    &[
      "log",
      "--first-parent",
      "--format=%H%x09%P%x09%ct%x09%s",
      "HEAD",
    ],
  )?;
  let mut found: Vec<Target> = Vec::new();
  for line in log.lines() {
    let mut fields = line.splitn(4, '\t');
    let (Some(commit), Some(parents), Some(time), Some(subject)) =
      (fields.next(), fields.next(), fields.next(), fields.next())
    else {
      continue;
    };
    let mut build = show::stamp_of(subject).map(|s| (s, subject.to_string()));
    // a merge commit that accepted a build: the build is on its second
    // parent
    let parents: Vec<&str> = parents.split(' ').collect();
    if build.is_none()
      && let [first, second] = parents.as_slice()
    {
      let merged = gitops::git(
        root,
        &["log", "--format=%s", &format!("{first}..{second}")],
      )?;
      build = merged
        .lines()
        .find_map(|s| show::stamp_of(s).map(|stamp| (stamp, s.to_string())));
    }
    let Some((stamp, subject)) = build else {
      // a commit of the author: it led to the last build found, which
      // comes after it
      let by_tym = subject.starts_with("tym ");
      if let Some(last) = found.last_mut()
        && !by_tym
      {
        last.messages.push(subject.to_string());
      }
      continue;
    };
    if found.iter().any(|t| t.stamp == stamp) {
      continue;
    }
    let tree =
      gitops::git(root, &["rev-parse", &format!("{commit}^{{tree}}")])?;
    found.push(Target {
      stamp,
      commit: commit.to_string(),
      sections: sections_of(&subject),
      messages: Vec::new(),
      time: time.parse().unwrap_or(0),
      current: tree == head_tree,
    });
  }
  Ok(found)
}

fn short(commit: &str) -> String {
  commit.chars().take(7).collect()
}

/// `text` in at most `width` characters, with `...` when cut.
fn cut(text: &str, width: usize) -> String {
  if text.chars().count() <= width {
    return text.to_string();
  }
  let kept: String = text.chars().take(width - 3).collect();
  format!("{kept}...")
}

/// What a build was about: the latest commit of the author before it, with
/// `(+N)` for the others; the sections when the author made no commit.
fn about(t: &Target) -> (String, String) {
  match t.messages.as_slice() {
    [] => (t.sections.clone(), String::new()),
    [one] => (one.clone(), String::new()),
    [latest, rest @ ..] => (latest.clone(), format!(" (+{})", rest.len())),
  }
}

/// One line of the list, in colour: time of the build, how long ago, what
/// it was about, and whether it is the current state. The commit is shown
/// once the build is chosen.
fn row(t: &Target, now: i64) -> String {
  let ago = format!("({})", choose::ago(t.time, now));
  let current = if t.current { "  (current)" } else { "" };
  let (message, more) = about(t);
  // the number or the marker before the row take 8; time, ago and their
  // spaces 15 + 2 + 16 + 2
  let room = report::width()
    .saturating_sub(8 + 35 + current.len() + more.len())
    .max(10);
  format!(
    "{HEADING}{}{HEADING:#}  {NOTE}{ago:<16}{NOTE:#}  {LABEL}{}{LABEL:#}\
     {NOTE}{more}{NOTE:#}{GOOD}{current}{GOOD:#}",
    t.stamp,
    cut(&message, room)
  )
}

/// The build named by `which`: `-1`, `-2`, ... or a time, whole or its
/// start.
fn pick(list: &[Target], which: &str) -> Res<usize> {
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
        "there is no build {which}: {} accepted on this branch",
        report::plural(list.len(), "build", "builds")
      ),
      format!(
        "use -1 to -{}, or tym rollback to choose from the list",
        list.len()
      ),
    ));
  }
  let matching: Vec<usize> = list
    .iter()
    .enumerate()
    .filter(|(_, t)| t.stamp.starts_with(which))
    .map(|(i, _)| i)
    .collect();
  match matching.as_slice() {
    [one] => Ok(*one),
    [] => Err(Fail::usage(
      which,
      format!("no accepted build on this branch matches {which}"),
      "run tym rollback to see the list",
    )),
    _ => Err(Fail::usage(
      which,
      format!("{which} matches more builds"),
      "write more of the time of the build, or run tym rollback to choose",
    )),
  }
}

fn interactive() -> bool {
  std::io::stdin().is_terminal() && std::io::stderr().is_terminal()
}

pub fn run(dir: &Path, which: Option<String>, yes: bool) -> Res<Outcome> {
  let root = gitops::toplevel(dir)?;
  merge::require_clean(&root)?;
  let branch = gitops::current_branch(&root)?;
  if gitops::is_build_branch(&branch) {
    return Err(Fail::usage(
      &branch,
      "this is the branch of a kept build",
      "close it with tym merge or tym discard, then roll back on the branch \
       the builds were accepted into",
    ));
  }
  let list = targets(&root)?;
  if list.is_empty() {
    report::line("No accepted build on this branch: nothing to roll back to.");
    return Ok(Outcome::Ok);
  }
  let now = choose::now();
  let index = if let Some(which) = which {
    pick(&list, &which)?
  } else if interactive() {
    let rows: Vec<String> = list.iter().map(|t| row(t, now)).collect();
    let chosen = choose::select(
      "Roll back to (arrows, Enter; Esc to quit)",
      &rows,
      list.iter().position(|t| !t.current).unwrap_or(0),
      WITHOUT_TERMINAL,
    )?;
    match chosen {
      Some(i) => i,
      None => return Ok(Outcome::Discarded),
    }
  } else {
    report::heading("Builds");
    let digits = list.len().to_string().len();
    for (i, t) in list.iter().enumerate() {
      report::line(&format!(
        "  {NOTE}-{:<digits$}{NOTE:#}  {}",
        i + 1,
        row(t, now)
      ));
    }
    report::next(
      "tym rollback -2 --yes",
      "back to the build before the latest; -1 the latest, or the time of a \
       build",
    );
    return Ok(Outcome::Ok);
  };
  let target = &list[index];
  if target.current {
    report::line(&format!(
      "The project is already as after build {}: nothing to roll back.",
      target.stamp
    ));
    return Ok(Outcome::Ok);
  }
  let undone = gitops::git(
    &root,
    &[
      "log",
      "--first-parent",
      "--format=%h %s",
      &format!("{}..HEAD", target.commit),
    ],
  )?;
  report::line(&format!(
    "{HEADING}Roll back to build {}{HEADING:#}  {NOTE}({}){NOTE:#}  \
     {CHANGED}{}{CHANGED:#}",
    target.stamp,
    choose::ago(target.time, now),
    short(&target.commit)
  ));
  report::line("Specification, code and .tym/ go back to that build.");
  report::heading("Undone, but kept in the history");
  for line in undone.lines() {
    let (commit, subject) = line.split_once(' ').unwrap_or((line, ""));
    report::line(&format!(
      "  {CHANGED}{commit}{CHANGED:#} {}",
      cut(subject, 68)
    ));
  }
  if !yes {
    if !interactive() {
      return Err(Fail::usage(
        "tym rollback",
        "no terminal to confirm the rollback",
        format!("add --yes: tym rollback {} --yes", target.stamp),
      ));
    }
    let confirmed = choose::confirm("Roll back?", WITHOUT_TERMINAL)?;
    if confirmed != Some(true) {
      report::line("Nothing changed.");
      return Ok(Outcome::Discarded);
    }
  }
  // the index and the files become those of the build; files that the build
  // did not have are removed, ignored files stay
  gitops::git(&root, &["read-tree", "-u", "--reset", &target.commit])?;
  let message = format!(
    "tym rollback: back to tym build {} ({})",
    target.stamp,
    short(&target.commit)
  );
  if let Err(e) = gitops::git(&root, &["commit", "-q", "-m", &message]) {
    let _ = gitops::git(&root, &["read-tree", "-u", "--reset", "HEAD"]);
    return Err(e);
  }
  let head = gitops::short_head(&root)?;
  report::line(&format!(
    "{GOOD}Rolled back to build {} ({head}).{GOOD:#}",
    target.stamp
  ));
  report::problems(&crate::dependencies::install(&root));
  Ok(Outcome::Ok)
}

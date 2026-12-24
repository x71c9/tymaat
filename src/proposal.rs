//! The proposals of `tym propose`: the blocks of the difference between the
//! `.ty` files the agent changed in its worktree and the files of the
//! repository, and the decisions of the author on them.
//!
//! Everything here is pure: no AI, no terminal, no git. The difference
//! comes from `git diff -U0`; the texts of the files are given.

use std::collections::BTreeMap;

use crate::spec::{Title, title};

/// At most this many proposals are shown; the others are counted.
pub const MAX_PROPOSALS: usize = 3;
/// A proposal with more added lines than this is dropped.
pub const MAX_LINES: usize = 8;
/// Lines shown above and below a proposal.
pub const CONTEXT: usize = 7;
/// Minutes the agent has to answer.
pub const TIMEOUT_MINUTES: u64 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
  /// Lines added, changed or removed in a file that exists.
  Change,
  NewFile,
  DeletedFile,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Proposal {
  /// File relative to the root of the repository.
  pub file: String,
  pub kind: Kind,
  /// Index (from 0) in the file of the repository of the first removed
  /// line, or of the line before which the new lines go.
  pub old_start: usize,
  /// Index (from 0) of the first new line in the file of the agent.
  pub new_start: usize,
  /// The lines of the block as in the difference: `-` removed, `+` added,
  /// ` ` unchanged between two changes close to each other.
  pub diff: Vec<(char, String)>,
  /// The lines of the block in the repository and in the file of the agent,
  /// unchanged lines included.
  pub old_lines: Vec<String>,
  pub new_lines: Vec<String>,
  /// The line of the repository just above and just below the removed
  /// lines; `None` at the start or at the end of the file. They locate the
  /// proposal again after other changes to the same file.
  pub before: Option<String>,
  pub after: Option<String>,
  /// The section the proposal belongs to.
  pub section: Option<String>,
  /// Why the agent made it, from its `WHY [section]:` line.
  pub why: Option<String>,
}

impl Proposal {
  /// The line (from 1) shown for the proposal in the file of the
  /// repository.
  pub fn line(&self) -> usize {
    self.old_start + 1
  }

  /// The lines the proposal adds.
  pub fn added(&self) -> usize {
    self.diff.iter().filter(|(m, _)| *m == '+').count()
  }

  /// `add`, `replace`, `delete`, `new file` or `delete file`.
  pub fn operation(&self) -> &'static str {
    match self.kind {
      Kind::NewFile => "new file",
      Kind::DeletedFile => "delete file",
      Kind::Change if !self.diff.iter().any(|(m, _)| *m == '-') => "add",
      Kind::Change if self.added() == 0 => "delete",
      Kind::Change => "replace",
    }
  }
}

/// Reads the output of `git diff -U0`: one proposal for each block.
pub fn parse_diff(diff: &str) -> Vec<Proposal> {
  let mut list = Vec::new();
  let mut file = String::new();
  let mut kind = Kind::Change;
  let mut current: Option<Proposal> = None;
  for line in diff.lines() {
    if line.starts_with("diff --git ") {
      list.extend(current.take());
      file.clear();
      kind = Kind::Change;
    } else if line.starts_with("new file mode") {
      kind = Kind::NewFile;
    } else if line.starts_with("deleted file mode") {
      kind = Kind::DeletedFile;
    } else if let Some(path) = line.strip_prefix("--- a/") {
      if current.is_none() {
        file = path.to_string();
      }
    } else if let Some(path) = line.strip_prefix("+++ b/") {
      if current.is_none() {
        file = path.to_string();
      }
    } else if line.starts_with("--- ") || line.starts_with("+++ ") {
      // /dev/null of a new or deleted file
    } else if let Some(header) = line.strip_prefix("@@ ") {
      list.extend(current.take());
      if let Some((old_start, new_start)) = hunk_starts(header) {
        current = Some(Proposal {
          file: file.clone(),
          kind,
          old_start,
          new_start,
          diff: Vec::new(),
          old_lines: Vec::new(),
          new_lines: Vec::new(),
          before: None,
          after: None,
          section: None,
          why: None,
        });
      }
    } else if let Some(p) = current.as_mut() {
      let (mark, text) = match line.chars().next() {
        Some(m @ ('-' | '+' | ' ')) => (m, line[1..].to_string()),
        _ => continue,
      };
      if mark != '+' {
        p.old_lines.push(text.clone());
      }
      if mark != '-' {
        p.new_lines.push(text.clone());
      }
      p.diff.push((mark, text));
      // "\ No newline at end of file": the final newline is kept on write
    }
  }
  list.extend(current);
  list
}

/// From `-a,b +c,d @@`: the index of the first removed line (or of the
/// insertion point) and of the first new line.
fn hunk_starts(header: &str) -> Option<(usize, usize)> {
  let mut parts = header.split_whitespace();
  let old = parts.next()?.strip_prefix('-')?;
  let new = parts.next()?.strip_prefix('+')?;
  let range = |r: &str| -> Option<(usize, usize)> {
    let (start, count) = match r.split_once(',') {
      Some((s, c)) => (s.parse().ok()?, c.parse().ok()?),
      None => (r.parse().ok()?, 1),
    };
    Some((start, count))
  };
  let (a, b) = range(old)?;
  let (c, d) = range(new)?;
  // with no line, git gives the line after which the change goes
  let old_start = if b == 0 { a } else { a.saturating_sub(1) };
  let new_start = if d == 0 { c } else { c.saturating_sub(1) };
  Some((old_start, new_start))
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Limited {
  pub kept: Vec<Proposal>,
  /// Dropped because they add more than `max_lines` lines.
  pub too_long: Vec<Proposal>,
  /// Valid proposals beyond `max_count`, not shown.
  pub not_shown: usize,
}

/// Drops the proposals that add more than `max_lines` lines, then keeps
/// the first `max_count`, in the order of the files and of the lines.
pub fn apply_limits(
  list: Vec<Proposal>,
  max_count: usize,
  max_lines: usize,
) -> Limited {
  let (valid, too_long): (Vec<_>, Vec<_>) =
    list.into_iter().partition(|p| p.added() <= max_lines);
  let not_shown = valid.len().saturating_sub(max_count);
  let kept = valid.into_iter().take(max_count).collect();
  Limited {
    kept,
    too_long,
    not_shown,
  }
}

/// Fills `before`, `after`, `section` and `why` of each proposal. `base`
/// has the files of the repository, `new` the files of the agent; a file
/// missing from a map does not exist on that side. `why` has the
/// `WHY [section]:` lines of the reply.
pub fn attach(
  list: &mut [Proposal],
  base: &BTreeMap<String, String>,
  new: &BTreeMap<String, String>,
  why: &[(String, String)],
) {
  for p in list.iter_mut() {
    let old = base.get(&p.file).map(|t| lines(t).0).unwrap_or_default();
    p.before = p.old_start.checked_sub(1).and_then(|i| old.get(i).cloned());
    p.after = old.get(p.old_start + p.old_lines.len()).cloned();
    let agent = new.get(&p.file).map(|t| lines(t).0).unwrap_or_default();
    let changed = |mark: char| -> Vec<String> {
      p.diff
        .iter()
        .filter(|(m, _)| *m == mark)
        .map(|(_, t)| t.clone())
        .collect()
    };
    p.section = first_title(&changed('+'))
      .or_else(|| first_title(&changed('-')))
      .or_else(|| {
        let at = if p.new_lines.is_empty() {
          p.new_start.saturating_sub(1)
        } else {
          p.new_start
        };
        section_at(&agent, at)
      });
    p.why = p.section.as_ref().and_then(|s| {
      why
        .iter()
        .find(|(section, _)| section.trim_matches(['[', ']']) == s)
        .map(|(_, text)| text.clone())
    });
  }
}

fn first_title(list: &[String]) -> Option<String> {
  list.iter().find_map(|l| match title(l.trim_end()) {
    Title::Valid(path) => Some(path),
    _ => None,
  })
}

/// The section that contains line `at` (from 0): the nearest title at or
/// above it.
pub fn section_at(lines: &[String], at: usize) -> Option<String> {
  if lines.is_empty() {
    return None;
  }
  let at = at.min(lines.len() - 1);
  lines[..=at]
    .iter()
    .rev()
    .find_map(|l| match title(l.trim_end()) {
      Title::Valid(path) => Some(path),
      _ => None,
    })
}

/// The lines of a text, and whether it ends with a newline.
pub fn lines(text: &str) -> (Vec<String>, bool) {
  (
    text.lines().map(str::to_string).collect(),
    text.is_empty() || text.ends_with('\n'),
  )
}

fn join(list: &[String], newline: bool) -> String {
  let mut text = list.join("\n");
  if newline && !list.is_empty() {
    text.push('\n');
  }
  text
}

/// Where the removed lines of `p` are in `text`, framed by the lines above
/// and below that were around them in the repository: `Some(index)` only
/// when they are found exactly once.
pub fn locate(p: &Proposal, text: &[String]) -> Option<usize> {
  let size = p.old_lines.len();
  if size > text.len() {
    return None;
  }
  let fits = |pos: usize| {
    text[pos..pos + size] == p.old_lines[..]
      && match &p.before {
        Some(b) => pos > 0 && &text[pos - 1] == b,
        None => pos == 0,
      }
      && match &p.after {
        Some(a) => text.get(pos + size) == Some(a),
        None => pos + size == text.len(),
      }
  };
  let mut found = (0..=text.len() - size).filter(|&pos| fits(pos));
  let first = found.next()?;
  match found.next() {
    Some(_) => None,
    None => Some(first),
  }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Decision {
  Accept,
  Reject,
  /// The whole text of the file after the author edited it.
  Edit(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
  Pending,
  Accepted,
  Rejected,
  Edited,
  /// Accepted, or still to decide, but its lines are no longer where they
  /// were: an edit changed them.
  Conflict,
}

/// A decision that cannot be taken, with the reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused(pub String);

/// The proposals and the decisions of the author, in the order they were
/// taken. The text of each file is the text of the repository with the
/// decisions replayed in that order.
#[derive(Debug, Clone)]
pub struct Session {
  pub proposals: Vec<Proposal>,
  /// The files of the repository; `None` for a file that does not exist.
  base: BTreeMap<String, Option<String>>,
  /// The last decision on each proposal, in the order they were taken.
  events: Vec<(usize, Decision)>,
}

/// The text of a file, `None` when it does not exist.
type Text = Option<(Vec<String>, bool)>;

impl Session {
  /// `base` has the text of every file the proposals touch, or `None` for
  /// the files that do not exist in the repository.
  pub fn new(
    proposals: Vec<Proposal>,
    base: BTreeMap<String, Option<String>>,
  ) -> Self {
    Session {
      proposals,
      base,
      events: Vec::new(),
    }
  }

  /// Takes a decision on proposal `index`, replacing an earlier one.
  /// Undoing an accepted or edited proposal is refused when an edit of the
  /// same file came after it: that edit was made on a text that included
  /// it.
  pub fn decide(
    &mut self,
    index: usize,
    decision: Decision,
  ) -> Result<(), Refused> {
    let file = self.proposals[index].file.clone();
    if let Some(at) = self.events.iter().position(|(i, _)| *i == index) {
      let applied = !matches!(self.events[at].1, Decision::Reject);
      let edited_after = self.events[at + 1..].iter().any(|(i, d)| {
        matches!(d, Decision::Edit(_)) && self.proposals[*i].file == file
      });
      if applied && edited_after && !matches!(decision, Decision::Edit(_)) {
        return Err(Refused(format!(
          "a later edit of {file} was made with this proposal in it: \
           change it in that edit instead"
        )));
      }
      self.events.remove(at);
    }
    if decision == Decision::Accept && self.state(index) == State::Conflict {
      return Err(Refused(
        "its lines are no longer where they were: reject it, or edit it"
          .to_string(),
      ));
    }
    self.events.push((index, decision));
    Ok(())
  }

  /// The state of proposal `index`.
  pub fn state(&self, index: usize) -> State {
    let decision = self
      .events
      .iter()
      .find(|(i, _)| *i == index)
      .map(|(_, d)| d);
    match decision {
      Some(Decision::Reject) => State::Rejected,
      Some(Decision::Edit(_)) => State::Edited,
      Some(Decision::Accept) => {
        if self.replay(&self.proposals[index].file, Some(index)).1 {
          State::Accepted
        } else {
          State::Conflict
        }
      }
      None => {
        let p = &self.proposals[index];
        if fits(p, &self.current(&p.file)) {
          State::Pending
        } else {
          State::Conflict
        }
      }
    }
  }

  /// The text of `file` in the repository, `None` when it does not exist.
  pub fn base(&self, file: &str) -> Option<String> {
    self.base.get(file).cloned().flatten()
  }

  /// The current text of `file`: the repository with the decisions taken
  /// so far. `None` when the file does not exist.
  pub fn text(&self, file: &str) -> Option<String> {
    self.current(file).map(|(l, n)| join(&l, n))
  }

  /// The current text of the file of proposal `index` with the proposal
  /// applied: what the editor opens. `None` when it does not fit.
  pub fn with(&self, index: usize) -> Option<String> {
    let p = &self.proposals[index];
    apply(p, self.current(&p.file))
      .map(|t| t.map(|(l, n)| join(&l, n)).unwrap_or_default())
  }

  /// Where proposal `index` is in the current text of its file, as an
  /// index from 0; for a new file 0.
  pub fn position(&self, index: usize) -> Option<usize> {
    let p = &self.proposals[index];
    match self.current(&p.file) {
      None => Some(0),
      Some((text, _)) => locate(p, &text),
    }
  }

  /// The files to write: the text for each file that differs from the
  /// repository, `None` for a file to remove.
  pub fn finals(&self) -> BTreeMap<String, Option<String>> {
    let mut out = BTreeMap::new();
    for file in self.base.keys() {
      let now = self.text(file);
      if now != *self.base.get(file).unwrap_or(&None) {
        out.insert(file.clone(), now);
      }
    }
    out
  }

  fn current(&self, file: &str) -> Text {
    self.replay(file, None).0
  }

  /// Replays the decisions on `file`. The flag tells whether proposal
  /// `check` applied cleanly, when it was accepted.
  fn replay(&self, file: &str, check: Option<usize>) -> (Text, bool) {
    let mut text: Text =
      self.base.get(file).cloned().flatten().map(|t| lines(&t));
    let mut ok = true;
    for (i, decision) in &self.events {
      let p = &self.proposals[*i];
      if p.file != file {
        continue;
      }
      match decision {
        Decision::Reject => {}
        Decision::Edit(edited) => text = Some(lines(edited)),
        Decision::Accept => match apply(p, text.clone()) {
          Some(next) => text = next,
          None => {
            if check == Some(*i) {
              ok = false;
            }
          }
        },
      }
    }
    (text, ok)
  }
}

fn fits(p: &Proposal, text: &Text) -> bool {
  match (p.kind, text) {
    (Kind::NewFile, None) => true,
    (Kind::NewFile, Some(_)) => false,
    (_, None) => false,
    (_, Some((lines, _))) => locate(p, lines).is_some(),
  }
}

/// The text with `p` applied, `None` when `p` does not fit. The inner
/// `None` is a file removed.
fn apply(p: &Proposal, text: Text) -> Option<Text> {
  match (p.kind, text) {
    (Kind::NewFile, None) => Some(Some((p.new_lines.clone(), true))),
    (Kind::NewFile, Some(_)) | (_, None) => None,
    (Kind::DeletedFile, Some((lines, _))) => {
      (lines == p.old_lines).then_some(None)
    }
    (Kind::Change, Some((mut lines, newline))) => {
      let pos = locate(p, &lines)?;
      lines.splice(pos..pos + p.old_lines.len(), p.new_lines.iter().cloned());
      Some(Some((lines, newline)))
    }
  }
}

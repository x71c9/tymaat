//! The review of the proposals of `tym propose` in the terminal: one
//! proposal at a time, with the lines around it, accepted, rejected or
//! edited in the editor of the author.
//!
//! Three parts: the state (`Review::on_key`), which touches neither the
//! terminal nor the files; the drawing (`render`), a string; the loop
//! (`run`), which reads the keys and opens the editor.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anstyle::Style;
use console::Term;

use crate::commands::propose::Notes;
use crate::outcome::{Fail, Res};
use crate::proposal::{CONTEXT, Decision, Kind, Session, State, lines};
use crate::report::{self, ADDED, CHANGED, HEADING, LABEL, NOTE, REMOVED};

/// A key, as the review understands it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
  Accept,
  Reject,
  Edit,
  Next,
  Previous,
  Summary,
  Help,
  Write,
  Enter,
  Quit,
  Other,
}

impl Key {
  pub fn from_console(key: console::Key) -> Key {
    use console::Key as K;
    match key {
      K::Enter => Key::Enter,
      K::ArrowRight => Key::Next,
      K::ArrowLeft | K::Backspace => Key::Previous,
      K::CtrlC | K::Escape => Key::Quit,
      K::Char(c) => match c {
        'a' => Key::Accept,
        'r' => Key::Reject,
        'e' => Key::Edit,
        'l' => Key::Next,
        'h' => Key::Previous,
        'q' => Key::Summary,
        '?' => Key::Help,
        'w' => Key::Write,
        '\x03' => Key::Quit,
        _ => Key::Other,
      },
      _ => Key::Other,
    }
  }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
  Proposal(usize),
  Summary,
  Help(usize),
}

/// What the loop must do after a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
  Redraw,
  /// Open the editor on proposal `index`.
  Edit(usize),
  Write,
  Quit,
}

/// How the review ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
  Write,
  Quit,
}

#[derive(Debug, Clone)]
pub struct Review {
  pub screen: Screen,
  /// A line shown once under the header: a refused decision, an error.
  pub message: Option<String>,
}

impl Default for Review {
  fn default() -> Self {
    Review {
      screen: Screen::Proposal(0),
      message: None,
    }
  }
}

impl Review {
  pub fn on_key(&mut self, session: &mut Session, key: Key) -> Action {
    let count = session.proposals.len();
    self.message = None;
    match self.screen {
      Screen::Help(back) => self.screen = Screen::Proposal(back),
      Screen::Proposal(i) => match key {
        Key::Accept | Key::Enter => match session.decide(i, Decision::Accept) {
          Ok(()) => self.forward(i, count),
          Err(refused) => self.message = Some(refused.0),
        },
        Key::Reject => match session.decide(i, Decision::Reject) {
          Ok(()) => self.forward(i, count),
          Err(refused) => self.message = Some(refused.0),
        },
        Key::Edit => return Action::Edit(i),
        Key::Next => self.forward(i, count),
        Key::Previous => self.screen = Screen::Proposal(i.saturating_sub(1)),
        Key::Summary => self.screen = Screen::Summary,
        Key::Help => self.screen = Screen::Help(i),
        Key::Quit => return Action::Quit,
        _ => {}
      },
      Screen::Summary => match key {
        Key::Write => {
          if accepted(session) == 0 {
            self.message = Some(
              "nothing accepted: q quits without writing, ← goes back"
                .to_string(),
            );
          } else {
            return Action::Write;
          }
        }
        Key::Previous => self.screen = Screen::Proposal(count - 1),
        Key::Summary | Key::Quit => return Action::Quit,
        _ => {}
      },
    }
    Action::Redraw
  }

  /// After a decision or →: the next proposal, or the summary after the
  /// last one.
  fn forward(&mut self, i: usize, count: usize) {
    self.screen = if i + 1 < count {
      Screen::Proposal(i + 1)
    } else {
      Screen::Summary
    };
  }

  /// After the editor closed: the decision taken with the text saved.
  /// `applied`: the proposal was already in the text opened, accepted or
  /// edited before; an unchanged text then keeps that decision.
  pub fn edited(
    &mut self,
    session: &mut Session,
    index: usize,
    saved: String,
    applied: bool,
  ) {
    let file = session.proposals[index].file.clone();
    let current = session.text(&file).unwrap_or_default();
    let decision = if saved != current {
      Decision::Edit(saved)
    } else if applied {
      self.forward(index, session.proposals.len());
      return;
    } else {
      Decision::Reject
    };
    match session.decide(index, decision) {
      Ok(()) => self.forward(index, session.proposals.len()),
      Err(refused) => self.message = Some(refused.0),
    }
  }
}

fn accepted(session: &Session) -> usize {
  (0..session.proposals.len())
    .filter(|&i| matches!(session.state(i), State::Accepted | State::Edited))
    .count()
}

fn styled(style: Style, text: &str) -> String {
  format!("{style}{text}{style:#}")
}

/// Cuts a line of the specification in pieces of at most `width`
/// characters, keeping its spaces: at the last space of a piece when there
/// is one, inside a word only when the word is longer than the piece.
fn cut(text: &str, width: usize) -> Vec<String> {
  let width = width.max(1);
  let mut rest: Vec<char> = text.chars().collect();
  let mut out = Vec::new();
  while rest.len() > width {
    let at = rest[..=width]
      .iter()
      .rposition(|c| *c == ' ')
      .filter(|&i| i > 0)
      .map_or(width, |i| i + 1);
    out.push(rest[..at].iter().collect::<String>().trim_end().to_string());
    rest.drain(..at);
  }
  out.push(rest.into_iter().collect());
  out
}

/// The file of a proposal, set apart from the rest of the header.
const FILE: Style = anstyle::AnsiColor::Cyan.on_default();
/// The columns before the text of a line: ` + 1234 │ `.
pub const GUTTER: usize = 10;

/// The operation, the file and the section of proposal `i`, without
/// styles: `replace  spec/main.ty:22  [process]`.
fn place(session: &Session, i: usize) -> (String, String, String) {
  let p = &session.proposals[i];
  let section = p
    .section
    .as_ref()
    .map(|s| format!("[{s}]"))
    .unwrap_or_default();
  let at = match p.kind {
    Kind::NewFile | Kind::DeletedFile => p.file.clone(),
    Kind::Change => format!("{}:{}", p.file, p.line()),
  };
  (p.operation().to_string(), at, section)
}

fn state_word(state: State) -> &'static str {
  match state {
    State::Pending => "to decide",
    State::Accepted => "accepted",
    State::Rejected => "rejected",
    State::Edited => "edited",
    State::Conflict => "conflict",
  }
}

fn state_style(state: State) -> Style {
  match state {
    State::Pending => CHANGED,
    State::Accepted | State::Edited => ADDED,
    State::Rejected => NOTE,
    State::Conflict => report::WARNING,
  }
}

/// `── title ──────── right ──`, `width` columns, the line dimmed.
fn rule(title: &str, right: Option<(&str, Style)>, width: usize) -> String {
  let left = if title.is_empty() {
    String::new()
  } else {
    format!("── {title} ")
  };
  let (right_text, right_styled) = match right {
    Some((text, style)) => (format!(" {text} ──"), {
      format!(" {} {}", styled(style, text), styled(NOTE, "──"))
    }),
    None => (String::new(), String::new()),
  };
  let used = left.chars().count() + right_text.chars().count();
  let fill = "─".repeat(width.saturating_sub(used));
  let left_styled = if title.is_empty() {
    String::new()
  } else {
    format!("{} {} ", styled(NOTE, "──"), styled(HEADING, title))
  };
  format!("{left_styled}{}{right_styled}", styled(NOTE, &fill))
}

/// The keys at the bottom: `[a] accept · [r] reject`, the letters brighter.
fn keys(list: &[(&str, &str)]) -> String {
  let letter = anstyle::AnsiColor::BrightBlue.on_default();
  let items: Vec<String> = list
    .iter()
    .map(|(key, what)| {
      format!(
        "{} {}",
        styled(letter, &format!("[{key}]")),
        styled(LABEL, what)
      )
    })
    .collect();
  format!(" {}", items.join(&styled(NOTE, " \u{b7} ")))
}

/// The screen, as a string of at most `width` columns per line.
pub fn render(
  review: &Review,
  session: &Session,
  notes: &Notes,
  width: usize,
) -> String {
  let count = session.proposals.len();
  let mut out: Vec<String> = Vec::new();
  let message = |out: &mut Vec<String>| {
    if let Some(m) = &review.message {
      out.push(styled(report::WARNING, &report::wrap(m, 1, 3, width)));
    }
  };
  match review.screen {
    Screen::Proposal(i) => {
      let p = &session.proposals[i];
      let state = session.state(i);
      out.push(rule(
        &format!("Proposal {} of {count}", i + 1),
        Some((state_word(state), state_style(state))),
        width,
      ));
      let (operation, at, section) = place(session, i);
      out.push(format!(" {operation:<9} {}   {section}", styled(FILE, &at)));
      if let Some(why) = &p.why {
        let text = report::wrap(why, 11, 11, width);
        out.push(format!(
          " {}{text}",
          styled(NOTE, &format!("{:<10}", "why"))
        ));
      }
      if state == State::Conflict {
        out.push(styled(
          report::WARNING,
          &report::wrap(
            "conflict: an edit changed the lines of this proposal; reject \
             it, or edit it",
            1,
            3,
            width,
          ),
        ));
      }
      message(&mut out);
      out.push(rule("", None, width));
      out.extend(body(session, i, width));
      out.push(rule("", None, width));
      out.push(keys(&[
        ("a", "accept"),
        ("r", "reject"),
        ("e", "edit"),
        ("←/→", "move"),
        ("q", "finish"),
        ("?", "help"),
      ]));
    }
    Screen::Summary => {
      let states: Vec<State> = (0..count).map(|i| session.state(i)).collect();
      let n = |s: State| states.iter().filter(|x| **x == s).count();
      let mut title = format!(
        "Summary: accepted {}, edited {}, rejected {}",
        n(State::Accepted),
        n(State::Edited),
        n(State::Rejected)
      );
      let pending = n(State::Pending) + n(State::Conflict);
      if pending > 0 {
        title.push_str(&format!(", not decided {pending}"));
      }
      out.push(rule(&title, None, width));
      for (i, state) in states.iter().enumerate() {
        let (operation, at, section) = place(session, i);
        out.push(format!(
          " {}  {operation:<9} {}   {section}",
          styled(state_style(*state), &format!("{:<9}", state_word(*state))),
          styled(FILE, &at)
        ));
      }
      if pending > 0 {
        out.push(styled(
          NOTE,
          &report::wrap(
            "the proposals not decided are not written",
            1,
            1,
            width,
          ),
        ));
      }
      let lines = notes.lines();
      if !lines.is_empty() {
        out.push(rule("", None, width));
        for line in lines {
          out.push(format!(" {}", report::wrap(&line, 1, 3, width)));
        }
      }
      message(&mut out);
      out.push(rule("", None, width));
      let written = format!(
        "write {}",
        report::plural(accepted(session), "proposal", "proposals")
      );
      out.push(keys(&[
        ("w", &written),
        ("←", "back"),
        ("q", "quit without writing"),
      ]));
    }
    Screen::Help(_) => {
      out.push(rule("Keys", None, width));
      for (key, what) in [
        ("a, Enter", "accept the proposal and go to the next one"),
        ("r", "reject it and go to the next one"),
        (
          "e",
          "edit it in the editor, at its line, with the proposal in",
        ),
        ("→, l", "next proposal, without deciding"),
        ("←, h", "previous proposal"),
        ("q", "finish: write the accepted proposals, or quit"),
        ("ctrl-c", "quit at once, without writing"),
      ] {
        out.push(report::wrap(&format!(" {key:<9} {what}"), 0, 11, width));
      }
      out.push(rule("", None, width));
      out.push(styled(LABEL, " any key goes back"));
    }
  }
  out.join("\n")
}

/// The lines of a proposal: the lines around it in the repository, dimmed,
/// and its own lines with `-` and `+`, after a column of numbers.
fn body(session: &Session, i: usize, width: usize) -> Vec<String> {
  let p = &session.proposals[i];
  let base = session
    .base(&p.file)
    .map(|t| lines(&t).0)
    .unwrap_or_default();
  let room = width.saturating_sub(GUTTER);
  let mut out = Vec::new();
  let push = |out: &mut Vec<String>,
              style: Option<Style>,
              mark: char,
              number: usize,
              text: &str| {
    for (k, piece) in cut(text, room).into_iter().enumerate() {
      // the mark in its colour, the number dimmed; the text of the new lines
      // in the normal colour of the terminal, every other text dimmed
      let gutter = if k == 0 {
        format!(
          " {}{}",
          styled(style.unwrap_or(NOTE), &mark.to_string()),
          styled(NOTE, &format!(" {number:>4} │ "))
        )
      } else {
        styled(NOTE, &format!("{:>7} │ ", ""))
      };
      let text = if mark == '+' {
        piece
      } else {
        styled(NOTE, &piece)
      };
      out.push(format!("{gutter}{text}"));
    }
  };
  match p.kind {
    Kind::NewFile => out.push(styled(NOTE, " (a new file)")),
    Kind::DeletedFile => out.push(styled(NOTE, " (the whole file goes)")),
    Kind::Change => {}
  }
  let from = p.old_start.saturating_sub(CONTEXT);
  if p.kind == Kind::Change {
    for (k, line) in base[from..p.old_start.min(base.len())].iter().enumerate()
    {
      push(&mut out, Some(NOTE), ' ', from + k + 1, line);
    }
  }
  let mut old_number = p.old_start + 1;
  let mut new_number = p.new_start + 1;
  for (mark, text) in &p.diff {
    match mark {
      '-' => {
        push(&mut out, Some(REMOVED), '-', old_number, text);
        old_number += 1;
      }
      '+' => {
        push(&mut out, Some(ADDED), '+', new_number, text);
        new_number += 1;
      }
      _ => {
        push(&mut out, None, ' ', old_number, text);
        old_number += 1;
        new_number += 1;
      }
    }
  }
  if p.kind == Kind::Change {
    let after = p.old_start + p.old_lines.len();
    let removed = p.diff.iter().filter(|(m, _)| *m == '-').count();
    let to = (after + CONTEXT).min(base.len());
    for (k, line) in base.get(after..to).unwrap_or_default().iter().enumerate()
    {
      let number = (after + k + 1 + p.added()).saturating_sub(removed);
      push(&mut out, Some(NOTE), ' ', number, line);
    }
  }
  out
}

/// The editor of the author: `$VISUAL`, then `$EDITOR`, then `vi`.
fn editor_command() -> Vec<String> {
  let text = ["VISUAL", "EDITOR"]
    .iter()
    .filter_map(|v| std::env::var(v).ok())
    .find(|v| !v.trim().is_empty())
    .unwrap_or_else(|| "vi".to_string());
  text.split_whitespace().map(str::to_string).collect()
}

/// The name of the editor, for the messages.
pub fn editor_name() -> String {
  editor_command()
    .first()
    .and_then(|c| Path::new(c).file_name())
    .map(|n| n.to_string_lossy().to_string())
    .unwrap_or_else(|| "vi".to_string())
}

/// Opens `file` in the editor, at `line` when given (`+N`), and waits for
/// it to close. Returns whether it ended well.
pub fn open_editor(file: &Path, line: Option<usize>) -> Res<bool> {
  let command = editor_command();
  let Some((program, args)) = command.split_first() else {
    return Ok(false);
  };
  let mut run = Command::new(program);
  run.args(args);
  if let Some(n) = line {
    run.arg(format!("+{n}"));
  }
  let status = run.arg(file).status().map_err(|e| {
    Fail::system(
      program,
      format!("cannot start the editor: {e}"),
      "set $EDITOR (or $VISUAL) to an editor on the PATH, for example \
       EDITOR=nvim",
    )
  })?;
  Ok(status.success())
}

/// The review: draws, reads the keys and opens the editor until the author
/// writes or quits.
/// The width of the review: the lines of the specification, `spec_width`
/// columns as `tym format` leaves them, plus the columns of the mark and
/// the number, so that they do not wrap; less when the terminal is narrower.
pub fn width(spec_width: usize) -> usize {
  let columns = usize::from(Term::stdout().size().1);
  columns.min(spec_width + GUTTER).max(40)
}

pub fn run(
  session: &mut Session,
  notes: &Notes,
  edit_dir: &Path,
  width: usize,
) -> Res<Outcome> {
  let term = Term::stdout();
  let mut review = Review::default();
  loop {
    let _ = term.clear_screen();
    // not outln!, which fits the lines in 80 columns: the review is as
    // wide as the specification plus the gutter
    anstream::println!("{}", render(&review, session, notes, width));
    let key = match term.read_key_raw() {
      Ok(key) => Key::from_console(key),
      Err(_) => Key::Quit,
    };
    match review.on_key(session, key) {
      Action::Redraw => {}
      Action::Quit => return Ok(Outcome::Quit),
      Action::Write => {
        let _ = term.clear_screen();
        return Ok(Outcome::Write);
      }
      Action::Edit(i) => edit(&mut review, session, i, edit_dir)?,
    }
  }
}

/// Opens the editor on the current text of the file of proposal `i` with
/// the proposal applied, and takes the decision from the text saved.
fn edit(
  review: &mut Review,
  session: &mut Session,
  i: usize,
  edit_dir: &Path,
) -> Res<()> {
  let p = session.proposals[i].clone();
  // an accepted or edited proposal is already in the current text: it is
  // opened as it is, not applied a second time
  let applied = matches!(session.state(i), State::Accepted | State::Edited);
  let (text, line) = match session.with(i).filter(|_| !applied) {
    Some(text) => (text, session.position(i).map_or(p.line(), |at| at + 1)),
    // already applied, or a conflict: the current text, at the line of the
    // repository
    None => (session.text(&p.file).unwrap_or_default(), p.line()),
  };
  let path: PathBuf = edit_dir.join(&p.file);
  let fail = |e: std::io::Error| {
    Fail::system(
      path.display().to_string(),
      format!("cannot write the file to edit: {e}"),
      "check the permissions of the .git folder",
    )
  };
  if let Some(parent) = path.parent() {
    fs::create_dir_all(parent).map_err(fail)?;
  }
  fs::write(&path, &text).map_err(fail)?;
  if !open_editor(&path, Some(line))? {
    review.message = Some(format!(
      "{} ended with an error: nothing changed",
      editor_name()
    ));
    return Ok(());
  }
  let saved = fs::read_to_string(&path).map_err(fail)?;
  review.edited(session, i, saved, applied);
  Ok(())
}

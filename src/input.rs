//! The text box of `tym propose` with no text and no file: the problem is
//! written in the terminal, as in Claude Code. Enter shows what tym does
//! with the text and a second Enter sends it; `\` then Enter, Alt+Enter,
//! Shift+Enter, Ctrl+Enter or Ctrl+J go to a new line; Ctrl+V pastes an
//! image of the clipboard and a dropped image file becomes an image;
//! Ctrl+G opens the editor on the text; Esc stops.
//!
//! Three parts, as in `review`: the state (`Draft::handle`), which touches
//! neither the terminal nor the files; the drawing (`render`); the loop
//! (`run`), which reads the keys, the clipboard and opens the editor.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crossterm::event::{
  self, DisableBracketedPaste, EnableBracketedPaste, Event as Term, KeyCode,
  KeyEventKind, KeyModifiers, KeyboardEnhancementFlags,
  PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::terminal;

use crate::clipboard::{self, Clip};
use crate::outcome::{Fail, Res};
use crate::report::{HEADING, LABEL, NOTE, WARNING};
use crate::review;

const IMAGES: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];
const HEADER: &str =
  "Describe the problem: a task, a bug, an error, logs, a request of a client.";

/// An image of the text: from the clipboard or a dropped file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
  /// The `N` of `[Image #N]`; never used twice in a text.
  pub number: usize,
  pub path: PathBuf,
  /// `clipboard`, or the name of the file.
  pub origin: String,
  pub bytes: u64,
}

impl Image {
  pub fn placeholder(&self) -> String {
    format!("[Image #{}]", self.number)
  }
}

/// A key, as the text box understands it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
  Char(char),
  Enter,
  NewLine,
  Backspace,
  Delete,
  Left,
  Right,
  Up,
  Down,
  Home,
  End,
  KillLine,
  KillWord,
  Paste(String),
  Clipboard,
  Editor,
  Stop,
  EndOfText,
  Other,
}

impl Event {
  pub fn from_terminal(event: Term) -> Event {
    let key = match event {
      Term::Paste(text) => return Event::Paste(text),
      Term::Key(key) if key.kind != KeyEventKind::Release => key,
      _ => return Event::Other,
    };
    let control = key.modifiers.contains(KeyModifiers::CONTROL);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    match key.code {
      KeyCode::Enter if alt || shift || control => Event::NewLine,
      KeyCode::Enter => Event::Enter,
      KeyCode::Char(c) if control => match c {
        'j' => Event::NewLine,
        'v' => Event::Clipboard,
        'g' => Event::Editor,
        'c' => Event::Stop,
        'd' => Event::EndOfText,
        'a' => Event::Home,
        'e' => Event::End,
        'u' => Event::KillLine,
        'w' => Event::KillWord,
        _ => Event::Other,
      },
      KeyCode::Char(_) if alt => Event::Other,
      KeyCode::Char(c) => Event::Char(c),
      KeyCode::Tab => Event::Paste("  ".into()),
      KeyCode::Backspace => Event::Backspace,
      KeyCode::Delete => Event::Delete,
      KeyCode::Left => Event::Left,
      KeyCode::Right => Event::Right,
      KeyCode::Up => Event::Up,
      KeyCode::Down => Event::Down,
      KeyCode::Home => Event::Home,
      KeyCode::End => Event::End,
      KeyCode::Esc => Event::Stop,
      _ => Event::Other,
    }
  }
}

/// What the loop does after a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
  Redraw,
  Send,
  Stop,
  Clipboard,
  Editor,
  /// A pasted text that names an image file: an image if the file exists,
  /// the text otherwise.
  Dropped(PathBuf, String),
}

/// The text being written, with its cursor and its images.
#[derive(Debug, Default)]
pub struct Draft {
  pub text: Vec<char>,
  /// Index in `text`, from 0 to `text.len()`.
  pub cursor: usize,
  pub images: Vec<Image>,
  /// A note under the box, until the next key.
  pub message: Option<String>,
  /// After Enter: the text and what tym does with it, sent with a second
  /// Enter, so that it is not sent by mistake.
  pub confirming: bool,
  /// What tym does with the text, shown while confirming.
  pub action: String,
}

impl Draft {
  pub fn text(&self) -> String {
    self.text.iter().collect()
  }

  pub fn set_text(&mut self, text: &str) {
    self.text = text.chars().collect();
    self.cursor = self.text.len();
  }

  /// The images whose placeholder is still in the text.
  pub fn used_images(&self) -> Vec<&Image> {
    let text = self.text();
    self
      .images
      .iter()
      .filter(|i| text.contains(&i.placeholder()))
      .collect()
  }

  pub fn insert(&mut self, text: &str) {
    for c in text.chars() {
      self.text.insert(self.cursor, c);
      self.cursor += 1;
    }
  }

  /// Adds an image and its placeholder at the cursor.
  pub fn attach(&mut self, path: PathBuf, origin: &str, bytes: u64) {
    let image = Image {
      number: self.images.iter().map(|i| i.number).max().unwrap_or(0) + 1,
      path,
      origin: origin.to_string(),
      bytes,
    };
    let before = self.cursor.checked_sub(1).map(|i| self.text[i]);
    if before.is_some_and(|c| !c.is_whitespace()) {
      self.insert(" ");
    }
    self.insert(&format!("{} ", image.placeholder()));
    self.images.push(image);
  }

  fn line_start(&self, at: usize) -> usize {
    self.text[..at]
      .iter()
      .rposition(|c| *c == '\n')
      .map_or(0, |i| i + 1)
  }

  fn line_end(&self, at: usize) -> usize {
    self.text[at..]
      .iter()
      .position(|c| *c == '\n')
      .map_or(self.text.len(), |i| at + i)
  }

  /// The placeholder just before the cursor, as a range of `text`.
  fn placeholder_before(&self) -> Option<usize> {
    let before: String = self.text[..self.cursor].iter().collect();
    self.images.iter().find_map(|i| {
      let p = i.placeholder();
      before
        .ends_with(&p)
        .then(|| self.cursor - p.chars().count())
    })
  }

  pub fn handle(&mut self, event: Event) -> Action {
    self.message = None;
    if self.confirming {
      return match event {
        Event::Enter => Action::Send,
        Event::Stop => Action::Stop,
        Event::Char('e' | 'E') => {
          self.confirming = false;
          Action::Redraw
        }
        _ => Action::Redraw,
      };
    }
    match event {
      Event::Char(c) => self.insert(&c.to_string()),
      Event::Enter => {
        if self.cursor > 0 && self.text[self.cursor - 1] == '\\' {
          self.text[self.cursor - 1] = '\n';
        } else if !self.text().trim().is_empty() {
          self.confirming = true;
        }
      }
      Event::NewLine => self.insert("\n"),
      Event::Backspace => {
        if let Some(start) = self.placeholder_before() {
          self.text.drain(start..self.cursor);
          self.cursor = start;
        } else if self.cursor > 0 {
          self.cursor -= 1;
          self.text.remove(self.cursor);
        }
      }
      Event::Delete => {
        if self.cursor < self.text.len() {
          self.text.remove(self.cursor);
        }
      }
      Event::EndOfText if self.text.is_empty() => return Action::Stop,
      Event::EndOfText => return self.handle(Event::Delete),
      Event::Left => self.cursor = self.cursor.saturating_sub(1),
      Event::Right => self.cursor = (self.cursor + 1).min(self.text.len()),
      Event::Home => self.cursor = self.line_start(self.cursor),
      Event::End => self.cursor = self.line_end(self.cursor),
      Event::Up | Event::Down => self.vertical(event == Event::Up),
      Event::KillLine => {
        let start = self.line_start(self.cursor);
        self.text.drain(start..self.cursor);
        self.cursor = start;
      }
      Event::KillWord => {
        let mut start = self.cursor;
        while start > 0 && self.text[start - 1].is_whitespace() {
          start -= 1;
        }
        while start > 0 && !self.text[start - 1].is_whitespace() {
          start -= 1;
        }
        self.text.drain(start..self.cursor);
        self.cursor = start;
      }
      Event::Paste(text) => {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        if let Some(path) = dropped_image(&text) {
          return Action::Dropped(path, text);
        }
        let clean: String = text
          .chars()
          .map(|c| if c == '\t' { ' ' } else { c })
          .filter(|c| *c == '\n' || !c.is_control())
          .collect();
        self.insert(&clean);
      }
      Event::Clipboard => return Action::Clipboard,
      Event::Editor => return Action::Editor,
      Event::Stop => return Action::Stop,
      Event::Other => {}
    }
    Action::Redraw
  }

  /// Moves to the same column of the line above or below.
  fn vertical(&mut self, up: bool) {
    let start = self.line_start(self.cursor);
    let column = self.cursor - start;
    if up {
      if start == 0 {
        self.cursor = 0;
        return;
      }
      let above = self.line_start(start - 1);
      self.cursor = (above + column).min(start - 1);
    } else {
      let end = self.line_end(self.cursor);
      if end == self.text.len() {
        self.cursor = end;
        return;
      }
      let below = end + 1;
      self.cursor = (below + column).min(self.line_end(below));
    }
  }
}

/// The path of an image file in a pasted text, as a terminal writes a file
/// dropped on it: with quotes, a `file://` prefix or spaces after `\`.
pub fn dropped_image(text: &str) -> Option<PathBuf> {
  let mut path = text.trim();
  if path.contains('\n') {
    return None;
  }
  for quote in ['\'', '"'] {
    if path.len() > 1 && path.starts_with(quote) && path.ends_with(quote) {
      path = &path[1..path.len() - 1];
    }
  }
  let path = path.strip_prefix("file://").unwrap_or(path);
  let path = path.replace("\\ ", " ").replace("%20", " ");
  let extension = Path::new(&path)
    .extension()
    .map(|e| e.to_string_lossy().to_lowercase())?;
  (IMAGES.contains(&extension.as_str())
    && (path.starts_with('/') || path.starts_with('~') || path.contains('/')))
  .then(
    || match path.strip_prefix("~/").zip(std::env::var_os("HOME")) {
      Some((rest, home)) => PathBuf::from(home).join(rest),
      None => PathBuf::from(path),
    },
  )
}

fn styled(style: anstyle::Style, text: &str) -> String {
  format!("{style}{text}{style:#}")
}

fn size(bytes: u64) -> String {
  if bytes < 1024 {
    format!("{bytes} B")
  } else {
    format!("{} KB", bytes.div_ceil(1024))
  }
}

/// The box: its lines, each of at most `width` columns, and where the
/// cursor goes (line, column). Without `keys`, the lines once it is sent.
pub fn render(
  draft: &Draft,
  width: usize,
  keys: bool,
) -> (Vec<String>, (usize, usize)) {
  let width = width.max(20);
  // one column free, so that the cursor at the end of a full line does not
  // wrap
  let room = width - 3;
  let rule = styled(NOTE, &"\u{2500}".repeat(width));
  let mut lines = vec![styled(HEADING, HEADER), rule.clone()];
  let mut cursor = (2, 2);
  let mut index = 0;
  let logical: Vec<&[char]> = draft.text.split(|c| *c == '\n').collect();
  for (n, line) in logical.iter().enumerate() {
    let pieces = cut(line, room);
    for (p, (start, end)) in pieces.iter().enumerate() {
      let lead = if n == 0 && p == 0 {
        styled(LABEL, "> ")
      } else {
        "  ".to_string()
      };
      let piece: String = line[*start..*end].iter().collect();
      lines.push(format!("{lead}{piece}"));
      let at = draft.cursor.checked_sub(index);
      let last = p + 1 == pieces.len();
      if let Some(at) = at
        && at >= *start
        && (at < *end || (at == *end && last))
      {
        cursor = (lines.len() - 1, 2 + at - start);
      }
    }
    index += line.len() + 1;
  }
  lines.push(rule);
  for image in draft.used_images() {
    lines.push(styled(
      NOTE,
      &format!(
        "  {} {}, {}",
        image.placeholder(),
        image.origin,
        size(image.bytes)
      ),
    ));
  }
  if let Some(message) = &draft.message {
    lines.extend(
      wrapped(message, width - 2)
        .into_iter()
        .map(|t| styled(WARNING, &format!("  {t}"))),
    );
  }
  if keys && draft.confirming {
    lines.extend(
      wrapped(&draft.action, width)
        .into_iter()
        .map(|t| styled(NOTE, &t)),
    );
  }
  if keys {
    let list: &[(&str, &str)] = if draft.confirming {
      &[("Enter", "send"), ("e", "edit"), ("Esc", "stop")]
    } else {
      &[
        ("Enter", "send"),
        ("Ctrl+V", "image"),
        ("Ctrl+G", "editor"),
        ("Esc", "stop"),
      ]
    };
    let key = anstyle::AnsiColor::BrightBlue.on_default();
    let items: Vec<String> = list
      .iter()
      .map(|(k, what)| {
        format!("{} {}", styled(key, &format!("[{k}]")), styled(LABEL, what))
      })
      .collect();
    lines.push(items.join(&styled(NOTE, " \u{b7} ")));
  }
  if draft.confirming {
    // the text is not being written: the cursor waits after the keys
    let last = lines.len() - 1;
    cursor = (last, console::measure_text_width(&lines[last]));
  }
  (lines, cursor)
}

/// `text` in lines of at most `room` characters, cut at spaces.
fn wrapped(text: &str, room: usize) -> Vec<String> {
  let chars: Vec<char> = text.chars().collect();
  cut(&chars, room)
    .into_iter()
    .map(|(start, end)| {
      chars[start..end]
        .iter()
        .collect::<String>()
        .trim()
        .to_string()
    })
    .collect()
}

/// Pieces of a line of at most `room` characters, as ranges: cut at the
/// last space of a piece, inside a word only when it is longer.
fn cut(line: &[char], room: usize) -> Vec<(usize, usize)> {
  let mut pieces = Vec::new();
  let mut start = 0;
  while line.len() - start > room {
    let end = start + room;
    let space = line[start..end]
      .iter()
      .rposition(|c| *c == ' ')
      .filter(|i| *i > 0)
      .map_or(end, |i| start + i + 1);
    pieces.push((start, space));
    start = space;
  }
  pieces.push((start, line.len()));
  pieces
}

/// Raw mode and pasted text on, for the life of the guard.
struct Raw;

impl Raw {
  fn on() -> Res<Raw> {
    terminal::enable_raw_mode().map_err(|e| {
      Fail::system(
        "terminal",
        format!("cannot read the keys: {e}"),
        "give the problem as a text: tym propose \"...\"",
      )
    })?;
    // Shift+Enter and Ctrl+Enter told apart from Enter, in the terminals
    // of the kitty keyboard protocol; the others ignore the request
    let _ = crossterm::execute!(
      std::io::stdout(),
      EnableBracketedPaste,
      PushKeyboardEnhancementFlags(
        KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
      )
    );
    Ok(Raw)
  }
}

impl Drop for Raw {
  fn drop(&mut self) {
    let _ = crossterm::execute!(
      std::io::stdout(),
      PopKeyboardEnhancementFlags,
      DisableBracketedPaste
    );
    let _ = terminal::disable_raw_mode();
  }
}

/// The screen as drawn: lines and the line of the cursor, to draw again.
#[derive(Default)]
struct Screen {
  cursor_line: usize,
}

impl Screen {
  /// Clears what was drawn and draws `lines` with the cursor at `at`.
  fn draw(&mut self, lines: &[String], at: (usize, usize)) {
    let mut out = String::new();
    if self.cursor_line > 0 {
      out.push_str(&format!("\x1b[{}A", self.cursor_line));
    }
    out.push_str("\r\x1b[J");
    out.push_str(&lines.join("\r\n"));
    let up = lines.len().saturating_sub(1) - at.0.min(lines.len() - 1);
    if up > 0 {
      out.push_str(&format!("\x1b[{up}A"));
    }
    out.push('\r');
    if at.1 > 0 {
      out.push_str(&format!("\x1b[{}C", at.1));
    }
    self.cursor_line = at.0;
    let mut stdout = anstream::stdout();
    let _ = stdout.write_all(out.as_bytes());
    let _ = stdout.flush();
  }

  /// Clears what was drawn.
  fn clear(&mut self) {
    let mut out = String::new();
    if self.cursor_line > 0 {
      out.push_str(&format!("\x1b[{}A", self.cursor_line));
    }
    out.push_str("\r\x1b[J");
    self.cursor_line = 0;
    let mut stdout = anstream::stdout();
    let _ = stdout.write_all(out.as_bytes());
    let _ = stdout.flush();
  }
}

fn width() -> usize {
  terminal::size().map_or(80, |(c, _)| usize::from(c)).min(80)
}

/// The text box: `None` when the author stops. The images of the clipboard
/// go to `logs/propose-<stamp>/`, the text for the editor to
/// `logs/propose-<stamp>.input.md`.
pub fn run(logs: &Path, stamp: &str, action: &str) -> Res<Option<Draft>> {
  let mut draft = Draft {
    action: action.to_string(),
    ..Draft::default()
  };
  let mut screen = Screen::default();
  let mut raw = Some(Raw::on()?);
  loop {
    let (lines, at) = render(&draft, width(), true);
    screen.draw(&lines, at);
    let event = match event::read() {
      Ok(event) => Event::from_terminal(event),
      Err(_) => Event::Stop,
    };
    match draft.handle(event) {
      Action::Redraw => {}
      Action::Stop => {
        screen.clear();
        return Ok(None);
      }
      Action::Send => {
        let (lines, at) = render(&draft, width(), false);
        screen.draw(&lines, (lines.len() - 1, at.1));
        drop(raw.take());
        anstream::println!();
        return Ok(Some(draft));
      }
      Action::Dropped(path, text) => match fs::metadata(&path) {
        Ok(meta) if meta.is_file() => {
          let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "image".into());
          draft.attach(path, &name, meta.len());
        }
        _ => draft.insert(&text),
      },
      Action::Clipboard => {
        let number =
          draft.images.iter().map(|i| i.number).max().unwrap_or(0) + 1;
        let dir = logs.join(format!("propose-{stamp}"));
        match clipboard::image(&dir, &format!("image-{number}")) {
          Clip::Saved { path, bytes } => draft.attach(path, "clipboard", bytes),
          Clip::Empty => {
            draft.message = Some(
              "no image in the clipboard: copy one, then Ctrl+V again".into(),
            )
          }
          Clip::Missing(why) => draft.message = Some(why),
        }
      }
      Action::Editor => {
        screen.clear();
        drop(raw.take());
        let file = logs.join(format!("propose-{stamp}.input.md"));
        let edited = fs::write(&file, draft.text()).is_ok()
          && review::open_editor(&file, None).unwrap_or(false);
        match fs::read_to_string(&file) {
          Ok(text) if edited => {
            draft.set_text(text.strip_suffix('\n').unwrap_or(&text))
          }
          _ => {
            draft.message = Some(format!(
              "{} ended with an error: the text did not change",
              review::editor_name()
            ))
          }
        }
        raw = Some(Raw::on()?);
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn typed(text: &str) -> Draft {
    let mut draft = Draft::default();
    for c in text.chars() {
      draft.handle(Event::Char(c));
    }
    draft
  }

  #[test]
  fn enter_sends_and_a_backslash_before_it_goes_to_a_new_line() {
    let mut draft = typed("first\\");
    assert_eq!(draft.handle(Event::Enter), Action::Redraw);
    assert_eq!(draft.text(), "first\n");
    draft.handle(Event::Char('x'));
    draft.handle(Event::NewLine);
    draft.handle(Event::Char('y'));
    assert_eq!(draft.text(), "first\nx\ny");
    // the first Enter asks to confirm, the second sends
    assert_eq!(draft.handle(Event::Enter), Action::Redraw);
    assert!(draft.confirming);
    assert_eq!(draft.handle(Event::Enter), Action::Send);
  }

  #[test]
  fn e_goes_back_to_the_text_from_the_confirmation() {
    let mut draft = Draft {
      action: "The agent proposes at most 3 changes to spec/.".into(),
      ..typed("abc")
    };
    draft.handle(Event::Enter);
    // keys other than Enter, e and Esc do nothing while confirming
    assert_eq!(draft.handle(Event::Char('x')), Action::Redraw);
    let (lines, _) = render(&draft, 80, true);
    let all = console::strip_ansi_codes(&lines.join("\n")).to_string();
    assert!(all.contains("The agent proposes at most 3"), "{all}");
    assert!(all.contains("[Enter] send \u{b7} [e] edit \u{b7} [Esc] stop"));
    draft.handle(Event::Char('e'));
    assert!(!draft.confirming);
    draft.handle(Event::Char('d'));
    assert_eq!(draft.text(), "abcd");
    draft.handle(Event::Enter);
    assert_eq!(draft.handle(Event::Stop), Action::Stop);
  }

  #[test]
  fn an_empty_box_does_not_send_and_ctrl_d_stops_it() {
    let mut draft = Draft::default();
    assert_eq!(draft.handle(Event::Enter), Action::Redraw);
    assert_eq!(draft.handle(Event::EndOfText), Action::Stop);
    let mut draft = typed("a");
    draft.handle(Event::Left);
    assert_eq!(draft.handle(Event::EndOfText), Action::Redraw);
    assert_eq!(draft.text(), "");
  }

  #[test]
  fn alt_shift_and_ctrl_enter_and_ctrl_j_are_new_lines() {
    use crossterm::event::{KeyEvent, KeyEventState};
    let key = |code, modifiers| {
      Term::Key(KeyEvent {
        code,
        modifiers,
        kind: KeyEventKind::Press,
        state: KeyEventState::NONE,
      })
    };
    for modifier in [
      KeyModifiers::ALT,
      KeyModifiers::SHIFT,
      KeyModifiers::CONTROL,
    ] {
      assert_eq!(
        Event::from_terminal(key(KeyCode::Enter, modifier)),
        Event::NewLine
      );
    }
    assert_eq!(
      Event::from_terminal(key(KeyCode::Char('j'), KeyModifiers::CONTROL)),
      Event::NewLine
    );
    assert_eq!(
      Event::from_terminal(key(KeyCode::Char('v'), KeyModifiers::CONTROL)),
      Event::Clipboard
    );
    assert_eq!(
      Event::from_terminal(key(KeyCode::Enter, KeyModifiers::NONE)),
      Event::Enter
    );
  }

  #[test]
  fn a_pasted_text_keeps_its_lines_and_does_not_send() {
    let mut draft = typed("log: ");
    let action = draft.handle(Event::Paste("one\r\ntwo\tthree\n".into()));
    assert_eq!(action, Action::Redraw);
    assert_eq!(draft.text(), "log: one\ntwo three\n");
  }

  #[test]
  fn a_dropped_image_is_recognised_in_every_form() {
    for text in [
      "/tmp/shot.png",
      "'/tmp/shot.png'",
      "\"/tmp/shot.png\" ",
      "file:///tmp/shot.png",
    ] {
      assert_eq!(dropped_image(text), Some(PathBuf::from("/tmp/shot.png")));
    }
    assert_eq!(
      dropped_image("/tmp/my\\ shot.PNG"),
      Some(PathBuf::from("/tmp/my shot.PNG"))
    );
    assert_eq!(dropped_image("/tmp/notes.txt"), None);
    assert_eq!(dropped_image("shot.png"), None);
    assert_eq!(dropped_image("/tmp/a.png\n/tmp/b.png"), None);
  }

  #[test]
  fn deleting_a_placeholder_removes_its_image() {
    let mut draft = typed("see");
    draft.attach(PathBuf::from("/tmp/a.png"), "clipboard", 2048);
    assert_eq!(draft.text(), "see [Image #1] ");
    assert_eq!(draft.used_images().len(), 1);
    draft.handle(Event::Backspace);
    draft.handle(Event::Backspace);
    assert_eq!(draft.text(), "see ");
    assert!(draft.used_images().is_empty());
    draft.attach(PathBuf::from("/tmp/b.png"), "b.png", 10);
    assert_eq!(draft.text(), "see [Image #2] ");
  }

  #[test]
  fn the_cursor_moves_by_lines_and_words() {
    let mut draft = typed("one two");
    draft.handle(Event::KillWord);
    assert_eq!(draft.text(), "one ");
    draft.handle(Event::NewLine);
    draft.handle(Event::Char('z'));
    draft.handle(Event::Up);
    assert_eq!(draft.cursor, 1);
    draft.handle(Event::End);
    assert_eq!(draft.cursor, 4);
    draft.handle(Event::Down);
    assert_eq!(draft.cursor, draft.text.len());
    draft.handle(Event::KillLine);
    assert_eq!(draft.text(), "one \n");
  }

  #[test]
  fn the_box_fits_in_its_width_with_the_cursor_inside() {
    let mut draft = typed(&"word ".repeat(40));
    draft.attach(PathBuf::from("/tmp/a.png"), "clipboard", 120 * 1024);
    draft.message = Some("no image in the clipboard: copy one".into());
    let (lines, at) = render(&draft, 80, true);
    for line in &lines {
      let plain = console::strip_ansi_codes(line);
      assert!(plain.chars().count() <= 80, "{plain}");
    }
    assert!(
      lines
        .iter()
        .any(|l| l.contains("[Image #1] clipboard, 120 KB"))
    );
    let keys = console::strip_ansi_codes(lines.last().unwrap()).to_string();
    assert!(
      keys.contains("[Ctrl+V] image \u{b7} [Ctrl+G] editor"),
      "{keys}"
    );
    assert!(
      keys.starts_with("[Enter] send \u{b7} [Ctrl+V] image"),
      "{keys}"
    );
    assert!(at.0 < lines.len() && at.1 < 80);
    let plain = console::strip_ansi_codes(&lines[at.0]).to_string();
    assert_eq!(plain.chars().count(), at.1);
  }
}

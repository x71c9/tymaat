//! Everything written to the terminal goes through here.
//!
//! Colors are turned off by `anstream` outside a terminal and with
//! `NO_COLOR`.

use anstyle::{AnsiColor, Style};

use crate::outcome::{Kind, Problem};

// Colours only, never bold: many terminal fonts have no bold face.

pub const ERROR: Style = AnsiColor::Red.on_default();
pub const WARNING: Style = AnsiColor::Yellow.on_default();
pub const HEADING: Style = AnsiColor::BrightWhite.on_default();
pub const COMMAND: Style = AnsiColor::Magenta.on_default();
pub const GOOD: Style = AnsiColor::Green.on_default();
pub const NOTE: Style = Style::new().dimmed();
pub const ADDED: Style = AnsiColor::Green.on_default();
pub const CHANGED: Style = AnsiColor::Yellow.on_default();
pub const REMOVED: Style = AnsiColor::Red.on_default();
pub const CITING: Style = AnsiColor::Cyan.on_default();
/// Labels of the lines of a section in the build report.
pub const LABEL: Style = AnsiColor::Blue.on_default();
/// Heading of the decisions of the agent.
pub const DECISION: Style = AnsiColor::BrightMagenta.on_default();
/// Heading of what the specification should say.
pub const TO_SPECIFY: Style = AnsiColor::BrightCyan.on_default();
/// The test command proposed by the agent.
pub const PROPOSED: Style = AnsiColor::BrightBlue.on_default();

/// The widest line tym writes, in characters.
pub const MAX_WIDTH: usize = 80;

/// Width of the output: [`MAX_WIDTH`], or less when `COLUMNS` says the
/// terminal is narrower (never under 40).
pub fn width() -> usize {
  std::env::var("COLUMNS")
    .ok()
    .and_then(|c| c.parse::<usize>().ok())
    .filter(|w| *w >= 40)
    .map_or(MAX_WIDTH, |w| w.min(MAX_WIDTH))
}

/// Splits `text` into lines of at most `width` characters, the first
/// starting after `first` characters and the others with `indent` spaces.
pub fn wrap(text: &str, first: usize, indent: usize, width: usize) -> String {
  let mut out = String::new();
  let mut used = first;
  let mut start = true;
  for word in text.split_whitespace() {
    let len = word.chars().count();
    if !start && used + 1 + len > width {
      out.push('\n');
      out.push_str(&" ".repeat(indent));
      used = indent;
      start = true;
    }
    if !start {
      out.push(' ');
      used += 1;
    }
    out.push_str(word);
    used += len;
    start = false;
  }
  out
}

/// Prints problems on standard error: errors first, then warnings.
pub fn problems(list: &[Problem]) {
  let width = width();
  let ordered = list
    .iter()
    .filter(|p| p.kind == Kind::Error)
    .chain(list.iter().filter(|p| p.kind == Kind::Warning));
  for p in ordered {
    let (style, word) = match p.kind {
      Kind::Error => (ERROR, "error"),
      Kind::Warning => (WARNING, "warning"),
    };
    let head = if p.location.is_empty() {
      format!("{word}:")
    } else {
      format!("{word} {}:", p.location)
    };
    let body = wrap(&p.what, head.chars().count() + 1, 2, width);
    anstream::eprintln!("{style}{head}{style:#} {body}");
    if !p.fix.is_empty() {
      let fix = wrap(&p.fix, 7, 7, width);
      anstream::eprintln!("  {NOTE}fix:{NOTE:#} {fix}");
    }
  }
}

/// Counts the errors and the warnings.
pub fn count(list: &[Problem]) -> (usize, usize) {
  let errors = list.iter().filter(|p| p.kind == Kind::Error).count();
  (errors, list.len() - errors)
}

pub fn heading(text: &str) {
  styled_heading(text, HEADING);
}

/// A heading with its own style.
pub fn styled_heading(text: &str, style: Style) {
  crate::outln!("\n{style}{text}{style:#}");
}

pub fn line(text: &str) {
  crate::outln!("{text}");
}

/// The next command to run and why.
pub fn next(command: &str, why: &str) {
  anstream::println!("\n{}", next_text(command, why));
}

/// The same, on standard error, after a failure.
pub fn next_err(command: &str, why: &str) {
  anstream::eprintln!("\n{}", next_text(command, why));
}

/// `next: command  why`, with the lines of `why` that follow under the
/// command.
fn next_text(command: &str, why: &str) -> String {
  // the lines that follow start under the text, as after any title
  let first = "next: ".len() + command.chars().count() + 2;
  let indent = if first <= width() / 2 { first } else { 6 };
  let why = commands_in(&wrap(why, first, indent, width()));
  format!("{HEADING}next:{HEADING:#} {COMMAND}{command}{COMMAND:#}  {why}")
}

/// `why` with every `tym <command>` in it in the colour of a command.
fn commands_in(why: &str) -> String {
  let mut out = String::new();
  let mut rest = why;
  while let Some(at) = rest.find("tym ") {
    let starts = rest[..at]
      .chars()
      .next_back()
      .is_none_or(|c| c == ' ' || c == '(');
    let name = rest[at + 4..]
      .find(|c: char| !c.is_ascii_lowercase())
      .unwrap_or(rest.len() - at - 4);
    if starts && name > 0 {
      let end = at + 4 + name;
      out.push_str(&rest[..at]);
      out.push_str(&format!("{COMMAND}{}{COMMAND:#}", &rest[at..end]));
      rest = &rest[end..];
    } else {
      out.push_str(&rest[..at + 4]);
      rest = &rest[at + 4..];
    }
  }
  out.push_str(rest);
  out
}

/// `n thing` or `n things`.
pub fn plural(n: usize, one: &str, many: &str) -> String {
  if n == 1 {
    format!("1 {one}")
  } else {
    format!("{n} {many}")
  }
}

/// From the line under the ticker, goes back to the blank line above it
/// and erases everything from there to the end of the screen.
const ERASE: &str = "\x1b[2A\r\x1b[J";

/// A line under the output, after a blank line, with the time that passes while tym waits, and
/// the tokens used by the agent when they are known, so a long wait is not
/// taken for a frozen command. A thread rewrites it once a second, and when
/// the tokens change; the cursor waits at the start of the line under it.
/// It is erased when the ticker is dropped. Outside a terminal nothing is
/// written.
pub struct Ticker {
  label: &'static str,
  started: std::time::Instant,
  live: bool,
  stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
  /// Tokens in and out; `u64::MAX` in while none is known.
  tokens: std::sync::Arc<[std::sync::atomic::AtomicU64; 2]>,
  /// Whether the blank line and the ticker are on the screen.
  drawn: std::sync::Arc<std::sync::Mutex<bool>>,
  thread: Option<std::thread::JoinHandle<()>>,
}

impl Ticker {
  pub fn start(label: &'static str) -> Ticker {
    use std::io::IsTerminal;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    let live = std::io::stdout().is_terminal();
    let started = std::time::Instant::now();
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let tokens =
      std::sync::Arc::new([AtomicU64::new(u64::MAX), AtomicU64::new(0)]);
    let drawn = std::sync::Arc::new(std::sync::Mutex::new(false));
    let thread = live.then(|| {
      let stop = stop.clone();
      let tokens = tokens.clone();
      let drawn = drawn.clone();
      std::thread::spawn(move || {
        let mut shown = None;
        while !stop.load(Ordering::SeqCst) {
          let text = ticker_text(
            label,
            started.elapsed().as_secs(),
            read_tokens(&tokens),
          );
          if shown.as_ref() != Some(&text) {
            draw(&drawn, None, Some(&text));
            shown = Some(text);
          }
          std::thread::sleep(std::time::Duration::from_millis(100));
        }
      })
    });
    Ticker {
      label,
      started,
      live,
      stop,
      tokens,
      drawn,
      thread,
    }
  }

  /// The tokens used so far by the agent, shown from now on.
  pub fn tokens(&self, tokens_in: u64, tokens_out: u64) {
    use std::sync::atomic::Ordering;
    self.tokens[0].store(tokens_in, Ordering::SeqCst);
    self.tokens[1].store(tokens_out, Ordering::SeqCst);
  }

  /// Prints a line above the ticker.
  pub fn println(&self, text: &str) {
    if self.live {
      let seconds = self.started.elapsed().as_secs();
      let ticker = ticker_text(self.label, seconds, read_tokens(&self.tokens));
      draw(&self.drawn, Some(&fit(text)), Some(&ticker));
    } else {
      line(text);
    }
  }
}

fn read_tokens(
  tokens: &[std::sync::atomic::AtomicU64; 2],
) -> Option<(u64, u64)> {
  use std::sync::atomic::Ordering;
  let tokens_in = tokens[0].load(Ordering::SeqCst);
  (tokens_in != u64::MAX).then(|| (tokens_in, tokens[1].load(Ordering::SeqCst)))
}

impl Drop for Ticker {
  fn drop(&mut self) {
    self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
    if let Some(thread) = self.thread.take() {
      let _ = thread.join();
    }
    if self.live {
      draw(&self.drawn, None, None);
    }
  }
}

/// The text of the ticker, from the left margin: the label, the time, then
/// the tokens when they are known:
/// `working [02 min 05 s] tokens [236k in, 5.6k out]`; the label in blue,
/// like `choice` and `decision`, the rest dimmed.
pub fn ticker_text(
  label: &str,
  seconds: u64,
  tokens: Option<(u64, u64)>,
) -> String {
  let tokens = tokens
    .map(|(i, o)| format!(" tokens [{} in, {} out]", amount(i), amount(o)))
    .unwrap_or_default();
  let time = format!("{:02} min {:02} s", seconds / 60, seconds % 60);
  format!("{LABEL}{label}{LABEL:#}{NOTE} [{time}]{tokens}{NOTE:#}")
}

/// `45 s`, or `2 min 05 s` from one minute.
pub fn duration(seconds: u64) -> String {
  if seconds < 60 {
    format!("{seconds} s")
  } else {
    format!("{} min {:02} s", seconds / 60, seconds % 60)
  }
}

/// `236k tokens in, 5.6k out`.
pub fn tokens_text(tokens_in: u64, tokens_out: u64) -> String {
  format!(
    "{} tokens in, {} out",
    amount(tokens_in),
    amount(tokens_out)
  )
}

/// A number of tokens, short: `950`, `5.6k`, `236k`, `1.2M`.
pub fn amount(n: u64) -> String {
  match n {
    0..1_000 => n.to_string(),
    1_000..10_000 => format!("{:.1}k", n as f64 / 1_000.0),
    10_000..1_000_000 => format!("{}k", (n + 500) / 1_000),
    _ => format!("{:.1}M", n as f64 / 1_000_000.0),
  }
}

/// Erases the current line and writes `text` in its place, in one go: the
/// lock of standard output is held, so the thread of the ticker and the main
/// thread never mix their writes. The lock is reentrant, and `anstream`
/// writes under it.
/// Erases the ticker when it is on the screen, prints `above` as a line of
/// the output, then the blank line and `ticker`, with the cursor on the
/// line under it.
fn draw(
  drawn: &std::sync::Mutex<bool>,
  above: Option<&str>,
  ticker: Option<&str>,
) {
  use std::io::Write;
  let mut drawn = drawn.lock().unwrap_or_else(|e| e.into_inner());
  let mut raw = std::io::stdout().lock();
  if *drawn {
    let _ = raw.write_all(ERASE.as_bytes());
  }
  let mut out = anstream::stdout();
  if let Some(above) = above {
    let _ = writeln!(out, "{above}");
  }
  if let Some(ticker) = ticker {
    let _ = write!(out, "\n{ticker}\n");
  }
  let _ = out.flush();
  let _ = raw.flush();
  *drawn = ticker.is_some();
}

/// Length of `text` on screen: the escape sequences of the styles take no
/// room.
pub fn visible_len(text: &str) -> usize {
  let mut len = 0;
  let mut chars = text.chars();
  while let Some(c) = chars.next() {
    if c == '\x1b' {
      for c in chars.by_ref() {
        if c.is_ascii_alphabetic() {
          break;
        }
      }
    } else {
      len += 1;
    }
  }
  len
}

/// Fits every line of `text` in [`width`]. A longer line is split at its
/// spaces; the lines that follow start as [`hanging`] says. The spaces that align columns stay
/// as they are, and a single word longer than the width stays whole.
pub fn fit(text: &str) -> String {
  let width = width();
  text
    .split('\n')
    .map(|line| fit_line(line, width))
    .collect::<Vec<_>>()
    .join("\n")
}

/// The text of `line` without the escape sequences of the styles.
fn plain(line: &str) -> String {
  let mut out = String::new();
  let mut chars = line.chars();
  while let Some(c) = chars.next() {
    if c == '\x1b' {
      for c in chars.by_ref() {
        if c.is_ascii_alphabetic() {
          break;
        }
      }
    } else {
      out.push(c);
    }
  }
  out
}

/// Where the lines that follow a long line start: under the text after its
/// title (a label followed by two or more spaces, as in `added    [x]`),
/// under the text of a `- ` item, or at its own indentation otherwise.
fn hanging(line: &str, width: usize) -> usize {
  let text: Vec<char> = plain(line).chars().collect();
  let lead = text.iter().take_while(|c| **c == ' ').count();
  if text[lead..].starts_with(&['-', ' ']) {
    return lead + 2;
  }
  let gap = (lead..text.len().saturating_sub(1))
    .find(|&i| text[i] == ' ' && text[i + 1] == ' ' && i > lead);
  let column = gap.and_then(|i| (i..text.len()).find(|&j| text[j] != ' '));
  match column {
    Some(column) if column <= width / 2 => column,
    _ => lead,
  }
}

fn fit_line(line: &str, width: usize) -> String {
  if visible_len(line) <= width {
    return line.to_string();
  }
  let lead = line.len() - line.trim_start_matches(' ').len();
  let indent = hanging(line, width);
  let mut out = line[..lead].to_string();
  let mut used = lead;
  let mut at_start = true;
  let mut gap = 0;
  let mut word = String::new();
  let mut place = |gap: usize, word: &str, out: &mut String| {
    let len = visible_len(word);
    if !at_start && used + gap + len > width {
      out.push('\n');
      out.push_str(&" ".repeat(indent));
      used = indent;
      at_start = true;
    }
    if !at_start {
      out.push_str(&" ".repeat(gap));
      used += gap;
    }
    out.push_str(word);
    used += len;
    at_start = false;
  };
  for c in line[lead..].chars() {
    if c == ' ' {
      if !word.is_empty() {
        place(gap, &word, &mut out);
        word.clear();
        gap = 0;
      }
      gap += 1;
    } else {
      word.push(c);
    }
  }
  if !word.is_empty() {
    place(gap, &word, &mut out);
  }
  out
}

/// `println!` with every line fitted in the width of the output.
#[macro_export]
macro_rules! outln {
  () => {
    anstream::println!()
  };
  ($($arg:tt)*) => {
    anstream::println!("{}", $crate::report::fit(&format!($($arg)*)))
  };
}

/// `eprintln!` with every line fitted in the width of the output.
#[macro_export]
macro_rules! errln {
  () => {
    anstream::eprintln!()
  };
  ($($arg:tt)*) => {
    anstream::eprintln!("{}", $crate::report::fit(&format!($($arg)*)))
  };
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_commands_in_a_hint_are_coloured() {
    let tym = |c: &str| format!("{COMMAND}{c}{COMMAND:#}");
    assert_eq!(
      commands_in("to read what changed, then tym build"),
      format!("to read what changed, then {}", tym("tym build"))
    );
    assert_eq!(
      commands_in("(tym test) and tymaat tym"),
      format!("({}) and tymaat tym", tym("tym test"))
    );
  }
}

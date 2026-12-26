//! Choices in the terminal: a list of builds to choose from with the
//! arrows, and a yes or no question. Colours only, never bold; no colour
//! with `NO_COLOR`.

use std::fmt;

use console::{Style, strip_ansi_codes, style};
use dialoguer::theme::{ColorfulTheme, Theme};

use crate::outcome::{Fail, Res};

/// How long ago `then` was, seen from `now` (seconds since the epoch):
/// `just now`, `5 minutes ago`, `3 hours ago`, `2 days ago`, ...
pub fn ago(then: i64, now: i64) -> String {
  let seconds = (now - then).max(0);
  let minutes = seconds / 60;
  let hours = minutes / 60;
  let days = hours / 24;
  let (n, one, many) = if minutes < 1 {
    return "just now".to_string();
  } else if hours < 1 {
    (minutes, "minute", "minutes")
  } else if days < 1 {
    (hours, "hour", "hours")
  } else if days < 14 {
    (days, "day", "days")
  } else if days < 60 {
    (days / 7, "week", "weeks")
  } else if days < 730 {
    (days / 30, "month", "months")
  } else {
    (days / 365, "year", "years")
  };
  format!("{n} {} ago", if n == 1 { one } else { many })
}

/// Seconds since the epoch, now.
pub fn now() -> i64 {
  std::time::SystemTime::now()
    .duration_since(std::time::UNIX_EPOCH)
    .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
    .unwrap_or(0)
}

fn plain() -> bool {
  std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty())
}

/// The colourful theme of dialoguer without bold. The rows keep their own
/// colours; the row under the cursor is drawn in one colour, with a marker.
struct Picker {
  base: ColorfulTheme,
  plain: bool,
}

impl Picker {
  fn new() -> Self {
    let plain = plain();
    let mut base = ColorfulTheme {
      prompt_style: Style::new().for_stderr(),
      ..ColorfulTheme::default()
    };
    if plain {
      let none = Style::new().for_stderr();
      base.defaults_style = none.clone();
      base.prompt_style = none.clone();
      base.prompt_prefix = style("?".to_string()).for_stderr();
      base.prompt_suffix = style(">".to_string()).for_stderr();
      base.success_prefix = style("".to_string()).for_stderr();
      base.success_suffix = style(":".to_string()).for_stderr();
      base.values_style = none.clone();
      base.hint_style = none;
    }
    Self { base, plain }
  }
}

impl Theme for Picker {
  fn format_select_prompt(
    &self,
    f: &mut dyn fmt::Write,
    prompt: &str,
  ) -> fmt::Result {
    self.base.format_select_prompt(f, prompt)
  }

  fn format_select_prompt_selection(
    &self,
    f: &mut dyn fmt::Write,
    prompt: &str,
    sel: &str,
  ) -> fmt::Result {
    self
      .base
      .format_select_prompt_selection(f, prompt, &strip_ansi_codes(sel))
  }

  fn format_select_prompt_item(
    &self,
    f: &mut dyn fmt::Write,
    text: &str,
    active: bool,
  ) -> fmt::Result {
    match (active, self.plain) {
      (true, true) => write!(f, "> {}", strip_ansi_codes(text)),
      (false, true) => write!(f, "  {}", strip_ansi_codes(text)),
      (true, false) => write!(
        f,
        "{} {}",
        style("›").for_stderr().green(),
        style(strip_ansi_codes(text)).for_stderr().cyan()
      ),
      (false, false) => write!(f, "  {text}"),
    }
  }

  fn format_confirm_prompt(
    &self,
    f: &mut dyn fmt::Write,
    prompt: &str,
    default: Option<bool>,
  ) -> fmt::Result {
    self.base.format_confirm_prompt(f, prompt, default)
  }

  fn format_confirm_prompt_selection(
    &self,
    f: &mut dyn fmt::Write,
    prompt: &str,
    selection: Option<bool>,
  ) -> fmt::Result {
    self
      .base
      .format_confirm_prompt_selection(f, prompt, selection)
  }
}

fn terminal_error(e: impl fmt::Display, fix: &str) -> Fail {
  Fail::system("terminal", format!("cannot read the choice: {e}"), fix)
}

/// One of `rows` chosen with the arrows and Enter; `None` with Esc. `fix`
/// says how to choose without a terminal.
pub fn select(
  prompt: &str,
  rows: &[String],
  default: usize,
  fix: &str,
) -> Res<Option<usize>> {
  dialoguer::Select::with_theme(&Picker::new())
    .with_prompt(prompt)
    .items(rows)
    .default(default)
    .interact_opt()
    .map_err(|e| terminal_error(e, fix))
}

/// A yes or no question, no by default; `None` with Esc.
pub fn confirm(prompt: &str, fix: &str) -> Res<Option<bool>> {
  confirm_with(prompt, false, fix)
}

/// A yes or no question with its default; `None` with Esc.
pub fn confirm_with(
  prompt: &str,
  default: bool,
  fix: &str,
) -> Res<Option<bool>> {
  dialoguer::Confirm::with_theme(&Picker::new())
    .with_prompt(prompt)
    .default(default)
    .interact_opt()
    .map_err(|e| terminal_error(e, fix))
}

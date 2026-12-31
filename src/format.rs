//! `tym format`: the layout of the `.ty` files. Only whitespace changes:
//! trailing blanks, blank lines, long lines of free text and of examples.
//! Titles, `---` lines and the text of the other parts stay as they are,
//! so the fingerprints of the sections do not change (see
//! `spec::canonical`).

use crate::spec::{self, Title};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wrap {
  /// Only the lines longer than the width are split.
  Split,
  /// The lines of a paragraph are joined, then split at the width.
  Reflow,
  /// No line is split or joined.
  Off,
}

impl Wrap {
  pub fn name(self) -> &'static str {
    match self {
      Wrap::Split => "split",
      Wrap::Reflow => "reflow",
      Wrap::Off => "off",
    }
  }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Style {
  /// Columns, counted in characters.
  pub width: usize,
  pub wrap: Wrap,
  /// Most blank lines in a row; also the blank lines before a title.
  pub blank_lines: usize,
  /// Spaces per open bracket in a part other than examples; 0: the lines
  /// of the parts keep their indentation.
  pub indent: usize,
}

impl Default for Style {
  fn default() -> Self {
    Self {
      width: 80,
      wrap: Wrap::Split,
      blank_lines: 1,
      indent: 2,
    }
  }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Line {
  Blank,
  Title(String),
  Marker(String),
  /// A line inside a part, kept as it is.
  Part(String),
  /// A line inside an `--- examples` part: wrapped, continuation lines
  /// indented by two spaces.
  Example(String),
  /// A line of free text.
  Text(String),
  /// A comment line, `;` first: kept as it is, never wrapped or joined.
  Comment(String),
}

/// The formatted text; empty text stays empty.
pub fn format(text: &str, style: &Style) -> String {
  let lines = indent_parts(classify(text), style.indent);
  let lines = match style.wrap {
    Wrap::Off => lines,
    Wrap::Split => lines
      .into_iter()
      .flat_map(|line| match line {
        Line::Text(t) if width(&t) > style.width => {
          wrap(&t, style.width).into_iter().map(Line::Text).collect()
        }
        Line::Example(t) if width(&t) > style.width => {
          wrap_example(&t, style.width)
            .into_iter()
            .map(Line::Example)
            .collect()
        }
        other => vec![other],
      })
      .collect(),
    Wrap::Reflow => reflow_examples(reflow(lines, style.width), style.width),
  };
  layout(lines, style.blank_lines)
}

fn classify(text: &str) -> Vec<Line> {
  let mut out = Vec::new();
  let mut in_part = false;
  let mut in_examples = false;
  for raw in text.lines() {
    let line = raw.strip_suffix('\r').unwrap_or(raw).trim_end();
    if line.is_empty() {
      out.push(Line::Blank);
    } else if spec::is_comment(line) {
      out.push(Line::Comment(line.to_string()));
    } else if let Title::Valid(_) = spec::title(line) {
      in_part = false;
      in_examples = false;
      out.push(Line::Title(line.to_string()));
    } else if let Some(name) = spec::part_marker(line) {
      in_part = !name.is_empty();
      in_examples = name == "examples";
      out.push(Line::Marker(marker(name)));
    } else if in_examples {
      out.push(Line::Example(line.to_string()));
    } else if in_part {
      out.push(Line::Part(line.to_string()));
    } else {
      out.push(Line::Text(line.to_string()));
    }
  }
  out
}

/// `--- name`, or `---` alone.
pub fn marker(name: &str) -> String {
  if name.is_empty() {
    "---".to_string()
  } else {
    format!("--- {name}")
  }
}

/// Blank lines: none at the start of the file, none right after a title,
/// `blank_lines` before a title, at most `blank_lines` elsewhere, at most
/// one at the end of the file, kept only if there was one.
fn layout(lines: Vec<Line>, blank_lines: usize) -> String {
  let mut out: Vec<String> = Vec::new();
  let mut pending = 0;
  let mut after_title = false;
  for line in lines {
    let text = match line {
      Line::Blank => {
        pending += 1;
        continue;
      }
      Line::Title(t) => {
        if !out.is_empty() {
          pending = blank_lines;
        }
        t
      }
      Line::Marker(t)
      | Line::Part(t)
      | Line::Example(t)
      | Line::Text(t)
      | Line::Comment(t) => t,
    };
    let is_title = matches!(spec::title(&text), Title::Valid(_));
    let blanks = if out.is_empty() || (after_title && !is_title) {
      0
    } else {
      pending.min(blank_lines)
    };
    out.extend(std::iter::repeat_n(String::new(), blanks));
    out.push(text);
    pending = 0;
    after_title = is_title;
  }
  if out.is_empty() {
    return String::new();
  }
  // a blank line at the end of the file stays, one at most
  if pending > 0 {
    out.push(String::new());
  }
  let mut text = out.join("\n");
  text.push('\n');
  text
}

fn width(text: &str) -> usize {
  text.chars().count()
}

/// Indentation and list marker of a line, and the indentation of its
/// continuation lines.
fn lead(line: &str) -> (String, String, usize) {
  let indent = line.len() - line.trim_start().len();
  let rest = &line[indent..];
  let marker = list_marker(rest).map(|m| &rest[..m]).unwrap_or("");
  let first = format!("{}{marker}", &line[..indent]);
  let hanging = width(&first);
  (first, rest[marker.len()..].to_string(), hanging)
}

/// The length of a list marker with its space: `- `, `* `, `+ `, `12. `,
/// `3) `.
fn list_marker(text: &str) -> Option<usize> {
  if (text.starts_with("- ")
    || text.starts_with("* ")
    || text.starts_with("+ "))
    && !text.starts_with("---")
  {
    return Some(2);
  }
  let digits = text.chars().take_while(char::is_ascii_digit).count();
  let after = &text[digits..];
  ((1..=3).contains(&digits)
    && (after.starts_with(". ") || after.starts_with(") ")))
  .then_some(digits + 2)
}

/// Whether a continuation line that starts with `word` would be read as
/// something else: a list item, a `---` line or a title.
fn unsafe_start(words: &[&str]) -> bool {
  let Some(first) = words.first() else {
    return false;
  };
  let line = words.join(" ");
  matches!(*first, "-" | "*" | "+")
    || list_marker(&format!("{first} ")).is_some()
    || first.starts_with("---")
    || matches!(spec::title(&line), Title::Valid(_))
}

/// Splits a line of free text at the width, between words; continuation
/// lines are indented under the text of a list item.
fn wrap(line: &str, max: usize) -> Vec<String> {
  let (first, rest, hanging) = lead(line);
  let words: Vec<&str> = rest.split_whitespace().collect();
  if words.is_empty() {
    return vec![line.to_string()];
  }
  let mut rows: Vec<Vec<&str>> = vec![Vec::new()];
  let mut used = width(&first);
  for word in words {
    let row = rows.last_mut().expect("one row");
    let needed = width(word) + usize::from(!row.is_empty());
    if !row.is_empty() && used + needed > max {
      rows.push(vec![word]);
      used = hanging + width(word);
    } else {
      row.push(word);
      used += needed;
    }
  }
  // a continuation line must not look like a list item, a part or a title
  for i in 1..rows.len() {
    while unsafe_start(&rows[i]) && rows[i - 1].len() > 1 {
      let moved = rows[i - 1].pop().expect("a word");
      rows[i].insert(0, moved);
    }
  }
  let pad = " ".repeat(hanging);
  rows
    .iter()
    .enumerate()
    .map(|(i, row)| {
      let start = if i == 0 { first.as_str() } else { pad.as_str() };
      format!("{start}{}", row.join(" "))
    })
    .collect()
}

/// Joins the lines of each paragraph of free text, then wraps it. A
/// paragraph ends at a blank line, a title, a part, a list item, a line
/// with another indentation, and a line that ends with `:` stands alone.
fn reflow(lines: Vec<Line>, max: usize) -> Vec<Line> {
  let mut out = Vec::new();
  let mut paragraph: Option<(String, usize)> = None;
  let flush = |paragraph: &mut Option<(String, usize)>, out: &mut Vec<Line>| {
    if let Some((text, _)) = paragraph.take() {
      out.extend(wrap(&text, max).into_iter().map(Line::Text));
    }
  };
  for line in lines {
    let Line::Text(text) = line else {
      flush(&mut paragraph, &mut out);
      out.push(line);
      continue;
    };
    let indent = text.len() - text.trim_start().len();
    let item = list_marker(text.trim_start()).is_some();
    let heading = text.ends_with(':');
    let continues = paragraph.as_ref().is_some_and(|(joined, hanging)| {
      !item && !heading && indent == *hanging && !joined.ends_with(':')
    });
    if continues {
      let (joined, _) = paragraph.as_mut().expect("a paragraph");
      joined.push(' ');
      joined.push_str(text.trim());
    } else {
      flush(&mut paragraph, &mut out);
      let (_, _, hanging) = lead(&text);
      paragraph = Some((text, hanging));
    }
  }
  flush(&mut paragraph, &mut out);
  out
}

/// Words in rows of at most `max` columns: the first row starts with
/// `first`, the others with `next`. A word longer than a row stays whole.
fn rows(words: &[&str], first: &str, next: &str, max: usize) -> Vec<String> {
  let mut out: Vec<String> = Vec::new();
  let mut row = first.to_string();
  let mut empty = true;
  for word in words {
    if !empty && width(&row) + 1 + width(word) > max {
      out.push(row);
      row = next.to_string();
      empty = true;
    }
    if !empty {
      row.push(' ');
    }
    row.push_str(word);
    empty = false;
  }
  if !empty {
    out.push(row);
  }
  out
}

/// Splits a line of an example at the width: after `->` first, then
/// between words; continuation lines are indented by two more spaces.
fn wrap_example(line: &str, max: usize) -> Vec<String> {
  let indent = &line[..line.len() - line.trim_start().len()];
  let next = format!("{indent}  ");
  let body = line.trim();
  match body.find("->").map(|a| a + 2) {
    Some(arrow) if !body[arrow..].trim().is_empty() => {
      let left: Vec<&str> = body[..arrow].split_whitespace().collect();
      let right: Vec<&str> = body[arrow..].split_whitespace().collect();
      let mut out = rows(&left, indent, &next, max);
      out.extend(rows(&right, &next, &next, max));
      out
    }
    _ => {
      let words: Vec<&str> = body.split_whitespace().collect();
      rows(&words, indent, &next, max)
    }
  }
}

/// Examples in reflow: an example is a line and the indented lines after
/// it; its lines are joined, then split at the width.
fn reflow_examples(lines: Vec<Line>, max: usize) -> Vec<Line> {
  let mut out = Vec::new();
  let mut example: Option<String> = None;
  let flush = |example: &mut Option<String>, out: &mut Vec<Line>| {
    if let Some(text) = example.take() {
      let wrapped = if width(&text) > max {
        wrap_example(&text, max)
      } else {
        vec![text]
      };
      out.extend(wrapped.into_iter().map(Line::Example));
    }
  };
  for line in lines {
    match line {
      Line::Example(text) => {
        let continues = text.starts_with([' ', '\t']) && example.is_some();
        if continues {
          let joined = example.as_mut().expect("an example");
          joined.push(' ');
          joined.push_str(text.trim());
        } else {
          flush(&mut example, &mut out);
          example = Some(text);
        }
      }
      other => {
        flush(&mut example, &mut out);
        out.push(other);
      }
    }
  }
  flush(&mut example, &mut out);
  out
}

/// The depth of brackets before each line, when the brackets of `lines`
/// (`{}`, `[]`, `()`, outside double quotes) are balanced and at least one
/// is open somewhere; `None` otherwise. A line that starts with closing
/// brackets gets the depth after them.
pub fn bracket_depths<S: AsRef<str>>(lines: &[S]) -> Option<Vec<usize>> {
  let mut depths = Vec::with_capacity(lines.len());
  let mut depth: usize = 0;
  let mut any = false;
  for line in lines {
    let text = line.as_ref().trim();
    let leading = text
      .chars()
      .take_while(|c| matches!(c, '}' | ']' | ')'))
      .count();
    depths.push(depth.checked_sub(leading)?);
    let mut quoted = false;
    let mut escaped = false;
    for c in text.chars() {
      if quoted {
        match c {
          _ if escaped => escaped = false,
          '\\' => escaped = true,
          '"' => quoted = false,
          _ => {}
        }
        continue;
      }
      match c {
        '"' => quoted = true,
        '{' | '[' | '(' => {
          depth += 1;
          any = true;
        }
        '}' | ']' | ')' => depth = depth.checked_sub(1)?,
        _ => {}
      }
    }
  }
  (depth == 0 && any).then_some(depths)
}

/// Lines of the parts other than examples indented by their depth of
/// brackets, when the brackets of the part are balanced.
fn indent_parts(lines: Vec<Line>, indent: usize) -> Vec<Line> {
  if indent == 0 {
    return lines;
  }
  let mut out: Vec<Line> = Vec::new();
  let mut part: Vec<Line> = Vec::new();
  let flush = |part: &mut Vec<Line>, out: &mut Vec<Line>| {
    let texts: Vec<&str> = part
      .iter()
      .map(|l| match l {
        Line::Part(t) => t.as_str(),
        _ => "",
      })
      .collect();
    if let Some(depths) = bracket_depths(&texts) {
      let indented: Vec<Line> = part
        .iter()
        .zip(depths)
        .map(|(line, depth)| match line {
          Line::Part(t) => {
            Line::Part(format!("{}{}", " ".repeat(depth * indent), t.trim()))
          }
          other => other.clone(),
        })
        .collect();
      out.extend(indented);
    } else {
      out.append(part);
    }
    part.clear();
  };
  for line in lines {
    match line {
      Line::Part(_) | Line::Blank
        if !part.is_empty() || matches!(line, Line::Part(_)) =>
      {
        part.push(line)
      }
      other => {
        flush(&mut part, &mut out);
        out.push(other);
      }
    }
  }
  flush(&mut part, &mut out);
  out
}

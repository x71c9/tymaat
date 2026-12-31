//! The pieces of a `.ty` file that an editor colors. Only titles,
//! references and `--- examples` have a meaning for tym; the other pieces
//! are colored to make the text faster to read, and change nothing.

use crate::spec::{self, Title};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
  /// `[path]` alone on a line.
  Title,
  /// `[[path]]`.
  Reference,
  /// `--- name`, or `---` alone.
  Part,
  /// `--- examples`.
  ExamplesPart,
  /// In an `--- examples` part, the text of a line up to `->` included.
  Example,
  /// `*`, `-` or `+` at the start of a list item.
  Bullet,
  /// `1.` or `1)` at the start of a numbered item.
  Ordinal,
  /// A number in the text: `400`, `10000.01`, `1,5`.
  Number,
  /// A word in capitals: `CART_EMPTY`, `URL`, `GET`; not a single letter.
  Constant,
  /// One word followed by `:` at the start of a line: `category: error`,
  /// `Errori:`. A sentence that ends with `:` stays text.
  Label,
  /// Text between backticks, backticks included: `` `?url=<code>` ``.
  Code,
  /// A line that starts with `;`: a comment of the author.
  Comment,
}

/// One piece on one line; `start` and `end` are byte offsets in the line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
  /// From 0.
  pub line: usize,
  pub start: usize,
  pub end: usize,
  pub kind: Kind,
}

/// The pieces of `text`, in the order of the lines and of the columns.
pub fn tokens(text: &str) -> Vec<Token> {
  let mut all = Vec::new();
  let mut in_examples = false;
  for (number, raw) in text.lines().enumerate() {
    let line = raw.strip_suffix('\r').unwrap_or(raw);
    let trimmed = line.trim_end();
    let mut push = |start: usize, end: usize, kind: Kind| {
      if end > start {
        all.push(Token {
          line: number,
          start,
          end,
          kind,
        });
      }
    };
    if spec::is_comment(trimmed) {
      push(0, trimmed.len(), Kind::Comment);
      continue;
    }
    if matches!(spec::title(trimmed), Title::Valid(_)) {
      in_examples = false;
      push(0, trimmed.len(), Kind::Title);
      continue;
    }
    if let Some(name) = spec::part_marker(trimmed) {
      in_examples = name == "examples";
      let kind = if in_examples {
        Kind::ExamplesPart
      } else {
        Kind::Part
      };
      push(0, trimmed.len(), kind);
      continue;
    }
    // a line of text: list marker, label, references, numbers, constants;
    // inside `--- examples` the rest of the text is example
    let mut pieces: Vec<(usize, usize, Kind)> = Vec::new();
    let mut at = trimmed.len() - trimmed.trim_start().len();
    if let Some((end, kind)) = list_marker(trimmed, at) {
      pieces.push((at, end, kind));
      at = (end + 1).min(trimmed.len());
    }
    if let Some(end) = label(trimmed, at) {
      pieces.push((at, end, Kind::Label));
      at = end;
    }
    let references = spec::reference_spans(trimmed);
    for (start, end, _) in &references {
      pieces.push((*start, *end, Kind::Reference));
    }
    // code between backticks, around the references it contains
    let codes = code_spans(trimmed, at);
    for &(start, end) in &codes {
      let mut from = start;
      for (s, e, _) in
        references.iter().filter(|(s, e, _)| *s < end && *e > start)
      {
        pieces.push((from, (*s).max(from), Kind::Code));
        from = (*e).min(end);
      }
      pieces.push((from, end, Kind::Code));
    }
    let taken = |start: usize, end: usize| {
      references.iter().any(|(s, e, _)| start < *e && end > *s)
        || codes.iter().any(|(s, e)| start < *e && end > *s)
    };
    for (start, end, kind) in words(trimmed, at) {
      if !taken(start, end) {
        pieces.push((start, end, kind));
      }
    }
    pieces.sort_by_key(|p| p.0);
    // in an example, the situation up to `->` included is example text; the
    // expected result after it is plain text
    let situation = if in_examples {
      trimmed.find("->").map_or(0, |arrow| arrow + 2)
    } else {
      0
    };
    let mut from = 0;
    for (start, end, kind) in pieces {
      if from < situation {
        let (s, e) = inner_span(trimmed, from, start.min(situation));
        push(s, e, Kind::Example);
      }
      push(start, end, kind);
      from = end;
    }
    if from < situation {
      let (s, e) = inner_span(trimmed, from, situation);
      push(s, e, Kind::Example);
    }
  }
  all
}

/// `from..to` without the blanks at both ends.
fn inner_span(line: &str, from: usize, to: usize) -> (usize, usize) {
  let piece = &line[from..to];
  let start = from + (piece.len() - piece.trim_start().len());
  let end = from + piece.trim_end().len();
  (start, end.max(start))
}

/// A bullet (`*`, `-`, `+`) or a number (`1.`, `12)`) at `at`, followed by
/// a space: its end and kind.
fn list_marker(line: &str, at: usize) -> Option<(usize, Kind)> {
  let rest = &line[at..];
  let mut chars = rest.char_indices();
  let (_, first) = chars.next()?;
  if matches!(first, '*' | '-' | '+') {
    return rest[1..].starts_with(' ').then_some((at + 1, Kind::Bullet));
  }
  let digits = rest.chars().take_while(char::is_ascii_digit).count();
  if (1..=3).contains(&digits) {
    let after = &rest[digits..];
    if (after.starts_with(". ") || after.starts_with(") "))
      || after == "."
      || after == ")"
    {
      return Some((at + digits + 1, Kind::Ordinal));
    }
  }
  None
}

/// A label at `at`: one word that starts with a letter, without brackets,
/// quotes or backticks, then `:` and either nothing or a blank. A sentence
/// that ends with `:` (`La risposta sarà un JSON:`) is not a label. Returns
/// the end, after `:`.
fn label(line: &str, at: usize) -> Option<usize> {
  let rest = &line[at..];
  let colon = rest.find(':')?;
  let name = &rest[..colon];
  let after = &rest[colon + 1..];
  let starts_well = name.chars().next().is_some_and(char::is_alphabetic);
  let clean = !name.contains(['[', ']', '`', '"', '(', ')']);
  let one_word = !name.contains(char::is_whitespace);
  let ends_well = after.is_empty() || after.starts_with([' ', '\t']);
  (starts_well && clean && one_word && ends_well).then_some(at + colon + 1)
}

/// The spans between backticks in `line` from `at`, backticks included; a
/// backtick without its pair stays text.
fn code_spans(line: &str, at: usize) -> Vec<(usize, usize)> {
  let mut spans = Vec::new();
  let mut from = at;
  while let Some(open) = line[from..].find('`').map(|i| from + i) {
    let Some(close) = line[open + 1..].find('`').map(|i| open + 1 + i) else {
      break;
    };
    if close > open + 1 {
      spans.push((open, close + 1));
    }
    from = close + 1;
  }
  spans
}

/// Numbers and constants in `line` from `at`, by whole words: not the
/// digits of `v2`, `0001-name` or `file.1`. A constant is a word in
/// capitals, digits and `_`, with `_` or at least two letters.
fn words(line: &str, at: usize) -> Vec<(usize, usize, Kind)> {
  let bytes = line.as_bytes();
  let word = |c: char| c.is_alphanumeric() || c == '_';
  let mut found = Vec::new();
  let mut i = at;
  while i < line.len() {
    let Some(c) = line[i..].chars().next() else {
      break;
    };
    if !word(c) {
      i += c.len_utf8();
      continue;
    }
    let start = i;
    let mut end = i;
    while let Some(c) = line[end..].chars().next().filter(|c| word(*c)) {
      end += c.len_utf8();
    }
    i = end;
    let text = &line[start..end];
    let before = line[..start].chars().next_back();
    let before2 = line[..start].chars().rev().nth(1);
    let glued_before = before == Some('.')
      || (before == Some('-') && before2.is_some_and(char::is_alphanumeric));
    if glued_before {
      continue;
    }
    if text.bytes().all(|b| b.is_ascii_digit()) {
      // decimals: 10000.01, 1,5
      let mut stop = end;
      while stop + 1 < line.len()
        && matches!(bytes[stop], b'.' | b',')
        && bytes[stop + 1].is_ascii_digit()
      {
        stop += 1;
        while stop < line.len() && bytes[stop].is_ascii_digit() {
          stop += 1;
        }
      }
      let glued_after = matches!(bytes.get(stop), Some(b'.' | b'-' | b'_'))
        && bytes.get(stop + 1).is_some_and(|b| b.is_ascii_alphabetic());
      let letter_after = line[stop..].chars().next().is_some_and(word);
      if !glued_after && !letter_after {
        found.push((start, stop, Kind::Number));
      }
      i = stop;
    } else if (text.contains('_')
      || text.chars().filter(char::is_ascii_uppercase).count() >= 2)
      && text.starts_with(|c: char| c.is_ascii_uppercase())
      && text
        .chars()
        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
    {
      found.push((start, end, Kind::Constant));
    }
  }
  found
}

//! The specification: `.ty` files split into sections.
//!
//! Only three things have a meaning for the tool: section titles
//! (`[path]` alone on a line), references (`[[path]]`) and the parts
//! opened by `--- examples`. Everything else is free text.

use std::fs;
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::config::Config;
use crate::outcome::{Fail, Outcome, Problem, Res, closest};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
  /// The path as written between `[[` and `]]`.
  pub written: String,
  /// The full path of the section it names, once resolved.
  pub target: String,
  pub line: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
  /// The path of the title, case kept.
  pub path: String,
  /// File relative to the root of the repository.
  pub file: String,
  pub line: usize,
  /// Title line and body, normalized: the text of the fingerprint.
  pub text: String,
  /// Text of the `--- examples` parts, normalized; `None` without examples.
  pub examples_text: Option<String>,
  pub references: Vec<Reference>,
  /// Whether the section has a line of text besides title and markers.
  pub has_text: bool,
}

impl Section {
  pub fn location(&self) -> String {
    format!("{}:{}", self.file, self.line)
  }

  /// The fingerprint of the text without its layout: `tym format` and
  /// changes of blank lines or line breaks in free text do not change it.
  pub fn fingerprint(&self) -> String {
    fingerprint(&canonical(&self.text))
  }

  pub fn examples_fingerprint(&self) -> Option<String> {
    self
      .examples_text
      .as_deref()
      .map(|t| fingerprint(&example_lines(t.lines())))
  }

  /// Whether a recorded fingerprint is this section's, also as computed
  /// before the layout was ignored (`.tym/lock.tsv` of older builds).
  pub fn matches(&self, recorded: &str) -> bool {
    recorded == self.fingerprint() || recorded == fingerprint(&self.text)
  }

  /// As `matches`, for the fingerprint of the examples.
  pub fn examples_match(&self, recorded: &str) -> bool {
    let old = self.examples_text.as_deref().map(fingerprint);
    self.examples_fingerprint().as_deref() == Some(recorded)
      || old.as_deref() == Some(recorded)
  }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Spec {
  /// In the order of the files and of the lines.
  pub sections: Vec<Section>,
}

impl Spec {
  pub fn get(&self, path: &str) -> Option<&Section> {
    self.sections.iter().find(|s| s.path == path)
  }
}

/// SHA-256 of the text, first 16 hexadecimal characters.
pub fn fingerprint(text: &str) -> String {
  let digest = Sha256::digest(text.as_bytes());
  digest.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// Reads every `.ty` file under the specification folder.
pub fn load(
  root: &Path,
  config: &Config,
  warnings: &mut Vec<Problem>,
) -> Res<Spec> {
  let dir = root.join(&config.spec_dir);
  let mut files = Vec::new();
  if dir.is_dir() {
    collect(&dir, &mut files)?;
  }
  files.sort();
  if files.is_empty() {
    return Err(Fail::new(
      Outcome::SpecErrors,
      Problem::error(
        format!("{}/", config.spec_dir),
        "the specification is empty: no .ty file found",
        format!(
          "write the first section in {}/main.ty, or set spec.dir in tymaat.ini",
          config.spec_dir
        ),
      ),
    ));
  }
  let mut texts = Vec::new();
  for file in files {
    let label = file
      .strip_prefix(root)
      .unwrap_or(&file)
      .to_string_lossy()
      .replace('\\', "/");
    let text = fs::read_to_string(&file).map_err(|e| {
      Fail::system(&label, format!("cannot read the file: {e}"), "check it")
    })?;
    texts.push((label, text));
  }
  parse_files(&texts, warnings)
}

pub fn collect(dir: &Path, files: &mut Vec<std::path::PathBuf>) -> Res<()> {
  let entries = fs::read_dir(dir).map_err(|e| {
    Fail::system(
      dir.display().to_string(),
      format!("cannot read the folder: {e}"),
      "check its permissions",
    )
  })?;
  for entry in entries.flatten() {
    let path = entry.path();
    if path.is_dir() {
      collect(&path, files)?;
    } else if path.extension().is_some_and(|e| e == "ty") {
      files.push(path);
    }
  }
  Ok(())
}

/// Parses the given files, `(label, text)`, in the given order.
pub fn parse_files(
  files: &[(String, String)],
  warnings: &mut Vec<Problem>,
) -> Res<Spec> {
  let parsed = parse_all(files);
  warnings.extend(parsed.warnings);
  if parsed.errors.is_empty() {
    Ok(parsed.spec)
  } else {
    Err(Fail::many(Outcome::SpecErrors, parsed.errors))
  }
}

/// Every section that could be read, with the errors and warnings: the
/// language server needs the sections even when the files have errors.
pub struct Parsed {
  pub spec: Spec,
  pub errors: Vec<Problem>,
  pub warnings: Vec<Problem>,
}

/// Parses the given files, `(label, text)`, in the given order, without
/// stopping at the errors.
pub fn parse_all(files: &[(String, String)]) -> Parsed {
  let mut warnings = Vec::new();
  let mut errors = Vec::new();
  let mut sections: Vec<Section> = Vec::new();
  for (label, text) in files {
    parse_file(label, text, &mut sections, &mut errors);
  }
  if sections.is_empty() && errors.is_empty() {
    let place = files.first().map(|(l, _)| l.clone()).unwrap_or_default();
    errors.push(Problem::error(
      place,
      "the specification has no section",
      "start with a title such as [main] alone on a line",
    ));
  }
  // duplicates
  for i in 0..sections.len() {
    if let Some(first) =
      sections[..i].iter().find(|s| s.path == sections[i].path)
    {
      errors.push(Problem::error(
        sections[i].location(),
        format!(
          "section [{}] is already defined at {}",
          sections[i].path,
          first.location()
        ),
        "rename one of the two, or merge them",
      ));
    }
  }
  // references
  let paths: Vec<String> = sections.iter().map(|s| s.path.clone()).collect();
  for section in &mut sections {
    for reference in &mut section.references {
      let at = format!("{}:{}", section.file, reference.line);
      match resolve(&reference.written, &paths) {
        Resolved::One(target) => reference.target = target,
        Resolved::None => {
          let near =
            closest(&reference.written, paths.iter().map(String::as_str), 3);
          let fix = match near {
            Some(p) => format!("did you mean [[{p}]]?"),
            None => "write the path of an existing section".to_string(),
          };
          errors.push(Problem::error(
            at,
            format!("[[{}]] names no section", reference.written),
            fix,
          ));
        }
        Resolved::Many(all) => errors.push(Problem::error(
          at,
          format!("[[{}]] names more than one section", reference.written),
          format!(
            "write the full path: {}",
            all
              .iter()
              .map(|p| format!("[[{p}]]"))
              .collect::<Vec<_>>()
              .join(", ")
          ),
        )),
      }
    }
  }
  for section in &sections {
    if !section.has_text {
      warnings.push(Problem::warning(
        section.location(),
        format!("section [{}] has no text", section.path),
        "write what it must do on the lines after the title, or remove it",
      ));
    }
  }
  Parsed {
    spec: Spec { sections },
    errors,
    warnings,
  }
}

pub enum Resolved {
  One(String),
  None,
  Many(Vec<String>),
}

/// A reference names a section by its full path, or by a suffix made of
/// whole segments when only one section ends that way.
pub fn resolve(written: &str, paths: &[String]) -> Resolved {
  if paths.iter().any(|p| p == written) {
    return Resolved::One(written.to_string());
  }
  let suffix = format!(".{written}");
  let found: Vec<String> = paths
    .iter()
    .filter(|p| p.ends_with(&suffix))
    .cloned()
    .collect();
  match found.len() {
    0 => Resolved::None,
    1 => Resolved::One(found[0].clone()),
    _ => Resolved::Many(found),
  }
}

struct Open {
  section: Section,
  body: Vec<String>,
  examples: Vec<String>,
  in_examples: bool,
}

fn parse_file(
  label: &str,
  text: &str,
  sections: &mut Vec<Section>,
  errors: &mut Vec<Problem>,
) {
  let mut open: Option<Open> = None;
  for (index, raw) in text.lines().enumerate() {
    let number = index + 1;
    let at = format!("{label}:{number}");
    let line = raw.strip_suffix('\r').unwrap_or(raw).trim_end();
    if is_comment(line) {
      continue;
    }

    match title(line) {
      Title::Valid(path) => {
        if let Some(done) = open.take() {
          sections.push(finish(done));
        }
        open = Some(Open {
          section: Section {
            path,
            file: label.to_string(),
            line: number,
            text: String::new(),
            examples_text: None,
            references: Vec::new(),
            has_text: false,
          },
          body: vec![line.to_string()],
          examples: Vec::new(),
          in_examples: false,
        });
        continue;
      }
      Title::Invalid(reason) => {
        errors.push(Problem::error(
          at,
          format!("invalid section title {line}: {reason}"),
          "use letters, digits, - and _, with segments separated by . and \
           starting with a letter, as in [errors.missing-url]",
        ));
        continue;
      }
      Title::Text => {}
    }

    if let Some(part) = part_marker(line) {
      let Some(current) = open.as_mut() else {
        errors.push(Problem::error(
          at,
          format!("{line} outside any section"),
          "put a section title such as [main] before it",
        ));
        continue;
      };
      current.in_examples = part == "examples";
      if current.in_examples && !current.examples.is_empty() {
        current.examples.push(String::new());
      }
      current.body.push(line.to_string());
      continue;
    }

    let Some(current) = open.as_mut() else {
      if !line.is_empty() {
        errors.push(Problem::error(
          at,
          "text before the first section",
          "put a section title such as [main] on a line before it",
        ));
      }
      continue;
    };
    current.body.push(line.to_string());
    if current.in_examples {
      current.examples.push(line.to_string());
    }
    if !line.is_empty() {
      current.section.has_text = true;
      for written in references(line) {
        current.section.references.push(Reference {
          written: written.clone(),
          target: written,
          line: number,
        });
      }
    }
  }
  if let Some(done) = open.take() {
    sections.push(finish(done));
  }
}

fn finish(open: Open) -> Section {
  let mut section = open.section;
  section.text = join_trimmed(&open.body);
  let examples = join_trimmed(&open.examples);
  if !examples.is_empty() {
    section.examples_text = Some(examples);
  }
  section
}

/// Joins the lines with `\n`, without blank lines at the start and the end,
/// ending with `\n`. Empty input gives an empty string.
fn join_trimmed(lines: &[String]) -> String {
  let start = lines.iter().position(|l| !l.is_empty());
  let end = lines.iter().rposition(|l| !l.is_empty());
  match (start, end) {
    (Some(s), Some(e)) => {
      let mut text = lines[s..=e].join("\n");
      text.push('\n');
      text
    }
    _ => String::new(),
  }
}

pub enum Title {
  Valid(String),
  Invalid(&'static str),
  Text,
}

/// A title is a line with only `[path]` on it.
pub fn title(line: &str) -> Title {
  let Some(inner) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']'))
  else {
    return Title::Text;
  };
  if inner.starts_with('[') || inner.ends_with(']') {
    return Title::Text;
  }
  // Only lines that look like a path are titles: data such as ["a", 1]
  // or [1, 2] stays text.
  let looks_like_path = !inner.is_empty()
    && inner
      .chars()
      .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_');
  if !looks_like_path {
    return Title::Text;
  }
  match check_path(inner) {
    Ok(()) => Title::Valid(inner.to_string()),
    Err(reason) => Title::Invalid(reason),
  }
}

/// Checks `word(.word)*`, where a word starts with a letter and is made of
/// ASCII letters, digits, `-` and `_`.
pub fn check_path(path: &str) -> Result<(), &'static str> {
  for segment in path.split('.') {
    let Some(first) = segment.chars().next() else {
      return Err("a segment is empty");
    };
    if !first.is_ascii_alphabetic() {
      return Err("every segment must start with a letter");
    }
    if !segment
      .chars()
      .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
      return Err("only letters, digits, - and _ are allowed");
    }
  }
  Ok(())
}

/// `--- name` or `---` alone: returns the name, empty for `---`.
/// Whether the line is a comment of the author: `;` as its first character.
/// A comment is for human readers only: it is not part of any section, of
/// its fingerprint or of what the agent reads as specification.
pub fn is_comment(line: &str) -> bool {
  line.starts_with(';')
}

pub fn part_marker(line: &str) -> Option<&str> {
  let rest = line.strip_prefix("---")?.trim();
  if rest.is_empty() {
    return Some("");
  }
  let mut chars = rest.chars();
  let first = chars.next()?;
  let valid = first.is_ascii_alphabetic()
    && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
  valid.then_some(rest)
}

/// The valid paths written as `[[path]]` in a line; other `[[...]]` are text.
fn references(line: &str) -> Vec<String> {
  reference_spans(line).into_iter().map(|r| r.2).collect()
}

/// The valid `[[path]]` of a line: byte start, byte end after `]]`, path.
pub fn reference_spans(line: &str) -> Vec<(usize, usize, String)> {
  let mut found = Vec::new();
  let mut from = 0;
  while let Some(start) = line[from..].find("[[").map(|s| s + from) {
    let after = start + 2;
    let Some(end) = line[after..].find("]]").map(|e| e + after) else {
      break;
    };
    let inner = &line[after..end];
    if !inner.contains('[') && check_path(inner).is_ok() {
      found.push((start, end + 2, inner.to_string()));
    }
    from = end + 2;
  }
  found
}

/// The text of a section without its layout: the words of free text joined
/// by one space between titles and parts, `---` lines as `tym format`
/// writes them, the lines of a part without blank lines at its ends and with
/// at most one blank line in a row.
pub fn canonical(text: &str) -> String {
  let mut out: Vec<String> = Vec::new();
  let mut words: Vec<&str> = Vec::new();
  let mut part: Vec<&str> = Vec::new();
  let mut in_part = false;
  let mut examples = false;
  let flush = |out: &mut Vec<String>,
               words: &mut Vec<&str>,
               part: &mut Vec<&str>,
               examples: bool| {
    if !words.is_empty() {
      out.push(words.join(" "));
      words.clear();
    }
    let lines = if examples {
      example_lines(part.iter().copied())
    } else if crate::format::bracket_depths(part).is_some() {
      // indented by tym format: the indentation does not count
      collapse_blanks(part.iter().map(|l| l.trim_start()))
    } else {
      collapse_blanks(part.iter().copied())
    };
    if !lines.is_empty() {
      out.push(lines.trim_end_matches('\n').to_string());
    }
    part.clear();
  };
  for raw in text.lines() {
    let line = raw.strip_suffix('\r').unwrap_or(raw).trim_end();
    if let Title::Valid(_) = title(line) {
      flush(&mut out, &mut words, &mut part, examples);
      in_part = false;
      examples = false;
      out.push(line.to_string());
    } else if let Some(name) = part_marker(line) {
      flush(&mut out, &mut words, &mut part, examples);
      in_part = !name.is_empty();
      examples = name == "examples";
      out.push(crate::format::marker(name));
    } else if in_part {
      part.push(line);
    } else {
      words.extend(line.split_whitespace());
    }
  }
  flush(&mut out, &mut words, &mut part, examples);
  out.join("\n")
}

/// Lines without trailing blanks, without blank lines at both ends, with at
/// most one blank line in a row; joined with `\n`, ending with `\n`, or
/// empty.
fn collapse_blanks<'a>(lines: impl Iterator<Item = &'a str>) -> String {
  let mut out: Vec<&str> = Vec::new();
  for line in lines {
    let line = line.trim_end();
    if line.is_empty() && out.last().is_none_or(|l| l.is_empty()) {
      continue;
    }
    out.push(line);
  }
  while out.last().is_some_and(|l| l.is_empty()) {
    out.pop();
  }
  if out.is_empty() {
    return String::new();
  }
  let mut text = out.join("\n");
  text.push('\n');
  text
}

/// The lines of an `--- examples` part without layout: an indented line
/// continues the line above, words are separated by one space, at most one
/// blank line in a row and none at the ends. Joined with `\n`, ending with
/// `\n`, or empty.
fn example_lines<'a>(lines: impl Iterator<Item = &'a str>) -> String {
  let mut out: Vec<String> = Vec::new();
  for line in lines {
    let line = line.trim_end();
    if line.trim().is_empty() {
      if out.last().is_some_and(|l| !l.is_empty()) {
        out.push(String::new());
      }
      continue;
    }
    let words = line.split_whitespace().collect::<Vec<_>>().join(" ");
    let continues = line.starts_with([' ', '\t'])
      && out.last().is_some_and(|l| !l.is_empty());
    match out.last_mut() {
      Some(last) if continues => {
        last.push(' ');
        last.push_str(&words);
      }
      _ => out.push(words),
    }
  }
  while out.last().is_some_and(|l| l.is_empty()) {
    out.pop();
  }
  if out.is_empty() {
    return String::new();
  }
  let mut text = out.join("\n");
  text.push('\n');
  text
}

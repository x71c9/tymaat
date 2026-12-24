//! The final reply of the agent: lines that start with a prefix.
//!
//! ```text
//! CONTRADICTION: spec/main.ty:3 | spec/main.ty:6 | <what they say>
//! CHANGE [section]: <what changed>
//! FILES [section]: src/a.ts, src/b.ts
//! TO-SPECIFY: <a point the author should write>
//! TEST-COMMAND: <command>
//! RUN [run.name]: <command>
//! WHY [section]: <why tym propose changed it>
//! NOT-COVERED: <what the changes of tym propose leave out, or none>
//! ```

use std::collections::BTreeSet;

use crate::outcome::Problem;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Contradiction {
  pub first: String,
  pub second: String,
  pub what: String,
}

#[derive(
  Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize,
)]
pub struct Reply {
  pub contradictions: Vec<Contradiction>,
  pub changes: Vec<(String, String)>,
  pub files: Vec<(String, Vec<String>)>,
  pub to_specify: Vec<String>,
  pub test_command: Option<String>,
  /// The commands of the sections under `[run]`, run by `tym run`.
  #[serde(default)]
  pub run: Vec<(String, String)>,
  /// The command that installs the dependencies; `Some("")` for `none`.
  #[serde(default)]
  pub dependencies_command: Option<String>,
  /// The files that list the dependencies, relative to the folder of the
  /// code.
  #[serde(default)]
  pub dependencies_files: Option<Vec<String>>,
  /// Why `tym propose` changed each section, `(section, reason)`.
  #[serde(default)]
  pub why: Vec<(String, String)>,
  /// What the changes of `tym propose` leave out; `None` for `none`.
  #[serde(default)]
  pub not_covered: Option<String>,
}

impl Reply {
  /// Sections that declare `file` in their `FILES` lines.
  pub fn owners(&self, file: &str) -> Vec<&str> {
    let mut owners: Vec<&str> = self
      .files
      .iter()
      .filter(|(_, files)| files.iter().any(|f| f == file))
      .map(|(s, _)| s.as_str())
      .collect();
    owners.sort();
    owners.dedup();
    owners
  }
}

/// Parses the reply; lines naming a section not in `sections` are dropped
/// with a warning.
pub fn parse(
  text: &str,
  sections: &[&str],
  warnings: &mut Vec<Problem>,
) -> Reply {
  let mut reply = Reply::default();
  let mut seen: BTreeSet<String> = BTreeSet::new();
  for raw in text.lines() {
    let line = raw
      .trim()
      .trim_start_matches(['-', '*', ' ', '`'])
      .trim_end_matches('`')
      .trim();
    if line.is_empty() || !seen.insert(line.to_string()) {
      continue;
    }
    if let Some(rest) = line.strip_prefix("CONTRADICTION:") {
      let parts: Vec<&str> = rest.splitn(3, '|').map(str::trim).collect();
      if let [first, second, what] = parts.as_slice() {
        reply.contradictions.push(Contradiction {
          first: first.to_string(),
          second: second.to_string(),
          what: what.to_string(),
        });
      }
    } else if let Some(rest) = line.strip_prefix("NOT-COVERED:") {
      let text = rest.trim();
      if !text.is_empty() && !text.eq_ignore_ascii_case("none") {
        reply.not_covered = Some(text.to_string());
      }
    } else if let Some((section, text)) = why(line) {
      // the section may be new: not checked against the specification
      reply.why.retain(|(s, _)| s != section);
      reply.why.push((section.to_string(), text.to_string()));
    } else if let Some(rest) = line.strip_prefix("TO-SPECIFY:") {
      reply.to_specify.push(rest.trim().to_string());
    } else if let Some(rest) = line.strip_prefix("DEPENDENCIES-COMMAND:") {
      let command = rest.trim().trim_matches('`').trim();
      if command.eq_ignore_ascii_case(crate::config::NO_DEPENDENCIES) {
        reply.dependencies_command = Some(String::new());
      } else if !command.is_empty() {
        reply.dependencies_command = Some(command.to_string());
      }
    } else if let Some(rest) = line.strip_prefix("DEPENDENCIES-FILES:") {
      let files = crate::config::split_files(rest);
      if !files.is_empty() {
        reply.dependencies_files = Some(files);
      }
    } else if let Some(rest) = line.strip_prefix("TEST-COMMAND:") {
      let command = rest.trim().trim_matches('`').trim();
      if !command.is_empty() {
        reply.test_command = Some(command.to_string());
      }
    } else if let Some((prefix, section, rest)) = sectioned(line) {
      if !sections.contains(&section) {
        warnings.push(Problem::warning(
          "agent reply",
          format!("{prefix} line for an unknown section [{section}], ignored"),
          "",
        ));
        continue;
      }
      match prefix {
        "CHANGE" => reply.changes.push((section.into(), rest.into())),
        "RUN" => {
          let command = rest.trim_matches('`').trim();
          if !section.starts_with(RUN_PREFIX) {
            warnings.push(Problem::warning(
              "agent reply",
              format!(
                "RUN line for [{section}], which is not a section under \
                 [run], ignored"
              ),
              "",
            ));
          } else if !command.is_empty() {
            reply.run.retain(|(s, _)| s != section);
            reply.run.push((section.into(), command.into()));
          }
        }
        _ => {
          let files: Vec<String> = rest
            .split(',')
            .map(|f| f.trim().trim_matches('`').trim().trim_start_matches("./"))
            .filter(|f| !f.is_empty())
            .map(str::to_string)
            .collect();
          match reply.files.iter_mut().find(|(s, _)| s == section) {
            Some((_, list)) => {
              for f in files {
                if !list.contains(&f) {
                  list.push(f);
                }
              }
            }
            None => reply.files.push((section.into(), files)),
          }
        }
      }
    }
  }
  reply
}

/// The sections run by `tym run`: `[run.deploy]` is `tym run deploy`.
pub const RUN_PREFIX: &str = "run.";

/// `WHY [path]: text`.
fn why(line: &str) -> Option<(&str, &str)> {
  let rest = line.strip_prefix("WHY")?.trim_start().strip_prefix('[')?;
  let (section, rest) = rest.split_once(']')?;
  let rest = rest.trim_start().strip_prefix(':')?;
  Some((section.trim(), rest.trim()))
}

/// `CHANGE [path]: text`, `FILES [path]: text` or `RUN [path]: command`.
fn sectioned(line: &str) -> Option<(&'static str, &str, &str)> {
  for prefix in ["CHANGE", "FILES", "RUN"] {
    let Some(rest) = line.strip_prefix(prefix) else {
      continue;
    };
    let rest = rest.trim_start().strip_prefix('[')?;
    let (section, rest) = rest.split_once(']')?;
    let rest = rest.trim_start().strip_prefix(':')?;
    return Some((prefix, section.trim(), rest.trim()));
  }
  None
}

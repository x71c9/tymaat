//! Completion of the command line in bash, zsh and fish.
//!
//! The shell runs `tym` itself while a command is typed, with the variable
//! [`VAR`] set: so the values of the project (names of `tym run`, builds,
//! kept branches, `.ty` files) come from the project of the current folder.
//! `tym completion <shell>` prints the lines that register this with the
//! shell, for both names of the binary; they call the binary from `PATH`,
//! so they stay valid when it moves or is upgraded.

use std::io::Write;
use std::path::Path;

use clap_complete::engine::CompletionCandidate;
use clap_complete::env::Shells;

use crate::commands::{check, run};
use crate::gitops;
use crate::outcome::{Fail, Outcome, Res};
use crate::state;

/// The variable that asks the binary for completions instead of running.
pub const VAR: &str = "TYM_COMPLETE";

/// The shells with a completion.
pub const SHELLS: [&str; 3] = ["bash", "zsh", "fish"];

/// The names of the binary: the same program, installed twice.
pub const NAMES: [&str; 2] = ["tym", "tymaat"];

fn write_failed(e: std::io::Error) -> Fail {
  Fail::system(
    "standard output",
    format!("cannot write the completion: {e}"),
    "retry, or write it to a file: tym completion bash > tym.bash",
  )
}

/// The registration of the completion for `shell`, for both names of the
/// binary.
pub fn registration(shell: &str) -> Res<String> {
  let shells = Shells::builtins();
  let Some(completer) = shells.completer(shell) else {
    return Err(Fail::usage(
      shell,
      "no completion for this shell",
      "use bash, zsh or fish",
    ));
  };
  let mut text = String::new();
  for name in NAMES {
    let mut buf = Vec::new();
    completer
      .write_registration(VAR, name, name, name, &mut buf)
      .map_err(write_failed)?;
    text.push_str(&String::from_utf8_lossy(&buf));
  }
  if shell == "zsh" {
    // one header for both names: the file is found by either of them
    let body: Vec<&str> = text
      .lines()
      .filter(|l| !l.starts_with("#compdef "))
      .collect();
    text = format!("#compdef {}\n{}\n", NAMES.join(" "), body.join("\n"));
  }
  Ok(text)
}

/// Writes the registration of the completion for `shell`.
pub fn write(shell: &str, out: &mut dyn Write) -> Res<Outcome> {
  let text = registration(shell)?;
  out.write_all(text.as_bytes()).map_err(write_failed)?;
  Ok(Outcome::Ok)
}

fn here() -> Option<std::path::PathBuf> {
  std::env::current_dir().ok()
}

/// The names of the commands of the project, with the first line of their
/// section.
pub fn run_names() -> Vec<CompletionCandidate> {
  let Some(dir) = here() else {
    return Vec::new();
  };
  let mut warnings = Vec::new();
  let Ok(project) = check::load(&dir, &mut warnings) else {
    return Vec::new();
  };
  let commands = state::read_commands(&project.config.root, &mut warnings)
    .unwrap_or_default();
  run::entries(&project.spec, &commands, &[])
    .into_iter()
    .map(|e| {
      let help = (!e.summary.is_empty()).then(|| e.summary.into());
      CompletionCandidate::new(e.name).help(help)
    })
    .collect()
}

/// The times of the builds, the latest first, with their sections.
pub fn builds() -> Vec<CompletionCandidate> {
  let Some(dir) = here() else {
    return Vec::new();
  };
  builds_in(&dir)
}

/// The builds of the repository of `dir`, as found in the subjects of the
/// build commits of the current branch and of the kept builds.
pub fn builds_in(dir: &Path) -> Vec<CompletionCandidate> {
  let Ok(root) = gitops::toplevel(dir) else {
    return Vec::new();
  };
  let mut subjects: Vec<String> = Vec::new();
  if gitops::has_commit(&root)
    && let Ok(log) = gitops::git(&root, &["log", "--format=%s", "HEAD"])
  {
    subjects.extend(log.lines().map(str::to_string));
  }
  for branch in gitops::build_branches(&root).unwrap_or_default() {
    if let Ok(s) = gitops::git(&root, &["log", "-1", "--format=%s", &branch]) {
      subjects.push(s);
    }
  }
  let mut found: Vec<(String, String)> = Vec::new();
  for subject in subjects {
    let Some(rest) = subject.strip_prefix("tym build ") else {
      continue;
    };
    let (stamp, sections) = match rest.split_once(':') {
      Some((s, t)) => (s.trim().to_string(), t.trim().to_string()),
      None => (rest.trim().to_string(), String::new()),
    };
    if stamp.is_empty() || found.iter().any(|(s, _)| *s == stamp) {
      continue;
    }
    found.push((stamp, sections));
  }
  found.sort_by(|a, b| b.0.cmp(&a.0));
  found
    .into_iter()
    .enumerate()
    .map(|(i, (stamp, sections))| {
      let help = (!sections.is_empty()).then(|| sections.into());
      CompletionCandidate::new(stamp)
        .help(help)
        .display_order(Some(i))
    })
    .collect()
}

/// The branches of the kept builds.
pub fn kept_branches() -> Vec<CompletionCandidate> {
  let Some(dir) = here() else {
    return Vec::new();
  };
  let Ok(root) = gitops::toplevel(&dir) else {
    return Vec::new();
  };
  gitops::build_branches(&root)
    .unwrap_or_default()
    .into_iter()
    .map(CompletionCandidate::new)
    .collect()
}

/// The `.ty` files of the specification, relative to the current folder.
pub fn spec_files() -> Vec<CompletionCandidate> {
  let Some(dir) = here() else {
    return Vec::new();
  };
  let mut warnings = Vec::new();
  let Ok(project) = check::load(&dir, &mut warnings) else {
    return Vec::new();
  };
  let mut files = Vec::new();
  let spec_dir = project.config.root.join(&project.config.spec_dir);
  if crate::spec::collect(&spec_dir, &mut files).is_err() {
    return Vec::new();
  }
  files.sort();
  files
    .into_iter()
    .map(|f| CompletionCandidate::new(relative(&f, &dir)))
    .collect()
}

/// `path` relative to `from` when it is inside it, otherwise as it is.
fn relative(path: &Path, from: &Path) -> String {
  match path.strip_prefix(from) {
    Ok(rest) => rest.to_string_lossy().into_owned(),
    Err(_) => path.to_string_lossy().into_owned(),
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn every_shell_registers_both_names_from_path() {
    for shell in SHELLS {
      let text = registration(shell).unwrap();
      assert!(text.contains(VAR), "{shell}: {text}");
      assert!(text.contains("tymaat"), "{shell}: {text}");
      assert!(!text.contains("/bin/"), "{shell}: {text}");
    }
  }

  #[test]
  fn zsh_has_one_header_for_both_names() {
    let text = registration("zsh").unwrap();
    assert!(text.starts_with("#compdef tym tymaat\n"), "{text}");
    assert_eq!(text.matches("#compdef").count(), 1, "{text}");
  }

  #[test]
  fn an_unknown_shell_is_a_usage_error() {
    let fail = registration("sh").unwrap_err();
    assert_eq!(fail.outcome, Outcome::Usage);
  }
}

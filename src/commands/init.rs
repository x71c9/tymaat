//! `tym init`: prepares a project. Never overwrites a file, never commits;
//! at most it adds `[title]` on top of a `spec/main.ty` without one.
//!
//! In a terminal it asks, in order: whether to create the git repository,
//! the title of the project (when no `.ty` file has a `[title]`), the
//! language of the decisions and the folder of the code. Each
//! question shows its default in brackets, taken with Enter; `--yes` takes
//! every default without asking. The test command is not asked: the agent
//! proposes it at the first build.

use std::fs;
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};

use crate::config;
use crate::gitops;
use crate::outcome::{Fail, Outcome, Res};
use crate::report::{self, GOOD, HEADING, NOTE};

/// The language of the decisions when the author does not choose one.
pub const DEFAULT_LANGUAGE: &str = "English";

/// The folder of the code when the author does not choose one.
pub const DEFAULT_CODE_DIR: &str = "code";

/// What `tym init` can receive from the command line.
#[derive(Debug, Default, Clone)]
pub struct Answers {
  /// Take every default without asking.
  pub yes: bool,
  pub title: Option<String>,
  pub language: Option<String>,
  pub code_dir: Option<String>,
  pub test_command: Option<String>,
}

/// Asks one question on standard error: the explanation, then
/// `Question [default]: `. Returns the trimmed answer, empty for Enter.
fn ask(question: &str, explain: &str, default: &str) -> String {
  let width = report::width();
  let body = explain
    .lines()
    .map(|l| report::wrap(l, 0, 0, width))
    .collect::<Vec<_>>()
    .join("\n");
  crate::errln!("\n{NOTE}{body}{NOTE:#}");
  anstream::eprint!("{HEADING}{question}{HEADING:#} [{default}]: ");
  let _ = std::io::stderr().flush();
  let mut line = String::new();
  let _ = std::io::stdin().lock().read_line(&mut line);
  line.trim().to_string()
}

fn yes_no(question: &str, explain: &str) -> bool {
  let mut chars = explain.chars();
  let explain = match chars.next() {
    Some(first) => first.to_uppercase().chain(chars).collect(),
    None => String::new(),
  };
  let answer = ask(question, &explain, "Y/n");
  !matches!(answer.to_lowercase().as_str(), "n" | "no")
}

/// Finds the repository whose root is `dir`, or creates it.
fn repository(
  dir: &Path,
  interactive: bool,
  yes: bool,
) -> Res<(PathBuf, bool)> {
  let here = dir.canonicalize().unwrap_or(dir.to_path_buf());
  let (explain, nested) = match gitops::toplevel(dir) {
    Ok(root) => {
      let top = root.canonicalize().unwrap_or(root.clone());
      if here == top {
        return Ok((root, false));
      }
      (
        format!(
          "this folder is inside the git repository {}, and a repository \
           holds one project. A new repository in this folder keeps the \
           project apart.",
          top.display()
        ),
        Some(top),
      )
    }
    Err(fail) if fail.outcome == Outcome::Usage => (
      "this folder is not in a git repository; tym needs one for its \
       branches and commits."
        .to_string(),
      None,
    ),
    Err(fail) => return Err(fail),
  };
  let create = if interactive {
    yes_no("Create a git repository here?", &explain)
  } else {
    // without a terminal: a repository where there is none, or with --yes
    yes || nested.is_none()
  };
  if !create {
    let (what, fix) = match &nested {
      Some(top) => (
        format!(
          "this folder is inside the git repository {}, and a repository \
           holds one project",
          top.display()
        ),
        format!(
          "run tym init in {}, or tym init --yes to create a repository here",
          top.display()
        ),
      ),
      None => (
        "no git repository for the project".to_string(),
        "run git init, or tym init again and accept".to_string(),
      ),
    };
    return Err(Fail::usage(dir.display().to_string(), what, fix));
  }
  gitops::git(dir, &["init", "-q"])?;
  Ok((dir.to_path_buf(), true))
}

/// Provisional address of the documentation of every key of `tymaat.ini`.
pub const INI_DOCS: &str =
  "https://github.com/x71c9/tymaat/blob/master/docs/tymaat-ini.md";

/// The comment at the top of `tymaat.ini`: where every key is documented.
fn ini_guide() -> String {
  format!(
    "; tymaat.ini: the configuration of tym.\n\
     ; Every key, with its default and what it does:\n\
     ; {INI_DOCS}\n"
  )
}

/// `tymaat.ini` as `tym init` writes it: the guide, then only the values
/// chosen at init, without comments.
fn ini_text(
  command: Option<&str>,
  code: Option<&str>,
  language: Option<&str>,
) -> String {
  let mut text = ini_guide();
  if let Some(c) = command {
    text.push_str(&format!("\n[test]\ncommand = {c}\n"));
  }
  if let Some(c) = code {
    text.push_str(&format!("\n[code]\ndir = {c}\n"));
  }
  if let Some(l) = language {
    text.push_str(&format!("\n[agent]\nlanguage = {l}\n"));
  }
  text.push_str("\n[build]\nscope = minimal\n");
  text
}

/// The folder of the code as answered: `None` for the root (`.`), an error
/// for a path outside the repository.
fn code_answer(answer: &str) -> Result<Option<String>, String> {
  let dir = answer.trim().trim_end_matches('/');
  if dir.starts_with('/') || dir.split('/').any(|p| p == "..") {
    return Err(format!(
      "{answer} is outside the repository: give a folder relative to the \
       root, or . for the root"
    ));
  }
  Ok((!dir.is_empty() && dir != ".").then(|| dir.to_string()))
}

/// Whether a `.ty` file under `spec` has a `[title]` section.
fn has_title(spec: &Path) -> bool {
  let mut files = Vec::new();
  if crate::spec::collect(spec, &mut files).is_err() {
    return false;
  }
  files.iter().any(|f| {
    fs::read_to_string(f)
      .unwrap_or_default()
      .lines()
      .any(|l| l.trim() == "[title]")
  })
}

fn main_ty(title: &str) -> String {
  format!(
    "[title]\n{title}\n\n[main]\n\
     Replace this line with what the project does, in any language.\n"
  )
}

fn folder_name(root: &Path) -> String {
  root
    .canonicalize()
    .unwrap_or(root.to_path_buf())
    .file_name()
    .map(|n| n.to_string_lossy().to_string())
    .unwrap_or_else(|| "project".into())
}

pub fn run(dir: &Path, answers: Answers) -> Res<Outcome> {
  let interactive = std::io::stdin().is_terminal() && !answers.yes;
  let mut done: Vec<String> = Vec::new();
  let mut kept: Vec<String> = Vec::new();

  let (root, created) = repository(dir, interactive, answers.yes)?;
  if created {
    done.push("git repository".into());
  }
  let write = |name: &str, text: &str| -> Res<()> {
    let path = root.join(name);
    if let Some(parent) = path.parent() {
      fs::create_dir_all(parent).map_err(|e| {
        Fail::system(name, format!("cannot create the folder: {e}"), "")
      })?;
    }
    fs::write(&path, text).map_err(|e| {
      Fail::system(name, format!("cannot write the file: {e}"), "")
    })
  };

  // title: asked when no .ty file has a [title] section
  let spec_dir = if root.join(config::FILE).exists() {
    config::load(&root, &mut Vec::new())
      .map(|c| c.spec_dir)
      .unwrap_or_else(|_| "spec".into())
  } else {
    "spec".into()
  };
  let spec = root.join(&spec_dir);
  let title = if has_title(&spec) {
    None
  } else {
    let folder = folder_name(&root);
    Some(match answers.title.clone() {
      Some(t) if !t.trim().is_empty() => t.trim().to_string(),
      _ if interactive => {
        let t = ask(
          "Title",
          &format!(
            "The name of the project, written in {spec_dir}/main.ty under \
             [title]."
          ),
          &folder,
        );
        if t.is_empty() { folder } else { t }
      }
      _ => folder,
    })
  };

  // language and folder of the code; the test command only from
  // --test-command
  if root.join(config::FILE).exists() {
    kept.push(config::FILE.into());
  } else {
    let language = match answers.language.clone() {
      Some(l) if !l.trim().is_empty() => Some(l.trim().to_string()),
      Some(_) => None,
      None if interactive => {
        let l = ask(
          "Language",
          "The language of the decisions and of the summary of the agent.\n\
           Any language can be written: English, Italiano, Deutsch...",
          DEFAULT_LANGUAGE,
        );
        Some(if l.is_empty() {
          DEFAULT_LANGUAGE.to_string()
        } else {
          l
        })
      }
      None => Some(DEFAULT_LANGUAGE.to_string()),
    };
    let code = match answers.code_dir.clone() {
      Some(c) => code_answer(&c).map_err(|why| {
        Fail::usage("--code-dir", why, "for example --code-dir code")
      })?,
      None if interactive => loop {
        let c = ask(
          "Code folder",
          "The folder of the code, the tests and the files of the tools, \
           written by the agent.\nA dot (.) keeps them in the root of the \
           repository.",
          DEFAULT_CODE_DIR,
        );
        let c = if c.is_empty() {
          DEFAULT_CODE_DIR.to_string()
        } else {
          c
        };
        match code_answer(&c) {
          Ok(code) => break code,
          Err(why) => crate::errln!("{NOTE}{why}{NOTE:#}"),
        }
      },
      None => Some(DEFAULT_CODE_DIR.to_string()),
    };
    let command = answers
      .test_command
      .clone()
      .map(|c| c.trim().to_string())
      .filter(|c| !c.is_empty());
    write(
      config::FILE,
      &ini_text(command.as_deref(), code.as_deref(), language.as_deref()),
    )?;
    let command = match &command {
      Some(c) => format!("test command: {c}"),
      None => "test command: proposed by the agent at the first build".into(),
    };
    let language = match &language {
      Some(l) => format!("language: {l}"),
      None => "language of the specification".into(),
    };
    let code = match &code {
      Some(c) => format!("code in {c}/"),
      None => "code in the root".into(),
    };
    done.push(format!("{} ({language}; {code}; {command})", config::FILE));
  }

  match &title {
    Some(t) => {
      let main = format!("{spec_dir}/main.ty");
      let path = root.join(&main);
      match fs::read_to_string(&path) {
        // a main.ty without a title: the title goes on top
        Ok(text) => {
          write(&main, &format!("[title]\n{t}\n\n{text}"))?;
          done.push(format!("{main} ([title] {t} added on top)"));
        }
        Err(_) => {
          let mut files = Vec::new();
          let empty = crate::spec::collect(&spec, &mut files).is_err()
            || files.is_empty();
          let text = if empty {
            main_ty(t)
          } else {
            format!("[title]\n{t}\n")
          };
          write(&main, &text)?;
          done.push(format!("{main} ([title] {t})"));
        }
      }
    }
    None => kept.push(format!("{spec_dir}/ (it has a [title])")),
  }

  // .gitignore: the folder of the test results
  let config = config::load(&root, &mut Vec::new())
    .unwrap_or_else(|_| config::Config::defaults(root.clone()));
  let entry = config.results_ignore();
  let ignore = root.join(".gitignore");
  let current = fs::read_to_string(&ignore).unwrap_or_default();
  let bare = entry.trim_matches('/');
  let listed = current.lines().any(|l| l.trim().trim_matches('/') == bare);
  if !listed {
    let mut text = current.clone();
    if !text.is_empty() && !text.ends_with('\n') {
      text.push('\n');
    }
    text.push_str(&entry);
    text.push('\n');
    write(".gitignore", &text)?;
    done.push(format!(".gitignore ({entry})"));
  }

  if interactive {
    crate::outln!();
  }
  for d in &done {
    report::line(&format!("{GOOD}created{GOOD:#}  {d}"));
  }
  for k in &kept {
    report::line(&format!("{NOTE}kept     {k} (already there){NOTE:#}"));
  }
  report::heading("Next");
  report::line("  1. write the specification in spec/*.ty");
  report::line("  2. tym check");
  report::line("  3. git add -A && git commit -m \"spec: first draft\"");
  if !crate::setup::done() {
    report::line(&format!(
      "{NOTE}tym setup installs the completion of the shell and the support \
       of the editors.{NOTE:#}"
    ));
  }
  report::next("tym build", "the agent builds every section");
  Ok(Outcome::Ok)
}

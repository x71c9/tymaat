//! The dependencies of the project in the repository of the author. The
//! agent installs them in the worktree of the build, which goes away when
//! the build is accepted; tym then runs, in the repository, the command the
//! agent gave in `[dependencies] command`, and again only when the files of
//! `[dependencies] files` change. tym knows nothing of languages or package
//! managers: the command and the files are the agent's.

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Instant;

use crate::config::{self, FILE};
use crate::gitops;
use crate::outcome::Problem;
use crate::report::{self, GOOD, NOTE};
use crate::testrun;

/// Most paths named when the command leaves files that git sees.
const SHOWN: usize = 3;

/// File in `.git/tym/` with the fingerprint of the files of the dependencies
/// at the last installation that worked. Deleting it installs again.
pub const FINGERPRINT: &str = "dependencies.fingerprint";

/// Fingerprint of the command and of the files that list the dependencies,
/// relative to the folder of the code; a missing file counts as missing.
/// `None` when no file is given: the command runs every time.
fn fingerprint(
  command: &str,
  workdir: &Path,
  files: &[String],
) -> Option<String> {
  if files.is_empty() {
    return None;
  }
  let mut text = format!("{command}\n");
  for file in files {
    let content = fs::read(workdir.join(file))
      .map(|bytes| crate::spec::fingerprint(&String::from_utf8_lossy(&bytes)))
      .unwrap_or_else(|_| "missing".to_string());
    text.push_str(&format!("{file} {content}\n"));
  }
  Some(crate::spec::fingerprint(&text))
}

/// Runs the command of the dependencies in the folder of the code, after a
/// build was accepted or checked out. Returns the problems to show: the
/// command failed, or it left files that git sees. Nothing happens when the
/// command is not given or is `none`.
pub fn install(root: &Path) -> Vec<Problem> {
  let mut problems = Vec::new();
  let Ok(config) = config::load(root, &mut problems) else {
    return problems;
  };
  let command = match config.dependencies_command.as_deref() {
    Some(command) if !command.trim().is_empty() => command.to_string(),
    _ => return problems,
  };
  let workdir = match &config.code_dir {
    Some(code) => root.join(code),
    None => root.to_path_buf(),
  };
  let place = config.code_prefix();
  let log = match gitops::log_dir(root) {
    Ok(dir) => dir.join("dependencies.log"),
    Err(fail) => return fail.problems,
  };
  // the files that list the dependencies, unchanged since the last
  // installation: nothing to do
  let print = fingerprint(&command, &workdir, &config.dependencies_files);
  let saved = log.with_file_name(FINGERPRINT);
  if let Some(print) = &print
    && fs::read_to_string(&saved).is_ok_and(|s| s.trim() == print)
  {
    report::line(&format!(
      "\n{NOTE}Dependencies unchanged: {} not run{NOTE:#}",
      config.dependencies_files.join(", ")
    ));
    return problems;
  }
  let width = report::width();
  let text = format!("installing the dependencies: {command}");
  report::line(&format!(
    "\n{NOTE}{}{NOTE:#}",
    report::wrap(&text, 0, 2, width)
  ));
  let started = Instant::now();
  let status = {
    let _ticker = report::Ticker::start("installing");
    let out = fs::File::create(&log);
    let err = out.as_ref().ok().and_then(|f| f.try_clone().ok());
    match (out, err) {
      (Ok(out), Some(err)) => Command::new("sh")
        .arg("-c")
        .arg(&command)
        .current_dir(&workdir)
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(err)
        .status()
        .ok(),
      _ => None,
    }
  };
  let seconds = started.elapsed().as_secs();
  let again = format!(
    "run it again{}: {command}, or change [dependencies] command in {FILE}",
    if place.is_empty() {
      String::new()
    } else {
      format!(" from {place}")
    }
  );
  match status {
    Some(status) if status.success() => {
      if let Some(print) = &print {
        let _ = fs::write(&saved, print);
      }
      report::line(&format!(
        "{GOOD}Dependencies installed{GOOD:#} {NOTE}({}){NOTE:#}",
        report::duration(seconds)
      ))
    }
    Some(status) => {
      let exit = status
        .code()
        .map(|c| format!("exit code {c}"))
        .unwrap_or_else(|| "stopped by a signal".to_string());
      let last = testrun::last_line(&log);
      let ends = if last.is_empty() {
        String::new()
      } else {
        format!(", and its output ends with: {last}")
      };
      problems.push(Problem::warning(
        "dependencies",
        format!(
          "the command of the dependencies failed ({exit}){ends}; the whole \
           output is in {}",
          log.display()
        ),
        again,
      ));
    }
    None => problems.push(Problem::warning(
      "dependencies",
      format!(
        "the command of the dependencies did not start: sh or the log {} \
         cannot be used",
        log.display()
      ),
      again,
    )),
  }
  // installed dependencies stay out of git
  if let Ok(left) = gitops::status(root)
    && !left.is_empty()
  {
    let mut names: Vec<String> =
      left.iter().take(SHOWN).map(|(_, p)| p.clone()).collect();
    if left.len() > SHOWN {
      names.push(format!("and {} more", left.len() - SHOWN));
    }
    problems.push(Problem::warning(
      "dependencies",
      format!(
        "after the command of the dependencies git sees these files: {}",
        names.join(", ")
      ),
      "add the folders of the dependencies to .gitignore and commit it",
    ));
  }
  problems
}

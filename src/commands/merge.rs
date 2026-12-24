//! `tym merge` and `tym discard`: close a kept build.

use std::path::Path;

use crate::commands::build::CHECKS_FAILED;
use crate::gitops;
use crate::outcome::{Fail, Outcome, Problem, Res};
use crate::report::{self, GOOD, NOTE};

/// The build to close: the one named, the current branch if it is a build,
/// or the only kept build.
pub fn pick(root: &Path, named: Option<&str>) -> Res<String> {
  if let Some(name) = named {
    if !gitops::is_build_branch(name) || !gitops::branch_exists(root, name) {
      return Err(Fail::usage(
        name,
        "no build branch with this name",
        "list the kept builds with: git branch --list 'tym/build-*'",
      ));
    }
    return Ok(name.to_string());
  }
  let current = gitops::current_branch(root)?;
  if gitops::is_build_branch(&current) {
    return Ok(current);
  }
  let kept = gitops::build_branches(root)?;
  match kept.as_slice() {
    [] => Err(Fail::usage(
      "tym",
      "no kept build",
      "tym build keeps a build when the answer is k or with --keep",
    )),
    [one] => Ok(one.clone()),
    many => Err(Fail::usage(
      "tym",
      format!("more than one kept build: {}", many.join(", ")),
      format!("name the one to close, for example: tym merge {}", many[0]),
    )),
  }
}

pub(crate) fn require_clean(root: &Path) -> Res<()> {
  if gitops::is_clean(root)? {
    Ok(())
  } else {
    Err(Fail::usage(
      root.display().to_string(),
      "there are uncommitted changes",
      "commit them first: git add -A && git commit",
    ))
  }
}

fn base_of(root: &Path, branch: &str) -> Res<String> {
  gitops::config_get(root, &format!("branch.{branch}.tymbase")).ok_or_else(
    || {
      Fail::usage(
        branch,
        "the build does not record the branch it started from",
        format!(
          "check out the branch to merge into and run git merge {branch}, \
           then git branch -D {branch}"
        ),
      )
    },
  )
}

pub fn merge(dir: &Path, named: Option<&str>, force: bool) -> Res<Outcome> {
  let root = gitops::toplevel(dir)?;
  require_clean(&root)?;
  let branch = pick(&root, named)?;
  let base = base_of(&root, &branch)?;
  let Some((commit, subject)) = gitops::build_commit(&root, &base, &branch)?
  else {
    return Err(Fail::usage(
      &branch,
      "interrupted or already merged: the branch has no tym build commit",
      format!("tym discard {branch}"),
    ));
  };
  let checks_failed = subject.ends_with(CHECKS_FAILED);
  if checks_failed && !force {
    return Err(Fail::usage(
      &branch,
      "the checks of this build failed: it cannot be accepted",
      format!(
        "discard it with tym discard {branch}, or merge it anyway with tym \
         merge --force {branch}"
      ),
    ));
  }
  if gitops::current_branch(&root)? != base {
    gitops::checkout(&root, &base)?;
  }
  let manual = gitops::commits_after(&root, &commit, &branch)?;
  if !manual.is_empty() {
    report::problems(&[Problem::warning(
      &branch,
      format!(
        "{} by hand after the build",
        report::plural(manual.len(), "commit", "commits")
      ),
      "the agent may undo them at the next build of the same sections: \
       write the rule in the specification, or cover it with a test",
    )]);
    for (line, files) in &manual {
      crate::errln!("    {line}");
      for f in files {
        crate::errln!("      {NOTE}file: {f}{NOTE:#}");
      }
    }
  }
  let message = if checks_failed {
    let body = gitops::git(&root, &["log", "-1", "--format=%b", &commit])?;
    Some(format!(
      "tym merge --force {branch}\n\nchecks failed in the build:\n{body}"
    ))
  } else {
    None
  };
  gitops::merge(&root, &branch, message.as_deref())?;
  gitops::delete_branch(&root, &branch)?;
  let short = gitops::git(&root, &["rev-parse", "--short", "HEAD"])?;
  let forced = if checks_failed {
    " despite the failed checks"
  } else {
    ""
  };
  report::line(&format!(
    "{GOOD}Accepted{forced}: {branch} is now in {base} ({short}).{GOOD:#}"
  ));
  report::problems(&crate::dependencies::install(&root));
  // the build ran the tests already; commits by hand were not tested
  if !manual.is_empty() {
    report::next("tym test", "to run all the tests with the commits by hand");
  }
  Ok(Outcome::Ok)
}

pub fn discard(dir: &Path, named: Option<&str>) -> Res<Outcome> {
  let root = gitops::toplevel(dir)?;
  require_clean(&root)?;
  let branch = pick(&root, named)?;
  if gitops::current_branch(&root)? == branch {
    let base = base_of(&root, &branch)?;
    gitops::checkout(&root, &base)?;
  }
  if let Some(worktree) = gitops::worktree_of(&root, &branch) {
    gitops::worktree_remove(&root, &worktree);
  }
  gitops::prune(&root);
  gitops::delete_branch(&root, &branch)?;
  let current = gitops::current_branch(&root)?;
  report::line(&format!(
    "Discarded: {branch}; the repository is on {current}."
  ));
  report::next(
    "tym build",
    "after making the specification clearer where the agent went wrong",
  );
  Ok(Outcome::Ok)
}

//! git operations, run through the `git` command.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::outcome::{Fail, Res};

/// Runs `git` in `dir` and returns its standard output, trimmed.
pub fn git(dir: &Path, args: &[&str]) -> Res<String> {
  Ok(git_raw(dir, args)?.trim().to_string())
}

/// The same, with the output as git writes it.
fn git_raw(dir: &Path, args: &[&str]) -> Res<String> {
  git_env(dir, args, &[])
}

/// `git_raw` with variables of the environment.
fn git_env(dir: &Path, args: &[&str], vars: &[(&str, &Path)]) -> Res<String> {
  let output = Command::new("git")
    .args(args)
    .current_dir(dir)
    .envs(vars.iter().copied())
    .output()
    .map_err(|e| {
      Fail::system(
        "",
        format!("cannot run git: {e}"),
        "install git and make sure it is on the PATH",
      )
    })?;
  if !output.status.success() {
    let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
    return Err(Fail::system(
      dir.display().to_string(),
      format!("git {} failed: {err}", args.join(" ")),
      "check the repository with git status",
    ));
  }
  Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

/// Root of the git repository that contains `dir`.
pub fn toplevel(dir: &Path) -> Res<PathBuf> {
  match git(dir, &["rev-parse", "--show-toplevel"]) {
    Ok(root) => Ok(PathBuf::from(root)),
    Err(fail) if fail.outcome == crate::outcome::Outcome::System => {
      let not_repo = fail
        .problems
        .first()
        .is_some_and(|p| p.what.contains("not a git repository"));
      if not_repo {
        Err(Fail::usage(
          dir.display().to_string(),
          "not inside a git repository",
          "run tym init here, or move to the folder of a tymaat project",
        ))
      } else {
        Err(fail)
      }
    }
    Err(fail) => Err(fail),
  }
}

/// Folder for the logs of `tym`: `tym/` inside the common git folder, so
/// that worktrees and the main checkout share it. Created if missing.
pub fn log_dir(dir: &Path) -> Res<PathBuf> {
  let common = git(
    dir,
    &["rev-parse", "--path-format=absolute", "--git-common-dir"],
  )?;
  let logs = PathBuf::from(common).join("tym");
  std::fs::create_dir_all(&logs).map_err(|e| {
    Fail::system(
      logs.display().to_string(),
      format!("cannot create the folder of the logs: {e}"),
      "check the permissions of the .git folder",
    )
  })?;
  Ok(logs)
}

/// Runs `git` and tells whether it succeeded, without failing.
pub fn git_ok(dir: &Path, args: &[&str]) -> bool {
  Command::new("git")
    .args(args)
    .current_dir(dir)
    .output()
    .is_ok_and(|o| o.status.success())
}

pub fn has_commit(dir: &Path) -> bool {
  git_ok(dir, &["rev-parse", "--verify", "-q", "HEAD"])
}

pub fn head(dir: &Path) -> Res<String> {
  git(dir, &["rev-parse", "HEAD"])
}

/// The current branch, also before the first commit; `HEAD` when
/// detached.
pub fn current_branch(dir: &Path) -> Res<String> {
  Ok(
    git(dir, &["symbolic-ref", "--short", "-q", "HEAD"])
      .unwrap_or_else(|_| "HEAD".into()),
  )
}

/// No uncommitted change, ignored files apart.
pub fn is_clean(dir: &Path) -> Res<bool> {
  Ok(git(dir, &["status", "--porcelain"])?.is_empty())
}

/// What happened to a path that is not committed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Touched {
  New,
  Modified,
  Deleted,
  /// Not merged: a conflict to resolve.
  Conflict,
}

/// Uncommitted changes, untracked files included, as `git status` lists
/// them: a new folder is one entry, with `/` at the end.
pub fn status(dir: &Path) -> Res<Vec<(Touched, String)>> {
  let raw = git_raw(dir, &["status", "--porcelain=v1", "-z", "--no-renames"])?;
  Ok(parse_status(&raw))
}

/// The entries of `git status --porcelain=v1 -z --no-renames`: two status
/// letters, a space and the path, each entry ended by NUL.
pub fn parse_status(raw: &str) -> Vec<(Touched, String)> {
  raw
    .split('\0')
    .filter_map(|entry| {
      let mut chars = entry.chars();
      let x = chars.next()?;
      let y = chars.next()?;
      let path = entry.get(3..)?;
      if path.is_empty() {
        return None;
      }
      let touched = match (x, y) {
        ('?', _) => Touched::New,
        ('U', _) | (_, 'U') | ('A', 'A') | ('D', 'D') => Touched::Conflict,
        ('A', _) | (_, 'A') => Touched::New,
        ('D', _) | (_, 'D') => Touched::Deleted,
        _ => Touched::Modified,
      };
      Some((touched, path.to_string()))
    })
    .collect()
}

/// The short hash of `HEAD`.
pub fn short_head(dir: &Path) -> Res<String> {
  git(dir, &["rev-parse", "--short", "HEAD"])
}

/// Takes every change out of the index again, the files stay as they are.
pub fn unstage(dir: &Path) {
  let _ = git(dir, &["reset", "-q"]);
}

pub fn config_get(dir: &Path, key: &str) -> Option<String> {
  git(dir, &["config", "--get", key])
    .ok()
    .filter(|v| !v.is_empty())
}

pub fn config_set(dir: &Path, key: &str, value: &str) -> Res<()> {
  git(dir, &["config", key, value]).map(|_| ())
}

pub const BUILD_PREFIX: &str = "tym/build-";

pub fn is_build_branch(branch: &str) -> bool {
  branch.starts_with(BUILD_PREFIX)
}

/// Every `tym/build-*` branch, the most recent first.
pub fn build_branches(dir: &Path) -> Res<Vec<String>> {
  let out = git(
    dir,
    &[
      "for-each-ref",
      "--sort=-refname",
      "--format=%(refname:short)",
      "refs/heads/tym/build-*",
    ],
  )?;
  Ok(out.lines().map(str::to_string).collect())
}

pub fn branch_exists(dir: &Path, branch: &str) -> bool {
  git_ok(
    dir,
    &[
      "rev-parse",
      "--verify",
      "-q",
      &format!("refs/heads/{branch}"),
    ],
  )
}

/// Creates `branch` at `commit` and checks it out in a new worktree.
pub fn worktree_add(
  dir: &Path,
  path: &Path,
  branch: &str,
  commit: &str,
) -> Res<()> {
  let path = path.to_string_lossy();
  git(dir, &["worktree", "add", "-q", "-b", branch, &path, commit]).map(|_| ())
}

/// Checks out `commit` in a new worktree without a branch: nothing of it is
/// ever committed (`tym propose`).
pub fn worktree_add_detached(dir: &Path, path: &Path, commit: &str) -> Res<()> {
  let path = path.to_string_lossy();
  git(dir, &["worktree", "add", "-q", "--detach", &path, commit]).map(|_| ())
}

/// The difference of the `.ty` files under `spec_dir` in `worktree` from its
/// commit, new files included, with no context line: one block per change,
/// changes closer than three lines in one block. The options are fixed, so
/// the configuration of git of the author does not change the output.
pub fn spec_diff(worktree: &Path, spec_dir: &str) -> Res<String> {
  git(worktree, &["add", "-A", "--", spec_dir])?;
  let pattern = format!("{spec_dir}/*.ty");
  git_raw(
    worktree,
    &[
      "diff",
      "--cached",
      "-U0",
      "--inter-hunk-context=2",
      "--no-color",
      "--no-ext-diff",
      "--no-renames",
      "--",
      &pattern,
    ],
  )
}

/// Removes a worktree if it is still there, then prunes stale entries.
pub fn worktree_remove(dir: &Path, path: &Path) {
  if path.exists() {
    let path = path.to_string_lossy();
    let _ = git(dir, &["worktree", "remove", "--force", &path]);
  }
  prune(dir);
}

/// Forgets worktrees whose folder no longer exists.
pub fn prune(dir: &Path) {
  let _ = git(dir, &["worktree", "prune"]);
}

/// The worktree where `branch` is checked out, if any.
pub fn worktree_of(dir: &Path, branch: &str) -> Option<PathBuf> {
  let list = git(dir, &["worktree", "list", "--porcelain"]).ok()?;
  let mut path: Option<PathBuf> = None;
  for line in list.lines() {
    if let Some(p) = line.strip_prefix("worktree ") {
      path = Some(PathBuf::from(p));
    } else if line == format!("branch refs/heads/{branch}") {
      return path;
    }
  }
  None
}

pub fn delete_branch(dir: &Path, branch: &str) -> Res<()> {
  git(dir, &["branch", "-q", "-D", branch]).map(|_| ())
}

pub fn checkout(dir: &Path, branch: &str) -> Res<()> {
  git(dir, &["checkout", "-q", branch]).map(|_| ())
}

/// Stages every change of the worktree and commits it.
pub fn commit_all(dir: &Path, message: &str) -> Res<()> {
  git(dir, &["add", "-A"])?;
  git(dir, &["commit", "-q", "--allow-empty", "-m", message]).map(|_| ())
}

/// Changes of the worktree against `from`, untracked files included:
/// `(status, path)` with status `A`, `M` or `D`.
pub fn diff_status(dir: &Path, from: &str) -> Res<Vec<(char, String)>> {
  git(dir, &["add", "-A"])?;
  let out = git(
    dir,
    &["diff", "--cached", "--name-status", "--no-renames", from],
  )?;
  Ok(
    out
      .lines()
      .filter_map(|l| {
        let (status, path) = l.split_once('\t')?;
        Some((status.chars().next()?, path.to_string()))
      })
      .collect(),
  )
}

/// Merges `branch` into the current branch: fast-forward when possible,
/// otherwise a merge commit. On conflicts the merge is aborted.
pub fn merge(dir: &Path, branch: &str, message: Option<&str>) -> Res<()> {
  if message.is_none() && git_ok(dir, &["merge", "-q", "--ff-only", branch]) {
    return Ok(());
  }
  let mut args = vec!["merge", "-q", "--no-ff", "--no-edit"];
  if let Some(m) = message {
    args.extend(["-m", m]);
  }
  args.push(branch);
  if git_ok(dir, &args) {
    return Ok(());
  }
  let conflicts = git(dir, &["diff", "--name-only", "--diff-filter=U"])
    .unwrap_or_default()
    .lines()
    .collect::<Vec<_>>()
    .join(", ");
  let _ = git(dir, &["merge", "--abort"]);
  Err(Fail::usage(
    branch,
    format!("the merge has conflicts in: {conflicts}; it was cancelled"),
    "the branch is kept: merge it with git merge, or discard it with \
     tym discard and build again",
  ))
}

/// Commits of `branch` after `commit`, with the files they touch.
pub fn commits_after(
  dir: &Path,
  commit: &str,
  branch: &str,
) -> Res<Vec<(String, Vec<String>)>> {
  let out = git(
    dir,
    &["log", "--format=%h %s", &format!("{commit}..{branch}")],
  )?;
  let mut commits = Vec::new();
  for line in out.lines() {
    let hash = line.split_whitespace().next().unwrap_or_default();
    let files = git(
      dir,
      &["diff-tree", "--no-commit-id", "--name-only", "-r", hash],
    )?
    .lines()
    .map(str::to_string)
    .collect();
    commits.push((line.to_string(), files));
  }
  Ok(commits)
}

/// The last `tym build` commit of `branch` that is not in `base`.
pub fn build_commit(
  dir: &Path,
  base: &str,
  branch: &str,
) -> Res<Option<(String, String)>> {
  let out = git(
    dir,
    &["log", "--format=%H %s", &format!("{base}..{branch}")],
  )?;
  Ok(out.lines().find_map(|l| {
    let (hash, subject) = l.split_once(' ')?;
    subject
      .starts_with("tym build ")
      .then(|| (hash.to_string(), subject.to_string()))
  }))
}

/// A commit of the working tree of `dir` as it is, on top of `HEAD`: the
/// changes not committed and the new files that are not ignored. Built in a
/// separate index (`scratch`), so the branch, the index and the files of
/// the author do not change; the commit is on no branch and git removes it
/// in time. `HEAD` itself when nothing changed.
pub fn snapshot(dir: &Path, scratch: &Path) -> Res<String> {
  let head = head(dir)?;
  if is_clean(dir)? {
    return Ok(head);
  }
  let index = scratch.join("snapshot.index");
  let _ = std::fs::remove_file(&index);
  let vars = [("GIT_INDEX_FILE", index.as_path())];
  git_env(dir, &["read-tree", "HEAD"], &vars)?;
  git_env(dir, &["add", "-A"], &vars)?;
  let tree = git_env(dir, &["write-tree"], &vars)?.trim().to_string();
  let commit = git_env(
    dir,
    &[
      "-c",
      "user.name=tymaat",
      "-c",
      "user.email=tymaat@localhost",
      "commit-tree",
      "--no-gpg-sign",
      &tree,
      "-p",
      &head,
      "-m",
      "tym: working tree not committed",
    ],
    &vars,
  )?;
  let _ = std::fs::remove_file(&index);
  Ok(commit.trim().to_string())
}

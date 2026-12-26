//! `tym rollback` with the fake claude.

mod common;

use common::{Project, expect};

fn stamp_of_head(project: &Project) -> String {
  let subject = project.git(&["log", "-1", "--format=%s"]);
  subject["tym build ".len()..]
    .split(':')
    .next()
    .unwrap()
    .to_string()
}

/// Two accepted builds: the first draft, then a change of [farewell].
/// Returns the times and commits of both.
fn two_builds(project: &Project) -> ((String, String), (String, String)) {
  expect(&project.tym(&["build", "--yes"]), 0);
  let first = (stamp_of_head(project), project.git(&["rev-parse", "HEAD"]));
  let spec = project
    .read("spec/main.ty")
    .replace("\"Bye\".", "\"Goodbye\".");
  project.write("spec/main.ty", &spec);
  project.commit("spec: goodbye");
  std::thread::sleep(std::time::Duration::from_millis(1100));
  expect(&project.tym_with(&["build", "--yes"], "farewell"), 0);
  let second = (stamp_of_head(project), project.git(&["rev-parse", "HEAD"]));
  (first, second)
}

#[test]
fn without_builds_there_is_nothing_to_roll_back_to() {
  let project = Project::new("minimal");
  let all = expect(&project.tym(&["rollback"]), 0);
  assert!(all.contains("No accepted build"), "{all}");
}

#[test]
fn rollback_brings_specification_code_and_lock_back_with_a_commit() {
  let project = Project::new("minimal");
  let ((first, first_commit), (second, second_commit)) = two_builds(&project);
  // without a terminal: the list, the latest first and marked as current
  let all = expect(&project.tym(&["rollback"]), 0);
  let latest = all.find(&format!("-1  {second}")).expect("latest");
  let before = all.find(&format!("-2  {first}")).expect("before");
  assert!(latest < before, "{all}");
  assert!(all[latest..before].contains("(current)"), "{all}");
  // each build with the commit of the author that led to it
  assert!(all[latest..before].contains("spec: goodbye"), "{all}");
  assert!(all[before..].contains("spec: first draft"), "{all}");
  // without a terminal and without --yes nothing changes
  expect(&project.tym(&["rollback", "-2"]), 2);
  assert_eq!(project.git(&["rev-parse", "HEAD"]), second_commit);
  // back to the first build
  let all = expect(&project.tym(&["rollback", "-2", "--yes"]), 0);
  assert!(
    all.contains(&format!("Roll back to build {first}")),
    "{all}"
  );
  assert!(all.contains("spec: goodbye"), "{all}");
  assert!(
    all.contains(&format!("Rolled back to build {first}")),
    "{all}"
  );
  // the files are exactly those of the first build, with a new commit
  assert_eq!(project.git(&["diff", "--stat", &first_commit, "HEAD"]), "");
  let subject = project.git(&["log", "-1", "--format=%s"]);
  assert!(
    subject.starts_with(&format!("tym rollback: back to tym build {first}")),
    "{subject}"
  );
  // nothing is removed from the history
  let log = project.git(&["log", "--format=%H"]);
  assert!(log.contains(&second_commit), "{log}");
  assert_eq!(project.git(&["status", "--porcelain"]), "");
  // the first build is now the current state
  let all = expect(&project.tym(&["rollback", first.as_str(), "--yes"]), 0);
  assert!(all.contains("already as after build"), "{all}");
  // and the second build can be restored the same way
  expect(&project.tym(&["rollback", "-1", "--yes"]), 0);
  assert_eq!(project.git(&["diff", "--stat", &second_commit, "HEAD"]), "");
}

#[test]
fn rollback_refuses_uncommitted_changes_and_unknown_builds() {
  let project = Project::new("minimal");
  two_builds(&project);
  expect(&project.tym(&["rollback", "-3", "--yes"]), 2);
  expect(&project.tym(&["rollback", "1999", "--yes"]), 2);
  project.write("spec/main.ty", "[greet]\nchanged by a human\n");
  let all = expect(&project.tym(&["rollback", "-2", "--yes"]), 2);
  assert!(all.contains("uncommitted changes"), "{all}");
}

#[test]
fn rollback_asks_in_a_terminal_and_does_nothing_when_refused() {
  let project = Project::new("minimal");
  let (_, (_, second_commit)) = two_builds(&project);
  let Some((all, code)) = project.tym_in_terminal(&["rollback", "-2"], "n\r")
  else {
    return;
  };
  assert_eq!(code, 7, "{all}");
  assert!(all.contains("Roll back?"), "{all}");
  assert!(all.contains("Nothing changed."), "{all}");
  assert_eq!(project.git(&["rev-parse", "HEAD"]), second_commit);
}

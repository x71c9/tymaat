use std::fs;

use tymaat::outcome::Outcome;
use tymaat::spec::{Spec, parse_files};
use tymaat::state::{
  Change, ExamplesLock, Files, Lock, changes, lock_of, read_examples_lock,
  read_files, read_lock, write_examples_lock, write_files, write_lock,
};

fn spec(text: &str) -> Spec {
  let mut warnings = Vec::new();
  parse_files(
    &[("spec/main.ty".to_string(), text.to_string())],
    &mut warnings,
  )
  .unwrap()
}

fn summary(spec: &Spec, lock: &Lock) -> Vec<String> {
  changes(spec, lock)
    .into_iter()
    .map(|c| match c.change {
      Change::Added => format!("added {}", c.path),
      Change::Changed => format!("changed {}", c.path),
      Change::Removed => format!("removed {}", c.path),
      Change::Citing(cites) => format!("cites {} {}", c.path, cites.join(",")),
    })
    .collect()
}

#[test]
fn everything_is_added_without_a_lock() {
  let s = spec("[b]\nx\n[a]\ny\n");
  assert_eq!(summary(&s, &Lock::default()), ["added a", "added b"]);
}

#[test]
fn nothing_changes_against_its_own_lock() {
  let s = spec("[a]\nx\n[b]\nsee [[a]]\n");
  assert!(summary(&s, &lock_of(&s)).is_empty());
}

#[test]
fn changed_removed_and_citing_one_level() {
  let before = spec("[a]\nx\n[b]\nsee [[a]]\n[c]\nsee [[b]]\n[gone]\nz\n");
  let lock = lock_of(&before);
  let after = spec("[a]\nx changed\n[b]\nsee [[a]]\n[c]\nsee [[b]]\n");
  assert_eq!(
    summary(&after, &lock),
    ["changed a", "removed gone", "cites b a"]
  );
}

#[test]
fn groups_in_order_added_changed_removed_citing() {
  let before =
    spec("[z]\nx\n[y]\nsee [[z]]\n[b]\nsee [[z]]\n[gone]\nq\n[a]\nw\n");
  let lock = lock_of(&before);
  let after = spec(
    "[z]\nx changed\n[y]\nsee [[z]]\n[b]\nsee [[z]]\n[a]\nw changed\n[new]\nn\n[c]\nm\n",
  );
  assert_eq!(
    summary(&after, &lock),
    [
      "added c",
      "added new",
      "changed a",
      "changed z",
      "removed gone",
      "cites b z",
      "cites y z",
    ]
  );
}

#[test]
fn a_new_title_is_a_removed_and_an_added_section() {
  let lock = lock_of(&spec("[old]\nx\n"));
  assert_eq!(
    summary(&spec("[new]\nx\n"), &lock),
    ["added new", "removed old"]
  );
  let lock = lock_of(&spec("[name]\nx\n"));
  assert_eq!(
    summary(&spec("[Name]\nx\n"), &lock),
    ["added Name", "removed name"]
  );
}

#[test]
fn files_round_trip_with_version_line() {
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path();
  let s = spec("[a]\nx\n[b]\ny\n");
  write_lock(root, &lock_of(&s)).unwrap();
  let mut files = Files::default();
  files.rows.insert(("a".into(), "src/a.js".into()));
  files.rows.insert(("a".into(), "test/a.test.js".into()));
  write_files(root, &files).unwrap();
  let mut examples = ExamplesLock::default();
  examples
    .sections
    .insert("a".into(), ("1111".into(), "2222".into()));
  write_examples_lock(root, &examples).unwrap();

  let text = fs::read_to_string(root.join(".tym/lock.tsv")).unwrap();
  assert!(text.starts_with("# tymaat lock 1\na\t"));
  let mut warnings = Vec::new();
  assert_eq!(read_lock(root, &mut warnings).unwrap(), lock_of(&s));
  let read = read_files(root, &mut warnings).unwrap();
  assert_eq!(read.of("a"), ["src/a.js", "test/a.test.js"]);
  assert_eq!(read_examples_lock(root, &mut warnings).unwrap(), examples);
  assert!(warnings.is_empty());
}

#[test]
fn files_of_the_scripts_are_ignored_with_a_warning() {
  let dir = tempfile::tempdir().unwrap();
  fs::create_dir_all(dir.path().join(".tym")).unwrap();
  fs::write(dir.path().join(".tym/lock.tsv"), "a\tabc\n").unwrap();
  let mut warnings = Vec::new();
  let lock = read_lock(dir.path(), &mut warnings).unwrap();
  assert!(lock.sections.is_empty());
  assert_eq!(warnings.len(), 1);
}

#[test]
fn a_newer_format_stops() {
  let dir = tempfile::tempdir().unwrap();
  fs::create_dir_all(dir.path().join(".tym")).unwrap();
  fs::write(dir.path().join(".tym/lock.tsv"), "# tymaat lock 2\n").unwrap();
  let fail = read_lock(dir.path(), &mut Vec::new()).unwrap_err();
  assert_eq!(fail.outcome, Outcome::Usage);
}

#[test]
fn commands_round_trip_and_go_when_empty() {
  use tymaat::state::{Commands, read_commands, write_commands};
  let dir = tempfile::tempdir().unwrap();
  let root = dir.path();
  let mut commands = Commands::default();
  commands
    .rows
    .insert("run.deploy".into(), "npm run\tdeploy".into());
  write_commands(root, &commands).unwrap();
  let text = fs::read_to_string(root.join(".tym/run.tsv")).unwrap();
  assert_eq!(text, "# tymaat run 1\nrun.deploy\tnpm run deploy\n");
  let mut warnings = Vec::new();
  let read = read_commands(root, &mut warnings).unwrap();
  assert_eq!(read.rows["run.deploy"], "npm run deploy");
  write_commands(root, &Commands::default()).unwrap();
  assert!(!root.join(".tym/run.tsv").exists());
}

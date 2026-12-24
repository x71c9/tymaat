use std::fs;

use tymaat::examples::{
  ExampleStatus, Plan, matches, mutate, plan, status, validate,
};
use tymaat::spec::parse_files;
use tymaat::state::ExamplesLock;
use tymaat::testrun::{Case, Status};

fn spec(text: &str) -> tymaat::spec::Spec {
  parse_files(&[("spec/main.ty".into(), text.into())], &mut Vec::new()).unwrap()
}

#[test]
fn plan_reads_new_and_changed_examples_and_keeps_the_others() {
  let dir = tempfile::tempdir().unwrap();
  let s = spec(
    "[a]\nx\n--- examples\n1 -> 2\n[b]\ny\n--- examples\n3 -> 4\n[c]\nz\n",
  );
  let mut lock = ExamplesLock::default();
  // a: same text and file present; b: different text; gone: no examples now
  let a = s.get("a").unwrap().examples_fingerprint().unwrap();
  lock.sections.insert("a".into(), (a, "f".into()));
  lock.sections.insert("b".into(), ("old".into(), "f".into()));
  lock
    .sections
    .insert("gone".into(), ("t".into(), "f".into()));
  fs::create_dir_all(dir.path().join(".tym/examples")).unwrap();
  fs::write(dir.path().join(".tym/examples/a.json"), "[]").unwrap();
  assert_eq!(
    plan(&s, &lock, dir.path()),
    Plan {
      read: vec!["b".into()],
      keep: vec!["a".into()],
      drop: vec!["gone".into()],
    }
  );
  // a locked section whose file is missing is read again
  fs::remove_file(dir.path().join(".tym/examples/a.json")).unwrap();
  assert_eq!(plan(&s, &lock, dir.path()).read, ["a", "b"]);
}

#[test]
fn validation() {
  let dir = tempfile::tempdir().unwrap();
  let write = |text: &str| {
    fs::create_dir_all(dir.path().join(".tym/examples")).unwrap();
    fs::write(dir.path().join(".tym/examples/a.b.json"), text).unwrap();
  };
  assert!(
    validate(dir.path(), "a.b")
      .unwrap_err()
      .contains("was not written")
  );
  write("[]");
  assert!(validate(dir.path(), "a.b").is_err());
  write("{\"id\": 1}");
  assert!(validate(dir.path(), "a.b").is_err());
  write("[{\"id\": \"a.b#2\", \"input\": \"x\", \"output\": \"y\"}]");
  assert!(
    validate(dir.path(), "a.b")
      .unwrap_err()
      .contains("expected a.b#1")
  );
  write("[{\"id\": \"a.b#1\", \"input\": \"x\", \"output\": \"y\\nz\"}]");
  assert_eq!(validate(dir.path(), "a.b").unwrap()[0].output, "y\nz");
}

#[test]
fn ids_match_with_a_boundary() {
  assert!(matches("[greet] greet#1 Ada", "greet#1"));
  assert!(matches("[greet] greet#1", "greet#1"));
  assert!(!matches("[greet] greet#10 x", "greet#1"));
  assert!(matches("[greet] greet#10 x greet#1: y", "greet#1"));
}

#[test]
fn mutation_rules() {
  assert_eq!(
    mutate("200 {error: 500}", true).as_deref(),
    Some("200 {error: 501}")
  );
  assert_eq!(mutate("total 9", true).as_deref(), Some("total 0"));
  assert_eq!(mutate("Hello, Ada!", true).as_deref(), Some("Hello, Adb!"));
  assert_eq!(mutate("buzz", true).as_deref(), Some("buza"));
  assert_eq!(mutate("ZZ", true).as_deref(), Some("ZA"));
  assert_eq!(mutate("!?", true).as_deref(), Some("!?x"));
  assert_eq!(mutate("6000 euro", false).as_deref(), Some("6001 euro"));
  assert_eq!(mutate("Ada", false), None);
}

#[test]
fn statuses() {
  let examples = vec![
    tymaat::examples::Example {
      id: "a#1".into(),
      input: "".into(),
      output: "".into(),
    },
    tymaat::examples::Example {
      id: "a#2".into(),
      input: "".into(),
      output: "".into(),
    },
    tymaat::examples::Example {
      id: "a#3".into(),
      input: "".into(),
      output: "".into(),
    },
    tymaat::examples::Example {
      id: "a#4".into(),
      input: "".into(),
      output: "".into(),
    },
  ];
  let case = |name: &str, status| Case {
    name: name.into(),
    section: Some("a".into()),
    status,
    message: String::new(),
  };
  let cases = vec![
    case("[a] a#1 ok", Status::Pass),
    case("[a] a#2 bad", Status::Fail),
    case("[a] a#3 later", Status::Skip),
    case("[a] a#40 other", Status::Pass),
  ];
  let found: Vec<ExampleStatus> = status(&examples, &cases)
    .into_iter()
    .map(|(_, s)| s)
    .collect();
  assert_eq!(
    found,
    [
      ExampleStatus::Pass,
      ExampleStatus::Fail,
      ExampleStatus::Skip,
      ExampleStatus::Missing
    ]
  );
}

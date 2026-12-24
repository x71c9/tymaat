use tymaat::testrun::{Status, parse_junit, section_of};

#[test]
fn node_24_report() {
  let xml = include_str!("fixtures/junit/node-24.xml");
  let cases = parse_junit(xml).unwrap();
  let summary: Vec<(String, Option<String>, Status)> = cases
    .iter()
    .map(|c| (c.name.clone(), c.section.clone(), c.status))
    .collect();
  let s = |n: &str| Some(n.to_string());
  assert_eq!(
    summary,
    [
      ("[greet] greets by name".into(), s("greet"), Status::Pass),
      (
        "[greet] greet#1 Ada -> Hello, Ada!".into(),
        s("greet"),
        Status::Fail
      ),
      ("[greet] skipped one".into(), s("greet"), Status::Skip),
      ("[farewell] todo one".into(), s("farewell"), Status::Skip),
      ("[farewell] throws".into(), s("farewell"), Status::Fail),
      ("no section here".into(), None, Status::Pass),
      (
        "[process.redirect] stops after 3 redirects".into(),
        s("process.redirect"),
        Status::Fail
      ),
      (
        "[process.redirect] keeps the chain".into(),
        s("process.redirect"),
        Status::Pass
      ),
    ]
  );
  assert!(cases[1].message.contains("- 'Hello, Ada!'"));
  assert_eq!(cases[4].message, "boom: unexpected input");
}

#[test]
fn message_from_the_text_when_the_attribute_is_missing() {
  let xml = "<testsuite><testcase name=\"[a] x\"><error>line one\n\n  line two\n\
    </error></testcase><testcase name=\"[b] y\"/></testsuite>";
  let cases = parse_junit(xml).unwrap();
  assert_eq!(cases.len(), 2);
  assert_eq!(cases[0].status, Status::Fail);
  assert_eq!(cases[0].message, "line one\n  line two");
  assert_eq!(cases[1].status, Status::Pass);
}

#[test]
fn section_prefix() {
  assert_eq!(section_of("[a.b-c] does"), Some("a.b-c".into()));
  assert_eq!(section_of("  [Process] keeps case"), Some("Process".into()));
  assert_eq!(section_of("[1, 2] data"), None);
  assert_eq!(section_of("no prefix [a]"), None);
}

#[test]
fn broken_xml_is_an_error() {
  assert!(parse_junit("<testsuite><testcase name=\"a\"></testsuite>").is_err());
}

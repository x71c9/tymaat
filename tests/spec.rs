use tymaat::outcome::{Kind, Outcome};
use tymaat::spec::{Spec, parse_files};

fn parse(text: &str) -> Result<Spec, Vec<String>> {
  let mut warnings = Vec::new();
  parse_files(
    &[("spec/main.ty".to_string(), text.to_string())],
    &mut warnings,
  )
  .map_err(|fail| {
    assert_eq!(fail.outcome, Outcome::SpecErrors);
    fail
      .problems
      .iter()
      .map(|p| format!("{} {}", p.location, p.what))
      .collect()
  })
}

fn errors(text: &str) -> Vec<String> {
  parse(text).expect_err("expected errors")
}

#[test]
fn titles_and_bodies() {
  let spec = parse("[a]\none\n\n[b.c-d]\ntwo\n").unwrap();
  let paths: Vec<_> = spec.sections.iter().map(|s| s.path.as_str()).collect();
  assert_eq!(paths, ["a", "b.c-d"]);
  assert_eq!(spec.sections[0].text, "[a]\none\n");
  assert_eq!(spec.sections[1].line, 4);
}

#[test]
fn invalid_titles() {
  let found = errors("[ok]\nw\n[1abc]\nx\n[a._b]\ny\n[a..b]\nz\n");
  assert_eq!(found.len(), 3, "{found:?}");
  assert!(found[0].contains("start with a letter"));
  assert!(found[1].contains("start with a letter"));
  assert!(found[2].contains("segment is empty"));
}

#[test]
fn data_lines_are_not_titles() {
  let spec = parse("[a]\n[1, 2]\n[\"x\", 1]\n[[1, 2]]\n").unwrap();
  assert_eq!(spec.sections.len(), 1);
  assert!(spec.sections[0].references.is_empty());
}

#[test]
fn case_is_kept_and_matters() {
  let spec = parse("[Process]\nA\n[process]\nB\n").unwrap();
  assert_eq!(spec.sections.len(), 2);
  assert_eq!(spec.sections[0].path, "Process");
  let found = errors("[a]\nsee [[Process]]\n[process]\nx\n");
  assert!(found[0].contains("[[Process]] names no section"));
}

#[test]
fn duplicates() {
  let found = errors("[a]\nx\n[a]\ny\n");
  assert_eq!(
    found,
    ["spec/main.ty:3 section [a] is already defined at spec/main.ty:1"]
  );
}

#[test]
fn text_before_the_first_title() {
  let found = errors("intro\n[a]\nx\n");
  assert!(found[0].starts_with("spec/main.ty:1 text before the first section"));
}

#[test]
fn parts_and_examples() {
  let text = "[a]\nrule\n\n--- json\nk: v\n---\n--- examples\n1 -> 2\n\n3 ->\n  4\n---\nafter\n";
  let spec = parse(text).unwrap();
  let a = &spec.sections[0];
  assert_eq!(a.examples_text.as_deref(), Some("1 -> 2\n\n3 ->\n  4\n"));
  assert!(a.text.contains("--- json"));
  let outside = errors("--- examples\n[a]\nx\n");
  assert!(outside[0].contains("outside any section"));
}

#[test]
fn references_full_suffix_ambiguous_unknown() {
  let base =
    "[process.redirect]\nr\n[other.redirect]\no\n[process.timeout]\nt\n";
  let spec =
    parse(&format!("{base}[x]\n[[process.redirect]] [[timeout]]\n")).unwrap();
  let x = spec.get("x").unwrap();
  let targets: Vec<_> =
    x.references.iter().map(|r| r.target.as_str()).collect();
  assert_eq!(targets, ["process.redirect", "process.timeout"]);
  let found = errors(&format!("{base}[x]\n[[redirect]] [[nothing]]\n"));
  assert!(found[0].contains("more than one section"));
  assert!(found[1].contains("[[nothing]] names no section"));
}

#[test]
fn conforma_text_is_not_syntax() {
  let text = "[style]\ncolor #1a2b3c, og:description, a.pdf#page=2\n\
    --- json\nsuccess: boolean\nitems: [1, 2]\n---\n";
  let spec = parse(text).unwrap();
  assert_eq!(spec.sections.len(), 1);
}

#[test]
fn fingerprint_changes_with_title_and_words() {
  let a = parse("[a]\none two\n").unwrap().sections[0].fingerprint();
  let spaces =
    parse("[a]   \none two   \n\n\n").unwrap().sections[0].fingerprint();
  let word = parse("[a]\none three\n").unwrap().sections[0].fingerprint();
  let title = parse("[A]\none two\n").unwrap().sections[0].fingerprint();
  let blank = parse("[a]\none\n\ntwo\n").unwrap().sections[0].fingerprint();
  assert_eq!(a, spaces);
  assert_eq!(a.len(), 16);
  assert_ne!(a, word);
  assert_ne!(a, title);
  // the layout of free text does not count: tym format must not cause a
  // new build
  assert_eq!(
    parse("[a]\none\ntwo\n").unwrap().sections[0].fingerprint(),
    blank
  );
  let part =
    parse("[a]\n--- json\none\ntwo\n").unwrap().sections[0].fingerprint();
  let part_joined =
    parse("[a]\n--- json\none two\n").unwrap().sections[0].fingerprint();
  assert_ne!(part, part_joined);
}

#[test]
fn section_without_text_is_a_warning() {
  let mut warnings = Vec::new();
  let files = [("spec/main.ty".to_string(), "[a]\n\n[b]\nx\n".to_string())];
  parse_files(&files, &mut warnings).unwrap();
  assert_eq!(warnings.len(), 1);
  assert_eq!(warnings[0].kind, Kind::Warning);
}

#[test]
fn conforma_first_draft() {
  let main = include_str!("fixtures/conforma/main.ty");
  let code = include_str!("fixtures/conforma/code.ty");
  let mut warnings = Vec::new();
  let spec = parse_files(
    &[
      ("spec/code.ty".to_string(), code.to_string()),
      ("spec/main.ty".to_string(), main.to_string()),
    ],
    &mut warnings,
  )
  .unwrap();
  let paths: Vec<_> = spec.sections.iter().map(|s| s.path.as_str()).collect();
  assert_eq!(paths, ["language", "deploy", "title", "main", "process"]);
  let process = spec.get("process").unwrap();
  let examples = process.examples_text.as_deref().unwrap();
  assert!(examples.starts_with("https://google.com"));
  assert!(examples.ends_with("error: 500}\n"));
  assert!(warnings.is_empty());
}

#[test]
fn underscores_in_paths_and_references() {
  let spec = parse(
    "[run.carica_dati]\nloads\n[run.carica-dati]\nsee [[run.carica_dati]]\n",
  )
  .unwrap();
  let paths: Vec<_> = spec.sections.iter().map(|s| s.path.as_str()).collect();
  // - and _ make two different sections, like upper and lower case
  assert_eq!(paths, ["run.carica_dati", "run.carica-dati"]);
  assert_eq!(spec.sections[1].references[0].target, "run.carica_dati");
}

#[test]
fn comments_are_not_part_of_the_specification() {
  let spec = parse(
    "; a note before the first section\n[a]\n; a note about [[nowhere]]\none\n;no space is a comment too\n",
  )
  .unwrap();
  assert_eq!(spec.sections.len(), 1);
  assert_eq!(spec.sections[0].text, "[a]\none\n");
  assert!(spec.sections[0].references.is_empty());
  let with = parse("[a]\none\n; changed note\n").unwrap();
  let without = parse("[a]\none\n").unwrap();
  assert_eq!(
    with.sections[0].fingerprint(),
    without.sections[0].fingerprint()
  );
}

#[test]
fn a_semicolon_inside_a_line_is_text() {
  let spec = parse("[a]\nfirst; second\n  ; indented\n").unwrap();
  assert_eq!(spec.sections[0].text, "[a]\nfirst; second\n  ; indented\n");
}

#[test]
fn a_commented_title_opens_no_section() {
  let spec = parse("[a]\none\n;[b]\n;two\n").unwrap();
  let paths: Vec<_> = spec.sections.iter().map(|s| s.path.as_str()).collect();
  assert_eq!(paths, ["a"]);
}

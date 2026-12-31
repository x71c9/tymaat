mod common;

use tymaat::format::{Style, Wrap, format};
use tymaat::spec::{Spec, fingerprint, parse_files};

use common::{Project, expect};

fn style(width: usize, wrap: Wrap) -> Style {
  Style {
    width,
    wrap,
    blank_lines: 1,
    indent: 2,
  }
}

fn parse(text: &str) -> Spec {
  let mut warnings = Vec::new();
  parse_files(&[("spec/main.ty".into(), text.into())], &mut warnings).unwrap()
}

/// Fingerprints of the sections and of their examples.
fn prints(text: &str) -> Vec<(String, String, Option<String>)> {
  parse(text)
    .sections
    .iter()
    .map(|s| (s.path.clone(), s.fingerprint(), s.examples_fingerprint()))
    .collect()
}

const MESSY: &str = "\n\n[a]   \n\nfirst line   \n\n\n\nsecond line\n---   json\nkey: value  \n\n\n\nother: 1\n---\n[b]\n\ntext\n\n\n";

#[test]
fn blank_lines_trailing_spaces_and_parts() {
  let out = format(MESSY, &Style::default());
  assert_eq!(
    out,
    "[a]\nfirst line\n\nsecond line\n--- json\nkey: value\n\nother: 1\n---\n\n[b]\ntext\n\n"
  );
  assert_eq!(format("", &Style::default()), "");
}

#[test]
fn long_lines_are_split_under_list_items() {
  let text = "[a]\nOne two three four five six seven.\n- alpha beta gamma delta epsilon\n  12. uno due tre quattro cinque\nshort\n--- json\nthis line inside a part is long and stays as it is\n";
  let out = format(text, &style(20, Wrap::Split));
  assert_eq!(
    out,
    "[a]\nOne two three four\nfive six seven.\n- alpha beta gamma\n  delta epsilon\n  12. uno due tre\n      quattro cinque\nshort\n--- json\nthis line inside a part is long and stays as it is\n"
  );
}

#[test]
fn a_continuation_never_looks_like_a_list_item_a_part_or_a_title() {
  let text = "[a]\nabcdefghij abcdefgh - x\nabcdefghij abcdefgh 2. y\nabcdefghij abcdefgh --- z\nabcdefghij abcdefgh [b]\n";
  let out = format(text, &style(20, Wrap::Split));
  assert_eq!(
    out,
    "[a]\nabcdefghij\nabcdefgh - x\nabcdefghij\nabcdefgh 2. y\nabcdefghij\nabcdefgh --- z\nabcdefghij\nabcdefgh [b]\n"
  );
  // nothing new for the parser
  assert_eq!(parse(&out).sections.len(), 1);
}

#[test]
fn reflow_joins_paragraphs_but_not_items_or_headings() {
  let text =
    "[a]\nOne two\nthree four.\nErrori:\nfive six\n- seven\n  eight\n- nine\n";
  let out = format(text, &style(80, Wrap::Reflow));
  assert_eq!(
    out,
    "[a]\nOne two three four.\nErrori:\nfive six\n- seven eight\n- nine\n"
  );
}

#[test]
fn off_changes_only_blank_lines_and_spaces() {
  let text = "[a]\nOne two three four five six seven eight nine ten.   \n";
  assert_eq!(
    format(text, &style(20, Wrap::Off)),
    "[a]\nOne two three four five six seven eight nine ten.\n"
  );
}

#[test]
fn formatting_is_stable_and_keeps_every_fingerprint() {
  let text =
    std::fs::read_to_string(common::fixtures().join("conforma/main.ty"))
      .unwrap();
  let text = format!(
    "{text}\n\n\n[extra]   \n\n{}\n--- examples\nA -> 1  \n\n\nB -> 2\n",
    "word ".repeat(40)
  );
  for wrap in [Wrap::Split, Wrap::Reflow, Wrap::Off] {
    for width in [20, 80] {
      let s = style(width, wrap);
      let once = format(&text, &s);
      assert_eq!(format(&once, &s), once, "{wrap:?} {width}");
      assert_eq!(prints(&once), prints(&text), "{wrap:?} {width}");
    }
  }
}

#[test]
fn fingerprints_of_older_builds_still_match() {
  let spec = parse("[a]\nfirst\nsecond\n--- examples\nA -> 1\n");
  let section = &spec.sections[0];
  assert!(section.matches(&fingerprint(&section.text)));
  assert!(section.matches(&section.fingerprint()));
  assert!(!section.matches("0000000000000000"));
  let old = fingerprint(section.examples_text.as_deref().unwrap());
  assert!(section.examples_match(&old));
}

#[test]
fn tym_format_writes_checks_and_needs_no_new_build() {
  let project = Project::new("minimal");
  expect(&project.tym(&["build", "--yes"]), 0);
  let ini = std::fs::read_to_string(project.root.join("tymaat.ini")).unwrap();
  project.write("tymaat.ini", &format!("{ini}\n[format]\nwidth = 30\n"));
  let all = expect(&project.tym(&["format", "--check"]), 6);
  assert!(all.contains("to format  spec/main.ty"), "{all}");
  let all = expect(&project.tym(&["format"]), 0);
  assert!(all.contains("formatted  spec/main.ty"), "{all}");
  assert!(all.contains("width 30, wrap split"), "{all}");
  let text =
    std::fs::read_to_string(project.root.join("spec/main.ty")).unwrap();
  assert!(
    text
      .lines()
      .all(|l| l.chars().count() <= 30 || l.starts_with("--")),
    "{text}"
  );
  expect(&project.tym(&["format", "--check"]), 0);
  let all = expect(&project.tym(&["check"]), 0);
  assert!(all.contains("every section matches"), "{all}");
}

#[test]
fn a_bad_format_key_is_an_error() {
  let project = Project::new("minimal");
  let ini = std::fs::read_to_string(project.root.join("tymaat.ini")).unwrap();
  project.write("tymaat.ini", &format!("{ini}\n[format]\nwrap = always\n"));
  let all = expect(&project.tym(&["format"]), 2);
  assert!(all.contains("use split, reflow or off"), "{all}");
}

#[test]
fn a_blank_line_at_the_end_stays_if_there_was_one() {
  let s = Style::default();
  assert_eq!(format("[a]\ntext\n", &s), "[a]\ntext\n");
  assert_eq!(format("[a]\ntext", &s), "[a]\ntext\n");
  assert_eq!(format("[a]\ntext\n\n\n\n", &s), "[a]\ntext\n\n");
  let once = format("[a]\ntext\n\n", &s);
  assert_eq!(format(&once, &s), once);
}

#[test]
fn examples_are_split_after_the_arrow() {
  let text = "[a]\n--- examples\nhttps://example.com/main.css -> 200 {category: asset, extension: .css}\nshort -> 1\none two three four five six seven eight nine ten eleven twelve\n--- json\nthis long line in another part stays exactly as it is written\n";
  let out = format(text, &style(40, Wrap::Split));
  assert_eq!(
    out,
    "[a]\n--- examples\nhttps://example.com/main.css ->\n  200 {category: asset, extension: .css}\nshort -> 1\none two three four five six seven eight\n  nine ten eleven twelve\n--- json\nthis long line in another part stays exactly as it is written\n"
  );
  // reflow joins an example written on two lines when it fits
  let text = "[a]\n--- examples\nA ->\n  1\nB -> 2\n";
  assert_eq!(
    format(text, &style(80, Wrap::Reflow)),
    "[a]\n--- examples\nA -> 1\nB -> 2\n"
  );
}

#[test]
fn parts_with_brackets_are_indented_by_depth() {
  let text = "[a]\n--- json\n{\ncategory: error\n      error-code: 400\nlist: [\na,\n(b c)\n]\n}\n---\n--- yaml\nkey:\n    nested: 1\n---\n--- text\n{ unbalanced\nkeep   this\n---\n";
  let out = format(text, &Style::default());
  assert_eq!(
    out,
    "[a]\n--- json\n{\n  category: error\n  error-code: 400\n  list: [\n    a,\n    (b c)\n  ]\n}\n---\n--- yaml\nkey:\n    nested: 1\n---\n--- text\n{ unbalanced\nkeep   this\n---\n"
  );
  // brackets inside double quotes do not count; apostrophes are text
  let text = "[a]\n--- json\n{\nmessage: \"a { b\"\nnote: c'è\n}\n";
  assert_eq!(
    format(text, &Style::default()),
    "[a]\n--- json\n{\n  message: \"a { b\"\n  note: c'è\n}\n"
  );
  let off = Style {
    indent: 0,
    ..Style::default()
  };
  assert_eq!(
    format("[a]\n--- json\n{\nx: 1\n}\n", &off),
    "[a]\n--- json\n{\nx: 1\n}\n"
  );
  // the indentation of a part with brackets does not change the fingerprint
  assert_eq!(
    prints("[a]\n--- json\n{\nx: 1\n}\n"),
    prints(&format("[a]\n--- json\n{\nx: 1\n}\n", &Style::default()))
  );
  assert_ne!(
    prints("[a]\n--- yaml\nk:\n  v: 1\n"),
    prints("[a]\n--- yaml\nk:\nv: 1\n")
  );
}

#[test]
fn comments_are_kept_and_never_joined() {
  let text = "[a]\nfirst line\n; a comment that is much longer than the width of twenty\nsecond line\n";
  let out = format(text, &style(20, Wrap::Reflow));
  assert!(
    out
      .contains("\n; a comment that is much longer than the width of twenty\n"),
    "{out}"
  );
  let split = format(text, &style(20, Wrap::Split));
  assert!(
    split
      .contains("\n; a comment that is much longer than the width of twenty\n"),
    "{split}"
  );
}

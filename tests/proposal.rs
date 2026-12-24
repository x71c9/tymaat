use std::collections::BTreeMap;

use tymaat::proposal::{
  Decision, Kind, Proposal, Session, State, apply_limits, attach, locate,
  parse_diff, section_at,
};

const BASE: &str =
  "[main]\nUno.\nDue.\n\n[process]\nTre.\nQuattro.\nCinque.\nSei.\n";

const AGENT: &str =
  "[main]\nUno cambiato.\nDue.\n\n[process]\nTre.\nQuattro.\nNuova.\nCinque.\n";

/// As given by `git diff --cached -U0 --inter-hunk-context=2` for BASE to
/// AGENT, plus a new file without a final newline.
const DIFF: &str = "\
diff --git a/spec/main.ty b/spec/main.ty
index 9d9dd09..f8fbf63 100644
--- a/spec/main.ty
+++ b/spec/main.ty
@@ -2 +2 @@
-Uno.
+Uno cambiato.
@@ -8,2 +8,2 @@ Quattro.
+Nuova.
 Cinque.
-Sei.
diff --git a/spec/schema.ty b/spec/schema.ty
new file mode 100644
index 0000000..fe8c263
--- /dev/null
+++ b/spec/schema.ty
@@ -0,0 +1,2 @@
+[schema]
+Nuovo file.
\\ No newline at end of file
";

fn s(list: &[&str]) -> Vec<String> {
  list.iter().map(|l| l.to_string()).collect()
}

fn attached() -> Vec<Proposal> {
  let mut list = parse_diff(DIFF);
  let base = BTreeMap::from([("spec/main.ty".to_string(), BASE.to_string())]);
  let new = BTreeMap::from([
    ("spec/main.ty".to_string(), AGENT.to_string()),
    (
      "spec/schema.ty".to_string(),
      "[schema]\nNuovo file.".to_string(),
    ),
  ]);
  let why = vec![("[process]".to_string(), "manca la riga nuova".to_string())];
  attach(&mut list, &base, &new, &why);
  list
}

fn session() -> Session {
  let base = BTreeMap::from([
    ("spec/main.ty".to_string(), Some(BASE.to_string())),
    ("spec/schema.ty".to_string(), None),
  ]);
  Session::new(attached(), base)
}

#[test]
fn reads_every_block_of_the_difference() {
  let list = parse_diff(DIFF);
  assert_eq!(list.len(), 3);

  assert_eq!(list[0].file, "spec/main.ty");
  assert_eq!(list[0].kind, Kind::Change);
  assert_eq!(list[0].old_start, 1);
  assert_eq!(list[0].old_lines, s(&["Uno."]));
  assert_eq!(list[0].new_lines, s(&["Uno cambiato."]));
  assert_eq!(list[0].operation(), "replace");
  assert_eq!(list[0].line(), 2);

  // a merged block keeps the unchanged line between its two changes
  assert_eq!(list[1].old_start, 7);
  assert_eq!(list[1].old_lines, s(&["Cinque.", "Sei."]));
  assert_eq!(list[1].new_lines, s(&["Nuova.", "Cinque."]));
  assert_eq!(list[1].added(), 1);
  assert_eq!(
    list[1].diff,
    vec![
      ('+', "Nuova.".to_string()),
      (' ', "Cinque.".to_string()),
      ('-', "Sei.".to_string()),
    ]
  );

  assert_eq!(list[2].file, "spec/schema.ty");
  assert_eq!(list[2].kind, Kind::NewFile);
  assert_eq!(list[2].operation(), "new file");
  assert_eq!(list[2].new_lines, s(&["[schema]", "Nuovo file."]));
  assert!(list[2].old_lines.is_empty());
}

#[test]
fn reads_additions_deletions_and_removed_files() {
  let diff = "\
diff --git a/spec/main.ty b/spec/main.ty
--- a/spec/main.ty
+++ b/spec/main.ty
@@ -3,0 +4,2 @@
+Una.
+Due.
@@ -9,2 +10,0 @@
-Via.
-Anche.
diff --git a/spec/old.ty b/spec/old.ty
deleted file mode 100644
--- a/spec/old.ty
+++ /dev/null
@@ -1,2 +0,0 @@
-[old]
-Testo.
";
  let list = parse_diff(diff);
  assert_eq!(list.len(), 3);
  // added after line 3: before the fourth line, index 3
  assert_eq!(list[0].old_start, 3);
  assert_eq!(list[0].new_start, 3);
  assert_eq!(list[0].operation(), "add");
  assert_eq!(list[1].old_start, 8);
  assert_eq!(list[1].operation(), "delete");
  assert_eq!(list[2].file, "spec/old.ty");
  assert_eq!(list[2].kind, Kind::DeletedFile);
  assert_eq!(list[2].operation(), "delete file");
  assert_eq!(list[2].old_lines, s(&["[old]", "Testo."]));
}

#[test]
fn an_empty_difference_has_no_proposal() {
  assert!(parse_diff("").is_empty());
}

#[test]
fn limits_drop_long_proposals_and_count_the_rest() {
  let one = |added: usize| Proposal {
    file: "spec/main.ty".into(),
    kind: Kind::Change,
    old_start: 0,
    new_start: 0,
    diff: (0..added).map(|i| ('+', format!("riga {i}"))).collect(),
    old_lines: Vec::new(),
    new_lines: (0..added).map(|i| format!("riga {i}")).collect(),
    before: None,
    after: None,
    section: None,
    why: None,
  };
  let limited =
    apply_limits(vec![one(1), one(9), one(8), one(2), one(3)], 3, 8);
  assert_eq!(limited.kept.len(), 3);
  assert_eq!(limited.kept[1].added(), 8);
  assert_eq!(limited.too_long.len(), 1);
  assert_eq!(limited.too_long[0].added(), 9);
  assert_eq!(limited.not_shown, 1);

  // removed lines do not count
  let mut long_delete = one(1);
  long_delete
    .diff
    .extend((0..20).map(|i| ('-', format!("vecchia {i}"))));
  let limited = apply_limits(vec![long_delete], 3, 8);
  assert_eq!(limited.kept.len(), 1);
}

#[test]
fn attach_finds_context_section_and_reason() {
  let list = attached();
  assert_eq!(list[0].before.as_deref(), Some("[main]"));
  assert_eq!(list[0].after.as_deref(), Some("Due."));
  assert_eq!(list[0].section.as_deref(), Some("main"));
  assert_eq!(list[0].why, None);

  assert_eq!(list[1].before.as_deref(), Some("Quattro."));
  // the block ends with the last line of the file
  assert_eq!(list[1].after, None);
  assert_eq!(list[1].section.as_deref(), Some("process"));
  assert_eq!(list[1].why.as_deref(), Some("manca la riga nuova"));

  // a title among the added lines names the section
  assert_eq!(list[2].section.as_deref(), Some("schema"));
}

#[test]
fn section_at_is_the_nearest_title_above() {
  let lines = s(&["intro", "[a]", "x", "[a.b]", "y"]);
  assert_eq!(section_at(&lines, 0), None);
  assert_eq!(section_at(&lines, 2).as_deref(), Some("a"));
  assert_eq!(section_at(&lines, 3).as_deref(), Some("a.b"));
  assert_eq!(section_at(&lines, 40).as_deref(), Some("a.b"));
  assert_eq!(section_at(&[], 0), None);
}

#[test]
fn locate_needs_the_lines_around_and_a_single_place() {
  let p = &attached()[0];
  let text = s(&["[main]", "Uno.", "Due."]);
  assert_eq!(locate(p, &text), Some(1));
  // moved down by an earlier change
  let moved = s(&["[intro]", "x", "[main]", "Uno.", "Due."]);
  assert_eq!(locate(p, &moved), Some(3));
  // the line above changed
  let changed = s(&["[main] ", "Uno.", "Due."]);
  assert_eq!(locate(p, &changed), None);
  // twice
  let twice = s(&["[main]", "Uno.", "Due.", "[main]", "Uno.", "Due."]);
  assert_eq!(locate(p, &twice), None);
}

#[test]
fn accepted_proposals_make_the_files_to_write() {
  let mut session = session();
  for i in 0..3 {
    assert_eq!(session.state(i), State::Pending);
  }
  session.decide(0, Decision::Accept).unwrap();
  session.decide(1, Decision::Reject).unwrap();
  session.decide(2, Decision::Accept).unwrap();
  assert_eq!(session.state(0), State::Accepted);
  assert_eq!(session.state(1), State::Rejected);

  let finals = session.finals();
  assert_eq!(
    finals["spec/main.ty"].as_deref(),
    Some(
      "[main]\nUno cambiato.\nDue.\n\n[process]\nTre.\nQuattro.\nCinque.\nSei.\n"
    )
  );
  // a new file gets a final newline
  assert_eq!(
    finals["spec/schema.ty"].as_deref(),
    Some("[schema]\nNuovo file.\n")
  );
}

#[test]
fn proposals_apply_in_any_order() {
  let mut session = session();
  session.decide(1, Decision::Accept).unwrap();
  session.decide(0, Decision::Accept).unwrap();
  assert_eq!(session.text("spec/main.ty").as_deref(), Some(AGENT));
  // nothing for a file whose only proposal was rejected
  session.decide(2, Decision::Reject).unwrap();
  assert!(!session.finals().contains_key("spec/schema.ty"));
}

#[test]
fn nothing_accepted_writes_nothing() {
  let mut session = session();
  session.decide(0, Decision::Reject).unwrap();
  assert!(session.finals().is_empty());
}

#[test]
fn the_editor_opens_the_text_with_the_proposal() {
  let mut session = session();
  session.decide(0, Decision::Accept).unwrap();
  let with = session.with(1).unwrap();
  assert_eq!(with, AGENT);
  assert_eq!(session.with(2).as_deref(), Some("[schema]\nNuovo file.\n"));
  assert_eq!(session.position(1), Some(7));
  assert_eq!(session.position(2), Some(0));
}

#[test]
fn an_edit_replaces_the_text_and_moves_later_proposals() {
  let mut session = session();
  // the author edits proposal 0 and adds a line above everything
  let edited =
    format!("[intro]\nNota.\n\n{}", BASE.replace("Uno.", "Uno, a mano."));
  session.decide(0, Decision::Edit(edited.clone())).unwrap();
  assert_eq!(session.state(0), State::Edited);
  assert_eq!(session.text("spec/main.ty"), Some(edited));
  // proposal 1 is found again three lines down
  assert_eq!(session.state(1), State::Pending);
  assert_eq!(session.position(1), Some(10));
  session.decide(1, Decision::Accept).unwrap();
  assert_eq!(session.state(1), State::Accepted);
  let text = session.finals()["spec/main.ty"].clone().unwrap();
  assert!(text.starts_with("[intro]\nNota.\n\n[main]\nUno, a mano.\n"));
  assert!(text.ends_with("Quattro.\nNuova.\nCinque.\n"));
}

#[test]
fn an_edit_that_touches_a_later_proposal_makes_a_conflict() {
  let mut session = session();
  let edited = BASE
    .replace("Uno.", "Uno cambiato.")
    .replace("Sei.", "Sette.");
  session.decide(0, Decision::Edit(edited)).unwrap();
  assert_eq!(session.state(1), State::Conflict);
  assert_eq!(session.position(1), None);
  let refused = session.decide(1, Decision::Accept).unwrap_err();
  assert!(refused.0.contains("no longer where they were"));
  // it can still be rejected, or edited
  session.decide(1, Decision::Reject).unwrap();
  assert_eq!(session.state(1), State::Rejected);
}

#[test]
fn undoing_a_proposal_before_a_later_edit_is_refused() {
  let mut session = session();
  session.decide(0, Decision::Accept).unwrap();
  let with = session.with(1).unwrap().replace("Nuova.", "Nuova, a mano.");
  session.decide(1, Decision::Edit(with)).unwrap();
  let refused = session.decide(0, Decision::Reject).unwrap_err();
  assert!(refused.0.contains("later edit of spec/main.ty"));
  assert_eq!(session.state(0), State::Accepted);
  // a proposal of another file is free
  session.decide(2, Decision::Accept).unwrap();
  session.decide(2, Decision::Reject).unwrap();
  assert_eq!(session.state(2), State::Rejected);
}

#[test]
fn changing_a_decision_without_later_edits_is_free() {
  let mut session = session();
  session.decide(0, Decision::Accept).unwrap();
  session.decide(1, Decision::Accept).unwrap();
  session.decide(0, Decision::Reject).unwrap();
  assert_eq!(session.state(0), State::Rejected);
  assert_eq!(session.state(1), State::Accepted);
  let text = session.finals()["spec/main.ty"].clone().unwrap();
  assert!(text.starts_with("[main]\nUno.\n"));
  assert!(text.contains("Nuova."));
}

#[test]
fn a_removed_file_is_written_as_none() {
  let diff = "\
diff --git a/spec/old.ty b/spec/old.ty
deleted file mode 100644
--- a/spec/old.ty
+++ /dev/null
@@ -1,2 +0,0 @@
-[old]
-Testo.
";
  let list = parse_diff(diff);
  let base = BTreeMap::from([(
    "spec/old.ty".to_string(),
    Some("[old]\nTesto.\n".to_string()),
  )]);
  let mut session = Session::new(list, base);
  session.decide(0, Decision::Accept).unwrap();
  assert_eq!(session.finals()["spec/old.ty"], None);
}

mod common;

#[test]
fn the_difference_of_a_worktree_becomes_proposals() {
  use std::fs;
  use tymaat::gitops;

  let project = common::Project::new("minimal");
  let head = gitops::head(&project.root).unwrap();
  let copy = project.dir.path().join("copy");
  gitops::worktree_add_detached(&project.root, &copy, &head).unwrap();
  // detached: no branch is created
  assert_eq!(project.git(&["branch", "--list"]).lines().count(), 1);

  let main = fs::read_to_string(copy.join("spec/main.ty")).unwrap();
  fs::write(
    copy.join("spec/main.ty"),
    main.replace("An empty name", "An empty or blank name"),
  )
  .unwrap();
  fs::write(copy.join("spec/extra.ty"), "[extra]\nNew.\n").unwrap();
  fs::write(copy.join("code.txt"), "not part of the specification\n").unwrap();

  let diff = gitops::spec_diff(&copy, "spec").unwrap();
  let list = parse_diff(&diff);
  assert_eq!(list.len(), 2, "{diff}");
  assert_eq!(list[0].file, "spec/extra.ty");
  assert_eq!(list[0].kind, Kind::NewFile);
  assert_eq!(list[1].file, "spec/main.ty");
  assert_eq!(list[1].operation(), "replace");
  assert_eq!(
    list[1].new_lines,
    s(&["An empty or blank name gives \"Hello, world!\"."])
  );
  assert!(!diff.contains("code.txt"));

  gitops::worktree_remove(&project.root, &copy);
  assert!(!copy.exists());
}

#[test]
fn the_prompt_has_rules_material_and_numbered_specification() {
  let project = common::Project::new("minimal");
  let mut warnings = Vec::new();
  let config = tymaat::config::Config::defaults(project.root.clone());
  let spec = tymaat::spec::load(&project.root, &config, &mut warnings).unwrap();
  let text = tymaat::prompt::propose(
    &config,
    &spec,
    &project.root,
    "### Text\n\nIl saluto vuoto non funziona.\n",
  );
  assert!(text.contains("under `spec/`"));
  assert!(text.contains("at most 3, each adding at most\n   8 lines"));
  assert!(text.contains("Il saluto vuoto non funziona."));
  assert!(text.contains("### spec/main.ty"));
  assert!(text.contains("   1 | [greet]"));
  assert!(text.contains("NOT-COVERED:"));
  assert!(!text.contains("{{"));
}

#[test]
fn the_lines_after_an_addition_have_their_new_numbers() {
  use tymaat::commands::propose::Notes;
  use tymaat::review::{Review, render};

  let diff = "\
diff --git a/spec/main.ty b/spec/main.ty
--- a/spec/main.ty
+++ b/spec/main.ty
@@ -3,0 +4,2 @@
+Nuova uno.
+Nuova due.
";
  let mut list = parse_diff(diff);
  let base = "[main]\nUno.\nDue.\n\n[process]\nTre.\n";
  let files = BTreeMap::from([("spec/main.ty".to_string(), base.to_string())]);
  attach(&mut list, &files, &files, &[]);
  let session = Session::new(
    list,
    BTreeMap::from([("spec/main.ty".to_string(), Some(base.to_string()))]),
  );
  let notes = Notes {
    not_covered: None,
    too_long: Vec::new(),
    not_shown: 0,
  };
  let screen = render(&Review::default(), &session, &notes, 88);
  let plain = String::from_utf8(
    anstream::adapter::strip_bytes(screen.as_bytes()).into_vec(),
  )
  .unwrap();
  let lines: Vec<String> = plain
    .lines()
    .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
    .collect();
  assert!(lines.contains(&"3 │ Due.".to_string()), "{plain}");
  assert!(lines.contains(&"+ 4 │ Nuova uno.".to_string()), "{plain}");
  assert!(lines.contains(&"+ 5 │ Nuova due.".to_string()), "{plain}");
  // the empty line and [process] were 4 and 5, now 6 and 7
  assert!(lines.contains(&"7 │ [process]".to_string()), "{plain}");
}

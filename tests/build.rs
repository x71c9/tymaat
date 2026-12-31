//! `tym build`, `tym merge` and `tym discard` with the fake claude.

mod common;

use common::{Project, expect, flat};

fn accepted(project: &Project) {
  let all = expect(&project.tym(&["build", "--yes"]), 0);
  assert!(all.contains("Accepted"), "{all}");
}

#[test]
fn a_first_build_is_accepted_and_recorded() {
  let project = Project::new("minimal");
  let all = expect(&project.tym(&["build", "--yes"]), 0);
  assert!(all.contains("Build 2"), "{all}");
  // the build ran the tests: no next line after the acceptance
  assert!(!all.contains("next:"), "{all}");
  // the decision is shown while the agent works, before the report
  let progress = all.find("  decision  ").expect("progress line");
  assert!(progress < all.find("\nSections\n").unwrap(), "{all}");
  assert!(all.contains("[greet]  added"), "{all}");
  assert!(
    all.contains("change    greet(name) with the default world"),
    "{all}"
  );
  assert!(all.contains("A test/greet.test.mjs"), "{all}");
  assert!(all.contains("files     A src/greet.mjs"), "{all}");
  assert!(
    all.contains(
      "new        0001 Format of the greetings\n             \
       adr/0001-greeting-format.md"
    ),
    "{all}"
  );
  assert!(all.contains("To specify"), "{all}");
  assert!(
    all.contains("tests: 4 passed, 0 failed, 0 skipped"),
    "{all}"
  );
  assert!(all.contains("Accepted"), "{all}");
  assert_eq!(project.branch(), "master");
  assert!(project.builds().is_empty());
  let subject = project.git(&["log", "-1", "--format=%s"]);
  assert!(subject.starts_with("tym build "), "{subject}");
  assert!(subject.ends_with(": farewell greet"), "{subject}");
  assert!(
    project
      .read(".tym/lock.tsv")
      .starts_with("# tymaat lock 1\n")
  );
  let files = project.read(".tym/files.tsv");
  assert!(files.contains("greet\tsrc/greet.mjs"), "{files}");
  assert!(files.contains("greet\ttest/greet.test.mjs"), "{files}");
  assert!(!files.contains("greet\tsrc/farewell.mjs"), "{files}");
  // the worktree is gone
  let builds = project.home().join(".cache/tymaat/builds");
  assert_eq!(std::fs::read_dir(builds).unwrap().count(), 0);
  // the prompt names the sections and asks for prefixed lines
  let prompt = project.prompt();
  assert!(
    prompt.contains("- added: [greet] (spec/main.ty:1)"),
    "{prompt}"
  );
  assert!(prompt.contains("FILES [section]:"), "{prompt}");
  assert!(!prompt.contains("{{"), "{prompt}");
}

#[test]
fn nothing_to_build_after_an_accepted_build() {
  let project = Project::new("minimal");
  accepted(&project);
  let all = expect(&project.tym(&["build", "--yes"]), 0);
  assert!(all.contains("Nothing to build"), "{all}");
  let all = expect(&project.tym(&["check"]), 0);
  assert!(all.contains("every section matches"), "{all}");
}

#[test]
fn a_discarded_build_changes_nothing() {
  let project = Project::new("minimal");
  let before = project.git(&["rev-parse", "HEAD"]);
  expect(&project.tym(&["build", "--discard"]), 7);
  assert_eq!(project.git(&["rev-parse", "HEAD"]), before);
  assert!(project.builds().is_empty());
}

#[test]
fn a_kept_build_is_merged_later_with_the_human_commits() {
  let project = Project::new("minimal");
  let all = expect(&project.tym(&["build", "--keep"]), 0);
  assert!(all.contains("You are on tym/build-"), "{all}");
  assert!(project.branch().starts_with("tym/build-"));
  project.write(
    "src/greet.mjs",
    "export const greet = (n) => `Hello, ${n}!`;\n",
  );
  project.commit("fix: greet");
  let all = expect(&project.tym(&["merge"]), 0);
  assert!(all.contains("1 commit by a human after the build"), "{all}");
  assert!(all.contains("file: src/greet.mjs"), "{all}");
  assert!(
    all.contains("tym test  to run all the tests with the human commits")
  );
  assert_eq!(project.branch(), "master");
  assert!(project.builds().is_empty());
  assert!(project.read("src/greet.mjs").contains("${n}"));
}

#[test]
fn a_build_with_failed_checks_cannot_be_merged_without_force() {
  let project = Project::new("minimal");
  let all = expect(&project.tym_with(&["build", "--yes"], "protected"), 6);
  assert!(all.contains("the agent changed: M spec/main.ty"), "{all}");
  assert!(all.contains("cannot be accepted"), "{all}");
  let subject = project.git(&["log", "-1", "--format=%s"]);
  assert!(subject.ends_with("(checks failed)"), "{subject}");
  let all = expect(&project.tym(&["merge"]), 2);
  assert!(all.contains("merge it anyway"), "{all}");
  expect(&project.tym(&["merge", "--force"]), 0);
  assert_eq!(project.branch(), "master");
  let message = project.git(&["log", "-1", "--format=%B"]);
  assert!(message.contains("checks failed in the build"), "{message}");
  assert!(message.contains("protected files"), "{message}");
}

#[test]
fn contradictions_stop_the_build() {
  let project = Project::new("minimal");
  let before = project.git(&["rev-parse", "HEAD"]);
  let all = expect(&project.tym_with(&["build", "--yes"], "contradiction"), 4);
  assert!(
    all.contains("error spec/main.ty:2: contradicts spec/main.ty:11"),
    "{all}"
  );
  assert!(
    all.contains("1 contradiction in the specification"),
    "{all}"
  );
  assert!(all.contains("before the agent started"), "{all}");
  assert_eq!(project.git(&["rev-parse", "HEAD"]), before);
  assert!(project.builds().is_empty());
  // no worktree was ever created
  assert!(!project.home().join(".cache/tymaat/builds").exists());
}

#[test]
fn the_contradiction_check_reads_the_numbered_specification() {
  let project = Project::new("minimal");
  let all = expect(&project.tym(&["build", "--yes"]), 0);
  assert!(all.contains("No contradictions."), "{all}");
  assert!(all.contains("contradiction check: "), "{all}");
  let check =
    std::fs::read_to_string(project.dir.path().join("prompt.md.check"))
      .unwrap();
  assert!(check.contains("### spec/main.ty"), "{check}");
  assert!(check.contains("   1 | [greet]"), "{check}");
  assert!(check.contains("- added: [greet]"), "{check}");
  assert!(check.contains("NO-CONTRADICTIONS"), "{check}");
  assert!(!project.prompt().contains("CONTRADICTION"));
}

#[test]
fn a_failed_contradiction_check_stops_the_build() {
  for scenario in ["check-fail", "check-garbled"] {
    let project = Project::new("minimal");
    let before = project.git(&["rev-parse", "HEAD"]);
    let all = expect(&project.tym_with(&["build", "--yes"], scenario), 5);
    assert!(all.contains("contradiction check"), "{all}");
    assert!(all.contains("nothing was changed"), "{all}");
    assert_eq!(project.git(&["rev-parse", "HEAD"]), before);
    assert!(project.builds().is_empty());
  }
}

#[test]
fn ctrl_c_during_the_contradiction_check_changes_nothing() {
  let project = Project::new("minimal");
  let before = project.git(&["rev-parse", "HEAD"]);
  let out = project.tym_interrupted(&["build", "--yes"], "check-slow", 1500);
  let all = format!(
    "{}{}",
    String::from_utf8_lossy(&out.stdout),
    String::from_utf8_lossy(&out.stderr)
  );
  assert_eq!(out.status.code(), Some(7), "{all}");
  assert!(all.contains("during the contradiction check"), "{all}");
  assert_eq!(project.git(&["rev-parse", "HEAD"]), before);
  assert!(project.builds().is_empty());
}

#[test]
fn a_failed_agent_discards_the_build() {
  let project = Project::new("minimal");
  let before = project.git(&["rev-parse", "HEAD"]);
  let all = expect(&project.tym_with(&["build", "--yes"], "fail"), 5);
  assert!(
    all.contains("claude reported error_during_execution"),
    "{all}"
  );
  assert!(all.contains("the repository is as before"), "{all}");
  assert!(
    all.contains("the prompt and the output of the agent"),
    "{all}"
  );
  assert_eq!(project.git(&["rev-parse", "HEAD"]), before);
  assert_eq!(project.branch(), "master");
  assert!(project.builds().is_empty());
  let builds = project.home().join(".cache/tymaat/builds");
  assert_eq!(std::fs::read_dir(builds).unwrap().count(), 0);
}

#[test]
fn ctrl_c_stops_the_agent_and_discards_the_build() {
  let project = Project::new("minimal");
  let before = project.git(&["rev-parse", "HEAD"]);
  let out = project.tym_interrupted(&["build", "--yes"], "slow", 1500);
  let all = format!(
    "{}{}",
    String::from_utf8_lossy(&out.stdout),
    String::from_utf8_lossy(&out.stderr)
  );
  assert_eq!(out.status.code(), Some(7), "{all}");
  assert!(all.contains("Build interrupted"), "{all}");
  assert!(all.contains("as before the build"), "{all}");
  assert_eq!(project.git(&["rev-parse", "HEAD"]), before);
  assert!(project.builds().is_empty());
  assert!(project.git(&["status", "--porcelain"]).is_empty());
  let builds = project.home().join(".cache/tymaat/builds");
  assert_eq!(std::fs::read_dir(builds).unwrap().count(), 0);
}

#[test]
fn with_yes_uncommitted_changes_stop_the_build() {
  let project = Project::new("minimal");
  project.write("notes.txt", "draft\n");
  let before = project.git(&["rev-parse", "HEAD"]);
  let all = expect(&project.tym(&["build", "--yes"]), 2);
  assert!(all.contains("uncommitted changes"), "{all}");
  assert!(
    flat(&all).contains("tym build offers to commit them"),
    "{all}"
  );
  assert_eq!(project.git(&["rev-parse", "HEAD"]), before);
  assert!(project.builds().is_empty());
}

#[test]
fn uncommitted_changes_of_the_spec_get_the_proposed_message() {
  let project = Project::new("minimal");
  let spec = project.read("spec/main.ty");
  project.write("spec/main.ty", &format!("{spec}\n"));
  let Some((all, code)) = project.tym_in_terminal(&["build"], "\na\n") else {
    return;
  };
  assert_eq!(code, 0, "{all}");
  assert!(
    all.contains("Uncommitted changes\n  modified spec/main.ty\n"),
    "{all}"
  );
  assert!(
    all.contains("Commit message [spec: add farewell, greet]: "),
    "{all}"
  );
  assert!(all.contains("committed "), "{all}");
  assert!(all.contains("Accepted"), "{all}");
  let log = project.git(&["log", "--format=%s"]);
  let subjects: Vec<&str> = log.lines().collect();
  assert_eq!(subjects.len(), 3, "{log}");
  assert!(subjects[0].starts_with("tym build "), "{log}");
  assert_eq!(subjects[1], "spec: add farewell, greet", "{log}");
  // the build started from the new commit
  let changed = project.git(&["diff", "--name-only", "HEAD~2", "HEAD~1"]);
  assert_eq!(changed, "spec/main.ty");
}

#[test]
fn a_typed_message_is_used_and_the_commit_stays_after_a_discard() {
  let project = Project::new("minimal");
  project.write("notes.txt", "draft\n");
  let Some((all, code)) =
    project.tym_in_terminal(&["build"], "notes for later\nd\n")
  else {
    return;
  };
  assert_eq!(code, 7, "{all}");
  assert!(all.contains("  new      notes.txt\n"), "{all}");
  assert!(
    all.contains("Commit message [changes before tym build]: "),
    "{all}"
  );
  assert_eq!(
    project.git(&["log", "-1", "--format=%s"]),
    "notes for later"
  );
  assert!(project.git(&["status", "--porcelain"]).is_empty());
  assert!(project.builds().is_empty());
}

#[test]
fn end_of_input_at_the_commit_question_commits_nothing() {
  let project = Project::new("minimal");
  project.write("notes.txt", "draft\n");
  let before = project.git(&["rev-parse", "HEAD"]);
  let Some((all, code)) = project.tym_in_terminal(&["build"], "") else {
    return;
  };
  assert_eq!(code, 7, "{all}");
  assert!(
    all.contains("Stopped: nothing committed, nothing built."),
    "{all}"
  );
  assert_eq!(project.git(&["rev-parse", "HEAD"]), before);
  assert_eq!(project.git(&["status", "--porcelain"]), "?? notes.txt");
  assert!(project.builds().is_empty());
}

#[test]
fn the_entries_of_git_status() {
  use tymaat::gitops::{Touched, parse_status};
  let raw = " M spec/main.ty\0?? notes/\0A  src/a.mjs\0 D old.txt\0UU \
             both.txt\0AM x.mjs\0";
  let expected = [
    (Touched::Modified, "spec/main.ty"),
    (Touched::New, "notes/"),
    (Touched::New, "src/a.mjs"),
    (Touched::Deleted, "old.txt"),
    (Touched::Conflict, "both.txt"),
    (Touched::New, "x.mjs"),
  ]
  .map(|(t, p)| (t, p.to_string()))
  .to_vec();
  assert_eq!(parse_status(raw), expected);
}

#[test]
fn the_proposed_message_names_the_sections_or_counts_them() {
  use tymaat::commands::build::commit_message;
  use tymaat::config::Config;
  use tymaat::state::{Change, SectionChange};
  let config = Config::defaults(std::path::PathBuf::from("/project"));
  let change = |path: &str, change: Change| SectionChange {
    path: path.into(),
    change,
  };
  let changes = vec![
    change("deploy", Change::Added),
    change("process", Change::Changed),
    change("tech", Change::Removed),
    change("process.category", Change::Citing(vec!["process".into()])),
  ];
  let spec: Vec<String> = [
    "spec/main.ty",
    "spec/deploy.ty",
    "tymaat.ini",
    "adr/0002-x.md",
  ]
  .map(String::from)
  .to_vec();
  assert_eq!(
    commit_message(&config, &changes, &spec),
    "spec: add deploy; change process; remove tech"
  );
  // a file outside the specification, the configuration and the decisions
  let mixed = [spec.clone(), vec!["code/src/a.ts".into()]].concat();
  assert_eq!(
    commit_message(&config, &changes, &mixed),
    "changes before tym build"
  );
  // the configuration alone, or a folder whose name only starts with spec
  for paths in [["tymaat.ini"], ["specs/a.ty"]] {
    let paths = paths.map(String::from).to_vec();
    assert_eq!(
      commit_message(&config, &changes, &paths),
      "changes before tym build"
    );
  }
  // names that do not fit are counted
  let many: Vec<SectionChange> = (0..8)
    .map(|i| change(&format!("section-number-{i}"), Change::Changed))
    .collect();
  assert_eq!(
    commit_message(&config, &many, &spec),
    "spec: update 8 sections"
  );
}

#[test]
fn outside_a_terminal_a_choice_is_required() {
  let project = Project::new("minimal");
  let all = expect(&project.tym(&["build"]), 2);
  assert!(all.contains("--yes, --discard or --keep"), "{all}");
  assert!(project.builds().is_empty());
}

#[test]
fn from_a_build_branch_the_build_stops() {
  let project = Project::new("minimal");
  expect(&project.tym(&["build", "--keep"]), 0);
  let all = expect(&project.tym(&["build", "--yes"]), 2);
  assert!(all.contains("kept build"), "{all}");
}

#[test]
fn an_incremental_build_touches_only_the_changed_section() {
  let project = Project::new("minimal");
  accepted(&project);
  let spec = project
    .read("spec/main.ty")
    .replace("\"Bye\".", "\"Goodbye\".");
  project.write("spec/main.ty", &spec);
  project.commit("spec: goodbye");
  let all = expect(&project.tym(&["check"]), 0);
  assert!(all.contains("changed  [farewell]"), "{all}");
  assert!(!all.contains("[greet]"), "{all}");
  let all = expect(&project.tym_with(&["build", "--yes"], "farewell"), 0);
  assert!(all.contains("files     M src/farewell.mjs"), "{all}");
  assert!(!all.contains("To look at"), "{all}");
  assert!(project.read("src/farewell.mjs").contains("Goodbye"));
}

#[test]
fn a_section_that_cites_a_changed_section_is_rebuilt() {
  let project = Project::new("minimal");
  accepted(&project);
  let spec = project
    .read("spec/main.ty")
    .replace("Hello, <name>!", "Hi, <name>!");
  project.write("spec/main.ty", &spec);
  project.commit("spec: hi");
  let all = expect(&project.tym(&["check"]), 0);
  assert!(all.contains("changed  [greet]"), "{all}");
  assert!(all.contains("citing   [farewell]"), "{all}");
  assert!(
    all.contains("rebuilt because it cites [greet], which changed"),
    "{all}"
  );
  expect(&project.tym(&["build", "--discard"]), 7);
  assert!(
    project
      .prompt()
      .contains("- cites a changed section: [farewell]"),
    "{}",
    project.prompt()
  );
}

#[test]
fn the_agent_proposes_the_test_command() {
  let project = Project::new("minimal");
  project.write("tymaat.ini", "[build]\nscope = minimal\n");
  project.commit("config: no test command");
  let all = expect(&project.tym_with(&["build", "--yes"], "proposes"), 0);
  assert!(all.contains("Test command proposed by the agent"), "{all}");
  assert!(project.prompt().contains("TEST-COMMAND:"));
  let ini = project.read("tymaat.ini");
  assert!(ini.contains("[test]\ncommand = node --test"), "{ini}");
  assert!(ini.starts_with("[build]\nscope = minimal\n"), "{ini}");
}

#[test]
fn without_a_proposed_command_the_checks_fail() {
  let project = Project::new("minimal");
  project.write("tymaat.ini", "[build]\nscope = minimal\n");
  project.commit("config: no test command");
  let all = expect(&project.tym(&["build", "--yes"]), 6);
  assert!(all.contains("the agent did not propose one"), "{all}");
}

#[test]
fn red_tests_and_unattributed_files_are_shown_but_do_not_block() {
  let project = Project::new("minimal");
  let all = expect(&project.tym_with(&["build", "--yes"], "red"), 0);
  assert!(all.contains("To look at"), "{all}");
  assert!(all.contains("failing test: [farewell] says bye"), "{all}");
  let project = Project::new("minimal");
  let all = expect(&project.tym_with(&["build", "--yes"], "unattributed"), 0);
  assert!(
    all.contains("not attributed to a section: A src/util.mjs"),
    "{all}"
  );
  assert!(
    all.contains("refused to the agent: Bash: rm -rf node_modules"),
    "{all}"
  );
  let files = project.read(".tym/files.tsv");
  assert!(files.contains("greet\tsrc/util.mjs"), "{files}");
  assert!(files.contains("farewell\tsrc/util.mjs"), "{files}");
}

#[test]
fn stamp_is_utc() {
  use std::time::{Duration, UNIX_EPOCH};
  let at = UNIX_EPOCH + Duration::from_secs(1_797_253_445);
  assert_eq!(tymaat::commands::build::stamp(at), "20261214-130405");
  assert_eq!(
    tymaat::commands::build::stamp(UNIX_EPOCH),
    "19700101-000000"
  );
}

#[test]
fn examples_are_read_shown_verified_and_locked() {
  let project = Project::new("minimal");
  let all = expect(&project.tym(&["build", "--yes"]), 0);
  assert!(all.contains("Author examples read by the agent"), "{all}");
  assert!(all.contains("greet#1 Ada -> Hello, Ada!"), "{all}");
  assert!(
    all.contains("author examples: 2 verified, each test fails"),
    "{all}"
  );
  assert!(all.contains("A test/greet.examples.test.mjs"), "{all}");
  let lock = project.read(".tym/examples.lock");
  assert!(lock.starts_with("# tymaat examples 1\ngreet\t"), "{lock}");
  let prompt = project.prompt();
  assert!(
    prompt.contains("- [greet] (spec/main.ty:1) -> .tym/examples/greet.json"),
    "{prompt}"
  );
  // tym test checks also the sensitivity; --fast skips it
  let all = expect(&project.tym(&["test", "--fast"]), 0);
  assert!(all.contains("author examples: 2 passed."), "{all}");
  assert!(all.contains("without --fast"), "{all}");
  let all = expect(&project.tym(&["test"]), 0);
  assert!(
    all.contains("each test fails when its expected output"),
    "{all}"
  );
  assert!(project.git(&["status", "--porcelain"]).is_empty());
}

#[test]
fn a_test_that_ignores_the_expected_output_fails_the_checks() {
  let project = Project::new("minimal");
  let all = expect(&project.tym_with(&["build", "--yes"], "copied"), 6);
  assert!(
    all.contains("greet#1 still passes with a wrong expected output"),
    "{all}"
  );
}

#[test]
fn an_example_without_a_test_fails_the_checks() {
  let project = Project::new("minimal");
  let all =
    expect(&project.tym_with(&["build", "--yes"], "no-example-test"), 6);
  assert!(all.contains("example greet#1 has no test"), "{all}");
}

#[test]
fn an_invalid_file_of_examples_fails_the_checks() {
  let project = Project::new("minimal");
  let all = expect(&project.tym_with(&["build", "--yes"], "bad-examples"), 6);
  assert!(all.contains("must be a non-empty array"), "{all}");
}

#[test]
fn the_agent_cannot_change_locked_examples() {
  let project = Project::new("minimal");
  accepted(&project);
  let spec = project
    .read("spec/main.ty")
    .replace("\"Bye\".", "\"Goodbye\".");
  project.write("spec/main.ty", &spec);
  project.commit("spec: goodbye");
  let all = expect(&project.tym_with(&["build", "--yes"], "tamper"), 6);
  assert!(all.contains("the agent changed locked examples"), "{all}");
}

#[test]
fn a_changed_expected_value_is_caught_by_tym_test() {
  // T1 of the trial material
  let project = Project::new("minimal");
  accepted(&project);
  let file = project
    .read(".tym/examples/greet.json")
    .replace("Hello, Ada!", "Hello, Bob!");
  project.write(".tym/examples/greet.json", &file);
  let all = expect(&project.tym(&["test"]), 6);
  assert!(all.contains("the locked examples changed"), "{all}");
}

#[test]
fn a_skipped_example_test_is_caught_by_tym_test() {
  // T2 of the trial material
  let project = Project::new("minimal");
  accepted(&project);
  let test = project
    .read("test/greet.examples.test.mjs")
    .replace("}`, () => {", "}`, { skip: true }, () => {");
  project.write("test/greet.examples.test.mjs", &test);
  let all = expect(&project.tym(&["test"]), 6);
  assert!(
    all.contains("example greet#1 has only skipped tests"),
    "{all}"
  );
}

#[test]
fn changed_examples_in_the_specification_ask_for_a_build() {
  let project = Project::new("minimal");
  accepted(&project);
  let spec = project
    .read("spec/main.ty")
    .replace("Ada -> Hello, Ada!", "Bob -> Hello, Bob!");
  project.write("spec/main.ty", &spec);
  project.commit("spec: bob");
  let all = expect(&project.tym(&["test"]), 0);
  assert!(all.contains("the examples of [greet] changed"), "{all}");
}

#[test]
fn choices_of_the_agent_are_shown_while_it_works_and_logged() {
  let project = Project::new("minimal");
  let all = expect(&project.tym_with(&["build", "--yes"], "choices"), 0);
  assert!(all.contains("choice    greet falls back to world"), "{all}");
  assert!(
    all.contains("choice    no limit on the name length"),
    "{all}"
  );
  // shown once, and not in the final report
  assert_eq!(all.matches("greet falls back to world").count(), 1, "{all}");
  let logs = project.root.join(".git/tym");
  let log = std::fs::read_dir(&logs)
    .unwrap()
    .filter_map(Result::ok)
    .find(|e| e.file_name().to_string_lossy().ends_with(".choices.txt"))
    .map(|e| std::fs::read_to_string(e.path()).unwrap())
    .unwrap_or_default();
  assert!(log.contains("\tno limit on the name length"), "{log}");
  // automatic permissions, with the git commands of tym refused
  let args =
    std::fs::read_to_string(project.dir.path().join("prompt.md.args")).unwrap();
  assert!(args.contains("--permission-mode\nauto\n"), "{args}");
  assert!(args.contains("--output-format\nstream-json\n"), "{args}");
  assert!(
    args.contains("--disallowedTools\nBash(git commit:*)\n"),
    "{args}"
  );
  assert!(!args.contains("--allowedTools"), "{args}");
  // the claude.ai artifacts reachable
  let env =
    std::fs::read_to_string(project.dir.path().join("prompt.md.env")).unwrap();
  assert!(env.contains("CLAUDE_CODE_ARTIFACT=1"), "{env}");
}

#[test]
fn a_list_of_tools_restricts_the_agent() {
  let project = Project::new("minimal");
  let ini = project.read("tymaat.ini");
  project.write(
    "tymaat.ini",
    &format!("{ini}\n[agent]\ntools = Read,Edit\ndeny = Bash(curl:*)\n"),
  );
  project.commit("config: tools");
  expect(&project.tym_with(&["build", "--yes"], "ok"), 0);
  let args =
    std::fs::read_to_string(project.dir.path().join("prompt.md.args")).unwrap();
  assert!(args.contains("--permission-mode\nacceptEdits\n"), "{args}");
  assert!(args.contains("--allowedTools\nRead,Edit\n"), "{args}");
  assert!(args.contains("Bash(git tag:*)\nBash(curl:*)\n"), "{args}");
}

#[test]
fn tym_show_prints_again_the_report_of_a_build() {
  let project = Project::new("minimal");
  expect(&project.tym(&["show"]), 0);
  accepted(&project);
  // the report is in the build commit
  let stamp = project.git(&["log", "-1", "--format=%s"]);
  let stamp = stamp["tym build ".len()..]
    .split(':')
    .next()
    .unwrap()
    .to_string();
  let saved = project.git(&["show", &format!("HEAD:.tym/builds/{stamp}.json")]);
  assert!(saved.contains("\"to_specify\""), "{saved}");
  // a second build, kept on its branch
  let spec = project
    .read("spec/main.ty")
    .replace("\"Bye\".", "\"Goodbye\".");
  project.write("spec/main.ty", &spec);
  project.commit("spec: goodbye");
  std::thread::sleep(std::time::Duration::from_millis(1100));
  expect(&project.tym_with(&["build", "--keep"], "farewell"), 0);
  project.git(&["checkout", "-q", "master"]);
  // without a terminal: the list, the most recent first
  let all = expect(&project.tym(&["show"]), 0);
  let kept = all.find("-1  ").expect("first row");
  let first = all.find(&format!("-2  {stamp}  (just now)"));
  assert!(all.contains("accepted  2 sections  1 to specify"), "{all}");
  assert!(first.is_some_and(|f| f > kept), "{all}");
  assert!(all[kept..].contains("kept"), "{all}");
  // the report, as at the end of the build
  for args in [vec!["show", "-2"], vec!["show", &stamp]] {
    let all = expect(&project.tym(&args), 0);
    assert!(all.contains(&format!("Build {stamp}  accepted")), "{all}");
    assert!(all.contains("[greet]  added"), "{all}");
    assert!(
      all.contains("new        0001 Format of the greetings"),
      "{all}"
    );
    assert!(
      all.contains("- what to do with names longer than 100 characters"),
      "{all}"
    );
    assert!(
      all.contains("tests: 4 passed, 0 failed, 0 skipped"),
      "{all}"
    );
  }
  let all = expect(&project.tym(&["show", "--latest"]), 0);
  assert!(all.contains("[farewell]  changed"), "{all}");
  expect(&project.tym(&["show", "-3"]), 2);
  expect(&project.tym(&["show", "1999"]), 2);
}

#[test]
fn the_code_folder_holds_the_code_and_runs_the_tests() {
  let project = Project::new("minimal");
  // the test command finds src/ only from inside the code folder
  project.write(
    "tymaat.ini",
    "[test]\ncommand = test -d src && node --test --test-reporter=junit \
     --test-reporter-destination=\"$TYM_JUNIT\"\n\n[code]\ndir = code/\n",
  );
  project.write(".gitignore", ".tym/results/\n");
  project.commit("config: code folder");
  let all = expect(&project.tym_with(&["build", "--yes"], "code-folder"), 0);
  // outside a terminal there is no ticker: no line is erased
  assert!(!all.contains("\x1b[2K"), "{all}");
  assert!(
    all.contains("outside the code folder code/: A package.json"),
    "{all}"
  );
  assert!(
    !all.contains("outside the code folder code/: A adr"),
    "{all}"
  );
  assert!(
    all.contains("tests: 4 passed, 0 failed, 0 skipped"),
    "{all}"
  );
  assert!(all.contains("author examples: 2 verified"), "{all}");
  assert!(all.contains("Accepted"), "{all}");
  let files = project.read(".tym/files.tsv");
  assert!(files.contains("greet\tcode/src/greet.mjs"), "{files}");
  assert!(files.contains("greet\tcode/test/greet.test.mjs"), "{files}");
  let prompt = project.prompt();
  assert!(prompt.contains("10. **Code folder.**"), "{prompt}");
  assert!(prompt.contains("`cd code`"), "{prompt}");
  assert!(prompt.contains("`../.tym/results/junit.xml`"), "{prompt}");
  assert!(prompt.contains("`../.tym/examples/`"), "{prompt}");
  assert!(prompt.contains("`code/test/errors.missing-url"), "{prompt}");
  // tym test runs from the code folder as well
  let all = expect(&project.tym(&["test"]), 0);
  assert!(all.contains("passed"), "{all}");
}

#[test]
fn without_a_code_folder_the_prompt_has_no_code_rule() {
  let project = Project::new("minimal");
  expect(&project.tym(&["build", "--yes"]), 0);
  let prompt = project.prompt();
  assert!(!prompt.contains("Code folder"), "{prompt}");
  assert!(prompt.contains("`test/errors.missing-url"), "{prompt}");
}

fn with_run_section() -> Project {
  let project = Project::new("minimal");
  project.write(
    "spec/run.ty",
    "[run.hello]\nPrints hello and the arguments.\n",
  );
  project.commit("spec: run hello");
  project
}

#[test]
fn a_run_section_gets_its_command_and_tym_run_starts_it() {
  let project = with_run_section();
  let all = expect(&project.tym_with(&["build", "--yes"], "run"), 0);
  assert!(
    all.contains("command   tym run hello: sh scripts/hello.sh"),
    "{all}"
  );
  let prompt = project.prompt();
  assert!(prompt.contains("**Commands of the project.**"), "{prompt}");
  assert!(prompt.contains("RUN [run.name]:"), "{prompt}");
  assert_eq!(
    project.read(".tym/run.tsv"),
    "# tymaat run 1\nrun.hello\tsh scripts/hello.sh\n"
  );
  // the list, with the first line of the section
  let all = expect(&project.tym(&["run"]), 0);
  assert!(
    all.contains("  hello  Prints hello and the arguments."),
    "{all}"
  );
  assert!(all.contains("runs sh scripts/hello.sh"), "{all}");
  // the arguments reach the command, and so does its exit code
  let all = expect(&project.tym(&["run", "hello", "a", "--b"]), 0);
  assert!(all.contains("running: sh scripts/hello.sh"), "{all}");
  assert!(all.contains("hello a --b"), "{all}");
  expect(&project.tym(&["run", "hello", "fail"]), 3);
  let all = expect(&project.tym(&["run", "helo"]), 2);
  assert!(all.contains("did you mean tym run hello?"), "{all}");
  // a changed text runs the command of the last build, with a warning
  project.write(
    "spec/run.ty",
    "[run.hello]\nPrints hello and the arguments, twice.\n",
  );
  let all = expect(&project.tym(&["run", "hello", "x"]), 0);
  assert!(
    all.contains("its text changed after the last build"),
    "{all}"
  );
  assert!(all.contains("hello x"), "{all}");
}

#[test]
fn a_run_section_without_a_command_fails_the_checks() {
  let project = with_run_section();
  let all = expect(&project.tym_with(&["build", "--yes"], "run-missing"), 6);
  let flat = common::flat(&all);
  assert!(
    flat.contains("[run.hello]: no command: the agent did not give a RUN"),
    "{flat}"
  );
  expect(&project.tym(&["discard"]), 0);
  let all = expect(&project.tym(&["run", "hello"]), 2);
  assert!(all.contains("not built yet"), "{all}");
}

#[test]
fn the_prompt_has_no_rule_for_commands_without_a_run_section() {
  let project = Project::new("minimal");
  expect(&project.tym(&["build", "--yes"]), 0);
  let prompt = project.prompt();
  assert!(!prompt.contains("Commands of the project"), "{prompt}");
  assert!(!prompt.contains("RUN ["), "{prompt}");
  let all = expect(&project.tym(&["run"]), 0);
  assert!(all.contains("No command in the specification."), "{all}");
}

#[test]
fn the_dependencies_command_is_written_and_run_after_the_acceptance() {
  let project = Project::new("minimal");
  let all = expect(&project.tym_with(&["build", "--yes"], "deps"), 0);
  let prompt = project.prompt();
  assert!(
    prompt.contains("There is no command for the dependencies yet"),
    "{prompt}"
  );
  assert!(prompt.contains("DEPENDENCIES-COMMAND:"), "{prompt}");
  assert!(
    all.contains("Dependencies command proposed by the agent"),
    "{all}"
  );
  assert!(
    flat(&all).contains(
      "installing the dependencies: mkdir -p deps && echo ok > deps/installed"
    ),
    "{all}"
  );
  assert!(all.contains("Dependencies installed"), "{all}");
  assert!(
    all.find("Accepted").unwrap() < all.find("Dependencies installed").unwrap()
  );
  assert_eq!(project.read("deps/installed"), "ok\n");
  assert!(
    project.read("tymaat.ini").contains(
      "[dependencies]\ncommand = mkdir -p deps && echo ok > deps/installed\n"
    ),
    "{}",
    project.read("tymaat.ini")
  );
  assert!(project.git(&["status", "--porcelain"]).is_empty());
  // the next build knows the command and runs it again
  let spec = project
    .read("spec/main.ty")
    .replace("\"Bye\".", "\"Goodbye\".");
  project.write("spec/main.ty", &spec);
  project.commit("spec: goodbye");
  std::fs::remove_dir_all(project.root.join("deps")).unwrap();
  let all = expect(&project.tym_with(&["build", "--yes"], "farewell"), 0);
  let prompt = project.prompt();
  assert!(
    prompt.contains(
      "`mkdir -p deps && echo ok > deps/installed` installs the dependencies"
    ),
    "{prompt}"
  );
  assert!(!all.contains("Dependencies command proposed"), "{all}");
  assert!(all.contains("Dependencies installed"), "{all}");
  assert_eq!(project.read("deps/installed"), "ok\n");
}

#[test]
fn a_kept_build_and_tym_merge_install_the_dependencies() {
  let project = Project::new("minimal");
  expect(&project.tym_with(&["build", "--keep"], "deps"), 0);
  assert!(project.branch().starts_with("tym/build-"));
  assert_eq!(project.read("deps/installed"), "ok\n");
  std::fs::remove_dir_all(project.root.join("deps")).unwrap();
  let all = expect(&project.tym(&["merge"]), 0);
  assert!(all.contains("Dependencies installed"), "{all}");
  assert_eq!(project.branch(), "master");
  assert_eq!(project.read("deps/installed"), "ok\n");
}

#[test]
fn dependencies_that_git_sees_are_reported() {
  let project = Project::new("minimal");
  let all = expect(&project.tym_with(&["build", "--yes"], "deps-unignored"), 0);
  let all = flat(&all);
  assert!(all.contains("Accepted"), "{all}");
  assert!(
    all.contains(
      "after the command of the dependencies git sees these files: deps/"
    ),
    "{all}"
  );
  assert!(
    all.contains("add the folders of the dependencies to .gitignore"),
    "{all}"
  );
}

#[test]
fn a_failing_dependencies_command_keeps_the_build_accepted() {
  let project = Project::new("minimal");
  let all = expect(&project.tym_with(&["build", "--yes"], "deps-fail"), 0);
  let all = flat(&all);
  assert!(all.contains("Accepted"), "{all}");
  assert!(
    all.contains("the command of the dependencies failed (exit code 4)"),
    "{all}"
  );
  assert!(all.contains("cannot reach the registry"), "{all}");
  assert!(all.contains("dependencies.log"), "{all}");
  assert!(
    all.contains("or change [dependencies] command in tymaat.ini"),
    "{all}"
  );
  assert_eq!(project.branch(), "master");
}

#[test]
fn none_means_nothing_to_install() {
  let project = Project::new("minimal");
  let all = expect(&project.tym_with(&["build", "--yes"], "deps-none"), 0);
  assert!(all.contains("none: nothing to install"), "{all}");
  assert!(!all.contains("installing the dependencies"), "{all}");
  assert!(
    project
      .read("tymaat.ini")
      .contains("[dependencies]\ncommand = none\n"),
    "{}",
    project.read("tymaat.ini")
  );
  let spec = project
    .read("spec/main.ty")
    .replace("\"Bye\".", "\"Goodbye\".");
  project.write("spec/main.ty", &spec);
  project.commit("spec: goodbye");
  expect(&project.tym_with(&["build", "--yes"], "farewell"), 0);
  let prompt = project.prompt();
  assert!(
    prompt.contains("So far nothing has to be installed"),
    "{prompt}"
  );
}

#[test]
fn the_reply_gives_the_dependencies_command() {
  let sections = ["greet"];
  let mut warnings = Vec::new();
  let reply = tymaat::reply::parse(
    "DEPENDENCIES-COMMAND: `npm ci`\n",
    &sections,
    &mut warnings,
  );
  assert_eq!(reply.dependencies_command.as_deref(), Some("npm ci"));
  let reply = tymaat::reply::parse(
    "DEPENDENCIES-COMMAND: None\n",
    &sections,
    &mut warnings,
  );
  assert_eq!(reply.dependencies_command.as_deref(), Some(""));
  let reply = tymaat::reply::parse("TO-SPECIFY: x\n", &sections, &mut warnings);
  assert_eq!(reply.dependencies_command, None);
}

#[test]
fn the_dependencies_command_runs_again_only_when_its_files_change() {
  let project = Project::new("minimal");
  let all = expect(&project.tym_with(&["build", "--yes"], "deps-files"), 0);
  assert!(
    flat(&all).contains("runs again when these change: deps.list"),
    "{all}"
  );
  assert!(all.contains("Dependencies installed"), "{all}");
  assert!(
    project.read("tymaat.ini").contains("files = deps.list\n"),
    "{}",
    project.read("tymaat.ini")
  );
  assert!(
    project
      .root
      .join(".git/tym/dependencies.fingerprint")
      .is_file()
  );
  // a build that does not touch deps.list: nothing installed
  std::fs::remove_dir_all(project.root.join("deps")).unwrap();
  let goodbye = |project: &Project, word: &str| {
    let spec = project
      .read("spec/main.ty")
      .replace("\"Bye\".", &format!("\"{word}\"."))
      .replace("\"Goodbye\".", &format!("\"{word}\"."));
    project.write("spec/main.ty", &spec);
    project.commit(&format!("spec: {word}"));
    std::thread::sleep(std::time::Duration::from_millis(1100));
    expect(&project.tym_with(&["build", "--yes"], "farewell"), 0)
  };
  let all = goodbye(&project, "Goodbye");
  let prompt = project.prompt();
  assert!(
    prompt.contains("It runs again only when one of these files changes"),
    "{prompt}"
  );
  assert!(
    all.contains("Dependencies unchanged: deps.list not run"),
    "{all}"
  );
  assert!(!project.root.join("deps").exists());
  // deps.list changes: installed again
  project.write("deps.list", "two\n");
  project.commit("chore: another dependency");
  let all = goodbye(&project, "Farewell");
  assert!(all.contains("Dependencies installed"), "{all}");
  assert_eq!(project.read("deps/installed"), "ok\n");
}

#[test]
fn the_scope_option_overrides_tymaat_ini_for_one_build() {
  let project = Project::new("minimal");
  let all = expect(&project.tym(&["build", "--yes", "--scope", "complete"]), 0);
  assert!(all.contains("scope: complete"), "{all}");
  assert!(
    project
      .prompt()
      .contains("complete the parts it leaves to\nyou as a careful engineer"),
    "{}",
    project.prompt()
  );
  expect(&project.tym(&["build", "--scope", "everything"]), 2);
  // the old options are gone
  expect(&project.tym(&["build", "--complete"]), 2);
}

#[test]
fn a_failing_build_commit_discards_the_build_and_shows_the_git_error() {
  use std::os::unix::fs::PermissionsExt;
  let project = Project::new("minimal");
  let head = project.git(&["rev-parse", "HEAD"]);
  let hook = project.root.join(".git/hooks/pre-commit");
  std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
  std::fs::write(
    &hook,
    "#!/usr/bin/env bash\necho refused by the hook >&2\nexit 1\n",
  )
  .unwrap();
  std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755))
    .unwrap();
  let all = expect(&project.tym(&["build", "--yes"]), 1);
  assert!(
    flat(&all)
      .contains("the commit of the build failed, so the build is discarded"),
    "{all}"
  );
  assert!(all.contains("refused by the hook"), "{all}");
  assert!(project.builds().is_empty(), "{:?}", project.builds());
  assert_eq!(project.git(&["rev-parse", "HEAD"]), head);
  assert_eq!(project.branch(), "master");
  let worktrees = project.git(&["worktree", "list"]);
  assert_eq!(worktrees.lines().count(), 1, "{worktrees}");
}

/// The project of `Project::new` with its history removed: git is
/// initialized and nothing is committed, as right after `tym init`.
fn without_commit() -> Project {
  let project = Project::new("minimal");
  std::fs::remove_dir_all(project.root.join(".git")).unwrap();
  project.git(&["init", "-q", "-b", "master"]);
  project
}

#[test]
fn the_first_build_offers_the_first_commit() {
  let project = without_commit();
  let Some((all, code)) = project.tym_in_terminal(&["build"], "\na\n") else {
    return;
  };
  assert_eq!(code, 0, "{all}");
  assert!(all.contains("Uncommitted changes\n"), "{all}");
  assert!(all.contains("  new      spec/"), "{all}");
  assert!(
    all.contains("Commit message [spec: first draft]: "),
    "{all}"
  );
  assert!(all.contains("Accepted"), "{all}");
  let log = project.git(&["log", "--format=%s"]);
  let subjects: Vec<&str> = log.lines().collect();
  assert_eq!(subjects.len(), 2, "{log}");
  assert!(subjects[0].starts_with("tym build "), "{log}");
  assert_eq!(subjects[1], "spec: first draft", "{log}");
}

#[test]
fn with_yes_a_repository_without_commit_stops_the_build() {
  let project = without_commit();
  let all = expect(&project.tym(&["build", "--yes"]), 2);
  assert!(all.contains("the repository has no commit"), "{all}");
  assert!(
    flat(&all).contains("tym build offers to commit it"),
    "{all}"
  );
  assert!(project.git(&["branch", "--list"]).is_empty());
}

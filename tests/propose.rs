mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use common::{Project, expect, flat, text};

const MAIN: &str = "spec/main.ty";

/// Runs `tym propose` in a terminal with the keys typed in; skipped when
/// `script` of util-linux is missing.
fn propose(
  project: &Project,
  args: &[&str],
  keys: &str,
  scenario: &str,
  vars: &[(&str, &str)],
) -> Option<(String, i32)> {
  let mut all = vec!["propose"];
  all.extend_from_slice(args);
  project.tym_in_terminal_with(&all, keys, scenario, vars)
}

/// An editor for the tests: a shell script that runs `body` with the file
/// as `$f` (the last argument; before it, `+N`).
fn editor(project: &Project, body: &str) -> PathBuf {
  let path = project.dir.path().join("editor.sh");
  fs::write(
    &path,
    format!("#!/usr/bin/env bash\nf=\"${{@: -1}}\"\necho \"$@\" > \"$f.args\"\n{body}\n"),
  )
  .unwrap();
  fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
  path
}

fn no_worktree_left(project: &Project) {
  assert_eq!(project.git(&["worktree", "list"]).lines().count(), 1);
  assert_eq!(project.git(&["branch", "--list"]).lines().count(), 1);
}

#[test]
fn uncommitted_changes_are_seen_by_the_agent_and_kept() {
  let project = Project::new("minimal");
  let head = project.git(&["rev-parse", "HEAD"]);
  let before = project.read(MAIN);
  project.write(MAIN, &format!("{before}Uncommitted line.\n"));
  project.write("notes/todo.txt", "a new file, not added\n");
  let Some((all, code)) =
    propose(&project, &["blank names"], "aaw", "propose-ok", &[])
  else {
    return;
  };
  assert_eq!(code, 0, "{all}");
  let main = project.read(MAIN);
  assert!(main.contains("An empty or blank name gives"), "{main}");
  assert!(
    main.ends_with("Uncommitted line.\nA blank name gives Bye, world!.\n"),
    "{main}"
  );
  let flat_all = flat(&all);
  assert!(!flat_all.contains("outside spec/"), "{all}");
  assert!(flat_all.contains("not committed before"), "{all}");
  // the index and the branch of the author are as before
  assert_eq!(project.git(&["diff", "--cached", "--name-only"]), "");
  let status = project.git(&["status", "--porcelain"]);
  assert!(status.contains("M spec/main.ty"), "{status}");
  assert!(status.contains("?? notes/"), "{status}");
  assert_eq!(project.git(&["rev-parse", "HEAD"]), head);
  no_worktree_left(&project);
}

#[test]
fn without_a_terminal_nothing_is_asked() {
  let project = Project::new("minimal");
  let out = project.tym_with(&["propose", "something"], "propose-ok");
  let all = flat(&expect(&out, 2));
  assert!(all.contains("no terminal to review the proposals"), "{all}");
  assert!(project.prompt().is_empty());
}

#[test]
fn input_files_are_checked_before_the_agent() {
  let project = Project::new("minimal");
  let missing = project.dir.path().join("missing.log");
  let Some((all, code)) = propose(
    &project,
    &["--from-file", missing.to_str().unwrap()],
    "",
    "propose-ok",
    &[],
  ) else {
    return;
  };
  assert_eq!(code, 1, "{all}");
  assert!(flat(&all).contains("cannot read the file"), "{all}");

  let binary = project.dir.path().join("data.bin");
  fs::write(&binary, [0u8, 159, 146, 150, 255]).unwrap();
  let (all, code) = propose(
    &project,
    &["--from-file", binary.to_str().unwrap()],
    "",
    "propose-ok",
    &[],
  )
  .unwrap();
  assert_eq!(code, 2, "{all}");
  assert!(flat(&all).contains("neither text nor an image"), "{all}");
  assert!(project.prompt().is_empty());
}

#[test]
fn the_prompt_has_the_text_the_files_and_the_images() {
  let project = Project::new("minimal");
  let log = project.dir.path().join("error.log");
  fs::write(&log, "TypeError: name.trim is not a function\n").unwrap();
  let image = project.dir.path().join("screen.png");
  fs::write(&image, [137u8, 80, 78, 71, 0, 1, 2]).unwrap();
  let Some((all, code)) = propose(
    &project,
    &[
      "a blank name breaks the greeting",
      "--from-file",
      log.to_str().unwrap(),
      "--from-file",
      image.to_str().unwrap(),
    ],
    "",
    "propose-none",
    &[],
  ) else {
    return;
  };
  assert_eq!(code, 0, "{all}");
  let prompt = project.prompt();
  let text_at = prompt.find("a blank name breaks the greeting").unwrap();
  let log_at = prompt.find("TypeError: name.trim").unwrap();
  let image_at = prompt.find("### Image: .tym-input/screen.png").unwrap();
  assert!(text_at < log_at && log_at < image_at, "{prompt}");
  // the copies are in the worktree while the agent works
  let inputs =
    fs::read_to_string(project.dir.path().join("prompt.md.inputs")).unwrap();
  assert!(inputs.contains(".tym-input/error.log"), "{inputs}");
  assert!(inputs.contains(".tym-input/screen.png"), "{inputs}");
  let all = flat(&all);
  assert!(all.contains("input: 12 words, 2 files (error.log, screen.png)"));
  assert!(all.contains("No change proposed."), "{all}");
  assert!(all.contains("Not covered: the error comes from the network"));
  assert!(project.git(&["status", "--porcelain"]).is_empty());
  no_worktree_left(&project);
}

#[test]
fn accepted_proposals_are_written_at_the_end() {
  let project = Project::new("minimal");
  let before = project.read(MAIN);
  let Some((all, code)) =
    propose(&project, &["blank names"], "aaw", "propose-ok", &[])
  else {
    return;
  };
  assert_eq!(code, 0, "{all}");
  let main = project.read(MAIN);
  assert!(main.contains("An empty or blank name gives"), "{main}");
  assert!(
    main.ends_with("A blank name gives Bye, world!.\n"),
    "{main}"
  );
  assert_ne!(main, before);
  let all = flat(&all);
  assert!(
    all.contains("Proposal 1 of 2 ─") && all.contains("to decide ──"),
    "{all}"
  );
  assert!(
    all.contains(
      "replace spec/main.ty:3 [greet] why blank names are not described"
    ),
    "{all}"
  );
  assert!(all.contains("- 3 │ An empty name gives"), "{all}");
  assert!(all.contains("+ 3 │ An empty or blank name gives"), "{all}");
  assert!(all.contains("add spec/main.ty:12 [farewell]"), "{all}");
  assert!(all.contains("Not covered: names longer than 100 characters"));
  assert!(all.contains("Written 2 proposals"), "{all}");
  assert!(all.contains("next: git diff spec/"), "{all}");
  // nothing is committed
  assert_eq!(project.git(&["status", "--porcelain"]), "M spec/main.ty");
  let logs = project.root.join(".git/tym");
  let log = fs::read_dir(&logs)
    .unwrap()
    .flatten()
    .find(|e| e.file_name().to_string_lossy().ends_with(".proposals.json"))
    .map(|e| fs::read_to_string(e.path()).unwrap())
    .unwrap();
  assert!(log.contains("\"written\""), "{log}");
  assert!(log.contains("accepted"), "{log}");
  no_worktree_left(&project);
}

#[test]
fn a_rejected_proposal_is_not_written() {
  let project = Project::new("minimal");
  let Some((all, code)) =
    propose(&project, &["blank names"], "arw", "propose-ok", &[])
  else {
    return;
  };
  assert_eq!(code, 0, "{all}");
  let main = project.read(MAIN);
  assert!(main.contains("An empty or blank name gives"), "{main}");
  assert!(!main.contains("A blank name gives Bye"), "{main}");
  assert!(
    flat(&all).contains("Summary: accepted 1, edited 0, rejected 1"),
    "{all}"
  );
}

#[test]
fn quitting_writes_nothing() {
  let project = Project::new("minimal");
  let before = project.read(MAIN);
  let Some((all, code)) =
    propose(&project, &["blank names"], "aqq", "propose-ok", &[])
  else {
    return;
  };
  assert_eq!(code, 7, "{all}");
  assert_eq!(project.read(MAIN), before);
  assert!(flat(&all).contains("Nothing written"), "{all}");
  no_worktree_left(&project);
}

#[test]
fn writing_with_nothing_accepted_is_refused() {
  let project = Project::new("minimal");
  let Some((all, code)) =
    propose(&project, &["blank names"], "rrwq", "propose-ok", &[])
  else {
    return;
  };
  assert_eq!(code, 7, "{all}");
  assert!(flat(&all).contains("nothing accepted"), "{all}");
}

#[test]
fn moving_back_changes_a_decision() {
  let project = Project::new("minimal");
  // accept both, go back from the summary to the second, reject it
  let Some((all, code)) =
    propose(&project, &["blank names"], "aahrw", "propose-ok", &[])
  else {
    return;
  };
  assert_eq!(code, 0, "{all}");
  let main = project.read(MAIN);
  assert!(main.contains("An empty or blank name gives"), "{main}");
  assert!(!main.contains("A blank name gives Bye"), "{main}");
}

#[test]
fn at_most_three_proposals_are_shown() {
  let project = Project::new("minimal");
  let Some((all, code)) =
    propose(&project, &["more sections"], "aaaw", "propose-many", &[])
  else {
    return;
  };
  assert_eq!(code, 0, "{all}");
  let all = flat(&all);
  assert!(all.contains("Proposal 1 of 3"), "{all}");
  assert!(all.contains("2 more changes not shown"), "{all}");
  assert!(project.root.join("spec/extra3.ty").is_file());
  assert!(!project.root.join("spec/extra4.ty").exists());
  assert_eq!(project.read("spec/extra1.ty"), "[extra1]\nText 1.\n");
}

#[test]
fn a_long_proposal_is_dropped() {
  let project = Project::new("minimal");
  let Some((all, code)) =
    propose(&project, &["sections"], "aw", "propose-long", &[])
  else {
    return;
  };
  assert_eq!(code, 0, "{all}");
  let all = flat(&all);
  assert!(
    all.contains("Too long, dropped (more than 8 lines)"),
    "{all}"
  );
  assert!(all.contains("spec/long.ty:1 [long], 12 lines"), "{all}");
  assert!(project.root.join("spec/short.ty").is_file());
  assert!(!project.root.join("spec/long.ty").exists());
}

#[test]
fn a_new_file_is_created() {
  let project = Project::new("minimal");
  let Some((all, code)) =
    propose(&project, &["a section"], "aw", "propose-new-file", &[])
  else {
    return;
  };
  assert_eq!(code, 0, "{all}");
  assert!(
    flat(&all).contains("new file spec/extra.ty [extra]"),
    "{all}"
  );
  assert_eq!(project.read("spec/extra.ty"), "[extra]\nA new section.\n");
}

#[test]
fn changes_outside_the_specification_are_ignored() {
  let project = Project::new("minimal");
  let Some((all, code)) =
    propose(&project, &["blank names"], "aaw", "propose-code", &[])
  else {
    return;
  };
  assert_eq!(code, 0, "{all}");
  assert!(flat(&all).contains("changed 1 file outside spec/: ignored"));
  assert!(!project.root.join("src/x.mjs").exists());
}

#[test]
fn an_edit_in_the_editor_goes_into_the_proposal() {
  let project = Project::new("minimal");
  let script = editor(&project, "printf 'Written by a human.\\n' >> \"$f\"");
  let Some((all, code)) = propose(
    &project,
    &["blank names"],
    "eqw",
    "propose-ok",
    &[("EDITOR", script.to_str().unwrap()), ("VISUAL", "")],
  ) else {
    return;
  };
  assert_eq!(code, 0, "{all}");
  let main = project.read(MAIN);
  // the first proposal, edited: its change and the line added by a human
  assert!(main.contains("An empty or blank name gives"), "{main}");
  assert!(main.ends_with("Written by a human.\n"), "{main}");
  // the second, still to decide when w was pressed: not written
  assert!(!main.contains("A blank name gives Bye"), "{main}");
  // the editor opened at the line of the proposal, on a .ty file
  let args = fs::read_dir(project.root.join(".git/tym"))
    .unwrap()
    .flatten()
    .find(|e| e.path().is_dir())
    .map(|e| e.path().join("edit/spec/main.ty.args"))
    .unwrap();
  let args = fs::read_to_string(args).unwrap();
  assert!(args.starts_with("+3 "), "{args}");
  assert!(args.trim_end().ends_with("edit/spec/main.ty"), "{args}");
}

/// The variables of a test of the text box: the keys wait for the raw
/// mode, and no clipboard of the machine running the tests is read.
fn box_vars<'a>(extra: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
  let mut vars = vec![
    ("TYM_TEST_KEYS_AFTER", "1500"),
    ("WAYLAND_DISPLAY", ""),
    ("DISPLAY", ""),
  ];
  vars.extend_from_slice(extra);
  vars
}

#[test]
fn without_input_a_text_box_opens() {
  let project = Project::new("minimal");
  let Some((all, code)) = propose(
    &project,
    &[],
    "Il saluto vuoto\\\rnon va.\r\r",
    "propose-none",
    &box_vars(&[]),
  ) else {
    return;
  };
  assert_eq!(code, 0, "{all}");
  assert!(flat(&all).contains("Describe the problem"), "{all}");
  let prompt = project.prompt();
  assert!(prompt.contains("Il saluto vuoto\nnon va."), "{prompt}");
}

#[test]
fn esc_in_the_text_box_stops() {
  let project = Project::new("minimal");
  let Some((all, code)) = propose(
    &project,
    &[],
    "half a text\x1b",
    "propose-none",
    &box_vars(&[]),
  ) else {
    return;
  };
  assert_eq!(code, 7, "{all}");
  assert!(flat(&all).contains("stopped before sending"), "{all}");
  assert!(project.prompt().is_empty());
}

#[test]
fn ctrl_g_opens_the_editor_on_the_text_of_the_box() {
  let project = Project::new("minimal");
  let script = editor(&project, "printf ' vuoto non va.\\n' >> \"$f\"");
  let Some((all, code)) = propose(
    &project,
    &[],
    "Il saluto\x07\r\r",
    "propose-none",
    &box_vars(&[("EDITOR", script.to_str().unwrap()), ("VISUAL", "")]),
  ) else {
    return;
  };
  assert_eq!(code, 0, "{all}");
  let prompt = project.prompt();
  assert!(prompt.contains("Il saluto vuoto non va."), "{prompt}");
}

#[test]
fn ctrl_v_pastes_the_image_of_the_clipboard() {
  let project = Project::new("minimal");
  let bin = project.dir.path().join("bin");
  fs::create_dir_all(&bin).unwrap();
  let xclip = bin.join("xclip");
  fs::write(
    &xclip,
    "#!/usr/bin/env bash\nif [[ \"$*\" == *TARGETS* ]]; then\n  \
     printf 'TARGETS\\nimage/png\\n'\nelse\n  printf '\\x89PNG fake'\nfi\n",
  )
  .unwrap();
  fs::set_permissions(&xclip, fs::Permissions::from_mode(0o755)).unwrap();
  let path = format!(
    "{}:{}:{}",
    bin.display(),
    common::fixtures().join("agent").display(),
    std::env::var("PATH").unwrap()
  );
  let mut vars = box_vars(&[]);
  vars.retain(|(n, _)| *n != "DISPLAY");
  vars.push(("DISPLAY", ":0"));
  vars.push(("PATH", &path));
  let Some((all, code)) =
    propose(&project, &[], "see\x16\r\r", "propose-none", &vars)
  else {
    return;
  };
  assert_eq!(code, 0, "{all}");
  assert!(flat(&all).contains("1 file (image-1.png)"), "{all}");
  let prompt = project.prompt();
  assert!(prompt.contains("see [Image #1]"), "{prompt}");
  assert!(
    prompt.contains("### Image #1: .tym-input/image-1.png"),
    "{prompt}"
  );
}

#[test]
fn a_dropped_image_file_becomes_an_image() {
  let project = Project::new("minimal");
  let shot = project.dir.path().join("my shot.png");
  fs::write(&shot, b"\x89PNG fake").unwrap();
  let keys = format!("error: \x1b[200~'{}'\x1b[201~\r\r", shot.display());
  let Some((all, code)) =
    propose(&project, &[], &keys, "propose-none", &box_vars(&[]))
  else {
    return;
  };
  assert_eq!(code, 0, "{all}");
  let prompt = project.prompt();
  assert!(prompt.contains("error: [Image #1]"), "{prompt}");
  assert!(
    prompt.contains("### Image #1: .tym-input/image-1.png"),
    "{prompt}"
  );
}
#[test]
fn a_failed_agent_writes_nothing() {
  let project = Project::new("minimal");
  let before = project.read(MAIN);
  let Some((all, code)) = propose(&project, &["blank names"], "", "fail", &[])
  else {
    return;
  };
  assert_eq!(code, 5, "{all}");
  assert!(flat(&all).contains("nothing written"), "{all}");
  assert_eq!(project.read(MAIN), before);
  no_worktree_left(&project);
}

#[test]
fn the_help_names_the_command() {
  let project = Project::new("minimal");
  let out = project.tym(&["propose", "--help"]);
  let all = text(&out);
  assert!(all.contains("--from-file"), "{all}");
}

#[test]
fn editing_an_accepted_proposal_does_not_apply_it_twice() {
  let project = Project::new("minimal");
  let script = editor(&project, "true");
  // accept both, go back to the second (an addition) and open the editor
  let Some((all, code)) = propose(
    &project,
    &["blank names"],
    "aahew",
    "propose-ok",
    &[("EDITOR", script.to_str().unwrap()), ("VISUAL", "")],
  ) else {
    return;
  };
  assert_eq!(code, 0, "{all}");
  let main = project.read(MAIN);
  assert_eq!(main.matches("A blank name gives Bye, world!.").count(), 1);
  assert_eq!(main.matches("An empty or blank name gives").count(), 1);
}

#[test]
fn a_wide_terminal_shows_every_line_of_the_specification_whole() {
  let project = Project::new("minimal");
  let Some((all, code)) = propose(
    &project,
    &["long lines"],
    "qq",
    "propose-wide",
    &[("TYM_TEST_COLUMNS", "100")],
  ) else {
    return;
  };
  assert_eq!(code, 7, "{all}");
  // 80 columns of the specification and 8 of the gutter, on one line
  assert!(
    all.lines().any(|l| l.contains(
      "│ Every name of a person is greeted with the same words, whatever its language is."
    )),
    "{all}"
  );
}

//! `tym build`: the agent writes code and tests of the sections to build,
//! on a branch, in a worktree in the cache; the author accepts, discards or
//! keeps the result.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::agent::{self, AgentRun, Status as AgentStatus};
use crate::commands::check;
use crate::config::{self, Config, Scope};
use crate::examples::{self, Example};
use crate::gitops;
use crate::outcome::{Fail, Outcome, Problem, Res};
use crate::prompt;
use crate::reply::{self, Reply};
use crate::report::{
  self, ADDED, CHANGED, DECISION, ERROR, GOOD, HEADING, LABEL, NOTE, PROPOSED,
  REMOVED, TO_SPECIFY, WARNING,
};
use crate::spec::Spec;
use crate::state::{self, Change, Files, SectionChange};
use crate::testrun::{self, Status, TestRun};

/// Mark at the end of the subject of a build commit whose checks failed.
pub const CHECKS_FAILED: &str = "(checks failed)";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
  Ask,
  Accept,
  Discard,
  Keep,
}

pub struct Options {
  pub mode: Mode,
  pub scope: Option<Scope>,
}

static STOP: AtomicBool = AtomicBool::new(false);
/// How many times Ctrl-C was pressed while the build runs.
static PRESSES: AtomicU8 = AtomicU8::new(0);
/// 0: other, 1: waiting for the answer of the author.
static PHASE: AtomicU8 = AtomicU8::new(0);
static BRANCH: Mutex<String> = Mutex::new(String::new());

fn install_ctrl_c() {
  let _ = ctrlc::set_handler(|| {
    if PHASE.load(Ordering::SeqCst) == 1 {
      let branch = BRANCH.lock().map(|b| b.clone()).unwrap_or_default();
      crate::errln!(
        "\nkept: {branch}; accept it with tym merge {branch}, or discard it \
         with tym discard {branch}"
      );
      std::process::exit(0);
    }
    let presses = PRESSES.fetch_add(1, Ordering::SeqCst);
    STOP.store(true, Ordering::SeqCst);
    match presses {
      0 => {
        crate::errln!("\nstopping the agent and discarding the build...")
      }
      1 => crate::errln!(
        "\nstill stopping: a few seconds; Ctrl-C again quits at once and \
         leaves the build to tym discard"
      ),
      _ => std::process::exit(130),
    }
  });
}

/// `AAAAMMGG-HHMMSS` in UTC.
pub fn stamp(now: SystemTime) -> String {
  let secs = now
    .duration_since(UNIX_EPOCH)
    .map(|d| d.as_secs())
    .unwrap_or(0);
  let days = (secs / 86_400) as i64;
  let rest = secs % 86_400;
  // days since 1970-01-01 to a civil date (Howard Hinnant's algorithm)
  let z = days + 719_468;
  let era = z.div_euclid(146_097);
  let doe = z.rem_euclid(146_097);
  let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
  let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
  let mp = (5 * doy + 2) / 153;
  let day = doy - (153 * mp + 2) / 5 + 1;
  let month = if mp < 10 { mp + 3 } else { mp - 9 };
  let year = yoe + era * 400 + i64::from(month <= 2);
  format!(
    "{year:04}{month:02}{day:02}-{:02}{:02}{:02}",
    rest / 3600,
    rest % 3600 / 60,
    rest % 60
  )
}

pub fn cache_dir() -> PathBuf {
  if let Some(dir) =
    std::env::var_os("XDG_CACHE_HOME").filter(|d| !d.is_empty())
  {
    return PathBuf::from(dir);
  }
  let home = std::env::var_os("HOME").unwrap_or_default();
  PathBuf::from(home).join(".cache")
}

/// Where a file of the build belongs.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Classified {
  /// Test files named after a section to build.
  pub section_tests: BTreeMap<String, Vec<(char, String)>>,
  /// Test files named after another section: (status, file, section).
  pub other_tests: Vec<(char, String, String)>,
  pub shared_tests: Vec<(char, String)>,
  /// Code files declared by one section only.
  pub section_code: BTreeMap<String, Vec<(char, String)>>,
  /// Code files declared by more sections: (status, file, sections).
  pub shared_code: Vec<(char, String, Vec<String>)>,
  pub unattributed: Vec<(char, String)>,
  pub decisions: Vec<(char, String)>,
  pub protected: Vec<(char, String)>,
  /// Test results that git does not ignore.
  pub results: Vec<String>,
  /// Folder of the code with a final `/`; empty: the root.
  #[serde(default)]
  pub code: String,
  /// Files outside the folder of the code, the specification, `.tym/` and
  /// the decisions; classified as the others too.
  #[serde(default)]
  pub outside: Vec<(char, String)>,
}

pub fn is_test_file(path: &str) -> bool {
  let mut parts: Vec<&str> = path.split('/').collect();
  let name = parts.pop().unwrap_or_default();
  parts
    .iter()
    .any(|p| matches!(*p, "test" | "tests" | "__tests__"))
    || name.contains(".test.")
    || name.contains("_test.")
    || name.contains(".spec.")
}

/// The section a test file is named after: `process.redirect` for
/// `test/process.redirect.test.ts`.
pub fn test_owner(path: &str) -> String {
  let name = path.rsplit('/').next().unwrap_or(path);
  for marker in [".test.", ".spec.", "_test."] {
    if let Some(at) = name.find(marker) {
      return name[..at].to_string();
    }
  }
  match name.rfind('.') {
    Some(at) if at > 0 => name[..at].to_string(),
    _ => name.to_string(),
  }
}

/// The section a test file belongs to: the longest prefix of its name, cut
/// at dots, that is the path of a section (`greet.examples` gives `greet`).
pub fn section_of_test(
  name: &str,
  spec: &Spec,
  built: &BTreeSet<String>,
) -> Option<String> {
  let mut candidate = name;
  loop {
    if built.contains(candidate) || spec.get(candidate).is_some() {
      return Some(candidate.to_string());
    }
    candidate = &candidate[..candidate.rfind('.')?];
  }
}

/// Sorts the changed files of a build.
pub fn classify(
  diff: &[(char, String)],
  spec: &Spec,
  built: &BTreeSet<String>,
  reply: &Reply,
  config: &Config,
) -> Classified {
  let mut c = Classified::default();
  let spec_dir = format!("{}/", config.spec_dir.trim_end_matches('/'));
  let decisions_dir = format!("{}/", config.decisions_dir);
  let results = config.results_ignore();
  let code = config.code_prefix();
  c.code = code.clone();
  for (status, path) in diff {
    let entry = (*status, path.clone());
    // the test results are not part of the build, even if git sees them
    if path.starts_with(&results) || *path == config.test_junit {
      c.results.push(path.clone());
      continue;
    }
    if !code.is_empty()
      && !path.starts_with(&code)
      && !path.starts_with(&spec_dir)
      && path != config::FILE
      && !path.starts_with(".tym/")
      && !path.starts_with(&decisions_dir)
    {
      c.outside.push(entry.clone());
    }
    if path.starts_with(&spec_dir)
      || path == config::FILE
      || path.starts_with(".tym/")
    {
      c.protected.push(entry);
    } else if path.starts_with(&decisions_dir) {
      c.decisions.push(entry);
    } else if is_test_file(path) {
      match section_of_test(&test_owner(path), spec, built) {
        Some(owner) if built.contains(&owner) => {
          c.section_tests.entry(owner).or_default().push(entry);
        }
        Some(owner) => c.other_tests.push((*status, path.clone(), owner)),
        None => c.shared_tests.push(entry),
      }
    } else {
      let owners = reply.owners(path);
      match owners.as_slice() {
        [] => c.unattributed.push(entry),
        [one] => c
          .section_code
          .entry(one.to_string())
          .or_default()
          .push(entry),
        many => c.shared_code.push((
          *status,
          path.clone(),
          many.iter().map(|s| s.to_string()).collect(),
        )),
      }
    }
  }
  c
}

/// `run.tsv` after a build: the commands of the sections built replace the
/// old ones; those of removed sections go.
pub fn update_commands(
  old: &state::Commands,
  built: &BTreeSet<String>,
  removed: &BTreeSet<String>,
  reply: &Reply,
) -> state::Commands {
  let mut commands = old.clone();
  commands
    .rows
    .retain(|s, _| !removed.contains(s) && !built.contains(s));
  for (section, command) in &reply.run {
    if built.contains(section) {
      commands.rows.insert(section.clone(), command.clone());
    }
  }
  commands
}

/// `files.tsv` after a build.
pub fn update_files(
  old: &Files,
  diff: &[(char, String)],
  built: &BTreeSet<String>,
  removed: &BTreeSet<String>,
  classified: &Classified,
) -> Files {
  let deleted: BTreeSet<&str> = diff
    .iter()
    .filter(|(s, _)| *s == 'D')
    .map(|(_, p)| p.as_str())
    .collect();
  let mut files = Files::default();
  for (section, file) in &old.rows {
    if !removed.contains(section) && !deleted.contains(file.as_str()) {
      files.rows.insert((section.clone(), file.clone()));
    }
  }
  let mut add = |section: &str, status: char, file: &str| {
    if status != 'D' {
      files.rows.insert((section.to_string(), file.to_string()));
    }
  };
  for (section, list) in &classified.section_tests {
    for (s, f) in list {
      add(section, *s, f);
    }
  }
  for (section, list) in &classified.section_code {
    for (s, f) in list {
      add(section, *s, f);
    }
  }
  for (s, f, sections) in &classified.shared_code {
    for section in sections {
      add(section, *s, f);
    }
  }
  for (s, f) in &classified.unattributed {
    for section in built {
      add(section, *s, f);
    }
  }
  files
}

/// The names of the ADR files in a folder.
fn adr_files(dir: &Path) -> BTreeSet<String> {
  fs::read_dir(dir)
    .map(|entries| {
      entries
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".md"))
        .collect()
    })
    .unwrap_or_default()
}

/// Title and status of a decision file in the worktree.
/// A decision written or changed by a build.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DecisionEntry {
  /// `new`, `changed`, `superseded` or `removed`.
  pub kind: String,
  pub title: String,
  pub file: String,
}

impl DecisionEntry {
  /// The entry after two spaces: the kind, then the title wrapped under its
  /// first word, then the file on its own line, aligned with the title.
  fn render(&self, width: usize) -> String {
    let style = match self.kind.as_str() {
      "removed" => REMOVED,
      "new" => ADDED,
      _ => CHANGED,
    };
    let column = 2 + 11;
    let pad = " ".repeat(column);
    format!(
      "{style}{:<10}{style:#} {}\n{pad}{NOTE}{}{NOTE:#}",
      self.kind,
      report::wrap(&self.title, column, column, width),
      self.file
    )
  }
}

fn decision_entry(dir: &Path, status: char, file: &str) -> DecisionEntry {
  let text = fs::read_to_string(dir.join(file)).unwrap_or_default();
  let title = text
    .lines()
    .find_map(|l| l.strip_prefix("# "))
    .unwrap_or(file)
    .trim()
    .to_string();
  let superseded = text.lines().any(|l| {
    l.trim_start_matches(['-', '*', ' '])
      .to_lowercase()
      .starts_with("status: superseded")
  });
  let kind = match (status, superseded) {
    ('D', _) => "removed",
    (_, true) => "superseded",
    ('A', _) => "new",
    _ => "changed",
  };
  DecisionEntry {
    kind: kind.into(),
    title,
    file: file.into(),
  }
}

pub fn run(dir: &Path, options: Options) -> Res<Outcome> {
  let mut warnings = Vec::new();
  let root = gitops::toplevel(dir)?;
  let config = config::load(&root, &mut warnings)?;
  // before the first commit everything is uncommitted: tym build offers
  // the first commit as for any other change
  let first = !gitops::has_commit(&root);
  if first && (options.mode != Mode::Ask || gitops::is_clean(&root)?) {
    return Err(Fail::usage(
      root.display().to_string(),
      "the repository has no commit",
      "commit the specification first: git add -A && git commit -m \
       \"spec: first draft\"; without --yes, --discard and --keep, tym \
       build offers to commit it",
    ));
  }
  let base = gitops::current_branch(&root)?;
  if gitops::is_build_branch(&base) {
    let back = gitops::config_get(&root, &format!("branch.{base}.tymbase"))
      .unwrap_or_else(|| "<your branch>".into());
    return Err(Fail::usage(
      &base,
      "this is the branch of a kept build",
      format!(
        "accept it with tym merge, discard it with tym discard, or go back \
         with git checkout {back}"
      ),
    ));
  }
  if base == "HEAD" {
    return Err(Fail::usage(
      root.display().to_string(),
      "HEAD is detached",
      "check out a branch first, for example git checkout master",
    ));
  }
  // the build starts from a commit: uncommitted changes are committed
  // first, only when the author sees them and gives the message
  let dirty = !gitops::is_clean(&root)?;
  if dirty && options.mode != Mode::Ask {
    return Err(Fail::usage(
      root.display().to_string(),
      "there are uncommitted changes",
      "commit them first, so that the build starts from a known state; \
       without --yes, --discard and --keep, tym build offers to commit them",
    ));
  }
  if options.mode == Mode::Ask && !std::io::stdin().is_terminal() {
    return Err(Fail::usage(
      "tym build",
      "no terminal to ask whether to accept the build",
      "add --yes, --discard or --keep",
    ));
  }
  let spec = match crate::spec::load(&root, &config, &mut warnings) {
    Ok(spec) => spec,
    Err(mut fail) => {
      fail.problems.extend(warnings);
      if fail.outcome == Outcome::SpecErrors {
        check::print_spec_errors(&fail.problems);
        return Ok(Outcome::SpecErrors);
      }
      return Err(fail);
    }
  };
  let agent = agent::from_config(&config);
  agent.ready()?;
  let lock = state::read_lock(&root, &mut warnings)?;
  let old_files = state::read_files(&root, &mut warnings)?;
  let old_commands = state::read_commands(&root, &mut warnings)?;
  let examples_lock = state::read_examples_lock(&root, &mut warnings)?;
  let kept = gitops::build_branches(&root)?;
  if !kept.is_empty() {
    warnings.push(Problem::warning(
      "tym build",
      format!("kept builds not merged yet: {}", kept.join(", ")),
      format!(
        "this build starts from {base} without them; merge or discard them \
         first to avoid conflicts on .tym/"
      ),
    ));
  }
  report::problems(&warnings);
  warnings.clear();
  let changes = state::changes(&spec, &lock);
  if changes.is_empty() {
    report::line(
      "Nothing to build: every section matches the last accepted build.",
    );
    report::next("tym test", "to run the tests");
    return Ok(Outcome::Ok);
  }
  let scope = options.scope.unwrap_or(config.build_scope);
  let stamp = stamp(SystemTime::now());
  let logs = gitops::log_dir(&root)?;
  let prefix = logs.join(&stamp);

  crate::outln!("{HEADING}Build {stamp}{HEADING:#}");
  report::line(&format!("{NOTE}scope: {}{NOTE:#}", scope.name()));
  check::print_changes(&spec, &changes);
  // before the handler of Ctrl-C: at the question Ctrl-C ends tym
  if dirty && let Some(outcome) = commit_first(&root, &config, &changes, first)?
  {
    return Ok(outcome);
  }
  install_ctrl_c();

  // contradictions: a call of its own, before any branch exists
  let check_seconds = match check_contradictions(
    &root,
    &config,
    &spec,
    &changes,
    agent.as_ref(),
    &prefix,
  )? {
    Ok(seconds) => seconds,
    Err(outcome) => return Ok(outcome),
  };

  // branch and worktree
  let branch = format!("{}{stamp}", gitops::BUILD_PREFIX);
  let project = root
    .file_name()
    .map(|n| n.to_string_lossy().to_string())
    .unwrap_or_else(|| "project".into());
  let worktree = cache_dir()
    .join("tymaat/builds")
    .join(format!("{project}-{stamp}"));
  if let Some(parent) = worktree.parent() {
    fs::create_dir_all(parent).map_err(|e| {
      Fail::system(
        parent.display().to_string(),
        format!("cannot create the folder of the builds: {e}"),
        "check the permissions of the cache folder",
      )
    })?;
  }
  let base_commit = gitops::head(&root)?;
  gitops::worktree_add(&root, &worktree, &branch, &base_commit)?;
  gitops::config_set(&root, &format!("branch.{branch}.tymbase"), &base)?;
  gitops::config_set(
    &root,
    &format!("branch.{branch}.tymcommit"),
    &base_commit,
  )?;

  // examples: read again when their text changed, locked otherwise
  let ex_plan = examples::plan(&spec, &examples_lock, &root);
  for section in ex_plan.read.iter().chain(&ex_plan.drop) {
    let _ = fs::remove_file(worktree.join(examples::file_of(section)));
  }
  let to_read: Vec<prompt::ToRead> = ex_plan
    .read
    .iter()
    .map(|s| prompt::ToRead {
      path: s.clone(),
      location: spec.get(s).map(|x| x.location()).unwrap_or_default(),
    })
    .collect();
  let text = prompt::build(&config, scope, &spec, &changes, &to_read);
  let _ = fs::write(logs.join(format!("{stamp}.prompt.md")), &text);

  let working = format!(
    "The agent is working in {}. This can take several minutes.",
    worktree.display()
  );
  report::line(&format!(
    "\n{}",
    report::wrap(&working, 0, 0, report::width())
  ));

  report::line(&format!(
    "{NOTE}Choices and decisions of the agent appear here as it makes them; \
     Ctrl-C stops the build.{NOTE:#}"
  ));
  let choices_log = logs.join(format!("{stamp}.choices.txt"));
  let decisions_path = worktree.join(&config.decisions_dir);
  let mut seen = adr_files(&decisions_path);
  let started = std::time::Instant::now();
  let ticker = report::Ticker::start("working");
  let mut progress = |choices: &[String], usage: agent::Usage| {
    if usage != agent::Usage::default() {
      ticker.tokens(usage.tokens_in, usage.tokens_out);
    }
    let seconds = started.elapsed().as_secs();
    for choice in choices {
      ticker.println(&format!(
        "  {LABEL}choice{LABEL:#}    {}  {NOTE}{}{NOTE:#}",
        with_room(choice, seconds),
        report::duration(seconds)
      ));
      if let Ok(mut log) = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&choices_log)
      {
        let _ = writeln!(log, "{seconds} s\t{choice}");
      }
    }
    for name in adr_files(&decisions_path) {
      if seen.contains(&name) {
        continue;
      }
      let text =
        fs::read_to_string(decisions_path.join(&name)).unwrap_or_default();
      let Some(title) = text.lines().find_map(|l| l.strip_prefix("# ")) else {
        continue;
      };
      seen.insert(name);
      let seconds = started.elapsed().as_secs();
      ticker.println(&format!(
        "  {DECISION}decision{DECISION:#}  {}  {NOTE}{}{NOTE:#}",
        with_room(title.trim(), seconds),
        report::duration(seconds)
      ));
    }
  };
  let run = agent.run(
    &worktree,
    &text,
    config.agent_timeout,
    &prefix,
    &STOP,
    &mut progress,
  )?;
  drop(ticker);
  if run.status != AgentStatus::Finished || STOP.load(Ordering::SeqCst) {
    return Ok(agent_failed(&root, &run, &branch, &worktree, &prefix));
  }

  // the reply of the agent
  let mut names: Vec<&str> =
    spec.sections.iter().map(|s| s.path.as_str()).collect();
  names.extend(
    changes
      .iter()
      .filter(|c| c.change == Change::Removed)
      .map(|c| c.path.as_str()),
  );
  let reply = reply::parse(&run.reply, &names, &mut warnings);

  // checks
  let mut failed: Vec<Problem> = Vec::new();
  let before = gitops::diff_status(&worktree, &base_commit)?;
  let built: BTreeSet<String> = changes
    .iter()
    .filter(|c| c.change != Change::Removed)
    .map(|c| c.path.clone())
    .collect();
  let removed: BTreeSet<String> = changes
    .iter()
    .filter(|c| c.change == Change::Removed)
    .map(|c| c.path.clone())
    .collect();
  let allowed: BTreeSet<String> = ex_plan
    .read
    .iter()
    .chain(&ex_plan.drop)
    .map(|s| examples::file_of(s))
    .collect();
  let protected: Vec<String> =
    classify(&before, &spec, &built, &reply, &config)
      .protected
      .iter()
      .filter(|(_, p)| !allowed.contains(p))
      .map(|(s, p)| format!("{s} {p}"))
      .collect();
  if !protected.is_empty() {
    failed.push(Problem::error(
      "protected files",
      format!("the agent changed: {}", protected.join(", ")),
      "they belong to the author: discard the build and build again, or \
       make the change yourself in the specification",
    ));
  }
  for section in built.iter().filter(|s| s.starts_with(reply::RUN_PREFIX)) {
    if !reply.run.iter().any(|(s, _)| s == section) {
      failed.push(Problem::error(
        format!("[{section}]"),
        "no command: the agent did not give a RUN line for it",
        "discard the build and build again; tym run needs the command",
      ));
    }
  }
  let mut examples_read: Vec<Example> = Vec::new();
  for section in &ex_plan.read {
    match examples::validate(&worktree, section) {
      Ok(list) => examples_read.extend(list),
      Err(why) => failed.push(Problem::error(
        examples::file_of(section),
        why,
        "the agent must read the examples of the section into this file",
      )),
    }
  }
  for section in &ex_plan.keep {
    let recorded = examples_lock.sections.get(section).map(|(_, f)| f);
    if examples::file_fingerprint(&worktree, section).as_ref() != recorded {
      failed.push(Problem::error(
        examples::file_of(section),
        "the agent changed locked examples",
        "they were accepted by the author: discard the build and build again",
      ));
    }
  }
  let mut build_config = config.clone();
  build_config.root = worktree.clone();
  let mut proposed = None;
  if config.test_command.is_none() {
    match &reply.test_command {
      Some(command) => {
        let path = worktree.join(config::FILE);
        let text = fs::read_to_string(&path).unwrap_or_default();
        let _ = fs::write(&path, config::with_test_command(&text, command));
        build_config.test_command = Some(command.clone());
        proposed = Some(command.clone());
      }
      None => failed.push(Problem::error(
        config::FILE,
        "no test command: the agent did not propose one",
        "set it under [test] as command = ... and build again",
      )),
    }
  }
  // the command of the dependencies, written by tym as the test command
  let mut dependencies_proposed = None;
  if let Some(command) = &reply.dependencies_command
    && config.dependencies_command.as_ref() != Some(command)
  {
    let value = if command.is_empty() {
      config::NO_DEPENDENCIES
    } else {
      command.as_str()
    };
    let path = worktree.join(config::FILE);
    let text = fs::read_to_string(&path).unwrap_or_default();
    let _ = fs::write(
      &path,
      config::with_key(&text, "dependencies", "command", value),
    );
    build_config.dependencies_command = Some(command.clone());
    dependencies_proposed = Some(value.to_string());
  }
  let mut dependencies_files_proposed = None;
  if let Some(files) = &reply.dependencies_files
    && &config.dependencies_files != files
  {
    let path = worktree.join(config::FILE);
    let text = fs::read_to_string(&path).unwrap_or_default();
    let _ = fs::write(
      &path,
      config::with_key(&text, "dependencies", "files", &files.join(", ")),
    );
    build_config.dependencies_files = files.clone();
    dependencies_files_proposed = Some(files.clone());
  }
  let mut tests: Option<TestRun> = None;
  if build_config.test_command.is_some() && !STOP.load(Ordering::SeqCst) {
    report::line(&format!(
      "{NOTE}running the tests in the worktree...{NOTE:#}"
    ));
    let log = logs.join(format!("{stamp}.test.log"));
    let ticker = report::Ticker::start("running");
    match testrun::run(&worktree, &build_config, &log) {
      Ok(t) => tests = Some(t),
      Err(fail) => failed.extend(fail.problems),
    }
    drop(ticker);
  }
  let mut examples_verified: Option<usize> = None;
  if let Some(t) = &tests {
    let sections: Vec<String> =
      ex_plan.keep.iter().chain(&ex_plan.read).cloned().collect();
    let all = examples::load_all(&worktree, &sections);
    let statuses = examples::status(&all, &t.cases);
    let problems = examples::status_problems(&statuses);
    let green = t.count(Status::Fail) == 0 && problems.is_empty();
    failed.extend(problems);
    if green && !all.is_empty() && !STOP.load(Ordering::SeqCst) {
      report::line(&format!(
        "{NOTE}checking that the tests of the author examples depend on \
         the expected outputs...{NOTE:#}"
      ));
      let log = logs.join(format!("{stamp}.sensitivity.log"));
      let ticker = report::Ticker::start("checking");
      let found =
        examples::sensitivity(&worktree, &build_config, &sections, &log)?;
      drop(ticker);
      for p in examples::sensitivity_problems(&found) {
        match p.kind {
          crate::outcome::Kind::Error => failed.push(p),
          crate::outcome::Kind::Warning => warnings.push(p),
        }
      }
      examples_verified = Some(all.len());
    }
  }
  if STOP.load(Ordering::SeqCst) {
    return Ok(agent_failed(&root, &run, &branch, &worktree, &prefix));
  }

  // files, state and commit
  let diff = gitops::diff_status(&worktree, &base_commit)?;
  let classified = classify(&diff, &spec, &built, &reply, &config);
  let files = update_files(&old_files, &diff, &built, &removed, &classified);
  state::write_lock(&worktree, &state::lock_of(&spec))?;
  state::write_files(&worktree, &files)?;
  state::write_commands(
    &worktree,
    &update_commands(&old_commands, &built, &removed, &reply),
  )?;
  let new_examples_lock = examples::lock_after(&spec, &worktree);
  if !new_examples_lock.sections.is_empty()
    || !examples_lock.sections.is_empty()
  {
    state::write_examples_lock(&worktree, &new_examples_lock)?;
  }
  let sections: Vec<&str> = changes.iter().map(|c| c.path.as_str()).collect();
  let mut message = format!("tym build {stamp}: {}", sections.join(" "));
  if !failed.is_empty() {
    message.push(' ');
    message.push_str(CHECKS_FAILED);
    message.push_str("\n\n");
    for p in &failed {
      message.push_str(&format!("- {}: {}\n", p.location, p.what));
    }
  }
  let decisions: Vec<DecisionEntry> = classified
    .decisions
    .iter()
    .map(|(s, f)| decision_entry(&worktree, *s, f))
    .collect();
  let checks_ok = failed.is_empty();
  let saved = BuildReport {
    version: 1,
    stamp: stamp.clone(),
    scope: scope.name().to_string(),
    decisions,
    changes,
    reply,
    classified,
    tests,
    examples_verified: examples_verified.filter(|_| checks_ok),
    failed,
    warnings,
    proposed,
    dependencies_proposed,
    dependencies_files_proposed,
    run,
    check_seconds,
    examples_read,
  };
  // the report goes into the build commit, for tym show
  let saved_path = worktree.join(report_file(&stamp));
  if let Some(parent) = saved_path.parent() {
    let _ = fs::create_dir_all(parent);
  }
  let json = serde_json::to_string_pretty(&saved).unwrap_or_default();
  fs::write(&saved_path, json + "\n").map_err(|e| {
    Fail::system(
      report_file(&stamp),
      format!("cannot write the report of the build: {e}"),
      "check the permissions of the worktree",
    )
  })?;
  if let Err(fail) = gitops::commit_all(&worktree, &message) {
    return Ok(commit_failed(&root, &branch, &worktree, &prefix, &fail));
  }
  gitops::worktree_remove(&root, &worktree);

  print_report(&saved, false);

  decide(&root, &base, &branch, options.mode, checks_ok)
}

/// Where the report of a build is saved, from the root of the repository.
pub fn report_file(stamp: &str) -> String {
  format!(".tym/builds/{stamp}.json")
}

/// The commit of the build failed (a signing key that is locked, a hook that
/// refuses it): the build is discarded as after Ctrl-C, and the error of git
/// is shown as git wrote it.
fn commit_failed(
  root: &Path,
  branch: &str,
  worktree: &Path,
  prefix: &Path,
  fail: &Fail,
) -> Outcome {
  gitops::worktree_remove(root, worktree);
  let _ = gitops::delete_branch(root, branch);
  let said = fail
    .problems
    .first()
    .map(|p| p.what.as_str())
    .unwrap_or("git commit failed");
  report::problems(&[Problem::error(
    "git commit",
    format!(
      "the commit of the build failed, so the build is discarded and the \
       repository is as before it. {said}"
    ),
    format!(
      "fix what git says (a locked signing key, a hook that refuses the \
       commit), then run tym build again; the prompt and the output of the \
       agent are in {}.*",
      prefix.display()
    ),
  )]);
  Outcome::System
}

/// An interrupted or failed build is discarded: worktree and branch go, the
/// repository is as before the build. The logs stay in `.git/tym/`.
fn agent_failed(
  root: &Path,
  run: &AgentRun,
  branch: &str,
  worktree: &Path,
  prefix: &Path,
) -> Outcome {
  gitops::worktree_remove(root, worktree);
  let _ = gitops::delete_branch(root, branch);
  let logs = format!(
    "the prompt and the output of the agent are in {}.*",
    prefix.display()
  );
  let interrupted = STOP.load(Ordering::SeqCst)
    || matches!(run.status, AgentStatus::Interrupted | AgentStatus::Finished);
  if interrupted {
    crate::errln!(
      "{WARNING}Build interrupted{WARNING:#} after {}: discarded, the \
       repository is as before the build.",
      report::duration(run.seconds)
    );
    crate::errln!("{NOTE}{logs}{NOTE:#}");
    report::next_err("tym build", "to start it again");
    return Outcome::Discarded;
  }
  let why = match &run.status {
    AgentStatus::Failed(why) => why.clone(),
    _ => "the agent ran out of time (agent.timeout)".into(),
  };
  report::problems(&[Problem::error(
    "agent",
    format!(
      "{why}, after {} s; the build is discarded, the repository is as \
       before the build",
      run.seconds
    ),
    logs,
  )]);
  report::next_err("tym build", "to try again");
  Outcome::AgentFailed
}

/// The report of a build: printed at the end of the build, saved in
/// `.tym/builds/<stamp>.json` and printed again by `tym show`.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct BuildReport {
  /// Format of the file.
  pub version: u32,
  pub stamp: String,
  /// `minimal` or `complete`.
  pub scope: String,
  pub check_seconds: u64,
  pub decisions: Vec<DecisionEntry>,
  pub changes: Vec<SectionChange>,
  pub reply: Reply,
  pub classified: Classified,
  pub tests: Option<TestRun>,
  pub failed: Vec<Problem>,
  pub warnings: Vec<Problem>,
  pub proposed: Option<String>,
  /// The command of the dependencies given by the agent, `none` included,
  /// when it differs from `tymaat.ini`.
  #[serde(default)]
  pub dependencies_proposed: Option<String>,
  /// The files of the dependencies given by the agent, when they differ
  /// from `tymaat.ini`.
  #[serde(default)]
  pub dependencies_files_proposed: Option<Vec<String>>,
  pub run: AgentRun,
  pub examples_read: Vec<Example>,
  pub examples_verified: Option<usize>,
}

fn files_line(list: &[(char, String)]) -> String {
  list
    .iter()
    .map(|(s, f)| format!("{s} {f}"))
    .collect::<Vec<_>>()
    .join(", ")
}

/// Prints the report of a build, at its end and in `tym show`.
pub fn print_report(r: &BuildReport, again: bool) {
  let c = &r.classified;
  let width = report::width();
  let item = |label: &str, text: &str| {
    let head = format!("    {label:<9} ");
    let body =
      report::wrap(text, head.chars().count(), head.chars().count(), width);
    crate::outln!("{LABEL}{head}{LABEL:#}{body}");
  };

  // to look at first
  let mut look: Vec<String> = Vec::new();
  for p in &r.failed {
    look.push(format!(
      "{ERROR}check failed{ERROR:#} {}: {}",
      p.location, p.what
    ));
  }
  for (s, f, owner) in &c.other_tests {
    look.push(format!("test of another section [{owner}]: {s} {f}"));
  }
  for (s, f) in &c.unattributed {
    look.push(format!("not attributed to a section: {s} {f}"));
  }
  for (s, f) in &c.outside {
    look.push(format!("outside the code folder {}: {s} {f}", c.code));
  }
  if let Some(first) = c.results.first() {
    let dir = first.rsplit_once('/').map(|(d, _)| d).unwrap_or(first);
    look.push(format!(
      "test results not ignored by git, committed with the build: {first}; \
       add {dir}/ to .gitignore"
    ));
  }
  if let Some(t) = &r.tests {
    for case in t.cases.iter().filter(|c| c.status == Status::Fail) {
      look.push(format!("failing test: {}", case.name));
    }
  }
  for d in &r.run.denials {
    look.push(format!("refused to the agent: {d}"));
  }
  for w in &r.warnings {
    look.push(format!("{}: {}", w.location, w.what));
  }
  if !look.is_empty() {
    crate::outln!("\n{WARNING}To look at{WARNING:#}");
    for l in &look {
      crate::outln!("  {}", report::wrap(l, 2, 4, width));
    }
    if !r.run.denials.is_empty() {
      let why = "refused: the permissions of the agent stopped these \
                 commands, and they did not run. The git commands that tym \
                 runs itself are always refused; the others depend on \
                 [agent] tools and [agent] deny in tymaat.ini.";
      crate::outln!("  {NOTE}{}{NOTE:#}", report::wrap(why, 2, 2, width));
    }
  }

  report::heading("Sections");
  for change in &r.changes {
    let path = &change.path;
    let (style, kind) = check::change_word(&change.change);
    let why = match &change.change {
      Change::Citing(cites) => {
        format!("  {NOTE}{}{NOTE:#}", check::citing_why(cites))
      }
      _ => String::new(),
    };
    crate::outln!(
      "  {HEADING}[{path}]{HEADING:#}  {style}{kind}{style:#}{why}"
    );
    for (_, text) in r.reply.changes.iter().filter(|(s, _)| s == path) {
      item("change", text);
    }
    if let Some(tests) = c.section_tests.get(path) {
      item("tests", &files_line(tests));
    }
    if let Some(code) = c.section_code.get(path) {
      item("files", &files_line(code));
    }
    for (_, command) in r.reply.run.iter().filter(|(s, _)| s == path) {
      let name = path.strip_prefix(reply::RUN_PREFIX).unwrap_or(path);
      item("command", &format!("tym run {name}: {command}"));
    }
  }
  if !c.shared_tests.is_empty() || !c.shared_code.is_empty() {
    report::heading("Shared");
    if !c.shared_tests.is_empty() {
      item("tests", &files_line(&c.shared_tests));
    }
    for (s, f, sections) in &c.shared_code {
      let names: Vec<String> =
        sections.iter().map(|p| format!("[{p}]")).collect();
      item("file", &format!("{s} {f}  ({})", names.join(", ")));
    }
  }
  if !r.decisions.is_empty() {
    report::styled_heading("Decisions of the agent", DECISION);
    for d in &r.decisions {
      crate::outln!("  {}", d.render(width));
    }
  }
  if !r.examples_read.is_empty() {
    report::heading("Author examples read by the agent");
    if !again {
      crate::outln!(
        "  {NOTE}check them: accepting the build locks them{NOTE:#}"
      );
    }
    for e in &r.examples_read {
      let input = e.input.replace('\n', " / ");
      let output = e.output.replace('\n', " / ");
      let line = format!("{}  {input}  ->  {output}", e.id);
      crate::outln!("  {}", report::wrap(&line, 2, 6, width));
    }
  }
  if let Some(command) = &r.proposed {
    report::styled_heading("Test command proposed by the agent", PROPOSED);
    crate::outln!("  {command}");
    if !again {
      crate::outln!(
        "  {NOTE}written to tymaat.ini in the build commit: accepting the \
         build accepts it{NOTE:#}"
      );
    }
  }
  if r.dependencies_proposed.is_some()
    || r.dependencies_files_proposed.is_some()
  {
    report::styled_heading(
      "Dependencies command proposed by the agent",
      PROPOSED,
    );
    match r.dependencies_proposed.as_deref() {
      Some(config::NO_DEPENDENCIES) => {
        crate::outln!("  none: nothing to install")
      }
      Some(command) => {
        crate::outln!("  {}", report::wrap(command, 2, 4, width))
      }
      None => {}
    }
    if let Some(files) = &r.dependencies_files_proposed {
      let text = format!("runs again when these change: {}", files.join(", "));
      crate::outln!("  {}", report::wrap(&text, 2, 4, width));
    }
    if !again {
      crate::outln!(
        "  {NOTE}written to tymaat.ini in the build commit; tym runs it in \
         the project once the build is accepted{NOTE:#}"
      );
    }
  }
  if !r.reply.to_specify.is_empty() {
    report::styled_heading("To specify", TO_SPECIFY);
    for t in &r.reply.to_specify {
      crate::outln!(
        "  {TO_SPECIFY}-{TO_SPECIFY:#} {}",
        report::wrap(t, 4, 4, width)
      );
    }
  }
  report::heading("Checks");
  if r.failed.is_empty() {
    crate::outln!(
      "  {GOOD}specification, tymaat.ini and .tym/ untouched{GOOD:#}"
    );
  }
  if let Some(t) = &r.tests {
    let fail = t.count(Status::Fail);
    let line = format!(
      "tests: {} passed, {} failed, {} skipped",
      t.count(Status::Pass),
      fail,
      t.count(Status::Skip)
    );
    if fail == 0 {
      crate::outln!("  {GOOD}{line}{GOOD:#}");
    } else {
      crate::outln!("  {ERROR}{line}{ERROR:#}");
    }
  }
  if let Some(n) = r.examples_verified {
    crate::outln!(
      "  {GOOD}author examples: {} verified, each test fails when its \
       expected output changes{GOOD:#}",
      n
    );
  }
  for p in &r.failed {
    crate::outln!("  {ERROR}failed:{ERROR:#} {}", p.what);
  }
  let turns = r
    .run
    .turns
    .map(|t| format!(", {t} turns"))
    .unwrap_or_default();
  crate::outln!(
    "\n{NOTE}contradiction check: {}; agent: {}{turns}, {}{NOTE:#}",
    report::duration(r.check_seconds),
    report::duration(r.run.seconds),
    report::tokens_text(r.run.tokens_in, r.run.tokens_out)
  );
}

/// Most paths listed before the commit of the author's changes.
const SHOWN_CHANGES: usize = 20;

/// Longest commit message proposed: the question stays within one line.
const MESSAGE_ROOM: usize = 60;

/// The message proposed for the first commit of the repository.
const FIRST_MESSAGE: &str = "spec: first draft";

/// Lists the uncommitted changes and commits them with the message the
/// author gives, so that the build starts from the new commit. `Some` when
/// the author stops instead: nothing is committed.
fn commit_first(
  root: &Path,
  config: &Config,
  changes: &[SectionChange],
  first: bool,
) -> Res<Option<Outcome>> {
  let entries = gitops::status(root)?;
  let conflicts: Vec<&str> = entries
    .iter()
    .filter(|(t, _)| *t == gitops::Touched::Conflict)
    .map(|(_, p)| p.as_str())
    .collect();
  if !conflicts.is_empty() {
    return Err(Fail::usage(
      conflicts.join(", "),
      "there are conflicts not resolved",
      "resolve them and commit, then tym build",
    ));
  }
  report::heading("Uncommitted changes");
  for (touched, path) in entries.iter().take(SHOWN_CHANGES) {
    let (style, word) = touched_word(*touched);
    crate::outln!("  {style}{word:<8}{style:#} {path}");
  }
  if entries.len() > SHOWN_CHANGES {
    crate::outln!(
      "  {NOTE}and {} more: git status{NOTE:#}",
      entries.len() - SHOWN_CHANGES
    );
  }
  let width = report::width();
  report::line(&format!(
    "\n{}\n{NOTE}{}{NOTE:#}",
    report::wrap(
      "The build starts from a commit: these changes go into one commit \
       first.",
      0,
      0,
      width
    ),
    report::wrap(
      "Enter keeps the message in brackets; Ctrl-C stops without \
       committing.",
      0,
      0,
      width
    )
  ));
  let paths: Vec<String> = entries.into_iter().map(|(_, p)| p).collect();
  let proposed = if first {
    FIRST_MESSAGE.to_string()
  } else {
    commit_message(config, changes, &paths)
  };
  anstream::eprint!("{HEADING}Commit message{HEADING:#} [{proposed}]: ");
  let _ = std::io::stderr().flush();
  let mut line = String::new();
  if std::io::stdin().lock().read_line(&mut line).unwrap_or(0) == 0 {
    crate::errln!();
    report::line("Stopped: nothing committed, nothing built.");
    return Ok(Some(Outcome::Discarded));
  }
  let message = match line.trim() {
    "" => proposed,
    typed => typed.to_string(),
  };
  if let Err(mut fail) = gitops::commit_all(root, &message) {
    gitops::unstage(root);
    if let Some(problem) = fail.problems.first_mut() {
      problem.fix = "the changes are still uncommitted: fix the problem, or \
                     commit them with git, then tym build"
        .into();
    }
    return Err(fail);
  }
  let done = format!("committed {} {message}", gitops::short_head(root)?);
  report::line(&format!(
    "{GOOD}{}{GOOD:#}",
    report::wrap(&done, 0, 2, width)
  ));
  Ok(None)
}

fn touched_word(touched: gitops::Touched) -> (anstyle::Style, &'static str) {
  match touched {
    gitops::Touched::New => (ADDED, "new"),
    gitops::Touched::Modified => (CHANGED, "modified"),
    gitops::Touched::Deleted => (REMOVED, "deleted"),
    gitops::Touched::Conflict => (ERROR, "conflict"),
  }
}

/// The message proposed for the commit of the author's changes. When only
/// the specification, `tymaat.ini` and the decisions changed, it names
/// the sections added, changed and removed, or counts them when the names
/// do not fit; otherwise a neutral message.
pub fn commit_message(
  config: &Config,
  changes: &[SectionChange],
  paths: &[String],
) -> String {
  let under = |path: &str, dir: &str| {
    dir.is_empty()
      || dir == "."
      || path == dir
      || path
        .strip_prefix(dir)
        .is_some_and(|rest| rest.starts_with('/'))
  };
  let in_spec = |p: &String| under(p, &config.spec_dir);
  let spec_only = paths.iter().any(in_spec)
    && paths.iter().all(|p| {
      in_spec(p) || p == config::FILE || under(p, &config.decisions_dir)
    });
  if !spec_only {
    return "changes before tym build".into();
  }
  let mut groups = Vec::new();
  let mut count = 0;
  for (verb, wanted) in [
    ("add", Change::Added),
    ("change", Change::Changed),
    ("remove", Change::Removed),
  ] {
    let names: Vec<&str> = changes
      .iter()
      .filter(|c| c.change == wanted)
      .map(|c| c.path.as_str())
      .collect();
    count += names.len();
    if !names.is_empty() {
      groups.push(format!("{verb} {}", names.join(", ")));
    }
  }
  let message = format!("spec: {}", groups.join("; "));
  if groups.is_empty() {
    "spec: update".into()
  } else if message.chars().count() <= MESSAGE_ROOM {
    message
  } else {
    format!("spec: update {count} sections")
  }
}

fn ask(checks_ok: bool) -> Mode {
  let question = if checks_ok {
    "Accept this build? [a] accept, [d] discard, [k] keep the branch to look \
     at it: "
  } else {
    "The checks failed: the build cannot be accepted. [d] discard, [k] keep \
     the branch to look at it: "
  };
  let stdin = std::io::stdin();
  for _ in 0..3 {
    anstream::eprint!("\n{HEADING}{question}{HEADING:#}");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    if stdin.lock().read_line(&mut line).unwrap_or(0) == 0 {
      return Mode::Keep;
    }
    match line.trim() {
      "a" | "A" if checks_ok => return Mode::Accept,
      "d" | "D" => return Mode::Discard,
      "k" | "K" => return Mode::Keep,
      _ => {}
    }
  }
  Mode::Keep
}

fn decide(
  root: &Path,
  base: &str,
  branch: &str,
  mode: Mode,
  checks_ok: bool,
) -> Res<Outcome> {
  if let Ok(mut b) = BRANCH.lock() {
    *b = branch.to_string();
  }
  PHASE.store(1, Ordering::SeqCst);
  let mut answer = if mode == Mode::Ask {
    ask(checks_ok)
  } else {
    mode
  };
  PHASE.store(0, Ordering::SeqCst);
  if answer == Mode::Accept && !checks_ok {
    report::problems(&[Problem::error(
      "build",
      "the checks failed: the build cannot be accepted",
      format!(
        "the branch is kept; merge it anyway with tym merge --force {branch}"
      ),
    )]);
    answer = Mode::Keep;
  }
  let failed_outcome = if checks_ok {
    Outcome::Ok
  } else {
    Outcome::ChecksFailed
  };
  if answer == Mode::Discard {
    gitops::delete_branch(root, branch)?;
    report::line("\nDiscarded: nothing changed in the project.");
    report::next(
      "tym build",
      "after making the specification clearer where the agent went wrong",
    );
    return Ok(Outcome::Discarded);
  }
  // accept and keep touch the working tree of the author
  let current = gitops::current_branch(root)?;
  let clean = gitops::is_clean(root)?;
  if current != base || !clean {
    let why = if current != base {
      format!("the repository is now on {current}, not on {base}")
    } else {
      "there are uncommitted changes in the repository".to_string()
    };
    report::problems(&[Problem::warning(
      branch,
      format!("kept without checkout: {why}"),
      format!("accept it later with tym merge {branch}"),
    )]);
    return Ok(failed_outcome);
  }
  match answer {
    Mode::Accept => {
      gitops::merge(root, branch, None)?;
      gitops::delete_branch(root, branch)?;
      let short = gitops::git(root, &["rev-parse", "--short", "HEAD"])?;
      report::line(&format!(
        "\n{GOOD}Accepted: the build is in {base} ({short}).{GOOD:#}"
      ));
      report::problems(&crate::dependencies::install(root));
      Ok(Outcome::Ok)
    }
    _ => {
      gitops::checkout(root, branch)?;
      report::problems(&crate::dependencies::install(root));
      report::line(&format!(
        "\nYou are on {branch}, with the build to look at; {base} is \
         unchanged."
      ));
      report::line(
        "  fix it:       commit here; tym merge lists those commits",
      );
      report::line(&format!("  go back:      git checkout {base}"));
      report::line("  discard it:   tym discard");
      let force = if checks_ok { "" } else { " --force" };
      report::next(
        &format!("tym merge{force}"),
        &format!("to accept the build into {base}"),
      );
      Ok(failed_outcome)
    }
  }
}

/// The contradiction check: the agent reads the whole specification, without
/// tools, before any branch exists. `Ok(Ok(seconds))` when the build can go
/// on, `Ok(Err(outcome))` when it stops; nothing was changed in either case.
fn check_contradictions(
  root: &Path,
  config: &Config,
  spec: &Spec,
  changes: &[SectionChange],
  agent: &dyn agent::Agent,
  prefix: &Path,
) -> Res<Result<u64, Outcome>> {
  report::line(&format!(
    "\n{NOTE}Checking the specification for contradictions...{NOTE:#}"
  ));
  let text = prompt::contradictions(config, spec, changes, root);
  let mut name = prefix.as_os_str().to_owned();
  name.push(".contradictions");
  let check_prefix = PathBuf::from(name);
  let mut prompt_file = check_prefix.as_os_str().to_owned();
  prompt_file.push(".prompt.md");
  let _ = fs::write(PathBuf::from(prompt_file), &text);
  let ticker = report::Ticker::start("checking");
  let run =
    agent.check(root, &text, config.agent_timeout, &check_prefix, &STOP)?;
  drop(ticker);
  let logs = format!("{}.*", check_prefix.display());
  if run.status == AgentStatus::Interrupted || STOP.load(Ordering::SeqCst) {
    crate::errln!(
      "Build interrupted during the contradiction check after {} s: nothing \
       was changed.",
      run.seconds
    );
    return Ok(Err(Outcome::Discarded));
  }
  let failure = match &run.status {
    AgentStatus::Failed(why) => Some(why.clone()),
    AgentStatus::TimedOut => Some(format!(
      "no answer within {} minutes (agent.timeout in tymaat.ini)",
      config.agent_timeout
    )),
    _ => None,
  };
  let mut ignored = Vec::new();
  let reply = reply::parse(&run.reply, &[], &mut ignored);
  let failure = failure.or_else(|| {
    (reply.contradictions.is_empty()
      && !run.reply.contains("NO-CONTRADICTIONS"))
    .then(|| "the agent did not answer in the expected form".to_string())
  });
  if let Some(why) = failure {
    report::problems(&[Problem::error(
      "contradiction check",
      why,
      format!(
        "nothing was changed; the logs are in {logs}; run tym build again"
      ),
    )]);
    return Ok(Err(Outcome::AgentFailed));
  }
  if !reply.contradictions.is_empty() {
    let problems: Vec<Problem> = reply
      .contradictions
      .iter()
      .map(|c| {
        Problem::error(
          &c.first,
          format!("contradicts {}: {}", c.second, c.what),
          "correct one of the two passages so that they say the same thing",
        )
      })
      .collect();
    report::problems(&problems);
    crate::errln!(
      "\n{} in the specification: build stopped before the agent started, \
       nothing was changed (check: {} s).",
      report::plural(problems.len(), "contradiction", "contradictions"),
      run.seconds
    );
    report::next_err(
      "tym check",
      "after correcting the passages, then tym build",
    );
    return Ok(Err(Outcome::Contradictions));
  }
  report::line(&format!(
    "{GOOD}No contradictions.{GOOD:#} {NOTE}({} s){NOTE:#}",
    run.seconds
  ));
  Ok(Ok(run.seconds))
}

/// The text of a choice or a decision, wrapped after the label column so
/// that its last line has room for the seconds that follow it.
fn with_room(text: &str, seconds: u64) -> String {
  let room = format!("  {}", report::duration(seconds)).len();
  report::wrap(text, 12, 12, report::width().saturating_sub(room))
}

//! `tym propose`: at most three short changes to the specification from a
//! problem given by the author, reviewed one by one in the terminal.
//!
//! The agent works as in `tym build`, in a worktree in the cache, and
//! changes the `.ty` files of that copy only. The blocks of the difference
//! between the copy and the repository are the proposals. tym writes in the
//! repository only the proposals the author accepts.

use std::collections::BTreeMap;
use std::fs;
use std::io::{IsTerminal, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::SystemTime;

use crate::agent::{self, AgentRun, Status as AgentStatus};
use crate::commands::build::{cache_dir, stamp};
use crate::config::{self, Config};
use crate::gitops;
use crate::outcome::{Fail, Outcome, Problem, Res};
use crate::proposal::{self, Proposal, Session};
use crate::reply::{self, Reply};
use crate::report::{self, HEADING, NOTE, WARNING};
use crate::review;

pub struct Options {
  pub text: Option<String>,
  pub files: Vec<PathBuf>,
}

/// Where the material of the author is copied in the worktree.
pub const INPUT_DIR: &str = ".tym-input";
/// Text files longer than this go to the prompt only with their end.
const MAX_TEXT: usize = 100 * 1024;
const IMAGES: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];

static STOP: AtomicBool = AtomicBool::new(false);
static PRESSES: AtomicU8 = AtomicU8::new(0);
/// 1 once the agent is done: Ctrl-C then quits at once, nothing written.
static PHASE: AtomicU8 = AtomicU8::new(0);

fn install_ctrl_c() {
  let _ = ctrlc::set_handler(|| {
    if PHASE.load(Ordering::SeqCst) == 1 {
      crate::errln!("\nquit: nothing written, the specification is as before");
      std::process::exit(7);
    }
    let presses = PRESSES.fetch_add(1, Ordering::SeqCst);
    STOP.store(true, Ordering::SeqCst);
    if presses == 0 {
      crate::errln!("\nstopping the agent; nothing is written...");
    } else {
      std::process::exit(130);
    }
  });
}

/// The material of the author, ready for the prompt.
pub struct Input {
  /// The text of the prompt section, with a heading for each source.
  pub prompt: String,
  /// Files to copy in `.tym-input/`: source and name in that folder.
  pub copies: Vec<(PathBuf, String)>,
  /// One line: what was read.
  pub summary: String,
  /// For the log: path, size and fingerprint of each file.
  pub files: Vec<InputFile>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct InputFile {
  pub path: String,
  pub bytes: u64,
  pub fingerprint: String,
  pub kind: &'static str,
}

/// Removes the worktree when dropped, whatever happens.
struct Worktree<'a> {
  root: &'a Path,
  path: PathBuf,
}

impl Drop for Worktree<'_> {
  fn drop(&mut self) {
    gitops::worktree_remove(self.root, &self.path);
  }
}

/// What the session leaves in `.git/tym/propose-<stamp>.proposals.json`.
#[derive(serde::Serialize)]
struct Log<'a> {
  stamp: &'a str,
  inputs: &'a [InputFile],
  proposals: &'a [Proposal],
  too_long: &'a [Proposal],
  not_shown: usize,
  not_covered: Option<&'a str>,
  outside_spec: &'a [String],
  decisions: Vec<(usize, proposal::State)>,
  written: Vec<String>,
  seconds: u64,
  tokens_in: u64,
  tokens_out: u64,
}

pub fn run(dir: &Path, options: Options) -> Res<Outcome> {
  let mut warnings = Vec::new();
  let root = gitops::toplevel(dir)?;
  let config = config::load(&root, &mut warnings)?;
  if !gitops::has_commit(&root) {
    return Err(Fail::usage(
      root.display().to_string(),
      "the repository has no commit",
      "commit the specification first: git add -A && git commit -m \
       \"spec: first draft\", then tym propose",
    ));
  }
  // uncommitted changes are welcome: the agent works on a copy of the
  // working tree as it is
  let dirty = !gitops::is_clean(&root)?;
  if !std::io::stdout().is_terminal() {
    return Err(Fail::usage(
      "tym propose",
      "no terminal to review the proposals",
      "run tym propose in a terminal: each proposal is accepted or \
       rejected there",
    ));
  }
  let spec = match crate::spec::load(&root, &config, &mut warnings) {
    Ok(spec) => spec,
    // the problem may be the errors themselves: they are only shown
    Err(fail) if fail.outcome == Outcome::SpecErrors => {
      warnings.extend(fail.problems.into_iter().map(as_warning));
      let mut parsed = Vec::new();
      let dir = root.join(&config.spec_dir);
      let mut files = Vec::new();
      if dir.is_dir() {
        crate::spec::collect(&dir, &mut files)?;
      }
      files.sort();
      for file in files {
        let label = file
          .strip_prefix(&root)
          .unwrap_or(&file)
          .to_string_lossy()
          .replace('\\', "/");
        parsed.push((label, fs::read_to_string(&file).unwrap_or_default()));
      }
      crate::spec::parse_all(&parsed).spec
    }
    Err(fail) => return Err(fail),
  };
  let agent = agent::from_config(&config);
  agent.ready()?;
  report::problems(&warnings);

  let stamp = stamp(SystemTime::now());
  let logs = gitops::log_dir(&root)?;
  let prefix = logs.join(format!("propose-{stamp}"));
  let Some(input) = gather(&options, &logs, &stamp, &config.spec_dir)? else {
    report::line("Nothing to propose: stopped before sending.");
    return Ok(Outcome::Discarded);
  };
  crate::outln!("{HEADING}Propose {stamp}{HEADING:#}");
  report::line(&format!("{NOTE}{}{NOTE:#}", input.summary));
  install_ctrl_c();

  // worktree
  let project = root
    .file_name()
    .map(|n| n.to_string_lossy().to_string())
    .unwrap_or_else(|| "project".into());
  let path = cache_dir()
    .join("tymaat/builds")
    .join(format!("{project}-propose-{stamp}"));
  if let Some(parent) = path.parent() {
    fs::create_dir_all(parent).map_err(|e| {
      Fail::system(
        parent.display().to_string(),
        format!("cannot create the folder of the builds: {e}"),
        "check the permissions of the cache folder",
      )
    })?;
  }
  let start = gitops::snapshot(&root, &logs)?;
  gitops::worktree_add_detached(&root, &path, &start)?;
  let worktree = Worktree {
    root: &root,
    path: path.clone(),
  };
  copy_inputs(&root, &worktree.path, &input)?;

  // agent
  let mut text = crate::prompt::propose(&config, &spec, &root, &input.prompt);
  if worktree.path.join(INPUT_DIR).join("logs").is_dir() {
    text.push_str(
      "\n\nThe last test log and JUnit report of the project are in \
       `.tym-input/logs/`.\n",
    );
  }
  let _ = fs::write(with_suffix(&prefix, ".prompt.md"), &text);
  report::line(&format!(
    "\n{}",
    report::wrap(
      "The agent is looking for the place to change. This can take a few \
       minutes; Ctrl-C stops it and writes nothing.",
      0,
      0,
      report::width()
    )
  ));
  let ticker = report::Ticker::start("working");
  let mut progress = |_: &[String], usage: agent::Usage| {
    if usage != agent::Usage::default() {
      ticker.tokens(usage.tokens_in, usage.tokens_out);
    }
  };
  let run = agent.run(
    &worktree.path,
    &text,
    proposal::TIMEOUT_MINUTES,
    &prefix,
    &STOP,
    &mut progress,
  )?;
  drop(ticker);
  if run.status != AgentStatus::Finished || STOP.load(Ordering::SeqCst) {
    return Ok(agent_failed(&run, &prefix));
  }
  report::line(&format!(
    "{NOTE}agent: {}, {}{NOTE:#}",
    report::duration(run.seconds),
    report::tokens_text(run.tokens_in, run.tokens_out)
  ));
  let mut reply_warnings = Vec::new();
  let reply = reply::parse(&run.reply, &[], &mut reply_warnings);

  // proposals
  let diff = gitops::spec_diff(&worktree.path, &config.spec_dir)?;
  let outside = outside_spec(&worktree.path, &config)?;
  let all = proposal::parse_diff(&diff);
  let mut base: BTreeMap<String, String> = BTreeMap::new();
  let mut agent_files: BTreeMap<String, String> = BTreeMap::new();
  for p in &all {
    if let Ok(t) = fs::read_to_string(root.join(&p.file)) {
      base.insert(p.file.clone(), t);
    }
    if let Ok(t) = fs::read_to_string(worktree.path.join(&p.file)) {
      agent_files.insert(p.file.clone(), t);
    }
  }
  drop(worktree);
  PHASE.store(1, Ordering::SeqCst);
  let mut limited =
    proposal::apply_limits(all, proposal::MAX_PROPOSALS, proposal::MAX_LINES);
  proposal::attach(&mut limited.kept, &base, &agent_files, &reply.why);
  proposal::attach(&mut limited.too_long, &base, &agent_files, &reply.why);
  if !outside.is_empty() {
    report::line(&format!(
      "{NOTE}{}{NOTE:#}",
      report::wrap(
        &format!(
          "the agent also changed {} outside {}/: ignored",
          report::plural(outside.len(), "file", "files"),
          config.spec_dir
        ),
        0,
        2,
        report::width()
      )
    ));
  }
  let notes = Notes::new(&limited, &reply);
  let mut log = Log {
    stamp: &stamp,
    inputs: &input.files,
    proposals: &limited.kept,
    too_long: &limited.too_long,
    not_shown: limited.not_shown,
    not_covered: reply.not_covered.as_deref(),
    outside_spec: &outside,
    decisions: Vec::new(),
    written: Vec::new(),
    seconds: run.seconds,
    tokens_in: run.tokens_in,
    tokens_out: run.tokens_out,
  };
  if limited.kept.is_empty() {
    write_log(&prefix, &log);
    crate::outln!();
    report::line("No change proposed.");
    notes.print();
    return Ok(Outcome::Ok);
  }

  // review
  let files: BTreeMap<String, Option<String>> = limited
    .kept
    .iter()
    .map(|p| (p.file.clone(), base.get(&p.file).cloned()))
    .collect();
  let mut session = Session::new(limited.kept.clone(), files);
  let edit_dir = logs.join(format!("propose-{stamp}")).join("edit");
  let width = review::width(config.format.width);
  let outcome = review::run(&mut session, &notes, &edit_dir, width)?;
  log.decisions = (0..session.proposals.len())
    .map(|i| (i, session.state(i)))
    .collect();
  let review::Outcome::Write = outcome else {
    write_log(&prefix, &log);
    crate::outln!();
    report::line("Nothing written: the specification is as before.");
    return Ok(Outcome::Discarded);
  };
  let written = write(&root, &session, &base)?;
  log.written = written.clone();
  write_log(&prefix, &log);
  print_written(&session, &written, &config, dirty);
  Ok(Outcome::Ok)
}

/// What the proposals leave out, shown in the summaries.
pub struct Notes {
  pub not_covered: Option<String>,
  pub too_long: Vec<String>,
  pub not_shown: usize,
}

impl Notes {
  fn new(limited: &proposal::Limited, reply: &Reply) -> Self {
    Notes {
      not_covered: reply.not_covered.clone(),
      too_long: limited
        .too_long
        .iter()
        .map(|p| {
          format!(
            "{}:{} {}, {} lines",
            p.file,
            p.line(),
            p.section
              .as_ref()
              .map(|s| format!("[{s}]"))
              .unwrap_or_default(),
            p.added()
          )
        })
        .collect(),
      not_shown: limited.not_shown,
    }
  }

  /// The lines of the notes, without styles.
  pub fn lines(&self) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(text) = &self.not_covered {
      out.push(format!("Not covered: {text}"));
    }
    if self.not_shown > 0 {
      out.push(format!(
        "{} not shown: at most {} proposals",
        report::plural(self.not_shown, "more change", "more changes"),
        proposal::MAX_PROPOSALS
      ));
    }
    for item in &self.too_long {
      out.push(format!(
        "Too long, dropped (more than {} lines): {item}",
        proposal::MAX_LINES
      ));
    }
    out
  }

  pub fn print(&self) {
    let width = report::width();
    for line in self.lines() {
      report::line(&report::wrap(&line, 0, 2, width));
    }
  }
}

fn as_warning(mut problem: Problem) -> Problem {
  problem.kind = crate::outcome::Kind::Warning;
  problem
}

fn with_suffix(prefix: &Path, suffix: &str) -> PathBuf {
  let mut name = prefix.as_os_str().to_owned();
  name.push(suffix);
  PathBuf::from(name)
}

/// Reads the text, the standard input and the files; with none of them,
/// opens the editor on a template. `None` when the text written there is
/// empty.
fn gather(
  options: &Options,
  logs: &Path,
  stamp: &str,
  spec_dir: &str,
) -> Res<Option<Input>> {
  let mut prompt = String::new();
  let mut words = 0;
  let mut copies = Vec::new();
  let mut files = Vec::new();
  if let Some(text) = options.text.as_deref().filter(|t| !t.trim().is_empty()) {
    prompt.push_str(&format!("### Text of the author\n\n{}\n\n", text.trim()));
    words += text.split_whitespace().count();
  }
  let stdin = std::io::stdin();
  if !stdin.is_terminal() {
    let mut text = String::new();
    let _ = stdin.lock().read_to_string(&mut text);
    if !text.trim().is_empty() {
      let (text, note) = tail(&text);
      prompt
        .push_str(&format!("### Standard input{note}\n\n{}\n\n", text.trim()));
      words += text.split_whitespace().count();
    }
  }
  let mut names: Vec<String> = Vec::new();
  for path in &options.files {
    let label = path.display().to_string();
    let bytes = fs::read(path).map_err(|e| {
      Fail::system(
        &label,
        format!("cannot read the file: {e}"),
        "check the path; --from-file takes a text file, a log, code or an \
         image (png, jpg, gif, webp)",
      )
    })?;
    let file_name = path
      .file_name()
      .map(|n| n.to_string_lossy().to_string())
      .unwrap_or_else(|| "input".into());
    let mut name = file_name.clone();
    let mut n = 2;
    while names.contains(&name) {
      name = format!("{n}-{file_name}");
      n += 1;
    }
    names.push(name.clone());
    let extension = path
      .extension()
      .map(|e| e.to_string_lossy().to_lowercase())
      .unwrap_or_default();
    let kind = if IMAGES.contains(&extension.as_str()) {
      prompt.push_str(&format!(
        "### Image: {INPUT_DIR}/{name}\n\nAn image given by the author: open \
         it with your tool to read it.\n\n"
      ));
      "image"
    } else if let Ok(text) = String::from_utf8(bytes.clone()) {
      let (shown, note) = tail(&text);
      prompt.push_str(&format!(
        "### File: {name}{note} (also in {INPUT_DIR}/{name})\n\n{}\n\n",
        shown.trim_end()
      ));
      words += shown.split_whitespace().count();
      "text"
    } else {
      return Err(Fail::usage(
        &label,
        "this file is neither text nor an image tym knows",
        "give a text file, a log, code or an image (png, jpg, gif, webp)",
      ));
    };
    files.push(InputFile {
      path: label,
      bytes: bytes.len() as u64,
      fingerprint: crate::spec::fingerprint(&String::from_utf8_lossy(&bytes)),
      kind,
    });
    copies.push((path.clone(), name));
  }
  if prompt.is_empty() && options.files.is_empty() {
    let terminal =
      std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    if !terminal {
      return Err(Fail::usage(
        "tym propose",
        "nothing to propose from, and no terminal for the text box",
        "give a text (tym propose \"...\"), a file (--from-file log.txt) or \
         the standard input (cat log.txt | tym propose)",
      ));
    }
    let action = format!(
      "The agent reads the project and proposes at most {} changes to \
       {spec_dir}/, each to accept or reject: nothing is written before.",
      proposal::MAX_PROPOSALS
    );
    let Some(draft) = crate::input::run(logs, stamp, &action)? else {
      return Ok(None);
    };
    let text = draft.text();
    words += text.split_whitespace().count();
    prompt.push_str(&format!("### Text of the author\n\n{}\n\n", text.trim()));
    for image in draft.used_images() {
      let extension = image
        .path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_else(|| "png".into());
      let mut name = format!("image-{}.{extension}", image.number);
      while names.contains(&name) {
        name = format!("{}-{name}", image.number);
      }
      names.push(name.clone());
      let bytes = fs::read(&image.path).map_err(|e| {
        Fail::system(
          image.path.display().to_string(),
          format!("cannot read the image: {e}"),
          "paste it again, or give it with --from-file",
        )
      })?;
      prompt.push_str(&format!(
        "### Image #{n}: {INPUT_DIR}/{name}\n\n[Image #{n}] in the text of \
         the author: open it with your tool to read it.\n\n",
        n = image.number
      ));
      files.push(InputFile {
        path: image.path.display().to_string(),
        bytes: bytes.len() as u64,
        fingerprint: crate::spec::fingerprint(&String::from_utf8_lossy(&bytes)),
        kind: "image",
      });
      copies.push((image.path.clone(), name));
    }
  }
  let mut summary =
    format!("input: {}", report::plural(words, "word", "words"));
  if !copies.is_empty() {
    summary.push_str(&format!(
      ", {} ({})",
      report::plural(copies.len(), "file", "files"),
      names.join(", ")
    ));
  }
  Ok(Some(Input {
    prompt,
    copies,
    summary,
    files,
  }))
}

/// The end of a long text, with a note for the heading.
fn tail(text: &str) -> (String, String) {
  if text.len() <= MAX_TEXT {
    return (text.to_string(), String::new());
  }
  let mut start = text.len() - MAX_TEXT;
  while !text.is_char_boundary(start) {
    start += 1;
  }
  let cut = &text[start..];
  let cut = cut.split_once('\n').map(|(_, rest)| rest).unwrap_or(cut);
  (
    cut.to_string(),
    format!(
      " (only the last {} KB of {} KB)",
      MAX_TEXT / 1024,
      text.len() / 1024
    ),
  )
}

/// Copies the files of the author, the last test log and the JUnit report
/// in `.tym-input/` of the worktree: the agent works there.
fn copy_inputs(root: &Path, worktree: &Path, input: &Input) -> Res<()> {
  let dir = worktree.join(INPUT_DIR);
  let fail = |e: std::io::Error| {
    Fail::system(
      dir.display().to_string(),
      format!("cannot copy the input for the agent: {e}"),
      "check the permissions of the cache folder",
    )
  };
  fs::create_dir_all(&dir).map_err(fail)?;
  for (from, name) in &input.copies {
    fs::copy(from, dir.join(name)).map_err(fail)?;
  }
  let mut logs = Vec::new();
  if let Ok(log_dir) = gitops::log_dir(root) {
    logs.push(log_dir.join("test.log"));
  }
  logs.push(root.join(".tym/results/junit.xml"));
  for log in logs.into_iter().filter(|l| l.is_file()) {
    let target = dir.join("logs");
    fs::create_dir_all(&target).map_err(fail)?;
    if let Some(name) = log.file_name() {
      fs::copy(&log, target.join(name)).map_err(fail)?;
    }
  }
  Ok(())
}

/// Files the agent changed outside the specification, `.tym-input/` aside.
fn outside_spec(worktree: &Path, config: &Config) -> Res<Vec<String>> {
  let spec = format!("{}/", config.spec_dir);
  Ok(
    gitops::status(worktree)?
      .into_iter()
      .map(|(_, path)| path)
      .filter(|p| !p.starts_with(&spec) && !p.starts_with(INPUT_DIR))
      .collect(),
  )
}

fn agent_failed(run: &AgentRun, prefix: &Path) -> Outcome {
  let logs = format!(
    "the prompt and the output of the agent are in {}.*",
    prefix.display()
  );
  let interrupted = STOP.load(Ordering::SeqCst)
    || matches!(run.status, AgentStatus::Interrupted | AgentStatus::Finished);
  if interrupted {
    crate::errln!(
      "{WARNING}Stopped{WARNING:#} after {}: nothing written, the \
       specification is as before.",
      report::duration(run.seconds)
    );
    crate::errln!("{NOTE}{logs}{NOTE:#}");
    return Outcome::Discarded;
  }
  let why = match &run.status {
    AgentStatus::Failed(why) => why.clone(),
    _ => format!(
      "the agent ran out of time ({} minutes)",
      proposal::TIMEOUT_MINUTES
    ),
  };
  report::problems(&[Problem::error(
    "agent",
    format!(
      "{why}, after {} s; nothing written, the specification is as before",
      run.seconds
    ),
    logs,
  )]);
  report::next_err("tym propose", "to try again");
  Outcome::AgentFailed
}

/// Writes the files of the accepted proposals, each through a temporary
/// file and a rename. A file changed since the proposals were made is not
/// written. Returns the files written.
fn write(
  root: &Path,
  session: &Session,
  base: &BTreeMap<String, String>,
) -> Res<Vec<String>> {
  let mut written = Vec::new();
  let mut skipped = Vec::new();
  for (file, text) in session.finals() {
    let path = root.join(&file);
    let now = fs::read_to_string(&path).ok();
    if now.as_ref() != base.get(&file) {
      skipped.push(file);
      continue;
    }
    let fail = |e: std::io::Error| {
      Fail::system(
        &file,
        format!("cannot write the file: {e}"),
        "check its permissions; the proposals are in the log of .git/tym/",
      )
    };
    match text {
      None => fs::remove_file(&path).map_err(fail)?,
      Some(text) => {
        if let Some(parent) = path.parent() {
          fs::create_dir_all(parent).map_err(fail)?;
        }
        let temporary = path.with_extension("ty.tym-new");
        fs::write(&temporary, text).map_err(fail)?;
        fs::rename(&temporary, &path).map_err(fail)?;
      }
    }
    written.push(file);
  }
  if !skipped.is_empty() {
    report::problems(&[Problem::warning(
      skipped.join(", "),
      "changed while the proposals were reviewed: not written",
      "the accepted text is in .git/tym/propose-*.proposals.json",
    )]);
  }
  Ok(written)
}

fn print_written(
  session: &Session,
  written: &[String],
  config: &Config,
  dirty: bool,
) {
  crate::outln!();
  let accepted: Vec<usize> = (0..session.proposals.len())
    .filter(|&i| {
      matches!(
        session.state(i),
        proposal::State::Accepted | proposal::State::Edited
      ) && written.contains(&session.proposals[i].file)
    })
    .collect();
  crate::outln!(
    "{HEADING}Written {}{HEADING:#}",
    report::plural(accepted.len(), "proposal", "proposals")
  );
  for i in accepted {
    let p = &session.proposals[i];
    let word = if session.state(i) == proposal::State::Edited {
      "edited"
    } else {
      p.operation()
    };
    let section = p
      .section
      .as_ref()
      .map(|s| format!("  [{s}]"))
      .unwrap_or_default();
    report::line(&format!("  {word:<9} {}:{}{section}", p.file, p.line()));
  }
  let why = if dirty {
    "to read what changed, with the changes not committed before; then \
     tym build"
  } else {
    "to read what changed, then tym build"
  };
  report::next(&format!("git diff {}/", config.spec_dir), why);
}

fn write_log(prefix: &Path, log: &Log) {
  if let Ok(text) = serde_json::to_string_pretty(log) {
    let _ = fs::write(with_suffix(prefix, ".proposals.json"), text);
  }
}

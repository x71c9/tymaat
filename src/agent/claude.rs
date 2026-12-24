//! `claude -p`, with the subscription of the author.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::{Agent, AgentRun, Status, Usage};
use crate::config::DEFAULT_DENY;
use crate::outcome::{Fail, Res};

pub struct Claude {
  /// Only these tools, when set; otherwise the automatic permissions of
  /// Claude Code (`--permission-mode auto`).
  pub tools: Option<String>,
  /// Tools refused on top of [`DEFAULT_DENY`].
  pub deny: Vec<String>,
}

/// What the agent may do in one call.
enum Access<'a> {
  /// No tool at all: the contradiction check.
  None,
  /// Only the listed tools, file edits accepted.
  List(&'a str),
  /// The automatic permissions of Claude Code.
  Auto,
}

fn with_suffix(prefix: &Path, suffix: &str) -> PathBuf {
  let mut name = prefix.as_os_str().to_owned();
  name.push(suffix);
  PathBuf::from(name)
}

impl Agent for Claude {
  fn name(&self) -> &str {
    "claude"
  }

  fn ready(&self) -> Res<()> {
    let ok = Command::new("claude")
      .arg("--version")
      .stdin(Stdio::null())
      .output()
      .is_ok_and(|o| o.status.success());
    if ok {
      Ok(())
    } else {
      Err(Fail::system(
        "claude",
        "the claude command is not available",
        "install Claude Code and log in with the subscription (claude, then \
         /login); tym never uses API keys",
      ))
    }
  }

  fn run(
    &self,
    workdir: &Path,
    prompt: &str,
    timeout_minutes: u64,
    log_prefix: &Path,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(&[String], Usage),
  ) -> Res<AgentRun> {
    let access = match &self.tools {
      Some(tools) => Access::List(tools),
      None => Access::Auto,
    };
    self.launch(
      workdir,
      prompt,
      access,
      timeout_minutes,
      log_prefix,
      stop,
      progress,
    )
  }

  fn check(
    &self,
    workdir: &Path,
    prompt: &str,
    timeout_minutes: u64,
    log_prefix: &Path,
    stop: &AtomicBool,
  ) -> Res<AgentRun> {
    self.launch(
      workdir,
      prompt,
      Access::None,
      timeout_minutes,
      log_prefix,
      stop,
      &mut |_, _| {},
    )
  }
}

impl Claude {
  /// Runs `claude -p` with `access`. With tools the output is a stream of
  /// JSON lines, read while the agent works for its `CHOICE:` lines.
  #[allow(clippy::too_many_arguments)]
  fn launch(
    &self,
    workdir: &Path,
    prompt: &str,
    access: Access,
    timeout_minutes: u64,
    log_prefix: &Path,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(&[String], Usage),
  ) -> Res<AgentRun> {
    // --safe-mode: no CLAUDE.md, skills, plugins, hooks or MCP servers of
    // the user, while the subscription still works (--bare would need an
    // API key); verified with claude 2.1.346. --permission-mode auto with
    // -p and a deny list verified with claude 2.1.352.
    let mut args: Vec<String> = [
      "-p",
      "--safe-mode",
      "--strict-mcp-config",
      "--no-session-persistence",
      "--permission-prompts",
      "none",
    ]
    .map(String::from)
    .to_vec();
    match access {
      Access::None => {
        args
          .extend(["--output-format", "json", "--tools", ""].map(String::from));
      }
      Access::List(tools) => {
        args.extend(
          ["--permission-mode", "acceptEdits", "--allowedTools", tools]
            .map(String::from),
        );
      }
      Access::Auto => {
        args.extend(["--permission-mode", "auto"].map(String::from));
      }
    }
    if !matches!(access, Access::None) {
      args.extend(
        ["--output-format", "stream-json", "--verbose"].map(String::from),
      );
      args.push("--disallowedTools".into());
      args.extend(DEFAULT_DENY.iter().map(|d| d.to_string()));
      args.extend(self.deny.iter().cloned());
    }
    let out_path = with_suffix(log_prefix, ".agent.json");
    let err_path = with_suffix(log_prefix, ".agent.err");
    let create = |p: &Path| {
      File::create(p).map_err(|e| {
        Fail::system(
          p.display().to_string(),
          format!("cannot write the log of the agent: {e}"),
          "check the permissions of the .git folder",
        )
      })
    };
    let out = create(&out_path)?;
    let err = create(&err_path)?;
    let started = Instant::now();
    let mut child = Command::new("claude")
      .args(&args)
      // the claude.ai artifacts (a design system, a design) that the
      // specification links to: -p leaves them off, and this variable, not
      // documented, turns them on, --safe-mode included; verified with
      // claude 2.1.353. The Artifact tool both reads and publishes, so it
      // cannot be limited to reading.
      .env("CLAUDE_CODE_ARTIFACT", "1")
      .current_dir(workdir)
      .stdin(Stdio::piped())
      .stdout(out)
      .stderr(err)
      // its own process group: Ctrl-C reaches tym only, and tym stops the
      // whole group
      .process_group(0)
      .spawn()
      .map_err(|e| {
        Fail::system(
          "claude",
          format!("cannot start claude: {e}"),
          "install Claude Code and make sure claude is on the PATH",
        )
      })?;
    if let Some(mut stdin) = child.stdin.take() {
      let _ = stdin.write_all(prompt.as_bytes());
    }
    let mut stream = Stream::new(&out_path);
    let limit = Duration::from_secs(timeout_minutes * 60);
    let status = loop {
      match child.try_wait() {
        Ok(Some(status)) => break Some(status),
        Ok(None) => {}
        Err(_) => break None,
      }
      let choices = stream.choices();
      progress(&choices, stream.usage());
      if stop.load(Ordering::SeqCst) {
        stop_group(&mut child);
        return Ok(stopped(Status::Interrupted, started));
      }
      if started.elapsed() >= limit {
        stop_group(&mut child);
        return Ok(stopped(Status::TimedOut, started));
      }
      std::thread::sleep(Duration::from_millis(200));
    };
    let choices = stream.choices();
    progress(&choices, stream.usage());
    let seconds = started.elapsed().as_secs();
    let text = fs::read_to_string(&out_path).unwrap_or_default();
    let mut run = parse_reply(&text, seconds);
    let exit_ok = status.is_some_and(|s| s.success());
    if run.status == Status::Finished && !exit_ok {
      let code = status
        .and_then(|s| s.code())
        .map(|c| format!("exit code {c}"))
        .unwrap_or_else(|| "stopped by a signal".into());
      run.status = Status::Failed(format!("claude ended with {code}"));
    }
    Ok(run)
  }
}

/// Reads the stream of JSON lines of `claude -p` while it grows.
struct Stream {
  path: PathBuf,
  offset: u64,
  partial: String,
  seen: BTreeSet<String>,
  /// The usage of every message read so far, by message id: the events of
  /// one message repeat it.
  usage: BTreeMap<String, Usage>,
}

impl Stream {
  fn new(path: &Path) -> Self {
    Self {
      path: path.to_path_buf(),
      offset: 0,
      partial: String::new(),
      seen: BTreeSet::new(),
      usage: BTreeMap::new(),
    }
  }

  /// The tokens used so far, from the messages read by [`Stream::choices`].
  fn usage(&self) -> Usage {
    self.usage.values().fold(Usage::default(), |sum, u| Usage {
      tokens_in: sum.tokens_in + u.tokens_in,
      tokens_out: sum.tokens_out + u.tokens_out,
    })
  }

  /// The `CHOICE:` lines written by the agent since the last call; also
  /// reads the usage of the messages.
  fn choices(&mut self) -> Vec<String> {
    let mut found = Vec::new();
    let Ok(mut file) = File::open(&self.path) else {
      return found;
    };
    if file.seek(SeekFrom::Start(self.offset)).is_err() {
      return found;
    }
    let mut bytes = Vec::new();
    let Ok(read) = file.read_to_end(&mut bytes) else {
      return found;
    };
    self.offset += read as u64;
    self.partial.push_str(&String::from_utf8_lossy(&bytes));
    while let Some(end) = self.partial.find('\n') {
      let line: String = self.partial.drain(..=end).collect();
      if let Some((id, usage)) = usage_in(&line) {
        self.usage.insert(id, usage);
      }
      for choice in choices_in(&line) {
        if self.seen.insert(choice.clone()) {
          found.push(choice);
        }
      }
    }
    found
  }
}

/// The id and the usage of the message of one `assistant` event of the
/// stream.
pub fn usage_in(event: &str) -> Option<(String, Usage)> {
  let json = serde_json::from_str::<Value>(event.trim()).ok()?;
  if json["type"] != "assistant" {
    return None;
  }
  let message = &json["message"];
  let usage = &message["usage"];
  if !usage.is_object() {
    return None;
  }
  let n = |k: &str| usage[k].as_u64().unwrap_or(0);
  let id = message["id"].as_str().unwrap_or_default().to_string();
  Some((
    id,
    Usage {
      tokens_in: n("input_tokens")
        + n("cache_read_input_tokens")
        + n("cache_creation_input_tokens"),
      tokens_out: n("output_tokens"),
    },
  ))
}

/// The `CHOICE:` lines in the text of one event of the stream.
pub fn choices_in(event: &str) -> Vec<String> {
  let Ok(json) = serde_json::from_str::<Value>(event.trim()) else {
    return Vec::new();
  };
  if json["type"] != "assistant" {
    return Vec::new();
  }
  let Some(content) = json["message"]["content"].as_array() else {
    return Vec::new();
  };
  content
    .iter()
    .filter(|c| c["type"] == "text")
    .filter_map(|c| c["text"].as_str())
    .flat_map(str::lines)
    .filter_map(|l| {
      let l = l.trim().trim_start_matches(['-', '*', ' ', '`']);
      l.strip_prefix("CHOICE:")
        .map(|c| c.trim().trim_end_matches('`').trim().to_string())
    })
    .filter(|c| !c.is_empty())
    .collect()
}

fn stopped(status: Status, started: Instant) -> AgentRun {
  AgentRun {
    status,
    reply: String::new(),
    seconds: started.elapsed().as_secs(),
    turns: None,
    tokens_in: 0,
    tokens_out: 0,
    denials: Vec::new(),
  }
}

/// SIGTERM to the whole group, then SIGKILL after two seconds.
fn stop_group(child: &mut Child) {
  let group = child.id() as i32;
  // SAFETY: kill with a negative pid signals a process group; no memory is
  // touched.
  unsafe {
    libc::kill(-group, libc::SIGTERM);
  }
  for _ in 0..20 {
    if matches!(child.try_wait(), Ok(Some(_))) {
      return;
    }
    std::thread::sleep(Duration::from_millis(100));
  }
  // SAFETY: as above.
  unsafe {
    libc::kill(-group, libc::SIGKILL);
  }
  let _ = child.wait();
}

/// Reads the reply of `claude -p`: one JSON object (`--output-format
/// json`), or the last `result` event of a stream of JSON lines
/// (`--output-format stream-json`).
pub fn parse_reply(text: &str, seconds: u64) -> AgentRun {
  let mut run = AgentRun {
    status: Status::Finished,
    reply: String::new(),
    seconds,
    turns: None,
    tokens_in: 0,
    tokens_out: 0,
    denials: Vec::new(),
  };
  let json = serde_json::from_str::<Value>(text.trim()).ok().or_else(|| {
    text
      .lines()
      .rev()
      .filter_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
      .find(|v| v["type"] == "result")
  });
  let Some(json) = json else {
    run.status = Status::Failed("the reply of claude is not JSON".into());
    return run;
  };
  run.reply = json["result"].as_str().unwrap_or_default().to_string();
  run.turns = json["num_turns"].as_u64();
  let usage = &json["usage"];
  let n = |k: &str| usage[k].as_u64().unwrap_or(0);
  run.tokens_in = n("input_tokens")
    + n("cache_read_input_tokens")
    + n("cache_creation_input_tokens");
  run.tokens_out = n("output_tokens");
  if let Some(list) = json["permission_denials"].as_array() {
    run.denials = list
      .iter()
      .map(|d| {
        let tool = d["tool_name"].as_str().unwrap_or("tool");
        let input = &d["tool_input"];
        let what = input["command"]
          .as_str()
          .or_else(|| input["file_path"].as_str())
          .map(str::to_string)
          .unwrap_or_else(|| input.to_string());
        let first = what.lines().next().unwrap_or_default();
        format!("{tool}: {first}")
      })
      .collect();
  }
  if json["is_error"].as_bool() == Some(true) {
    let why = json["subtype"].as_str().unwrap_or("error");
    let detail = run.reply.lines().next().unwrap_or_default();
    run.status = Status::Failed(format!("claude reported {why}: {detail}"));
  }
  run
}

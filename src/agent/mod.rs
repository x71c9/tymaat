//! The agent that writes code and tests, behind a small interface.

pub mod claude;

use std::path::Path;
use std::sync::atomic::AtomicBool;

use crate::config::Config;
use crate::outcome::Res;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Status {
  Finished,
  /// The agent reported an error or stopped badly; the text says how.
  Failed(String),
  TimedOut,
  Interrupted,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AgentRun {
  pub status: Status,
  /// The final reply of the agent.
  pub reply: String,
  pub seconds: u64,
  pub turns: Option<u64>,
  /// Input, cache read and cache creation tokens.
  pub tokens_in: u64,
  pub tokens_out: u64,
  /// Commands asked by the agent and refused by its permissions.
  pub denials: Vec<String>,
}

/// Tokens used so far by the agent, while it works.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Usage {
  /// Input, cache read and cache creation tokens.
  pub tokens_in: u64,
  pub tokens_out: u64,
}

pub trait Agent {
  fn name(&self) -> &str;
  /// Checks that the agent can run, before any branch is created.
  fn ready(&self) -> Res<()>;
  /// Runs the agent in `workdir` with `prompt`; its raw output goes to
  /// `<log_prefix>.agent.json` and `<log_prefix>.agent.err`. `progress` is
  /// called a few times a second while the agent works, and once at the end,
  /// with the `CHOICE:` lines the agent wrote since the last call and the
  /// tokens used so far.
  fn run(
    &self,
    workdir: &Path,
    prompt: &str,
    timeout_minutes: u64,
    log_prefix: &Path,
    stop: &AtomicBool,
    progress: &mut dyn FnMut(&[String], Usage),
  ) -> Res<AgentRun>;
  /// Asks the agent a question with `prompt`, without any tool: it reads
  /// nothing and writes nothing. Logs as in `run`.
  fn check(
    &self,
    workdir: &Path,
    prompt: &str,
    timeout_minutes: u64,
    log_prefix: &Path,
    stop: &AtomicBool,
  ) -> Res<AgentRun>;
}

pub fn from_config(config: &Config) -> Box<dyn Agent> {
  Box::new(claude::Claude {
    tools: config.agent_tools.clone(),
    deny: config.agent_deny.clone(),
  })
}

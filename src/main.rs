use std::path::PathBuf;
use std::process::ExitCode;

use clap::{ArgGroup, CommandFactory, FromArgMatches, Parser, Subcommand};
use clap_complete::engine::ArgValueCandidates;

use tymaat::commands::{self, build};
use tymaat::completion;
use tymaat::config::Scope;
use tymaat::outcome::Outcome;
use tymaat::report;

/// Develops software with an AI agent from a human-written, sectioned
/// specification in .ty files.
#[derive(Parser)]
#[command(version, name = "tym", max_term_width = 80)]
struct Cli {
  #[command(subcommand)]
  command: Command,
}

#[derive(Subcommand)]
enum Command {
  /// Prepare a project: tymaat.ini, spec/main.ty and .gitignore; never
  /// overwrites a file and never commits.
  Init {
    /// Take every default without asking: create the repository, the folder
    /// name as title, English as language, code as folder of the code.
    #[arg(short, long)]
    yes: bool,
    /// The title of the project, written in spec/main.ty; by default the
    /// folder name.
    #[arg(long)]
    title: Option<String>,
    /// The language of the decisions of the agent, any language; English by
    /// default, empty for the language of the specification.
    #[arg(long)]
    language: Option<String>,
    /// The folder of the code, the tests and the files of the tools, relative
    /// to the root; code by default, . for the root.
    #[arg(long)]
    code_dir: Option<String>,
    /// The command that runs every test and writes a JUnit report; without it
    /// the agent proposes one at the first build.
    #[arg(long)]
    test_command: Option<String>,
  },
  /// Check the specification and list the sections to build, without AI.
  Check,
  /// Print again the report of a build: choose it from the list, or give
  /// -1 for the latest, -2 for the one before, or the time of a build.
  Show {
    /// -1 for the latest build, -2 for the one before, or the time of a
    /// build, such as 20261218-112940.
    #[arg(allow_hyphen_values = true, add = ArgValueCandidates::new(completion::builds))]
    build: Option<String>,
    /// The latest build, as -1.
    #[arg(long, conflicts_with = "build")]
    latest: bool,
  },
  /// Let the agent write code and tests of the sections to build, on a
  /// branch; then accept, discard or keep it.
  #[command(group(ArgGroup::new("choice").args(["yes", "discard", "keep"])))]
  Build {
    /// Accept the build if its checks pass, without asking.
    #[arg(long)]
    yes: bool,
    /// Discard the build without asking.
    #[arg(long)]
    discard: bool,
    /// Keep the build on its branch without asking.
    #[arg(long)]
    keep: bool,
    /// For this build only, instead of [build] scope of tymaat.ini: minimal
    /// builds only what the specification asks, complete lets the agent
    /// complete what it leaves out.
    #[arg(long, value_name = "SCOPE", value_parser = ["minimal", "complete"])]
    scope: Option<String>,
  },
  /// Experimental: propose at most 3 changes to the specification, accepted
  /// one by one.
  ///
  /// From a text, a log, a ticket or a screenshot; nothing written before.
  Propose {
    /// The problem, in words; with no text and no file, a text box opens
    /// (images with Ctrl+V, the editor with Ctrl+G).
    text: Option<String>,
    /// Text, log, code or image with the problem; repeatable.
    #[arg(long = "from-file", value_name = "FILE", value_hint = clap::ValueHint::FilePath)]
    from_file: Vec<PathBuf>,
  },
  /// Run the tests, link every failure to its section and check that the
  /// tests of the author examples depend on them, without AI.
  Test {
    /// Skip the sensitivity check: the tests of the author examples are not
    /// run again with altered expected outputs.
    #[arg(long)]
    fast: bool,
  },
  /// Run a command of the project, described in a section under [run] and
  /// written by the agent; without a name, list them.
  Run {
    /// The name of the command: deploy for the section [run.deploy].
    #[arg(add = ArgValueCandidates::new(completion::run_names))]
    name: Option<String>,
    /// Arguments added to the command.
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    args: Vec<String>,
  },
  /// Accept a kept build into the branch it started from.
  Merge {
    /// The build branch; by default the current one or the only kept one.
    #[arg(add = ArgValueCandidates::new(completion::kept_branches))]
    branch: Option<String>,
    /// Merge a build whose checks failed; the merge commit says so.
    #[arg(long)]
    force: bool,
  },
  /// Bring the specification, the code and .tym/ back to an accepted
  /// build, with a new commit; without a build, choose from the list.
  Rollback {
    /// -1 for the latest build, -2 for the one before, or the time of a
    /// build, such as 20261218-112940.
    #[arg(allow_hyphen_values = true, add = ArgValueCandidates::new(completion::builds))]
    build: Option<String>,
    /// Roll back without asking.
    #[arg(long)]
    yes: bool,
  },
  /// Delete a kept or interrupted build, its branch and its worktree.
  Discard {
    /// The build branch; by default the current one or the only kept one.
    #[arg(add = ArgValueCandidates::new(completion::kept_branches))]
    branch: Option<String>,
  },
  /// Rewrite the layout of the .ty files: width, blank lines, trailing
  /// spaces, as set in [format] of tymaat.ini. No section needs a new build.
  Format {
    /// The .ty files; by default every file of the specification.
    #[arg(add = ArgValueCandidates::new(completion::spec_files))]
    files: Vec<PathBuf>,
    /// Change nothing: list the files that would change, and exit with 6 if
    /// any.
    #[arg(long)]
    check: bool,
  },
  /// Run the language server of the .ty files for an editor, on standard
  /// input and output: colors, go to definition of [[...]], errors.
  Lsp,
  /// Install the completion of the command line in bash, zsh and fish and
  /// the support of the .ty files in the editors found, after one
  /// confirmation.
  Setup {
    /// Apply the changes without asking.
    #[arg(short, long)]
    yes: bool,
    /// Take away what tym setup installed.
    #[arg(long)]
    remove: bool,
    /// Only list the changes.
    #[arg(long)]
    dry_run: bool,
  },
  /// Print the completion of the command line for a shell, both for tym
  /// and tymaat; tym setup installs it.
  Completion {
    /// bash, zsh or fish.
    #[arg(value_parser = completion::SHELLS)]
    shell: String,
  },
}

/// The name the program was started with: tym or tymaat.
fn invoked() -> &'static str {
  let stem = std::env::args_os()
    .next()
    .map(PathBuf::from)
    .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()));
  completion::NAMES
    .into_iter()
    .find(|n| stem.as_deref() == Some(*n))
    .unwrap_or("tym")
}

fn command() -> clap::Command {
  Cli::command().name(invoked()).bin_name(invoked())
}

fn main() -> ExitCode {
  clap_complete::CompleteEnv::with_factory(command)
    .var(completion::VAR)
    .complete();
  let parsed = command()
    .try_get_matches()
    .and_then(|m| Cli::from_arg_matches(&m));
  let cli = match parsed {
    Ok(cli) => cli,
    Err(e) => {
      let code = if e.use_stderr() {
        Outcome::Usage.code()
      } else {
        Outcome::Ok.code()
      };
      let _ = e.print();
      return ExitCode::from(code);
    }
  };
  let dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
  let result = match cli.command {
    Command::Init {
      yes,
      title,
      language,
      code_dir,
      test_command,
    } => commands::init::run(
      &dir,
      commands::init::Answers {
        yes,
        title,
        language,
        code_dir,
        test_command,
      },
    ),
    Command::Check => commands::check::run(&dir),
    Command::Show { build, latest } => commands::show::run(&dir, build, latest),
    Command::Build {
      yes,
      discard,
      keep,
      scope,
    } => {
      let mode = if yes {
        build::Mode::Accept
      } else if discard {
        build::Mode::Discard
      } else if keep {
        build::Mode::Keep
      } else {
        build::Mode::Ask
      };
      let scope = scope.map(|s| {
        if s == "complete" {
          Scope::Complete
        } else {
          Scope::Minimal
        }
      });
      build::run(&dir, build::Options { mode, scope })
    }
    Command::Test { fast } => commands::test::run(&dir, !fast),
    Command::Propose { text, from_file } => commands::propose::run(
      &dir,
      commands::propose::Options {
        text,
        files: from_file,
      },
    ),
    Command::Run { name, args } => {
      commands::run::run(&dir, name.as_deref(), &args)
    }
    Command::Merge { branch, force } => {
      commands::merge::merge(&dir, branch.as_deref(), force)
    }
    Command::Rollback { build, yes } => {
      commands::rollback::run(&dir, build, yes)
    }
    Command::Discard { branch } => {
      commands::merge::discard(&dir, branch.as_deref())
    }
    Command::Format { files, check } => {
      commands::format::run(&dir, &files, check)
    }
    Command::Lsp => tymaat::lsp::run(),
    Command::Setup {
      yes,
      remove,
      dry_run,
    } => tymaat::setup::run(tymaat::setup::Options {
      yes,
      remove,
      dry_run,
    }),
    Command::Completion { shell } => {
      completion::write(&shell, &mut std::io::stdout())
    }
  };
  let outcome = match result {
    Ok(outcome) => outcome,
    Err(fail) => {
      report::problems(&fail.problems);
      fail.outcome
    }
  };
  ExitCode::from(outcome.code())
}

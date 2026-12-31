//! `tym setup`: installs the completion of the command line in the shells
//! and the support of the `.ty` files in the editors found on this machine,
//! after one confirmation. `tym setup --remove` takes away what it
//! installed.
//!
//! Files of its own are written whole; in files of the user (`.bashrc`,
//! `.zshrc`, `languages.toml` of Helix, init file of Emacs) only a block
//! between two marker lines is added, so that it can be found again and
//! removed, and a copy of the file is kept first. A file that the user
//! cannot change, such as one written by Nix, is left as it is and the
//! lines to add manually are printed.

use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::choose;
use crate::outcome::{Fail, Outcome, Problem, Res};
use crate::report::{self, ADDED, CHANGED, COMMAND, HEADING, NOTE, WARNING};

/// The identifier of the extension in VS Code, VSCodium, Cursor and
/// Windsurf.
pub const EXTENSION: &str = "x71c9.tymaat";

const NEOVIM: &str = include_str!("../editors/neovim/tymaat.lua");
const VIM_FTDETECT: &str = include_str!("../editors/vim/ftdetect/tymaat.vim");
const VIM_SYNTAX: &str = include_str!("../editors/vim/syntax/tymaat.vim");
const VIM_PLUGIN: &str = include_str!("../editors/vim/plugin/tymaat.vim");
const EMACS: &str = include_str!("../editors/emacs/tymaat-mode.el");
const HELIX: &str = include_str!("../editors/helix/languages.toml");
const BBEDIT: &str = include_str!("../editors/bbedit/tymaat.plist");

const BASH_LINE: &str =
  "command -v tym >/dev/null 2>&1 && eval \"$(tym completion bash)\"";
const ZSH_LINE: &str = "command -v tym >/dev/null 2>&1 && \
   (( $+functions[compdef] )) && eval \"$(tym completion zsh)\"";

pub struct Options {
  pub yes: bool,
  pub remove: bool,
  pub dry_run: bool,
}

/// Where things are on this machine.
pub struct Machine {
  pub home: PathBuf,
  /// `$XDG_CONFIG_HOME`, or `~/.config`.
  pub config: PathBuf,
  /// `$XDG_DATA_HOME`, or `~/.local/share`.
  pub data: PathBuf,
  /// `$ZDOTDIR`, or the home.
  pub zdotdir: PathBuf,
  pub path: Vec<PathBuf>,
  pub macos: bool,
}

impl Machine {
  pub fn from_env() -> Option<Machine> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let dir = |var: &str, default: PathBuf| {
      std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or(default)
    };
    Some(Machine {
      config: dir("XDG_CONFIG_HOME", home.join(".config")),
      data: dir("XDG_DATA_HOME", home.join(".local/share")),
      zdotdir: dir("ZDOTDIR", home.clone()),
      path: std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default(),
      macos: cfg!(target_os = "macos"),
      home,
    })
  }

  /// The first of `names` that is a program in `PATH`.
  fn find(&self, names: &[&str]) -> Option<PathBuf> {
    for dir in &self.path {
      for name in names {
        let candidate = dir.join(name);
        if is_program(&candidate) {
          return Some(candidate);
        }
      }
    }
    None
  }

  /// `path` with the home written as `~`.
  pub fn shown(&self, path: &Path) -> String {
    match path.strip_prefix(&self.home) {
      Ok(rest) => format!("~/{}", rest.display()),
      Err(_) => path.display().to_string(),
    }
  }

  /// The file of the steps done, for `--remove`.
  fn record(&self) -> PathBuf {
    self.config.join("tymaat/setup.tsv")
  }

  fn backups(&self) -> PathBuf {
    self.config.join("tymaat/backups")
  }
}

fn is_program(path: &Path) -> bool {
  use std::os::unix::fs::PermissionsExt;
  std::fs::metadata(path)
    .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    .unwrap_or(false)
}

/// One change of the setup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
  /// A file of its own, written whole.
  File {
    path: PathBuf,
    content: String,
    what: String,
  },
  /// A block between marker lines in a file of the user.
  Block {
    path: PathBuf,
    body: String,
    comment: &'static str,
    what: String,
  },
  /// An extension installed by the program of an editor.
  Extension { program: PathBuf, what: String },
  /// A link with the other name of the binary, next to it.
  Link { path: PathBuf, target: PathBuf },
  /// Something to do manually, with the instruction.
  Manual { what: String, how: String },
}

/// How a step compares with what is already on the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
  New,
  Update,
  Same,
  Manual,
}

/// What was found and what to do.
pub struct Plan {
  pub shells: Vec<&'static str>,
  pub editors: Vec<&'static str>,
  pub steps: Vec<Step>,
}

fn open_marker(comment: &str) -> String {
  format!("{comment} >>> tymaat: tym setup --remove deletes this block >>>")
}

fn close_marker(comment: &str) -> String {
  format!("{comment} <<< tymaat <<<")
}

/// `text` without the block of tymaat, and whether it had one.
pub fn without_block(text: &str, comment: &str) -> (String, bool) {
  let open = open_marker(comment);
  let close = close_marker(comment);
  let lines: Vec<&str> = text.lines().collect();
  let Some(start) = lines.iter().position(|l| l.trim_end() == open) else {
    return (text.to_string(), false);
  };
  let end = lines[start..]
    .iter()
    .position(|l| l.trim_end() == close)
    .map(|i| start + i)
    .unwrap_or(lines.len() - 1);
  let mut kept: Vec<&str> = lines[..start].to_vec();
  // the blank line written before the block
  if kept.last().is_some_and(|l| l.trim().is_empty()) {
    kept.pop();
  }
  kept.extend_from_slice(&lines[end + 1..]);
  let mut out = kept.join("\n");
  if !out.is_empty() {
    out.push('\n');
  }
  (out, true)
}

/// `text` with the block of tymaat at the end, in place of an older one.
pub fn with_block(text: &str, comment: &str, body: &str) -> String {
  let (mut out, _) = without_block(text, comment);
  if !out.is_empty() {
    if !out.ends_with('\n') {
      out.push('\n');
    }
    out.push('\n');
  }
  out.push_str(&open_marker(comment));
  out.push('\n');
  out.push_str(body.trim_end());
  out.push('\n');
  out.push_str(&close_marker(comment));
  out.push('\n');
  out
}

/// Why a file of the user cannot be changed, if it cannot.
fn not_writable(path: &Path) -> Option<String> {
  if let Ok(target) = std::fs::read_link(path) {
    let target = if target.is_absolute() {
      target
    } else {
      path.parent().unwrap_or(Path::new("/")).join(target)
    };
    if target.starts_with("/nix/store") {
      return Some("is written by Nix".to_string());
    }
  }
  match std::fs::metadata(path) {
    Ok(m) if m.permissions().readonly() => Some("is read-only".to_string()),
    _ => None,
  }
}

/// A block in `path`, or the lines to add manually when the file cannot be
/// changed.
fn block_or_manual(
  m: &Machine,
  path: PathBuf,
  body: &str,
  comment: &'static str,
  what: &str,
) -> Step {
  match not_writable(&path) {
    Some(why) => Step::Manual {
      what: what.to_string(),
      how: format!(
        "{} {why}: add these lines to its configuration\n{}",
        m.shown(&path),
        body.trim_end()
      ),
    },
    None => Step::Block {
      path,
      body: body.to_string(),
      comment,
      what: what.to_string(),
    },
  }
}

/// The lines of the Helix file of the repository, without its comments.
fn helix_body() -> String {
  HELIX
    .lines()
    .skip_while(|l| l.starts_with('#') || l.trim().is_empty())
    .collect::<Vec<_>>()
    .join("\n")
}

/// The editors of the VS Code family: name in `PATH`, label, program on
/// macOS.
const CODE_FAMILY: [(&str, &str, &str); 4] = [
  (
    "code",
    "VS Code",
    "/Applications/Visual Studio Code.app/Contents/Resources/app/bin/code",
  ),
  (
    "codium",
    "VSCodium",
    "/Applications/VSCodium.app/Contents/Resources/app/bin/codium",
  ),
  (
    "cursor",
    "Cursor",
    "/Applications/Cursor.app/Contents/Resources/app/bin/cursor",
  ),
  (
    "windsurf",
    "Windsurf",
    "/Applications/Windsurf.app/Contents/Resources/app/bin/windsurf",
  ),
];

/// The folders where the IDEs of JetBrains keep their settings.
fn jetbrains_found(m: &Machine) -> bool {
  let base = if m.macos {
    m.home.join("Library/Application Support/JetBrains")
  } else {
    m.config.join("JetBrains")
  };
  std::fs::read_dir(base)
    .map(|entries| {
      entries.flatten().any(|e| {
        let name = e.file_name().to_string_lossy().into_owned();
        e.path().is_dir()
          && name.chars().any(|c| c.is_ascii_digit())
          && !name.starts_with("Toolbox")
      })
    })
    .unwrap_or(false)
}

/// The other name of the binary, when it is not next to it nor in `PATH`:
/// a release archive holds only one of the two.
fn missing_name(m: &Machine) -> Option<Step> {
  let exe = std::env::current_exe().ok()?;
  let dir = exe.parent()?;
  let own = exe.file_name()?.to_string_lossy().into_owned();
  if !crate::completion::NAMES.contains(&own.as_str()) {
    return None;
  }
  let other = crate::completion::NAMES.into_iter().find(|n| *n != own)?;
  let path = dir.join(other);
  if path.symlink_metadata().is_ok() || m.find(&[other]).is_some() {
    return None;
  }
  let writable = std::fs::metadata(dir)
    .map(|d| !d.permissions().readonly())
    .unwrap_or(false);
  if !writable {
    return Some(Step::Manual {
      what: format!("the name {other}"),
      how: format!("ln -s {own} {}", path.display()),
    });
  }
  Some(Step::Link {
    path,
    target: PathBuf::from(own),
  })
}

/// Whether `tym setup` has already run on this machine.
pub fn done() -> bool {
  Machine::from_env().is_some_and(|m| m.record().is_file())
}

/// What to install on this machine.
pub fn plan(m: &Machine) -> Plan {
  let mut shells = Vec::new();
  let mut editors = Vec::new();
  let mut steps = Vec::new();

  if let Some(step) = missing_name(m) {
    steps.push(step);
  }
  if m.find(&["bash"]).is_some() {
    shells.push("bash");
    let rc = if m.macos {
      m.home.join(".bash_profile")
    } else {
      m.home.join(".bashrc")
    };
    steps.push(block_or_manual(m, rc, BASH_LINE, "#", "completion of bash"));
  }
  if m.find(&["zsh"]).is_some() {
    shells.push("zsh");
    let rc = m.zdotdir.join(".zshrc");
    steps.push(block_or_manual(m, rc, ZSH_LINE, "#", "completion of zsh"));
  }
  if m.find(&["fish"]).is_some() {
    shells.push("fish");
    for name in crate::completion::NAMES {
      steps.push(Step::File {
        path: m.config.join(format!("fish/completions/{name}.fish")),
        content: format!(
          "# completion of {name}, written by tym setup\n\
           command -q {name}; and {name} completion fish | source\n"
        ),
        what: format!("completion of fish for {name}"),
      });
    }
  }

  if m.find(&["nvim"]).is_some() {
    editors.push("Neovim");
    steps.push(Step::File {
      path: m.data.join("nvim/site/plugin/tymaat.lua"),
      content: NEOVIM.to_string(),
      what: "language server and colors in Neovim".to_string(),
    });
  }
  if m.find(&["vim"]).is_some() {
    editors.push("Vim");
    for (part, content, what) in [
      ("ftdetect", VIM_FTDETECT, "the .ty files in Vim"),
      ("syntax", VIM_SYNTAX, "colors in Vim"),
      ("plugin", VIM_PLUGIN, "language server in Vim, with vim-lsp"),
    ] {
      steps.push(Step::File {
        path: m.home.join(format!(".vim/{part}/tymaat.vim")),
        content: content.to_string(),
        what: what.to_string(),
      });
    }
  }
  for (name, label, mac) in CODE_FAMILY {
    let program = m.find(&[name]).or_else(|| {
      let p = PathBuf::from(mac);
      (m.macos && is_program(&p)).then_some(p)
    });
    if let Some(program) = program {
      editors.push(label);
      steps.push(Step::Extension {
        program,
        what: format!("extension of {label}"),
      });
    }
  }
  if jetbrains_found(m) {
    editors.push("JetBrains");
    steps.push(Step::Manual {
      what: "plugin of the JetBrains IDEs".to_string(),
      how: "in the IDE: Settings, Plugins, Marketplace, search tymaat, \
            Install"
        .to_string(),
    });
  }
  let bbedit_mac = PathBuf::from("/Applications/BBEdit.app");
  if m.find(&["bbedit"]).is_some() || (m.macos && bbedit_mac.is_dir()) {
    editors.push("BBEdit");
    steps.push(Step::File {
      path: m.home.join(
        "Library/Application Support/BBEdit/Language Modules/tymaat.plist",
      ),
      content: BBEDIT.to_string(),
      what: "language module of BBEdit, loaded at its next start".to_string(),
    });
  }
  if m.find(&["hx", "helix"]).is_some() {
    editors.push("Helix");
    let path = m.config.join("helix/languages.toml");
    let configured = std::fs::read_to_string(&path)
      .map(|t| {
        let (rest, _) = without_block(&t, "#");
        rest.contains("[language-server.tymaat]")
      })
      .unwrap_or(false);
    if configured {
      steps.push(Step::Manual {
        what: "language server in Helix".to_string(),
        how: format!(
          "{} already has [language-server.tymaat]: nothing to add",
          m.shown(&path)
        ),
      });
    } else {
      steps.push(block_or_manual(
        m,
        path,
        &helix_body(),
        "#",
        "language server in Helix",
      ));
    }
  }
  if m.find(&["emacs"]).is_some() {
    editors.push("Emacs");
    let dir = if m.home.join(".emacs.d").is_dir() {
      m.home.join(".emacs.d")
    } else if m.config.join("emacs").is_dir() {
      m.config.join("emacs")
    } else {
      m.home.join(".emacs.d")
    };
    let init = if m.home.join(".emacs").is_file() {
      m.home.join(".emacs")
    } else {
      dir.join("init.el")
    };
    let mode = dir.join("tymaat/tymaat-mode.el");
    let load = format!(
      "(load \"{}\" t)",
      mode
        .with_extension("")
        .display()
        .to_string()
        .replace('"', "\\\"")
    );
    steps.push(Step::File {
      path: mode,
      content: EMACS.to_string(),
      what: "mode of the .ty files in Emacs".to_string(),
    });
    steps.push(block_or_manual(
      m,
      init,
      &load,
      ";;",
      "language server in Emacs, with eglot",
    ));
  }
  let zed_mac = PathBuf::from("/Applications/Zed.app");
  if m.find(&["zed", "zeditor"]).is_some() || (m.macos && zed_mac.is_dir()) {
    editors.push("Zed");
    steps.push(Step::Manual {
      what: "extension of Zed".to_string(),
      how:
        "Zed has no extension of tymaat yet: it needs a tree-sitter grammar \
            of the .ty files, planned"
          .to_string(),
    });
  }
  Plan {
    shells,
    editors,
    steps,
  }
}

/// Whether the extension is already installed in the editor of `program`.
fn has_extension(program: &Path) -> bool {
  Command::new(program)
    .arg("--list-extensions")
    .output()
    .map(|o| {
      String::from_utf8_lossy(&o.stdout)
        .lines()
        .any(|l| l.trim().eq_ignore_ascii_case(EXTENSION))
    })
    .unwrap_or(false)
}

/// How `step` compares with the machine.
pub fn status(step: &Step) -> Status {
  match step {
    Step::File { path, content, .. } => match std::fs::read_to_string(path) {
      Ok(t) if t == *content => Status::Same,
      Ok(_) => Status::Update,
      Err(_) => Status::New,
    },
    Step::Block {
      path,
      body,
      comment,
      ..
    } => match std::fs::read_to_string(path) {
      Ok(t) => {
        if with_block(&t, comment, body) == t {
          Status::Same
        } else if without_block(&t, comment).1 {
          Status::Update
        } else {
          Status::New
        }
      }
      Err(_) => Status::New,
    },
    Step::Extension { program, .. } => {
      if has_extension(program) {
        Status::Same
      } else {
        Status::New
      }
    }
    Step::Link { path, .. } => {
      if path.symlink_metadata().is_ok() {
        Status::Same
      } else {
        Status::New
      }
    }
    Step::Manual { .. } => Status::Manual,
  }
}

/// The two lines of a step in the list.
fn describe(m: &Machine, step: &Step, status: Status) -> String {
  let (word, style) = match status {
    Status::New => ("new", ADDED),
    Status::Update => ("update", CHANGED),
    Status::Same => ("same", NOTE),
    Status::Manual => ("manual", WARNING),
  };
  let (target, what) = match step {
    Step::File { path, what, .. } => (m.shown(path), what.clone()),
    Step::Block { path, what, .. } => {
      (m.shown(path), format!("{what}, a block at the end"))
    }
    Step::Link { path, target } => (
      m.shown(path),
      format!(
        "the name {}, a link to {}",
        path.file_name().unwrap_or_default().to_string_lossy(),
        target.display()
      ),
    ),
    Step::Extension { program, what } => (
      format!(
        "{} --install-extension {EXTENSION}",
        program.file_name().unwrap_or_default().to_string_lossy()
      ),
      what.clone(),
    ),
    Step::Manual { what, how } => {
      let how = report::wrap(how, 11, 11, report::MAX_WIDTH);
      return format!(
        "  {style}{word:<8}{style:#} {what}\n           {NOTE}{how}{NOTE:#}"
      );
    }
  };
  format!(
    "  {style}{word:<8}{style:#} {target}\n           {NOTE}{what}{NOTE:#}"
  )
}

fn written_failed(m: &Machine, path: &Path, e: std::io::Error) -> Problem {
  Problem::error(
    m.shown(path),
    format!("cannot write: {e}"),
    "check the permissions of the folder, then run tym setup again",
  )
}

/// Copies a file of the user before it is changed.
fn back_up(m: &Machine, path: &Path) -> Result<(), Problem> {
  let dir = m.backups();
  std::fs::create_dir_all(&dir).map_err(|e| written_failed(m, &dir, e))?;
  let name = path.file_name().unwrap_or_default().to_string_lossy();
  let copy = dir.join(format!("{name}.{}", crate::choose::now()));
  std::fs::copy(path, &copy).map_err(|e| written_failed(m, &copy, e))?;
  Ok(())
}

fn write_file(m: &Machine, path: &Path, content: &str) -> Result<(), Problem> {
  if let Some(parent) = path.parent() {
    std::fs::create_dir_all(parent)
      .map_err(|e| written_failed(m, parent, e))?;
  }
  std::fs::write(path, content).map_err(|e| written_failed(m, path, e))
}

/// Applies one step and returns the line of the record, if any.
fn apply(m: &Machine, step: &Step) -> Result<Option<String>, Problem> {
  match step {
    Step::File { path, content, .. } => {
      write_file(m, path, content)?;
      Ok(Some(format!("file\t{}", path.display())))
    }
    Step::Block {
      path,
      body,
      comment,
      ..
    } => {
      let old = std::fs::read_to_string(path).unwrap_or_default();
      if path.exists() {
        back_up(m, path)?;
      }
      write_file(m, path, &with_block(&old, comment, body))?;
      Ok(Some(format!("block\t{}\t{comment}", path.display())))
    }
    Step::Extension { program, what } => {
      let install = |source: &str| {
        Command::new(program)
          .args(["--install-extension", source, "--force"])
          .output()
      };
      let mut output = install(EXTENSION).map_err(|e| {
        Problem::error(
          program.display().to_string(),
          format!("cannot start: {e}"),
          format!("install the {what} manually: {EXTENSION}"),
        )
      })?;
      // not in the marketplace of this editor: the package of the release
      if !output.status.success()
        && let Some(vsix) = release_package(m)
        && let Ok(second) = install(&vsix.display().to_string())
      {
        output = second;
      }
      if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        let first = err.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
        return Err(Problem::error(
          program.display().to_string(),
          format!("the {what} was not installed: {first}"),
          format!(
            "search tymaat among the extensions of the editor, or run: {} \
             --install-extension {EXTENSION}",
            program.display()
          ),
        ));
      }
      Ok(Some(format!("extension\t{}", program.display())))
    }
    Step::Link { path, target } => {
      std::os::unix::fs::symlink(target, path)
        .map_err(|e| written_failed(m, path, e))?;
      Ok(Some(format!("file\t{}", path.display())))
    }
    Step::Manual { .. } => Ok(None),
  }
}

/// The extension package attached to the release of this version, downloaded
/// with curl; `None` without curl or without network.
fn release_package(m: &Machine) -> Option<PathBuf> {
  let version = env!("CARGO_PKG_VERSION");
  let url = format!(
    "https://github.com/x71c9/tymaat/releases/download/v{version}/\
     tymaat-{version}.vsix"
  );
  let dir = m.config.join("tymaat");
  std::fs::create_dir_all(&dir).ok()?;
  let path = dir.join(format!("tymaat-{version}.vsix"));
  let done = Command::new("curl")
    .args(["-fsSL", "--max-time", "60", "-o"])
    .arg(&path)
    .arg(&url)
    .status()
    .ok()?;
  done.success().then_some(path)
}

/// Adds `lines` to the record, without repeating a line.
fn record(m: &Machine, lines: &[String]) -> Result<(), Problem> {
  let path = m.record();
  let mut all: Vec<String> = std::fs::read_to_string(&path)
    .unwrap_or_default()
    .lines()
    .map(str::to_string)
    .collect();
  for line in lines {
    if !all.contains(line) {
      all.push(line.clone());
    }
  }
  let mut text = all.join("\n");
  text.push('\n');
  write_file(m, &path, &text)
}

pub fn run(options: Options) -> Res<Outcome> {
  let Some(m) = Machine::from_env() else {
    return Err(Fail::system(
      "HOME",
      "the home folder is not set",
      "set HOME, then run tym setup again",
    ));
  };
  if options.remove {
    return remove(&m, &options);
  }
  let plan = plan(&m);
  report::heading("Found");
  let list = |names: &[&str]| {
    if names.is_empty() {
      "none".to_string()
    } else {
      names.join(", ")
    }
  };
  report::line(&format!("  shells   {}", list(&plan.shells)));
  report::line(&format!("  editors  {}", list(&plan.editors)));
  if plan.steps.is_empty() {
    report::line(
      "\nNothing to set up: no bash, zsh or fish, and no known editor.",
    );
    return Ok(Outcome::Ok);
  }
  let statuses: Vec<Status> = plan.steps.iter().map(status).collect();
  report::heading("Changes");
  for (step, status) in plan.steps.iter().zip(&statuses) {
    anstream::println!("{}", describe(&m, step, *status));
  }
  let todo: Vec<&Step> = plan
    .steps
    .iter()
    .zip(&statuses)
    .filter(|(_, s)| matches!(s, Status::New | Status::Update))
    .map(|(step, _)| step)
    .collect();
  if todo.is_empty() {
    report::line("\nEverything is already set up.");
    return Ok(Outcome::Ok);
  }
  if options.dry_run {
    report::line(&format!(
      "\n{NOTE}Nothing changed: without --dry-run, tym setup applies {}.{NOTE:#}",
      report::plural(todo.len(), "change", "changes")
    ));
    return Ok(Outcome::Ok);
  }
  if !options.yes {
    if !std::io::stdin().is_terminal() {
      return Err(Fail::usage(
        "tym setup",
        "no terminal to confirm the changes",
        "run tym setup --yes to apply them, or --dry-run to only list them",
      ));
    }
    crate::outln!();
    let prompt =
      format!("Apply {}?", report::plural(todo.len(), "change", "changes"));
    let fix = "tym setup --yes applies the changes without asking";
    if choose::confirm_with(&prompt, true, fix)? != Some(true) {
      report::line("Nothing changed.");
      return Ok(Outcome::Ok);
    }
  }
  let mut done = Vec::new();
  let mut problems = Vec::new();
  for step in todo {
    match apply(&m, step) {
      Ok(Some(line)) => done.push(line),
      Ok(None) => {}
      Err(problem) => problems.push(problem),
    }
  }
  if let Err(problem) = record(&m, &done) {
    problems.push(problem);
  }
  crate::outln!();
  let copies = if done.iter().any(|d| d.starts_with("block\t")) {
    format!(
      "; a copy of every changed file of yours is in {}",
      m.shown(&m.backups())
    )
  } else {
    String::new()
  };
  report::line(&format!(
    "{ADDED}Set up{ADDED:#}: {}{copies}.",
    report::plural(done.len(), "change", "changes"),
  ));
  if !problems.is_empty() {
    report::problems(&problems);
    return Ok(Outcome::System);
  }
  report::next(
    "exec $SHELL",
    "a new shell loads the completion; editors load it when started again",
  );
  Ok(Outcome::Ok)
}

/// Takes away what `tym setup` installed, as written in its record.
fn remove(m: &Machine, options: &Options) -> Res<Outcome> {
  let path = m.record();
  let text = std::fs::read_to_string(&path).unwrap_or_default();
  let rows: Vec<Vec<&str>> = text
    .lines()
    .filter(|l| !l.trim().is_empty())
    .map(|l| l.split('\t').collect())
    .collect();
  if rows.is_empty() {
    report::line("Nothing to remove: tym setup has not installed anything.");
    return Ok(Outcome::Ok);
  }
  report::heading("To remove");
  for row in &rows {
    let target = match row.as_slice() {
      ["extension", program] => format!(
        "{} --uninstall-extension {EXTENSION}",
        Path::new(program)
          .file_name()
          .unwrap_or_default()
          .to_string_lossy()
      ),
      [_, file, ..] => m.shown(Path::new(file)),
      _ => continue,
    };
    let kind = row.first().copied().unwrap_or_default();
    report::line(&format!("  {COMMAND}{kind:<10}{COMMAND:#}{target}"));
  }
  if options.dry_run {
    report::line(&format!("\n{NOTE}Nothing changed: --dry-run.{NOTE:#}"));
    return Ok(Outcome::Ok);
  }
  if !options.yes {
    if !std::io::stdin().is_terminal() {
      return Err(Fail::usage(
        "tym setup --remove",
        "no terminal to confirm",
        "run tym setup --remove --yes",
      ));
    }
    crate::outln!();
    let fix = "tym setup --remove --yes removes without asking";
    if choose::confirm_with("Remove them?", true, fix)? != Some(true) {
      report::line("Nothing changed.");
      return Ok(Outcome::Ok);
    }
  }
  let mut problems = Vec::new();
  for row in &rows {
    let result = match row.as_slice() {
      ["file", file] => match std::fs::remove_file(file) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(written_failed(m, Path::new(file), e)),
      },
      ["block", file, comment] => {
        let file = Path::new(file);
        match std::fs::read_to_string(file) {
          Ok(t) => {
            let (rest, had) = without_block(&t, comment);
            if had {
              back_up(m, file).and_then(|()| write_file(m, file, &rest))
            } else {
              Ok(())
            }
          }
          Err(_) => Ok(()),
        }
      }
      ["extension", program] => Command::new(program)
        .args(["--uninstall-extension", EXTENSION])
        .output()
        .map(|_| ())
        .map_err(|e| {
          Problem::error(
            program.to_string(),
            format!("cannot start: {e}"),
            format!("uninstall {EXTENSION} from the editor manually"),
          )
        }),
      _ => Ok(()),
    };
    if let Err(problem) = result {
      problems.push(problem);
    }
  }
  if problems.is_empty() {
    let _ = std::fs::remove_file(&path);
    crate::outln!();
    report::line(&format!(
      "{HEADING}Removed{HEADING:#} what tym setup had installed."
    ));
    return Ok(Outcome::Ok);
  }
  report::problems(&problems);
  Ok(Outcome::System)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn a_block_is_added_once_and_replaced() {
    let first = with_block("export A=1\n", "#", "one");
    assert_eq!(
      first,
      "export A=1\n\n# >>> tymaat: tym setup --remove deletes this block \
       >>>\none\n# <<< tymaat <<<\n"
    );
    let second = with_block(&first, "#", "two");
    assert_eq!(second.matches(">>> tymaat").count(), 1, "{second}");
    assert!(second.contains("\ntwo\n"), "{second}");
    assert!(!second.contains("\none\n"), "{second}");
  }

  #[test]
  fn removing_the_block_gives_back_the_file() {
    let original = "export A=1\nalias b=c\n";
    let with = with_block(original, ";;", "(load \"x\" t)");
    let (back, had) = without_block(&with, ";;");
    assert!(had);
    assert_eq!(back, original);
  }

  #[test]
  fn a_block_in_an_empty_file_has_no_blank_line_before() {
    let text = with_block("", "#", "line");
    assert!(text.starts_with("# >>> tymaat"), "{text}");
    let (back, had) = without_block(&text, "#");
    assert!(had);
    assert_eq!(back, "");
  }

  #[test]
  fn the_helix_block_has_no_comments() {
    let body = helix_body();
    assert!(body.starts_with("[language-server.tymaat]"), "{body}");
  }
}

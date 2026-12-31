//! `tym setup`: shells and editors found in `PATH`, files written, blocks
//! in the files of the user, and `--remove`.

mod common;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use common::TYM;

struct Machine {
  dir: tempfile::TempDir,
}

impl Machine {
  /// A home and a `bin` folder with fake programs named `programs`, and
  /// `tym` already in `PATH`: otherwise setup would link `tym` next to the
  /// binary of the tests, shared by tests that run at the same time.
  fn new(programs: &[&str]) -> Self {
    let dir = tempfile::tempdir().unwrap();
    let machine = Self { dir };
    fs::create_dir_all(machine.home()).unwrap();
    fs::create_dir_all(machine.bin()).unwrap();
    machine.program("tym", "exit 0");
    for name in programs {
      machine.program(name, "exit 0");
    }
    machine
  }

  fn home(&self) -> PathBuf {
    self.dir.path().join("home")
  }

  fn bin(&self) -> PathBuf {
    self.dir.path().join("bin")
  }

  fn program(&self, name: &str, body: &str) {
    let path = self.bin().join(name);
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
  }

  fn file(&self, relative: &str) -> PathBuf {
    self.home().join(relative)
  }

  fn read(&self, relative: &str) -> String {
    fs::read_to_string(self.file(relative)).unwrap_or_default()
  }

  fn write(&self, relative: &str, text: &str) {
    let path = self.file(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
  }

  fn setup(&self, args: &[&str]) -> Output {
    Command::new(TYM)
      .arg("setup")
      .args(args)
      .current_dir(self.dir.path())
      .env_clear()
      .env("HOME", self.home())
      .env("PATH", self.bin())
      .env("NO_COLOR", "1")
      .env("COLUMNS", "100")
      .output()
      .unwrap()
  }
}

fn text(out: &Output) -> String {
  let all = common::text(out);
  common::check_widths(&all);
  all
}

fn exists(path: &Path) -> bool {
  path.exists()
}

#[test]
fn shells_and_editors_are_set_up_and_removed() {
  let m = Machine::new(&["bash", "zsh", "fish", "nvim", "vim", "hx", "emacs"]);
  m.write(".bashrc", "export A=1\n");
  let before = m.read(".bashrc");

  let all = text(&m.setup(&["--dry-run"]));
  assert!(all.contains("shells   bash, zsh, fish"), "{all}");
  assert!(all.contains("editors  Neovim, Vim, Helix, Emacs"), "{all}");
  assert!(all.contains("Nothing changed"), "{all}");
  assert!(!exists(&m.file(".zshrc")));

  let out = m.setup(&["--yes"]);
  let all = text(&out);
  assert_eq!(out.status.code(), Some(0), "{all}");
  let bashrc = m.read(".bashrc");
  assert!(bashrc.starts_with("export A=1\n\n# >>> tymaat"), "{bashrc}");
  assert!(
    bashrc.contains("eval \"$(tym completion bash)\""),
    "{bashrc}"
  );
  assert!(m.read(".zshrc").contains("tym completion zsh"));
  for name in ["tym", "tymaat"] {
    let fish = m.read(&format!(".config/fish/completions/{name}.fish"));
    assert!(fish.contains(&format!("{name} completion fish | source")));
  }
  assert!(
    m.read(".local/share/nvim/site/plugin/tymaat.lua")
      .contains("vim.lsp.enable(\"tymaat\")")
  );
  assert!(exists(&m.file(".vim/syntax/tymaat.vim")));
  assert!(
    m.read(".config/helix/languages.toml")
      .contains("[language-server.tymaat]")
  );
  assert!(
    m.read(".emacs.d/init.el")
      .contains("tymaat/tymaat-mode\" t)")
  );
  assert!(exists(&m.file(".emacs.d/tymaat/tymaat-mode.el")));

  let all = text(&m.setup(&["--yes"]));
  assert!(all.contains("Everything is already set up."), "{all}");
  assert_eq!(m.read(".bashrc").matches(">>> tymaat").count(), 1);

  let all = text(&m.setup(&["--remove", "--yes"]));
  assert!(all.contains("Removed"), "{all}");
  assert_eq!(m.read(".bashrc"), before);
  assert!(!m.read(".zshrc").contains("tymaat"));
  assert!(!exists(&m.file(".local/share/nvim/site/plugin/tymaat.lua")));
  assert!(!exists(&m.file(".config/fish/completions/tym.fish")));
  let all = text(&m.setup(&["--remove", "--yes"]));
  assert!(all.contains("Nothing to remove"), "{all}");
}

#[test]
fn bbedit_gets_the_language_module() {
  let m = Machine::new(&["bbedit"]);
  let module =
    "Library/Application Support/BBEdit/Language Modules/tymaat.plist";

  let out = m.setup(&["--yes"]);
  let all = text(&out);
  assert_eq!(out.status.code(), Some(0), "{all}");
  assert!(all.contains("editors  BBEdit"), "{all}");
  let plist = m.read(module);
  assert!(plist.contains("<string>.ty</string>"), "{plist}");
  assert!(plist.contains("exec tymaat lsp"), "{plist}");

  text(&m.setup(&["--remove", "--yes"]));
  assert!(!exists(&m.file(module)));
}

#[test]
fn a_file_that_cannot_be_changed_gets_the_lines_to_add_by_hand() {
  let m = Machine::new(&["bash"]);
  m.write(".bashrc", "export A=1\n");
  let path = m.file(".bashrc");
  fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
  let all = text(&m.setup(&["--yes"]));
  assert!(all.contains("manual"), "{all}");
  assert!(all.contains("~/.bashrc is read-only"), "{all}");
  assert!(all.contains("tym completion bash"), "{all}");
  assert_eq!(m.read(".bashrc"), "export A=1\n");
}

#[test]
fn the_extension_is_installed_with_the_program_of_the_editor() {
  let m = Machine::new(&[]);
  let log = m.dir.path().join("code.log");
  m.program("code", &format!("echo \"$@\" >> {}", log.display()));
  let all = text(&m.setup(&["--yes"]));
  assert!(all.contains("editors  VS Code"), "{all}");
  let calls = fs::read_to_string(&log).unwrap();
  assert!(
    calls.contains("--install-extension x71c9.tymaat --force"),
    "{calls}"
  );
}

#[test]
fn a_helix_already_configured_is_left_as_it_is() {
  let m = Machine::new(&["hx"]);
  let own = "[language-server.tymaat]\ncommand = \"/opt/tym\"\n";
  m.write(".config/helix/languages.toml", own);
  let all = text(&m.setup(&["--yes"]));
  assert!(
    all.contains("already has [language-server.tymaat]"),
    "{all}"
  );
  assert_eq!(m.read(".config/helix/languages.toml"), own);
}

#[test]
fn without_a_terminal_setup_asks_for_yes() {
  let m = Machine::new(&["nvim"]);
  let out = m.setup(&[]);
  let all = text(&out);
  assert_eq!(out.status.code(), Some(2), "{all}");
  assert!(all.contains("tym setup --yes"), "{all}");
  assert!(!exists(&m.file(".local/share/nvim/site/plugin/tymaat.lua")));
}

#[test]
fn with_nothing_found_there_is_nothing_to_set_up() {
  let m = Machine::new(&[]);
  let all = text(&m.setup(&["--yes"]));
  assert!(all.contains("Nothing to set up"), "{all}");
}

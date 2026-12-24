//! An image from the clipboard of the system, for Ctrl+V in the text box of
//! `tym propose`. The tools are those of the system, as Claude Code does:
//! `wl-paste` on Wayland, `xclip` on X11, `osascript` on macOS.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The types of image looked for, with the extension of the file saved.
const TYPES: [(&str, &str); 4] = [
  ("image/png", "png"),
  ("image/jpeg", "jpg"),
  ("image/gif", "gif"),
  ("image/webp", "webp"),
];
const TIMEOUT: Duration = Duration::from_secs(5);

/// What Ctrl+V found.
#[derive(Debug, PartialEq, Eq)]
pub enum Clip {
  /// The image, saved at `path`, of `bytes` bytes.
  Saved { path: PathBuf, bytes: u64 },
  /// The clipboard holds no image.
  Empty,
  /// No tool to read the clipboard: the message says which one to install.
  Missing(String),
}

/// Saves the image of the clipboard in `dir`, as `<stem>.<extension>`.
pub fn image(dir: &Path, stem: &str) -> Clip {
  if fs::create_dir_all(dir).is_err() {
    return Clip::Missing(format!("cannot write in {}", dir.display()));
  }
  if set("WAYLAND_DISPLAY") {
    return with_tool(dir, stem, "wl-paste", &["--list-types"], |t| {
      vec!["--no-newline".into(), "--type".into(), t.into()]
    })
    .unwrap_or_else(|| {
      Clip::Missing("no wl-paste: install wl-clipboard to paste images".into())
    });
  }
  if set("DISPLAY") {
    return with_tool(
      dir,
      stem,
      "xclip",
      &["-selection", "clipboard", "-t", "TARGETS", "-o"],
      |t| {
        ["-selection", "clipboard", "-t", t, "-o"]
          .iter()
          .map(|a| a.to_string())
          .collect()
      },
    )
    .unwrap_or_else(|| {
      Clip::Missing("no xclip: install xclip to paste images".into())
    });
  }
  if cfg!(target_os = "macos") {
    return mac(dir, stem);
  }
  Clip::Missing(
    "no clipboard tool for this system: give the image with --from-file".into(),
  )
}

/// Lists the types with `list`, then saves the first image type with the
/// arguments of `get`. `None` when the tool is not on the PATH.
fn with_tool(
  dir: &Path,
  stem: &str,
  tool: &str,
  list: &[&str],
  get: impl Fn(&str) -> Vec<String>,
) -> Option<Clip> {
  let listing = dir.join(format!("{stem}.types"));
  let found = run(tool, list, &listing)?;
  let types = fs::read_to_string(&listing).unwrap_or_default();
  let _ = fs::remove_file(&listing);
  if !found {
    return Some(Clip::Empty);
  }
  let Some((kind, extension)) = TYPES
    .iter()
    .find(|(kind, _)| types.lines().any(|l| l.trim() == *kind))
  else {
    return Some(Clip::Empty);
  };
  let path = dir.join(format!("{stem}.{extension}"));
  let args = get(kind);
  let args: Vec<&str> = args.iter().map(String::as_str).collect();
  if run(tool, &args, &path) != Some(true) {
    let _ = fs::remove_file(&path);
    return Some(Clip::Empty);
  }
  Some(saved(path))
}

fn mac(dir: &Path, stem: &str) -> Clip {
  let path = dir.join(format!("{stem}.png"));
  let target = path.display().to_string().replace('"', "\\\"");
  let script = [
    format!(
      "set f to open for access POSIX file \"{target}\" with write permission"
    ),
    "write (the clipboard as «class PNGf») to f".to_string(),
    "close access f".to_string(),
  ];
  let mut args = Vec::new();
  for line in &script {
    args.push("-e");
    args.push(line.as_str());
  }
  let sink = dir.join(format!("{stem}.out"));
  let ok = run("osascript", &args, &sink);
  let _ = fs::remove_file(&sink);
  match ok {
    None => Clip::Missing("no osascript on the PATH".into()),
    Some(true) => saved(path),
    Some(false) => {
      let _ = fs::remove_file(&path);
      Clip::Empty
    }
  }
}

fn saved(path: PathBuf) -> Clip {
  match fs::metadata(&path).map(|m| m.len()) {
    Ok(bytes) if bytes > 0 => Clip::Saved { path, bytes },
    _ => {
      let _ = fs::remove_file(&path);
      Clip::Empty
    }
  }
}

/// Runs `tool` with its output in `out`, for at most `TIMEOUT`. `None` when
/// the tool cannot start; otherwise whether it ended well.
fn run(tool: &str, args: &[&str], out: &Path) -> Option<bool> {
  let file = File::create(out).ok()?;
  let mut child = Command::new(tool)
    .args(args)
    .stdin(Stdio::null())
    .stdout(file)
    .stderr(Stdio::null())
    .spawn()
    .ok()?;
  let start = Instant::now();
  loop {
    match child.try_wait() {
      Ok(Some(status)) => return Some(status.success()),
      Ok(None) if start.elapsed() < TIMEOUT => {
        std::thread::sleep(Duration::from_millis(20))
      }
      _ => {
        let _ = child.kill();
        let _ = child.wait();
        return Some(false);
      }
    }
  }
}

/// Whether the variable is set and not empty.
fn set(name: &str) -> bool {
  std::env::var_os(name).is_some_and(|v| !v.is_empty())
}

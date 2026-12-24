//! `tym format`: rewrites the layout of the `.ty` files with the style of
//! `[format]` in `tymaat.ini`. Only whitespace changes, so no section needs
//! to be built again.

use std::fs;
use std::path::{Path, PathBuf};

use crate::config;
use crate::format;
use crate::gitops;
use crate::outcome::{Fail, Outcome, Res};
use crate::report::{self, CHANGED, NOTE};
use crate::spec;

/// Formats `files`, or every `.ty` file of the specification; with `check`
/// only lists the files that would change, and exits with 6 if any.
pub fn run(dir: &Path, files: &[PathBuf], check: bool) -> Res<Outcome> {
  let root = gitops::toplevel(dir)?;
  let mut warnings = Vec::new();
  let config = config::load(&root, &mut warnings)?;
  report::problems(&warnings);
  let mut targets = Vec::new();
  if files.is_empty() {
    let spec_dir = root.join(&config.spec_dir);
    if spec_dir.is_dir() {
      spec::collect(&spec_dir, &mut targets)?;
    }
    targets.sort();
  } else {
    for file in files {
      let path = if file.is_absolute() {
        file.clone()
      } else {
        dir.join(file)
      };
      if !path.is_file() {
        return Err(Fail::usage(
          file.display().to_string(),
          "no such file",
          "give the path of a .ty file, or no path to format the whole \
           specification",
        ));
      }
      targets.push(path);
    }
  }
  let mut changed = Vec::new();
  for path in &targets {
    let label = path
      .strip_prefix(&root)
      .unwrap_or(path)
      .to_string_lossy()
      .replace('\\', "/");
    let text = fs::read_to_string(path).map_err(|e| {
      Fail::system(&label, format!("cannot read the file: {e}"), "check it")
    })?;
    let formatted = format::format(&text, &config.format);
    if formatted == text {
      continue;
    }
    if !check {
      fs::write(path, &formatted).map_err(|e| {
        Fail::system(
          &label,
          format!("cannot write the file: {e}"),
          "check its permissions",
        )
      })?;
    }
    changed.push(label);
  }
  let style = format!(
    "width {}, wrap {}, blank lines {}",
    config.format.width,
    config.format.wrap.name(),
    config.format.blank_lines
  );
  let verb = if check { "to format" } else { "formatted" };
  for label in &changed {
    report::line(&format!("  {CHANGED}{verb}{CHANGED:#}  {label}"));
  }
  let unchanged = targets.len() - changed.len();
  report::line(&format!(
    "{} {verb}, {} already formatted {NOTE}({style}){NOTE:#}",
    report::plural(changed.len(), "file", "files"),
    unchanged
  ));
  if check && !changed.is_empty() {
    report::next("tym format", "to format them");
    return Ok(Outcome::ChecksFailed);
  }
  Ok(Outcome::Ok)
}

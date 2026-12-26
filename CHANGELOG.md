# Changelog

## Unreleased

- `tym setup`: finds bash, zsh, fish and the editors (Neovim, Vim, VS Code,
  VSCodium, Cursor, Windsurf, Helix, Emacs, the JetBrains IDEs) and installs
  the completion and the support of the `.ty` files after one confirmation;
  `--dry-run` and `--remove`.
- `tym completion <bash|zsh|fish>`: completion of commands, options and of
  the values of the project (names of `tym run`, builds, kept branches,
  `.ty` files).
- Two names: the binary `tymaat` and the link `tym`, installed by the
  packages and, after `cargo install`, by `tymaat setup`.
- Extension of VS Code ready for the marketplaces, plugin of the JetBrains
  IDEs, files for Vim and Emacs.
- Releases with the pipeline `ci-rust`: crates.io, Homebrew, AUR and NUR.

## 0.1.0 - 2026-12-24

First version, experimental.

- `.ty` specification in sections, with references `[[...]]`, author
  examples (`--- examples`) and commands of the project (`[run.<name>]`).
- `tym init`, `tym check`, `tym build` (branch in a worktree, contradiction
  check, scope `minimal` or `complete`, decisions as ADR), `tym show`,
  `tym merge`, `tym discard`, `tym rollback`.
- `tym test`: failures linked to their sections, and a check that the tests
  of the author examples depend on them.
- `tym run`, `tym format`, and `tym lsp`, a language server for the `.ty`
  files, with configurations for Neovim, Helix and VS Code.
- `tym propose`, experimental: at most 3 changes to the specification from a
  text, a log or a screenshot, reviewed one by one in the terminal.
- Agent: Claude Code (`claude -p`).

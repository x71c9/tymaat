# Changelog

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

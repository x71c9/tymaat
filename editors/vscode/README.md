# tymaat for VS Code

Support of the `.ty` files of [tymaat](https://github.com/x71c9/tymaat), from
its language server `tym lsp`:

- colors of titles, references, parts and examples, from the theme;
- go to definition of `[[path]]`, hover with the text of the section,
  references, outline of the sections;
- completion of the paths after `[[`;
- errors and warnings of `tym check`, on every change;
- formatting as `tym format`.

The extension starts `tym lsp`: tymaat must be installed. The binary is
looked for in `PATH`, in `~/.local/bin`, `~/.cargo/bin`, `~/.nix-profile/bin`,
`/opt/homebrew/bin` and `/usr/local/bin`; the setting `tymaat.path` sets it
explicitly.

The extension also works in Restricted Mode, in folders not trusted: there
the value of `tymaat.path` in the settings of the workspace is ignored, so
that a folder cannot choose the program to start.

`tym setup` installs this extension in VS Code, VSCodium, Cursor and
Windsurf when they are found.

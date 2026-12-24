# Editors

`tym lsp` is a language server for the `.ty` files: any editor that speaks
the Language Server Protocol uses it, with a few lines of configuration.

| Feature | How |
|---|---|
| Colors | semantic tokens of standard types, colored by the editor theme |
| Go to definition of `[[path]]` | the definition request of the editor |
| Text of a section on `[[path]]` | hover |
| Where a section is cited | references, or hover on its title |
| Paths after `[[` | completion |
| Errors and warnings of `tym check` | diagnostics, on every change, saved or not |
| Sections of a file | outline (document symbols) |
| Layout of the file, as `tym format` | formatting of the editor |

Token types, so that a theme can be changed per piece:

| Piece | Token type |
|---|---|
| title `[path]` | `function`, modifier `declaration` |
| reference `[[path]]` | `function` |
| `--- name`, `--- examples` and `---` | `keyword` |
| in an `--- examples` part, the text of a line up to `->` included | `event` |
| `*`, `-`, `+`, `1.`, `1)` at the start of a list item | `operator` |
| number in the text: `400`, `10000.01`, `1,5` | `number` |
| word in capitals: `CART_EMPTY`, `URL`, `GET` | `enumMember` |
| label: one word before `:` at the start of a line (`category: error`, `Errori:`); a sentence ending with `:` stays text | `property` |
| text between backticks: `` `?url=<code>` `` | `string` |

The types are chosen by meaning; the colors come from the theme of the
editor. The colors change nothing for tym: only titles, references and
`--- examples` have a meaning.

## Neovim 0.11 or later

```lua
dofile("/path/to/tymaat/editors/neovim/tymaat.lua")
```

Go to definition with `Ctrl-]`, or `Ctrl` and click with the mouse on;
hover with `K`; references with `grr`.

## VS Code

```sh
cd editors/vscode
npm install
npx @vscode/vsce package
code --install-extension tymaat-0.1.0.vsix
```

Go to definition with `Ctrl` and click, or `F12`. The binary must be in
`PATH`, or its path set in `tymaat.path`.

## Helix

Lines for `~/.config/helix/languages.toml` in `helix/languages.toml`.

## Other editors

Start `tym lsp` for the files with extension `.ty`, with `tymaat.ini` as the
marker of the root of the project.

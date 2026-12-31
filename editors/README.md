# Editors

`tym lsp` is a language server for the `.ty` files: any editor that speaks
the Language Server Protocol uses it. `tym setup` finds the editors on the
machine and installs the files of this folder for them; the sections below
describe what it does, for a manual installation.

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

Every integration looks for the binary as `tym` or `tymaat` in `PATH`, then
in `~/.local/bin`, `~/.cargo/bin` and the other usual folders: an editor
started from the desktop may not see the `PATH` of the shell.

## Neovim 0.11 or later

`neovim/tymaat.lua` goes to `~/.local/share/nvim/site/plugin/`, a folder
that Neovim loads at start; the Nix package installs it in
`share/nvim/site/plugin/`. It can also be loaded from `init.lua` with
`dofile("/path/to/tymaat.lua")`.

Go to definition with `Ctrl-]`, or `Ctrl` and click with the mouse on;
hover with `K`; references with `grr`.

## Vim

`vim/ftdetect`, `vim/syntax` and `vim/plugin` go to the same folders under
`~/.vim/`: the `.ty` files get their colors, and with
[vim-lsp](https://github.com/prabirshrestha/vim-lsp) the language server.

## VS Code, VSCodium, Cursor, Windsurf

The extension `x71c9.tymaat` is published on the Visual Studio Marketplace
and on Open VSX, and attached to each release as `tymaat-<version>.vsix`.
From the source:

```sh
cd editors/vscode
npm ci
npm run package
code --install-extension tymaat.vsix
```

Go to definition with `Ctrl` and click, or `F12`. The setting `tymaat.path`
sets the binary explicitly.

## JetBrains IDEs

The plugin `tymaat`, in `jetbrains/`, uses the LSP API of the platform:
IntelliJ IDEA, WebStorm, PhpStorm, PyCharm, RubyMine, CLion, GoLand, Rider,
RustRover and DataGrip, from 2025.2. It is published on the JetBrains
Marketplace and attached to each release as a zip; from the source, with
JDK 21 and Gradle 9: `gradle buildPlugin` in `jetbrains/`, then Settings,
Plugins, Install Plugin from Disk.

## Helix

The lines of `helix/languages.toml` go to `~/.config/helix/languages.toml`.

## Emacs 29 or later

`emacs/tymaat-mode.el` defines `tymaat-mode` for the `.ty` files, with
colors, and starts the language server with eglot:

```elisp
(load "/path/to/tymaat-mode")
```

## BBEdit 14 or later

`bbedit/tymaat.plist` is a codeless language module: it goes to
`~/Library/Application Support/BBEdit/Language Modules/`, or to the folder
Language Modules of the application support folder of BBEdit when that
folder is elsewhere, and BBEdit loads it at its next start. It gives:

- colors from the patterns of the module: comments `;` as comments, text
  between backticks as strings, titles `[path]` and references `[[path]]`
  with the color of predefined names, `--- name` lines as keywords; BBEdit
  16 also applies the semantic tokens of the language server, such as
  words in capitals and the start of the example lines;
- the titles `[path]` as entries of the function menu;
- the language server `tymaat lsp`, started through `/bin/sh` with the
  usual folders of the binary added to `PATH`: go to definition, hover,
  references, completion, diagnostics and formatting.

## Other editors

Start `tym lsp` for the files with extension `.ty`, with `tymaat.ini` as the
marker of the root of the project.

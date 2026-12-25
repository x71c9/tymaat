# tymaat.ini

`tymaat.ini` is the configuration of `tym`, in the root of the repository. Every key is optional; a missing key takes its default. Lines that start with `;` or `#` are comments.

`tym init` writes a short comment that links this page, then only the values chosen at init:

```ini
; tymaat.ini: the configuration of tym.
; Every key, with its default and what it does:
; <address of this page>

[code]
dir = code

[agent]
language = English

[build]
scope = minimal
```

An unknown key or section is a warning with the closest known name; a wrong value is an error.

## [test]

| Key | Default | Meaning |
|---|---|---|
| `command` | none | Runs every test and writes the JUnit report. The agent proposes it at the first build, and `tym` writes it here when the build is accepted; then it stays fixed, and the developer can change it at any time. It runs from the folder of the code. |
| `junit` | `.tym/results/junit.xml` | Where the test command writes the JUnit report, relative to the root of the repository, also when the command runs from the folder of the code. The command receives its absolute path in the environment variable `TYM_JUNIT`. Its folder is listed in `.gitignore`. |

## [spec]

| Key | Default | Meaning |
|---|---|---|
| `dir` | `spec` | Folder of the `.ty` files, read recursively. |

## [code]

| Key | Default | Meaning |
|---|---|---|
| `dir` | none: the root | Folder of the code, the tests and the files of the tools (manifests, lock files, configuration), written by the agent. The test command runs from there. A build that writes files outside it, the specification, `.tym/` and the decisions lists them under "To look at". `tym init` writes `code`. An absolute path or a path with `..` is an error. |

## [decisions]

| Key | Default | Meaning |
|---|---|---|
| `dir` | `adr` | Folder of the decisions (ADRs), written by the author and the agent. |

## [agent]

| Key | Default | Meaning |
|---|---|---|
| `name` | `claude` | The agent that builds; only `claude` for now. |
| `tools` | none | When set, for example `Read,Edit,Write,Glob,Grep,Bash(npm:*)`, the agent may use only these tools. Without this key the agent has the automatic permissions of Claude Code, which allow ordinary work and block risky actions. |
| `deny` | none | Tools refused on top of the git commands that `tym` runs itself, which are always refused; for example `Bash(curl:*),WebFetch`. A refused command appears in the build report under "To look at". |
| `language` | the language of the specification | Language of the decisions, of the choices shown during the build and of the summary of the agent; any language. `tym init` writes `English` unless another one is chosen. |
| `timeout` | `30` | Minutes before `tym build` stops the agent. |

## [build]

| Key | Default | Meaning |
|---|---|---|
| `scope` | `minimal` | `minimal`: the agent writes only what the specification asks; what it does not say (limits, validation, error handling) stays out and is listed under "To specify". `complete`: the agent also completes what the specification leaves to it, with prudent defaults recorded as decisions. `tym build --scope minimal` or `--scope complete` overrides it for one build. |

## [format]

| Key | Default | Meaning |
|---|---|---|
| `width` | `80` | Columns of a line of free text, for `tym format` and the editor; at least 20. |
| `wrap` | `split` | `split`: only longer lines are split. `reflow`: the lines of a paragraph are joined, then split. `off`: lines are never split or joined. |
| `blank-lines` | `1` | Most blank lines in a row, and the blank lines before a title. |
| `indent` | `2` | Spaces per open bracket `{`, `[` or `(` in parts such as `--- json`; `0` keeps the indentation. |

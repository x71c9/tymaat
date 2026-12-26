# tymaat for the JetBrains IDEs

Plugin that starts the language server `tym lsp` for the `.ty` files of
[tymaat](https://github.com/x71c9/tymaat): colors, go to definition of
`[[path]]`, hover, references, completion after `[[`, the errors of
`tym check` and formatting.

The LSP API of the platform is available in IntelliJ IDEA, WebStorm,
PhpStorm, PyCharm, RubyMine, CLion, GoLand, Rider, RustRover and DataGrip,
from 2025.2; not in Android Studio.

Build, with JDK 21 and Gradle:

```sh
gradle buildPlugin
```

The plugin is `build/distributions/tymaat-<version>.zip`; in the IDE:
Settings, Plugins, Install Plugin from Disk. Publication on the JetBrains
Marketplace: `PUBLISH_TOKEN=<token> gradle publishPlugin`.

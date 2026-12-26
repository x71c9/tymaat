// Plugin of the JetBrains IDEs for the .ty files of tymaat: it starts the
// language server `tym lsp`. Build: gradle buildPlugin; the zip is in
// build/distributions. Publish: PUBLISH_TOKEN=... gradle publishPlugin.

plugins {
  id("org.jetbrains.intellij.platform") version "2.20.1"
  kotlin("jvm") version "2.2.20"
}

group = "com.x71c9"
version = providers.gradleProperty("pluginVersion").getOrElse("0.1.0")

kotlin {
  jvmToolchain(21)
}

repositories {
  mavenCentral()
  intellijPlatform {
    defaultRepositories()
  }
}

dependencies {
  intellijPlatform {
    intellijIdea("2025.3")
  }
}

intellijPlatform {
  buildSearchableOptions = false
  pluginConfiguration {
    id = "com.x71c9.tymaat"
    name = "tymaat"
    version = project.version.toString()
    ideaVersion {
      sinceBuild = "252.25557"
    }
    vendor {
      name = "x71c9"
      url = "https://github.com/x71c9/tymaat"
    }
  }
  publishing {
    token = providers.environmentVariable("PUBLISH_TOKEN")
  }
}

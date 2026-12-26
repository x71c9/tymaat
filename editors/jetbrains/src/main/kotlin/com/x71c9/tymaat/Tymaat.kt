package com.x71c9.tymaat

import com.intellij.execution.configurations.GeneralCommandLine
import com.intellij.lang.Language
import com.intellij.openapi.fileTypes.LanguageFileType
import com.intellij.openapi.project.Project
import com.intellij.openapi.vfs.VirtualFile
import com.intellij.platform.lsp.api.LspServerSupportProvider
import com.intellij.platform.lsp.api.ProjectWideLspServerDescriptor
import java.io.File
import javax.swing.Icon

/** The language of the .ty files of a tymaat specification. */
object TymaatLanguage : Language("tymaat") {
  private fun readResolve(): Any = TymaatLanguage
}

/** The file type of the .ty files. */
object TymaatFileType : LanguageFileType(TymaatLanguage) {
  override fun getName(): String = "tymaat"

  override fun getDescription(): String = "Specification of tymaat"

  override fun getDefaultExtension(): String = "ty"

  override fun getIcon(): Icon? = null
}

/** Starts `tym lsp` when a .ty file is opened. */
internal class TymaatLspServerSupportProvider : LspServerSupportProvider {
  override fun fileOpened(
    project: Project,
    file: VirtualFile,
    serverStarter: LspServerSupportProvider.LspServerStarter,
  ) {
    if (file.extension == "ty") {
      serverStarter.ensureServerStarted(TymaatLspServerDescriptor(project))
    }
  }
}

private class TymaatLspServerDescriptor(project: Project) :
  ProjectWideLspServerDescriptor(project, "tymaat") {
  override fun isSupportedFile(file: VirtualFile): Boolean =
    file.extension == "ty"

  override fun createCommandLine(): GeneralCommandLine =
    GeneralCommandLine(program(), "lsp").withWorkDirectory(project.basePath)
}

/**
 * The binary: tym or tymaat in PATH, then the folders where installers put
 * it; an IDE started from the desktop may not see the PATH of the shell.
 */
private fun program(): String {
  val home = System.getProperty("user.home")
  val dirs =
    (System.getenv("PATH") ?: "").split(File.pathSeparator) +
      listOf(
        "$home/.local/bin",
        "$home/.cargo/bin",
        "$home/.nix-profile/bin",
        "/opt/homebrew/bin",
        "/usr/local/bin",
        "/run/current-system/sw/bin",
      )
  for (dir in dirs) {
    for (name in listOf("tym", "tymaat")) {
      val candidate = File(dir, name)
      if (candidate.canExecute()) {
        return candidate.path
      }
    }
  }
  return "tym"
}

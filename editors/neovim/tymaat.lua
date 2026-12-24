-- tym language server for Neovim 0.11 or later: colors of the .ty files,
-- go to definition of [[...]] (Ctrl-], or Ctrl-click with the mouse on),
-- hover (K), references (grr), outline, completion after [[, errors of
-- tym check. Load it from init.lua, for example with
-- dofile("/path/to/tymaat.lua").

vim.filetype.add({ extension = { ty = "tymaat" } })

-- Neovim started from a desktop entry may lack ~/.local/bin in its PATH.
local program = "tym"
if vim.fn.executable(program) == 0 then
  program = vim.fn.expand("~/.local/bin/tym")
end

vim.lsp.config("tymaat", {
  cmd = { program, "lsp" },
  filetypes = { "tymaat" },
  root_markers = { "tymaat.ini", ".git" },
})
vim.lsp.enable("tymaat")

-- tym language server for Neovim: colors of the .ty files, go to definition
-- of [[...]] (Ctrl-], or Ctrl-click with the mouse on), hover (K),
-- references (grr), outline, completion after [[, errors of tym check.
-- tym setup copies this file to the site/plugin folder of Neovim, which
-- loads it at start; it can also be loaded from init.lua with dofile().
-- The language server needs Neovim 0.11 or later.

if vim.g.loaded_tymaat then
  return
end
vim.g.loaded_tymaat = true

vim.filetype.add({ extension = { ty = "tymaat" } })
vim.api.nvim_create_autocmd("FileType", {
  pattern = "tymaat",
  callback = function()
    vim.bo.commentstring = "; %s"
  end,
})

if vim.fn.has("nvim-0.11") == 0 then
  return
end

-- Neovim started from a desktop entry may lack ~/.local/bin in its PATH.
local program = "tym"
for _, candidate in ipairs({ "tym", "tymaat", "~/.local/bin/tym", "~/.cargo/bin/tym" }) do
  local path = vim.fn.expand(candidate)
  if vim.fn.executable(path) == 1 then
    program = path
    break
  end
end

vim.lsp.config("tymaat", {
  cmd = { program, "lsp" },
  filetypes = { "tymaat" },
  root_markers = { "tymaat.ini", ".git" },
})
vim.lsp.enable("tymaat")

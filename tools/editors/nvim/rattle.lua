vim.filetype.add({ extension = { rt = "rattle", antt = "antt" } })

vim.api.nvim_create_autocmd("FileType", {
  group = vim.api.nvim_create_augroup("qedact_rattle", { clear = true }),
  pattern = { "rattle", "antt" },
  callback = function(ev)
    local rattle = ev.match == "rattle"
    vim.bo[ev.buf].commentstring = rattle and "// %s" or "-- %s"
    vim.bo[ev.buf].shiftwidth = rattle and 4 or 2
    vim.bo[ev.buf].expandtab = true
    pcall(vim.treesitter.start, ev.buf)
  end,
})

return {
  {
    "neovim/nvim-lspconfig",
    opts = {
      servers = {
        antt = {
          mason = false,
          cmd = { "antt", "lsp", "--stdio" },
          filetypes = { "antt" },
          root_dir = function(bufnr, on_dir)
            local root = vim.fs.root(bufnr, "antt-project.json")
            if root then
              on_dir(root)
            end
          end,
        },
      },
    },
  },
  {
    "nvim-mini/mini.icons",
    opts = {
      extension = {
        rt = { glyph = "󱘗", hl = "MiniIconsOrange" },
        antt = { glyph = "∀", hl = "MiniIconsPurple" },
      },
      filetype = {
        rattle = { glyph = "󱘗", hl = "MiniIconsOrange" },
        antt = { glyph = "∀", hl = "MiniIconsPurple" },
      },
    },
  },
}

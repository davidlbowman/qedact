-- Rattle (.rt) and AnTT (.antt) in LazyVim: highlighting, AnTT's language server, icons.
-- scripts/install-nvim.sh builds the parsers and links this file into lua/plugins/.
--
-- .rt files use tree-sitter-rattle (tree-sitter-rust plus contracts and ghost items), and the
-- AnTT inside a contract's braces is highlighted as AnTT. .antt files get AnTT's own grammar,
-- and `antt lsp` for diagnostics, hover, go-to-definition and formatting. The server reads the
-- nearest antt-project.json, so a Rattle crate's specs/ needs one to resolve its imports.

vim.filetype.add({ extension = { rt = "rattle", antt = "antt" } })

vim.api.nvim_create_autocmd("FileType", {
  group = vim.api.nvim_create_augroup("qedact_rattle", { clear = true }),
  pattern = { "rattle", "antt" },
  callback = function(ev)
    local rattle = ev.match == "rattle"
    vim.bo[ev.buf].commentstring = rattle and "// %s" or "-- %s"
    vim.bo[ev.buf].shiftwidth = rattle and 4 or 2
    vim.bo[ev.buf].expandtab = true
    -- LazyVim starts it too, when it sees the parser. This covers the case where it doesn't.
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
          -- Only where a project file says how to find the imports. A Rattle crate's proofs/ import
          -- what the compiler generates, so they get colors here and goals from the build.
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

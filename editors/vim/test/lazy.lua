-- lazy.nvim, with the plugin installed as README.md shows it (from a local
-- clone here: `dir = $LEASH_TEST_REPO`, instead of "Nooticr/leash").
local tmp = os.getenv("LEASH_TEST_DIR")
vim.opt.rtp:prepend(os.getenv("LEASH_TEST_LAZY"))
require("lazy").setup({
  {
    dir = os.getenv("LEASH_TEST_REPO"),
    name = "leash",
    config = function(plugin)
      vim.opt.rtp:append(plugin.dir .. "/editors/vim")
      require("leash").setup()
    end,
  },
}, {
  root = tmp .. "/lazy",
  lockfile = tmp .. "/lazy-lock.json",
  install = { missing = false },
  checker = { enabled = false },
  change_detection = { enabled = false },
  rocks = { enabled = false },
})

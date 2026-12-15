; Neovim (nvim-treesitter) indentation.
[
  (block)
  (field_declaration_list)
  (enum_variant_list)
  (match_block)
  (parameters)
  (arguments)
  (list)
] @indent.begin

[
  "}"
  "]"
  ")"
] @indent.branch @indent.end

(block_string) @indent.ignore

(comment) @indent.auto

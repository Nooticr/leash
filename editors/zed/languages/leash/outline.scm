; The outline panel and the symbol search: what a file declares.
(agent_declaration "agent" @context name: (_) @name) @item
(workflow_declaration "workflow" @context name: (_) @name) @item
(function_declaration "fn" @context name: (_) @name) @item
(type_declaration "type" @context name: (_) @name) @item
(enum_declaration "enum" @context name: (_) @name) @item
(trait_declaration "trait" @context name: (_) @name) @item
(impl_declaration "impl" @context trait: (_) @name) @item
(tool_declaration "tool" @context name: (_) @name) @item
(clause
  . (identifier) @context
  . (string) @name
  (#any-of? @context "test" "eval")) @item
(clause
  . (identifier) @context
  . (identifier) @name
  (#any-of? @context "tools" "api" "signal")) @item
(clause
  . (identifier) @context
  . (call_expression function: (identifier) @name)
  (#any-of? @context "rule" "eval")) @item

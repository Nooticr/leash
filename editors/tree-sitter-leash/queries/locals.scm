; Scopes
[
  (source_file)
  (block)
  (agent_declaration)
  (workflow_declaration)
  (function_declaration)
  (task_expression)
  (for_expression)
  (match_arm)
  (lambda)
] @local.scope

; Definitions
(let_statement pattern: (identifier) @local.definition.var)
(let_statement pattern: (tuple_pattern (identifier) @local.definition.var))
(parameter name: (identifier) @local.definition.parameter)
(lambda parameters: (identifier) @local.definition.parameter)
(lambda_parameters (identifier) @local.definition.parameter)
(arrow_binding name: (identifier) @local.definition.var)
(for_expression pattern: (identifier) @local.definition.var)
(for_expression pattern: (tuple_pattern (identifier) @local.definition.var))
(match_arm pattern: (identifier) @local.definition.var)
(variant_pattern (identifier) @local.definition.var)
(tuple_pattern (identifier) @local.definition.var)
(function_declaration name: (identifier) @local.definition.function)
(workflow_declaration name: (identifier) @local.definition.function)
(agent_declaration name: (identifier) @local.definition.function)

; References
(identifier) @local.reference

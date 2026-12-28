; Leash highlights.
;
; The LAST pattern that matches a node wins, as in the tree-sitter CLI,
; Neovim, Zed and Helix (25.07 and later): general patterns come first,
; particular ones after them. The capture names are those of the CLI and
; Neovim; scripts/editor-queries.py writes the copies with the names of
; Helix (queries/helix/) and of Zed (../zed/languages/leash/).

["," ":" "." "::"] @punctuation.delimiter

["(" ")" "[" "]" "{" "}"] @punctuation.bracket

; ---------------------------------------------------------------------------
; Names, unless a pattern below says more
(identifier) @variable

; ---------------------------------------------------------------------------
; Operators and punctuation
[
  "||" "&&" "==" "!=" "<" ">" "<=" ">=" "??" "+" "-" "*" "/" "%" "!"
  "=" "+=" "-=" "->" "=>" "|" "..." "?" "?."
] @operator

; ---------------------------------------------------------------------------
; Literals
(string) @string
(block_string) @string
(raw_string) @string
(escape_sequence) @string.escape
(interpolation) @embedded
(interpolation
  "{" @punctuation.special
  "}" @punctuation.special)
(address_form) @variable
(generic_type ["<" ">"] @punctuation.bracket)
(type_parameters ["<" ">"] @punctuation.bracket)
(integer) @number
(negative_integer) @number
(percentage) @number
(decimal) @number.float
(amount) @number.float
(duration) @number
(boolean) @boolean
(none) @constant.builtin
(self) @variable.builtin
(wildcard_pattern) @character.special

[
  "for"
  "in"
] @keyword.repeat

[
  "if"
  "else"
  "match"
] @keyword.conditional

(visibility) @keyword.modifier

"fn" @keyword

; ---------------------------------------------------------------------------
; Keywords of the grammar
[
  "agent"
  "workflow"
  "task"
  "tool"
  "type"
  "enum"
  "trait"
  "impl"
  "let"
] @keyword

; ---------------------------------------------------------------------------
; Words of the language that the grammar reads as names
(clause
  (identifier) @keyword.return
  (#any-of? @keyword.return "return" "yield"))
(clause
  (identifier) @keyword.conditional
  (#any-of? @keyword.conditional "else" "when" "otherwise" "unless"))
(clause
  (identifier) @keyword.repeat
  (#any-of? @keyword.repeat "for" "in" "repeat" "until" "untold" "parallel" "race" "or" "times" "every" "break" "continue"))
; `x = race { ... } or { ... }`, `x = repeat up to 3 until ... { ... }`: the
; word that begins the block stands alone after the `=`.
(assignment
  right: (identifier) @keyword.repeat
  (#any-of? @keyword.repeat "race" "repeat"))
(let_statement
  value: (identifier) @keyword.repeat
  (#any-of? @keyword.repeat "race" "repeat"))
(clause
  (identifier) @keyword.import
  (#any-of? @keyword.import "use" "import"))
(clause
  (identifier) @keyword.exception
  (#any-of? @keyword.exception "try" "fail" "fails" "retry" "abort" "escalate" "error"))
; `receipt = try { ... } on fail { ... }`
(assignment
  right: (identifier) @keyword.exception
  (#eq? @keyword.exception "try"))
; `fail "none left" as validation code "out_of_stock" title "Out of stock"`
(clause
  (identifier) @keyword
  .
  (string)
  (#any-of? @keyword "code" "title"))
; `backoff 2s plus 5s up to 1m`
(clause
  (identifier) @keyword
  .
  (_)
  .
  (identifier) @_plus
  (#eq? @keyword "backoff")
  (#eq? @_plus "plus")) @_backoff
; `stop news, size` and `and watch while news, size { ... }`: names anywhere
; else.
(clause
  .
  (identifier) @keyword.return
  .
  (identifier)
  (#eq? @keyword.return "stop"))
(clause
  (identifier) @keyword.repeat
  .
  (identifier)
  (#eq? @keyword.repeat "while"))
; `undo { ... }`, `undo` alone and `begin again(points: now)`: names anywhere else.
(clause
  .
  (identifier) @keyword.exception
  .
  (block)
  (#eq? @keyword.exception "undo"))
(clause
  .
  (identifier) @keyword.exception
  .
  (#eq? @keyword.exception "undo"))
(clause
  .
  (identifier) @keyword.return
  .
  (call_expression function: (identifier) @_again)
  (#eq? @_again "again")
  (#eq? @keyword.return "begin"))
; `fork before write with plan = "water"`, in a test.
(clause
  .
  (identifier) @keyword
  .
  (identifier) @_from
  (#any-of? @_from "before" "with")
  (#eq? @keyword "fork"))
; `run begun ship(...)` and `run above order`, in a test.
(clause
  .
  (identifier) @_run
  .
  (identifier) @keyword
  .
  (identifier)
  (#eq? @_run "run")
  (#any-of? @keyword "begun" "above"))
; `holds account(id)`, above the steps of a workflow.
(clause
  .
  (identifier) @keyword
  .
  (identifier)
  (#eq? @keyword "holds"))
; `begin at once`, `pass "bo" fresh as clerk`.
(clause
  (identifier) @keyword
  .
  (identifier) @_at
  .
  (identifier) @_once
  (#eq? @keyword "begin")
  (#eq? @_at "at")
  (#eq? @_once "once"))
(clause
  (identifier) @keyword
  .
  (identifier) @_as
  (#eq? @keyword "fresh")
  (#eq? @_as "as"))
; `lock account(id: Text) guards balances`, `signal pallet: Pallet kept 30d`.
(clause
  .
  (identifier) @_lock
  (identifier) @keyword
  (#any-of? @_lock "lock" "signal")
  (#any-of? @keyword "guards" "kept"))
; `one per user`, `shows State`, `show value`, `tell account(user) "..."`.
(clause
  .
  (identifier) @keyword
  .
  (identifier) @_per
  (#eq? @_per "per")
  (#eq? @keyword "one"))
(clause
  .
  (identifier) @keyword
  (#any-of? @keyword "show" "shows" "tell" "recall" "remember" "forget" "release" "pass" "restart" "away" "events" "send" "hear" "connect"))
(clause
  .
  (identifier) @keyword
  .
  (identifier) @_method
  (#eq? @keyword "route")
  (#any-of? @_method "get" "post" "put" "patch" "delete"))
(clause
  (identifier) @keyword
  (#any-of? @keyword
    "access" "acts" "add" "after" "against" "agent" "ahead" "allow" "always" "and" "anyway" "api" "approve"
    "approves" "as" "ask" "asked" "at" "auto" "autonomy" "await" "back" "backoff" "because" "before" "best"
    "budget" "by" "call" "called" "calls" "cancel" "cascade" "cases" "change" "changed" "check" "choices"
    "close" "context" "costs" "cron" "decide" "defer" "deny" "disclose" "edits" "egress" "emit" "emitted" "ensure"
    "eval" "event" "expect" "explore" "expose" "finalize" "follow" "forbid" "from" "gate" "gather"
    "given" "go" "goal" "handlers" "held" "history" "hold" "hour" "idempotent" "injection_scan" "input" "isolated" "jitter" "journals" "judge"
    "keep" "knowledge" "knows" "label" "later" "learns" "least" "lessons" "let" "limit" "listen" "live" "loaded"
    "local" "lock" "mask" "match" "may" "members" "memory" "metric" "migrate" "moderation" "most" "must" "never" "not"
    "note" "notes" "notified" "notify" "of" "on" "once" "only" "outside" "output" "owned" "per" "persona" "pick" "picks" "pii"
    "policy" "post" "price" "private" "program" "prompt" "propose" "provide" "public" "quarantined" "queue" "queued" "quiet" "quorum" "quota"
    "reads" "redact" "reject" "remembers" "replacing" "require" "retries" "returns" "reuse" "roles" "rubric" "rule" "rules" "run"
    "runs" "sample" "say" "schedule" "score" "secret" "session" "set" "shared" "shift" "should" "show" "sign" "signal"
    "since" "skill" "skills" "skip" "snapshot" "spawn" "spotlight" "start" "starter" "steps" "system" "takes" "target"
    "task" "teaches" "team" "tenant" "test" "then" "timeout" "to" "together" "tokens" "tool" "tool_call" "tools"
    "total" "trial" "trusted" "turns" "type" "unlimited" "unsure" "untrusted" "urgent" "verified" "wait" "wake" "watch" "webhook"
    "where" "with" "within" "without" "workflow" "workspace" "zone"
    "around" "proceed" "mark" "hand" "refuse" "helped" "seen" "suspend" "priority" "due" "assign" "stage" "stages" "next" "evidence" "comment" "taken" "attempts" "received"
    "web_search" "sandbox" "delegates" "makes" "package" "handoffs" "speakers" "led" "questions" "hands" "over" "says"))
(clause
  (identifier) @constant.builtin
  (#any-of? @constant.builtin
    "done" "failed" "blocked" "waiting" "cancelled" "refused" "stopped" "transient" "begun" "ok"))
(requirement
  ["require" "else"] @keyword)
(closing
  ["require" "else"] @keyword)
(closing word: (identifier) @keyword)
(type_declaration
  (identifier) @keyword
  (#eq? @keyword "from"))
(tool_declaration
  (identifier) @keyword
  (#any-of? @keyword
    "get" "post" "put" "patch" "delete" "method" "rpc" "operation" "resource" "prompt" "list" "once" "untrusted" "acts" "fails" "require" "else" "spotlight"
    "pii" "secret" "reads" "writes" "timeout"))
; `use: ["notion-fetch" as notion_fetch]`: a tool's name on its server, then
; the program's.
(list
  (identifier) @keyword
  (#eq? @keyword "as"))
(for_expression
  (identifier) @keyword.repeat
  (#any-of? @keyword.repeat "parallel" "first" "isolated" "as" "it" "comes" "until"))
(for_expression
  ["where" "limit"] @keyword.repeat)
(for_more
  ["and" "each" "signal" "where" "until" "once"] @keyword.repeat)
((identifier) @variable.builtin
  (#any-of? @variable.builtin "result" "today" "now" "case" "round" "previous" "failure" "source"))

(type_identifier) @type

; ---------------------------------------------------------------------------
; Types
((type_identifier) @type.builtin
  (#any-of? @type.builtin "Text" "Int" "Number" "Bool" "Money" "Duration" "Json" "List" "Map" "Url" "Audio" "Image" "Video" "Document" "Model3D" "File" "Approval" "Agent" "Secret" "Choice"))
(self_type) @type.builtin
; `ANTHROPIC_API_KEY`: the name of a variable of the machine
((type_identifier) @constant
  (#match? @constant "^[A-Z][A-Z0-9_][A-Z0-9_]*$"))
(variant_pattern name: (_) @constructor)

; ---------------------------------------------------------------------------
; Keys, fields, parameters
(field name: (field_name (_) @property))
(field_declaration name: (field_name (_) @property))
(field_declaration name: (string) @property)
(named_argument name: (field_name (_) @variable.parameter))
(field_pattern name: (identifier) @property)
(field_expression field: (field_identifier) @variable.member)
(field_expression field: (string) @variable.member)
(parameter name: (identifier) @variable.parameter)
(lambda parameters: (identifier) @variable.parameter)
(lambda_parameters (identifier) @variable.parameter)
(field_declaration mark: (identifier) @attribute)
(field_declaration mark: (call_expression function: (identifier) @attribute))
(parameter mark: (identifier) @attribute)
(named_argument mark: (identifier) @attribute)
(arrow_binding name: (identifier) @variable)
(let_statement pattern: (identifier) @variable)

; ---------------------------------------------------------------------------
; Calls
(call_expression
  function: (field_expression field: (field_identifier) @function.method.call))
(call_expression function: (identifier) @function.call)
(call_expression function: (scoped_identifier (identifier) @function.call .))

; `main(...) { ... }`, `rule brief(t: Text) = ...`, `eval desk(brain: Agent) { ... }`
(clause . (call_expression function: (identifier) @function) . (block))
(clause
  . (identifier) @keyword
  . (call_expression function: (identifier) @function)
  (#any-of? @keyword "rule" "eval" "rubric"))
; `failures patient { ... }`
(clause
  . (identifier) @keyword
  . (identifier) @function
  (#eq? @keyword "failures"))
; `oauth erp { ... }`, `tls bank { ... }`: a sign-in with a name, a certificate
(clause
  . (identifier) @keyword
  . (identifier) @module
  . (block)
  (#any-of? @keyword "oauth" "basic" "digest" "aws" "oci" "tls"))
; `tools web { ... }`, `api crm { ... }`, `signal signup_spike: Spike`
(clause
  (identifier) @keyword
  .
  (identifier) @module
  (#any-of? @keyword "tools" "api" "handlers" "queue" "lock" "hold"))
(clause
  (identifier) @keyword
  .
  (identifier) @constant
  (#any-of? @keyword "signal" "emit"))

; ---------------------------------------------------------------------------
; Declarations: the name they declare
(agent_declaration name: (_) @function)
(workflow_declaration name: (_) @function)
(function_declaration name: (_) @function)
(tool_declaration name: (_) @function)
(task_expression name: (_) @function)
(type_declaration name: (_) @type.definition)
(enum_declaration name: (_) @type.definition)
(trait_declaration name: (_) @type.definition)
(enum_variant name: (_) @constructor)

; ---------------------------------------------------------------------------
; Comments
((comment) @comment.documentation
  (#match? @comment.documentation "^///"))
((comment) @comment
  (#not-match? @comment "^///"))

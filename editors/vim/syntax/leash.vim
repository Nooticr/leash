" Vim syntax file
" Language:    Leash, the workflow language for agents
" Maintainer:  The Leash authors
" URL:         https://github.com/Nooticr/leash/tree/main/editors/vim
"
" Words in Leash are keywords by their place, not reserved: `check` is an
" action and may also name a task. The lists below follow the VS Code
" grammar (editors/vscode/syntaxes/leash.tmLanguage.json) so that both
" editors colour a program alike.

if exists('b:current_syntax')
  finish
endif

let s:cpo_save = &cpo
set cpo&vim

" Names may use any alphabet's letters (`rédacteur`), digits and `_`.
syn iskeyword @,48-57,_,192-255

syn case match

" Declarations: the word, then the name it declares.
syn keyword leashDeclare     workflow task fn rule tool test rubric lessons tenant eval nextgroup=leashFuncName skipwhite
" `failures patient { ... }`: a name elsewhere.
syn match   leashDeclare     "\<failures\>\ze\s\+\k\+\s*{" nextgroup=leashFuncName skipwhite
" `oauth erp { ... }`, `tls bank { ... }`: a sign-in with a name, a certificate.
syn match   leashStructure   "\<\%(oauth\|basic\|digest\|aws\|oci\|tls\)\>\ze\s\+\k\+\s*{" nextgroup=leashTypeName skipwhite
syn keyword leashStructure   agent tools api handlers skill workspace package lock nextgroup=leashTypeName skipwhite
syn keyword leashTypedef     type enum trait signal nextgroup=leashTypeName skipwhite
syn keyword leashTypedef     impl
syn keyword leashStructure   team policy
syn keyword leashLet         let nextgroup=leashBinding skipwhite
syn match   leashFuncName    contained "\k\+\%(::\k\+\)*"
syn match   leashTypeName    contained "\k\+"
syn match   leashBinding     contained "\k\+"
syn match   leashMain        "^\s*\zsmain\>"

syn keyword leashInclude     use import
syn keyword leashStorage     public private
syn keyword leashSelf        self Self

" Control: the steps of a workflow.
syn keyword leashConditional if else match then otherwise when
syn keyword leashRepeat      for in parallel race or repeat up to until untold break continue
syn keyword leashStatement   return yield await fail abort retry wait hold
" `receipt = try { ... } on fail { ... }`, `try within 10m { ... }`,
" `together { ... }`, `backoff 2s plus 5s`,
" `fail "none left" as validation code "out_of_stock" title "Out of stock"`:
" names elsewhere.
syn match   leashStatement   "\<\%(try\|together\)\>\ze\s*\%({\|within\>\)"
" `listen from now timeout 7d quiet 1h { on order -> o { ... } until signal closed }`
syn match   leashStatement   "\<listen\>\ze\s*\%({\|\%(from\s\+now\|timeout\|quiet\)\>\)"
syn match   leashKeyword     "\%(\<listen\>.*\)\@<=\<quiet\>"
" `text = stages from draft at most 6 { draft { ... go to review(text: t) } ... }`
syn match   leashStatement   "\<stages\>\ze\s*\%({\|\%(from\|at\s\+most\)\>\)"
syn match   leashStatement   "\<go\s\+to\>\ze\s\+\k"
" `around call, run when step.name != "clock.now" { ... proceed ... }`
syn match   leashStatement   "\<around\>\ze\s\+\k\+\s*\%({\|,\|\<when\>\)"
syn match   leashStatement   "^\s*\zsproceed\>\ze\s*\%($\|//\|\k\|}\)"
" `with metadata { desk: "refunds" } wait 2d`
syn match   leashStatement   "\<with\s\+metadata\>\ze\s*{"
" `connect calendar for user`, and `given calendar not connected` in a test.
syn match   leashStatement   "\<connect\>\ze\s\+\k\+\s\+for\>"
syn match   leashKeyword     "\%(\<not\s\+\)\@<=connected\>"
" `run begun ship(...)` and `run above order`, in a test.
syn match   leashKeyword     "\%(\<run\s\+\)\@<=\%(begun\|above\)\>\ze\s\+\k"
syn match   leashKeyword     "\%(\<backoff\s\+\d\+\w*\s\+\)\@<=plus\>"
syn match   leashKeyword     "\%(\<as\s\+\k\+\s\+\)\@<=code\>\ze\s*\""
syn match   leashKeyword     "\%(\<as\s.*\)\@<=\<title\>\ze\s*\""
" `parallel news { ... } and report after news { ... }`, `and each signal claim`.
syn match   leashRepeat      "\%(^\s*\|}\s*\)\@<=and\>\ze\s*\%({\|\k\+\s*{\|\%(\k\+\s\+\)\?\%(after\|while\|if\)\>\)"
" `stop news, size` and `and watch while news, size { ... }`: names elsewhere.
syn match   leashRepeat      "\<while\>\ze\s\+\k\+\%(\s*,\s*\k\+\)*\s*\%({\|if\>\)"
syn match   leashStatement   "\%(^\s*\|[{}]\s*\)\@<=stop\>\ze\s\+\k\+\%(\s*,\s*\k\+\)*\s*\%($\|}\|//\)"
syn match   leashRepeat      "\<and\s\+each\s\+signal\>"
" `hold desk(one of team) -> who { ... }`: names elsewhere.
syn match   leashStatement   "\%([(,]\s*\)\@<=one\s\+of\>"
" `undo { ... }`, `begin again(...)`, `skip }` and `refused skip`: names elsewhere.
syn match   leashStatement   "\<undo\>\ze\s*{"
syn match   leashStatement   "\%(^\s*\|[{}]\s*\|\s\s\)\@<=undo\ze\s*\%(}\|$\|\s\s\)"
syn match   leashStatement   "\<begin\s\+again\>\ze\s*("
syn match   leashStatement   "\<skip\>\ze\s*}"
syn match   leashStatement   "\%(\<refused\s\+\)\@<=skip\>"

" Modifiers.
syn keyword leashModifier    verified only shared held once idempotent retries untrusted acts reads require total local within most per metric target

" Actions and clauses.
" `route get "/x"`: a word like any other elsewhere.
syn match leashKeyword       /\<route\ze\s\+\(get\|post\|put\|patch\|delete\)\>/
syn keyword leashKeyword     run call start spawn ask expose ensure forbid disclose persona check judge learns reuse without teaches told must should by emit post notify escalate backoff replacing jitter fails schedule cron every webhook zone shift choices overlap late on before after gate approve approves limit log expect cancel given returns takes costs calls called as allow deny quorum starter queued asked edits who clock mask egress spotlight quarantined pii secret datamark delimit cascade trial sample best picks trusted snapshot unsure with quota goal prompt
" `one per user`, `shows State`, `show value`, `tell account(user) "..."`,
" `recall people(id) -> found`, `remember people(id) { ... }`, `forget people(id)`.
syn match   leashKeyword     "\<one\>\ze\s\+per\>"
" `lock account(id: Text) guards balances`, `signal pallet: Pallet kept 30d`,
" `on change shop.mugs as clerk`.
syn match   leashKeyword     "\<guards\>\ze\s\+\w"
syn match   leashKeyword     "^\s*\zsholds\>\ze\s\+\w"
syn match   leashKeyword     "\<begin\s\+at\s\+once\>"
" `events shop { url: BUS_URL  send order_placed as "..." }`.
syn match   leashKeyword     "^\s*\zsevents\>\ze\s\+\w\+\s*{"
syn match   leashKeyword     "^\s*\zssend\>\ze\s\+\w"
" `hear "parcels/#" as carrier { ... }` in it, at a message broker.
syn match   leashKeyword     "^\s*\zshear\>\ze\s\+\%(\"\|operation\>\)"
" `send order_placed o to operation "placeOrder" { ... }`.
syn match   leashKeyword     "\<operation\>\ze\s\+\""
" `handoffs: [billing] up to 4`, `task t hands over to billing then says "..."`.
syn match   leashKeyword     "\<\%(handoffs\|speakers\|questions\)\>\ze\s*:"
syn match   leashKeyword     "\<hands\s\+over\s\+to\>"
" `speakers: [critic, resident] up to 8 led by mayor timeout 2d`.
syn match   leashKeyword     "\<led\s\+by\>"
syn match   leashKeyword     "\<says\>\ze\s*\""
syn match   leashKeyword     "\<fresh\>\ze\s\+as\>"
syn match   leashKeyword     "\<kept\>\ze\s\+\d"
syn match   leashKeyword     "\%(\<on\s\+\)\@<=change\>\ze\s\+\w"
syn match   leashKeyword     "^\s*\zsfork\>\ze\s\+\%(before\|with\|failed\)\>"
syn match   leashKeyword     "^\s*\zs\%(shows\?\|tell\|recall\|remember\|forget\)\>\ze\s\+[^=[:space:]]"
" `release fine`, `pass fine to "ben" fresh`, `restart jobs j`, `away ana cover ben`.
syn match   leashKeyword     "^\s*\zs\%(release\|pass\|restart\|away\|back\)\>\ze\s\+[^=:([:space:]]"
syn match   leashKeyword     "\<\%(cover\|fresh\)\>\ze\s\+\%(\k\|\"\)"
syn match   leashKeyword     "\<anyway\>"
syn keyword leashKeyword     moderation injection_scan web_search sandbox delegates makes
" What an MCP server is asked for; elsewhere each is a name like any other.
syn match   leashKeyword     "\<\%(resource\|prompt\|list\)\>\ze\s*\""

" Constants.
syn keyword leashBoolean     true false
syn keyword leashConstant    none auto done failed waiting refused reject anthropic openai http remote off low medium high xhigh max speech_to_text text_to_speech text_to_image

" Built-in commands of the language.
syn keyword leashMacro       say
syn match   leashMacro       "\<huggingface\%(::download\)\?\>"

" `name::rest`: a path.
syn match   leashPath        "\<\k\+\ze::"
" `name(`: a call.
syn match   leashCall        "\<\k\+\ze("

" Types start with a capital; a name all in capitals is a setting from the
" environment (`ANTHROPIC_API_KEY`).
syn match   leashType        "\<\u\k*\>"
syn match   leashEnv         "\<\u[A-Z0-9_]\{2,}\>"

" Numbers (`6.02e23`), amounts (`2.50`) and durations (`30m`, `1h30m`).
syn match   leashNumber      "\<\d\+\>"
syn match   leashFloat       "\<\d\+\.\d\+\%([eE][+-]\?\d\+\)\?\>"
syn match   leashDuration    "\<\%(\d\+\a\+\)\+\>"
syn match   leashFloat       "\<\d\+[eE][+-]\?\d\+\>"

" Operators.
syn match   leashOperator    "->\|=>\|==\|!=\|>=\|<=\|&&\|||\|??\|?\.\|[+-]=\|[<>!+\-*/%=?|]"
syn match   leashOperator    "::"

" Strings, with `{value}` inside them read as code.
syn match   leashEscape      contained +\\\%([ntr"\\{}]\|u{\x\+}\)+
syn region  leashInterp      contained matchgroup=leashInterpDelim start="{" end="}" contains=@leashCode,leashInterpBrace
syn region  leashInterpBrace contained transparent start="{" end="}" contains=@leashCode,leashInterpBrace
syn region  leashString      start=+"+ skip=+\\\\\|\\"+ end=+"+ contains=leashEscape,leashInterp,@Spell
" Three quotes open a text of several lines.
syn region  leashBlockString start=+"""+ end=+"""+ contains=leashEscape,leashInterp,@Spell
" A raw text, r"..." or r"""...""": read as written, no escape, no value.
syn region  leashRawString   start=+\<r"+ end=+"+ oneline
syn region  leashRawString   start=+\<r"""+ end=+"""+

" Comments: `//`, and `///` for documentation. Defined after the
" operators, so that `//` is a comment and not two slashes.
syn keyword leashTodo        contained TODO FIXME XXX NOTE
syn match   leashComment     "//.*$"  contains=leashTodo,@Spell
syn match   leashDocComment  "///.*$" contains=leashTodo,@Spell

syn cluster leashCode contains=leashString,leashNumber,leashFloat,leashDuration,leashOperator,leashType,leashEnv,leashCall,leashPath,leashBoolean,leashConstant,leashKeyword,leashConditional,leashSelf

" A text of several lines may start far above: read from the top. Leash
" files are small.
syn sync fromstart

hi def link leashInterp       Identifier
hi def link leashTodo         Todo
hi def link leashComment      Comment
hi def link leashDocComment   SpecialComment
hi def link leashDeclare      Keyword
hi def link leashStructure    Structure
hi def link leashTypedef      Typedef
hi def link leashLet          Keyword
hi def link leashFuncName     Function
hi def link leashTypeName     Type
hi def link leashBinding      Identifier
hi def link leashMain         Function
hi def link leashInclude      Include
hi def link leashStorage      StorageClass
hi def link leashSelf         Special
hi def link leashConditional  Conditional
hi def link leashRepeat       Repeat
hi def link leashStatement    Statement
hi def link leashModifier     StorageClass
hi def link leashKeyword      Keyword
hi def link leashBoolean      Boolean
hi def link leashConstant     Constant
hi def link leashMacro        Macro
hi def link leashPath         Identifier
hi def link leashCall         Function
hi def link leashType         Type
hi def link leashEnv          Constant
hi def link leashNumber       Number
hi def link leashFloat        Float
hi def link leashDuration     Number
hi def link leashOperator     Operator
hi def link leashEscape       SpecialChar
hi def link leashInterpDelim  Delimiter
hi def link leashString       String
hi def link leashBlockString  String
hi def link leashRawString    String

let b:current_syntax = 'leash'

let &cpo = s:cpo_save
unlet s:cpo_save

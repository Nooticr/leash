# Changelog

## Unreleased

### Several workflows, several employees

- **Notes shared by several workflows:** `notes care { last_run: Text = ""
  ... }` at the top of a file, read by any workflow that begins a run as
  `care.last_run` and written with `note care.last_run = today`. A routine
  can be split into workflows on their own schedules that keep one past.
  Versions and conflicts, `note.written` lines, the rules for untrusted text,
  retention, `leash notes <program> care` and `/notes/care` are as for a
  workflow's own; a run reads the sets it uses as it begins, on its first
  line under `shared`. In a test, `given care.week = 3`, `expect care.week ==
  0`.
- **Urgent signals in a gathering workflow:** `on signal ... gather 2m at
  most 6 per hour urgent e when e.kind == "site.down"`. A signal the
  condition holds for is a batch of its own, begun at the first look, with no
  window and neither held back nor counted by `at most`; the batch and the
  run say `urgent`, and it is never in a routine batch.
- **A queue's owner:** `queue reviews: Review by id owned by reputation`.
  Only the workflows that agent works in take (`.ready`), close or begin on
  (`on ready`) its items; any workflow hands work over with `add` and
  `defer`. `leash carried`, `GET /carried` and `leash org` (text, JSON and
  Mermaid) show the owner, and each item says which workflow handled it last
  (`by`). `leash org` also lists the shared notes, who reads them, and each
  urgent path.
- **Where an item stands, without taking it:** `let s =
  reviews.status(r.id)` answers a `Carried`: `s.state` (`"none"`,
  `"ready"`, `"deferred"`, `"taken"`, `"done"`, `"blocked"`), `s.by`,
  `s.owner`, `s.reason`, `s.attempts`. Each look is a line `queue.looked`,
  read back when the run is played again.
- `examples/shared-work`: two employees, one owned queue, a routine in three
  workflows over one set of shared notes, and an urgent path.

### Commands

- **A file's path names its one workflow outside the program too:** `leash run
  . workflows::refund_desk`, `leash plan --workflow` and `POST /runs` take the
  short path a `run` step already took, for `workflows::refund_desk::refund_desk`.

### Tools

- **A tool's own name, under a name of the program:** `use: ["notion-fetch"
  as notion_fetch, create_branch as gitlab_create_branch]`. The program, its
  policy, its tests and the journal say the name after `as`; the server is
  sent its own in `tools/call`, and it is looked for in `tools/list` and in
  `tools.lock`. A contract takes it too: `tool "notion-fetch" as
  notion_fetch(...)`. A name in quotes without `as` is refused.
- **A short contract for a set:** `reads: [...]` and `untrusted: [...]`
  beside `use:`. A tool named in `reads:` only reads, every other tool of the
  set acts; a tool named in `untrusted:` answers untrusted text. With
  `reads:` written, the compiler no longer asks for a contract for each tool
  of the set in a program that marks something untrusted.

### Retries do nothing twice

- **`once` holds across the attempts of a task.** A call of a `once` tool
  that an earlier attempt made with the same arguments, and that was
  answered, is not sent again by a retry, a person's `retry` or an attempt
  played again after a crash: the agent is told it was done and given the
  answer (`once.found` in the journal). Before, it was sent again under the
  same key, and only a service that honours `Idempotency-Key` did it once.
  A `call` step cut by a crash after its answer came reads it back.
- **`once by <input>`: once across runs.** `tool refund(order: Text, cents:
  Int) -> Text once by order ...`: the call is made once for each order,
  whichever run asks. What was done is kept on the board (run, key, answer,
  state, version), claimed as the call goes (`once.claimed`), given back to
  the next run that asks (`once.found`), and sent again under its first key
  when it failed. `leash once <program> [tool]`, `leash once <program> clear
  <tool> [value]`, `GET /once[/{tool}]` and `DELETE /once/{tool}[/{value}]`
  show and clear it; `given refund("A-17") = "..."` sets it in a test.
- **`once:` in a short contract:** `once: [refund_order by order,
  send_reply]` beside `reads:` and `untrusted:`, for the tools of a set
  without a contract.
- **`leash check` warns of a retry that could act twice:** each task that
  can be tried again (its `on fail`, its agent's, a workflow's, the engine's
  own retries, a crash) and is offered a tool that acts and is not `once`,
  with the retry it comes from and the line to write. `retries idempotent
  only` in the policy makes it an error, and a tool nothing describes too.

## 2.1.0 (2026-12-15)

Leash in every editor: the analyzer, `leash lsp`, now runs in VS Code, Vim,
Neovim, Emacs, Helix and Zed, each tested in the real editor, and the
mistakes those tests found in the analyzer and the commands are fixed. See
[Setting up an editor](https://nooticr.github.io/leash/book/ch01-04-editors.html).

### Editors

- **VS Code and its relatives:** the extension *Leashlang*
  (`nooticr.leashlang`, on the Marketplace and Open VSX), with snippets,
  commands to check a program and run its tests, and a status bar item. It
  finds `leash` in `~/.leash/bin` or offers to install it.
- **Vim and Neovim:** the plugin `editors/vim` (colours, indentation as
  `leash fmt` lays it out, `:make`, `gq`, `:help leash`), and the analyzer in
  Neovim through `require("leash").setup()` or `vim.lsp.enable("leash")`; in
  Vim through ALE, vim-lsp or coc.nvim.
- **Emacs:** `leash-mode` (colours, indentation, Imenu, `compile`), and the
  analyzer through Eglot or lsp-mode.
- **Helix and Zed:** a tree-sitter grammar, `editors/tree-sitter-leash`, that
  reads every program of the repository and every listing of the book, and a
  Zed extension, `editors/zed`.
- **Quick fixes:** a remark that says `did you mean ...` comes with the fix.
- **Remarks where the mistake is written:** a mistake in an `ensure` is shown
  on that `ensure`, under the name at fault, not on the line that opens the
  task.

### Commands and the analyzer

- **`leash check` says every error, where it is written**: `path:line:column:
  message`, with the line under it and the place marked. On a program it
  refuses, every pass that can still be made is made (not only the first
  that objects), and the passes an error kept from being made are named.
  Every command that reads a program says a refusal so.
- **A single file is a program of its own**: `leash check file.leash` reads
  that file and what it imports, not the files beside it; given a file of a
  program, `leash check` checks the program it is part of. A folder with no
  `main.leash` is told that it is not a program.
- **`leash fmt -`** lays out its standard input on its standard output (for
  an editor's `formatprg`); `leash fmt` takes several paths.
- **The language server**: hover on a name an item binds (an input, a
  `let`, a task's result) says its type and what gives it; a rename is made
  in a program with errors where no file it writes in has one; the
  formatting edit ends at the last character of the file; a type the
  language declares itself is no longer said to be unused.
- **Vim, Neovim and Emacs**: the program's folder is the nearest with a
  `main.leash` or a `workspace.leash`; `:make` and `compile` read the
  column; Vim's `formatprg` is `leash fmt -`, and the buffer is formatted
  through standard input.

## 2.0.0 (2026-12-15)

Leash 2.0.0 makes the language stricter in places where it used to accept a
program that could not mean what it said. Most programs written for 1.0.0
still compile; the ones that do not get a message that says what to change.
See [Breaking changes](#breaking-changes) below.

### Breaking changes

- **Reserved words cannot name anything.** `true false none self Self if else
  match for in let fn return yield not and` are refused as names. Step words
  (`task run ask say` …) cannot name a value, but can still name a workflow or
  an agent.
- **A program's method cannot take the name of a built-in method** (`len`,
  `map`, `filter`, `to_*`, `is_*` …). In 1.0.0 the program's own method came
  first.
- **`.first`, `.last` and `Text.int` are optional** (`T?`, `Int?`): write
  `.first ?? x`, or `.at(1)` when the list cannot be empty.
- **An `Approval` cannot be a condition.** A rejection still fails the `ask`
  and goes to `on fail`; for a real choice, ask for one of a few words.
- **Refused at compile time:** `+` between a text and a non-text, lists that
  mix types, unknown fields on a record written without a type, `.sort` on
  anything but numbers and texts (use `.sort_by(x => …)`).
- **`labelled` needs the whole label followed by `:` or `=`.**
- **`.or` stands in for `""` and `[]` as well as none**, the same rule as
  `.exists`.
- **`leash audit` exit codes:** 0 when the run is done, 1 when the journal is
  broken (with or without `--verify`), unchained under `--verify`, or ended
  with steps left, and 2 when the run is still waiting.
- **`leash versions plan --check`** exits 1 when a `never` policy leaves runs
  on an earlier version.
- **`leash tenants show`** prints text; pass `--format json` for JSON.

### Organizations and deployment

- **Workspaces:** several programs, each an employee, in one organization,
  with contracts between them checked by the compiler, and `leash org`.
- **NATS JetStream** as the transport between members on several machines,
  with TLS, NKey and JWT credentials, and no clear-text secrets.
- **Tenants:** one program serving many client businesses, with every piece
  of data kept apart per tenant, a typed tenant record, quotas and a fair
  queue.
- **Waiting runs move to a new version by themselves** when the compiler
  proves it safe (`migrate: auto | ask | never`); `leash versions plan` shows
  what a deploy would do.
- **`leash deploy`:** Docker Compose and Kubernetes from a `deploy.toml`;
  `/health` and `/ready` on the server.

### Agents, judges and learning

- **Rules the owner can adjust:** `auto`, `notify`, `ask`, `never` per call,
  changed live with `leash rules`, `leash answer --always` or the server's
  `/rules`, within limits the program sets.
- **Policies for one agent,** limits over time windows and keys, separation
  of duties.
- **House rules on the agent,** model settings, limit tokens and moderation
  screens.
- **Skills:** folders of instructions an agent loads when it needs them.
- **Memory, knowledge and sessions:** read before the model, written after
  the checks; `leash memory` and `leash knowledge`.
- **Judges:** `ensure judge by <agent>`, quorums of judges, rubrics, best of
  N, cascading judges, sampled judging and judges that see pictures.
- **Learning from refusals:** lessons, `leash learn` (proposals checked in a
  folder of their own) and `leash judges`.
- **`leash steps`:** per task, whether a small model holds it.

### Safety and audit

- Journals chained so an edit shows; policies put to past runs; live scoring.
- Data in flight: egress rules and hardening against prompt injection.

### Modules

- One declaration per file can be reached by the file's path alone:
  `run tasks::classify(...)`.

### Commands

- `leash clean` removes downloaded models and built servers.
- A progress bar while a model downloads.
- `leash check` and `leash test` with no argument take the current folder.
- `leash knowledge` takes its arguments in either order.
- A run without `--as` takes the first role written in the program.

### Fixes

- Two runs begun in the same second each get their own journal.
- Two tenants could get the same run id when their runs began in the same
  millisecond, and one could then read the other's run.
- `leash learn` works with a relative path.
- `leash help` lists every command.
- `leash explain`, `leash status`, `leash history` and `leash eval` give more
  accurate and complete information.
- Re-emitting a signal with the same `--id` begins nothing.
- `leash answer` on a missing journal says so.
- Tests answer questions asked side by side in the order of the plan.
- `x.len` and `x.len()` are both accepted for every built-in that takes
  nothing; `-5.abs` is 5; `\t` is accepted; clearer error messages.
- The installer adds Leash to `PATH` by default.

### Documentation

- A new book in the style of the Rust book, a standard library reference and
  appendices, at https://nooticr.github.io/leash/. Every listing in it is
  checked against the compiler.

## 1.0.0 (2026-12-14)

The first release.

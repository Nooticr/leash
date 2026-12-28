# CLI reference

`leash help` prints this. Exit codes: 0 done, 2 waiting for a human, 3 cancelled,
1 failed or refused. `leash --version` (or `-V`) prints the version.

```
leash: a workflow language for agents

  leash check  [program]                 what the compiler refuses
  leash analyze <program> [--json yes] [--deny warnings]
                                         every error at once, and what is legal but
                                         probably not meant: each with a code and a place
  leash lsp                              a language server on stdin and stdout, for an editor
  leash dap                              a step debugger on stdin and stdout (Debug Adapter Protocol), for an editor
  leash repl   [program]                 Leash a line at a time: an expression is printed with its
                                         type, `let` names a value, `fn`, `type` and `enum` are kept;
                                         the program's own declarations are there. Nothing reaches a
                                         model, a tool or a person. `:help` inside lists the commands
  leash test   [program] [--holes fail|off|ask]  play the program's `test` blocks, and say which wrong results its checks would let through (`ask`: put to its judges, for real)
               [--filter TEXT[,TEXT]]  only the tests whose name holds one of these (repeatable)
               [--coverage yes|json]   then what of the plan they played: for each workflow, the
                                       steps no test reached and the branches none took (`if`,
                                       `else`, `match` arm, loop, `break`, `on fail`, `on error`,
                                       an ask answered no), each at its file:line, and a total;
                                       `json`: that report alone on the standard output
               [--coverage-out FILE]   the JSON report, written there
               [--coverage-min N]      exit 1 when the total is under N percent (0-100)
               [--snapshots check|accept]  `expect snapshot`: compare with the files of the
                                       program's snapshots/ (a new or changed one fails and
                                       is written beside as .snap.new); `accept`: write them
                                       for each test that passes, and remove the unused ones
  leash test   [program] --crash [--filter TEXT[,TEXT]]
                                         play each test again and again, its process killed at one
                                         line of its record after the other, just before the line
                                         and just after it, and its run taken up again: what the
                                         test expects must hold all the same. Says at which line
                                         it does not, and exits 1; and which tools that act are
                                         sent a second time, under the same key
  leash test   [program] --orders [--filter TEXT[,TEXT]]
                                         play each test again with what is side by side (the
                                         branches of a `parallel`, the items of a loop) in other
                                         orders: one switch from one to another at each line,
                                         then several. What the test expects must hold in all of
                                         them. Says at which lines it does not, and exits 1
  leash test   <program> --from RUN.jsonl [--name "..."] [--into FILE]
                                         write the run of this journal as a test of the program:
                                         what each agent, tool, judge and person answered, in their
                                         order, and what came of it. Played before it is printed;
                                         `--into`: added at the end of that file of the program
  leash eval   <program> [--eval NAME] [--times N] [--case ID] [--parallel N] [--model MODEL] [--against A,B,C] [--out REPORT.json|.csv]
                                         play the program's `eval` blocks on the real models: each case,
                                         as many times as asked, scored; how often each score held, what
                                         it cost, how long it took. Exits 1 when a score is under its
                                         `at least`. `--model`: every agent on this model instead;
                                         `--against`: the agents an eval's `against` sets side by
                                         side, in place of the ones it names
  leash plan   <program> [--workflow NAME] [--format text|json]
                                         every step with the address it keeps for the whole run;
                                         json: each workflow as a tree of steps (kind, file, line,
                                         a task's agent and checks, an ask's role, branches)
  leash explain <program> [--test NAME] [--task NAME] [--unsaid yes]
                                         what the program leaves to the engine (who does a task, what
                                         its result is held to, what happens when it fails), then what
                                         each agent is sent, word for word, as the tests play it: its
                                         task as the engine words it, the shape it hands in, and what
                                         it is told after a refusal. `--unsaid yes`: the first part alone
  leash new    <dir> [--agent anthropic|local]  a program to start from; with --agent, one that asks a model
  leash new    --list                    the examples that are inside leash, each with a line on what it is
  leash new    <dir> --from <example>    that example, written into <dir> (an empty or new folder), to start from
  leash new    --workspace <dir>         an organization to start from: a workspace of two members
                                         that talk by a signal, with their tests
  leash org    <workspace> [--format text|mermaid|json] [--transport URL]
                                         how the whole organization works: its members, their agents
                                         and roles, the signals between them, schedules, questions to
                                         people and the rules the owner may adjust
  leash run    [program] [workflow] [name=value ...]
                [--as ROLE] [--who NAME] [--input JSON] [--context JSON]
                [--tenant ID]          the client business the run is for (the program's
                                       `tenant` profile is read once and journaled); its runs
                                       are kept in <runs>/tenants/ID, the default is none
                [--journal RUN.jsonl]  keep the run, to resume or answer it
                [--quiet yes]          print only what the program says
                [--stream yes|thinking] the models' answers as they come, on the error output
                [--view tree|lines]    the plan as a live tree (in a terminal, the
                                       default: the run is then kept under .leash/runs
                                       and its questions are answered right there), or
                                       one line an event
                [--unchecked fail]     end in failure (4) when the run took a text no check read
                [--background yes]     start it and return at once
                [--model MODEL]        every agent that asks a provider's model (anthropic,
                                       openai) on MODEL instead: a model of this machine
                                       (hub::text::qwen3_1_7b, or any hub::text(...) as an agent writes it),
                                       an OpenAI-compatible server (http://host:port/v1), or
                                       another name of the same provider
               With no program, the one in this directory; with no workflow,
               `main`; with no role, the first that may run it.
  leash answer <RUN.jsonl> <ask-id> <approve|reject|retry|provide|abort>
                --as ROLE [--who NAME] [--value JSON] [--reason TEXT] [--edits JSON]
                [--always [run]] [--when COND] [--then alike|case|any] [--program DIR]
                                         `--reason`: with `reject`, why: on record, and what an
                                         agent hears where the policy says `refused skip`
                                         `--edits`: a queued call approved with these inputs changed
                                         `approve --always`: yes, and from now on calls like it go
                                         alone (`reject --always`: never), as far as the rule lets;
                                         `--always run`: for the rest of this run only
                                         `--then`: the next piece of work, theirs and begun: another
                                         of the same question, the next of this run, or the first
  leash answer <RUN.jsonl> <ask-id> <claim|begin|pass NAME|release|note WORDS|draft JSON
                |share NAME|suspend|resume> --as ROLE --who NAME [--fresh yes]
                                         what a person does with a question besides answering it:
                                         `claim`: nobody else answers it then; `begin`: they are at
                                         it; `pass`: to somebody; `draft`: half an answer, kept
                                         with it; `share`: with somebody who helps; `suspend`: its
                                         time stands still, where it says `suspend up to`;
                                         `--fresh`: passed on, given back or begun with no draft
  leash cancel <program> <RUN.jsonl> --as ROLE [--reason TEXT] [--spawned yes]
  leash cancel <program> --workflow NAME --as ROLE [--reason TEXT] [--runs DIR] [--spawned yes]
                                         stop a run, or every run of a workflow that has not
                                         ended: nothing more is done in it, and each workflow
                                         under way plays its `on cancel`
  leash pause  <program> [RUN.jsonl] --as ROLE [--reason TEXT] [--workflow NAME] [--runs DIR]
                                         a run, every run of a workflow, or every run of the program
                                         does nothing new until it is resumed: what is under way is
                                         let to finish, and runs that begin wait at their first step.
                                         With no --as: say what is paused
  leash resume <program> [RUN.jsonl] --as ROLE [--workflow NAME] [--runs DIR]
                                         let it go on, each run from where it stopped
  leash tell   <program> <RUN.jsonl> TEXT --as ROLE [--step NAME] [--by PERSON]
                                         say something to the agents at work in a run, or to
                                         the one of a task: read before its next turn, and
                                         kept in the journal
  leash runs   [DIR] [--state STATE] [--workflow NAME] [--tag TAG] [--since 7d] [--last 50] [--json yes]
                                         the runs of a folder (runs/), the last written to first:
                                         where each stands, what it waits for or why it ended,
                                         and what it cost
  leash status <RUN.jsonl> [program] [--watch yes] [--view tree|lines] [--format text|json] [--values yes]
                                         the run; in a terminal, as the tree `leash run`
                                         draws (its program named, or this directory's);
                                         --watch: kept up to date until the run ends;
                                         json: every step's state, attempts, model, tokens,
                                         checks and output, and with its program, the whole
                                         plan as the run played it (`graph`); --values yes
                                         with it: what the run was given, and what each step
                                         gave, whole
  leash audit  <program> <RUN.jsonl> [--verify] [--pubkey HEX] [--format json]
                                         was the whole plan played? And is the journal as the run wrote
                                         it: each line carries the hash of the line before it, and a
                                         signature where the policy says `sign journals with KEY`.
                                         Exit 0: all played, the chain holds; 2: the run has not
                                         ended; 1: a step missing or out of the plan, or the chain
                                         broken at the line it names. --verify: also 1 for a journal
                                         not chained (from before chaining), or a signature that
                                         does not hold or cannot be checked
  leash policy check <program> --against RUNS-DIR|RUN.jsonl[,...] [--format json] [--settings code]
                                         what the program's policy (approve, gate, limits, rules) would
                                         have done to the calls of real past runs, read from their
                                         journals: nothing is played, no model or tool is called. Says
                                         which calls would now be refused, asked about, notified or let
                                         through, against what happened. Exits 1 if any would change
  leash score  <program> [--runs DIR] [--eval NAME]
                                         the program's `eval live` blocks: score the sample of finished
                                         runs under DIR that has not been scored yet, with the judge
                                         the eval names (the only model call; kept in a journal of its own)
  leash trial  <program> [name] [--runs DIR] [--since DATE] [--format json]
                                         a `trial` gives a share of the runs another agent: what each
                                         gave, and whether more than chance tells them apart
                                         (`leash run ... --trial name=agent`: this run, by hand)
  leash scores <program> [--runs DIR] [--format json]
                                         what the live scoring found: for each `eval live`, how many
                                         runs were scored and how often each criterion held. Exits 1
                                         when one is under its `at least`
  leash costs  <program> [--runs DIR] [--by workflow|step|agent|model|version|tenant|day]
               [--since DATE] [--until DATE] [--format text|json|csv]
                                         what runs spent, across every run in DIR: per group the runs,
                                         model turns, tokens, money (each currency apart) and tool
                                         calls, the most expensive first. DATE: 2026-03-01 (UTC) or a
                                         duration ago like 7d. Reads journals only; no model is called
  leash costs  <RUN.jsonl> [--turns yes] [--format text|json|csv]
                                         what one run spent, step by step, the dearest first: model
                                         turns, tokens read afresh, written to and read back from the
                                         provider's cache, tokens written, money. --turns: every turn
                                         in the order it was taken
  leash tune   <program> <task|agent> --limit '2.00 USD' | --plays N [--by AGENT]
               [--eval TITLE] [--tries 8] [--times N] [--parallel N] [--runs DIR] [--format json]
                                         other words for a task's `goal` or an agent's `system`, tried
                                         on half the cases of an eval: right answers as examples, and
                                         texts AGENT writes from what went wrong. The best
                                         is played beside today's on the other half; one that does
                                         better there is a proposal of `leash learn`
  leash learn  <program> [list | show ID | approve ID | reject ID | apply ID]
               [--runs DIR] [--since 30d] [--min 3] [--workflow NAME] [--all-versions yes]
               [--judge AGENT] [--json yes]
                                         what keeps being refused (journals are read, no model is
                                         called unless --judge words a criterion) and, for each
                                         group of reasons, one proposed change: a computed `ensure`,
                                         or a criterion for a rubric. Written to
                                         <runs>/learn/proposals.jsonl; nothing is applied until the
                                         owner runs `approve ID`, then `apply ID`, which edits the
                                         program and keeps the result as a new version
  leash judges <program> [--runs DIR] [--since 30d] [--workflow NAME] [--all-versions yes]
               [--max-false-yes 10] [--min 5] [--check yes] [--json yes]
                                         each judge, and each criterion of a rubric, against what
                                         the owner decided of the same results (`ask owner`
                                         approved, rejected or changed): agreement, false yes, false
                                         no. A judge above --max-false-yes is flagged; with
                                         --check yes the command then exits 1
  leash steps  <program> [--runs DIR] [--since 7d] [--workflow NAME] [--all-versions yes] [--json yes]
               [--holds-first-try 80] [--holds-escalation 10] [--hand-over-escalation 50]
               [--hand-over-first-try 30] [--min-runs 5]
                                         per task, across the finished runs under DIR (journals are
                                         only read, no model is called): runs, attempts (mean, p50,
                                         p90), first-try pass rate, the `ensure` that refused most,
                                         judge turns and refusals, `escalate to` rate and who
                                         produced the kept result, tokens, money and time per agent
                                         and role, and a verdict: `small model holds` (first try
                                         passes >= 80% and escalations <= 10%), `needs the judge`,
                                         or `hand to the big model` (escalations >= 50% or first try
                                         < 30%); `too few runs` under --min-runs. Only runs of this
                                         version of the program count unless --all-versions yes
  leash calls  <program> [--workflow NAME] [--runs DIR] [--since 7d] [--state STATE] [--json yes]
                                         every workflow an agent started as a tool, across the runs
                                         under DIR (journals are only read): run, when, task, agent,
                                         state (running, waiting on a person, done, failed), and
                                         what it gave. --workflow takes its path or its name
  leash adopt  <program> <RUN.jsonl> [--workflow NAME] [--as NAME]
                                         keeps a workflow an agent wrote in that run (`new_workflow`,
                                         or the one a `new_task` stood for) as workflows/NAME.leash,
                                         for a person to read and keep in the program; never writes
                                         over a file. --workflow picks one when the run made several
  leash shard  <tenant> <n>               the shard of n that serves the tenant (`serve --shard i/n`)
  leash mcp    <program> [--runs DIR] [--model MODEL]
                                         the workflows that say `mcp: yes` as tools of an assistant
                                         on this machine, which starts this command and speaks to
                                         it (Model Context Protocol, on its input and output); runs
                                         are kept in the program's folder, under runs/
  leash serve  <program> [--port 7700] [--host 127.0.0.1] [--runs DIR] [--stream yes] [--open yes]
               [--transport nats://host:4222] [--max-runs N] [--shard i/n] [--max-connections 1024]
               [--drain-timeout 25] [--log text|json] [--says yes] [--metrics token|open|off]
               [--keep-alive 5] [--keep-alive-requests 1000] [--rate-limit N/s [--rate-burst N]]
               [--tls-cert cert.pem --tls-key key.pem] [--model MODEL] [--view yes]
               [--trace http://collector:4318 [--trace-words yes] [--trace-events yes|pieces]
                [--service NAME]]
                                         --view yes: a page at /view to look at the runs and answer
                                         what they ask, off unless asked for; it calls the
                                         server's own routes, with LEASH_TOKEN if there is one;
                                         --model: every agent that asks a provider's model on
                                         MODEL, as `leash run --model` says, while it serves;
                                         --trace: what the runs do, sent to an OpenTelemetry collector
                                         while they do it; --trace-words yes: with what the models
                                         and the tools were given and said; --trace-events yes: each
                                         step's beginning and what happens in it too, as log records,
                                         with pieces: each piece of a model's answer as it is written;
                                         --tls-cert, --tls-key (or LEASH_TLS_CERT, LEASH_TLS_KEY):
                                         HTTPS, off unless both are given;
                                         --max-runs: runs played at once, shared by the tenants in a
                                         fair queue (a tenant with the least for its weight goes next)
                                         --shard i/n: this process serves the tenants of shard i of n
                                         (`leash shard <tenant> n` says which; the default tenant is
                                         shard 0's); a call for another's is 421
                                         --max-connections: one more is answered 503 + Retry-After;
                                         --keep-alive: seconds a connection waits idle for its next
                                         request (0: one request a connection), at most
                                         --keep-alive-requests on one; --rate-limit 50/s (or /min, /h):
                                         calls of the owner's routes for each token and role (or
                                         address), --rate-burst at once; one more is 429 + Retry-After;
                                         SIGTERM/SIGINT (Ctrl-C) drain: /ready 503, writes 503, what is under way
                                         has --drain-timeout seconds to end, then the process exits
                                         (a run still walking resumes from its journal at the next start);
                                         --says yes: what the runs `say`, in the log too, with the id
                                         of each; --log json: one JSON object a line, each request with its
                                         x-request-id; GET /metrics (Prometheus), behind LEASH_TOKEN
                                         unless --metrics open; LEASH_TOKEN_PREVIOUS is let in too
                                         a member of a workspace served alone, on a machine of its own:
                                         the signals it says are published from its journals to NATS
                                         JetStream and the ones it hears are taken from there, each
                                         once in effect (`LEASH_TRANSPORT` says the same);
                                         `tls://` for TLS, and LEASH_NATS_CA / _CERT / _KEY / _NKEY /
                                         _CREDS name the CA, client certificate, NKey seed, .creds file
  leash tenants <program> [list | show ID | check | token ID | tokens ID | revoke ID (--token TOKEN_ID | --all)] [--runs DIR] [--format json]
                                         the client businesses a program serves: their profiles
                                         (`tenant` in the program, `tenants/ID.json` beside it), runs
                                         by state, and quota used; `check` holds every profile file
                                         to the declaration. `--tenant ID` on status, audit, answer,
                                         cancel, scores, steps, judges, learn, memory, notes, carried,
                                         locks, emit, tick, rules, team and versions reads that tenant's folder
  leash history <RUN.jsonl>              the points of a run one can go back to
  leash trace  <RUN.jsonl> [--to http://collector:4318] [--out FILE] [--service NAME] [--trace-words yes]
               [--trace-events yes|pieces]
                                         the run as OpenTelemetry spans (OTLP/JSON): printed, written,
                                         or sent to a collector. `leash run --trace URL` sends it
                                         when the run ends, `leash serve --trace URL` as its runs go on
  leash fork   <program> <RUN.jsonl> --to NEW.jsonl [--failed | --before STEP | --at EVENT] [--set STEP=JSON ...] [--instead yes] [--as ROLE]
                                         a new run: this one as it stood after an event, or with a
                                         step's result changed; `leash run --journal NEW.jsonl` plays it on
  leash migrate <program> <RUN.jsonl> [--as ROLE] [--dry-run yes]
                                         carry a waiting run over to the program as it is now,
                                         if what it waits for is in it; --dry-run: only say
  leash versions <program> [--runs DIR]  the versions of the program that runs are on, and how many
  leash versions prune <program> [--runs DIR] [--dry-run yes] [--ended yes]
                                         remove the versions no run needs (--ended: those only
                                         runs that ended are on)
  leash versions plan <program> [--runs DIR] [--json yes] [--check yes]
                                         before deploying: which waiting runs would move to this
                                         version and why the others would not; --check yes: exit 1
                                         if any would be left on an earlier version
  leash versions migrate <program> [--runs DIR] [--dry-run yes] [--approve yes] [--run ID] [--as WHO]
                                         move the waiting runs the compiler proves safe, as the
                                         policy's `migrate waiting runs auto|ask|never` says;
                                         --approve yes: the owner approves all that can move
                                         (--run ID: that one), whatever the policy says
  leash doctor <program> [--transport URL]  the keys and addresses this machine must hold (and how
                                         the transport's TLS and credentials will go)
  leash models                           the models a program can name: hub::text::qwen_0_5b, ...
  leash models lock  <program>           write models.lock: each model of the hub as it is today (file, commit, sha256)
  leash models check <program>           has a locked model changed on the hub?
  leash clean  [--keep <program>] [--servers yes] [--dry-run yes]
                                         remove the downloaded models (all, or all but a program's), and the built model servers
  leash prune  <program> [--runs DIR] [--dry-run yes]
                                         carry out the policy's `keep journals` and `redact` on finished runs,
                                         and remove the versions no journal is on
  leash prepare <program> [--rebuild yes]  fetches its models and builds their servers now, not at the first run
  leash deploy <dir> --target compose|kubernetes [--file deploy.toml] [--out DIR] [--image REG/NAME:TAG]
               [--check yes] [--runs-snapshot DIR] [--apply yes]
                                         a Dockerfile, and a compose.yaml or Kubernetes manifests (a
                                         StatefulSet and Service per member, NATS, Ingress, probes), from
                                         the `deploy.toml` beside a workspace: names of secrets, never
                                         values. --check yes writes nothing: compiles, runs the tests,
                                         holds the file to the program, refuses clear-text NATS beyond
                                         this machine, and shows what would change in --out; with
                                         --runs-snapshot DIR (a copy of the runs, a folder for each
                                         member) it also runs `versions plan` against it. --apply yes
                                         runs `kubectl apply -k` / `docker compose up -d` if there
  leash docker <program> [--name NAME] [--port 7700] [--force yes]
                                         write a Dockerfile, a .dockerignore and a compose.yaml
                                         beside the program: its image, served in a container
  leash tools lock  <program>            write tools.lock: each MCP tool as its server describes it today
  leash fetch  [program] [--update yes] [--key HOST[:PORT]=VARIABLE ...]
                                         fetch the program's packages from git, and the documents it
                                         names by an https:// address (schemas, OpenAPI, .proto, texts),
                                         into .leash and write packages.lock (each package at its commit,
                                         each with a sha256); the only command that fetches them.
                                         --update yes: look each one up again. --key: the variable that
                                         holds the key of a host, sent to it alone
  leash tools add   <program> <package> --from npm|pypi|crates [--as NAME] [--version V]
                                         a packaged MCP server as a set of tools, its version pinned, every tool listed
  leash tools add   <program> <document> --from openapi [--as NAME] [--only WHAT,WHAT]
                                         a service as its OpenAPI document (a file or an address) describes it:
                                         an `api` with its tools and their types, in a file of the program.
                                         --only: a tag, a path (/pets), an operation's id, or `GET /pets`
  leash tools add   <program> <file>.proto [--as NAME] [--only WHAT,WHAT]
                                         the same for a service that speaks gRPC, from its `.proto`, a file in
                                         the program's folder
  leash tools check <program>            has a locked tool changed on its server?
                                         --for WHO, with either: a server that people sign in to
                                         themselves is asked as this person
  leash schedule <program>               when each scheduled workflow begins next
  leash team   <program> [--runs DIR]    the team's goal, figures, targets and runs
  leash emit   <program> <signal> --as ROLE [--value JSON] [--id ID] [--runs DIR] [--transport URL]
                                         say from outside that something happened: it begins what
                                         listens and wakes the runs waiting for it (given a workspace,
                                         in every member that listens; with --transport, published
                                         to the log for members on other machines)
  leash webhook <program> <path> --body FILE [--event NAME] [--to URL] [--id ID]
                                         what a `webhook` makes of a call: the line that hears it and
                                         the signal it says; with --to, the call signed as its
                                         service would sign it, and sent to a server
  leash tick   <program> [--runs DIR]    begin the runs of signals gathered over their window
                                         (`leash serve` does it by itself)
  leash notes  <program> [workflow] [set NAME JSON | clear [NAME]] [--runs DIR]
                                         what workflows keep between runs: show, edit, clear
  leash carried <program> [queue [state]] [--runs DIR] [--figures]
                                         work carried to later runs; `queue add JSON [replacing] [until DATE]`,
                                         `queue release|ready|drop ID`, `queue close ID done|blocked [why]`;
                                         on a queue that is `for` people also `queue take|begin|suspend|resume ID`,
                                         `queue pass|share ID NAME`, `queue note ID WORDS` and
                                         `queue draft ID JSON`, each with --as ROLE --who NAME (and
                                         `close` with --evidence JSON);
                                         `queue drop --where 'size > 10'`: each item that is so;
                                         `--figures`: time to take and close, reopened, overdue, approvals
  leash signals <program> [NAME | drop NAME [ID]] [--where CONDITION] [--runs DIR] [--json yes]
                                         the signals that are kept for runs under way that wait for
                                         one, or have not come to their wait;
                                         `drop`: taken back, so that none hears them
  leash worklist <program> [--as ROLE] [--who NAME] [--workflow NAME] [--run RUN.jsonl] [--queue NAME]
                [--step NAME] [--state offered|taken|suspended] [--where COND] [--limit N]
                [--sort pressing|priority|due|oldest|newest|FIELD|-FIELD] [--runs DIR] [--json yes]
                                         what waits for people: the open questions of every run, and
                                         the items of the queues people work, the most pressing first;
                                         `--where 'cents > 1000'`, `--sort -cents`: by what it is about
  leash next   <program> --as ROLE --who NAME [--workflow NAME] [--run RUN.jsonl] [--queue NAME]
                [--step NAME] [--where COND] [--sort ...] [--begin yes] [--runs DIR] [--json yes]
                                         the first of them that nobody has, theirs from now on
  leash away   <program> [NAME [--until DATE | --for 3d] [--cover NAME] [--fresh yes]] [--as ROLE --who NAME]
                [--runs DIR] [--json yes]
                                         somebody is away: what they have in hand goes to who stands in for
                                         them (`--cover`) or back to all it is for, and so does what is put
                                         to them; with no NAME, who is away now
  leash back   <program> NAME [--as ROLE --who NAME] [--runs DIR]
                                         they are there again
  leash locks  <program> [release NAME [KEY]] [--runs DIR] [--transport URL]
                                         the locks runs hold (`hold`) and wait for, since when; `release`
                                         lets go of one whose run died and will not be played again
  leash once   <program> [tool] [--runs DIR]
                                         what was done once by an input (`once by`), by which run, and
                                         what it answered; `clear TOOL [VALUE]`: the next run does it again
  leash reuse  <program> [task] [--runs DIR]
                                         the results tasks keep to be used again (`reuse: 30d`), from which
                                         run, until when; `clear [TASK]`: the next run asks the agent
  leash connect <program> <tools> --for WHO [--port 7700] [--runs DIR]
                                         signs a person in to a service on their own account
                                         (`account: per person`), in a browser of this machine
  leash accounts <program> [drop <tools> WHO] [--runs DIR]
                                         who is signed in to what, since when; `drop` forgets it
                                         and tells the service
  leash policy show <program>            what each agent may do with each tool: the program's policy and the
                                         `policy for` of each agent, auto / notify / ask / never
  leash memory <program> [list MEMORY | show MEMORY KEY | erase MEMORY KEY] [--runs DIR]
                                         what the program remembers of each subject: show it, or erase one
                                         (a tombstone, and the subject taken out of finished runs' journals)
  leash knowledge <program> lock | check | search SOURCE WORDS   (also: leash knowledge lock <program>)
                                         the files each knowledge source holds, pinned in knowledge.lock;
                                         and what a source finds for some words
  leash rules  <program> [--runs DIR | --board FILE]
                                         the rules the owner can adjust: the code, what is set now, what changed
                                         (the board in DIR, `runs` by default, or else the board.json here)
  leash rules  <program> set <rule> <level> [for <scope>] [when <cond>] --as ROLE [--reason TEXT]
  leash rules  <program> reset <rule> [for <scope>] --as ROLE [--reason TEXT]
                                         change one while the program runs, within the bounds in the code
  leash doc    [program] [--out DIR] [--format md|html] [--all yes] [--check]
                                         the program's documentation: a page for each module and an
                                         index, each declaration with its signature as written, its
                                         `///` lines, its file and line, and whether it is `public`
                                         (a package's `public` names only; --all yes: all of them).
                                         Written to <program>/.leash/doc unless --out says where.
                                         --check: write nothing; exit 1 listing each `public`
                                         declaration of the program that has no `///`
  leash fmt    <file-or-dir>... [--check yes]   one layout for every program; `leash fmt -`
                                         lays out standard input on standard output
  leash --version                        the version, and the commit and date it was built from

Keys and addresses kept in variables come from the environment, from a `.env`
beside the program (lines of NAME=value), or from --env-file FILE, which wins
over both.

<program> is a .leash file, or a directory holding a main.leash; `run`, `check` and `test`
with none take the one in this directory. `check`, `test`, `org`,
`serve` and `emit` also take a workspace: a directory holding a workspace.leash, whose
members are programs; `serve` runs them all in one process, each with its own folder of runs.
Exit code: 0 done, 2 waiting for a human, 3 cancelled, 1 failed or refused.
```

`serve <member> --transport nats://host:4222` runs one member alone, its signals going through NATS.

The NATS transport speaks TLS with `tls://host:4222`, and the server's certificate is always verified: `LEASH_NATS_CA` names a PEM file with the CA to trust (otherwise the machine's roots), `LEASH_NATS_CERT` and `LEASH_NATS_KEY` a client certificate for mutual TLS. Credentials: `user:pass@` or a token in the address, an NKey (`LEASH_NATS_NKEY`, a file with the seed) or a `.creds` file (`LEASH_NATS_CREDS`); a password or token is refused over a connection without TLS to a host other than this machine (`LEASH_NATS_ALLOW_CLEARTEXT_AUTH=yes` for a network you trust). The files are named, never the secrets, and `leash doctor <program>` says how it will go. See SPEC.md, "Across machines: NATS".

## The same, as a table

| Command | What it does |
|---|---|
| `leash new <name>` | a program to start from |
| `leash check [program]` | what the compiler refuses: every error, as `path:line:column: message` with the line under it (with no program, the one in this directory; given a file of a program, the program it is part of). On a program it accepts, it also warns of each task that can be tried again and is offered a tool that acts and is not `once` ([Done once](ch08-01-declaring.md#done-once-across-attempts-and-across-runs)), and of each `isolated as` loop whose name nothing reads |
| `leash reuse <program> [task]`, `leash reuse <program> clear [task]` | the results that tasks with `reuse:` keep for later runs: what, from which run, until when |
| `leash once <program> [tool]`, `leash once <program> clear <tool> [value]` | what tools done `once by` an input have done (the value, the run, the state, the version, the answer); `clear` forgets one value, or every value of the tool, and the next run that asks does it again. The server: `GET /once[/{tool}]`, `DELETE /once/{tool}[/{value}]` |
| `leash connect <program> <tools> --for WHO [--port 7700]` | signs a person in to a service [on their own account](ch08-06-accounts.md), in a browser of this machine; `http://localhost:7700/connected` is where the service sends them back |
| `leash accounts <program> [drop <tools> WHO]` | who is signed in to what, since when, allowed what; `drop` forgets it and tells the service. The server: `GET /accounts`, `POST` and `DELETE /accounts/{tools}` |
| `leash test [program] [--holes fail\|off\|ask]` | plays the tests written in Leash, then says which wrong results each task's checks would let through; `ask` puts them to the program's judges, for real |
| `leash test [program] [--filter TEXT] [--coverage yes\|json] [--coverage-out FILE] [--coverage-min N]` | `--filter`: only the tests whose name holds the text (repeated, or `a,b`: any of them), and how many were left out. `--coverage`: what of the plan the tests played, workflow by workflow: the steps never played and the branches never taken (an `if` never true or never false, a `match` arm, a loop never entered, a `break` or `continue` never hit, an `on fail`, `on error` or `on cancel` never played, an approval never answered no, a timeout), each at its file and line, and a total percentage ([Which tests, and what they played](ch14-01-tests.md#which-tests-and-what-they-played)). `json`: the report alone on stdout, the tests on stderr; `--coverage-out FILE` writes it to a file; `--coverage-min N` exits 1 under N percent |
| `leash test [program] --crash [--filter TEXT]` | plays each test, then again with its process killed at each line of its record, just before the line and just after it, and its run taken up again. What the test expects must hold all the same: each crash that breaks it is said with its line, and the command exits 1. Names the tools that act and were sent a second time, under the same key ([Killed at every line](ch14-01-tests.md#killed-at-every-line---crash)) |
| `leash test [program] --orders [--filter TEXT]` | plays each test, then again with what is side by side in other orders: one switch from one branch or item to another at each line of the record, then several. What the test expects must hold in all of them: the switches that break it are said with their lines, and the command exits 1 ([In every order](ch14-01-tests.md#in-every-order---orders)) |
| `leash test <program> --from RUN.jsonl [--name NAME] [--into FILE]` | writes the run of that journal as a `test`: what each agent, tool, judge and person answered, and what came of it. It is played before it is given, and one that does not pass is not kept (exit 1). `--into`: added at the end of that file of the program ([A run that happened, as a test](ch14-01-tests.md#a-run-that-happened-as-a-test)) |
| `leash test [program] [--snapshots check\|accept]` | `expect snapshot`: each snapshot compared with its file of `snapshots/`; a new or changed one fails the test (with a line-by-line diff) and is written beside as `.snap.new`; `accept` writes the snapshots of every test that passes otherwise and removes the files no test keeps; the last lines say how many were checked, new, changed ([Snapshots](ch14-01-tests.md#snapshots-expect-snapshot)) |
| `leash explain <program> [--test NAME] [--task NAME] [--unsaid yes]` | what the program leaves to the engine, then what each agent is sent, word for word, as the tests play it: the task as the engine words it, the shape it hands in, what it is told after a refusal |
| `leash plan <program> [--workflow NAME] [--format text\|json]` | the plan, its addresses and its fingerprint; `json`: `{"plan", "workflows": [...]}`, each workflow a tree of steps, each with `addr`, `name`, `kind`, `file`, `line`, what its kind holds (a task's `agent`, `ensure`, `ensures`, `tools`; an ask's `role` and `type`; a call's `tool`; an `if`'s `condition`) and its `children` ([The plan and a run as data](ch04-02-the-plan.md#the-plan-and-a-run-as-data)) |
| `leash run [program] [workflow] [name=value…]` | plays a workflow; `name=@file` gives the text of a file, and for a `Secret` `token=SHOP_KEY` names the variable that holds it; a text that could not be a name (`leash run . "Ana Lee"`) goes to the one input of `main`; `--journal` keeps the run so it can resume, `--background yes` returns at once, `--view tree\|lines` the live tree (the default in a terminal) or one line an event, `--stream yes` the models' answers as they come (`thinking`: their thinking too; one line an event then) |
| `leash worklist <program> --as <role> --who <name>`, `leash next …` | what waits for a person, the most pressing first; the first that nobody has, theirs from now on ([Work given to people](ch11-08-people.md#what-waits-for-me)) |
| `leash away <program> <name> [--cover <name>]`, `leash back <program> <name>` | somebody is not there: what they have goes on, with whoever stands in or anyone it is for ([Somebody is away](ch11-08-people.md#somebody-is-away)) |
| `leash answer <journal> <ask> <answer> --as <role> [--who <name>] [--reason <text>]` | a person's answer to a waiting question; `--who` names the person, for a policy that separates duties; `--reason` says why with a `reject` |
| `leash policy show <program>` | what each agent may do with each tool, and the lines of each `policy for` |
| `leash cancel <program> <journal> --as <role>` | tells a run to stop; `--reason`, and `--spawned yes` for the runs it began |
| `leash cancel <program> --workflow NAME --as <role>` | the same for every run of a workflow in `--runs` that has not ended |
| `leash pause <program> [journal] --as <role>` | a run, every run of a workflow (`--workflow NAME`) or of the program does nothing new until it is resumed; `--reason`, `--runs DIR`; with no `--as`, what is paused |
| `leash resume <program> [journal] --as <role>` | lets it go on, each run from where it was; `--workflow NAME`, `--runs DIR` |
| `leash tell <program> <journal> TEXT --as <role>` | says something to the agents at work in a run, read before their next turn and kept in the journal; `--step NAME` for one task, `--by PERSON` for who speaks |
| `leash runs [DIR]` | the runs of a folder (`runs/`), the last written to first; `--state`, `--workflow NAME`, `--tag TAG` (one of the [tags](ch15-03-versions.md#what-a-program-says-it-is) of the program or the workflow), `--since 7d`, `--last 50`, `--json yes` |
| `leash status <journal> [program] [--format text\|json] [--values yes]` | where a run stands, who is awaited, what it cost; `json`: the same as data, each step played with its `state`, `attempts`, `agent`, `model`, `turns`, tokens, `ms`, `ensures` with their verdicts, `output` (500 characters at most) and open `asks`; with the program, `graph`, the whole plan with each step's state (`done`, `running`, `waiting`, `failed`, `cancelled`, `skipped`, `not played`) |
| `leash audit <program> <journal> [--verify] [--pubkey HEX] [--format json]` | whether the whole plan was played, and how the journal's chain of hashes stands; exits 1 on the first line edited, removed or added, 2 for a run not ended; `--verify` also exits 1 on a journal not chained, or a signature that does not verify |
| `leash policy check <program> --against RUNS [--format json] [--settings code\|board]` | what the policy would have done to the calls of real past runs: refused, asked, notified or let through, against what happened; nothing is called |
| `leash trial <program> [name] [--runs DIR] [--since DATE] [--format json]` | what each agent of a `trial` gave on the runs that drew it, and whether more than chance tells them apart; `leash run ... --trial name=agent` and `leash eval ... --trial name=agent` play the one named |
| `leash score <program> [--runs DIR] [--eval NAME]` | scores the share of finished runs an `eval live` names, with its judge |
| `leash costs <program> [--runs DIR] [--by workflow\|step\|agent\|model\|version\|tenant\|day] [--since DATE] [--until DATE] [--format text\|json\|csv]` | what runs spent across every run in DIR: per group the runs, model turns, input, output and cache-read tokens, money (each currency apart) and tool calls, most money first, with a total (read-only; no model) |
| `leash costs <RUN.jsonl> [--turns yes] [--format text\|json\|csv]` | what one run spent, step by step, the dearest first: turns, tokens read afresh, written to and read back from the provider's cache, tokens written, money; `--turns`: every turn in order |
| `leash scores <program> [--runs DIR] [--format json]` | what the live scoring found; exits 1 when a score is under its `at least` |
| `leash tune <program> <task\|agent> --limit "2.00 USD"\|--plays N [--by AGENT] [--eval TITLE] [--tries 8] [--times N] [--parallel N] [--runs DIR] [--format json]` | other words for a task's `goal` or an agent's `system`, tried on half the cases of an eval and judged on the other half; one that does better is a proposal of `leash learn` |
| `leash learn <program> [list\|show ID\|approve ID\|reject ID\|apply ID] [--runs DIR] [--since 30d] [--min 3] [--judge AGENT]` | what keeps being refused and one proposed change for each group (a computed `ensure`, or a criterion); nothing applies until approved (§9); reads journals, no model unless `--judge` |
| `leash judges <program> [--runs DIR] [--since 30d] [--max-false-yes 10] [--min 5] [--check yes]` | each judge and criterion against what the owner decided: agreement, false yes, false no; flags a judge that passes what the owner rejects (§9); read-only |
| `leash steps <program> [--runs DIR] [--since 7d] [--workflow NAME] [--all-versions yes] [--json yes]` | per task across finished runs: attempts, first-try pass rate, refusing `ensure`s, judge refusals, escalations, tokens and money per agent, and whether the small model holds it; thresholds `--holds-first-try 80`, `--holds-escalation 10`, `--hand-over-escalation 50`, `--hand-over-first-try 30`, `--min-runs 5` (§9); read-only |
| `leash trace <journal> [--to URL] [--out FILE]` | the run as OpenTelemetry spans (OTLP/JSON, `gen_ai.*` attributes): printed, written, or sent to a collector; `leash run --trace URL` sends it when the run ends |
| `leash tenants <program> [list\|show ID\|check] [--runs DIR] [--format json]` | the client businesses a program serves: profile, runs by state, quota used; `check` holds each `tenants/ID.json` to the `tenant` declaration; `token ID` issues a tenant's own token for `leash serve` (shown once), `tokens ID` lists them, `revoke ID --token TOKEN_ID` takes one back and `revoke ID --all` every one. `--tenant ID` on `run`, `status`, `audit`, `emit`, `memory`, `steps`… reads that tenant's folder, `<runs>/tenants/ID` (§8) |
| `leash history <journal>` | the points a run can go back to: each step that ended, each question, each round |
| `leash fork <program> <journal> --to NEW --before STEP` | a new run of the run as it stood before that step (`--at N`: after event N), with an input or a step's result changed by `--set NAME=JSON`; played on, it asks only what comes after. `--failed`: a failed run goes on, with every step that ended kept and those that failed tried again. `--instead yes`: in the place of the old run, which [ends and puts right what it did after that point](ch15-01-runs.md#the-same-case-again---instead) |
| `leash serve <program-or-workspace> [--transport URL]` | the HTTP server, which also fires schedules (a workspace: every member, in one process, each with its own folder of runs); `--stream yes` sends the models' answers on the owner's feed as they come |
| `leash schedule <program>` | when each schedule fires next |
| `leash team <program>` | the team's goal and figures |
| `leash emit <program-or-workspace> <signal> --as <role> [--transport URL]` | a signal from outside (with a transport, published to the log for members on other machines) |
| `leash signals <program> [NAME \| drop NAME [ID]] [--where CONDITION] [--json yes]` | the signals kept for runs under way that wait for one, or have not come to their wait; `drop`: taken back, so that none hears them |
| `leash new --list` | the examples that are inside `leash`, each with a line on what it is |
| `leash new <dir> --from <example>` | that example, written into `<dir>` (new, or empty), then the next steps: `cd`, `leash check`, `leash test`, and `cp .env.example .env` when it has one; refused with `--agent` |
| `leash new --workspace <dir>` | an organization to start from: a workspace of two members that talk by a signal, with their tests |
| `leash org <workspace> [--format text\|mermaid\|json]` | how the whole organization works: members, agents and roles, the signals between them, schedules, questions to people, adjustable rules |
| `leash migrate <program> <journal> [--as ROLE] [--dry-run yes]` | carries a parked run over to the program as it is now, when what it waits for is in it and compatible (a run otherwise finishes on the version it began on, kept beside its journal) |
| `leash versions <program> [--runs DIR]` | the versions runs are on, how many runs each has; `leash versions prune` removes those no run needs |
| `leash versions plan <program> [--runs DIR] [--json yes] [--check yes]` | before deploying: how many waiting runs would move to this version and, for each that would not, the compiler's reason; `--check yes` exits `1` if any would stay on an earlier version (for CI); writes nothing |
| `leash versions migrate <program> [--runs DIR] [--dry-run yes] [--approve yes] [--run ID] [--as WHO]` | moves the waiting runs the compiler proves can go on in this version, as the policy's `migrate waiting runs auto\|ask\|never` says; `--approve yes` is the owner approving all that can move (`--run ID`: one), whatever the policy says; each move is a `run.migrated` line with its proof |
| `leash fmt <file-or-dir>...` | one layout for every program; `leash fmt -` reads standard input and writes the layout to standard output, for an editor |
| `leash doc [program] [--out DIR] [--format md\|html] [--all yes]` | the program's documentation: a page for each module and an index; each declaration (workflows, tasks, `fn`s, rules, types with their fields, enums with their variants, traits, signals, rubrics, agents with their provider and model, tool sets and api tools, schedules, roles) with its signature as written, its `///` lines, its file and line, whether it is `public`, and links to the types it names. Markdown by default, or a static site with one CSS file (`--format html`). Written to `<program>/.leash/doc` unless `--out` says where; a package's `public` names only, unless `--all yes` |
| `leash doc [program] --check` | writes nothing; exits 1 listing each `public` declaration of the program with no `///`, for CI |
| `leash analyze <program>` | every error at once, then what is legal but probably not meant; `--json yes` for a tool |
| `leash lsp` | the same, as a language server for an editor |
| `leash webhook <program> <path> --body FILE [--event NAME] [--id ID] [--to URL]` | what a `webhook` makes of a call: the line that hears it, the signal, what begins; with `--to`, signs the body and sends it to a server ([What another service says](ch15-02-serving.md#what-another-service-says-webhook)) |
| `leash mcp <program> [--runs DIR] [--model MODEL]` | the workflows that say `mcp: yes` as the tools of an assistant on this machine, which starts the command ([On your own machine](ch15-02-serving.md#on-your-own-machine-leash-mcp)) |
| `leash dap` | a step debugger for an editor (Debug Adapter Protocol): a test played with its script, or a run on its models, stopped at breakpoints, stepped through, its values read where it stands ([Debugging](ch14-03-debugging.md)) |
| `leash repl [program]` | Leash a line at a time: each expression printed with its value and its type, `let` and declarations (`fn`, `type`, `enum`) kept for the lines after; the program's declarations are there; `:type`, `:list`, `:load`, `:reset`, `:quit`. Nothing reaches a model, a tool or a person |
| `leash doctor <program>` | the keys and addresses this machine must hold, and the model servers it needs |
| `leash models` | the models a program can name: `hub::text::qwen_0_5b`, … |
| `leash prepare <program>` | builds the servers of its models and fetches the models, ahead of the first run |
| `leash tools lock <program>` | writes `tools.lock`: each MCP tool as its server describes it today |
| `leash tools check <program>` | whether a locked tool has changed on its server; `--for u-7`, for this and `lock`: a server that people [sign in to themselves](ch08-06-accounts.md) is asked as this person |
| `leash docker <program>` | writes a `Dockerfile`, a `.dockerignore` and a `compose.yaml` beside the program |
| `leash deploy <dir> --target compose\|kubernetes` | writes a Dockerfile and compose or Kubernetes files from `deploy.toml`; `--check yes` holds it to the programs first |

## Around the language

**From Rust.** Leash is also a crate: `Program::load`, `Program::test`,
`Engine`, `leash::answer`, `leash::status`. In a `build.rs`,
`leash::build_check("flows")` makes `cargo build` fail when a program is
refused or one of its tests fails.

### The analyzer

*SPEC [§13](https://github.com/nooticr/leash/blob/main/SPEC.md#13-the-tools-around-the-language).* `leash check` is the compiler's verdict: every error
the passes can still find, each at its line and column, and the passes an
error kept from being made. `leash analyze` is for writing: the same
errors, each with a code and the characters it is about; then, on a program
that compiles, what is probably a slip.

```
warning[unused]: `extra`, an input of fn `twice`, is never read
  --> main.leash:16:18
    16 | fn twice(n: Int, extra: Int = 0) -> Int = n * 2
       |                  ^^^^^

warning[open-door]: `/desk` is open to anyone and has no `limit`: nothing bounds what a caller may have workflow `main` begin
  --> main.leash:20:11
    20 |   expose "/desk" as visitor { open: yes }
       |           ^^^^^
```

It finds what is declared and never used, inputs and `let`s nothing reads,
conditions that are always the same, a key pasted into the program or sent
over plain http, an open endpoint with no limit or whose callers' text reaches a tool that acts
(`open-input`), a goal that shows a part of a text the agent then reads whole (`shown-whole`), a script in a page that no browser will run, and workflows no test
plays. `--json yes` gives the same to a tool, and `--deny warnings` fails a
build on them.

**In the editor.** `leash lsp` is the analyzer as a language server: the
remarks appear as the text is typed, with a quick fix when the message
proposes a name (`did you mean `words`?`), hover, go to definition, find
references, rename, an outline, formatting and completion. Hover on a
name an item binds says its type and what gives it (`note: Text`, the
result of task `draft`). A name is found
the way the compiler finds it, so renaming the field `title` leaves the
`let` and the word of the same letters alone, and follows the field into
the other files, the `{...}` of a prompt and the values a test hands in. A
step is renamed with what tests say of it, a metric where it is posted and
read, a set of tools in `tools.lock` too. A rename is tried first: the
program is read again under the new name, and one the compiler would refuse
is not offered. What is offered while typing fits the place: after
`lead.`, the fields and methods of a `Lead`; after `agent:`, the agents;
at the beginning of a line of a test, the words a test begins with.
The VS Code extension, *Leashlang* by `nooticr` on the Marketplace and on Open
VSX ([`editors/vscode`](https://github.com/nooticr/leash/tree/main/editors/vscode/)),
colours `.leash` files, gives them their icon and starts the server; its
README says how to do the same in Neovim and Helix.

**In the debugger.** `leash dap` is a step debugger, speaking the Debug
Adapter Protocol: VS Code's extension starts it for *Debug this test* and
for the `leash` configurations of `launch.json`. Breakpoints on steps, next,
step in (a block, a workflow a `run` plays), step out, the values in reach,
expressions read where the run stands, a stop where an `ensure` or an
attempt fails, and, in a run, `answer approve` to the question it waits on
([Debugging](ch14-03-debugging.md)).

The full text is [§13 of the specification](https://github.com/nooticr/leash/blob/main/SPEC.md#13-the-tools-around-the-language).

use leash::real::Real as _;
use leash::{Engine, Outcome, Program, Value};
use serde_json::json;
use std::collections::HashMap;

mod templates;

/// The allocators of Linux have threads wait for each other, and a server
/// plays each run, and each branch of one, on a thread of its own.
#[cfg(target_os = "linux")]
#[global_allocator]
static MEMORY: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

/// What a thread frees is kept for all of them and not for itself: there are
/// thousands, and most make little and then wait for an answer.
#[cfg(target_os = "linux")]
#[export_name = "_rjem_malloc_conf"]
pub static MEMORY_IS_SHARED: &std::ffi::c_char = first(c"tcache:false");

#[cfg(target_os = "linux")]
const fn first(text: &'static std::ffi::CStr) -> &'static std::ffi::c_char {
    // SAFETY: a `CStr` has one byte at least, the last.
    unsafe { &*text.as_ptr() }
}

/// `--coverage json`: the standard output is the report alone, and what
/// the tests say goes to the error output.
static SAY_ASIDE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A line of `leash test`, where `--coverage json` lets it be.
macro_rules! say {
    () => {
        if SAY_ASIDE.load(std::sync::atomic::Ordering::Relaxed) { eprintln!() } else { println!() }
    };
    ($($arg:tt)*) => {
        if SAY_ASIDE.load(std::sync::atomic::Ordering::Relaxed) {
            eprintln!($($arg)*)
        } else {
            println!($($arg)*)
        }
    };
}

const USAGE: &str = "leash: a workflow language for agents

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
  leash test   [program] --orders [--filter TEXT[,TEXT]]
                                         each test again and again, what plays side by
                                         side in another order each time: what it expects
                                         must hold in all of them
  leash test   [program] --crash [--filter TEXT[,TEXT]]
                                         play each test again and again, its process killed at one
                                         line of its record after the other, just before the line
                                         and just after it, and its run taken up again: what the
                                         test expects must hold all the same. Says at which line
                                         it does not, and exits 1; and which tools that act are
                                         sent a second time, under the same key
  leash test   <program> --from RUN.jsonl [--name \"...\"] [--into FILE]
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
Exit code: 0 done, 2 waiting for a human, 3 cancelled, 1 failed or refused.";

#[cfg(unix)]
extern "C" {
    fn signal(signum: i32, handler: usize) -> usize;
    fn _exit(code: i32) -> !;
}

/// `leash plan | head` closes the pipe early: the command ends quietly at the
/// next line it prints, as any command-line tool does, and says nothing of it.
///
/// The system's own signal for that (SIGPIPE) stays ignored, as Rust leaves
/// it. It does not say what was written to: a service that hangs up in the
/// middle of a request sends the same one, and would end the process with
/// every run it is playing.
fn end_when_unread() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let said = info.payload().downcast_ref::<String>();
        let gone = |s: &&String| {
            let ends = ["os error 32)", "os error 109)", "os error 232)"];
            s.starts_with("failed printing to std") && ends.iter().any(|e| s.ends_with(e))
        };
        if said.filter(gone).is_some() {
            std::process::exit(128 + 13);
        }
        before(info)
    }));
}

/// Ends the engine at once, as the signal meant it to. Nothing is lost: a
/// run is on record line by line and is picked up where it stood.
#[cfg(unix)]
extern "C" fn leave(sig: i32) {
    // SAFETY: `_exit` is safe to call from a signal handler.
    unsafe { _exit(128 + sig) }
}

fn main() {
    end_when_unread();
    // As the first process of a container, a signal with no handler is not
    // delivered at all: `docker stop` would wait its ten seconds, then kill.
    // SAFETY: set before any thread exists; the handler only calls `_exit`.
    #[cfg(unix)]
    if std::process::id() == 1 {
        unsafe {
            signal(15, leave as *const () as usize);
            signal(2, leave as *const () as usize);
        }
    }
    // A program is read, and played, by going down it: on a thread with room
    // for the deepest one (the first thread of a process has 1 MB on Windows).
    let played = std::thread::Builder::new()
        .name("main".into())
        .stack_size(64 << 20)
        .spawn(real_main);
    std::process::exit(match played {
        // 101 is what a panic ends a process with; it has said why.
        Ok(main) => main.join().unwrap_or(101),
        Err(_) => real_main(),
    });
}

/// Every flag a command reads: those the usage text shows, and the ones a
/// command takes without showing.
fn flag_names() -> Vec<String> {
    let mut names: Vec<String> = USAGE
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .filter_map(|w| w.strip_prefix("--"))
        .filter(|w| !w.is_empty())
        .map(String::from)
        .collect();
    for extra in [
        "depth", "origin", "verify", "target", "config", "build", "bind", "force", "name", "task",
        "test", "unsaid", "check", "locked", "key",
    ] {
        names.push(extra.to_string());
    }
    names.sort();
    names.dedup();
    names
}

fn known_flag(name: &str) -> bool {
    flag_names().iter().any(|f| f == name)
}

/// Flags that say yes by being there, and never take the word after them.
const SWITCHES: [&str; 6] = ["verify", "figures", "list", "failed", "crash", "orders"];

fn real_main() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // `leash --version`, `leash -V`: which build this is.
    if matches!(args.first().map(String::as_str), Some("--version" | "-V")) {
        println!("{}", env!("LEASH_VERSION_LINE"));
        return 0;
    }
    let mut pos = vec![];
    let mut flags = HashMap::new();
    let mut i = 0;
    while i < args.len() {
        if let Some(name) = args[i].strip_prefix("--") {
            // A flag followed by another flag, or by nothing, is a yes:
            // `--always --when ...`.
            let next = args
                .get(i + 1)
                .filter(|n| !n.starts_with("--"))
                .filter(|_| !SWITCHES.contains(&name));
            let value = next.cloned().unwrap_or_else(|| "yes".to_string());
            // `--filter a --filter b` is `--filter a,b`, and so is a `--key`.
            match flags.get_mut(name) {
                Some(was) if matches!(name, "filter" | "key") => *was = format!("{was},{value}"),
                // Each `--set a=1` is one more of them, and each address a
                // trace goes to.
                Some(was)
                    if matches!(name, "set" | "trace")
                        || (name == "to" && pos.first().is_some_and(|c| c == "trace")) =>
                {
                    *was = format!("{was}\u{1f}{value}")
                }
                Some(was) => {
                    if *was != value {
                        eprintln!(
                            "leash: `--{name}` is given twice: `{value}`, the last, is taken"
                        );
                    }
                    *was = value;
                }
                None => {
                    flags.insert(name.to_string(), value);
                }
            }
            i += if next.is_some() { 2 } else { 1 };
        } else {
            pos.push(args[i].clone());
            i += 1;
        }
    }
    // `leash`, `leash help`, `leash --help`: what there is, and no failure.
    if flags.contains_key("help") || pos.first().is_some_and(|c| c == "help") {
        println!("{USAGE}");
        return 0;
    }
    // `--tenant ID`: a tenant's state is its folder, `<runs>/tenants/ID`. A
    // command that reads `--runs` is pointed at it here, once, so that none
    // can forget; `serve` and `tenants` take the runs folder above, and `run`
    // makes the journal's folder itself.
    if let Some(t) = flags.get("tenant").cloned() {
        if let Err(e) = leash::tenant::check(&t) {
            eprintln!("leash: --tenant: {e}");
            return 1;
        }
        let cmd = pos.first().map(String::as_str);
        if cmd == Some("serve") {
            eprintln!("leash: `serve` serves every tenant: a call says which (`/tenants/ID/runs`, or the header X-Leash-Tenant)");
            return 1;
        }
        let keeps_root = matches!(cmd, Some("tenants" | "run"))
            || (cmd == Some("emit")
                && pos
                    .get(1)
                    .is_some_and(|p| leash::workspace::is_workspace(p)));
        if !keeps_root {
            // `leash runs DIR` names the folder without a flag.
            let named = pos.get(1).filter(|_| cmd == Some("runs"));
            let root = flags.get("runs").or(named).cloned();
            let root = root.unwrap_or_else(|| "runs".into());
            match leash::tenant::dir_of(std::path::Path::new(&root), &t) {
                Ok(d) => {
                    flags.insert("runs".into(), d.to_string_lossy().to_string());
                }
                Err(e) => {
                    eprintln!("leash: --tenant: {e}");
                    return 1;
                }
            }
        }
    }
    // A flag no command reads would be ignored without a word: `--tims 3`
    // would play every case once and look as if it had listened.
    for name in flags.keys() {
        if !known_flag(name) {
            let with_dashes: Vec<String> = flag_names().iter().map(|f| format!("--{f}")).collect();
            let hint =
                leash::check::near(&format!("--{name}"), with_dashes.iter().map(String::as_str));
            eprintln!(
                "leash: warning: `--{name}` is not a flag of any command, and is ignored{hint}"
            );
        }
    }
    // `leash run` with no program is the program of this directory, as
    // `cargo run` or `npm start` would be: `leash run`, `leash run digest`,
    // `leash run name=Ana`. A first word that is no file or directory is a
    // workflow or an input, not a program.
    if pos.first().is_some_and(|c| c == "run")
        && !pos
            .get(1)
            .is_some_and(|p| !p.contains('=') && std::path::Path::new(p).exists())
    {
        pos.insert(1, ".".to_string());
    }
    // `leash check` and `leash test` alone: the program in this directory,
    // as for `leash run`.
    if pos.len() == 1 && matches!(pos[0].as_str(), "check" | "test" | "fetch") {
        pos.push(".".to_string());
    }
    // `leash check tasks/draft.leash`: a file of a program is read with the
    // program it is part of, where its names are declared; a file with no
    // program around it is a program of its own.
    // `leash analyze` the same, without a word: its report names the files.
    if pos.len() == 2 && matches!(pos[0].as_str(), "check" | "analyze") {
        let file = std::path::Path::new(&pos[1]);
        let entry = file
            .file_name()
            .is_some_and(|n| n == "main.leash" || n == leash::workspace::FILE);
        if file.is_file() && !entry {
            let root = leash::program_of(file);
            if root != file {
                let root = root.to_string_lossy().to_string();
                if pos[0] == "check" {
                    println!(
                        "checking the program in {root}, which {} is part of",
                        pos[1]
                    );
                }
                pos[1] = root;
            }
        }
    }
    // `leash knowledge lock <program>`, as `leash models lock <program>` and
    // `leash tools lock <program>` are written, is `leash knowledge
    // <program> lock`.
    if pos.len() >= 3
        && pos[0] == "knowledge"
        && matches!(pos[1].as_str(), "lock" | "check" | "search")
        && !std::path::Path::new(&pos[1]).exists()
        && (pos[1] != "search" || std::path::Path::new(&pos[2]).exists())
    {
        pos.swap(1, 2);
    }
    // Keys, in this order of authority: a file named on the command line,
    // then what the machine already has, then the `.env` beside the program.
    if let Some(file) = flags.get("env-file") {
        if let Err(e) = leash::load_env(file, true) {
            eprintln!("{e}");
            return 1;
        }
    }
    let takes_program = matches!(
        pos.first().map(String::as_str),
        Some(
            "check"
                | "test"
                | "eval"
                | "plan"
                | "run"
                | "serve"
                | "webhook"
                | "mcp"
                | "doctor"
                | "docker"
                | "migrate"
                | "versions"
                | "audit"
                | "score"
                | "scores"
                | "costs"
                | "steps"
                | "calls"
                | "learn"
                | "tune"
                | "trial"
                | "judges"
                | "schedule"
                | "team"
                | "emit"
                | "signals"
                | "notes"
                | "memory"
                | "knowledge"
                | "rules"
                | "carried"
                | "locks"
                | "once"
                | "reuse"
                | "connect"
                | "accounts"
                | "tick"
                | "org"
                | "tenants"
                | "fetch"
        )
    );
    let tools_cmd = pos.first().is_some_and(|c| c == "tools" || c == "policy");
    if let (true, Some(program)) = (
        takes_program || tools_cmd,
        pos.get(if tools_cmd { 2 } else { 1 }),
    ) {
        if let Err(e) = leash::load_dotenv(program) {
            eprintln!("{e}");
            return 1;
        }
    }
    let result = match pos.first().map(String::as_str) {
        Some("check") if pos.len() == 2 && leash::workspace::is_workspace(&pos[1]) => {
            load_workspace(&pos[1]).map(|ws| {
                let signals = ws.signals();
                println!(
                    "ok: workspace {}: {} member(s), {} signal(s), {} between members",
                    ws.name(),
                    ws.members.len(),
                    signals.len(),
                    signals
                        .iter()
                        .filter(|s| !s.said_by.is_empty() && !s.heard_by.is_empty())
                        .count()
                );
                for m in &ws.members {
                    let f = &m.program.file;
                    println!(
                        "  {}: {} workflow(s), {} agent(s), {} test(s) in {} file(s)",
                        m.name,
                        f.workflows.len(),
                        f.agents.len(),
                        f.tests.len(),
                        m.program.files.len()
                    );
                    for v in m.program.vouches() {
                        println!("    {v}");
                    }
                }
                0
            })
        }
        Some("check") if pos.len() == 2 => load(&pos[1]).map(|p| {
            println!(
                "ok: {} workflow(s), {} agent(s), {} test(s) in {} file(s)",
                p.file.workflows.len(),
                p.file.agents.len(),
                p.file.tests.len(),
                p.files.len()
            );
            // Where the program says that text from outside is safe: what a
            // reviewer reads first.
            for v in p.vouches() {
                println!("  {v}");
            }
            // What a retry could do twice: a task tried again, offered a
            // tool that acts and is not `once`.
            for w in p.retry_warnings() {
                println!("  {w}");
            }
            // A call that reads as held for a person, and is not.
            for w in p.unasked_warnings() {
                println!("  {w}");
            }
            // Tools of a package, without the policy it holds them to.
            for w in p.package_warnings() {
                println!("  {w}");
            }
            // Work a loop may lose with nobody the wiser.
            for w in p.loss_warnings() {
                println!("  {w}");
            }
            // A policy for failures that never hears one.
            for w in p.deaf_warnings() {
                println!("  {w}");
            }
            // What each agent may do, where the policy speaks of agents.
            if !p.file.agent_policies.is_empty() {
                for l in leash::policy_scope::show(&p.file) {
                    println!("  {l}");
                }
            }
            // What a model is sent and where the engine may go, where the
            // policy speaks of them.
            for l in leash::data_policy::show(&p.file) {
                println!("  {l}");
            }
            // The profile files of the tenants, held to `tenant { ... }`.
            let mut code = 0;
            if p.file.tenant.is_some() {
                let all = tenant_profiles(&p);
                for (_, r) in &all {
                    if let Err(m) = r {
                        println!("  {m}");
                        code = 1;
                    }
                }
                if !all.is_empty() && code == 0 {
                    println!("  tenants: {} profile(s) hold", all.len());
                }
            }
            code
        }),
        Some("test") if pos.len() == 2 && flags.contains_key("from") => {
            cmd_test_from(&pos[1], &flags)
        }
        Some("test") if flags.contains_key("into") || flags.contains_key("name") => {
            Err("--into and --name go with `--from RUN.jsonl`, which writes a recorded run as a test".into())
        }
        Some("test") if pos.len() == 2 && leash::workspace::is_workspace(&pos[1]) => {
            TestAsk::of(&flags).and_then(|ask| cmd_test_workspace(&pos[1], &ask))
        }
        Some("test") if pos.len() == 2 => TestAsk::of(&flags).and_then(|ask| cmd_test(&pos[1], &ask)),
        Some("org") if pos.len() == 2 => cmd_org(&pos[1], &flags),
        Some("eval") if pos.len() == 2 => cmd_eval(&pos[1], &flags),
        Some("plan") if pos.len() == 2 => cmd_plan(&pos[1], &flags),
        Some("explain") if pos.len() == 2 => cmd_explain(&pos[1], &flags),
        Some("run") => cmd_run(&pos[1], &flags, &pos[2..]),
        Some("new") if flags.contains_key("list") && pos.len() == 1 && !flags.contains_key("from") => {
            cmd_new_list()
        }
        Some("new") if flags.contains_key("list") => {
            Err("`leash new --list` takes nothing else".into())
        }
        Some("new") if flags.contains_key("from") => cmd_new_from(
            &pos[1..],
            flags.get("from").map(String::as_str).unwrap_or(""),
            flags.contains_key("agent") || flags.contains_key("workspace"),
        ),
        Some("new") if flags.contains_key("workspace") && pos.len() <= 2 => {
            // `--workspace <dir>` takes the word after it, as any flag does:
            // `leash new --workspace shop`, or `leash new shop --workspace`.
            let named = flags.get("workspace").filter(|v| *v != "yes");
            match (pos.get(1), named) {
                (Some(dir), None) | (None, Some(dir)) => cmd_new_workspace(dir),
                (Some(_), Some(_)) => Err("`leash new --workspace <dir>`: one folder".into()),
                (None, None) => Err("`leash new --workspace <dir>`: which folder?".into()),
            }
        }
        Some("new") if pos.len() == 2 => cmd_new(&pos[1], flags.get("agent").map(String::as_str)),
        Some("answer") if pos.len() >= 4 && leash::people::HANDS.contains(&pos[3].as_str()) => {
            cmd_hand(&pos[1], &pos[2], &pos[3], &pos[4..].join(" "), &flags)
        }
        Some("answer") if pos.len() == 4 => cmd_answer(&pos[1], &pos[2], &pos[3], &flags),
        Some("worklist") if pos.len() == 2 => cmd_worklist(&pos[1], &flags, false),
        Some("next") if pos.len() == 2 => cmd_worklist(&pos[1], &flags, true),
        Some("away") if matches!(pos.len(), 2 | 3) => {
            cmd_away(&pos[1], pos.get(2).map(String::as_str), &flags)
        }
        Some("back") if pos.len() == 3 => cmd_back(&pos[1], &pos[2], &flags),
        Some("cancel") if pos.len() == 3 => cmd_cancel(&pos[1], Some(&pos[2]), &flags),
        Some("cancel") if pos.len() == 2 => cmd_cancel(&pos[1], None, &flags),
        Some(word @ ("pause" | "resume")) if pos.len() == 2 || pos.len() == 3 => {
            cmd_pause(word == "pause", &pos[1], pos.get(2).map(String::as_str), &flags)
        }
        Some("tell") if pos.len() == 4 => cmd_tell(&pos[1], &pos[2], &pos[3], &flags),
        Some("status") if pos.len() == 2 || pos.len() == 3 => {
            cmd_status(&pos[1], pos.get(2).map(String::as_str), &flags)
        }
        Some("audit") if pos.len() == 3 => cmd_audit(&pos[1], &pos[2], &flags),
        Some("policy") if pos.len() == 3 && pos[1] == "check" => cmd_policy_check(&pos[2], &flags),
        Some("score") if pos.len() == 2 => cmd_score(&pos[1], &flags),
        Some("scores") if pos.len() == 2 => cmd_scores(&pos[1], &flags),
        Some("trial") if matches!(pos.len(), 2 | 3) => {
            cmd_trial(&pos[1], pos.get(2).map(String::as_str), &flags)
        }
        Some("costs") if pos.len() == 2 => cmd_costs(&pos[1], &flags),
        Some("steps") if pos.len() == 2 => cmd_steps(&pos[1], &flags),
        Some("calls") if pos.len() == 2 => cmd_calls(&pos[1], &flags),
        Some("runs") if pos.len() <= 2 => cmd_runs(pos.get(1).map(String::as_str), &flags),
        Some("adopt") if pos.len() == 3 => cmd_adopt(&pos[1], &pos[2], &flags),
        Some("learn") if (2..=4).contains(&pos.len()) => cmd_learn(&pos[1..], &flags),
        Some("tune") if pos.len() == 3 => cmd_tune(&pos[1], &pos[2], &flags),
        Some("judges") if pos.len() == 2 => cmd_judges(&pos[1], &flags),
        Some("serve") if pos.len() == 2 => cmd_serve(&pos[1], &flags),
        Some("mcp") if pos.len() == 2 => cmd_mcp(&pos[1], &flags),
        Some("shard") if pos.len() == 3 => match pos[2].parse::<u64>() {
            Ok(n) if n >= 1 => {
                if let Err(e) = leash::tenant::check(&pos[1]) {
                    Err(e)
                } else {
                    println!("{}", leash::tenant::shard_of(&pos[1], n));
                    Ok(0)
                }
            }
            _ => Err("leash shard <tenant> <n>: n is how many shards there are, 1 or more".into()),
        },
        Some("migrate") if pos.len() == 3 => cmd_migrate(&pos[1], &pos[2], &flags),
        Some("versions") if pos.len() == 2 => cmd_versions(&pos[1], &flags),
        Some("versions") if pos.len() == 3 && pos[1] == "prune" => {
            cmd_versions_prune(&pos[2], &flags)
        }
        Some("versions") if pos.len() == 3 && pos[1] == "plan" => {
            cmd_versions_plan(&pos[2], &flags)
        }
        Some("versions") if pos.len() == 3 && pos[1] == "migrate" => {
            cmd_versions_migrate(&pos[2], &flags)
        }
        Some("history") if pos.len() == 2 => cmd_history(&pos[1]),
        Some("trace") if pos.len() == 2 => cmd_trace(&pos[1], &flags),
        Some("fork") if pos.len() == 3 => cmd_fork(&pos[1], &pos[2], &flags),
        Some("doctor") if pos.len() == 2 => cmd_doctor(&pos[1], &flags),
        Some("prepare") if pos.len() == 2 => {
            cmd_prepare(&pos[1], flags.get("rebuild").is_some_and(|v| v == "yes"))
        }
        Some("models") if pos.len() == 1 => {
            print!("{}", leash::catalogue::listing());
            Ok(0)
        }
        Some("models") if pos.len() == 3 && pos[1] == "lock" => cmd_models_lock(&pos[2], false),
        Some("models") if pos.len() == 3 && pos[1] == "check" => cmd_models_lock(&pos[2], true),
        Some("clean") if pos.len() == 1 => cmd_clean(&flags),
        Some("prune") if pos.len() == 2 => cmd_prune(&pos[1], &flags),
        Some("docker") if pos.len() == 2 => cmd_docker(&pos[1], &flags),
        Some("deploy") if pos.len() == 2 => cmd_deploy(&pos[1], &flags),
        Some("tools") if pos.len() == 3 && pos[1] == "lock" => cmd_tools_lock(&pos[2], &flags),
        Some("fetch") if pos.len() == 2 => cmd_fetch(&pos[1], &flags),
        Some("tools") if pos.len() == 3 && pos[1] == "check" => cmd_tools_check(&pos[2], &flags),
        Some("tools") if pos.len() == 4 && pos[1] == "add" => cmd_tools_add(&pos[2], &pos[3], &flags),
        Some("schedule") if pos.len() == 2 => cmd_schedule(&pos[1]),
        Some("team") if pos.len() == 2 => cmd_team(&pos[1], &flags),
        Some("emit") if pos.len() == 3 => cmd_emit(&pos[1], &pos[2], &flags),
        Some("webhook") if pos.len() == 3 => cmd_webhook(&pos[1], &pos[2], &flags),
        Some("tenants") if (2..=4).contains(&pos.len()) => cmd_tenants(&pos[1..], &flags),
        Some("connect") if pos.len() == 3 => cmd_connect(&pos[1], &pos[2], &flags),
        Some("accounts") if pos.len() >= 2 => load(&pos[1]).and_then(|program| {
            let dir = flags.get("runs").map(String::as_str).unwrap_or("runs");
            leash::connect::command(&program, std::path::Path::new(dir), &pos[2..])
        }),
        Some("once") if pos.len() >= 2 => load(&pos[1]).and_then(|program| {
            let dir = kept_in(&flags);
            let board = leash::board::FileBoard(std::path::Path::new(dir).join("board.json"));
            leash::once::command(&program.file, &board, &pos[2..])
        }),
        Some("reuse") if pos.len() >= 2 => load(&pos[1]).and_then(|program| {
            let dir = kept_in(&flags);
            let board = leash::board::FileBoard(std::path::Path::new(dir).join("board.json"));
            leash::reuse::command(&program.file, &board, &pos[2..])
        }),
        Some(c @ ("notes" | "carried" | "locks")) if pos.len() >= 2 => {
            load(&pos[1]).and_then(|program| {
                let dir = kept_in(&flags);
                let board = leash::board::FileBoard(std::path::Path::new(dir).join("board.json"));
                if c == "notes" {
                    leash::keep_admin::notes_command(&program.file, &board, &pos[2..])
                } else if c == "locks" {
                    // With nowhere to look for those of the workspace, the
                    // program's own are still told.
                    let meet = meet_of(&program, &pos[1], &flags, std::path::Path::new(dir), "")
                        .unwrap_or_else(|m| {
                            eprintln!("{m}");
                            None
                        });
                    leash::keep_admin::locks_command(&program.file, &board, meet.as_ref(), &pos[2..])
                } else {
                    let mut args = pos[2..].to_vec();
                    if flags.contains_key("figures") {
                        args = vec!["--figures".to_string()];
                    }
                    let flag = |k: &str| flags.get(k).map_or("", String::as_str);
                    let evidence = flags.get("evidence").map(|e| {
                        serde_json::from_str(e).unwrap_or_else(|_| serde_json::json!(e))
                    });
                    let by = leash::keep_admin::Hand {
                        role: flag("as"),
                        who: flag("who"),
                        evidence: evidence.as_ref(),
                        fresh: flag_on(&flags, "fresh"),
                        ..Default::default()
                    };
                    let dir = std::path::Path::new(dir);
                    let only = flags.get("where").map(String::as_str);
                    leash::keep_admin::carried_command(&program.file, &board, dir, &args, &by, only)
                }
            })
        }
        Some("signals") if pos.len() >= 2 => load(&pos[1]).and_then(|program| {
            let dir = kept_in(&flags);
            let only = flags.get("where").map(String::as_str);
            let json = flag_on(&flags, "json");
            let dir = std::path::Path::new(dir);
            leash::kept_signals::command(&program.file, dir, &pos[2..], only, json)
        }),
        Some("policy") if pos.len() == 3 && pos[1] == "show" => load(&pos[2]).map(|p| {
            let lines = leash::policy_scope::show(&p.file);
            let data = leash::data_policy::show(&p.file);
            if lines.is_empty() && data.is_empty() {
                println!("the policy says nothing of agents: no `policy for` block, no agent × tool matrix to show");
            }
            for l in lines.into_iter().chain(data) {
                println!("{l}");
            }
            0
        }),
        Some("memory") if pos.len() >= 2 => load(&pos[1]).and_then(|program| {
            let dir = kept_in(&flags);
            let board = leash::board::FileBoard(std::path::Path::new(dir).join("board.json"));
            leash::memory::command(&program.file, &board, std::path::Path::new(dir), &pos[2..])
        }),
        Some("knowledge") if pos.len() >= 2 => cmd_knowledge(&pos[1], &pos[2..]),
        Some("rules") if pos.len() >= 2 => load(&pos[1]).and_then(|program| {
            // The board the runs read: `--board FILE`, or the one in
            // `--runs DIR`. With neither, `runs/board.json`, or else the
            // one in this directory, where runs kept beside it (`--journal
            // run.jsonl`) read and write it.
            let file = match (flags.get("board"), flags.get("runs")) {
                (Some(b), _) => std::path::PathBuf::from(b),
                (None, Some(d)) => std::path::Path::new(d).join("board.json"),
                (None, None) => std::path::Path::new(kept_in(&flags)).join("board.json"),
            };
            if pos.len() > 2 {
                // The first change made makes the folder the runs read it from.
                if let Some(dir) = file.parent().filter(|d| !d.as_os_str().is_empty()) {
                    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
                }
            }
            let board = leash::board::FileBoard(file);
            leash::autonomy::command(
                &program.file,
                &board,
                &pos[2..],
                flags.get("as").map(String::as_str),
                flags.get("reason").map(String::as_str).unwrap_or(""),
            )
        }),
        Some("tick") if pos.len() == 2 => cmd_tick(&pos[1], &flags),
        Some("fmt")
            if pos.len() >= 2
                || (flags.get("check"))
                    .is_some_and(|v| !matches!(v.as_str(), "yes" | "true" | "no" | "false")) =>
        {
            // `--check` takes `yes`; any other word after it is a path, as
            // in `leash fmt --check -` or `leash fmt --check main.leash`.
            let mut paths: Vec<String> = pos[1..].to_vec();
            let check = match flags.get("check").map(String::as_str) {
                None | Some("no" | "false") => false,
                Some("yes" | "true") => true,
                Some(path) => {
                    paths.insert(0, path.to_string());
                    true
                }
            };
            cmd_fmt(&paths, check)
        }
        Some("doc") if pos.len() <= 2 => {
            // `--check` takes `yes`; a path after it is the program, as in
            // `leash doc --check examples/welcome`.
            let mut program = pos.get(1).cloned();
            let check = match flags.get("check").map(String::as_str) {
                None | Some("no" | "false") => false,
                Some("yes" | "true") => true,
                Some(path) if program.is_none() => {
                    program = Some(path.to_string());
                    true
                }
                Some(other) => {
                    eprintln!("leash doc: --check takes no value (`{other}` given)");
                    return 1;
                }
            };
            cmd_doc(program.as_deref().unwrap_or("."), check, &flags)
        }
        Some("analyze") if pos.len() == 2 => Ok(cmd_analyze(&pos[1], &flags)),
        Some("lsp") if pos.len() == 1 => leash::lsp::serve().map(|_| 0),
        Some("dap") if pos.len() == 1 => leash::dap::serve().map(|_| 0),
        Some("repl") if pos.len() <= 2 => {
            // With no program, the one in this directory, if there is one.
            let here = std::path::Path::new("main.leash").is_file();
            let program = pos.get(1).map(String::as_str).or(here.then_some("."));
            leash::repl::main(program)
        }
        _ => {
            eprintln!("{}", wrong_command(&pos));
            return 1;
        }
    };
    match result {
        Ok(code) => code,
        Err(m) => {
            eprintln!("{m}");
            1
        }
    }
}

/// What to say of a command line no command takes: the usage of the command
/// when it is one (with the wrong arguments), the nearest command when it
/// is not, the whole usage when there is none.
fn wrong_command(pos: &[String]) -> String {
    let Some(word) = pos.first() else {
        return USAGE.to_string();
    };
    let own: Vec<&str> = USAGE
        .lines()
        .filter(|l| {
            l.trim_start().starts_with(&format!("leash {word} "))
                || l.trim() == format!("leash {word}")
        })
        .collect();
    if !own.is_empty() {
        return format!(
            "leash {word}: not the arguments it takes ({} given). It is:\n{}\n(`leash` alone lists every command)",
            pos.len() - 1,
            own.join("\n")
        );
    }
    let commands: Vec<&str> = USAGE
        .lines()
        .filter_map(|l| l.strip_prefix("  leash "))
        .filter_map(|l| l.split_whitespace().next())
        .collect();
    format!(
        "leash: no command `{word}`{}. `leash` alone lists them all",
        leash::check::near(word, commands.into_iter())
    )
}

/// Everything there is to say about a program. 1 when the compiler refuses
/// it, or when `--deny warnings` was asked and there is one.
fn cmd_analyze(path: &str, flags: &HashMap<String, String>) -> i32 {
    let report = leash::analyze::analyze(path);
    if flags.contains_key("json") {
        println!("{}", serde_json::to_string_pretty(&report.json()).unwrap());
    } else {
        print!("{}", report.text());
    }
    let errors = report.count(leash::analyze::Severity::Error);
    let warnings = report.count(leash::analyze::Severity::Warning);
    let deny = flags.get("deny").is_some_and(|d| d == "warnings");
    i32::from(errors > 0 || (deny && warnings > 0))
}

fn load_workspace(path: &str) -> Result<leash::workspace::Workspace, String> {
    leash::workspace::load(path).map_err(|errs| refused(path, &errs))
}

/// The transport the command line names, if any: `--transport`, or the
/// variable `LEASH_TRANSPORT` (which keeps a password out of the process list).
fn transport_of(
    flags: &HashMap<String, String>,
) -> Result<Option<std::sync::Arc<dyn leash::transport::Transport>>, String> {
    let spec = flags.get("transport").cloned().or_else(|| {
        std::env::var("LEASH_TRANSPORT")
            .ok()
            .filter(|v| !v.is_empty())
    });
    spec.map(|s| leash::transport::open(&s)).transpose()
}

/// Where the runs kept in `runs` hold the locks the program shares with the
/// other members of its workspace, if it shares any.
fn meet_of(
    program: &leash::Program,
    path: &str,
    flags: &HashMap<String, String>,
    runs: &std::path::Path,
    tenant: &str,
) -> Result<Option<leash::meet::Meet>, String> {
    if program.file.locks.iter().all(|l| l.of.is_none()) {
        return Ok(None);
    }
    // A kept version is of the program at `path`, which is the one listed.
    let listed = leash::workspace::membership(path)?;
    leash::meet::Meet::of(&program.file, listed, transport_of(flags)?, runs, tenant)
}

/// Which members are up, as they say it over the transport: one line each.
fn presence_lines(
    t: &dyn leash::transport::Transport,
    ws: &leash::workspace::Workspace,
) -> Result<(Vec<String>, Vec<serde_json::Value>), String> {
    let names: Vec<String> = ws
        .members
        .iter()
        .filter(|m| !m.is_library())
        .map(|m| m.name.clone())
        .collect();
    let up = t.presence(ws.name(), &names)?;
    let mut lines = vec![];
    let mut json = vec![];
    for n in &names {
        match up.iter().find(|p| &p.member == n) {
            Some(p) => {
                let i = &p.info;
                lines.push(format!(
                    "  {n:<12} up    leash {}  plan {}  {}  pid {}",
                    i["version"].as_str().unwrap_or("?"),
                    i["plan"]
                        .as_str()
                        .map(|p| &p[..12.min(p.len())])
                        .unwrap_or("?"),
                    i["host"].as_str().filter(|h| !h.is_empty()).unwrap_or("-"),
                    i["pid"]
                ));
                json.push(serde_json::json!({"member": n, "up": true, "info": i}));
            }
            None => {
                lines.push(format!("  {n:<12} down"));
                json.push(serde_json::json!({"member": n, "up": false}));
            }
        }
    }
    Ok((lines, json))
}

fn cmd_org(path: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let ws = load_workspace(path)?;
    let presence = match transport_of(flags)? {
        Some(t) => {
            let (lines, json) = presence_lines(t.as_ref(), &ws)?;
            Some((t.describe(), lines, json))
        }
        None => None,
    };
    match flags.get("format").map(String::as_str).unwrap_or("text") {
        "text" => {
            print!("{}", leash::org::text(&ws));
            if let Some((at, lines, _)) = &presence {
                println!("\nmembers up, over {at}:");
                for l in lines {
                    println!("{l}");
                }
            }
        }
        "mermaid" => print!("{}", leash::org::mermaid(&ws)),
        "json" => {
            let mut org = leash::org::json(&ws);
            if let Some((at, _, json)) = presence {
                org["presence"] = serde_json::json!({"transport": at, "members": json});
            }
            println!("{}", serde_json::to_string_pretty(&org).unwrap_or_default())
        }
        other => {
            return Err(format!(
                "--format takes `text`, `mermaid` or `json`, not `{other}`"
            ))
        }
    }
    Ok(0)
}

/// Every member's tests, one after the other.
fn cmd_test_workspace(path: &str, ask: &TestAsk) -> Result<i32, String> {
    let holes = ask.holes.as_deref();
    SAY_ASIDE.store(
        ask.coverage == Some("json"),
        std::sync::atomic::Ordering::Relaxed,
    );
    let ws = load_workspace(path)?;
    let mut code = 0;
    let mut total = (0usize, 0usize);
    let mut all = 0;
    let mut covered = vec![];
    for m in &ws.members {
        say!("{}:", m.name);
        all += m.program.file.tests.len();
        if ask.crash || ask.orders {
            let (ran, bad) = match ask.crash {
                true => test_crashed(&m.program, ask, "  "),
                false => test_ordered(&m.program, ask, "  "),
            };
            total.0 += ran;
            total.1 += bad;
            if m.program.file.tests.is_empty() {
                say!("  no test in this member");
            }
            continue;
        }
        let mut reports = m.program.test_where(&|name| ask.keeps(name));
        let snaps = m.program.snapshots(&mut reports, ask.accept);
        if m.program.file.tests.is_empty() {
            say!("  no test in this member");
        }
        for r in &reports {
            total.0 += 1;
            if r.failures.is_empty() {
                say!("  ok    {}  ({} events)", r.name, r.events);
            } else {
                total.1 += 1;
                say!("  FAIL  {}", r.name);
                for f in &r.failures {
                    say_failure("          ", f);
                }
            }
        }
        say_snapshots(&snaps, ask.accept, "  ");
        if holes == Some("fail") && reports.iter().any(|r| r.holes.iter().any(|h| !h.judged)) {
            code = 1;
        }
        if ask.coverage.is_some() || ask.out.is_some() {
            covered.push((m.name.clone(), m.program.coverage(&reports)));
        }
    }
    let left = all - total.0;
    say!(
        "{} test(s) in {} member(s), {} failed{}",
        total.0,
        ws.members.len(),
        total.1,
        if left > 0 {
            format!(", {left} filtered out")
        } else {
            String::new()
        },
    );
    let code = if total.1 > 0 { 1 } else { code };
    if covered.is_empty() {
        return Ok(code);
    }
    let mut text = String::new();
    let mut sum = (0, 0);
    let mut members = vec![];
    for (name, cov) in &covered {
        if !cov.workflows.is_empty() {
            text.push_str(&format!("{name}: {}", leash::coverage::text(cov)));
        }
        let t = cov.total();
        sum = (sum.0 + t.0, sum.1 + t.1);
        let mut j = leash::coverage::json(cov);
        j["member"] = json!(name);
        members.push(j);
    }
    text.push_str(&format!(
        "the whole workspace: {:.1}% of the plan\n",
        leash::coverage::percent(sum)
    ));
    let report = json!({
        "members": members,
        "total": {"covered": sum.0, "total": sum.1, "percent": leash::coverage::percent(sum)},
    });
    let under = ask.report(text, report, sum)?;
    Ok(if under { code.max(1) } else { code })
}

fn load(path: &str) -> Result<Program, String> {
    // `leash cancel RUN.jsonl PROGRAM`: some commands take the run first.
    if path.ends_with(".jsonl") && std::path::Path::new(path).is_file() {
        return Err(format!(
            "{path} is the journal of a run, and this command takes the program ahead of it: `leash {} . {path}`",
            std::env::args().nth(1).unwrap_or_default()
        ));
    }
    Program::load(path).map_err(|errs| refused(path, &errs))
}

/// A program the compiler refuses, as it is said: every error the passes
/// that can still be made find, each at its line and column with the line
/// shown under it, then what was not checked because of them.
fn refused(path: &str, errs: &[String]) -> String {
    leash::analyze::refusal(path, errs).refusal_text()
}

/// The models of the hub a program names: each repository with each file
/// pattern, once.
fn hub_models(program: &Program) -> Vec<(String, String)> {
    let mut all: Vec<(String, String)> = vec![];
    for a in &program.file.agents {
        if let Some((repo, file)) = &a.source {
            all.push((repo.clone(), file.clone()));
            if let Some(with) = &a.with {
                all.push((repo.clone(), with.clone()));
            }
        }
    }
    all.sort();
    all.dedup();
    all
}

/// `leash models lock <program>`: writes `models.lock`, the file each model
/// of the hub is today, the commit it is at and its checksum, read from the
/// hub's listing (nothing is downloaded). A person runs this after reading
/// what it says: the lock is their yes. `check` says what has changed since.
fn cmd_models_lock(path: &str, check: bool) -> Result<i32, String> {
    let program = load(path)?;
    let models = hub_models(&program);
    if models.is_empty() {
        println!("no model of the hub in this program: nothing to lock");
        return Ok(0);
    }
    let old = leash::hub::Lock::read(&program.root)?;
    if check && old.is_none() {
        println!("no models.lock: nothing is locked (`leash models lock` writes it)");
        return Ok(1);
    }
    let mut lock = leash::hub::Lock::default();
    let mut bad = 0;
    for (repo, pattern) in &models {
        match leash::hub::lock_entry(repo, pattern) {
            Ok((key, now)) => {
                let before = old.as_ref().and_then(|l| l.get(repo, pattern));
                let what = match before {
                    Some(b) if *b == now => "unchanged",
                    Some(_) => {
                        bad += 1;
                        "CHANGED on the hub"
                    }
                    None => {
                        bad += 1;
                        "not locked"
                    }
                };
                println!(
                    "{repo:<36} {:<34} {}  {} MB  {what}",
                    now.file,
                    &now.sha256[..12],
                    now.size / 1_000_000
                );
                if check {
                    // What is locked is what stays: only said.
                    if let Some(b) = before {
                        lock.0.insert(key, b.clone());
                    }
                } else {
                    lock.0.insert(key, now);
                }
            }
            Err(why) => {
                bad += 1;
                println!("{repo:<36} {pattern}: {why}");
            }
        }
    }
    if check {
        return Ok(i32::from(bad > 0));
    }
    if bad > 0 && lock.0.len() < models.len() {
        return Err("some model could not be locked: nothing was written".into());
    }
    lock.write(&program.root)?;
    println!(
        "{} model(s) in {}",
        lock.0.len(),
        program.root.join(leash::hub::LOCK).display()
    );
    Ok(0)
}

/// `leash clean [--keep <program>] [--servers yes] [--dry-run yes]`: frees the
/// disk the downloaded models take (gigabytes each). With `--keep`, the models
/// that program names stay. The built model servers go only with
/// `--servers yes`: building one again takes minutes. The next run that needs
/// a model fetches it again.
fn cmd_clean(flags: &HashMap<String, String>) -> Result<i32, String> {
    let yes = |k: &str| {
        flags
            .get(k)
            .is_some_and(|v| !matches!(v.as_str(), "no" | "false" | "off"))
    };
    let dry = yes("dry-run");
    let keep = match flags.get("keep") {
        Some(p) => hub_models(&load(p)?),
        None => vec![],
    };
    let mb = |n: u64| {
        if n >= 1_000_000_000 {
            format!("{:.1} GB", n as f64 / 1e9)
        } else {
            format!("{} MB", n / 1_000_000)
        }
    };
    let verb = if dry { "would remove" } else { "removed" };
    let mut total = 0u64;
    let models = leash::hub::cache();
    for c in leash::hub::clean(&models, &keep, dry)? {
        total += c.bytes;
        println!("{verb} {}  {}", c.path.display(), mb(c.bytes));
    }
    if yes("servers") {
        let servers = leash::server_build::dir();
        for c in leash::hub::clean(&servers, &[], dry)? {
            total += c.bytes;
            println!("{verb} {}  {}", c.path.display(), mb(c.bytes));
        }
    }
    if total == 0 {
        println!("nothing to remove in {}", models.display());
    } else {
        println!(
            "{} {} in all{}",
            if dry { "would free" } else { "freed" },
            mb(total),
            if keep.is_empty() {
                ""
            } else {
                " (the models the program names are kept)"
            }
        );
    }
    Ok(0)
}

/// The folder of what a program keeps between its runs, for the commands that
/// show it: `--runs DIR`; with none, `runs`, or this folder where only it
/// holds something, as after a `leash run .` that names no folder either.
fn kept_in(flags: &HashMap<String, String>) -> &str {
    let there = |d: &str| std::path::Path::new(d).join("board.json").exists();
    match flags.get("runs") {
        Some(d) => d,
        None if !there("runs") && there(".") => ".",
        None => "runs",
    }
}

/// `leash prune <program> [--runs DIR] [--dry-run yes]`: what the policy says
/// of how long journals live (`keep journals`, `redact`), carried out on the
/// journals of finished runs in `--runs` (default `runs`) and the ones the
/// program's evals keep in `.leash`.
fn cmd_prune(path: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let program = load(path)?;
    let rules = leash::retention::Rules::of(&program.file);
    let dry = flags
        .get("dry-run")
        .is_some_and(|v| !matches!(v.as_str(), "no" | "false" | "off"));
    let runs = std::path::PathBuf::from(flags.get("runs").map(String::as_str).unwrap_or("runs"));
    if rules.is_empty() {
        println!("this program's policy says nothing of how long journals live: `keep journals 90d`, `redact emails after 7d`");
        // Versions no journal is on are no one's: they go all the same.
        for p in leash::versions::prune(&runs, Some(&program.plan), false, dry).removed {
            println!(
                "{} version {}",
                if dry { "would remove" } else { "removed" },
                &p[..12]
            );
        }
        return Ok(0);
    }
    let mut seen = 0;
    for dir in [runs.clone(), program.root.join(".leash")] {
        let r = leash::retention::sweep(&dir, &rules, dry);
        for p in &r.deleted {
            println!(
                "{} {}",
                if dry { "would delete" } else { "deleted" },
                p.display()
            );
        }
        for p in &r.redacted {
            println!(
                "{} {}",
                if dry { "would scrub" } else { "scrubbed" },
                p.display()
            );
        }
        for (p, why) in &r.kept {
            println!("kept {}: {why}", p.display());
        }
        seen += r.deleted.len() + r.redacted.len();
    }
    // After the journals: a version goes when no journal is on it.
    let gone = leash::versions::prune(&runs, Some(&program.plan), false, dry);
    for p in &gone.removed {
        println!(
            "{} version {}",
            if dry { "would remove" } else { "removed" },
            &p[..12]
        );
    }
    seen += gone.removed.len();
    // What workflows keep between runs: `keep notes`, `keep carried`, `redact`.
    let board = leash::board::FileBoard(
        std::path::PathBuf::from(flags.get("runs").map(String::as_str).unwrap_or("runs"))
            .join("board.json"),
    );
    if board.0.exists() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let r = leash::keep::sweep(&board, &rules, now, dry)?;
        let (dropped, scrubbed) = (
            r["dropped"].as_u64().unwrap_or(0),
            r["scrubbed"].as_u64().unwrap_or(0),
        );
        if dropped + scrubbed > 0 {
            println!(
                "{} {dropped} note(s) or item(s) kept long enough, and personal data taken out of {scrubbed}",
                if dry { "would drop" } else { "dropped" }
            );
            seen += (dropped + scrubbed) as usize;
        }
    }
    if seen == 0 {
        println!("nothing is old enough");
    }
    Ok(0)
}

/// `leash knowledge <program> lock | check | search SOURCE WORDS`: the files
/// each knowledge source holds, pinned in `knowledge.lock`; and what a source
/// finds for some words, as a task would be given it.
fn cmd_knowledge(path: &str, args: &[String]) -> Result<i32, String> {
    match args {
        [c] if c == "lock" => {
            let program = Program::load_locking(path).map_err(|errs| {
                refused(path, &errs).replace("nothing was run", "nothing was locked")
            })?;
            if !program.file.knowledge.iter().any(|k| k.lock) {
                println!("no knowledge source says `lock`: nothing to pin");
                return Ok(0);
            }
            let file = program.root.join(leash::knowledge::LOCK);
            leash::durable::rewrite(&file, leash::knowledge::lock_text(&program.file).as_bytes())
                .map_err(|e| format!("{}: {e}", file.display()))?;
            for k in program.file.knowledge.iter().filter(|k| k.lock) {
                println!("{}: {} file(s) locked", k.name, k.files.len());
            }
            println!("written to {}", file.display());
            Ok(0)
        }
        [c] if c == "check" => {
            let program = load(path)?;
            for k in &program.file.knowledge {
                match &k.tool {
                    Some(t) => println!("{}: from the tool {t} (untrusted)", k.name),
                    None => println!(
                        "{}: {} file(s), {} passage(s){}",
                        k.name,
                        k.files.len(),
                        leash::knowledge::chunks_of(k).len(),
                        if k.lock { ", locked" } else { "" }
                    ),
                }
            }
            Ok(0)
        }
        [c, source, words @ ..] if c == "search" && !words.is_empty() => {
            let program = load(path)?;
            let k = program
                .file
                .knowledge_of(source)
                .ok_or_else(|| format!("no knowledge source `{source}`"))?;
            if k.tool.is_some() {
                return Err(format!(
                    "`{source}` comes from a tool: it is asked by a run, not from here"
                ));
            }
            let hits = leash::knowledge::search(k, &words.join(" "), 4);
            if hits.is_empty() {
                println!("nothing in `{source}` shares a word with that");
            }
            for h in hits {
                println!(
                    "{:<32} {:>6.3}  {}",
                    h.chunk.id,
                    h.score,
                    leash::expr::short(&h.chunk.text.clone().into(), 80)
                );
            }
            Ok(0)
        }
        _ => Err("usage: leash knowledge <program> lock | check | search SOURCE WORDS".into()),
    }
}

/// `leash fetch [program]`: the program's packages from git, each at the
/// commit its tag or branch names, into `.leash/packages`, and
/// `packages.lock`. Nothing else fetches them.
fn cmd_fetch(path: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let p = std::path::Path::new(path);
    let entry = if p.is_dir() {
        p.join("main.leash")
    } else {
        p.to_path_buf()
    };
    if !entry.is_file() {
        return Err(format!(
            "{path}: no main.leash here: `leash fetch` takes a program, whose main.leash declares its packages"
        ));
    }
    let root = entry
        .real()
        .ok()
        .and_then(|e| e.parent().map(std::path::Path::to_path_buf))
        .ok_or_else(|| format!("{path}: cannot be read"))?;
    let update = flags.get("update").is_some_and(|v| v == "yes");
    // `--key schemas.example.com=SCHEMAS_KEY`: the variable that holds it.
    let mut keys = HashMap::new();
    for one in flags.get("key").iter().flat_map(|k| k.split(',')) {
        let Some((host, var)) = one.trim().split_once('=') else {
            return Err(format!("--key {one}: the host, and the variable that holds its key: `--key schemas.example.com=SCHEMAS_KEY`"));
        };
        let key = std::env::var(var).ok().filter(|v| !v.trim().is_empty());
        let key = key.ok_or_else(|| format!("--key {one}: the variable `{var}` is not set"))?;
        keys.insert(host.to_ascii_lowercase(), key.trim().to_string());
    }
    let done = leash::packages::fetch(&root, &entry, update, &keys)?;
    for l in &done.lines {
        println!("{l}");
    }
    if root.join(leash::packages::LOCK).exists() {
        println!("written to {}", root.join(leash::packages::LOCK).display());
    }
    Ok(0)
}

/// Writes `tools.lock`. A person runs this after reading what each tool's
/// server says of it: the lock is their yes.
/// Somebody signs in to a service, for the calls that act on their account.
fn cmd_connect(path: &str, set: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let program = load(path)?;
    let Some(whose) = flags.get("for") else {
        return Err(format!(
            "say whose account it is, as the program names them: `leash connect {path} {set} --for u-7`"
        ));
    };
    let port = match flags.get("port") {
        None => leash::connect::PORT,
        Some(p) => p
            .parse()
            .map_err(|_| format!("--port takes a number, not `{p}`"))?,
    };
    let runs = std::path::Path::new(flags.get("runs").map_or("runs", String::as_str));
    leash::connect::sign_in(&program, set, whose, runs, port, &|url| {
        println!("To sign {whose} in to `{set}`, open this address in a browser of this machine:\n\n  {url}\n");
    })?;
    println!("{whose} is signed in to `{set}`");
    Ok(0)
}

/// Who asks the servers for their tools: the program, and, of those whose
/// calls act on people's own accounts, the person `--for` names.
fn asks_for(program: &Program, flags: &HashMap<String, String>) -> leash::live::LiveHost {
    let mut host = leash::live::LiveHost::new(&program.file);
    if let Some(whose) = flags.get("for") {
        let runs = flags.get("runs").map_or("runs", String::as_str);
        host.for_person(whose, std::path::Path::new(runs));
    }
    host
}

fn cmd_tools_lock(program: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let program = Program::load_locking(program)
        .map_err(|errs| refused(program, &errs).replace("nothing was run", "nothing was locked"))?;
    let seen = leash::tools_lock::lock_as(&program, &mut asks_for(&program, flags))?;
    if seen.is_empty() {
        println!("no tool of an MCP server to lock (an api's tools are the program's own words)");
        return Ok(0);
    }
    for s in &seen {
        let what = match &s.locked {
            Some(old) if old == &s.sha => "unchanged",
            Some(_) => "CHANGED, now locked as it is",
            None => "locked",
        };
        println!("{:<28} {}  {what}", s.full, &s.sha[..12]);
        println!(
            "    the server says: {}",
            leash::expr::short(&s.description.clone().into(), 200)
        );
    }
    println!(
        "{} tool(s) in {}",
        seen.len(),
        program.root.join(leash::tools_lock::FILE).display()
    );
    Ok(0)
}

/// A packaged MCP server added to a program as a set of tools.
fn cmd_tools_add(
    program: &str,
    package: &str,
    flags: &HashMap<String, String>,
) -> Result<i32, String> {
    let from = flags
        .get("from")
        .cloned()
        .or_else(|| package.starts_with('@').then(|| "npm".to_string()))
        .or_else(|| {
            let doc = ["http://", "https://"].iter().any(|s| package.starts_with(s))
                || [".json", ".yaml", ".yml"].iter().any(|s| package.ends_with(s));
            match package.ends_with(".proto") {
                true => Some("proto".to_string()),
                false => doc.then(|| "openapi".to_string()),
            }
        })
        .ok_or("say where it is from: --from npm, --from pypi or --from crates for a packaged MCP server, --from openapi for a service that has an OpenAPI document, --from proto for one that speaks gRPC and has a `.proto`")?;
    let is_proto = package.ends_with(".proto");
    if is_proto != (from == "proto") && matches!(from.as_str(), "openapi" | "proto") {
        return Err(match is_proto {
            true => format!("{package} says what a gRPC service does: --from proto"),
            false => format!("--from proto reads a `.proto`, and {package} is none"),
        });
    }
    if from == "openapi" || from == "proto" {
        return cmd_tools_add_openapi(program, package, flags);
    }
    if flags.contains_key("only") {
        return Err("--only goes with --from openapi and --from proto: the tools of an MCP server are chosen in the `use` that is written".into());
    }
    let registry = leash::tools_add::Registry::named(&from)
        .ok_or_else(|| format!("--from {from}: npm, pypi, crates, openapi or proto"))?;
    let a = leash::tools_add::add(
        std::path::Path::new(program),
        registry,
        package,
        flags.get("as").map(String::as_str),
        flags.get("version").map(String::as_str),
    )?;
    print!("{}", a.block);
    println!(
        "\nadded `tools {}` to {}/main.leash: {} {} {} ({} tool(s)).",
        a.set,
        program.trim_end_matches('/'),
        a.command,
        a.args.join(" "),
        a.version,
        a.tools.len()
    );
    if let Some(i) = &a.install {
        println!(
            "This machine runs the program the crate installs: `{i}` puts that version in place."
        );
    }
    println!("Keep the tools the program needs in `use`, offer them to a task, then `leash tools lock {program}`.");
    Ok(0)
}

/// A service as its OpenAPI document describes it, in a file of the program.
fn cmd_tools_add_openapi(
    program: &str,
    document: &str,
    flags: &HashMap<String, String>,
) -> Result<i32, String> {
    if flags.contains_key("version") {
        return Err("--version is for a package: a document says its own".into());
    }
    let only: Vec<String> = (flags.get("only").into_iter())
        .flat_map(|o| o.split(','))
        .map(|w| w.trim().to_string())
        .filter(|w| !w.is_empty())
        .collect();
    let sound = Program::load(program).is_ok();
    let w = leash::openapi::add(
        std::path::Path::new(program),
        document,
        flags.get("as").map(String::as_str),
        &only,
    )?;
    let dir = program.trim_end_matches('/');
    println!(
        "wrote {dir}/{}.leash: `api {}` with {} tool(s)\n  {}",
        w.set,
        w.set,
        w.tools.len(),
        w.tools.join(", ")
    );
    for (name, at) in &w.others {
        println!("Some of them are at another address, by the document: `api {name}` at {at}, with the same key.");
    }
    for l in &w.left_out {
        println!("not written: {l}");
    }
    if !w.keys.is_empty() {
        println!(
            "It needs {}: in the environment, or in a `.env` file beside the program.",
            w.keys.join(", ")
        );
    }
    println!("Read it, keep the tools the program needs, and `call` them or offer them to a task.");
    // A program that passed still does, or it is said here why not.
    if sound {
        load(program)?;
    }
    Ok(0)
}

fn cmd_tools_check(program: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let program = load(program)?;
    let seen = leash::tools_lock::look(&program.file, &mut asks_for(&program, flags))?;
    let mut bad = 0;
    // With no lock there is still what the program says of its tools.
    if program.file.lock.is_none() {
        println!("no tools.lock: nothing is locked (`leash tools lock` writes it)");
        for s in &seen {
            if let Some(why) = &s.problem {
                println!("{:<28} {why}", s.full);
            }
        }
        return Ok(1);
    }
    for s in &seen {
        let state = match (&s.problem, &s.locked) {
            (Some(p), _) => {
                bad += 1;
                p.clone()
            }
            (None, Some(l)) if l == &s.sha => "as locked".to_string(),
            (None, Some(_)) => {
                bad += 1;
                format!(
                    "CHANGED since it was locked. The server now says: {}",
                    leash::expr::short(&s.description.clone().into(), 200)
                )
            }
            (None, None) => {
                bad += 1;
                match leash::tools_lock::is_new(&program.file, s) {
                    true => "NEW on its server: offered to nobody until it is locked".to_string(),
                    false => "NOT LOCKED: let in after the lock was written".to_string(),
                }
            }
        };
        println!("{:<28} {state}", s.full);
    }
    Ok(if bad == 0 { 0 } else { 1 })
}

/// The name a trace's spans come under: `--service`, or what an OpenTelemetry
/// exporter reads.
/// Where the traces of runs go: each `--trace URL`, or the addresses of the
/// variable `LEASH_TRACE`, with spaces between, where the command line says
/// nothing; `--trace no` sends none.
fn trace_to(flags: &HashMap<String, String>) -> Vec<String> {
    let own = || std::env::var("LEASH_TRACE").ok();
    let to = flags.get("trace").cloned().or_else(own).unwrap_or_default();
    let mut all: Vec<String> = vec![];
    for one in to.split(['\u{1f}', ' ']).map(str::trim) {
        if !matches!(one, "" | "no") && !all.iter().any(|o| o == one) {
            all.push(one.to_string());
        }
    }
    all
}

fn trace_service(flags: &HashMap<String, String>) -> String {
    let own = std::env::var("OTEL_SERVICE_NAME").ok();
    let own = own.filter(|v| !v.is_empty());
    flags
        .get("service")
        .cloned()
        .or(own)
        .unwrap_or("leash".into())
}

/// `--trace-words yes`: what the models and the tools said goes too.
fn trace_words(flags: &HashMap<String, String>) -> Result<bool, String> {
    match flags.get("trace-words").map(String::as_str) {
        None | Some("no") => Ok(false),
        Some("yes") => Ok(true),
        Some(other) => Err(format!(
            "--trace-words takes `yes` or `no`, not `{other}`: whether what the models and the tools said is sent too"
        )),
    }
}

/// `--trace-events yes`: what begins, happens and ends goes too, as it does.
/// The second: `pieces`, the pieces of the models' answers with it.
fn trace_events(flags: &HashMap<String, String>) -> Result<(bool, bool), String> {
    match flags.get("trace-events").map(String::as_str) {
        None | Some("no") => Ok((false, false)),
        Some("yes") => Ok((true, false)),
        Some("pieces") => Ok((true, true)),
        Some(other) => Err(format!(
            "--trace-events takes `yes`, `pieces` or `no`, not `{other}`: whether each step's beginning, what happens in it and its end are sent too, as log records; and with `pieces`, each piece of a model's answer as it is written"
        )),
    }
}

/// Keeps every piece of the models' answers for a trace to tell: beside the
/// journal, or in this process where the run has none.
fn kept_pieces(journal: &Option<String>) -> leash::host::Sink {
    match journal {
        Some(j) => leash::aloud::writer(j, |_| true),
        None => leash::trace_out::keep_here(),
    }
}

/// A run as OpenTelemetry spans: printed, written to a file, or sent to a collector.
fn cmd_trace(journal: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let events = events_of(journal)?;
    let (service, words) = (trace_service(flags), trace_words(flags)?);
    let mut trace = leash::trace::otlp_with(&events, &service, words)?;
    let logs = match trace_events(flags)? {
        (true, pieces) => {
            let kept = pieces.then(|| leash::journal::text(format!("{journal}.stream")).ok());
            let kept = kept.flatten().unwrap_or_default();
            let of = |l: &str| serde_json::from_str::<Value>(l).ok();
            let pieces: Vec<Value> = kept.lines().filter_map(of).collect();
            let told = leash::trace::logs_and(&events, &pieces, &service, words)?;
            Some(told)
        }
        _ => None,
    };
    for (nth, to) in (flags.get("to").iter())
        .flat_map(|t| t.split('\u{1f}'))
        .enumerate()
    {
        leash::trace::send(&trace, to, nth)?;
        let n = trace["resourceSpans"][0]["scopeSpans"][0]["spans"]
            .as_array()
            .map_or(0, |s| s.len());
        println!("{n} span(s) sent to {to}");
        if let Some(logs) = &logs {
            leash::trace::send(logs, to, nth)?;
            let all = &logs["resourceLogs"][0]["scopeLogs"][0]["logRecords"];
            let n = all.as_array().map_or(0, |s| s.len());
            println!("{n} event(s) sent to {to}");
        }
    }
    if let Some(mut logs) = logs {
        trace["resourceLogs"] = logs["resourceLogs"].take();
    }
    match flags.get("out") {
        Some(file) => std::fs::write(
            file,
            serde_json::to_string_pretty(&trace).map_err(|e| e.to_string())?,
        )
        .map_err(|e| format!("{file}: {e}"))?,
        None if !flags.contains_key("to") => {
            println!(
                "{}",
                serde_json::to_string_pretty(&trace).map_err(|e| e.to_string())?
            )
        }
        None => {}
    }
    Ok(0)
}

fn cmd_history(journal: &str) -> Result<i32, String> {
    tell_unread(journal);
    for p in leash::travel::history(journal)? {
        println!(
            "{:>5}  {:<14} {:<15} {:<28} {}",
            p.n,
            p.addr,
            p.kind,
            p.path,
            p.what.replace('\n', " ")
        );
    }
    println!("\n`leash fork <program> {journal} --to NEW.jsonl --at N` goes back to the run as it stood after event N, and `--before STEP` to before that step.");
    Ok(0)
}

fn cmd_fork(path: &str, journal: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let program = load(path)?;
    let to = flags
        .get("to")
        .ok_or("say where the new run is written: --to NEW.jsonl")?;
    let at = match flags.get("at") {
        Some(n) => Some(n.parse::<usize>().map_err(|_| {
            format!("--at takes the number of an event (see `leash history`), not `{n}`")
        })?),
        None => None,
    };
    let mut set = vec![];
    for s in flags.get("set").into_iter().flat_map(|s| s.split('\u{1f}')) {
        let (name, v) = s.split_once('=').ok_or(
            "--set takes STEP=JSON, like --set draft='\"a new note\"', or an input of the run",
        )?;
        let v: Value = serde_json::from_str(v).unwrap_or(Value::String(v.to_string()));
        set.push((name.trim().to_string(), v));
    }
    let mut back = leash::travel::Back {
        of: None,
        at,
        before: flags.get("before").cloned(),
        failed: flag_on(flags, "failed"),
        set,
    };
    let by = flags.get("as").map(String::as_str).unwrap_or("owner");
    // A run forked is on the version it was on: it is read on it, and the
    // fork carries it along.
    let on = leash::versions::on(&program, journal)?;
    let there = on.as_ref().unwrap_or(&program);
    let instead = flag_on(flags, "instead");
    let (old, new) = (std::path::Path::new(journal), std::path::Path::new(to));
    if instead && old.parent() != new.parent() {
        return Err(format!(
            "--instead: the new run goes on in the place of this one, beside it: --to {}",
            old.with_file_name(new.file_name().unwrap_or_default())
                .display()
        ));
    }
    let told = match instead {
        true => leash::travel::told(journal)?,
        false => None,
    };
    let stem = |p: &std::path::Path| p.file_stem().map(|s| s.to_string_lossy().to_string());
    let (old, new) = (stem(old).unwrap_or_default(), stem(new).unwrap_or_default());
    let mut may = |kept: &[Value], at: usize| {
        if !instead {
            return Ok(());
        }
        if let Some(was) = told.as_ref().filter(|t| t.at != at || t.run != new) {
            return Err(format!(
                "this run ended for `{0}` to go on from event {1} of it, and that one was not written: ask for it again, with --to {0}.jsonl --at {1}",
                was.run, was.at
            ));
        }
        if told.is_none() || leash::status(journal)?["state"] != "cancelled" {
            let reason = flags.get("reason").map(String::as_str);
            let said = leash::host::Stopped {
                by: by.to_string(),
                reason: reason.unwrap_or(leash::travel::GOES_ON).to_string(),
                next: Some(leash::travel::next(&new, kept, at)),
                from: None,
            };
            leash::stop_for(&program, journal, &said)?;
            let s = wind_up_here(&program, path, journal, flags)?;
            if s["state"] != "cancelled" {
                return Err(format!("{journal} is being played elsewhere, and was told to stop: ask again once it has"));
            }
        }
        let first = &kept[0]["data"];
        let dir = std::path::Path::new(journal).parent();
        let dir = dir.map_or_else(std::path::PathBuf::new, |d| d.to_path_buf());
        let wf = first["workflow"].as_str().unwrap_or("");
        let held = leash::others::held_by(&program.file, wf, &first["inputs"], &dir, &old)?;
        match held {
            Some(place) => place.hand_over(&old, &new, leash::inbox::now_ms()),
            None => Ok(()),
        }
    };
    // Asked for again: the same run, under the same name.
    back.of = told.as_ref().map(|t| t.of);
    let id = told.as_ref().map(|t| t.id.as_str());
    let id = id.filter(|i| !i.is_empty());
    let f = leash::travel::fork_if(&there.file, journal, to, &back, by, id, &mut may)?;
    if on.is_some() {
        leash::versions::carry(journal, to)?;
    }
    match f.again.is_empty() {
        true => println!(
            "{to}: a new run, {} event(s) of {journal} kept, {} to be played again",
            f.kept, f.dropped
        ),
        false => println!(
            "{to}: a new run that goes on from what failed in {journal}; tried again: {}",
            f.again.join(", ")
        ),
    }
    for (name, was) in f.changed {
        match was.is_null() {
            // A `let` leaves no record of what it gave.
            true => println!("{name} is what you gave, from here on"),
            false => println!("{name} was {}", leash::expr::short(&was, 120)),
        }
    }
    if instead {
        println!("{journal} has ended: the new run goes on in its place");
        for left in f
            .stands
            .into_iter()
            .chain(leash::travel::not_undone(journal))
        {
            eprintln!("{journal}: not undone: {left}");
        }
    }
    // As the role the run was begun by: it goes on as that one, whoever forks.
    let first = leash::journal::text(to).unwrap_or_default();
    let first = first.lines().next().map(serde_json::from_str::<Value>);
    let its = first.and_then(|e| e.ok()?["data"]["by"].as_str().map(String::from));
    let its = its.as_deref().unwrap_or(by);
    println!("play it on with: leash run {path} --journal {to} --as {its}");
    Ok(0)
}

fn cmd_migrate(
    program: &str,
    journal: &str,
    flags: &HashMap<String, String>,
) -> Result<i32, String> {
    let program = load(program)?;
    let by = flags.get("as").map(String::as_str).unwrap_or("");
    let dry = flags
        .get("dry-run")
        .is_some_and(|v| !matches!(v.as_str(), "no" | "false" | "off"));
    match leash::migrate::migrate_by(&program, journal, by, dry) {
        Ok(summary) => {
            println!("{summary}");
            Ok(0)
        }
        Err(problems) => Err(format!(
            "this run cannot be carried over:\n  {}\nIt finishes on the version it began on.",
            problems.join("\n  ")
        )),
    }
}

/// `leash versions <program> [--runs DIR]`: the versions of the program that
/// the journals in DIR (default `runs`) are on, with how many runs each has.
fn cmd_versions(path: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let program = load(path)?;
    let runs = std::path::PathBuf::from(flags.get("runs").map(String::as_str).unwrap_or("runs"));
    let rows = leash::versions::list(&runs, Some(&program.plan));
    if rows.is_empty() {
        println!(
            "no version of this program has a run in {}: a version is kept when a run is played on it",
            runs.display()
        );
        return Ok(0);
    }
    for r in &rows {
        let kept = match r.kept_at {
            Some(ms) => chrono::DateTime::from_timestamp_millis(ms as i64)
                .map(|t| t.format("kept %Y-%m-%d %H:%M UTC").to_string())
                .unwrap_or_default(),
            None => "not kept (it began on a Leash that kept none)".to_string(),
        };
        let note = if r.newest {
            "newest: new runs begin here"
        } else if r.idle() && r.ended.is_empty() {
            "no run: can be pruned"
        } else if r.idle() {
            "no run under way: can be pruned with --ended yes"
        } else {
            "runs finish here"
        };
        println!(
            "{}  {} live, {} ended  {kept}  {note}",
            &r.plan[..12],
            r.live.len(),
            r.ended.len()
        );
        for id in &r.live {
            println!("    {id}");
        }
    }
    Ok(0)
}

fn flag_on(flags: &HashMap<String, String>, name: &str) -> bool {
    flags
        .get(name)
        .is_some_and(|v| !matches!(v.as_str(), "no" | "false" | "off"))
}

/// `leash versions plan <program> [--runs DIR] [--json yes] [--check yes]`:
/// what deploying this program would do to the runs that wait on earlier
/// versions, before it is deployed. Writes nothing.
fn cmd_versions_plan(path: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let program = load(path)?;
    let runs = std::path::PathBuf::from(flags.get("runs").map(String::as_str).unwrap_or("runs"));
    let verdicts = leash::deploy::survey(&program, &runs);
    let movable = verdicts
        .iter()
        .filter(|v| matches!(v.state, leash::deploy::State::Movable(_)))
        .count();
    let stranded = verdicts.len() - movable;
    let left = leash::deploy::left_behind(&verdicts);
    if flag_on(flags, "json") {
        println!(
            "{}",
            serde_json::json!({
                "plan": program.plan,
                "policy": leash::deploy::general(&program.file).word(),
                "runs": verdicts.iter().map(|v| v.json()).collect::<Vec<_>>(),
                "can_move": movable, "would_stay": stranded, "left_behind": left,
            })
        );
        return Ok(if flag_on(flags, "check") && left > 0 {
            1
        } else {
            0
        });
    }
    println!(
        "version {} (policy: migrate waiting runs {})",
        &program.plan[..12],
        leash::deploy::general(&program.file).word()
    );
    if verdicts.is_empty() {
        println!(
            "no run waits on an earlier version in {}: nothing to move",
            runs.display()
        );
        return Ok(0);
    }
    println!(
        "{} run(s) not ended are on an earlier version: {movable} can move, {stranded} would stay",
        verdicts.len()
    );
    for v in &verdicts {
        match &v.state {
            leash::deploy::State::Movable(p) => {
                let what = match v.mode {
                    leash::deploy::Mode::Auto => "moved when the server starts",
                    leash::deploy::Mode::Ask => {
                        "proposed to the owner (`leash versions migrate --approve yes`)"
                    }
                    leash::deploy::Mode::Never => {
                        "left as it is by the policy (`never`); the owner can still approve it"
                    }
                };
                println!(
                    "  can move  {} ({}, from {}): {} step(s) compared, waiting at {}; {what}",
                    v.run,
                    v.workflow,
                    &v.from[..12.min(v.from.len())],
                    p.compared.len(),
                    p.waiting.join(", ")
                );
            }
            leash::deploy::State::Stays(why) => {
                println!(
                    "  stays     {} ({}, from {}):",
                    v.run,
                    v.workflow,
                    &v.from[..12.min(v.from.len())]
                );
                for w in why {
                    println!("              {w}");
                }
            }
        }
    }
    if flag_on(flags, "check") && left > 0 {
        eprintln!("{left} run(s) would finish on an earlier version");
        return Ok(1);
    }
    Ok(0)
}

/// `leash versions migrate <program> [--runs DIR] [--dry-run yes] [--approve
/// yes] [--run ID] [--as WHO]`.
fn cmd_versions_migrate(path: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let program = load(path)?;
    let runs = std::path::PathBuf::from(flags.get("runs").map(String::as_str).unwrap_or("runs"));
    let dry = flag_on(flags, "dry-run");
    let approve = flag_on(flags, "approve");
    let opts = leash::deploy::Options {
        auto: true,
        approve_all: approve,
        only: flags.get("run").cloned(),
        dry,
        by: flags.get("as").cloned().unwrap_or_else(|| "owner".into()),
        check: flags.contains_key("as"),
        deployment: Some(program.plan.clone()),
    };
    let pass = leash::deploy::pass(&program, &runs, &opts);
    for (run, p) in &pass.moved {
        println!(
            "{} {run}: {}",
            if dry { "would move" } else { "moved" },
            p.summary()
        );
    }
    for v in &pass.proposed {
        println!(
            "can move, waits for the owner ({} policy): {} ({}): --approve yes, or --run {}",
            v.mode.word(),
            v.run,
            v.workflow,
            v.run
        );
    }
    for v in &pass.stayed {
        if let leash::deploy::State::Stays(why) = &v.state {
            println!(
                "stays on version {}: {} ({}): {}",
                &v.from[..12.min(v.from.len())],
                v.run,
                v.workflow,
                why.join("; ")
            );
        }
    }
    if pass.moved.is_empty() && pass.proposed.is_empty() && pass.stayed.is_empty() {
        println!("no run waits on an earlier version: nothing to move");
    }
    if !dry && !pass.moved.is_empty() {
        for p in leash::versions::prune(&runs, Some(&program.plan), false, false).removed {
            println!("removed version {}: no run is on it any more", &p[..12]);
        }
    }
    Ok(0)
}

/// `leash versions prune <program> [--runs DIR] [--dry-run yes] [--ended yes]`.
fn cmd_versions_prune(path: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let program = load(path)?;
    let on = |name: &str| {
        flags
            .get(name)
            .is_some_and(|v| !matches!(v.as_str(), "no" | "false" | "off"))
    };
    let runs = std::path::PathBuf::from(flags.get("runs").map(String::as_str).unwrap_or("runs"));
    let r = leash::versions::prune(&runs, Some(&program.plan), on("ended"), on("dry-run"));
    for p in &r.removed {
        println!(
            "{} version {}",
            if on("dry-run") {
                "would remove"
            } else {
                "removed"
            },
            &p[..12]
        );
    }
    for (p, why) in &r.kept {
        println!("kept version {}: {why}", &p[..12]);
    }
    if r.removed.is_empty() {
        println!("no version is unneeded");
    }
    Ok(0)
}

/// What began a run, in a line: a signal, a spawn, a schedule.
fn origin_line(o: &serde_json::Map<String, Value>) -> String {
    let text = |k: &str| o.get(k).and_then(|v| v.as_str()).unwrap_or("");
    if o.keys().all(|k| k == "trace") {
        return "a call of the application".to_string();
    }
    if o.contains_key("schedule") {
        return format!("schedule {} ({})", text("schedule"), text("at"));
    }
    if o.contains_key("ready") {
        return format!("work ready in {}", text("ready"));
    }
    if o.contains_key("endpoint") {
        // How it was asked for there, where it was not a plain request.
        let by = match (o.get("mcp"), o.get("a2a")) {
            (Some(m), _) => match m["client"].as_str() {
                Some(client) => format!(", over MCP ({client})"),
                None => ", over MCP".to_string(),
            },
            (_, Some(_)) => ", by another agent (A2A)".to_string(),
            _ => String::new(),
        };
        return format!("a call of the endpoint {}{by}", text("endpoint"));
    }
    if let Some(nth) = o.get("again").and_then(|v| v.as_u64()) {
        let first = match text("first") == text("run") {
            true => String::new(),
            false => format!(", run {nth} of those that go on from {}", text("first")),
        };
        return format!("`begin again`, in the place of run {}{first}", text("run"));
    }
    if o.contains_key("when") {
        let by = match text("run") {
            "" => String::new(),
            run => format!(", by run {run}"),
        };
        return format!("{}{by}", text("when"));
    }
    let what = if o.contains_key("signal") {
        format!("signal {}", text("signal"))
    } else {
        "spawn".to_string()
    };
    // Said by a run of another member of the workspace.
    if o.contains_key("member") {
        return format!(
            "{what}, from member {} (run {} at step {})",
            text("member"),
            text("run"),
            text("step")
        );
    }
    if o.contains_key("webhook") {
        format!(
            "{what}, from webhook {} ({})",
            text("webhook"),
            text("event")
        )
    } else if o.contains_key("events") {
        format!("{what}, from events {} ({})", text("events"), text("event"))
    } else if text("from") == "outside" {
        format!("{what}, from outside (said by {})", text("by"))
    } else if text("from") == "gather" {
        // A batch: the signals gathered over a window, said by whoever
        // said each.
        let when = |k: &str| {
            o.get(k)
                .and_then(|v| v.as_u64())
                .and_then(|ms| chrono::DateTime::from_timestamp_millis(ms as i64))
                .map(|t| t.format("%Y-%m-%d %H:%M:%S UTC").to_string())
        };
        let span = match (when("first"), when("last")) {
            (Some(a), Some(b)) if a != b => format!(", from {a} to {b}"),
            (Some(a), _) => format!(", at {a}"),
            _ => String::new(),
        };
        let enough = match text("until") {
            "" => String::new(),
            src => format!(", enough for `{src}`"),
        };
        format!(
            "{what}, gathered: {} signal(s){span}{enough}",
            o.get("gathered").and_then(|v| v.as_u64()).unwrap_or(0)
        )
    } else if text("from") == "joined" {
        let ids: Vec<&str> = (o.get("signals").and_then(|s| s.as_array()))
            .into_iter()
            .flatten()
            .filter_map(|s| s["id"].as_str())
            .collect();
        format!("{what} ({})", ids.join(", "))
    } else {
        format!("{what}, from run {} at step {}", text("run"), text("step"))
    }
}

/// Begins a run as a process of its own, beside the journals in `runs`: what
/// a spawn, a signal and a gathered batch do on the command line. A run whose
/// journal already holds its first line is begun already.
fn begin_process(
    program: &str,
    runs: &std::path::Path,
    env_file: Option<&String>,
    req: &leash::runtime::Spawn,
) -> Result<(), String> {
    let journal = runs.join(format!("{}.jsonl", req.id));
    if leash::journal::begun(&journal) {
        return Ok(());
    }
    // The journal is made here, before the process that plays it starts:
    // a second look a moment later (the same signal said again) finds it,
    // and begins nothing more. An empty one left by a process that died
    // before its first line is begun again.
    let fresh = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&journal)
        .is_ok();
    let stale = !fresh
        && std::fs::metadata(&journal)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > std::time::Duration::from_secs(60));
    if !fresh && !stale {
        return Ok(());
    }
    let mut args = vec![
        "run".to_string(),
        program.to_string(),
        "--workflow".into(),
        req.workflow.clone(),
        "--as".into(),
        req.role.clone(),
        "--input".into(),
        req.inputs.to_string(),
        "--journal".into(),
        journal.to_string_lossy().to_string(),
        "--origin".into(),
        req.origin.to_string(),
    ];
    if let Some(f) = env_file {
        args.extend(["--env-file".to_string(), f.clone()]);
    }
    promised(runs, req, &args)?;
    println!(
        "began {} as {}: {}",
        req.workflow,
        req.role,
        journal.display()
    );
    Ok(())
}

/// Plays a parked run again, in a process of its own: `leash run <program>
/// --journal <journal>` goes on from its journal.
fn wake(journal: &std::path::Path, program: &str, env_file: Option<&String>) -> Result<(), String> {
    let mut args = vec![
        "run".to_string(),
        program.to_string(),
        "--journal".into(),
        journal.to_string_lossy().to_string(),
    ];
    if let Some(f) = env_file {
        args.extend(["--env-file".to_string(), f.clone()]);
    }
    detached(&args, &journal.with_extension("wake.log").to_string_lossy()).map(|_| ())
}

/// The run kept here has ended: those beside it that wait for that (`wait
/// until !archive.status(id).alive`) go on, each in a process of its own.
fn tell_who_waits(file: &leash::ast::File, journal: &str, program: &str, env: Option<&String>) {
    for waiting in leash::until::waiting_for_run(file, std::path::Path::new(journal)) {
        if let Err(m) = wake(&waiting, program, env) {
            eprintln!("{}: not gone on with: {m}", waiting.display());
        }
    }
}

/// How a `spawn` step of a run played by this command begins: a process of its
/// own, cut loose from this one, on a journal beside the run's.
fn begins(
    beside: std::path::PathBuf,
    program: String,
    env_file: Option<String>,
    model: Option<String>,
) -> impl Fn(&leash::runtime::Spawn) -> Result<(), String> + Send + Sync {
    move |req| {
        let journal = beside.join(format!("{}.jsonl", req.id));
        // Made here, so that the run has from this moment what is said to it:
        // its process takes a while to begin.
        let _ = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&journal);
        let mut args = vec![
            "run".to_string(),
            program.clone(),
            "--workflow".into(),
            req.workflow.clone(),
            "--as".into(),
            req.role.clone(),
            "--input".into(),
            req.inputs.to_string(),
            "--journal".into(),
            journal.to_string_lossy().to_string(),
        ];
        if req.context.as_object().is_some_and(|c| !c.is_empty()) {
            args.extend(["--context".to_string(), req.context.to_string()]);
        }
        args.extend(["--origin".to_string(), req.origin.to_string()]);
        if let Some(f) = &env_file {
            args.extend(["--env-file".to_string(), f.clone()]);
        }
        if let Some(m) = &model {
            args.extend(["--model".to_string(), m.clone()]);
        }
        promised(&beside, req, &args)
    }
}

/// Begins a run in a process of its own. What it is begun with is on the disk
/// first: if the machine stops before the run has a line of its own, it is
/// begun by whoever looks next (`begin_left`, or a server of the folder).
fn promised(
    dir: &std::path::Path,
    req: &leash::runtime::Spawn,
    args: &[String],
) -> Result<(), String> {
    leash::others::accept(dir, req, leash::inbox::now_ms())?;
    let log = dir.join(format!("{}.log", req.id));
    match detached(args, &log.to_string_lossy()) {
        Ok(pid) => leash::others::handed_to(dir, &req.id, pid),
        Err(m) => {
            leash::others::no_longer_left(dir, &req.id);
            return Err(m);
        }
    }
    Ok(())
}

/// The runs of the folder that another run, a signal or a schedule was to
/// begin, and that have not begun because the machine stopped.
fn begin_left(
    program: &Program,
    path: &str,
    dir: &std::path::Path,
    env: Option<&String>,
    but: Option<&String>,
) {
    let but = but.map(std::path::Path::new);
    let left = leash::others::left(&program.file, dir, but);
    if left.is_empty() {
        return;
    }
    let begin = begins(dir.to_path_buf(), path.to_string(), env.cloned(), None);
    for run in left {
        match begin(&run) {
            Ok(()) => eprintln!(
                "leash: run {} ({}) had been promised and never began: begun now",
                run.id, run.workflow
            ),
            Err(m) => eprintln!("leash: run {}: {m}", run.id),
        }
    }
}

/// `leash emit <program> <signal>`: says from outside that something
/// happened. The signal is kept in `runs/signals/` first, so that nothing
/// that goes wrong after loses it. Every workflow that listens begins a run
/// of its own (or gathers it), and every run that waits for it is woken.
/// `--id` is the sender's own name for the event: the same id is one signal.
/// A journal named with `--tenant` must be that tenant's: a run of another
/// tenant is not shown, answered or stopped through it.
fn tenant_guard(journal: &str, flags: &HashMap<String, String>) -> Result<(), String> {
    if let Some(t) = flags.get("tenant") {
        let place = leash::tenant::of_journal(journal);
        if &place != t {
            return Err(format!(
                "{journal} is not a run of tenant `{t}` (it is in the folder of tenant `{place}`)"
            ));
        }
    }
    Ok(())
}

/// Every `tenants/*.json` held to the program's `tenant` declaration: the
/// ids and what is wrong with each.
fn tenant_profiles(program: &Program) -> Vec<(String, Result<Value, String>)> {
    leash::tenant::profile_ids(&program.file)
        .into_iter()
        .map(|id| {
            let r = leash::tenant::from_file(&program.file, &id);
            (id, r)
        })
        .collect()
}

/// `leash tenants <program> [list | show ID | check] [--runs DIR]`.
fn cmd_tenants(words: &[String], flags: &HashMap<String, String>) -> Result<i32, String> {
    let program = load(&words[0])?;
    let runs = std::path::PathBuf::from(flags.get("runs").map(String::as_str).unwrap_or("runs"));
    let json = flags.get("format").is_some_and(|f| f == "json");
    let now = leash::inbox::now_ms();
    let what = words.get(1).map(String::as_str).unwrap_or("list");
    let decl = program.file.tenant.as_ref();
    match (what, words.get(2)) {
        ("check", None) => {
            let Some(decl) = decl else {
                println!("the program declares no `tenant`: there is no profile to check");
                return Ok(0);
            };
            let all = tenant_profiles(&program);
            let mut bad = 0;
            for (id, r) in &all {
                match r {
                    Ok(_) => println!("ok: tenant `{id}`"),
                    Err(m) => {
                        bad += 1;
                        println!("{m}");
                    }
                }
            }
            if all.is_empty() {
                println!(
                    "no profile file in {}: tenants of `tenant {}` are given by {}",
                    leash::tenant::profiles_dir(&program.file).display(),
                    decl.name,
                    decl.tool
                        .as_deref()
                        .map(|t| format!("the tool `{t}`"))
                        .unwrap_or_else(|| "a file `tenants/ID.json` each".into())
                );
            }
            Ok(if bad > 0 { 1 } else { 0 })
        }
        ("list", None) => {
            let mut ids = leash::tenant::ids(&runs);
            ids.extend(leash::tenant::profile_ids(&program.file));
            ids.sort();
            ids.dedup();
            let rows: Vec<Value> = ids
                .iter()
                .map(|id| {
                    let dir = leash::tenant::dir_of(&runs, id).unwrap_or_else(|_| runs.clone());
                    leash::tenant::summary(&program.file, id, &dir, now, false)
                })
                .collect();
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({"tenants": rows}))
                        .map_err(|e| e.to_string())?
                );
                return Ok(0);
            }
            for r in &rows {
                let profile = match &r["profile"] {
                    Value::Null => String::new(),
                    p if p["ok"] == true => "  profile ok".to_string(),
                    p if p["ok"] == false && r["id"] == "default" => {
                        "  profile: none (the default tenant: runs that name no tenant)".to_string()
                    }
                    p if p["ok"] == false => "  profile: WRONG".to_string(),
                    p => format!("  profile {}", p["from"].as_str().unwrap_or("")),
                };
                println!(
                    "{}  runs {}{profile}",
                    r["id"].as_str().unwrap_or(""),
                    r["runs"]["total"]
                );
            }
            if rows.len() == 1 && decl.is_none() {
                println!("(only the default tenant: no `--tenant`, no tenant folder)");
            }
            Ok(0)
        }
        ("show", Some(id)) => {
            leash::tenant::check(id)?;
            let dir = leash::tenant::dir_of(&runs, id)?;
            let known = id == "default"
                || dir.is_dir()
                || leash::tenant::profile_ids(&program.file)
                    .iter()
                    .any(|p| p == id);
            if !known {
                return Err(format!(
                    "no tenant `{id}` (no folder {}, no profile file)",
                    dir.display()
                ));
            }
            let sum = leash::tenant::summary(&program.file, id, &dir, now, false);
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&sum).map_err(|e| e.to_string())?
                );
                return Ok(0);
            }
            print!("{}", tenant_text(&sum));
            Ok(0)
        }
        // A tenant's own token for `leash serve`, shown once: the runs
        // folder is the one the server is given (`.access` in it).
        ("token", Some(id)) => {
            let made = leash::access::issue(&runs, id, flags.get("label").map(String::as_str), now)?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&made).map_err(|e| e.to_string())?
                );
            } else {
                println!("{}", made["token"].as_str().unwrap_or(""));
                eprintln!(
                    "leash: token {} for tenant `{id}`: it opens /tenants/{id}/... and nothing else; it is not shown again",
                    made["id"].as_str().unwrap_or("")
                );
            }
            Ok(0)
        }
        ("tokens", Some(id)) => {
            let list = leash::access::list(&runs, id)?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({"tenant": id, "tokens": list}))
                        .map_err(|e| e.to_string())?
                );
            } else {
                for t in &list {
                    println!(
                        "{}  made {}  {}",
                        t["id"].as_str().unwrap_or(""),
                        t["made"],
                        t["label"].as_str().unwrap_or("")
                    );
                }
            }
            Ok(0)
        }
        ("revoke", Some(id)) => {
            // Every token of the tenant only when that is said: a forgotten
            // `--token` must not shut the tenant's backend out.
            let one = flags.get("token").map(String::as_str);
            let all = flags.get("all").is_some_and(|v| v == "yes");
            if one.is_some() == all {
                return Err(format!(
                    "leash tenants <program> revoke {id} --token TOKEN_ID (one token), or --all (every token of `{id}`)"
                ));
            }
            let n = leash::access::revoke(&runs, id, one)?;
            println!("{n} token(s) of tenant `{id}` revoked");
            Ok(if n == 0 { 1 } else { 0 })
        }
        _ => Err(
            "usage: leash tenants <program> [list | show ID | check | token ID [--label L] | tokens ID | revoke ID (--token TOKEN_ID | --all)] [--runs DIR] [--format json]"
                .into(),
        ),
    }
}

/// One tenant, for a person: what `leash tenants show` prints without
/// `--format json`.
fn tenant_text(sum: &Value) -> String {
    let mut out = format!(
        "tenant {}\n  folder   {}{}\n",
        sum["id"].as_str().unwrap_or(""),
        sum["folder"].as_str().unwrap_or(""),
        if sum["exists"] == true {
            ""
        } else {
            " (not made yet)"
        }
    );
    match &sum["profile"] {
        Value::Null => {}
        p if p["ok"] == true => {
            out.push_str("  profile  ok\n");
            if let Some(m) = p["values"].as_object() {
                for (k, v) in m {
                    out.push_str(&format!("    {k}: {v}\n"));
                }
            }
        }
        p if p["ok"] == false => out.push_str(&format!(
            "  profile  WRONG: {}\n",
            p["error"].as_str().unwrap_or("")
        )),
        p => out.push_str(&format!(
            "  profile  from {}\n",
            p["from"].as_str().unwrap_or("")
        )),
    }
    let by_state: Vec<String> = sum["runs"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(k, _)| *k != "total")
        .map(|(k, v)| format!("{v} {k}"))
        .collect();
    out.push_str(&format!(
        "  runs     {}{}\n",
        sum["runs"]["total"],
        if by_state.is_empty() {
            String::new()
        } else {
            format!(": {}", by_state.join(", "))
        }
    ));
    for q in sum["quota"].as_array().into_iter().flatten() {
        out.push_str(&format!(
            "  quota    {} of {} run(s) this {}\n",
            q["used"],
            q["most"],
            q["runs_per"].as_str().unwrap_or("")
        ));
    }
    out
}

/// `leash webhook PROGRAM /github --event pull_request --body call.json`: what
/// the program makes of a call of another service, with no service. With
/// `--to URL`, the call is signed as the service would sign it and sent there.
fn cmd_webhook(path: &str, at: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    use leash::webhook;
    let program = load(path)?;
    let file = &program.file;
    let hook = webhook::find(file, at).ok_or_else(|| {
        let doors = file.webhooks.iter().filter(|h| h.heard.is_none());
        let have: Vec<&str> = doors.map(|h| h.path.as_str()).collect();
        if have.is_empty() {
            "this program has no `webhook`".to_string()
        } else {
            format!(
                "no webhook at `{at}` (this program has: {})",
                have.join(", ")
            )
        }
    })?;
    let from = flags
        .get("body")
        .ok_or("--body FILE is required: the call, as the service sends it")?;
    let body = std::fs::read(from).map_err(|e| format!("{from}: {e}"))?;
    let event = flags.get("event").map(String::as_str).unwrap_or("");
    let body = webhook::as_sent(hook, event, body);
    if event.is_empty() {
        if let Some(h) = webhook::event_header(hook) {
            return Err(format!(
                "--event NAME is required: {} says what happened in the header `{h}`, not in the call itself",
                if matches!(hook.from.as_str(), "header" | "token") { "this service" } else { &hook.from }
            ));
        }
    }
    let id = flags
        .get("id")
        .cloned()
        .unwrap_or_else(|| leash::inbox::fresh_id("call"));
    let now = (leash::inbox::now_ms() / 1000) as i64;
    if let Some(to) = flags.get("to") {
        let key = std::env::var(&hook.key)
            .ok()
            .filter(|k| !k.trim().is_empty())
            .ok_or_else(|| {
                format!(
                    "`{}` is not set: it is what the call is signed with",
                    hook.key
                )
            })?;
        let url = format!("{}{}", to.trim_end_matches('/'), hook.path);
        let mut req = ureq::post(&url)
            .timeout(std::time::Duration::from_secs(30))
            .set("content-type", webhook::kind_of(&body));
        for (k, v) in webhook::sign(hook, &key, event, &id, &body, now)? {
            req = req.set(&k, &v);
        }
        let (code, said) = match req.send_bytes(&body) {
            Ok(r) => (r.status(), r.into_string().unwrap_or_default()),
            Err(ureq::Error::Status(code, r)) => (code, r.into_string().unwrap_or_default()),
            Err(e) => return Err(format!("{url}: {e}")),
        };
        println!("{url} answered {code} {said}");
        return Ok(if code < 300 { 0 } else { 1 });
    }
    let events = webhook::tried(hook, event, &id, &body, now)?;
    let mut code = 0;
    for e in &events {
        code = code.max(tell_of(file, &program, hook, e, &id)?);
    }
    Ok(code)
}

/// What a call at a webhook would do with an event it holds.
fn tell_of(
    file: &leash::ast::File,
    program: &Program,
    hook: &leash::ast::Webhook,
    e: &leash::webhook::Event,
    id: &str,
) -> Result<i32, String> {
    use leash::webhook;
    let what = if e.name.is_empty() {
        "a call that names no event".to_string()
    } else {
        format!("`{}`", e.name)
    };
    if let Some(word) = webhook::challenge(hook, e) {
        println!("{what}: what Slack asks once of a new address. `leash serve` answers it with `{word}` by itself; no line is needed for it");
        return Ok(0);
    }
    match webhook::outcome(file, hook, e, leash::inbox::now_ms())? {
        webhook::Outcome::Unheard => {
            println!("{what}: no line of webhook \"{}\" hears it", hook.path);
            Ok(2)
        }
        webhook::Outcome::Says(line, told) => {
            let value = &told.value;
            leash::inbox::signal_for(file, &line.signal, value, id, &hook.role, 0)?;
            println!(
                "{what}: heard at {}, as {}\n  signal {} {value}",
                leash::workspace::place(program, line.line),
                hook.role,
                line.signal
            );
            for (w, l) in file.listeners(&line.signal) {
                let with: Vec<&str> = l.signals().filter(|s| *s != line.signal).collect();
                let with = match with.is_empty() {
                    true => String::new(),
                    false => format!(", once {} has come too", with.join(" and ")),
                };
                println!("  begins {} as {}{with}", w.name, l.role);
            }
            let waits =
                |h: &leash::workspace::Hears| h.signal == line.signal && h.how != "on signal";
            if leash::workspace::facts(file).hears.iter().any(waits) {
                println!("  a run that waits for `{}` takes it", line.signal);
            }
            Ok(0)
        }
    }
}

fn cmd_emit(path: &str, signal: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let by = flags
        .get("as")
        .ok_or("--as ROLE is required: who says it happened?")?;
    let value = match flags.get("value") {
        Some(v) => serde_json::from_str(v).map_err(|e| format!("--value: {e}"))?,
        None => Value::Null,
    };
    let runs = flags.get("runs").map(String::as_str).unwrap_or("runs");
    let env_file = flags.get("env-file");
    let said: Value = ["type", "subject", "source", "time", "expires"]
        .into_iter()
        .filter_map(|k| Some((k.to_string(), serde_json::json!(flags.get(k)?))))
        .collect::<serde_json::Map<_, _>>()
        .into();
    let about = leash::inbox::About::said(&said, leash::inbox::now_ms())?;
    if leash::workspace::is_workspace(path) {
        // Every member that hears it, under one id: a retry is one signal in
        // each, and each keeps its own inbox and journals.
        let ws = load_workspace(path)?;
        let id = flags
            .get("id")
            .cloned()
            .unwrap_or_else(|| leash::inbox::fresh_id(signal));
        let hearers: Vec<&leash::workspace::Member> = ws
            .members
            .iter()
            .filter(|m| m.program.file.signal(signal).is_some())
            .filter(|m| m.facts.hears.iter().any(|h| h.signal == signal))
            .collect();
        if hearers.is_empty() {
            return Err(format!(
                "no member of workspace {} hears a signal `{signal}`",
                ws.name()
            ));
        }
        if !hearers.iter().any(|m| m.program.file.roles.contains(by)) {
            return Err(format!(
                "role `{by}` is not one of the roles of a member that hears `{signal}`"
            ));
        }
        // Over a transport the members may be anywhere: the signal goes to the
        // log, held to the type the first member that hears it declares, and
        // each takes it from there under the one id.
        if let Some(t) = transport_of(flags)? {
            let first = hearers[0];
            leash::inbox::signal_for(&first.program.file, signal, &value, &id, by, 0)?;
            t.prepare(ws.name())?;
            let id = format!("outside:{id}");
            let env = leash::transport::Envelope {
                id: id.clone(),
                signal: signal.to_string(),
                value: value.clone(),
                at: leash::inbox::now_ms(),
                member: "outside".into(),
                run: by.clone(),
                step: "emit".into(),
                about,
            };
            let tenant = flags.get("tenant").map(String::as_str).unwrap_or("default");
            let id = if tenant == "default" {
                id
            } else {
                format!("{tenant}~{id}")
            };
            t.publish(
                &leash::transport::subject_for(ws.name(), tenant, signal),
                &id,
                &env.to_bytes(),
            )?;
            println!(
                "signal {signal} ({id}) published to {}; the members that hear it ({}) take it from there",
                t.describe(),
                hearers.iter().map(|m| m.name.as_str()).collect::<Vec<_>>().join(", ")
            );
            return Ok(0);
        }
        for m in hearers {
            println!("{}:", m.name);
            let dir = format!("{runs}/{}", m.name);
            let dir = match flags.get("tenant") {
                Some(t) => leash::tenant::dir_of(std::path::Path::new(&dir), t)?
                    .to_string_lossy()
                    .to_string(),
                None => dir,
            };
            emit_into(
                &m.program,
                &m.dir.to_string_lossy(),
                signal,
                by,
                &value,
                &dir,
                Some(&id),
                about.clone(),
                env_file,
            )?;
        }
        return Ok(0);
    }
    let program = load(path)?;
    if !program.file.roles.contains(by) {
        return Err(format!("role `{by}` is not one of this program's"));
    }
    emit_into(
        &program,
        path,
        signal,
        by,
        &value,
        runs,
        flags.get("id").map(String::as_str),
        about,
        env_file,
    )?;
    Ok(0)
}

#[allow(clippy::too_many_arguments)]
fn emit_into(
    program: &Program,
    path: &str,
    signal: &str,
    by: &str,
    value: &Value,
    runs: &str,
    id: Option<&str>,
    about: leash::inbox::About,
    env_file: Option<&String>,
) -> Result<(), String> {
    leash::private::create_dir_all(runs).map_err(|e| format!("{runs}: {e}"))?;
    let dir = std::path::Path::new(runs);
    // A run it begins would stop before its first line, in a process of its
    // own that nobody reads: said here, with nothing received.
    let mut heard = program.file.listeners(signal).into_iter();
    if let Some((w, m)) =
        heard.find_map(|(w, _)| program.missing_keys_of(&w.name).map(|m| (&w.name, m)))
    {
        return Err(format!(
            "signal {signal} begins `{w}`, and {m}\nNothing was received: say it again once they are set."
        ));
    }
    let got = leash::receive_signal_with(program, dir, signal, value, by, id, about)?;
    if got.expired {
        println!("signal {signal}: it is past the moment it `expires`, or was taken back: nobody hears it");
        return Ok(());
    }
    if got.duplicate {
        println!(
            "signal {signal} ({}): already received at {}: the same event, nothing is begun twice",
            got.signal.id,
            leash::keep::show(got.signal.at)
        );
    }
    for waiting in &got.waiting {
        wake(waiting, path, env_file)?;
        println!("woke the run waiting for it: {}", waiting.display());
    }
    for w in &got.skipped {
        println!("{w}: skipped, its `skip` holds for this signal");
    }
    for w in &got.gathered {
        if got.urgent.contains(w) {
            println!(
                "{w}: urgent, its `urgent` holds for this signal: a run of its own begins at once"
            );
        } else if let Some(l) = heard_with(program, w) {
            println!(
                "{w}: kept until the others are there too (`on signal {}`)",
                l.said()
            );
        } else if let Some(src) = enough_for(program, w, signal) {
            println!("{w}: kept to be gathered; a run begins once `{src}` holds, or `leash tick` or `leash serve` begins it when its window ends");
        } else {
            println!("{w}: kept to be gathered; `leash tick` or `leash serve` begins the run when its window ends");
        }
    }
    for (w, run) in &got.lives {
        println!("{w}: run {run} lives for it, and hears it: none is begun");
    }
    if got.nobody() {
        if let Some((w, why)) = got.refused.first() {
            return Err(format!("signal {signal}: `{w}` does not begin: {why}"));
        }
    }
    if got.nobody() && !got.duplicate {
        let kept = program.file.signal(signal).and_then(|s| s.kept.clone());
        let kept = kept.unwrap_or_else(|| "7 days".into());
        println!("signal {signal}: nobody listens and no run waits for it now; it is kept for {}, for a run already begun that comes to wait for it", kept);
    }
    for req in &got.begun {
        // A signal received before began its runs then: said once, and not
        // begun again. Only a run whose journal was never made (the process
        // that received it stopped before it began it) is begun now.
        let journal = dir.join(format!("{}.jsonl", req.id));
        if got.duplicate && journal.exists() {
            println!(
                "{} began with it already: {}",
                req.workflow,
                journal.display()
            );
            continue;
        }
        begin_process(path, dir, env_file, req)?;
    }
    // A gathering listener whose window is already over begins now.
    tick_now(program, path, dir, env_file)?;
    Ok(())
}

/// The listener of several signals of a workflow, if it is one.
fn heard_with<'p>(program: &'p Program, workflow: &str) -> Option<&'p leash::ast::Listen> {
    let w = program.file.workflow(workflow)?;
    w.body.listens.iter().find(|l| !l.and.is_empty())
}

/// `gather 1d until x.len >= 100` of the workflow that gathers this signal.
fn enough_for<'p>(program: &'p Program, workflow: &str, signal: &str) -> Option<&'p str> {
    let w = program.file.workflow(workflow)?;
    let l = w.body.listens.iter().find(|l| l.signal == signal)?;
    l.enough.as_ref().map(|(_, src)| src.as_str())
}

fn tick_now(
    program: &Program,
    path: &str,
    runs: &std::path::Path,
    env_file: Option<&String>,
) -> Result<Vec<String>, String> {
    let now = leash::inbox::now_ms();
    let begin = |req: &leash::runtime::Spawn| begin_process(path, runs, env_file, req);
    let mut begun = leash::events::tick(program, runs, now, &begin)?;
    let board = leash::board::FileBoard(runs.join("board.json"));
    for d in leash::when::look(&program.file, &board, leash::when::Wrote::Any, now, false)? {
        begin(&d.request())?;
        leash::when::begun(&board, &d)?;
        begun.push(d.run);
    }
    Ok(begun)
}

/// The program as it is on the disk, for what a signal of a run may begin:
/// read again at most once a second, for a run may say thousands of them.
fn as_it_stands(path: &str) -> Option<std::sync::Arc<Program>> {
    type Read = (String, std::time::Instant, std::sync::Arc<Program>);
    static LAST: std::sync::Mutex<Option<Read>> = std::sync::Mutex::new(None);
    const FRESH: std::time::Duration = std::time::Duration::from_secs(1);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((of, at, program)) = last.as_ref() {
        if of == path && at.elapsed() < FRESH {
            return Some(program.clone());
        }
    }
    let program = std::sync::Arc::new(load(path).ok()?);
    *last = Some((path.into(), std::time::Instant::now(), program.clone()));
    Some(program)
}

/// `leash tick <program>`: looks at the signals that are gathered, and begins
/// the runs whose window is over (and that the hour's cap allows).
fn cmd_tick(path: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let program = load(path)?;
    let runs = flags.get("runs").map(String::as_str).unwrap_or("runs");
    let dir = std::path::Path::new(runs);
    begin_left(&program, path, dir, flags.get("env-file"), None);
    let begun = tick_now(&program, path, dir, flags.get("env-file"))?;
    if begun.is_empty() {
        println!("nothing to begin");
    }
    // The handoffs whose time has passed: each escalates once.
    if !program.file.queues.is_empty() {
        let board = leash::board::FileBoard(dir.join("board.json"));
        let now = leash::inbox::now_ms();
        for e in leash::keep::escalate_now(&board, now)? {
            println!("{}", leash::keep::escalation_line(&e));
        }
        let mut failed = None;
        leash::keep::say_late(&board, now, |s| {
            let of = |k: &str| s[k].as_str().unwrap_or("");
            let (signal, by, id) = (of("signal"), of("by"), Some(of("id")));
            let env = flags.get("env-file");
            let with = leash::keep::comes_with(s);
            let said = emit_into(&program, path, signal, by, &s["value"], runs, id, with, env);
            let done = said.is_ok();
            failed = failed.take().or(said.err());
            done
        })?;
        if let Some(m) = failed {
            return Err(m);
        }
    }
    for held in leash::events::held(&program, dir, leash::inbox::now_ms()) {
        if held["waiting"].as_u64().unwrap_or(0) > 0 {
            println!(
                "{}: {} signal(s) of {} waiting for their window or for the hour's cap",
                held["workflow"].as_str().unwrap_or(""),
                held["waiting"],
                held["signal"].as_str().unwrap_or("")
            );
        }
    }
    Ok(0)
}

/// Where the team stands: its goal, its figures, its targets.
fn cmd_team(path: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let program = load(path)?;
    let board = flags
        .get("board")
        .cloned()
        .or_else(|| flags.get("runs").map(|d| format!("{d}/board.json")));
    let s = leash::team_status(
        &program,
        board.as_deref(),
        flags.get("runs").map(String::as_str),
    )?;
    if let Some(g) = s["goal"].as_str() {
        println!("goal: {g}");
    }
    for (name, v) in s["figures"].as_object().into_iter().flatten() {
        println!("  {name:<20} {v}");
    }
    for t in s["targets"].as_array().into_iter().flatten() {
        let mark = if t["met"] == true {
            "met    "
        } else {
            "not yet"
        };
        println!("  {mark}  {}", t["target"].as_str().unwrap_or(""));
    }
    for sig in &program.file.signals {
        let who: Vec<String> = program
            .file
            .listeners(&sig.name)
            .iter()
            .map(|(w, l)| match l.and.is_empty() {
                true => format!("{} (as {})", w.name, l.role),
                false => format!("{} (as {}, on {})", w.name, l.role, l.said()),
            })
            .collect();
        let who = if who.is_empty() {
            "nobody listens".to_string()
        } else {
            format!("begins {}", who.join(", "))
        };
        println!("  signal {:<13} {who}", sig.name);
    }
    for (currency, v) in s["spent"].as_object().into_iter().flatten() {
        println!(
            "  spent today          {} {currency} of {}{}",
            v["today"].as_str().unwrap_or(""),
            v["limit"].as_str().unwrap_or(""),
            if v["reached"] == true {
                "  (limit reached)"
            } else {
                ""
            }
        );
    }
    for r in s["runs"].as_array().into_iter().flatten() {
        let from = r["origin"]
            .as_object()
            .map(origin_line)
            .unwrap_or_else(|| "a person".into());
        println!(
            "  run {:<10} {:<18} begun by {from}",
            r["state"].as_str().unwrap_or(""),
            r["workflow"].as_str().unwrap_or("")
        );
    }
    if board.is_none() {
        println!(
            "\n(no board given: these are the starting values; pass --runs DIR or --board FILE)"
        );
    }
    Ok(if s["met"] == true { 0 } else { 2 })
}

/// Whether the result is what the last answer streamed has just shown, on the
/// terminal the result would be printed on.
fn there_already(on_screen: &std::sync::Mutex<String>, result: &Value) -> bool {
    use std::io::IsTerminal;
    let shown = on_screen.lock().unwrap_or_else(|e| e.into_inner());
    let same = result
        .as_str()
        .is_some_and(|t| !t.trim().is_empty() && t.trim() == shown.trim());
    same && std::io::stdout().is_terminal() && std::io::stderr().is_terminal()
}

/// When each scheduled workflow begins next. `leash serve` is what begins them.
fn cmd_schedule(path: &str) -> Result<i32, String> {
    let program = load(path)?;
    let mut any = false;
    for w in &program.file.workflows {
        for s in &w.body.schedules {
            any = true;
            println!("{}   schedule {}", w.name, s.src());
            if let (Some(name), true) = (&s.shift, s.at_shift) {
                println!("    (the hours of shift {name}: {})", s.when.src());
            }
            let mut at = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            if matches!(s.when, leash::ast::When::Start) {
                println!("    each time a server starts");
            }
            if let leash::ast::When::After(d) = &s.when {
                println!(
                    "    as soon as a server runs, then {d} after each run it began has ended"
                );
            }
            for _ in 0..3 {
                match leash::schedule::next_after(s, at) {
                    Some(next) => {
                        println!("    {}", leash::schedule::show(s, next));
                        at = next;
                    }
                    None => break,
                }
            }
            if let Some(d) = &s.spread {
                println!("    (each tenant begins up to {d} after these, at its own share of it, the same each time)");
            }
            if let Some(d) = &s.late {
                println!("    (missed while no server ran, the last of them still begins, up to {d} late)");
            }
            if s.shift.is_some() {
                println!("    (at a tenant's own hours, where it set some: GET /tenants/<id>/schedules says them)");
            }
            if s.cond.is_some() {
                println!("    (for a tenant whose `when` holds at that moment; none is begun for the others)");
            }
        }
    }
    if any {
        println!("\nThese begin while `leash serve` is running on this program.");
    } else {
        println!("no workflow of this program has a schedule");
    }
    Ok(0)
}

/// `leash prepare <program>`: what a first run would fetch and build, now.
fn cmd_prepare(path: &str, rebuild: bool) -> Result<i32, String> {
    let program = load(path)?;
    let local: Vec<_> = program
        .file
        .agents
        .iter()
        .filter(|a| a.provider == "local")
        .collect();
    if local.is_empty() {
        println!("no agent of this program runs a model on this machine: nothing to prepare");
        return Ok(0);
    }
    let mut failed = 0;
    // Asked to: each server the engine builds is built again, at the
    // version this engine names, the old one serving until it is whole.
    if rebuild {
        let mut again: Vec<String> = vec![];
        for a in &local {
            let command = leash::serve_local::command(a);
            let asked = command.split_whitespace().next().unwrap_or_default();
            if leash::server_build::recipe(asked).is_some() && !again.iter().any(|p| p == asked) {
                again.push(asked.to_string());
            }
        }
        for server in again {
            if let Err(why) = leash::server_build::rebuild(&server) {
                failed += 1;
                println!("server {server:<17} NOT rebuilt: {why}");
            }
        }
    }
    for a in local {
        match leash::serve_local::ready(a, program.file.root.as_deref()) {
            Ok(what) => println!("agent {:<18} ready: {what}", a.name),
            Err(why) => {
                failed += 1;
                println!("agent {:<18} NOT ready: {why}", a.name);
            }
        }
    }
    Ok(i32::from(failed > 0))
}

fn cmd_doctor(path: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let program = load(path)?;
    let needs = program.needs();
    let sets = program.file.tools.iter().map(|e| ("tools", &e.name, e));
    let agents =
        (program.file.agents.iter()).filter_map(|a| Some(("agent", &a.name, a.door.as_deref()?)));
    let events =
        (program.file.events.iter()).filter_map(|d| Some(("events", &d.name, d.door.as_deref()?)));
    let machine: Vec<_> = (sets.chain(agents).chain(events))
        .filter_map(|(kind, name, e)| Some((format!("{kind} {name}"), e.as_the_machine()?)))
        .collect();
    if needs.is_empty() && machine.is_empty() {
        println!("this program names no key and no variable");
    }
    for (what, (cloud, profile)) in &machine {
        let of = format!("this machine, at {}", leash::identity::maker(cloud));
        let state = leash::identity::found(cloud, profile.as_deref());
        println!(
            "{what:<24} {of:<26} {}",
            state.unwrap_or_else(|why| format!("NOT known: {why}"))
        );
    }
    for n in &needs {
        let from = n.from.as_ref().map(|f| format!("set, from {f}"));
        let state = match (n.set, n.required) {
            (true, _) => from.as_deref().unwrap_or("set, from the environment"),
            (false, true) => "MISSING",
            (false, false) if n.what.starts_with("endpoint ") => {
                "not set (`leash serve` needs it: its callers present it)"
            }
            (false, false) if n.what.starts_with("webhook ") => {
                "not set (`leash serve` needs it: its calls are checked with it)"
            }
            (false, false) if n.what.starts_with("env in ") => {
                "not set: what the program puts in its place"
            }
            (false, false)
                if program
                    .file
                    .agents_chosen
                    .iter()
                    .any(|a| n.what.split(' ').nth(1) == Some(a)) =>
            {
                "not set: needed by a run that chooses this agent"
            }
            (false, false) => "not set (it may not be needed)",
        };
        println!("{:<24} {:<26} {state}", n.what, n.var);
    }
    for a in &program.file.agents {
        if a.provider == "local" {
            // What runs it is this machine's to have: say whether it does.
            let command = leash::serve_local::command(a);
            let server = command.split_whitespace().next().unwrap_or_default();
            let model = match (&a.source, &a.with) {
                (Some((repo, file)), Some(with)) => format!("{repo} ({file}, {with})"),
                (Some((repo, file)), None) => format!("{repo} ({file})"),
                (None, _) => a.model.clone(),
            };
            println!(
                "agent {:<18} local {model}, {}; served by `{server}`: {}",
                a.name,
                a.does.unwrap_or(leash::catalogue::Kind::Text).says(),
                leash::server_build::state(server)
            );
            continue;
        }
        println!(
            "agent {:<18} {} {}{}",
            a.name,
            a.provider,
            match &a.model_var {
                Some(var) if a.model_here() == *var => format!("the model ${var} names"),
                Some(var) => format!("{} (${var})", a.model_here()),
                None => a.model.clone(),
            },
            a.url
                .as_deref()
                .map(|u| format!(" at {u}"))
                .or(a.url_var.as_ref().map(|v| format!(" at ${v}")))
                .unwrap_or_default()
        );
    }
    // An accelerator llama.cpp cannot use: said, so that nobody takes a
    // model run on the processor for one run on it.
    let neuron = leash::server_build::neuron_devices();
    let on_cpu: Vec<&str> = program
        .file
        .agents
        .iter()
        .filter(|a| {
            a.provider == "local"
                && a.does.unwrap_or(leash::catalogue::Kind::Text) == leash::catalogue::Kind::Text
        })
        .map(|a| a.name.as_str())
        .collect();
    if neuron > 0 && !on_cpu.is_empty() {
        println!(
            "note: this machine has {neuron} AWS Neuron device(s) (Inferentia or Trainium), which llama.cpp does not use: {} run(s) on the processor. To run on the accelerator, serve the model with vLLM for Neuron and name its address: `provider: openai url: \"http://127.0.0.1:8000/v1\" tool_calls: json` (SPEC.md, \"On AWS Inferentia\")",
            on_cpu.iter().map(|n| format!("`{n}`")).collect::<Vec<_>>().join(", ")
        );
    }
    for e in program.file.tools.iter().chain(&program.file.handler_sets) {
        if e.builtin {
            println!("{:<24} the engine's own: {}", e.name, e.names.join(", "));
            continue;
        }
        if e.workflows {
            println!(
                "{:<24} the program's workflows, offered as tools: {}",
                e.name,
                e.names.join(", ")
            );
            continue;
        }
        if e.hub {
            println!("{:<24} the hub of models: {}", e.name, leash::hub::base());
            continue;
        }
        let at = match (&e.url, &e.url_var) {
            _ if e.command.is_some() => format!(
                "started here: {} {}",
                e.command.as_deref().unwrap_or(""),
                e.args.join(" ")
            ),
            (Some(u), _) => match leash::hosts::at_one_of(e) {
                Some(at) => format!("each call says its address, at {at}"),
                None => u.clone(),
            },
            (None, Some(v)) => format!("${v}"),
            // The folder and the commands of this machine.
            (None, None) if e.cli => match &e.image {
                Some(img) => {
                    let by = match leash::contained::runner() {
                        Ok(r) => format!("run by `{r}`"),
                        Err(m) => format!("cannot run here: {m}"),
                    };
                    let what = match img.itself {
                        true => "what it starts".to_string(),
                        false => e.programs().join(", "),
                    };
                    format!("the image {}: {what} ({by})", img.shown())
                }
                None => format!("commands of this machine: {}", e.programs().join(", ")),
            },
            // Each of its tools is given the address it calls.
            (None, None) if !e.apis.is_empty() && !e.db => {
                let at = match e.hosts.is_empty() {
                    true => String::new(),
                    false => format!(", at {}", e.hosts.join(", ")),
                };
                format!("no address of its own: each call is given one{at}")
            }
            (None, None) => "(no url: usable in tests only)".to_string(),
        };
        println!("{:<24} {at}", e.name);
    }
    // Where the program speaks to, and what its `egress` policy says of each.
    for l in leash::egress::report(&program.file) {
        println!("{l}");
    }
    // The transport between members, if one is configured (`--transport` or
    // `LEASH_TRANSPORT`): how TLS and credentials will go, with no secret in it.
    let spec = flags.get("transport").cloned().or_else(|| {
        std::env::var("LEASH_TRANSPORT")
            .ok()
            .filter(|v| !v.is_empty())
    });
    if let Some(spec) = spec {
        for l in leash::nats::report(&spec) {
            println!("{l}");
        }
    }
    Ok(if program.missing_keys().is_some() {
        1
    } else {
        0
    })
}

/// `leash docker <program>`: what Docker needs to build an image of the
/// program and serve it, written beside it.
fn cmd_docker(path: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let program = load(path)?;
    // Beside the program: its directory is what the image is built from.
    let dir = program.root.clone();
    let port: u16 = match flags.get("port") {
        Some(p) => p
            .parse()
            .map_err(|_| format!("--port {p}: a port is a number from 1 to 65535"))?,
        None => 7700,
    };
    // Named after the program's folder, unless told otherwise.
    let name = match flags.get("name") {
        Some(n) => {
            let clean = leash::container::image_name(n);
            if &clean != n {
                return Err(format!(
                    "--name {n}: an image is named in lower-case letters, digits and `-` (`{clean}`)"
                ));
            }
            clean
        }
        None => leash::container::image_name(
            &program
                .root
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default(),
        ),
    };
    let made = leash::container::container(&program, &name, port);
    // What a person wrote or changed is theirs: nothing is replaced unasked.
    let force = flags.contains_key("force");
    let there: Vec<&str> = made
        .files
        .iter()
        .map(|(file, _)| *file)
        .filter(|file| dir.join(file).exists())
        .collect();
    if !there.is_empty() && !force {
        return Err(format!(
            "{}: {} already there: nothing was written. `--force yes` replaces them.",
            dir.display(),
            there.join(", ")
        ));
    }
    for (file, text) in &made.files {
        let to = dir.join(file);
        std::fs::write(&to, text).map_err(|e| format!("{}: {e}", to.display()))?;
        println!("wrote {}", to.display());
    }
    println!();
    println!("  docker build -t leash <the leash repository>    the engine's image, once");
    println!(
        "  docker compose up --build                       in {}",
        dir.display()
    );
    println!("  then: GET http://127.0.0.1:{port}/workflows");
    for note in &made.notes {
        println!();
        println!("note: {note}");
    }
    Ok(0)
}

/// `leash deploy <dir> --target compose|kubernetes`: containers and manifests
/// from a `deploy.toml`, held to what is known without a cluster.
fn cmd_deploy(path: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    use leash::deployment::{self as dep, Plan, Target};
    let target = Target::parse(
        flags
            .get("target")
            .ok_or("--target compose|kubernetes: where it is deployed")?,
    )?;
    let plan = Plan::load(
        path,
        flags.get("file").map(String::as_str),
        flags.get("image").map(String::as_str),
    )
    .map_err(|errs| {
        format!(
            "{}\n{} error(s): nothing was written",
            errs.join("\n"),
            errs.len()
        )
    })?;
    let checking = flag_on(flags, "check");
    let out_dir = match flags.get("out") {
        Some(o) => std::path::PathBuf::from(o),
        None => plan
            .file
            .parent()
            .unwrap_or(std::path::Path::new(""))
            .join("deploy")
            .join(target.word()),
    };
    let mut verdict = dep::validate(&plan, target);
    if checking {
        // Every member compiled (loading did that); now their tests, with no
        // model, and what the new version does to runs that wait.
        let (mut total, mut failed) = (0, 0);
        for (name, _, program) in &plan.programs {
            let mut reports = program.test();
            program.snapshots(&mut reports, false);
            for r in reports {
                total += 1;
                if !r.failures.is_empty() {
                    failed += 1;
                    verdict.problems.push(format!(
                        "member `{name}`: test `{}` fails: {}",
                        r.name,
                        r.failures.join("; ")
                    ));
                }
            }
        }
        println!(
            "compiled {} member(s); {total} test(s), {failed} failed",
            plan.programs.len()
        );
        if let Some(snap) = flags.get("runs-snapshot") {
            let snap = std::path::Path::new(snap);
            for (name, _, program) in &plan.programs {
                if !plan.units.iter().any(|u| &u.name == name) {
                    continue;
                }
                let runs = if snap.join(name).is_dir() {
                    snap.join(name)
                } else {
                    snap.to_path_buf()
                };
                let verdicts = leash::deploy::survey(program, &runs);
                let stranded = leash::deploy::left_behind(&verdicts);
                println!(
                    "member `{name}`: {} run(s) wait on an earlier version, {} can move, {stranded} would stay (policy: migrate waiting runs {})",
                    verdicts.len(),
                    verdicts.len() - stranded,
                    leash::deploy::general(&program.file).word()
                );
                if stranded > 0 {
                    verdict.problems.push(format!(
                        "member `{name}`: {stranded} waiting run(s) would stay on an earlier version (`leash versions plan {} --runs {} ` says which and why)",
                        plan.root.display(),
                        runs.display()
                    ));
                }
            }
        } else {
            println!(
                "no --runs-snapshot: the migration of waiting runs is not held to the new version"
            );
        }
    }
    for w in &verdict.warnings {
        println!("warning: {w}");
    }
    if !verdict.problems.is_empty() {
        for p in &verdict.problems {
            eprintln!("{p}");
        }
        return Err(format!(
            "{} problem(s): nothing was written",
            verdict.problems.len()
        ));
    }
    let made = dep::generate(&plan, target, &out_dir, flag_on(flags, "apply"));
    let changes = dep::diff(&out_dir, &made.files);
    if changes.is_empty() {
        println!("{}: nothing changes", out_dir.display());
    } else {
        println!("{} versus what is there:", out_dir.display());
        for c in &changes {
            println!("  {c}");
        }
    }
    if checking {
        println!(
            "ok: {} would be written to {}",
            made.files.len(),
            out_dir.display()
        );
        return Ok(0);
    }
    for (file, text) in &made.files {
        let to = out_dir.join(file);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&to, text).map_err(|e| format!("{}: {e}", to.display()))?;
        println!("wrote {}", to.display());
    }
    println!();
    for c in &made.commands {
        println!("  {}", c.replace("<out>", &out_dir.display().to_string()));
    }
    for note in &made.notes {
        println!();
        println!("note: {note}");
    }
    if flag_on(flags, "apply") {
        let (tool, args): (&str, Vec<String>) = match target {
            Target::Kubernetes => (
                "kubectl",
                vec!["apply".into(), "-k".into(), out_dir.display().to_string()],
            ),
            Target::Compose => (
                "docker",
                vec![
                    "compose".into(),
                    "-f".into(),
                    out_dir.join("compose.yaml").display().to_string(),
                    "up".into(),
                    "-d".into(),
                ],
            ),
        };
        println!();
        if !dep::on_path(tool) {
            println!(
                "--apply: `{tool}` is not on this machine; run: {tool} {}",
                args.join(" ")
            );
            return Ok(0);
        }
        println!("--apply: {tool} {}", args.join(" "));
        let status = std::process::Command::new(tool)
            .args(&args)
            .status()
            .map_err(|e| format!("{tool}: {e}"))?;
        return Ok(status.code().unwrap_or(1));
    }
    Ok(0)
}

/// `leash doc`: the program's pages, or with `--check` the public
/// declarations that have no `///`.
fn cmd_doc(path: &str, check: bool, flags: &HashMap<String, String>) -> Result<i32, String> {
    let program = load(path)?;
    let all = flags.get("all").is_some_and(|v| v == "yes");
    let docs = leash::doc::collect(&program, all);
    if check {
        let missing = docs.undocumented();
        if missing.is_empty() {
            println!("every public declaration says what it is for");
            return Ok(0);
        }
        for m in &missing {
            println!("{m}");
        }
        println!(
            "{} public declaration{} with no `///`: write what each is for on the lines above it",
            missing.len(),
            if missing.len() == 1 { "" } else { "s" }
        );
        return Ok(1);
    }
    let format =
        leash::doc::Format::parse(flags.get("format").map(String::as_str).unwrap_or("md"))?;
    // The default folder is the engine's own, and is written afresh; a
    // folder `--out` names is only written into.
    let (out, fresh) = match flags.get("out") {
        Some(o) => (std::path::PathBuf::from(o), false),
        None => (program.root.join(".leash").join("doc"), true),
    };
    let index = leash::doc::write(&docs, format, &out, fresh)?;
    // From here when it is below here: what a person would type.
    let here = std::env::current_dir().ok().and_then(|d| d.real().ok());
    let shown = here
        .and_then(|d| {
            index
                .strip_prefix(&d)
                .ok()
                .map(std::path::Path::to_path_buf)
        })
        .unwrap_or(index);
    println!("{}", shown.display());
    Ok(0)
}

fn cmd_fmt(paths: &[String], check: bool) -> Result<i32, String> {
    // `leash fmt -`: the text on standard input, laid out on standard
    // output, for an editor (`formatprg`). With `--check`, nothing is
    // printed and the exit says whether it would change.
    if paths.iter().any(|p| p == "-") {
        if paths.len() > 1 {
            return Err("leash fmt: `-` reads standard input, and is given alone".into());
        }
        let mut src = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut src)
            .map_err(|e| format!("<stdin>: {e}"))?;
        let out = leash::format::format(&src).map_err(|e| format!("<stdin>: {e}"))?;
        if check {
            return Ok(i32::from(out != src));
        }
        print!("{out}");
        return Ok(0);
    }
    let mut files = vec![];
    for path in paths {
        let mut stack = vec![std::path::PathBuf::from(path)];
        if !stack[0].exists() {
            return Err(format!("{path}: No such file or directory"));
        }
        while let Some(p) = stack.pop() {
            if p.is_dir() {
                for e in std::fs::read_dir(&p)
                    .map_err(|e| format!("{}: {e}", p.display()))?
                    .flatten()
                {
                    // Not what is no one's to lay out: a hidden folder, above
                    // all `.versions`, the program as the runs under way
                    // began on it, which is held to its digest.
                    let name = e.file_name().to_string_lossy().to_string();
                    let skipped =
                        name.starts_with('.') || matches!(name.as_str(), "target" | "node_modules");
                    if !(skipped && e.path().is_dir()) {
                        stack.push(e.path());
                    }
                }
            } else if p.extension().is_some_and(|x| x == "leash") {
                files.push(p);
            }
        }
    }
    files.sort();
    files.dedup();
    // Every file is formatted before any is written: one that cannot be
    // done leaves the others as they were.
    let mut todo = vec![];
    for f in &files {
        let src = std::fs::read_to_string(f).map_err(|e| format!("{}: {e}", f.display()))?;
        let out = leash::format::format(&src).map_err(|e| format!("{}: {e}", f.display()))?;
        if out != src {
            todo.push((f, out));
        }
    }
    let changed = todo.len();
    for (f, out) in todo {
        println!(
            "{} {}",
            if check { "would format" } else { "formatted" },
            f.display()
        );
        if !check {
            std::fs::write(f, out).map_err(|e| format!("{}: {e}", f.display()))?;
        }
    }
    println!(
        "{} file(s), {changed} {}",
        files.len(),
        if check { "to format" } else { "formatted" }
    );
    Ok(if check && changed > 0 { 1 } else { 0 })
}

/// `a, b` as a flag gives it: the names in it.
fn listed(said: &str) -> Vec<String> {
    let names = said.split(',').map(|n| n.trim().to_string());
    names.filter(|n| !n.is_empty()).collect()
}

fn cmd_eval(path: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let mut program = load(path)?;
    if program.file.evals.is_empty() {
        println!("no eval in this program");
        return Ok(0);
    }
    if let Some(m) = flags.get("model") {
        for line in leash::on_model::put_on(&mut program, m)? {
            eprintln!("{line}");
        }
    }
    if let Some(m) = program.missing_keys() {
        return Err(m);
    }
    let number = |k: &str| -> Result<Option<u32>, String> {
        flags
            .get(k)
            .map(|v| {
                v.parse::<u32>()
                    .ok()
                    .filter(|n| *n >= 1)
                    .ok_or(format!("--{k} takes a whole number, 1 or more"))
            })
            .transpose()
    };
    let opts = leash::evaluate::Options {
        times: number("times")?,
        parallel: number("parallel")?.unwrap_or(1) as usize,
        dir: None,
        progress: true,
        against: flags.get("against").map(|l| listed(l)),
        trials: match flags.get("trial") {
            Some(said) => leash::trial::Take::read(&program.file, said)?,
            None => Default::default(),
        },
        only: match flags.get("case").map(|l| listed(l)) {
            Some(one) if one.is_empty() => {
                return Err(
                    "--case takes the `id` of a case, or its number: `--case late-refund`".into(),
                )
            }
            said => said.unwrap_or_default(),
        },
    };
    let only = flags.get("eval");
    let evals: Vec<&leash::ast::EvalDecl> = program
        .file
        .evals
        .iter()
        .filter(|e| only.is_none_or(|n| &e.name == n))
        // `--against` is for the evals that set agents side by side, unless
        // one is asked for by name (and told so if it does not).
        .filter(|e| only.is_some() || opts.against.is_none() || e.against.is_some())
        .collect();
    if evals.is_empty() {
        return Err(format!(
            "no eval \"{}\"",
            only.map(String::as_str).unwrap_or("")
        ));
    }
    if !opts.only.is_empty() && evals.len() > 1 {
        return Err(format!(
            "--case names a case of one eval, and this program has {}: say which with --eval NAME",
            evals.len()
        ));
    }
    let mut reports = vec![];
    let mut met = true;
    for ev in evals {
        eprintln!("eval \"{}\"", ev.name);
        let r = leash::evaluate::run(&program, ev, &opts)?;
        print!("{}", leash::evaluate::text(&r));
        met &= r["met"] == true;
        reports.push(r);
    }
    if let Some(out) = flags.get("out") {
        let text = match out.to_ascii_lowercase().ends_with(".csv") {
            true => leash::evaluate::table(&reports),
            false => serde_json::to_string_pretty(&serde_json::Value::Array(reports))
                .map_err(|e| e.to_string())?,
        };
        std::fs::write(out, text).map_err(|e| format!("{out}: {e}"))?;
    }
    Ok(if met { 0 } else { 1 })
}

/// What `leash test` is asked besides its program.
struct TestAsk {
    holes: Option<String>,
    /// `--filter`: only the tests whose name holds one of these.
    filter: Vec<String>,
    /// `--coverage`: none, the text, or the JSON report on the standard output.
    coverage: Option<&'static str>,
    /// `--coverage-out FILE`: the JSON report, written there.
    out: Option<String>,
    /// `--coverage-min N`: a total under N percent fails.
    min: Option<u32>,
    /// `--snapshots accept`: the snapshots the tests took are kept.
    accept: bool,
    /// `--crash`: each test ended at every line of its record, and taken up.
    crash: bool,
    /// `--orders`: each test played with what is side by side in other orders.
    orders: bool,
}

impl TestAsk {
    fn of(flags: &HashMap<String, String>) -> Result<TestAsk, String> {
        let filter: Vec<String> = flags
            .get("filter")
            .map(|f| {
                f.split(',')
                    .map(str::trim)
                    .filter(|w| !w.is_empty())
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default();
        if flags.contains_key("filter") && filter.is_empty() {
            return Err("--filter takes a text a test's name holds: `--filter refund`".into());
        }
        let min = match flags.get("coverage-min") {
            None => None,
            Some(n) => match n.parse::<u32>() {
                Ok(n) if n <= 100 => Some(n),
                _ => {
                    return Err(format!(
                        "--coverage-min takes a percentage from 0 to 100, not `{n}`"
                    ))
                }
            },
        };
        let out = flags.get("coverage-out").cloned();
        if out.as_deref() == Some("yes") {
            return Err("--coverage-out takes the file the JSON report is written to".into());
        }
        let coverage = match flags.get("coverage").map(String::as_str) {
            Some("yes" | "text") => Some("text"),
            Some("json") => Some("json"),
            Some("no" | "off") if min.is_some() => {
                return Err("--coverage-min needs the coverage: drop `--coverage no`".into())
            }
            Some("no" | "off") => None,
            Some(other) => {
                return Err(format!(
                    "--coverage takes `yes`, `json` or `no`, not `{other}`"
                ))
            }
            // Asked for a threshold or a file: the coverage is measured, and said.
            None if min.is_some() || out.is_some() => Some("text"),
            None => None,
        };
        let accept = match flags.get("snapshots").map(String::as_str) {
            None | Some("check") => false,
            Some("accept") => true,
            Some(other) => {
                return Err(format!(
                    "--snapshots takes `check` (the default) or `accept`, not `{other}`"
                ))
            }
        };
        let crash = flags.contains_key("crash");
        // Each is about the tests as they are; a crash is about the engine and
        // the program that go on after it.
        let others = [
            "holes",
            "coverage",
            "coverage-out",
            "coverage-min",
            "snapshots",
        ];
        let orders = flags.contains_key("orders");
        if crash && orders {
            return Err("--crash and --orders each play the tests in their own way: run one, then the other".into());
        }
        let beside = others.iter().find(|f| flags.contains_key(**f));
        if let (true, Some(f)) = (orders, beside) {
            return Err(format!(
                "--orders plays the tests for what another order does to them, and says nothing for --{f}: run it by itself"
            ));
        }
        if let (true, Some(f)) = (crash, beside) {
            return Err(format!(
                "--crash plays the tests for what a crash does to them, and says nothing for --{f}: run it by itself"
            ));
        }
        Ok(TestAsk {
            holes: flags.get("holes").cloned(),
            filter,
            coverage,
            out,
            min,
            accept,
            crash,
            orders,
        })
    }

    fn keeps(&self, name: &str) -> bool {
        self.filter.is_empty() || self.filter.iter().any(|f| name.contains(f.as_str()))
    }

    /// Writes the coverage as asked; says whether it is under `--coverage-min`.
    fn report(
        &self,
        text: String,
        json: serde_json::Value,
        total: (usize, usize),
    ) -> Result<bool, String> {
        match self.coverage {
            Some("json") => println!(
                "{}",
                serde_json::to_string_pretty(&json).map_err(|e| e.to_string())?
            ),
            Some(_) => {
                say!();
                say!("{}", text.trim_end());
            }
            None => {}
        }
        if let Some(out) = &self.out {
            let body = serde_json::to_string_pretty(&json).map_err(|e| e.to_string())?;
            std::fs::write(out, body + "\n").map_err(|e| format!("{out}: {e}"))?;
        }
        let under = self
            .min
            .is_some_and(|min| !leash::coverage::at_least(total, min));
        if under {
            eprintln!(
                "leash: coverage {:.1}% is under --coverage-min {}",
                leash::coverage::percent(total),
                self.min.unwrap_or(0)
            );
        }
        Ok(under)
    }
}

/// A test's failure, a line or several (a snapshot's diff): each at the
/// indent, the lines after the first a little further in.
fn say_failure(indent: &str, f: &str) {
    for (i, l) in f.lines().enumerate() {
        if i == 0 {
            say!("{indent}{l}");
        } else {
            say!("{indent}  {l}");
        }
    }
}

/// The snapshot files no test keeps, then how many snapshots were checked.
fn say_snapshots(t: &leash::snapshot::Tally, accept: bool, indent: &str) {
    for o in &t.orphans {
        if accept {
            say!("{indent}removed {o}: no test keeps a snapshot in it");
        } else {
            say!("{indent}warning: {o} is kept by no test (`--snapshots accept` removes it)");
        }
    }
    if !t.is_empty() {
        say!("{indent}{}", t.line());
    }
}

/// `N test(s), M failed`, and how many `--filter` left out.
fn tests_said(ran: usize, failed: usize, all: usize) -> String {
    let left = all - ran;
    if left > 0 {
        format!("{ran} test(s), {failed} failed, {left} filtered out")
    } else {
        format!("{ran} test(s), {failed} failed")
    }
}

/// `leash test <program> --from run.jsonl`: the run, written as a test.
fn cmd_test_from(path: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    if leash::workspace::is_workspace(path) {
        return Err(format!(
            "{path} is a workspace: name the member the run is of (`leash test {}/<member> --from ...`)",
            path.trim_end_matches('/')
        ));
    }
    let said = |flag: &str, what: &str| match flags.get(flag).map(String::as_str) {
        Some("yes" | "") => Err(format!("--{flag} takes {what}")),
        other => Ok(other),
    };
    let journal = said("from", "the journal of a run: `--from runs/r-1.jsonl`")?.unwrap_or("");
    let name = said(
        "name",
        "the name of the test: `--name \"a refund is approved\"`",
    )?;
    let into = said("into", "a file of the program: `--into tests.leash`")?;
    for f in flags.keys() {
        if !["from", "name", "into"].contains(&f.as_str()) {
            return Err(format!("--{f} does not go with --from"));
        }
    }
    let events = events_of(journal)?;
    let w = leash::recorded::written(path, &events, name, into)?;
    if !w.failures.is_empty() {
        eprintln!("{}", w.text);
        eprintln!("this test of {journal} does not pass, and is not kept:");
        for f in &w.failures {
            eprintln!("  {f}");
        }
        for n in &w.notes {
            eprintln!("  note: {n}");
        }
        return Ok(1);
    }
    match into {
        None => println!("{}", w.text.trim_end()),
        Some(_) => {
            let before =
                std::fs::read_to_string(&w.file).map_err(|e| format!("{}: {e}", w.file))?;
            let whole = format!("{}\n\n{}", before.trim_end(), w.text);
            leash::durable::rewrite(std::path::Path::new(&w.file), whole.as_bytes())
                .map_err(|e| format!("{}: {e}", w.file))?;
            eprintln!("test {:?} added to {}", w.name, w.file);
        }
    }
    for n in &w.notes {
        eprintln!("note: {n}");
    }
    eprintln!(
        "played with the program: it passes. It holds what the run read (names, messages, amounts): read it before you share it"
    );
    Ok(0)
}

fn cmd_test(path: &str, ask: &TestAsk) -> Result<i32, String> {
    let holes = ask.holes.as_deref();
    if !matches!(holes, None | Some("show" | "fail" | "off" | "ask")) {
        return Err("--holes takes `show` (the default), `fail`, `off` or `ask`".into());
    }
    SAY_ASIDE.store(
        ask.coverage == Some("json"),
        std::sync::atomic::Ordering::Relaxed,
    );
    let program = load(path)?;
    let all = program.file.tests.len();
    if ask.crash || ask.orders {
        let (ran, bad) = match ask.crash {
            true => test_crashed(&program, ask, ""),
            false => test_ordered(&program, ask, ""),
        };
        match all {
            0 => say!("no test in this program"),
            _ => say!("{}", tests_said(ran, bad, all)),
        }
        return Ok(i32::from(bad > 0));
    }
    let mut reports = program.test_where(&|name| ask.keeps(name));
    let snaps = program.snapshots(&mut reports, ask.accept);
    if all == 0 {
        say!("no test in this program");
        if ask.coverage.is_none() && ask.out.is_none() {
            return Ok(0);
        }
    } else if reports.is_empty() {
        say!(
            "no test's name holds {}",
            ask.filter
                .iter()
                .map(|f| format!("`{f}`"))
                .collect::<Vec<_>>()
                .join(" or ")
        );
    }
    let mut failed = 0;
    for r in &reports {
        if r.failures.is_empty() {
            say!("ok    {}  ({} events)", r.name, r.events);
        } else {
            failed += 1;
            say!("FAIL  {}", r.name);
            for f in &r.failures {
                say_failure("        ", f);
            }
        }
    }
    say_snapshots(&snaps, ask.accept, "");
    if all > 0 {
        say!("{}", tests_said(reports.len(), failed, all));
    }
    let code = test_holes(&program, &reports, failed, holes);
    if ask.coverage.is_none() && ask.out.is_none() {
        return Ok(code);
    }
    let cov = program.coverage(&reports);
    let mut report = serde_json::json!({"program": path, "tests": reports.len()});
    if let (Some(at), serde_json::Value::Object(rest)) =
        (report.as_object_mut(), leash::coverage::json(&cov))
    {
        at.extend(rest);
    }
    let under = ask.report(leash::coverage::text(&cov), report, cov.total())?;
    Ok(if under { code.max(1) } else { code })
}

/// `leash test --crash`.
/// How many tests were played, and how many did not hold.
fn test_crashed(program: &leash::Program, ask: &TestAsk, indent: &str) -> (usize, usize) {
    let (mut ran, mut bad) = (0, 0);
    let mut again = std::collections::BTreeSet::new();
    program.crashed(&|name| ask.keeps(name), &mut |c| {
        ran += 1;
        match c {
            Err(r) => {
                bad += 1;
                say!("{indent}FAIL  {}  (with no crash)", r.name);
                let indent = format!("{indent}        ");
                r.failures.iter().for_each(|f| say_failure(&indent, f));
            }
            Ok(c) => {
                let at = match c.lines > c.ended {
                    true => format!(", at {} of its {} lines", c.ended, c.lines),
                    false => String::new(),
                };
                again.extend(c.again);
                let (n, of) = (c.broken.len(), c.played);
                if n == 0 {
                    say!("{indent}ok    {}  ({of} crashes{at})", c.name);
                    return;
                }
                bad += 1;
                say!("{indent}FAIL  {}  ({n} of {of} crashes{at})", c.name);
                for b in &c.broken {
                    let when = if b.before { "before" } else { "after" };
                    say!("{indent}        killed {when} line {}, {}:", b.at, b.line);
                    let indent = format!("{indent}          ");
                    b.failures.iter().for_each(|f| say_failure(&indent, f));
                }
                let of = |b: &leash::crash::Broken| b.unknown.clone();
                let lost: std::collections::BTreeSet<String> =
                    c.broken.iter().flat_map(of).collect();
                for t in lost {
                    say!("{indent}        `{t}` was out as the process ended, and by the time the run went on its step was over: nobody knows whether it was done. Mark the tool `once`, and it is asked again under the same key; or write an `undo` ahead of the call, which is played whether it was done or not");
                }
            }
        }
    });
    if !again.is_empty() {
        let again: Vec<String> = again.into_iter().collect();
        say!(
            "{indent}sent again, under the same key, after a crash before the answer: {}",
            again.join(", ")
        );
    }
    (ran, bad)
}

/// `leash test --orders`.
fn test_ordered(program: &leash::Program, ask: &TestAsk, indent: &str) -> (usize, usize) {
    let (mut ran, mut bad) = (0, 0);
    program.ordered(&|name| ask.keeps(name), &mut |o| {
        ran += 1;
        let o = match o {
            Err(r) => {
                bad += 1;
                say!("{indent}FAIL  {}  (in the order written)", r.name);
                let indent = format!("{indent}        ");
                return r.failures.iter().for_each(|f| say_failure(&indent, f));
            }
            Ok(o) => o,
        };
        if o.lost > 0 {
            say!(
                "{indent}      {} of the orders of the next test could not be kept to: a step of it waits for another in a way that is not on record",
                o.lost
            );
        }
        if o.played == 0 {
            let why = match o.kept {
                true => "not tried in another order: a `race`, a `first` or a `stop` decides by who comes first",
                false => "nothing side by side",
            };
            say!("{indent}ok    {}  ({why})", o.name);
            return;
        }
        let played = match o.played {
            1 => "1 order".to_string(),
            n if o.tried > 0 && o.tried < o.single => {
                format!("{n} orders, {} of the {} with one switch", o.tried, o.single)
            }
            n => format!("{n} orders"),
        };
        if o.broken.is_empty() {
            say!("{indent}ok    {}  ({played})", o.name);
            return;
        }
        bad += 1;
        let n: usize = o.broken.iter().map(|b| 1 + b.more).sum();
        say!("{indent}FAIL  {}  ({n} of {played})", o.name);
        for b in &o.broken {
            let more = match b.more {
                0 => String::new(),
                n => format!(" (and {n} more the same)"),
            };
            if b.switches.is_empty() {
                say!("{indent}        begun together, each as far as it goes{more}:");
            }
            for (i, (after, came)) in b.switches.iter().enumerate() {
                let end = if i + 1 == b.switches.len() { format!("{more}:") } else { ",".into() };
                match after.is_empty() {
                    true => say!("{indent}        first came `{came}`{end}"),
                    false => say!("{indent}        after `{after}` came `{came}`{end}"),
                }
            }
            let indent = format!("{indent}          ");
            b.failures.iter().for_each(|f| say_failure(&indent, f));
        }
    });
    (ran, bad)
}

/// What the checks would let through, said after the tests; the code the
/// command ends with.
fn test_holes(
    program: &leash::Program,
    reports: &[leash::testing::TestReport],
    failed: usize,
    holes: Option<&str>,
) -> i32 {
    // What the checks would let through: once a task, a text and a kind,
    // whatever the number of tests that show it.
    let mut found: Vec<&leash::runtime::Hole> = vec![];
    for h in reports.iter().flat_map(|r| &r.holes) {
        let known = found
            .iter()
            .any(|k| k.path == h.path && k.text == h.text && k.kind == h.kind);
        if !known {
            found.push(h);
        }
    }
    if holes == Some("off") || found.is_empty() {
        return if failed == 0 { 0 } else { 1 };
    }
    // What a model reads is said apart: the author chose it, and a
    // `judge` is the only check there is for what a text means.
    let (judged, open): (Vec<&leash::runtime::Hole>, Vec<&leash::runtime::Hole>) =
        found.into_iter().partition(|h| h.judged);
    if !open.is_empty() {
        say!();
        say!("checks that would let a wrong result through (wrong results made from what the tests hand in, played with no model):");
        show_holes(&open, false);
        say!("  to close one: name what the text must say, bound its length (`.words`), compare it with what the task read, or have a model read it (`ensure judge \"...\"`)");
    }
    if holes == Some("ask") {
        let blind = ask_judges(program, &judged);
        return if failed > 0 || blind { 1 } else { 0 };
    }
    if !judged.is_empty() {
        say!();
        say!("held by a `judge` or a `check` alone (a model or a tool is asked, and is not played here; nothing computed stands in the way):");
        show_holes(&judged, true);
        if judged.iter().any(|h| !h.judges.is_empty()) {
            say!("  to know whether a judge holds them: `leash test --holes ask` asks it for real");
        }
    }
    if failed > 0 || (holes == Some("fail") && !open.is_empty()) {
        1
    } else {
        0
    }
}

/// How many times each question is asked: a small model's verdict is not
/// the same twice.
const ASKED: u32 = 3;

/// `leash test --holes ask`: the wrong results only a `judge` stands
/// against are put to that judge, for real. Says whether one let any
/// through, or refused the result its own test hands in.
fn ask_judges(program: &leash::Program, judged: &[&leash::runtime::Hole]) -> bool {
    use leash::Host;
    let ask: Vec<&&leash::runtime::Hole> = judged
        .iter()
        .filter(|h| !h.judges.is_empty() && h.agent.is_some())
        .collect();
    let rest: Vec<&leash::runtime::Hole> = judged
        .iter()
        .filter(|h| h.judges.is_empty() || h.agent.is_none())
        .copied()
        .collect();
    say!();
    if ask.is_empty() {
        say!("no judge to ask: no wrong result rests on a `judge` alone");
    } else {
        say!(
            "asking each judge, for real, about the wrong results it alone stands against ({ASKED} times each)..."
        );
    }
    let mut host = leash::live::LiveHost::new(&program.file);
    // Yes to all of a task's judges is what lets a result through.
    let mut times = |h: &leash::runtime::Hole, about: &serde_json::Value| -> (u32, u32) {
        let (mut yes, mut silent) = (0, 0);
        for _ in 0..ASKED {
            // Each judge is asked, of each question; a quorum of yes holds.
            let said: Vec<Option<bool>> = h
                .judges
                .iter()
                .enumerate()
                .map(|(i, q)| {
                    let fallback = (h.agent.iter().cloned().collect::<Vec<_>>(), 1);
                    let (who, need) = h
                        .judge_by
                        .get(i)
                        .filter(|(w, _)| !w.is_empty())
                        .unwrap_or(&fallback);
                    let votes: Vec<Option<bool>> = who
                        .iter()
                        .map(|a| host.judge(a, &h.task, q, about))
                        .collect();
                    let yes = votes.iter().filter(|v| **v == Some(true)).count();
                    let none = votes.iter().filter(|v| v.is_none()).count();
                    if yes >= *need {
                        Some(true)
                    } else if yes + none >= *need && none > 0 {
                        None
                    } else {
                        Some(false)
                    }
                })
                .collect();
            if said.iter().any(Option::is_none) {
                silent += 1;
            } else if said.iter().all(|s| *s == Some(true)) {
                yes += 1;
            }
        }
        (yes, silent)
    };
    let mut through: Vec<String> = vec![];
    let mut held: Vec<String> = vec![];
    let mut refused: Vec<String> = vec![];
    let mut silent: Vec<String> = vec![];
    let mut tasks: Vec<&str> = vec![];
    let mut never = false;
    for h in &ask {
        if !tasks.contains(&h.path.as_str()) {
            tasks.push(&h.path);
            // The other side: a judge that says no to the right result
            // holds nothing either.
            let (yes, none) = times(h, &h.good);
            if none > 0 {
                silent.push(format!("  {}", h.path));
            } else if yes < ASKED {
                // Never a yes: it holds nothing. Now and then a no: each
                // costs a try, and lets nothing wrong through.
                never |= yes == 0;
                refused.push(format!(
                    "  {}\n      no {} time(s) in {ASKED} to {}{}",
                    h.path,
                    ASKED - yes,
                    leash::expr::short(&h.good, 60),
                    if yes == 0 {
                        ""
                    } else {
                        " (each such no costs a try)"
                    }
                ));
            }
        }
        let (yes, none) = times(h, &h.made);
        let what = match h.kind {
            "twenty" => h.what.clone(),
            _ => format!("{} ({})", h.what, h.shown),
        };
        if none > 0 {
            if !silent.iter().any(|s| s.trim() == h.path) {
                silent.push(format!("  {}", h.path));
            }
        } else if yes > 0 {
            let behind = if h.checked {
                " (a `check` is still asked after it)"
            } else {
                ""
            };
            through.push(format!(
                "  {}\n      `{}`: yes {yes} time(s) in {ASKED} to {what}{behind}",
                h.path, h.text
            ));
        } else {
            held.push(format!("  {}\n      `{}`: {what}", h.path, h.text));
        }
    }
    let blind = !through.is_empty() || never;
    if !through.is_empty() {
        say!();
        say!("a judge that says yes to a wrong result:");
        for l in &through {
            say!("{l}");
        }
        say!("  a judge that cannot say no is no check: have a stronger model judge (a task `by:` another agent, which answers yes or no), or find what can be computed");
    }
    if !refused.is_empty() {
        say!();
        say!("a judge that says no to the result its own test hands in:");
        for l in &refused {
            say!("{l}");
        }
    }
    if !held.is_empty() {
        say!();
        say!("held by its judge (no, {ASKED} times in {ASKED}):");
        for l in &held {
            say!("{l}");
        }
    }
    if !silent.is_empty() {
        say!();
        say!("a judge that gave no answer (its model could not be reached, or said neither yes nor no):");
        for l in &silent {
            say!("{l}");
        }
    }
    if !rest.is_empty() {
        say!();
        say!("held by a `check` alone (a tool is asked, and is not played here):");
        show_holes(&rest, true);
    }
    blind
}

/// The holes of each task, a line a text.
fn show_holes(found: &[&leash::runtime::Hole], judged: bool) {
    let mut tasks: Vec<&str> = vec![];
    for h in found {
        if !tasks.contains(&h.path.as_str()) {
            tasks.push(&h.path);
        }
    }
    for task in &tasks {
        say!("  {task}");
        let mut texts: Vec<&str> = vec![];
        for h in found.iter().filter(|h| h.path == *task) {
            if !texts.contains(&h.text.as_str()) {
                texts.push(&h.text);
            }
        }
        let of = |text: &str| -> Vec<&&leash::runtime::Hole> {
            found
                .iter()
                .filter(|h| h.path == *task && h.text == text)
                .collect()
        };
        // A text that takes a sentence about something else, and takes it
        // twenty times over, is read by no check at all.
        let open = |text: &str| {
            let kinds: Vec<&str> = of(text).iter().map(|h| h.kind).collect();
            kinds.contains(&"beside") && kinds.contains(&"twenty")
        };
        let unread: Vec<String> = texts
            .iter()
            .filter(|t| open(t))
            .map(|t| format!("`{t}`"))
            .collect();
        if !unread.is_empty() {
            say!(
                "      nothing computed reads what {} says{}",
                unread.join(", "),
                if judged {
                    ""
                } else {
                    ": an answer beside the point passes there, and so do a thousand words"
                }
            );
        }
        for text in texts.iter().filter(|t| !open(t)) {
            let ways: Vec<String> = of(text)
                .iter()
                .map(|h| match h.kind {
                    "twenty" => h.what.clone(),
                    _ => format!("{} ({})", h.what, h.shown),
                })
                .collect();
            let verb = if judged {
                "is held by it against"
            } else {
                "would pass as"
            };
            say!("      `{text}` {verb} {}", ways.join("; "));
        }
    }
}

/// `leash explain <program>`: what each agent is sent, word for word, as
/// the program's tests play it. Nothing a model is told is the engine's
/// secret: its task as the engine words it, the shape it must hand in,
/// and what it is told after a refusal.
fn cmd_explain(path: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let program = load(path)?;
    let (only_test, only_task) = (flags.get("test"), flags.get("task"));
    // What no line of the program says comes first: who does a task, what
    // its result is held to, what happens when it fails, what a loop tells.
    let rules_only = flags.contains_key("unsaid");
    if rules_only || (only_test.is_none() && only_task.is_none()) {
        println!("what this program leaves to the engine: no line of it says these\n");
        for l in leash::unsaid::unsaid(&program.file) {
            println!("  {l}");
        }
        println!();
        // The skills: what an agent that has one is told of it before it
        // loads it, and the files it may read once it has.
        if !program.file.skills.is_empty() {
            println!("skills: an agent that has one is told its name and what it is for, in its system text; it loads the rest itself (`load_skill`, `read_skill_file`), and no file of a skill is ever run\n");
            for l in leash::skills::listing(&program.file) {
                println!("  {l}");
            }
            println!();
        }
    }
    if rules_only {
        return Ok(0);
    }
    let reports = program.test();
    if reports.is_empty() {
        println!("no test in this program: `leash explain` shows what the agents are sent as a test plays them");
        return Ok(0);
    }
    let lines = |head: &str, text: &str| {
        println!("  {head}");
        for l in text.lines() {
            println!("    | {l}");
        }
    };
    let mut shown = 0;
    for r in &reports {
        if only_test.is_some_and(|t| !r.name.contains(t.as_str())) {
            continue;
        }
        let turns: Vec<&leash::testing::Exchange> = r
            .said
            .iter()
            .filter(|x| only_task.is_none_or(|t| &x.task == t))
            .collect();
        if turns.is_empty() {
            continue;
        }
        println!("test \"{}\"", r.name);
        // The first message of the attempt before, for each task: an
        // attempt that follows a refusal is shown by what it adds.
        let mut before: HashMap<&str, (&str, &str)> = HashMap::new();
        for x in turns.iter().copied() {
            shown += 1;
            println!();
            println!(
                "{}  (agent {}, attempt {}{})",
                x.path,
                x.agent,
                x.attempt,
                if x.turn > 0 {
                    format!(", turn {}", x.turn + 1)
                } else {
                    String::new()
                }
            );
            if x.turn == 0 {
                let own = x.messages.iter().position(|(who, _)| *who == "engine");
                let first = own.map_or("", |i| x.messages[i].1.as_str());
                match before.get(x.path.as_str()) {
                    // Another agent has it now: it is sent all of its own.
                    Some((by, last)) if x.attempt > 1 && *by == x.agent => {
                        let had: Vec<&str> = last.lines().collect();
                        let added: Vec<&str> = first.lines().filter(|l| !had.contains(l)).collect();
                        match added.is_empty() {
                            true => println!("  sent again"),
                            false => lines("sent again, with this added", &added.join("\n")),
                        }
                    }
                    _ => {
                        if !x.system.trim().is_empty() {
                            lines("system", &x.system);
                        }
                        for (who, m) in x.messages.iter().take_while(|(who, _)| *who != "engine") {
                            lines(&format!("said before, by the {who}"), m);
                        }
                        lines("sent", first);
                        if !x.shape.is_null() {
                            lines(
                                "to hand in (the shape the model is held to)",
                                &x.shape["properties"].to_string(),
                            );
                        }
                        if !x.tools.is_empty() {
                            println!("  tools it may call: {}", x.tools.join(", "));
                        }
                    }
                }
                before.insert(x.path.as_str(), (x.agent.as_str(), first));
                // What was said and done before it went to this agent.
                for (who, m) in own.map_or(&x.messages[..0], |i| &x.messages[i + 1..]) {
                    match *who {
                        "engine" => lines("and, to end with", m),
                        who => lines(&format!("said since, by the {who}"), m),
                    }
                }
            } else {
                // Later turns of an attempt: what came back since.
                // A turn that called tools and handed in is answered on both.
                let since = x.messages.iter().rev();
                let since: Vec<_> = since.take_while(|(who, _)| *who != "agent").collect();
                for (who, m) in since.into_iter().rev() {
                    match *who {
                        "submit" => lines("then, of what it handed in", m),
                        who => lines(&format!("then, from the {who}"), m),
                    }
                }
            }
            lines("the test has the agent answer", &x.answer);
            // A call the engine refused ends the attempt there: said, with
            // the rule that refused it, after the turn that made it.
            let last_turn = !turns
                .iter()
                .any(|y| y.path == x.path && y.attempt == x.attempt && y.turn > x.turn);
            if last_turn {
                for d in r
                    .denied
                    .iter()
                    .filter(|d| d.path == x.path && d.attempt == x.attempt)
                {
                    println!("  the engine refused `{}`: {}", d.tool, d.reason);
                }
            }
        }
        // The workflows the agents started as tools: their tasks are among
        // the turns above, under the task that started them.
        if !r.calls.is_empty() {
            println!();
            println!("workflows started as tools in this test:");
            for c in &r.calls {
                println!("  {}", c.said());
            }
        }
        println!();
    }
    if shown == 0 {
        println!(
            "nothing to show: no test plays {}",
            match (only_test, only_task) {
                (_, Some(t)) => format!("a task named `{t}`"),
                (Some(t), _) => format!("under a name that holds \"{t}\""),
                _ => "an agent".to_string(),
            }
        );
    }
    Ok(0)
}

fn cmd_plan(path: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let program = load(path)?;
    let workflow = flags.get("workflow").map(String::as_str);
    match flags.get("format").map(String::as_str) {
        None | Some("text") => {
            println!("plan {}", &program.plan[..12]);
            print!("{}", program.plan_text(workflow)?);
        }
        Some("json") => println!(
            "{}",
            serde_json::to_string_pretty(&program.plan_json(workflow)?)
                .map_err(|e| e.to_string())?
        ),
        Some(other) => return Err(format!("--format is `text` or `json`, not `{other}`")),
    }
    Ok(0)
}

fn json_flag(flags: &HashMap<String, String>, name: &str) -> Result<Value, String> {
    match flags.get(name) {
        Some(s) => serde_json::from_str(s).map_err(|e| match s.split_once('=') {
            // `--input name=Ana`: an input by its name has no dashes.
            Some((k, v))
                if name == "input" && k.chars().all(|c| c.is_alphanumeric() || c == '_') =>
            {
                format!("--input takes every input at once, as JSON (`--input '{{\"{k}\": ...}}'`); one by its name is written without it, `{k}={v}`")
            }
            _ => format!("--{name} takes JSON: {e}"),
        }),
        None => Ok(json!({})),
    }
}

/// `leash new <dir>`: a program that runs as it is, to start from.
fn cmd_new(dir: &str, agent: Option<&str>) -> Result<i32, String> {
    let main = std::path::Path::new(dir).join("main.leash");
    if main.exists() {
        return Err(format!(
            "{}: there is already a program here",
            main.display()
        ));
    }
    // What happens when a task is out of attempts: nobody is left in silence.
    let fail = "  on fail {\n    retry 2\n    notify owner \"The note could not be written\"\n    abort\n  }\n";
    let source = match agent {
        None => NEW_PROGRAM.to_string(),
        Some("anthropic") => NEW_AGENT.replace(
            "{AGENT}",
            "agent writer {\n  provider: anthropic\n  model:    \"claude-haiku-5-5\"\n  key:      ANTHROPIC_API_KEY      // the NAME of the variable: the key itself never goes in a program\n{FAIL}}",
        ),
        Some("local") => NEW_AGENT.replace(
            "{AGENT}",
            "agent writer {\n  provider: local\n  model:    hub::text::qwen_0_5b   // fetched once, then run on this machine: no account, no key\n{FAIL}}",
        ),
        Some(other) => {
            return Err(format!(
                "`--agent {other}`: a first agent is `anthropic` (a hosted model, with a key) or `local` (a small model on this machine, no key){}",
                leash::check::near(other, ["anthropic", "local"].into_iter())
            ))
        }
    };
    let source = source.replace("{FAIL}", fail);
    std::fs::create_dir_all(dir).map_err(|e| format!("{dir}: {e}"))?;
    std::fs::write(&main, source).map_err(|e| format!("{}: {e}", main.display()))?;
    println!("created {}", main.display());
    if agent.is_some() {
        // What a program keeps out of version control: its keys, and its runs.
        let ignore = std::path::Path::new(dir).join(".gitignore");
        if !ignore.exists() {
            let _ = std::fs::write(&ignore, ".env\n.leash/\n");
        }
    }
    println!("  leash test {dir}                plays its test: no model, no key, no network");
    match agent {
        Some("anthropic") => {
            println!("  echo 'ANTHROPIC_API_KEY=...' > {dir}/.env     your key, for the real run (kept out of git)");
            println!("  leash run {dir}                 asks the model");
        }
        Some(_) => {
            println!("  leash prepare {dir}             fetches the model and builds its server now (a few minutes, once)");
            println!(
                "  leash run {dir}                 asks the model (the first run does that too)"
            );
        }
        None => {
            println!("  leash run {dir}                 runs it");
            println!("  leash run {dir} name=Ana        with an input");
            println!("  leash new <dir> --agent anthropic|local   a program that asks a model");
        }
    }
    Ok(0)
}

/// `leash new --list`: the examples inside the binary.
fn cmd_new_list() -> Result<i32, String> {
    let names = templates::names();
    let width = names.iter().map(|n| n.len()).max().unwrap_or(0);
    for n in &names {
        println!("{n:<width$}  {}", templates::describe(n));
    }
    println!();
    println!("leash new <dir> --from <example>   writes one into <dir>");
    Ok(0)
}

/// `leash new <dir> --from <example>`: an example, written to a new folder.
fn cmd_new_from(pos: &[String], example: &str, other: bool) -> Result<i32, String> {
    if other {
        return Err(
            "`--from` is a program of its own: it takes no `--agent` and no `--workspace`".into(),
        );
    }
    let names = templates::names();
    if example.is_empty() || example == "yes" {
        return Err(format!("`--from` wants an example: {}", names.join(", ")));
    }
    if pos.len() != 1 {
        return Err("`leash new <dir> --from <example>`: one folder".into());
    }
    let dir = pos[0].as_str();
    if !names.contains(&example) {
        return Err(format!(
            "no example named `{example}`{}\n  the examples: {}",
            leash::check::near(example, names.iter().copied()),
            names.join(", ")
        ));
    }
    let target = std::path::Path::new(dir);
    if target.exists() {
        let empty = target.is_dir()
            && std::fs::read_dir(target)
                .map_err(|e| format!("{dir}: {e}"))?
                .next()
                .is_none();
        if !empty {
            return Err(format!("{dir}: exists and is not an empty folder"));
        }
    }
    let written = templates::write(example, dir)?;
    for rel in &written {
        println!("created {}", target.join(rel).display());
    }
    println!(
        "from the example `{example}`: {}",
        templates::describe(example)
    );
    println!();
    println!("next:");
    println!("  cd {dir}");
    let has = |name: &str| written.iter().any(|w| w == name);
    if has(".env.example") {
        println!("  cp .env.example .env            then fill in your keys (kept out of git)");
    }
    let needs_fetch = templates::files(example).iter().any(|(p, b)| {
        p.ends_with(".leash")
            && String::from_utf8_lossy(b)
                .lines()
                .any(|l| l.trim_start().starts_with("package ") && l.contains(" from \"http"))
    });
    if needs_fetch {
        println!("  leash fetch                     reads the packages it declares");
    }
    println!("  leash check                     what the compiler says of it");
    println!("  leash test                      plays its tests: no model, no key, no network");
    Ok(0)
}

/// `leash new --workspace shop`: an organization of two members that talk by
/// a signal, and tests that pass with no model.
fn cmd_new_workspace(dir: &str) -> Result<i32, String> {
    let root = std::path::Path::new(dir);
    if root.join(leash::workspace::FILE).exists() {
        return Err(format!(
            "{}: there is already a workspace here",
            root.join(leash::workspace::FILE).display()
        ));
    }
    let name: String = root
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("organization")
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let name = if name.chars().next().is_some_and(|c| c.is_alphabetic()) {
        name
    } else {
        format!("org_{name}")
    };
    let files = [
        (
            leash::workspace::FILE.to_string(),
            NEW_WORKSPACE.replace("{NAME}", &name),
        ),
        (
            "employees/writer/main.leash".to_string(),
            NEW_WRITER.to_string(),
        ),
        (
            "employees/editor/main.leash".to_string(),
            NEW_EDITOR.to_string(),
        ),
        (
            ".gitignore".to_string(),
            ".env\n.leash/\nruns/\n".to_string(),
        ),
    ];
    for (rel, text) in files {
        let path = root.join(&rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
        println!("created {}", path.display());
    }
    println!("  leash check {dir}              the members, and how they fit together");
    println!("  leash test {dir}               every member's tests: no model, no key, no network");
    println!(
        "  leash org {dir}                how the whole organization works (--format mermaid|json)"
    );
    println!("  leash serve {dir}              all members in one process, each with its own folder of runs");
    Ok(0)
}

const NEW_WORKSPACE: &str = r#"// An organization: each member is a program of its own, in a folder of its
// own, and runs alone as any program does. What passes between them is a
// signal, typed and on record, and nothing else.
//
//   leash check .    the members, and how they fit together
//   leash test .     every member's tests
//   leash org .      how the whole thing works
//   leash serve .    all of them in one process

workspace {NAME} {
  goal:    "Drafts are written, then reviewed"
  members: ["employees/writer", "employees/editor"]
}
"#;

const NEW_WRITER: &str = r#"// The writer says when a draft is ready. What a member makes `public` is its
// contract with the others: the signal, and the type it carries.

public type Draft { title: Text, words: Int }

public signal draft_ready: Draft

workflow write(title: Text = "Notes") -> Text {
  let draft = Draft { title: title, words: 120 }
  say "draft ready: {title}"
  emit draft_ready(draft)
  return title
}

test "a draft is written and said to be ready" {
  run write(title: "Spring menu")
  expect done
  expect emitted draft_ready
}
"#;

const NEW_EDITOR: &str = r#"// The editor reviews each draft the writer says is ready. `use` names what
// it takes from another member: only what that member made `public`.

use roles { editor }
use writer { draft_ready }

workflow review(draft: Draft) -> Text {
  on signal draft_ready as editor
  say "reviewing {draft.title} ({draft.words} words)"
  return "reviewed: {draft.title}"
}

test "a draft is reviewed" {
  run review(draft: Draft { title: "Spring menu", words: 120 }) as editor
  expect done
  expect result == "reviewed: Spring menu"
}
"#;

const NEW_AGENT: &str = r#"// A Leash program with one agent.
//
//   leash test .    plays the whole loop with scripted answers: no model, no key
//   leash run .     asks the real model
//
// The task says what "done" means. The model cannot declare it: only the
// checks can, and a note that fails one is refused and asked for again.

{AGENT}

use roles { owner }

task greet(name: Text) -> note: Text {
  goal: "Write one friendly sentence welcoming {name} to the team"
  ensure note.contains(name)   else "the note names the person"
  ensure note.words >= 4       else "a sentence, not a word"
  ensure note.words <= 30      else "at most thirty words"
}

main(name: Text = "Ana") {
  agent: writer

  run greet(name) -> note
  ensure note.exists
  return note
}

test "a note that is too long is refused, then accepted" {
  run main() as owner
  task greet
    returns "Welcome to the team, we are so very glad to have you with us, and we hope that your first weeks here will be the start of something long and good, for everyone."
    then returns "Welcome to the team, Ana!"
  expect done
  expect result == "Welcome to the team, Ana!"
  expect event ensure.failed in greet
}
"#;

const NEW_PROGRAM: &str = r#"// A Leash program. `leash run` plays the workflow named `main`.
//
// This one asks no agent: it computes and says. To hand work to a model,
// declare an `agent`, give the workflow tasks, and say what "done" means
// with `ensure` (see SPEC.md).

workflow main(name: Text = "world") -> Text {
  let greeting = "Hello, {name}!"
  say greeting
  return greeting
}

test "it greets whoever it is given" {
  run main(name: "Ana")
  expect done
  expect result == "Hello, Ana!"
}
"#;

fn cmd_run(path: &str, flags: &HashMap<String, String>, words: &[String]) -> Result<i32, String> {
    if !matches!(
        flags.get("unchecked").map(String::as_str),
        None | Some("say" | "fail")
    ) {
        return Err("--unchecked takes `say` (the default) or `fail`".into());
    }
    // `--tenant ID`: the run is kept in the tenant's folder,
    // `<runs>/tenants/ID` (`--runs`, `.leash/runs` by default). A journal
    // named with no folder is put there; one named elsewhere is refused by
    // the engine, which will not keep a tenant's run beside another's.
    let tenant = flags.get("tenant").cloned();
    let tenant_dir = match &tenant {
        Some(t) => {
            let root = flags
                .get("runs")
                .map(String::as_str)
                .unwrap_or(".leash/runs");
            Some(leash::tenant::dir_of(std::path::Path::new(root), t)?)
        }
        None => None,
    };
    let owned;
    let flags = match (&tenant_dir, flags.get("journal")) {
        (Some(d), Some(j))
            if std::path::Path::new(j)
                .parent()
                .is_none_or(|p| p.as_os_str().is_empty()) =>
        {
            let mut f = flags.clone();
            f.insert("journal".into(), d.join(j).to_string_lossy().to_string());
            owned = f;
            &owned
        }
        _ => flags,
    };
    let program = load(path)?;
    // A run that began on an earlier version of the program finishes on it:
    // it is read back from the versions kept beside its journal.
    let program = match flags.get("journal") {
        Some(j) => match leash::versions::on(&program, j)? {
            Some(old) => {
                if !flags.get("quiet").is_some_and(|v| v != "no") {
                    println!(
                        "-- this run is on version {}; the program is now {}. It finishes on its own version",
                        &old.plan[..12],
                        &program.plan[..12]
                    );
                }
                old
            }
            None => program,
        },
        None => program,
    };
    // `--model`: the run on one model, every agent that asks a provider's.
    let program = match flags.get("model") {
        Some(m) => {
            let mut p = program;
            for line in leash::on_model::put_on(&mut p, m)? {
                eprintln!("{line}");
            }
            p
        }
        None => program,
    };
    // After the program: a workflow's name, and inputs written `name=value`.
    let mut named = flags.get("workflow").cloned();
    let mut inputs = json_flag(flags, "input")?;
    let mut given: Vec<(String, String)> = vec![];
    // A text that is no name, after the program or the workflow: what goes in
    // its one input (`leash run . "find me errors"`).
    let word = |s: &str| {
        let fits = |c: char| c.is_ascii_alphanumeric() || "_:.-".contains(c);
        !s.is_empty() && s.chars().all(fits)
    };
    let alone = |named: Option<&str>| {
        let its = program.startable(named).ok()?;
        let [p] = &its.params[..] else { return None };
        Some(p.name.clone())
    };
    for w in words {
        let pair = w.split_once('=').filter(|(k, _)| word(k));
        if pair.is_none() && !word(w) && given.is_empty() {
            if let Some(input) = alone(named.as_deref()) {
                given.push((input, w.clone()));
                continue;
            }
        }
        match pair {
            // `report=@notes/q3.md`: the text of a file, for an input too
            // long to write on a line. A text that begins with `@` is
            // written `@@`.
            Some((k, v)) if v.starts_with("@@") => given.push((k.to_string(), v[1..].to_string())),
            Some((k, v)) if v.starts_with('@') => {
                let text = std::fs::read_to_string(&v[1..]).map_err(|e| {
                    format!("`{w}`: {}: {e} (`{k}=@file` reads a file; a text that begins with @ is written `{k}=@{v}`)", &v[1..])
                })?;
                given.push((k.to_string(), text));
            }
            Some((k, v)) => given.push((k.to_string(), v.to_string())),
            None if named.is_none() => named = Some(w.clone()),
            None => {
                return Err(format!(
                    "`{w}`: one workflow at a time (inputs are written name=value)"
                ))
            }
        }
    }
    // A run that already exists is resumed as what it is: its own workflow
    // and the role that started it, unless the command says otherwise (and
    // is then held to them). Found on a real run: resuming one whose
    // workflow was not `main` was refused, the command having assumed it.
    let begun = flags
        .get("journal")
        .and_then(|j| leash::journal::text(j).ok())
        .and_then(|t| serde_json::from_str::<Value>(t.lines().next()?).ok())
        .filter(|e| e["kind"] == "run.started")
        .map(|e| e["data"].clone());
    if let (None, Some(d)) = (&named, &begun) {
        named = d["workflow"].as_str().map(String::from);
    }
    // A new run is started from outside the program; a run already begun
    // goes on with what it began as.
    let wf = if begun.is_none() {
        program.to_begin(named.as_deref())?
    } else {
        program.workflow(named.as_deref())?
    };
    // `--file a.csv`, as many programs take what they are given: said, or
    // the run ends on a missing input that is there to see on the line.
    let dashed = wf.params.iter().find(|p| {
        begun.is_none()
            && flags.contains_key(&p.name)
            && inputs[p.name.as_str()].is_null()
            && !given.iter().any(|(k, _)| *k == p.name)
    });
    if let Some(p) = dashed.filter(|p| p.default.is_none()) {
        return Err(format!(
            "input `{0}` is missing: an input is written without dashes, `{0}={1}`",
            p.name, flags[&p.name]
        ));
    }
    // Each input is read as what the workflow says it is: `name=42` is the
    // text "42" where a Text is expected, and the number where an Int is.
    for (k, v) in given {
        let ty = (wf.params.iter())
            .find(|p| p.name == k)
            .map(|p| program.file.solid(&p.ty));
        let text = matches!(
            ty,
            Some(
                leash::ast::Type::Text
                    | leash::ast::Type::Url
                    | leash::ast::Type::Audio
                    | leash::ast::Type::Image
                    | leash::ast::Type::Video
                    | leash::ast::Type::Document
                    | leash::ast::Type::Model3D
                    | leash::ast::Type::File
            )
        );
        // `token=SHOP_KEY`: as a program names its keys. Written out, it would
        // stand in the shell's history and in the list of what runs here.
        if matches!(ty, Some(leash::ast::Type::Secret)) {
            let read = words.iter().any(|w| w.starts_with(&format!("{k}=@")));
            let its = match read {
                true => Some(v.trim_end_matches(['\r', '\n']).to_string()),
                false => std::env::var(&v).ok(),
            };
            let its = its.filter(|s| !s.is_empty()).ok_or_else(|| match read {
                true => format!("input `{k}`: the file is empty"),
                false => format!("input `{k}` is a `Secret`: say the name of the variable that holds it, `{k}=SHOP_KEY`, or a file, `{k}=@key.txt`. No variable of the name given is set"),
            })?;
            inputs[k.as_str()] = Value::String(its);
            continue;
        }
        // `level=2`, where the choices are "1", "2" and "3".
        let chosen = matches!(ty, Some(leash::ast::Type::Named(n)) if program
            .file
            .type_decl(n)
            .is_some_and(|d| d.choices.contains(&v)));
        let text = text || chosen;
        // `outcome=Skipped`: a shape of an enum that carries nothing, by
        // its name. One that carries something is written as JSON.
        let shape = match ty {
            Some(leash::ast::Type::Named(n)) => program
                .file
                .type_decl(n)
                .and_then(|d| d.variants.iter().find(|x| x.tag() == v))
                .map(|x| serde_json::json!({"is": x.tag()})),
            _ => None,
        };
        inputs[k.as_str()] = if text {
            Value::String(v)
        } else if let Some(shape) = shape {
            shape
        } else if let (Some(leash::ast::Type::Money), Ok(m)) = (ty, leash::money::Money::parse(&v))
        {
            m.value()
        } else {
            serde_json::from_str(&v).unwrap_or(Value::String(v))
        };
    }
    // Who runs it: said with --as, or else the first role allowed to, or
    // the program's first role in the order it writes them (not the role a
    // signal or ready work begins it as). A program with no roles needs none.
    let role = match (
        flags.get("as"),
        begun.as_ref().and_then(|d| d["by"].as_str()),
    ) {
        (Some(r), _) => r.clone(),
        (None, Some(by)) => by.to_string(),
        (None, None) => wf
            .body
            .access
            .as_ref()
            .and_then(|a| a.run.first().cloned())
            .or_else(|| program.file.roles_written.first().cloned())
            .unwrap_or_default(),
    };
    let role = &role;
    let quiet = flags
        .get("quiet")
        .is_some_and(|v| !matches!(v.as_str(), "no" | "false" | "off"));
    let context = json_flag(flags, "context")?;
    if let Some(m) = program.missing_keys_of(&wf.name) {
        if quiet || !typed_in(&program.unset_for(&wf.name)) {
            return Err(m);
        }
    }
    if flags.contains_key("background") {
        return run_in_background(path, flags);
    }
    // In a terminal the run is shown as its plan, a tree kept up to date;
    // anywhere else (a pipe, a log, `--view lines`) as one line an event.
    let tree = !quiet
        && match flags.get("view").map(String::as_str) {
            Some("tree") => true,
            Some("lines") => false,
            Some(other) => return Err(format!("--view {other}: tree or lines")),
            None => {
                use std::io::IsTerminal;
                std::io::stdout().is_terminal()
                    && std::env::var("TERM").map_or(true, |t| t != "dumb")
            }
        };
    // A run shown as a tree is kept: a question it asks can be answered
    // right here, and the run goes on from where it stood.
    let journal: Option<String> = match flags.get("journal") {
        Some(j) => Some(j.clone()),
        // A tenant's run is always kept, in the tenant's folder.
        None if tenant_dir.is_some() => {
            let dir = tenant_dir.clone().unwrap();
            leash::private::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            Some(fresh_journal(&dir, &wf.name)?)
        }
        // One that knows of other runs is kept beside them, where `leash
        // emit` and `leash runs` have theirs; one that may wait for somebody
        // to sign in, where `leash connect` keeps who did.
        None if flags.contains_key("runs")
            || leash::others::knows(&program.file, wf)
            || leash::accounts::sets(&program.file).next().is_some() =>
        {
            let dir = std::path::PathBuf::from(flags.get("runs").map_or("runs", String::as_str));
            leash::private::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            Some(fresh_journal(&dir, &wf.name)?)
        }
        None if tree => {
            let dir = std::path::Path::new(".leash").join("runs");
            leash::private::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            Some(fresh_journal(&dir, &wf.name)?)
        }
        None => None,
    };
    // A new run of a tenant is held to its quota (the runs it may begin in
    // a window; what is playing at once is the server's to count).
    if let (Some(t), Some(d), true) = (&tenant, &tenant_dir, begun.is_none()) {
        // The profile, where a file holds it: a tenant with none (or a wrong
        // one) is refused before a folder or a journal is made for it.
        let admitted = (|| {
            if program
                .file
                .tenant
                .as_ref()
                .is_some_and(|x| x.tool.is_none())
            {
                leash::tenant::from_file(&program.file, t)?;
            }
            leash::private::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
            leash::tenant::admit(&program.file, t, d, leash::inbox::now_ms(), 0)
        })();
        if let Err(e) = admitted {
            // The empty journal made for it goes with the refusal.
            if let (None, Some(j)) = (flags.get("journal"), &journal) {
                let _ = std::fs::remove_file(j);
            }
            return Err(e);
        }
    }
    // A `spawn` step begins a process of its own, on a journal beside this
    // run's, and this run goes on without it.
    let beside = journal
        .as_deref()
        .and_then(|j| std::path::Path::new(j).parent().map(|d| d.to_path_buf()))
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    let env_file = flags.get("env-file").cloned();
    let on_model = flags.get("model").cloned();
    let folder = beside.clone();
    // The runs this one begins, or wakes, look for its locks where it does.
    if let Some(t) = flags.get("transport") {
        std::env::set_var("LEASH_TRANSPORT", t);
    }
    let meet = meet_of(
        &program,
        path,
        flags,
        &beside,
        tenant.as_deref().unwrap_or(""),
    )?;
    let program_path = path.to_string();
    let origin = match flags.contains_key("origin") {
        true => Some(json_flag(flags, "origin")?),
        false => None,
    };
    let view = tree.then(|| {
        let mut v = leash::view::View::new(&program.file, wf);
        v.journal = journal.clone();
        if let Some(j) = &journal {
            v.load(j);
        }
        std::sync::Arc::new(std::sync::Mutex::new(v))
    });
    // With a person at the keyboard: keys move through the tree, open a
    // step, and answer the run's questions with one key.
    let keyboard = match (&view, &journal) {
        (Some(v), Some(j))
            if {
                use std::io::IsTerminal;
                std::io::stdin().is_terminal()
            } =>
        {
            leash::view::Keyboard::start(
                v.clone(),
                format!(
                    "stopped here. The run is kept: go on with  leash run {path} --journal {j}"
                ),
                {
                    let (path, j, role) = (path.to_string(), j.clone(), role.clone());
                    Box::new(move || {
                        let why = "stopped at the keyboard";
                        leash::cancel(&load(&path)?, &j, &role, why).map(|_| ())
                    })
                },
            )
        }
        _ => None,
    };
    // What it does, told as it does it.
    let (told_live, pieces) = trace_events(flags)?;
    if told_live {
        let to = trace_to(flags);
        if to.is_empty() {
            return Err("--trace-events goes with --trace".into());
        }
        let (service, words) = (trace_service(flags), trace_words(flags)?);
        let to = to.into_iter().enumerate();
        let to = to.map(|(nth, url)| leash::trace_out::To {
            url,
            nth,
            service: service.clone(),
            words,
            events: true,
            pieces,
        });
        leash::trace_out::begin(to.collect())?;
    }
    if journal.is_some() {
        let its = journal.as_ref();
        begin_left(&program, &program_path, &beside, env_file.as_ref(), its);
    }
    // The signals it was last played for, and may have refused.
    let mut heard: Vec<String> = vec![];
    let mut stood: Option<Value> = None;
    loop {
        let beside = beside.clone();
        let program_path = program_path.clone();
        let env_file = env_file.clone();
        let board = leash::board::FileBoard(beside.join("board.json"));
        let (signal_dir, signal_program_path, signal_env) =
            (beside.clone(), program_path.clone(), env_file.clone());
        let (stop_dir, stop_path, stop_env) =
            (beside.clone(), program_path.clone(), env_file.clone());
        let on_model = on_model.clone();
        let seen = view.clone();
        let traced = trace_to(flags);
        let went_by = std::sync::Arc::new(std::sync::Mutex::new(Vec::<serde_json::Value>::new()));
        let mut buses = leash::bus::all(
            &program.file,
            journal.is_some().then_some(beside.as_path()),
            "",
            tenant.as_deref().unwrap_or(leash::tenant::DEFAULT),
        )?;
        let mut engine = Engine::live(&program)
            .print_events(!quiet && !tree)
            .on_event(move |ev| {
                // With --quiet, only what the program says.
                if quiet && ev["kind"] == "said" {
                    println!("{}", ev["data"]["text"].as_str().unwrap_or(""));
                }
                if let Some(v) = &seen {
                    v.lock().unwrap_or_else(|e| e.into_inner()).apply(ev);
                }
            })
            .board(board)
            .meet(meet.clone())
            .on_stopped(move |run| {
                // One that waits is played now, only to be wound up.
                let journal = stop_dir.join(format!("{run}.jsonl"));
                let _ = wake(&journal, &stop_path, stop_env.as_ref());
            })
            .on_signal(move |sig| {
                // What this run emits wakes the runs that wait for it, each in
                // a process of its own, and begins what was gathered once its
                // window is over.
                for waiting in leash::hearing::waiting_for(&signal_dir, sig) {
                    let _ = wake(&waiting, &signal_program_path, signal_env.as_ref());
                }
                if let Some(p) = as_it_stands(&signal_program_path) {
                    let _ = tick_now(&p, &signal_program_path, &signal_dir, signal_env.as_ref());
                }
            })
            .on_spawn(begins(beside, program_path, env_file, on_model));
        if let Some(said) = flags.get("trial") {
            engine = engine.trials(leash::trial::Take::read(&program.file, said)?);
        }
        if let Some(o) = &origin {
            engine = engine.origin(o.clone());
        }
        if let Some(j) = &journal {
            engine = engine.journal(j);
        } else if !traced.is_empty() || !buses.is_empty() {
            // Kept nowhere: what is traced is what went by.
            let went_by = went_by.clone();
            engine = engine.on_event(move |ev| went_by.lock().unwrap().push(ev.clone()));
        }
        if told_live {
            match &journal {
                Some(j) => leash::trace_out::walks(j),
                None => leash::trace_out::walks_here(went_by.clone()),
            }
        }
        if let Some(t) = &tenant {
            engine = engine.tenant(t);
        }
        // What the last answer streamed to the terminal has shown.
        let on_screen: std::sync::Arc<std::sync::Mutex<String>> = Default::default();
        // `--stream yes`: the models' answers as they come, on the error output
        // so that what the run prints stays as it was; `--stream thinking`
        // shows their thinking too. Beside a journal, the pieces are also kept
        // in `<journal>.stream`, where the server's feed reads them.
        if let Some(mode) = flags
            .get("stream")
            .filter(|v| !matches!(v.as_str(), "no" | "false" | "off"))
        {
            let thinking = mode == "thinking";
            let shown: leash::host::Sink = if let Some(v) = &view {
                // Shown in the tree, under the step that writes it.
                let v = v.clone();
                std::sync::Arc::new(move |p: &leash::host::Piece| {
                    if p.kind != "part" && (p.kind != "thinking" || thinking) {
                        v.lock().unwrap_or_else(|e| e.into_inner()).piece(p);
                    }
                })
            } else {
                let last = std::sync::Mutex::new(String::new());
                let on_screen = on_screen.clone();
                std::sync::Arc::new(move |p: &leash::host::Piece| {
                    use std::io::Write;
                    if p.kind == "part" || (p.kind == "thinking" && !thinking) {
                        return;
                    }
                    let mut last = last.lock().unwrap();
                    let at = format!("{}#{}.{}:{}", p.path, p.attempt, p.turn, p.kind);
                    let mut shown = on_screen.lock().unwrap_or_else(|e| e.into_inner());
                    if *last != at {
                        shown.clear();
                    }
                    if p.kind == "text" {
                        shown.push_str(&p.text);
                    }
                    drop(shown);
                    let mut err = std::io::stderr().lock();
                    if *last != at {
                        let head = match p.kind {
                            "thinking" => format!("\n[{} thinking] ", p.task),
                            "tool" => format!("\n[{} calls] ", p.task),
                            _ => format!("\n[{}] ", p.task),
                        };
                        let _ = write!(err, "{head}");
                        *last = at;
                    } else if p.kind == "tool" {
                        // Another call of the same turn.
                        let _ = write!(err, ", ");
                    }
                    let _ = write!(err, "{}", p.text);
                    let _ = err.flush();
                    leash::host::LINE_OPEN
                        .store(!p.text.ends_with('\n'), std::sync::atomic::Ordering::SeqCst);
                })
            };
            let sink = match &journal {
                _ if pieces => leash::stream_both(shown, kept_pieces(&journal)),
                Some(j) => leash::stream_both(shown, leash::stream_file(j)),
                None => shown,
            };
            engine = engine.stream(sink);
        } else if pieces {
            // Shown nowhere here: only told in the trace.
            engine = engine.stream(kept_pieces(&journal));
        }
        if let Some(who) = flags.get("who") {
            leash::staff::known(&program.file, role, who)?;
        }
        let screen = view.clone().map(leash::view::Screen::start);
        let run = engine.starter(flags.get("who").map(String::as_str)).run(
            Some(&wf.name),
            &inputs,
            &context,
            role,
        );
        if let Some(s) = screen {
            s.finish();
        }
        // What the runs that are over were given is forgotten.
        if leash::secrets::any(&program.file) {
            if let Some(dir) = journal
                .as_deref()
                .and_then(|j| std::path::Path::new(j).parent())
            {
                leash::secrets::sweep(dir);
            }
        }
        // One that did not begin leaves nothing behind.
        if let (None, Some(j)) = (flags.get("journal"), &journal) {
            if std::fs::metadata(j).is_ok_and(|m| m.len() == 0)
                && !matches!(&run, Ok(r) if !matches!(r.outcome, Outcome::Failed(_)))
            {
                let _ = std::fs::remove_file(j);
            }
        }
        let run = run?;
        // What a streamed answer left open: what follows has its own line.
        leash::host::end_line();
        // A signal that arrived while it walked to where it waits is taken
        // now: nobody else is going to play it.
        if let (Outcome::Waiting, true, Some(j)) = (
            &run.outcome,
            run.pending.is_empty() && run.held.is_none(),
            journal.as_deref(),
        ) {
            let came = leash::signals_to_hear(j);
            if !came.is_empty() && came != heard && !tree {
                heard = came;
                continue;
            }
            // So is a note or a figure it waits for, written meanwhile.
            let changed = leash::changed_for(j, stood.as_ref()).filter(|_| !tree);
            if changed.is_some() {
                stood = changed;
                continue;
            }
        }
        if let (false, Some(j)) = (matches!(run.outcome, Outcome::Waiting), &journal) {
            tell_who_waits(&program.file, j, path, flags.get("env-file"));
        }
        // What it said goes to those who are told. What does not go now is in
        // its journal, and a server over the same folder sends it.
        for bus in &mut buses {
            let sent = match journal.as_deref() {
                Some(j) => bus
                    .send(Some(std::path::Path::new(j)))
                    .map_err(|(_, m, _)| {
                        format!("{m}; `leash serve` over the same folder sends it")
                    }),
                None => bus.send_said(&went_by.lock().unwrap()),
            };
            if let Err(m) = sent {
                eprintln!("events {}: not sent: {m}", bus.name());
            }
        }
        if told_live {
            let of = journal.as_deref();
            leash::trace_out::stands(of.unwrap_or(leash::trace_out::KEPT_NOWHERE));
            leash::trace_out::flush();
        }
        // A run that has ended is sent to the collector named: a trace of a
        // run still waiting on a person is sent when it ends.
        if !traced.is_empty() && !matches!(run.outcome, Outcome::Waiting) {
            let events = match journal.as_deref() {
                Some(j) => leash::trace::read(j),
                None => Ok(std::mem::take(&mut *went_by.lock().unwrap())),
            };
            let made = events.and_then(|ev| {
                leash::trace::otlp_with(&ev, &trace_service(flags), trace_words(flags)?)
            });
            // One that does not take it keeps it from none of the others.
            let sent: Vec<Result<(), String>> = match &made {
                Ok(t) => (traced.iter().enumerate())
                    .map(|(nth, to)| leash::trace::send(t, to, nth))
                    .collect(),
                Err(e) => vec![Err(e.clone())],
            };
            for e in sent.into_iter().filter_map(Result::err) {
                eprintln!("the trace was not sent: {e}");
            }
        }
        if tree {
            let code = told_in_tree(
                &program,
                path,
                journal.as_deref(),
                role,
                &run,
                keyboard.as_ref(),
                flags.get("unchecked").is_some_and(|u| u == "fail"),
            )?;
            match code {
                // Answered here: the run goes on, in this same view, which
                // reads the answer from the journal it was written to.
                None => {
                    if let Some(v) = &view {
                        v.lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .reload(&program.file, wf);
                    }
                    continue;
                }
                Some(code) => return Ok(code),
            }
        }
        // The application's own code that failed on the way: the run went
        // on, and whoever reads its end alone is told. With --quiet the
        // output is what the program says, and this is said beside it.
        let aside = |line: String| {
            if quiet {
                eprintln!("{line}");
            } else {
                println!("{line}");
            }
        };
        let handlers = leash::unchecked::handlers_said(&run.handlers_failed);
        return match run.outcome {
            Outcome::Done(v) => {
                let shown = match &v {
                    Value::String(t) if quiet => t.clone(),
                    other => serde_json::to_string_pretty(other).unwrap_or_default(),
                };
                let next = journal
                    .as_deref()
                    .and_then(|j| leash::journal::ending(std::path::Path::new(j)).ok()?.over)
                    .and_then(|over| Some(over["data"]["goes_on"].as_str()?.to_string()));
                match next {
                    Some(id) => aside(format!(
                        "-- done: run {} goes on in its place",
                        folder.join(format!("{id}.jsonl")).display()
                    )),
                    // The last answer, streamed to this same terminal, is
                    // the result: it is there already, and is not said twice.
                    None if there_already(&on_screen, &v) => {
                        if !quiet {
                            println!("-- done: the answer above");
                        }
                    }
                    None if quiet => println!("{shown}"),
                    None => println!("-- done\n{shown}"),
                }
                // What "done" does not cover. With --quiet the result alone
                // is on the output, and this is said beside it.
                handlers.into_iter().for_each(aside);
                leash::unchecked::said(&run.unchecked)
                    .into_iter()
                    .for_each(aside);
                match flags.get("unchecked").map(String::as_str) {
                    Some("fail") if !run.unchecked.is_empty() => Ok(4),
                    _ => Ok(0),
                }
            }
            Outcome::Waiting if run.held.is_some() => {
                println!("-- held: {}", run.held.unwrap_or_default());
                println!("{HELD}");
                Ok(1)
            }
            Outcome::Waiting if held_by(journal.as_deref()).is_some() => {
                println!(
                    "-- paused by {}",
                    held_by(journal.as_deref()).unwrap_or_default()
                );
                Ok(2)
            }
            Outcome::Waiting
                if run.pending.is_empty() && parked_until(journal.as_deref()).is_some() =>
            {
                let said = timer_said(journal.as_deref());
                match said.strip_prefix("waiting ") {
                    Some(what) => println!("-- waiting {what}"),
                    None => println!("-- waiting: {said}"),
                }
                gone_off(journal.as_deref()).into_iter().for_each(aside);
                Ok(2)
            }
            Outcome::Waiting if run.pending.is_empty() => {
                println!("-- waiting for a signal or a moment, with no journal: this run cannot go on. Kept with `--journal run.jsonl`, it is gone on with by the same command; `leash serve` goes on with it by itself");
                Ok(2)
            }
            Outcome::Waiting => {
                println!("-- waiting for a human");
                for ev in &run.pending {
                    print_ask(&ev["data"]);
                }
                gone_off(journal.as_deref()).into_iter().for_each(aside);
                Ok(2)
            }
            Outcome::Failed(m) => {
                println!("-- failed: {m}");
                if let Some(at) = &run.broke {
                    println!("   at {at}");
                }
                handlers.into_iter().for_each(aside);
                Ok(1)
            }
            Outcome::Cancelled(who) => {
                println!("-- {}", who.told());
                handlers.into_iter().for_each(aside);
                Ok(3)
            }
        };
    }
}

/// What is said of a run whose record could not be written.
const HELD: &str = "   nothing was done past what is on its record: once that is seen to, the same command goes on from there";

/// The runs this one began (`spawn`) that are not over: each is played by a
/// program of its own, which stays when this one is back at the prompt.
fn gone_off(journal: Option<&str>) -> Option<String> {
    let journal = journal?;
    let dir = std::path::Path::new(journal).parent()?;
    let mut on: Vec<String> = leash::spawned(journal).ok()?;
    on.retain(|id| {
        let its = leash::status(&dir.join(format!("{id}.jsonl")).to_string_lossy());
        let state = its.ok().and_then(|s| s["state"].as_str().map(String::from));
        !matches!(state.as_deref(), Some("done" | "failed" | "cancelled"))
    });
    let shown = match dir.to_string_lossy() {
        d if d.is_empty() => ".".to_string(),
        d => d.to_string(),
    };
    match &on[..] {
        [] => None,
        [one] => Some(format!(
            "   the run it began, {one}, goes on by itself, in a program of its own: `leash runs {shown}` shows it, `leash cancel` stops it"
        )),
        all => Some(format!(
            "   {} of the runs it began go on by themselves, each in a program of its own: `leash runs {shown}` shows them, `leash cancel` stops one",
            all.len()
        )),
    }
}

/// What a run parked on a `wait` says: until when, and what goes on with it.
fn parked_until(journal: Option<&str>) -> Option<i64> {
    journal
        .and_then(|j| leash::status(j).ok())
        .and_then(|s| s["wakes_at"].as_i64())
}

/// What a run waiting for a signal says: which, until when.
fn waiting_for_said(status: &Value, w: &Value) -> String {
    let until = leash::inbox::looked_at(status, w)
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|t| t.format(" until %Y-%m-%d %H:%M UTC").to_string())
        .unwrap_or_default();
    let fits = match w["match"].as_object() {
        Some(m) if !m.is_empty() => format!(
            " ({})",
            m.iter()
                .map(|(k, v)| format!("{k} = {}", v.as_str().unwrap_or("")))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        _ => String::new(),
    };
    match w["signal"].as_str() {
        Some(s) => format!("waiting for signal {s}{fits}{until}"),
        None => format!("following: the next look at{}", until.replace(" until", "")),
    }
}

/// What a run that waits until something holds says: what, until when.
fn waiting_until_said(w: &Value) -> String {
    let until = w["until"]
        .as_i64()
        .filter(|_| w["open"] != true)
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|t| t.format(", at most until %Y-%m-%d %H:%M UTC").to_string())
        .unwrap_or_default();
    if let Some(set) = w["connect"]["set"].as_str() {
        let whose = w["connect"]["for"].as_str().unwrap_or("");
        return format!(
            "waiting for {whose} to sign in to `{set}`{until} (`leash connect <program> {set} --for {whose}`, or the link of its server)"
        );
    }
    format!("waiting until {}{until}", w["cond"].as_str().unwrap_or(""))
}

/// What a run waiting for a lock says: which, who holds it, until when.
fn waiting_for_lock_said(w: &Value) -> String {
    let locks = w["locks"].as_array().into_iter().flatten();
    let locks: Vec<&str> = locks.filter_map(Value::as_str).collect();
    let until = w["until"]
        .as_i64()
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|t| t.format("%Y-%m-%d %H:%M UTC").to_string())
        .unwrap_or_default();
    format!(
        "waiting for {} until {until}: {}",
        locks.join(if w["any"] == true { " or " } else { ", " }),
        leash::lock::who(&w["by"])
    )
}

/// What a run held until a limit has room says: which limit, until when.
fn waiting_for_room_said(w: &Value) -> String {
    let until = w["until"]
        .as_i64()
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|t| t.format("%Y-%m-%d %H:%M:%S UTC").to_string())
        .unwrap_or_default();
    format!(
        "waiting for room under `{}` until {until}",
        w["limit"].as_str().unwrap_or("")
    )
}

fn timer_said(journal: Option<&str>) -> String {
    let status = journal
        .and_then(|j| leash::status(j).ok())
        .unwrap_or_default();
    let waits = status["waits_for"].as_array().cloned().unwrap_or_default();
    if let Some(w) = status["waits_lock"].as_array().and_then(|w| w.first()) {
        return format!(
            "{}; `leash serve` goes on with it as soon as it is let go of, or play it again with `leash run <program> --journal {}`",
            waiting_for_lock_said(w),
            journal.unwrap_or("RUN.jsonl")
        );
    }
    if let Some(w) = status["waits_until"].as_array().and_then(|w| w.first()) {
        if w["connect"].is_object() {
            return format!(
                "{}; `leash serve` goes on with it as soon as they have, or play it again with `leash run <program> --journal {}`",
                waiting_until_said(w),
                journal.unwrap_or("RUN.jsonl")
            );
        }
        // Whichever program plays the run it waits for goes on with this one.
        let reads = &w["reads"];
        let none = |k: &str| reads[k].as_array().is_none_or(Vec::is_empty);
        if !none("runs")
            && ["figures", "notes", "items", "queues", "subjects"]
                .iter()
                .all(|k| none(k))
        {
            return format!(
                "{}; it goes on by itself as the run it waits for ends, and at its time with `leash serve`, or played again with `leash run <program> --journal {}`",
                waiting_until_said(w),
                journal.unwrap_or("RUN.jsonl")
            );
        }
        return format!(
            "{}; `leash serve` goes on with it as soon as it holds, or play it again with `leash run <program> --journal {}`",
            waiting_until_said(w),
            journal.unwrap_or("RUN.jsonl")
        );
    }
    if let Some(w) = status["waits_room"].as_array().and_then(|w| w.first()) {
        return format!(
            "{}; `leash serve` goes on with it then, or play it again with `leash run <program> --journal {}`",
            waiting_for_room_said(w),
            journal.unwrap_or("RUN.jsonl")
        );
    }
    if let Some(first) = waits.first() {
        // Several at once, as in a `listen`, or the ways of a `race`: the
        // first is named with its time, and the others beside it.
        let mut others: Vec<&str> = vec![];
        for w in &waits[1..] {
            let name = w["signal"].as_str().unwrap_or("");
            let said = others.contains(&name) || first["signal"] == name;
            if !name.is_empty() && !said {
                others.push(name);
            }
        }
        let others = match others.len() {
            0 => String::new(),
            _ => format!(" (and for {})", others.join(", ")),
        };
        return format!(
            "{}{others}; `leash emit` or `POST /signals` wakes it, `leash serve` looks at its time, or play it again with `leash run <program> --journal {}`",
            waiting_for_said(&status, first),
            journal.unwrap_or("RUN.jsonl")
        );
    }
    match parked_until(journal) {
        Some(ms) => format!(
            "a `wait` until {}; `leash serve` goes on with it then, or play it again with `leash run <program> --journal {}`",
            chrono::DateTime::from_timestamp_millis(ms)
                .map(|t| t.format("%Y-%m-%d %H:%M UTC").to_string())
                .unwrap_or_default(),
            journal.unwrap_or("RUN.jsonl")
        ),
        None => "nothing to answer, and nothing to wake it: it was not picked up".into(),
    }
}

/// Under the tree, once the run stops: its result, or why it failed, or
/// the questions it waits on, answered right here when a person is at the
/// keyboard. `None`: answered, so the run goes on.
fn told_in_tree(
    program: &Program,
    path: &str,
    journal: Option<&str>,
    role: &str,
    run: &leash::Run,
    keyboard: Option<&leash::view::Keyboard>,
    unchecked_fail: bool,
) -> Result<Option<i32>, String> {
    const DIM: &str = "\x1b[2m";
    const BOLD: &str = "\x1b[1m";
    const OFF: &str = "\x1b[0m";
    let kept = |label: &str| {
        if let Some(j) = journal {
            println!("{BOLD}{label:<8}{OFF} {j}");
        }
    };
    let played = || {
        if let Some(a) = journal.and_then(|j| program.audit(j).ok()) {
            println!(
                "{BOLD}played{OFF}   {} of {} planned step(s)",
                a.done, a.planned
            );
        }
    };
    // What the end alone does not say: the application's code that failed
    // on the way, and the texts no check read.
    let handlers = || {
        for line in leash::unchecked::handlers_said(&run.handlers_failed) {
            println!("{line}");
        }
    };
    println!();
    match &run.outcome {
        Outcome::Done(v) => {
            let text = match v {
                Value::String(t) => t.clone(),
                other => serde_json::to_string_pretty(other).unwrap_or_default(),
            };
            println!("{BOLD}result{OFF}");
            let lines: Vec<&str> = text.lines().collect();
            for l in lines.iter().take(40) {
                println!("  {l}");
            }
            if lines.len() > 40 {
                println!(
                    "  {DIM}… {} more line(s): leash status shows the whole run{OFF}",
                    lines.len() - 40
                );
            }
            println!();
            handlers();
            for line in leash::unchecked::said(&run.unchecked) {
                println!("{line}");
            }
            played();
            kept("kept");
            Ok(Some(if unchecked_fail && !run.unchecked.is_empty() {
                4
            } else {
                0
            }))
        }
        Outcome::Failed(m) => {
            println!("\x1b[31m✗ {m}{OFF}");
            if let Some(at) = &run.broke {
                println!("  {DIM}at {at}{OFF}");
            }
            handlers();
            println!();
            kept("kept");
            if let Some(j) = journal {
                println!(
                    "{BOLD}next{OFF}     leash status {j}   {DIM}every step and its state{OFF}"
                );
                println!("         leash explain {path}   {DIM}what each agent is told, word for word{OFF}");
            }
            Ok(Some(1))
        }
        Outcome::Cancelled(who) => {
            println!("■ {}", who.told());
            handlers();
            kept("kept");
            Ok(Some(3))
        }
        Outcome::Waiting if run.held.is_some() => {
            println!("▲ held: {}", run.held.as_deref().unwrap_or(""));
            println!("{DIM}{HELD}{OFF}");
            Ok(Some(1))
        }
        Outcome::Waiting if held_by(journal).is_some() => {
            println!(
                "{DIM}paused by{OFF} {}",
                held_by(journal).unwrap_or_default()
            );
            Ok(Some(2))
        }
        Outcome::Waiting if run.pending.is_empty() && parked_until(journal).is_some() => {
            let said = timer_said(journal);
            match said.strip_prefix("waiting ") {
                Some(what) => println!("{DIM}waiting{OFF} {what}"),
                None => println!("{DIM}waiting:{OFF} {said}"),
            }
            Ok(Some(2))
        }
        Outcome::Waiting => {
            let Some(j) = journal else {
                return Ok(Some(2));
            };
            use std::io::IsTerminal;
            let here = std::io::stdin().is_terminal();
            for ev in &run.pending {
                let q = &ev["data"];
                let id = q["id"].as_str().unwrap_or("");
                let roles: Vec<&str> = q["roles"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|r| r.as_str())
                    .collect();
                let choices: Vec<&str> = q["choices"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|c| c.as_str())
                    .collect();
                if let Some(why) = q["not_taken"].as_str() {
                    println!("{DIM}asked again: the last answer was not taken, {why}{OFF}");
                }
                let mine = roles.is_empty() || roles.contains(&role);
                if !here || !mine {
                    // Someone else answers, or later: how.
                    let who = roles.first().copied().unwrap_or(role);
                    println!(
                        "\x1b[35m⏸{OFF} {id}  {DIM}answer with:{OFF} leash answer {j} {id} {} --as {who}",
                        choices.first().copied().unwrap_or("approve")
                    );
                    continue;
                }
                loop {
                    let said = ask_here(id, &choices, &q["context"], keyboard)?;
                    let Some((answer, typed)) = said else {
                        println!("{DIM}left waiting: answer later with{OFF} leash answer {j} {id} <{}> --as {role}", choices.join("|"));
                        println!("{DIM}then go on with{OFF} leash run {path} --journal {j}");
                        return Ok(Some(2));
                    };
                    let value = typed.map(|t| {
                        typed_value(&q["context"], &t).unwrap_or_else(|_| Value::String(t))
                    });
                    match leash::answer_to(program, j, id, &answer, value, role, None) {
                        Ok(()) => break,
                        // An answer that cannot be one: it is asked for again.
                        Err(why) if answer == "provide" => println!("  \x1b[31m{why}{OFF}"),
                        Err(why) => return Err(why),
                    }
                }
            }
            if here
                && run.pending.iter().all(|ev| {
                    let roles = &ev["data"]["roles"];
                    roles
                        .as_array()
                        .is_none_or(|r| r.is_empty() || r.iter().any(|x| x == role))
                })
                && !run.pending.is_empty()
            {
                return Ok(None);
            }
            println!(
                "{DIM}once answered, the run goes on with{OFF} leash run {path} --journal {j}"
            );
            Ok(Some(2))
        }
    }
}

/// What is put before the words of whoever gives somebody the floor.
const WORDS: &str = "what you say to them (enter alone: nothing)";

/// What is put before the value of a question that takes one.
fn value_hint(context: &Value) -> String {
    if let Some(o) = context["options"].as_array() {
        let all: Vec<&str> = o.iter().filter_map(|x| x.as_str()).collect();
        return format!("one of: {}", all.join(", "));
    }
    match context["wants"].as_str() {
        Some("Text" | "Text?") => "your answer".into(),
        Some("Bool" | "Bool?") => "yes or no".into(),
        // Of a record it is enough to say what is another.
        Some(_) if context["in_parts"].is_array() => "what changes, as JSON".into(),
        Some(other) => format!("your answer ({})", other.trim_end_matches('?')),
        None => "the value (JSON, or plain text)".into(),
    }
}

/// The same question, answered with keys as they are pressed: the first
/// letter of a choice is enough, or as many as tell it from the others. One
/// that takes nothing but a value is answered in place.
fn ask_by_key(
    id: &str,
    choices: &[&str],
    context: &Value,
    kb: &leash::view::Keyboard,
) -> Option<(String, Option<String>)> {
    use leash::view::Key;
    use std::io::Write;
    let show = |s: &str| {
        print!("{s}");
        let _ = std::io::stdout().flush();
    };
    let optional = context["optional"] == true;
    let begun = !context["draft"].is_null();
    let choice = if choices == ["provide"] {
        let none = match (begun, optional) {
            (true, _) => "enter alone: as it is; ",
            (_, true) => "enter alone: none; ",
            _ => "",
        };
        show(&format!(
            "\x1b[35m?\x1b[0m {id}  {}  \x1b[2m({none}esc: later)\x1b[0m › ",
            value_hint(context)
        ));
        "provide".to_string()
    } else {
        let keys: Vec<String> = choices
            .iter()
            .map(|c| format!("\x1b[1m{}\x1b[0m{}", &c[..1], &c[1..]))
            .collect();
        show(&format!(
            "\x1b[35m?\x1b[0m {id}  {}  \x1b[2m(a key; esc: later)\x1b[0m › ",
            keys.join(" · ")
        ));
        let mut typed = String::new();
        let choice = loop {
            match kb.next()? {
                Key::Esc => {
                    show("later\n");
                    return None;
                }
                Key::Backspace if !typed.is_empty() => {
                    typed.pop();
                    show("\x08 \x08");
                }
                Key::Char(c) => {
                    let c = c.to_ascii_lowercase();
                    let mut next = typed.clone();
                    next.push(c);
                    let fits: Vec<&&str> =
                        choices.iter().filter(|x| x.starts_with(&next)).collect();
                    match fits.len() {
                        0 if typed.is_empty() && c == 'q' => {
                            show("later\n");
                            return None;
                        }
                        0 => show("\x07"),
                        1 => {
                            show(&format!("{}\n", &fits[0][typed.len()..]));
                            break fits[0].to_string();
                        }
                        _ => {
                            show(&c.to_string());
                            typed = next;
                        }
                    }
                }
                _ => {}
            }
        };
        match (choice.as_str(), context["says"] == true) {
            ("provide", _) => show(&format!("  {} › ", value_hint(context))),
            // Whom they give the floor to in a talk, and what they say.
            (_, true) => show(&format!("  {WORDS} › ")),
            _ => return Some((choice, None)),
        }
        choice
    };
    let optional = optional || begun || context["says"] == true;
    let mut line = String::new();
    loop {
        match kb.next()? {
            Key::Enter if line.trim().is_empty() && !optional => {}
            Key::Enter => break,
            Key::Esc => {
                show("\n");
                return None;
            }
            Key::Backspace => {
                if line.pop().is_some() {
                    show("\x08 \x08");
                }
            }
            Key::Char(c) => {
                line.push(c);
                show(&c.to_string());
            }
            _ => {}
        }
    }
    show("\n");
    match line.trim() {
        "" if choice != "provide" || begun => Some((choice, None)),
        "" => Some(("reject".into(), None)),
        v => Some((choice, Some(v.to_string()))),
    }
}

/// Asks the person at the keyboard: a choice by its first letter or its
/// name, and for `provide`, the value. `None`: they left it for later.
fn ask_here(
    id: &str,
    choices: &[&str],
    context: &Value,
    keyboard: Option<&leash::view::Keyboard>,
) -> Result<Option<(String, Option<String>)>, String> {
    if let Some(kb) = keyboard {
        kb.asking(true);
        let answer = ask_by_key(id, choices, context, kb);
        kb.asking(false);
        return Ok(answer);
    }
    use std::io::{BufRead, Write};
    let stdin = std::io::stdin();
    let begun = !context["draft"].is_null();
    loop {
        let keys: Vec<String> = choices
            .iter()
            .map(|c| format!("\x1b[1m{}\x1b[0m{}", &c[..1], &c[1..]))
            .collect();
        print!(
            "\x1b[35m?\x1b[0m {id}  {}  \x1b[2m(q: later)\x1b[0m › ",
            keys.join(" · ")
        );
        let _ = std::io::stdout().flush();
        let mut line = String::new();
        if stdin
            .lock()
            .read_line(&mut line)
            .map_err(|e| e.to_string())?
            == 0
        {
            println!();
            return Ok(None);
        }
        let said = line.trim().to_lowercase();
        if said.is_empty() {
            continue;
        }
        if said == "q" || said == "later" {
            return Ok(None);
        }
        let picked = choices
            .iter()
            .find(|c| **c == said)
            .or_else(|| {
                let first: Vec<&&str> = choices.iter().filter(|c| c.starts_with(&said)).collect();
                (first.len() == 1).then(|| first[0])
            })
            .copied();
        let Some(choice) = picked else {
            println!("  \x1b[2mone of: {}\x1b[0m", choices.join(", "));
            continue;
        };
        let talks = choice != "provide" && context["says"] == true;
        let value = if choice == "provide" || talks {
            match (talks, begun) {
                (true, _) => print!("  {WORDS} › "),
                (_, true) => print!("  {}, enter alone: as it is › ", value_hint(context)),
                _ => print!("  {} › ", value_hint(context)),
            }
            let _ = std::io::stdout().flush();
            let mut v = String::new();
            stdin.lock().read_line(&mut v).map_err(|e| e.to_string())?;
            Some(v.trim().to_string()).filter(|v| !((talks || begun) && v.is_empty()))
        } else {
            None
        };
        return Ok(Some((choice.to_string(), value)));
    }
}

/// Starts this same program again with `args`, cut loose from this process:
/// it goes on after we are gone, and what it prints goes to `log`.
fn detached(args: &[String], log: &str) -> Result<u32, String> {
    use std::process::{Command, Stdio};
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let out = std::fs::File::create(log).map_err(|e| format!("{log}: {e}"))?;
    let err = out.try_clone().map_err(|e| e.to_string())?;
    let mut cmd = Command::new(exe);
    cmd.args(args).stdin(Stdio::null()).stdout(out).stderr(err);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // A group of its own: closing the terminal does not take it along.
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const NEW_PROCESS_GROUP: u32 = 0x200;
        // A console of its own that is not shown, for it and what it starts.
        const NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(NEW_PROCESS_GROUP | NO_WINDOW);
    }
    cmd.spawn().map(|c| c.id()).map_err(|e| e.to_string())
}

/// A journal of its own for a new run in `dir`: named for the workflow and
/// the second it began, with `-2`, `-3`... after it when another run began
/// in the same second. The file is made here (empty), so two runs started
/// at once cannot both take the same name.
fn fresh_journal(dir: &std::path::Path, workflow: &str) -> Result<String, String> {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    for n in 1.. {
        let name = match n {
            1 => format!("{workflow}-{stamp}.jsonl"),
            n => format!("{workflow}-{stamp}-{n}.jsonl"),
        };
        let path = dir.join(name);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(_) => return Ok(path.to_string_lossy().to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
    }
    unreachable!()
}

/// `leash run ... --background yes`: the run is begun and the command returns.
fn run_in_background(program: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let journal = flags.get("journal").ok_or(
        "--background needs --journal FILE: the journal is how the run is followed and answered",
    )?;
    let mut args: Vec<String> = vec![];
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        if a == "--background" {
            it.next();
        } else {
            args.push(a);
        }
    }
    let log = std::path::Path::new(journal)
        .with_extension("log")
        .to_string_lossy()
        .to_string();
    detached(&args, &log)?;
    println!("-- started in the background");
    println!("   journal: {journal}");
    println!("   output:  {log}");
    println!("   follow it with: leash status {journal}");
    println!("   or watch it live: leash status {journal} {program} --watch yes");
    Ok(0)
}

fn strs(v: &Value, sep: &str) -> String {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str())
                .collect::<Vec<_>>()
                .join(sep)
        })
        .unwrap_or_default()
}

fn print_ask(d: &Value) {
    println!(
        "   {}  {}: {}  [{}]",
        d["id"].as_str().unwrap_or(""),
        strs(&d["roles"], ", "),
        d["message"].as_str().unwrap_or(""),
        said_to(d, " | ")
    );
}

/// What a question is answered with. One that wants a value may be declined
/// too.
fn said_to(d: &Value, sep: &str) -> String {
    let mut all = strs(&d["choices"], sep);
    if d["context"]["declines"] == true {
        all.push_str(sep);
        all.push_str("reject");
    }
    all
}

/// `--value` as it was typed: JSON, or the bare text where the question takes
/// a text (`--value Alice`).
fn given_value(journal: &str, id: &str, typed: &str) -> Result<serde_json::Value, String> {
    let open = leash::pending(journal).unwrap_or_default();
    let ask = open.into_iter().find(|q| q["data"]["id"] == id);
    let context = ask.map(|q| q["data"]["context"].clone());
    typed_value(&context.unwrap_or_default(), typed)
}

/// What was typed, for a question of this context.
fn typed_value(context: &Value, typed: &str) -> Result<serde_json::Value, String> {
    let words = context["options"].is_array()
        || context["says"] == true
        || matches!(context["wants"].as_str(), Some("Text" | "Text?"));
    if matches!(context["wants"].as_str(), Some("Bool" | "Bool?")) {
        match typed.trim().to_lowercase().as_str() {
            "yes" | "y" => return Ok(true.into()),
            "no" | "n" => return Ok(false.into()),
            _ => {}
        }
    }
    let read = serde_json::from_str::<serde_json::Value>(typed);
    match read {
        Ok(v) if !words || v.is_string() || v.is_null() => Ok(v),
        _ if words => Ok(typed.into()),
        Ok(v) => Ok(v),
        // A bare name: a variant of an enum (`--value Accept`).
        Err(_)
            if typed.starts_with(|c: char| c.is_uppercase())
                && typed.chars().all(char::is_alphanumeric) =>
        {
            Ok(typed.into())
        }
        Err(e) => Err(format!(
            "--value: {e} (it is JSON: a text goes in quotes of its own, `--value '\"Alice\"'`)"
        )),
    }
}

/// Asks whoever is at the terminal for the variables this run needs, one at a
/// time and without showing what is typed. They are this process's, and are
/// written nowhere. False where nobody is there to ask, or gives nothing.
fn typed_in(needs: &[(String, String)]) -> bool {
    use std::io::{IsTerminal, Write};
    if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        return false;
    }
    for (var, what) in needs {
        eprint!("{var}, for {what} (not shown, not kept): ");
        let _ = std::io::stderr().flush();
        let typed = unseen();
        eprintln!();
        match typed.as_deref().map(str::trim) {
            Some(v) if !v.is_empty() => std::env::set_var(var, v),
            _ => return false,
        }
    }
    true
}

/// A line of the terminal, read with its echo off. The keys that stop a
/// program are read here too, so that the terminal is never left silent.
#[cfg(unix)]
fn unseen() -> Option<String> {
    use std::io::Read;
    // SAFETY: `termios` is plain data that `tcgetattr` fills; descriptor 0 is
    // open, and was seen to be a terminal.
    let mut was: libc::termios = unsafe { std::mem::zeroed() };
    if unsafe { libc::tcgetattr(0, &mut was) } != 0 {
        return None;
    }
    let mut quiet = was;
    quiet.c_lflag &= !(libc::ECHO | libc::ICANON | libc::ISIG);
    quiet.c_cc[libc::VMIN] = 1;
    quiet.c_cc[libc::VTIME] = 0;
    // SAFETY: as above; what it was is put back before anything else is done.
    if unsafe { libc::tcsetattr(0, libc::TCSAFLUSH, &quiet) } != 0 {
        return None;
    }
    let mut line = vec![];
    let mut whole = false;
    for b in std::io::stdin().lock().bytes().map_while(Result::ok) {
        match b {
            b'\n' | b'\r' => {
                whole = true;
                break;
            }
            // Ctrl-C, Ctrl-D.
            3 | 4 => break,
            8 | 127 => {
                line.pop();
            }
            b => line.push(b),
        }
    }
    // SAFETY: as above.
    unsafe { libc::tcsetattr(0, libc::TCSADRAIN, &was) };
    String::from_utf8(line).ok().filter(|_| whole)
}

#[cfg(not(unix))]
fn unseen() -> Option<String> {
    None
}

/// Somebody who does something in a run says who they are, and is one of the
/// people of its program, where it says who those are. Read from the program
/// named, or from this directory's when the run is one of its own.
fn one_of_its_people(
    path: &str,
    flags: &HashMap<String, String>,
    role: &str,
    need: bool,
) -> Result<Option<Program>, String> {
    let program = match flags.get("program") {
        Some(p) => load(p)?,
        None => match leash::Program::load(".") {
            Ok(p) if p.file.people.is_some() || need => p,
            _ => return Ok(None),
        },
    };
    let own = leash::journal::Journal::existing(path)?;
    let own = own.workflow_name().and_then(|n| program.file.workflow(n));
    if own.is_none() {
        return Ok(None);
    }
    let who = flags.get("who").map_or("", String::as_str);
    leash::staff::says(&program.file, role, who)?;
    Ok(Some(program))
}

/// `leash answer RUN ASK claim|pass NAME|release|note WORDS`: what a person
/// does with a question besides answering it.
fn cmd_hand(
    path: &str,
    id: &str,
    what: &str,
    words: &str,
    flags: &HashMap<String, String>,
) -> Result<i32, String> {
    tenant_guard(path, flags)?;
    let role = flags
        .get("as")
        .ok_or("--as ROLE is required: whose question is it?")?;
    let me = leash::people::Person::new(role, flags.get("who").map(String::as_str));
    let words = Some(words.trim()).filter(|w| !w.is_empty());
    let half = match (what, words) {
        ("draft", Some(w)) => Some(given_value(path, id, w).unwrap_or_else(|_| w.into())),
        _ => None,
    };
    let mut with = leash::people::Doing {
        value: half.as_ref(),
        fresh: flag_on(flags, "fresh"),
        ..Default::default()
    };
    match what {
        "pass" | "share" => with.to = words,
        "note" => with.note = words,
        "draft" => {}
        _ if words.is_some() => {
            return Err(format!(
                "`{what}` stands alone: what is said with it is noted, `leash answer {path} {id} note \"...\"`"
            ))
        }
        _ => {}
    };
    let program = one_of_its_people(path, flags, role, with.to.is_some())?;
    with.file = program.as_ref().map(|p| &*p.file);
    leash::hand(path, id, what, &me, &with)?;
    let done = match what {
        "claim" => format!("{} has {id} in hand", me.who),
        "begin" => format!("{} has begun {id}", me.who),
        "pass" => format!("{id} is passed on to {}", words.unwrap_or("")),
        "share" => format!("{} helps with {id}", words.unwrap_or("")),
        "release" => format!("{id} is given back"),
        "draft" => format!("kept with {id}: the draft of an answer"),
        "suspend" => format!("the time of {id} stands still"),
        "resume" => format!("the time of {id} goes on"),
        _ => format!("noted on {id}"),
    };
    println!("{done}");
    Ok(0)
}

/// The runs of a folder, each named by its journal, as every command that
/// takes a run does.
fn journals_of(dir: &std::path::Path) -> Vec<(String, String)> {
    let mut journals: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .collect();
    journals.sort();
    let named = journals.iter().map(|j| j.display().to_string());
    named.map(|j| (j.clone(), j)).collect()
}

/// `leash worklist`: what waits for people, in every run and queue; `leash
/// next`: the first of it, and theirs from now on.
fn cmd_worklist(program: &str, flags: &HashMap<String, String>, next: bool) -> Result<i32, String> {
    use leash::worklist;
    let program = load(program)?;
    let dir = flags.get("runs").map_or("runs", String::as_str);
    let dir = std::path::Path::new(dir);
    let said: Vec<(String, String)> = worklist::WORDS
        .iter()
        .filter_map(|w| Some((w.to_string(), flags.get(*w)?.clone())))
        .collect();
    let look = worklist::Look::of(&program.file, &said, next)?;
    let runs = journals_of(dir);
    let board = leash::board::FileBoard(dir.join("board.json"));
    let json = flag_on(flags, "json");
    if next {
        let one = worklist::next(&program.file, &board, &runs, &look)?;
        match (&one, json) {
            (_, true) => println!("{}", serde_json::json!({ "next": one })),
            (Some(v), _) => println!("{}", worklist::shown(v)),
            (None, _) => println!("nothing is offered"),
        }
        return Ok(0);
    }
    let all = worklist::waiting(&program.file, &board, &runs, &look)?;
    if json {
        println!("{}", worklist::as_lists(all));
        return Ok(0);
    }
    if all.is_empty() {
        println!("nothing waits");
    }
    for v in &all {
        println!("{}", worklist::shown(v));
    }
    Ok(0)
}

/// Who says it, where somebody does: a role and a name.
fn said_by(flags: &HashMap<String, String>) -> Result<Option<leash::people::Person<'_>>, String> {
    let (role, who) = (flags.get("as"), flags.get("who").map(String::as_str));
    match (role, who) {
        (None, None) => Ok(None),
        (None, Some(_)) => Err("`--who` goes with `--as ROLE`: as what they say it".into()),
        (Some(role), who) => Ok(Some(leash::people::Person::new(role, who))),
    }
}

/// `leash away . ana --until 2027-01-05 --cover ben`; with no name, who is
/// away now.
fn cmd_away(
    program: &str,
    who: Option<&str>,
    flags: &HashMap<String, String>,
) -> Result<i32, String> {
    let program = load(program)?;
    let dir = flags.get("runs").map_or("runs", String::as_str);
    let dir = std::path::Path::new(dir);
    let board = leash::board::FileBoard(dir.join("board.json"));
    let now = leash::inbox::now_ms();
    let json = flag_on(flags, "json");
    let text = |k: &str| flags.get(k).map(String::as_str);
    let Some(who) = who else {
        let all = leash::away::all(&board, now);
        if json {
            let all: Vec<_> = all.iter().map(leash::away::Mark::shown).collect();
            println!("{}", serde_json::json!({ "away": all }));
            return Ok(0);
        }
        if all.is_empty() {
            println!("nobody is away");
        }
        for m in &all {
            let cover = m.cover.as_ref().map(|c| format!(", {c} stands in"));
            println!("{}{}", m.said(), cover.unwrap_or_default());
        }
        return Ok(0);
    };
    let leave = leash::away::Leave {
        who,
        until: leash::away::back_at(&program.file, text("until"), text("for"), now)?,
        cover: text("cover"),
        fresh: flag_on(flags, "fresh"),
        me: said_by(flags)?,
    };
    let runs = journals_of(dir);
    let done = leash::away::goes(&program.file, &board, &runs, &leave, now)?;
    if json {
        println!("{done}");
        return Ok(0);
    }
    let until = done["until"].as_str().map(|t| format!(" until {t}"));
    println!(
        "{} is away{}",
        done["who"].as_str().unwrap_or(who),
        until.unwrap_or_default()
    );
    for line in leash::away::told(&done) {
        println!("{line}");
    }
    Ok(0)
}

/// `leash back . ana`.
fn cmd_back(program: &str, who: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let program = load(program)?;
    let dir = flags.get("runs").map_or("runs", String::as_str);
    let board = leash::board::FileBoard(std::path::Path::new(dir).join("board.json"));
    let now = leash::inbox::now_ms();
    match leash::away::returns(&program.file, &board, who, &said_by(flags)?, now)? {
        true => println!("{who} is back"),
        false => println!("{who} was not away"),
    }
    Ok(0)
}

fn cmd_answer(
    path: &str,
    id: &str,
    answer: &str,
    flags: &HashMap<String, String>,
) -> Result<i32, String> {
    tenant_guard(path, flags)?;
    let role = flags
        .get("as")
        .ok_or("--as ROLE is required: who is answering?")?;
    one_of_its_people(path, flags, role, false)?;
    let value = match flags.get("value") {
        Some(v) => Some(given_value(path, id, v)?),
        // `reject --reason "too early"`: why, on record with the no.
        None => match flags.get("reason") {
            Some(why) if answer == "reject" => Some(serde_json::json!(why)),
            Some(_) => {
                return Err(format!(
                    "`--reason` goes with `reject`: it says why the answer is no. What is said beside `{answer}` is a note on the question: `leash answer {path} {id} note \"...\" --as {role} --who NAME`"
                ))
            }
            None => None,
        },
    };
    let edits: Option<serde_json::Value> = match flags.get("edits") {
        Some(v) => Some(serde_json::from_str(v).map_err(|e| format!("--edits: {e}"))?),
        None => None,
    };
    if edits.is_some() && flags.contains_key("always") {
        return Err("`--edits` changes this one call, and `--always` speaks of calls like it: give one or the other".into());
    }
    if flags.contains_key("always") {
        // The program the rule is read from: named, or this directory's.
        let program = load(flags.get("program").map(String::as_str).unwrap_or("."))?;
        // The board beside the journal, where the runs beside it read rules.
        let beside = std::path::Path::new(path)
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or(std::path::Path::new("."));
        let board = leash::board::FileBoard(beside.join("board.json"));
        let this_run = match flags["always"].as_str() {
            "yes" => false,
            "run" => true,
            other => {
                return Err(format!(
                    "`--always` stands alone (from now on, in every run) or says `run` (for the rest of this one), not `{other}`"
                ))
            }
        };
        let done = leash::autonomy::answer_always_as(
            &program.file,
            &board,
            path,
            id,
            answer,
            flags.get("when").map(String::as_str),
            role,
            this_run,
            flags.get("who").map(String::as_str),
            value.as_ref().and_then(serde_json::Value::as_str),
        )?;
        let others: Vec<&str> = done["also"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(serde_json::Value::as_str)
            .collect();
        if !others.is_empty() {
            println!(
                "the same is recorded for {}, open already",
                others.join(", ")
            );
        }
        if this_run {
            println!(
                "recorded: {role} answered `{answer}` to {id}, and for the rest of this run: {}. Run again with the same journal to continue.",
                done["to"].as_str().unwrap_or("")
            );
            return Ok(0);
        }
        println!(
            "recorded: {role} answered `{answer}` to {id}, and from now on: {} (version {}). Run again with the same journal to continue.",
            done["to"].as_str().unwrap_or(""),
            done["version"]
        );
        return Ok(0);
    }
    let who = flags.get("who").map(String::as_str);
    let program = flags.get("program").map(String::as_str).unwrap_or(".");
    let goes_on = match flags.get("then") {
        Some(how) => {
            let who = who.unwrap_or("");
            Some(leash::worklist::after_answer(
                how, role, who, path, path, id,
            )?)
        }
        None => None,
    };
    match &edits {
        Some(e) => {
            // The program the edits are held to: named, or this directory's.
            let program = load(program)?;
            leash::answer_edited(&program, path, id, answer, e, role, who)?
        }
        // Held to the type the question wants, where the program is at hand:
        // named, or this directory's.
        None => match (load(program), flags.contains_key("program")) {
            (Ok(program), _) => leash::answer_to(&program, path, id, answer, value, role, who)?,
            (Err(why), true) => return Err(why),
            (Err(_), false) => leash::answer_as(path, id, answer, value, role, who)?,
        },
    }
    println!(
        "recorded: {}{role} answered `{answer}` to {id}. Run again with the same journal to continue.",
        who.map(|w| format!("{w} as ")).unwrap_or_default()
    );
    if let Some(look) = goes_on {
        let dir = std::path::Path::new(path).parent();
        let dir = dir.filter(|d| !d.as_os_str().is_empty());
        let dir = dir.unwrap_or(std::path::Path::new("."));
        let board = leash::board::FileBoard(dir.join("board.json"));
        let runs = journals_of(dir);
        match leash::worklist::next(&load(program)?.file, &board, &runs, &look)? {
            Some(v) => println!("next: {}", leash::worklist::shown(&v)),
            None => println!("nothing more is offered yet"),
        }
    }
    Ok(0)
}

/// Stops a run, and the runs it spawned when asked. A run nobody is playing
/// is wound up here; one that another process plays stops at its next step.
/// `leash tell`: a word to the agents at work in a run.
fn cmd_tell(
    program: &str,
    journal: &str,
    text: &str,
    flags: &HashMap<String, String>,
) -> Result<i32, String> {
    tenant_guard(journal, flags)?;
    let role = flags
        .get("as")
        .ok_or("--as ROLE is required: who is speaking?")?;
    let flag = |name: &str| flags.get(name).map(String::as_str);
    let program = load(program)?;
    if let Some(who) = flag("by") {
        leash::staff::known(&program.file, role, who)?;
    }
    let s = leash::tell(&program, journal, role, flag("by"), flag("step"), text)?;
    let last = s["told"].as_array().and_then(|t| t.last());
    let to = last.and_then(|w| w["to"].as_array());
    let mut names: Vec<String> = vec![];
    for t in s["at_work"].as_array().into_iter().flatten() {
        let name = format!("`{}`", t["step"].as_str().unwrap_or(""));
        if to.is_some_and(|to| to.contains(&t["addr"])) && !names.contains(&name) {
            names.push(name);
        }
    }
    println!("told: {} before the next turn", names.join(", "));
    if s["paused"].is_object() {
        println!("the run is paused: it is read once `leash resume` lets it go on");
    }
    Ok(0)
}

/// Plays what is left of a run that was told to stop, if nobody else does: its
/// `undo` and its hooks are played here, and may begin a run or say a signal,
/// as where it was played.
fn wind_up_here(
    program: &Program,
    path_of: &str,
    journal: &str,
    flags: &HashMap<String, String>,
) -> Result<Value, String> {
    let dir = std::path::Path::new(journal).parent();
    let dir = dir.filter(|d| !d.as_os_str().is_empty());
    let beside = dir.map_or_else(|| ".".into(), std::path::Path::to_path_buf);
    let path_of = path_of.to_string();
    let env_file = flags.get("env-file").cloned();
    let begin = begins(beside.clone(), path_of.clone(), env_file.clone(), None);
    let board = leash::board::FileBoard(beside.join("board.json"));
    let tenant = flags.get("tenant").map_or("", String::as_str);
    let meet = meet_of(program, &path_of, flags, &beside, tenant)?;
    let (its_path, its_env) = (path_of.clone(), env_file.clone());
    let wound = leash::wind_up_by(program, journal, move |engine| {
        let engine = engine.board(board).meet(meet).on_spawn(begin);
        engine.on_signal(move |sig| {
            for waiting in leash::hearing::waiting_for(&beside, sig) {
                let _ = wake(&waiting, &path_of, env_file.as_ref());
            }
            if let Some(p) = as_it_stands(&path_of) {
                let _ = tick_now(&p, &path_of, &beside, env_file.as_ref());
            }
        })
    })?;
    if wound["state"] == "cancelled" {
        tell_who_waits(&program.file, journal, &its_path, its_env.as_ref());
    }
    Ok(wound)
}

/// `leash cancel`: one run, by its journal, or with `--workflow` every run of
/// a workflow that has not ended.
fn cmd_cancel(
    program: &str,
    path: Option<&str>,
    flags: &HashMap<String, String>,
) -> Result<i32, String> {
    if let Some(path) = path {
        tenant_guard(path, flags)?;
    }
    let role = flags
        .get("as")
        .ok_or("--as ROLE is required: who is stopping the run?")?;
    let reason = flags.get("reason").map(String::as_str).unwrap_or("");
    let path_of = program.to_string();
    let program = load(program)?;
    // With `--tenant`, `--runs` is that tenant's folder already.
    let runs = flags.get("runs").map_or("runs", String::as_str);
    let mut paths = match (path, flags.get("workflow")) {
        (Some(path), None) => vec![path.to_string()],
        (None, Some(name)) => {
            let name = &program.workflow(Some(name))?.name;
            let all = leash::runs::under_way(std::path::Path::new(runs), name);
            all.iter().map(|p| p.to_string_lossy().to_string()).collect()
        }
        (Some(_), Some(_)) => {
            return Err("`leash cancel` stops one run, by its journal, or every run of a workflow (`--workflow NAME`): not both".into())
        }
        (None, None) => {
            return Err("which run? `leash cancel <program> <RUN.jsonl> --as ROLE` stops one, `--workflow NAME` in its place every run of that workflow in `--runs` that has not ended".into())
        }
    };
    if let (None, Some(name)) = (paths.first(), flags.get("workflow")) {
        println!("no run of `{name}` is under way in {runs}");
        return Ok(0);
    }
    if flags.contains_key("spawned") {
        // Each run it began is a journal beside its own, under its id.
        let dir = std::path::Path::new(&paths[0])
            .parent()
            .map(|d| d.to_path_buf())
            .unwrap_or_default();
        let mut at = 0;
        while at < paths.len() {
            for id in leash::spawned(&paths[at]).unwrap_or_default() {
                let child = dir
                    .join(format!("{id}.jsonl"))
                    .to_string_lossy()
                    .to_string();
                if std::path::Path::new(&child).exists() && !paths.contains(&child) {
                    paths.push(child);
                }
            }
            at += 1;
        }
    }
    let mut code = 0;
    for (i, p) in paths.iter().enumerate() {
        let told = leash::cancel(&program, p, role, reason)
            .and_then(|_| wind_up_here(&program, &path_of, p, flags));
        match told {
            Ok(s) if s["state"] == "cancelled" => {
                println!("cancelled: {p}");
                let journal = leash::Journal::existing(p)?;
                let left = |e: &&Value| e["kind"] == "undo.failed";
                for e in journal.events.iter().filter(left) {
                    let why = e["data"]["reason"].as_str().unwrap_or("");
                    eprintln!(
                        "{p}: not undone: {}: {why}",
                        e["path"].as_str().unwrap_or("")
                    );
                    code = 1;
                }
            }
            Ok(s) if s["cancelling"] == true => println!(
                "told to stop: {p} (it is being played elsewhere, and stops before its next step)"
            ),
            Ok(s) if s["state"] == "done" || s["state"] == "failed" => {
                let state = s["state"].as_str().unwrap_or("");
                eprintln!("{p}: {state}: it ended before it was told to stop, and nothing was stopped or undone");
                code = 1;
            }
            Ok(s) => println!("{p}: {}", s["state"].as_str().unwrap_or("")),
            // A run it spawned that has ended is no reason to complain.
            Err(m) if i > 0 && m.contains("already ended") => println!("{p}: {m}"),
            Err(m) => {
                eprintln!("{p}: {m}");
                code = 1;
            }
        }
    }
    Ok(code)
}

/// Who holds a run that stopped at a pause, and why.
fn held_by(journal: Option<&str>) -> Option<String> {
    let s = leash::status(journal?).ok()?;
    (s["state"] == "paused").then(|| leash::pause::told(&s["paused"]))
}

/// `leash pause` and `leash resume`: one run, the runs of a workflow, or all
/// of the program's (of a workspace's members, when it is one).
fn cmd_pause(
    on: bool,
    path: &str,
    journal: Option<&str>,
    flags: &HashMap<String, String>,
) -> Result<i32, String> {
    let word = if on { "pause" } else { "resume" };
    let role = flags.get("as").map(String::as_str);
    let reason = flags.get("reason").map(String::as_str).unwrap_or("");
    let workflow = flags.get("workflow").map(String::as_str);
    let served = "`leash serve`, if it plays these runs, does so within half a minute";
    if let Some(journal) = journal {
        tenant_guard(journal, flags)?;
        if workflow.is_some() || flags.contains_key("runs") {
            return Err(format!(
                "`leash {word}` takes a run, or `--workflow` and `--runs`: not both"
            ));
        }
        let role = role.ok_or(format!("--as ROLE is required: who says {word}?"))?;
        let program = load(path)?;
        let s = if on {
            leash::pause_run(&program, journal, role, reason)?
        } else {
            leash::resume_run(&program, journal, role)?
        };
        match (on, &s["paused"]) {
            (true, by) => println!("paused: {journal}, by {}", leash::pause::told(by)),
            (false, by) if by.is_object() => {
                println!("{journal} is still paused, by {}", leash::pause::told(by))
            }
            (false, _) if s["state"] == "paused" => println!(
                "it goes on when it is played: {served}; without one, run again with the same journal"
            ),
            // Its process was killed, or it is under way: `resume` lifts a
            // pause, and there is none.
            (false, _) if s["state"] == "waiting" => {
                println!("not paused: {journal}: it waits (`leash status {journal}` says for what)")
            }
            (false, _) => println!(
                "not paused: {journal}: a run whose process was stopped goes on when it is run again as it was begun, with `--journal {journal}`"
            ),
        }
        return Ok(0);
    }
    let (programs, dir) = paused_where(path, flags)?;
    let list = |dir: &std::path::Path| -> Result<bool, String> {
        let on = leash::pause::in_force(dir)?;
        for l in &on {
            let what = match l["name"].as_str() {
                Some(n) => format!("{} {n}", l["of"].as_str().unwrap_or("")),
                None => "everything".into(),
            };
            let why = l["reason"].as_str().filter(|r| !r.is_empty());
            println!(
                "paused: {what}, by {}{}",
                l["by"].as_str().unwrap_or(""),
                why.map(|r| format!(": {r}")).unwrap_or_default()
            );
        }
        Ok(on.is_empty())
    };
    let Some(role) = role else {
        if !on {
            return Err("--as ROLE is required: who says resume?".into());
        }
        if list(&dir)? {
            println!("nothing is paused in {}", dir.display());
        }
        return Ok(0);
    };
    let has = |p: &&Program| workflow.is_none_or(|w| p.file.workflows.iter().any(|x| x.name == w));
    let mut what = Err(format!("no workflow `{}`", workflow.unwrap_or("")));
    for p in programs.iter().filter(has) {
        what = Ok(leash::may_pause_all(p, workflow, role)?);
    }
    let what = what?;
    let changed = if on {
        leash::pause::pause(&dir, &what, role, reason)?
    } else {
        leash::pause::resume(&dir, &what, role)?
    };
    match (on, changed) {
        (true, true) => println!(
            "{} is paused: what is under way finishes its turn, and nothing new is done until `leash resume`",
            what.told()
        ),
        (true, false) => println!("{} was paused already", what.told()),
        (false, true) => println!("{} goes on: {served}", what.told()),
        (false, false) => println!("{} was not paused", what.told()),
    }
    if !changed || !on {
        list(&dir)?;
    }
    Ok(0)
}

/// The programs `leash pause` speaks of, and the folder their runs are in:
/// one and its `--runs`, a tenant's in it, or a workspace's members.
fn paused_where(
    path: &str,
    flags: &HashMap<String, String>,
) -> Result<(Vec<Program>, std::path::PathBuf), String> {
    // With `--tenant`, `--runs` is that tenant's folder already.
    let runs = std::path::PathBuf::from(flags.get("runs").map(String::as_str).unwrap_or("runs"));
    if leash::workspace::is_workspace(path) {
        let ws = load_workspace(path)?;
        let programs = ws.members.into_iter().map(|m| m.program).collect();
        return Ok((programs, runs));
    }
    Ok((vec![load(path)?], runs))
}

/// `leash status RUN.jsonl [program]`: in a terminal, the run as the tree
/// `leash run` shows, when its program is named or is this directory's;
/// `--watch yes` keeps it up to date until the run ends. Otherwise, and with
/// `--view lines`, the run as text.
fn cmd_status(
    path: &str,
    program: Option<&str>,
    flags: &HashMap<String, String>,
) -> Result<i32, String> {
    use std::io::IsTerminal;
    tenant_guard(path, flags)?;
    match flags.get("format").map(String::as_str) {
        None | Some("text") => {}
        Some("json") => {
            let values = flags
                .get("values")
                .is_some_and(|v| !matches!(v.as_str(), "no" | "false" | "off"));
            let mut s = match values {
                true => leash::status_with_values(path)?,
                false => leash::status(path)?,
            };
            // With its program known, the whole plan, as the run played it.
            if s["events"].as_u64().unwrap_or(0) > 0 {
                if let Some((prog, _)) = program_of_run(path, program)? {
                    s["graph"] = leash::status_graph(path, &s, &prog)?;
                }
            }
            println!(
                "{}",
                serde_json::to_string_pretty(&s).map_err(|e| e.to_string())?
            );
            return Ok(0);
        }
        Some(other) => return Err(format!("--format is `text` or `json`, not `{other}`")),
    }
    let watch = flags
        .get("watch")
        .is_some_and(|v| !matches!(v.as_str(), "no" | "false" | "off"));
    let tree = match flags.get("view").map(String::as_str) {
        Some("tree") => true,
        Some("lines") => false,
        Some(other) => return Err(format!("--view {other}: tree or lines")),
        None => watch || std::io::stdout().is_terminal(),
    };
    if tree {
        if let Some(code) = status_tree(path, program, watch)? {
            if let Ok(s) = leash::status(path) {
                print_waits(&s);
            }
            return Ok(code);
        }
        if watch || flags.get("view").is_some() {
            return Err(format!(
                "to draw this run as a tree, name its program: leash status {path} <program>"
            ));
        }
    }
    let s = leash::status(path)?;
    println!(
        "plan {}   run: {}   {} event(s)",
        s["plan"].as_str().unwrap_or("").get(..12).unwrap_or(""),
        s["state"].as_str().unwrap_or(""),
        s["events"]
    );
    // Which version it is on, when the program is named to compare with.
    if let (Some(p), Some(plan)) = (program, s["plan"].as_str()) {
        if let Ok(prog) = load(p) {
            if prog.plan == plan {
                println!("version: the newest");
            } else if s["kept"] == true {
                println!(
                    "version: an earlier one (the program is now {}): the run finishes on it; `leash migrate {p} {path}` moves it if what it waits for is in the new one",
                    &prog.plan[..12]
                );
            } else {
                println!(
                    "version: an earlier one, not kept (the program is now {}): it began on a Leash that kept none",
                    &prog.plan[..12]
                );
            }
        }
    } else if s["kept"] == false && s["events"].as_u64().unwrap_or(0) > 0 {
        println!("version: not kept beside the journal");
    }
    if let Some(o) = s["origin"].as_object() {
        println!("begun by: {}", origin_line(o));
    }
    for (trial, agent) in s["trials"].as_object().into_iter().flatten() {
        println!("trial {trial}: {}", agent.as_str().unwrap_or(""));
    }
    if let Some(by) = s["cancelled"]["by"].as_str() {
        match s["cancelled"]["reason"].as_str().filter(|r| !r.is_empty()) {
            Some(why) => println!("stopped by: {by} ({why})"),
            None => println!("stopped by: {by}"),
        }
    } else if s["paused"].is_object() {
        println!("paused by: {}", leash::pause::told(&s["paused"]));
    } else if s["state"] == "paused" {
        println!("no longer paused: it goes on when it is next played");
    } else if let Some(why) = s["reason"].as_str() {
        println!("why: {why}");
        if let Some(at) = leash::failure::place(&s["failure"]) {
            println!("where: {at}");
        }
    }
    if s["cancelling"] == true {
        println!("told to stop: whoever plays it stops before its next step");
    }
    for w in s["told"].as_array().into_iter().flatten() {
        let text = w["text"].as_str().unwrap_or("").replace('\n', " ");
        let read: Vec<String> = w["read"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|r| {
                format!(
                    "`{}` at turn {}",
                    r["step"].as_str().unwrap_or(""),
                    r["turn"]
                )
            })
            .collect();
        println!(
            "told by {}: {} ({})",
            w["who"].as_str().or(w["by"].as_str()).unwrap_or(""),
            leash::expr::short(&Value::from(text), 160).trim_matches('"'),
            if read.is_empty() {
                "not read yet".into()
            } else {
                format!("read by {}", read.join(", "))
            }
        );
    }
    for line in leash::unchecked::said(&leash::unchecked::from_json(&s["unchecked"])) {
        println!("{line}");
    }
    let c = &s["cost"];
    if c.is_object() {
        // The refused attempts by kind (SPEC section 7): `2 auth, 1 output`.
        let kinds: Vec<String> = c["failures"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(k, n)| format!("{n} {k}"))
            .collect();
        println!(
            "cost: {} model turn(s), {} tokens in, {} out, {} tool call(s), {} attempt(s) refused{}, {:.1}s busy",
            c["model_turns"],
            c["input_tokens"],
            c["output_tokens"],
            c["tool_calls"],
            c["attempts_refused"],
            if kinds.is_empty() { String::new() } else { format!(" ({})", kinds.join(", ")) },
            c["busy_ms"].as_u64().unwrap_or(0) as f64 / 1000.0
        );
        for (currency, amount) in c["money"].as_object().into_iter().flatten() {
            println!("      {} {currency}", amount.as_str().unwrap_or(""));
        }
        // The input the provider's cache served, and what was written to
        // it (SPEC section 11): counted apart from `tokens in`, which is
        // what was sent afresh.
        let (read, wrote) = (
            c["cache_read"].as_u64().unwrap_or(0),
            c["cache_write"].as_u64().unwrap_or(0),
        );
        if read + wrote > 0 {
            println!("      {read} token(s) in read back from the provider's cache, {wrote} written to it");
        }
        if let Some(speed) = leash::evaluate::speed(c) {
            println!("      the models took {speed}");
        }
    }
    for step in s["steps"].as_array().into_iter().flatten() {
        let (state, path) = (
            step["state"].as_str().unwrap_or(""),
            step["path"].as_str().unwrap_or(""),
        );
        let mark = match state {
            "done" => "✓",
            "failed" => "✗",
            "waiting" | "paused" => "⏸",
            "retrying" => "↻",
            "cancelled" => "■",
            _ => "●",
        };
        // A step that failed, or is being tried again, says why, with the
        // kind of the failure as the tree does: `[auth] ...`.
        let why = match &step["failure"] {
            f if f.is_object() => {
                let reason = leash::expr::one_line(f["reason"].as_str().unwrap_or(""));
                let reason = if reason.chars().count() > 100 {
                    format!("{}...", reason.chars().take(100).collect::<String>())
                } else {
                    reason
                };
                match f["kind"].as_str() {
                    Some(k) if k != "other" => format!("  [{k}] {reason}"),
                    _ if reason.is_empty() => String::new(),
                    _ => format!("  {reason}"),
                }
            }
            _ => String::new(),
        };
        let next = match (
            step["next_try"]["at"].as_u64(),
            step["next_try"]["attempt"].as_u64(),
        ) {
            (Some(at), Some(n)) => format!("  (try {n} at {})", leash::keep::show(at)),
            _ => String::new(),
        };
        // What it has asked, and since when: a call that hangs is seen.
        let busy = match step["busy"]["since"].as_u64() {
            Some(since) => {
                let b = &step["busy"];
                let of = b["tool"].as_str().or(b["model"].as_str()).unwrap_or("");
                let ago = leash::inbox::now_ms().saturating_sub(since);
                format!("  (asked {of} {} ago)", leash::view::dur(ago))
            }
            None => String::new(),
        };
        // A workflow an agent started as a tool says so, and by whom.
        let by = match &step["call"] {
            // One an agent made says so: written by whom, in which task.
            c if c.is_object() && matches!(c["made"].as_str(), Some("task" | "workflow")) => {
                format!(
                    "  ({} {}, {} by agent {} in task {}, call {})",
                    c["made"].as_str().unwrap_or(""),
                    c["workflow"].as_str().unwrap_or(""),
                    if c["made"] == "task" {
                        "made"
                    } else {
                        "written"
                    },
                    c["agent"].as_str().unwrap_or(""),
                    c["task"]
                        .as_str()
                        .unwrap_or("")
                        .rsplit('/')
                        .next()
                        .unwrap_or(""),
                    c["key"].as_str().unwrap_or("")
                )
            }
            c if c.is_object() => format!(
                "  (workflow {}, {} task {}{}, call {})",
                leash::offered::written(c["workflow"].as_str().unwrap_or("")),
                leash::offered::begun_by(c["key"].as_str().unwrap_or("")),
                c["task"]
                    .as_str()
                    .unwrap_or("")
                    .rsplit('/')
                    .next()
                    .unwrap_or(""),
                match c["agent"].as_str().filter(|a| !a.is_empty()) {
                    Some(a) => format!(", agent {a}"),
                    None => String::new(),
                },
                c["key"].as_str().unwrap_or("")
            ),
            _ => String::new(),
        };
        let state = if state == "waiting" && step["call"].is_object() {
            "waiting on a person"
        } else {
            state
        };
        let again = match step["reused"]["run"].as_str() {
            Some(run) => format!("  (the result of run {run}, used again)"),
            None => String::new(),
        };
        println!(
            "{:<14} {}{mark} {}  {state}{busy}{why}{next}{by}{again}",
            step["addr"].as_str().unwrap_or(""),
            "  ".repeat(path.matches('/').count()),
            path.rsplit('/').next().unwrap_or("")
        );
    }
    for d in s["pending"].as_array().into_iter().flatten() {
        print_ask(d);
    }
    print_waits(&s);
    print_queued(&s);
    Ok(0)
}

/// What the person who let a queued call through changed in it, for its line.
fn edited_said(q: &Value) -> String {
    let e = &q["edited"];
    if !e.is_object() {
        return String::new();
    }
    let names: Vec<&str> = e["changed"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    format!(
        ", {} changed by {}",
        names.join(", "),
        e["who"].as_str().or(e["by"].as_str()).unwrap_or("")
    )
}

/// The calls a run queued for a person's approval, each with the run that
/// asks and where it stands; and, for such a run, the call it is for.
fn print_queued(s: &Value) {
    for q in s["queued"].as_array().into_iter().flatten() {
        println!(
            "queued for approval: {} {} -> {} ({}{})",
            q["tool"].as_str().unwrap_or(""),
            leash::expr::short(&q["args"], 120),
            q["child"].as_str().unwrap_or(""),
            q["state"].as_str().unwrap_or(""),
            if q["collapsed"] == true {
                ", queued by an earlier run".to_string()
            } else {
                edited_said(q)
            }
        );
    }
    let call = &s["origin"]["queued"];
    if call.is_object() {
        println!(
            "a queued call of run {}: {} {}",
            call["parent"].as_str().unwrap_or(""),
            call["tool"].as_str().unwrap_or(""),
            leash::expr::short(&call["args"], 120)
        );
    }
}

/// What a run waits for besides a person: a signal, until when; and the
/// things it is following, each with its next look and its deadline.
fn print_waits(s: &Value) {
    let when = |v: &Value| {
        v.as_i64()
            .and_then(chrono::DateTime::from_timestamp_millis)
            .map(|t| t.format("%Y-%m-%d %H:%M UTC").to_string())
            .unwrap_or_default()
    };
    if !s["shown"].is_null() {
        println!("shows: {}", leash::expr::short(&s["shown"], 400));
    }
    for (set, notes) in s["notes"].as_object().into_iter().flatten() {
        for (name, v) in notes.as_object().into_iter().flatten() {
            println!("{set}.{name} = {}", leash::expr::short(v, 200));
        }
    }
    if let Some(next) = s["goes_on"].as_str() {
        println!("goes on as: run {next}");
    }
    for w in s["waits_for"].as_array().into_iter().flatten() {
        if w["follow"] != true {
            println!("{}", waiting_for_said(s, w));
        }
    }
    for w in s["waits_lock"].as_array().into_iter().flatten() {
        println!("{}", waiting_for_lock_said(w));
    }
    for w in s["waits_until"].as_array().into_iter().flatten() {
        println!("{}", waiting_until_said(w));
    }
    for w in s["waits_room"].as_array().into_iter().flatten() {
        println!("{}", waiting_for_room_said(w));
    }
    for f in s["follows"].as_array().into_iter().flatten() {
        let wake = f["wake"]
            .as_str()
            .map(|w| format!(", or when {w} comes"))
            .unwrap_or_default();
        println!(
            "following with {} every {} until {} (look {}, next {}{wake}, gives up {})",
            f["tool"].as_str().unwrap_or(""),
            f["every"].as_str().unwrap_or(""),
            f["until"].as_str().unwrap_or(""),
            f["looks"],
            when(&f["next_look"]),
            when(&f["deadline"]),
        );
    }
}

/// The program a run was played by, on the version the run is on, with
/// the run's first event. `None`: its program is not known (not named,
/// and not this directory's).
fn program_of_run(
    path: &str,
    program: Option<&str>,
) -> Result<Option<(leash::Program, Value)>, String> {
    let first = leash::journal::text(path)
        .map_err(|e| format!("{path}: {e}"))?
        .lines()
        .next()
        .and_then(|l| serde_json::from_str::<Value>(l).ok())
        .ok_or(format!("{path}: no run in this journal"))?;
    let plan = leash::journal::text(path)
        .ok()
        .and_then(|t| leash::versions::plan_of(&t))
        .unwrap_or_else(|| first["plan"].as_str().unwrap_or("").to_string());
    // The run is drawn on the version it is on, newest or kept.
    let program = match program {
        Some(p) => {
            let prog = load(p)?;
            if prog.plan == plan {
                prog
            } else if let Some(old) = leash::versions::on(&prog, path)? {
                old
            } else {
                return Err(format!(
                    "{path} is a run of another program (plan {}), not of {p} (plan {})",
                    plan.get(..12).unwrap_or(&plan),
                    &prog.plan[..12]
                ));
            }
        }
        None => match load(".") {
            Ok(prog) if prog.plan == plan => prog,
            Ok(prog) => match leash::versions::on(&prog, path) {
                Ok(Some(old)) => old,
                _ => return Ok(None),
            },
            _ => return Ok(None),
        },
    };
    Ok(Some((program, first)))
}

/// The run as a tree, once or until it ends. `None`: its program is not
/// known (not named, and not this directory's), so it cannot be drawn.
fn status_tree(path: &str, program: Option<&str>, watch: bool) -> Result<Option<i32>, String> {
    let Some((program, first)) = program_of_run(path, program)? else {
        return Ok(None);
    };
    let wf = program.workflow(first["data"]["workflow"].as_str())?;
    let make = || {
        let mut v = leash::view::View::new(&program.file, wf);
        v.journal = Some(path.to_string());
        v.load(path);
        v
    };
    // It goes no further on its own once it has ended, or waits on a person.
    let ended = |v: &leash::view::View| {
        v.outcome.is_some() || v.cancelled() || (!v.waiting().is_empty() && !v.busy())
    };
    let asks = |v: &leash::view::View| {
        for q in v.waiting() {
            println!(
                "\x1b[35m⏸\x1b[0m {}  \x1b[2manswer with:\x1b[0m leash answer {path} {} <{}> --as {}",
                q["id"].as_str().unwrap_or(""),
                q["id"].as_str().unwrap_or(""),
                said_to(&q, "|"),
                q["roles"][0].as_str().unwrap_or("ROLE")
            );
        }
    };
    if !watch {
        use std::io::IsTerminal;
        let (_, cols) = leash::view::term_size();
        let v = make();
        let colour = std::io::stdout().is_terminal();
        println!(
            "{}",
            leash::view::render(&v, cols.saturating_sub(1), colour)
        );
        asks(&v);
        return Ok(Some(0));
    }
    let view = std::sync::Mutex::new(make());
    let drawn = std::sync::Mutex::new(0usize);
    let mut tick = 0;
    loop {
        leash::view::draw(&view, &drawn, tick, true);
        if ended(&view.lock().unwrap_or_else(|e| e.into_inner())) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
        tick += 1;
        if tick % 2 == 0 {
            let fresh = make();
            *view.lock().unwrap_or_else(|e| e.into_inner()) = fresh;
        }
    }
    leash::view::draw(&view, &drawn, 0, false);
    asks(&view.lock().unwrap_or_else(|e| e.into_inner()));
    Ok(Some(0))
}

fn cmd_audit(program: &str, journal: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    tenant_guard(journal, flags)?;
    let program = load(program)?;
    let json = flags.get("format").is_some_and(|f| f == "json");
    // Read against the version the run is on.
    if let Some(old) = leash::versions::on(&program, journal)? {
        if !json {
            println!("this run is on version {}, not the newest", &old.plan[..12]);
        }
    }
    let a = program.audit(journal)?;
    // The chain of the journal: told to anyone who audits, checked
    // strictly under --verify.
    let strict = flags.contains_key("verify");
    let text = leash::journal::text(journal).map_err(|e| format!("{journal}: {e}"))?;
    // Signed where the program the run is on says journals are signed, and
    // checked against its key, or the one given.
    let policy_var = leash::versions::on(&program, journal)?
        .map(|p| p.file.signing_var().map(String::from))
        .unwrap_or_else(|| program.file.signing_var().map(String::from));
    let key = trusted_key(
        &text,
        flags.get("pubkey").map(String::as_str),
        policy_var.as_deref(),
    )?;
    let chain = leash::chain::verify_as(&text, key.as_deref(), policy_var.is_some());
    // The head it is held to: written down elsewhere and given, else the one
    // the engine kept beside it.
    let head = leash::chain::check_head(
        &text,
        journal,
        flags.get("head").map(String::as_str),
        key.as_deref(),
    );
    if json {
        let mut doc = serde_json::json!({
            "planned": a.planned, "done": a.done, "problems": a.problems, "remaining": a.remaining,
            "chain": chain.json(),
            "head": head.as_ref().map(|h| h.json()),
        });
        doc["calls"] = serde_json::json!(leash::offered::calls(&leash::trace::read(journal)?)
            .iter()
            .map(|c| c.json())
            .collect::<Vec<_>>());
        doc["queued"] = serde_json::json!(leash::queued_of(journal, &leash::trace::read(journal)?));
        doc["actions"] = serde_json::json!(program
            .actions(journal)?
            .iter()
            .map(
                |x| serde_json::json!({"addr": x.addr, "tool": x.tool, "args": x.args,
                "asked": x.asked.as_ref().map(|(a, b)| serde_json::json!({"answer": a, "by": b})),
                "edited": (!x.edited.is_empty())
                    .then(|| serde_json::json!({"changed": x.edited, "was": x.was}))})
            )
            .collect::<Vec<_>>());
        println!(
            "{}",
            serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?
        );
    } else {
        println!("{} of {} planned step(s) played", a.done, a.planned);
        for r in &a.remaining {
            println!("  not played yet: {r}");
        }
        for p in &a.problems {
            println!("  PROBLEM: {p}");
        }
        for line in leash::audit::actions_said(&program.actions(journal)?) {
            println!("{line}");
        }
        // The calls queued for a person's approval, and the runs that ask.
        for q in leash::queued_of(journal, &leash::trace::read(journal)?) {
            println!(
                "queued for approval: {} {} -> {} ({}{})",
                q["tool"].as_str().unwrap_or(""),
                leash::expr::short(&q["args"], 120),
                q["child"].as_str().unwrap_or(""),
                q["state"].as_str().unwrap_or(""),
                edited_said(&q)
            );
        }
        // The workflows agents started as tools, each where it was played.
        let calls = leash::offered::calls(&leash::trace::read(journal)?);
        if !calls.is_empty() {
            println!("workflows started as tools:");
            for c in &calls {
                println!("  {}", c.said());
            }
        }
        for line in chain.said() {
            println!("{line}");
        }
        match &head {
            Some(h) => println!("{}", h.said()),
            None if strict => println!(
                "head: none kept beside it (`.heads/`) and none given (`--head`): a journal cut short at its end cannot be told from one that ended there"
            ),
            None => {}
        }
    }
    // A broken chain is a failure always. Under --verify the journal is
    // held to it more strictly: never chained, or signed and not checked,
    // fails too.
    let unproven = chain.broken.is_some()
        || head.as_ref().is_some_and(|h| h.fails())
        || (strict
            && (chain.unchained_whole()
                || chain.chained == 0
                || (chain.signed_journal() && !chain.signatures_checked())));
    // A run that has not ended owes the steps it has not reached yet:
    // that is 2, "not yet", and not a failure. One that ended with steps
    // missing, or anything wrong, is 1.
    let ended = text.lines().any(|l| {
        serde_json::from_str::<serde_json::Value>(l).is_ok_and(|e| {
            matches!(
                e["kind"].as_str(),
                Some("run.done" | "run.failed" | "run.cancelled")
            )
        })
    });
    Ok(if !a.problems.is_empty() || unproven {
        1
    } else if a.remaining.is_empty() {
        0
    } else if ended {
        1
    } else {
        2
    })
}

/// The public key signatures are held to: the one given, or the one of the
/// key in the variable the policy names, or of the one the journal says it is
/// signed with: if this machine holds that key.
fn trusted_key(
    text: &str,
    given: Option<&str>,
    policy: Option<&str>,
) -> Result<Option<Vec<u8>>, String> {
    if let Some(k) = given {
        return leash::chain::public_key(k).map(Some);
    }
    let declared = text
        .lines()
        .next()
        .and_then(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .and_then(|e| e["data"]["signing"]["key_env"].as_str().map(String::from));
    Ok(policy
        .map(String::from)
        .or(declared)
        .and_then(|v| leash::chain::Signer::from_env(&v).ok())
        .and_then(|s| leash::chain::public_key(&s.public).ok()))
}

/// `leash serve <workspace>`: every member, in this process.
fn cmd_serve_workspace(path: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let ws = load_workspace(path)?;
    for m in &ws.members {
        if let Some(missing) = m.program.missing_keys() {
            return Err(format!("member `{}`: {missing}", m.name));
        }
    }
    let port = flags.get("port").map(String::as_str).unwrap_or("7700");
    let runs = flags.get("runs").map(String::as_str).unwrap_or("runs");
    let host = flags.get("host").map(String::as_str).unwrap_or("127.0.0.1");
    if flags
        .get("open")
        .is_some_and(|v| !matches!(v.as_str(), "no" | "false" | "off"))
    {
        std::env::set_var("LEASH_OPEN", "yes");
    }
    let stream = flags
        .get("stream")
        .is_some_and(|v| !matches!(v.as_str(), "no" | "false" | "off"));
    set_max_runs(flags)?;
    let served = leash::serve::serve_workspace_over(
        ws,
        runs,
        &format!("{host}:{port}"),
        stream,
        transport_of(flags)?,
    );
    leash::serve_ops::finish_logs();
    served?;
    Ok(0)
}

/// `--max-runs N`: how many runs the server plays at once.
fn set_max_runs(flags: &HashMap<String, String>) -> Result<(), String> {
    // `--tls-cert` and `--tls-key` (or LEASH_TLS_CERT and LEASH_TLS_KEY):
    // HTTPS, off unless both are given.
    let from = |flag: &str, var: &str| {
        flags
            .get(flag)
            .cloned()
            .or_else(|| std::env::var(var).ok().filter(|v| !v.is_empty()))
    };
    match (
        from("tls-cert", "LEASH_TLS_CERT"),
        from("tls-key", "LEASH_TLS_KEY"),
    ) {
        (None, None) => {}
        (Some(c), Some(k)) => {
            leash::serve_tls::configure(std::path::Path::new(&c), std::path::Path::new(&k))?;
            println!("leash: HTTPS on, with the certificate {c}: callers use https://");
        }
        _ => {
            return Err(
                "--tls-cert and --tls-key go together (or LEASH_TLS_CERT and LEASH_TLS_KEY)".into(),
            )
        }
    }
    // `--shard i/n`: the tenants of this process, when they are shared out.
    if let Some(v) = flags.get("shard") {
        let bad =
            || format!("--shard takes i/n, a shard and how many there are (0/4 .. 3/4), not `{v}`");
        let (i, n) = v.split_once('/').ok_or_else(bad)?;
        let (i, n): (u64, u64) = (
            i.trim().parse().map_err(|_| bad())?,
            n.trim().parse().map_err(|_| bad())?,
        );
        if n == 0 || i >= n {
            return Err(bad());
        }
        leash::serve::shard(i, n);
    }
    if let Some(n) = flags.get("max-runs") {
        let n: usize = n
            .parse()
            .ok()
            .filter(|n| *n >= 1)
            .ok_or("--max-runs takes a number of runs, 1 or more")?;
        leash::serve::max_runs(n);
    }
    // What production asks of a server: how many connections at once, how
    // long it drains when told to stop, its logs, who reads its metrics.
    if let Some(n) = flags.get("max-connections") {
        let n: usize = n
            .parse()
            .ok()
            .filter(|n| *n >= 1)
            .ok_or("--max-connections takes a number of connections, 1 or more")?;
        leash::serve_ops::set_max_connections(n);
    }
    if let Some(d) = flags.get("drain-timeout") {
        let secs: u64 = d
            .strip_suffix('s')
            .unwrap_or(d)
            .parse()
            .map_err(|_| "--drain-timeout takes seconds: `--drain-timeout 25` or `25s`")?;
        leash::serve_ops::set_drain(std::time::Duration::from_secs(secs));
    }
    if let Some(d) = flags.get("keep-alive") {
        let secs: u64 = d
            .strip_suffix('s')
            .unwrap_or(d)
            .parse()
            .map_err(|_| "--keep-alive takes seconds a connection may wait idle for its next request: `--keep-alive 5` (0: one request a connection)")?;
        leash::serve_ops::set_keep_alive(std::time::Duration::from_secs(secs));
    }
    if let Some(n) = flags.get("keep-alive-requests") {
        let n: usize = n
            .parse()
            .ok()
            .filter(|n| *n >= 1)
            .ok_or("--keep-alive-requests takes a number of requests, 1 or more")?;
        leash::serve_ops::set_keep_alive_requests(n);
    }
    if let Some(r) = flags.get("rate-limit") {
        let rate = leash::serve_ops::parse_rate(r, flags.get("rate-burst").map(String::as_str))?;
        leash::serve_ops::set_rate(rate);
    } else if flags.contains_key("rate-burst") {
        return Err("--rate-burst goes with --rate-limit".into());
    }
    let view = flags
        .get("view")
        .is_some_and(|v| !matches!(v.as_str(), "no" | "false" | "off"));
    leash::serve_ops::set_view(view);
    let says = flags
        .get("says")
        .is_some_and(|v| !matches!(v.as_str(), "no" | "false" | "off"));
    leash::serve_ops::set_says(says);
    let traced = trace_to(flags);
    if !traced.is_empty() {
        let (service, words) = (trace_service(flags), trace_words(flags)?);
        let (events, pieces) = trace_events(flags)?;
        // The address alone: what stands before an `@` or behind a `?` may be
        // a password or a key.
        let shown = |url: &String| {
            let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
            let shown = rest.split(['?', '#']).next().unwrap_or(rest);
            let shown = shown.rsplit('@').next().unwrap_or(shown);
            format!("{scheme}://{shown}")
        };
        let said = format!(
            "leash: the runs' traces are sent to {}, as the service `{service}`{}{}",
            traced.iter().map(shown).collect::<Vec<_>>().join(" and "),
            match words {
                true => ", with what the models and the tools said",
                false => "",
            },
            match (events, pieces) {
                (_, true) => {
                    ", and what begins and happens as it does, with the pieces of the models' answers"
                }
                (true, _) => ", and what begins and happens as it does",
                _ => "",
            }
        );
        let to = |events| {
            let service = service.clone();
            let all = traced.clone().into_iter().enumerate();
            all.map(move |(nth, url)| leash::trace_out::To {
                url,
                nth,
                service: service.clone(),
                words,
                events,
                pieces: events && pieces,
            })
        };
        let live = to(true).filter(|_| events);
        leash::trace_out::begin(to(false).chain(live).collect())?;
        println!("{said}");
    } else if let Some(one) =
        (["trace-words", "trace-events"].iter()).find(|f| flags.contains_key(**f))
    {
        return Err(format!("--{one} goes with --trace"));
    }
    match flags.get("metrics").map(String::as_str) {
        None | Some("token") => {}
        Some("open") => leash::serve_ops::set_metrics(leash::serve_ops::MetricsAccess::Open),
        Some("off") => leash::serve_ops::set_metrics(leash::serve_ops::MetricsAccess::Off),
        Some(other) => {
            return Err(format!(
                "--metrics takes `token` (the default: /metrics asks for LEASH_TOKEN), `open` or `off`, not `{other}`"
            ))
        }
    }
    match flags.get("log").map(String::as_str) {
        None | Some("text") => {}
        Some("json") => leash::serve_ops::log_json()?,
        Some(other) => {
            return Err(format!(
                "--log takes `text` (the default) or `json`, not `{other}`"
            ))
        }
    }
    leash::serve_ops::stop_on_signals();
    Ok(())
}

fn cmd_serve(path: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    if leash::workspace::is_workspace(path) {
        return cmd_serve_workspace(path, flags);
    }
    let mut program = load(path)?;
    // `--model`: every agent that asks a provider's model on this one, for
    // as long as this server runs (a rehearsal on a model of this machine).
    if let Some(m) = flags.get("model") {
        for line in leash::on_model::put_on(&mut program, m)? {
            println!("leash: {line}");
        }
    }
    // Found now, by whoever starts the server, not by the first run at night.
    if let Some(m) = program.missing_keys() {
        return Err(m);
    }
    let port = flags.get("port").map(String::as_str).unwrap_or("7700");
    let runs = flags.get("runs").map(String::as_str).unwrap_or("runs");
    // On this machine only, unless told otherwise.
    let host = flags.get("host").map(String::as_str).unwrap_or("127.0.0.1");
    // Beyond this machine without a `LEASH_TOKEN`, only when it is meant.
    if flags
        .get("open")
        .is_some_and(|v| !matches!(v.as_str(), "no" | "false" | "off"))
    {
        std::env::set_var("LEASH_OPEN", "yes");
    }
    let stream = flags
        .get("stream")
        .is_some_and(|v| !matches!(v.as_str(), "no" | "false" | "off"));
    set_max_runs(flags)?;
    // A member in a process of its own talks to the others over a transport.
    if let Some(transport) = transport_of(flags)? {
        let (workspace, member) = leash::workspace::membership(path)?.ok_or_else(|| {
            format!("--transport is for a member of a workspace, and {path} is listed by none (a `workspace.leash` above it lists its members)")
        })?;
        let served = leash::serve::serve_member(
            program,
            runs,
            &format!("{host}:{port}"),
            stream,
            &member,
            leash::serve::Remote {
                transport,
                workspace,
            },
        );
        leash::serve_ops::finish_logs();
        served?;
        return Ok(0);
    }
    let served = leash::serve::serve_streaming(program, runs, &format!("{host}:{port}"), stream);
    leash::serve_ops::finish_logs();
    served?;
    Ok(0)
}

/// The program's workflows as the tools of an assistant on this machine,
/// which starts this command and speaks to it on its input and output.
fn cmd_mcp(path: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    use std::io::IsTerminal;
    let given = std::path::Path::new(path);
    if leash::workspace::is_workspace(path) {
        return Err(format!(
            "{path} is a workspace: `leash mcp` takes one of its members, a program"
        ));
    }
    let whole = leash::real::path(given).map_err(|e| format!("{path}: {e}"))?;
    if std::io::stdin().is_terminal() {
        eprintln!(
            "leash: this is for an assistant to start, which then speaks to it here. Give yours this command: `leash mcp {}`",
            whole.display()
        );
    }
    // An assistant starts its tools from wherever it is: the program works
    // in its own folder, as if it were started there.
    let folder = match whole.is_dir() {
        true => whole.clone(),
        false => whole.parent().map(Into::into).unwrap_or_default(),
    };
    let runs = match flags.get("runs") {
        Some(r) => std::path::absolute(r).map_err(|e| format!("{r}: {e}"))?,
        None => folder.join("runs"),
    };
    let messages = leash::stdio::messages();
    let mut program = load(&whole.to_string_lossy())?;
    if let Some(m) = flags.get("model") {
        for line in leash::on_model::put_on(&mut program, m)? {
            eprintln!("leash: {line}");
        }
    }
    if let Some(m) = program.missing_keys() {
        return Err(m);
    }
    std::env::set_current_dir(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    leash::serve::serve_assistant(
        program,
        &runs.to_string_lossy(),
        messages,
        std::time::Duration::from_secs(5),
    )?;
    Ok(0)
}

/// The program's policy put to the journals of runs that already happened.
fn cmd_policy_check(path: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let program = load(path)?;
    let against = flags.get("against").ok_or(
        "say which runs to put it to: `--against runs/` (a folder of journals), or `--against runs/r1.jsonl,runs/r2.jsonl`",
    )?;
    let paths = leash::whatif::journals(against);
    if paths.is_empty() {
        return Err(format!("{against}: no journal there"));
    }
    // What the owner has set on the rules is read from the board beside the
    // journals, unless the code alone is asked for.
    let (stored, settings) = match (
        flags.get("settings").map(String::as_str),
        leash::whatif::board_of(against),
    ) {
        (Some("code"), _) | (None, None) => (
            leash::whatif::no_settings(),
            "as the code writes them".to_string(),
        ),
        (Some("board") | None, Some(b)) => (
            leash::whatif::settings_of(&b),
            format!("as set now on {}", b.display()),
        ),
        (Some("board"), None) => {
            return Err(format!(
                "{against}: no board.json there to read the rules' settings from"
            ))
        }
        (Some(other), _) => return Err(format!("--settings is `code` or `board`, not `{other}`")),
    };
    let report = leash::whatif::check(
        &program.file,
        path,
        &program.plan,
        &paths,
        &stored,
        &settings,
    );
    match flags.get("format").map(String::as_str) {
        None | Some("text") => print!("{}", report.text()),
        Some("json") => println!(
            "{}",
            serde_json::to_string_pretty(&report.json()).map_err(|e| e.to_string())?
        ),
        Some(other) => return Err(format!("--format is `text` or `json`, not `{other}`")),
    }
    Ok(if report.changed() > 0 || report.stopped() > 0 {
        1
    } else {
        0
    })
}
/// Scores the share of finished runs each `eval live` reads, with its judge.
fn cmd_score(path: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let program = load(path)?;
    if program.file.live_evals.is_empty() {
        println!("no `eval live` in this program");
        return Ok(0);
    }
    if let Some(m) = program.missing_keys() {
        return Err(m);
    }
    let runs = flags.get("runs").map(String::as_str).unwrap_or("runs");
    let mut host = leash::live::LiveHost::new(&program.file);
    let done = leash::scoring::sweep(
        &program,
        std::path::Path::new(runs),
        &mut host,
        flags.get("eval").map(String::as_str),
    )?;
    for (eval, run, passed, of) in &done.scored {
        println!("eval live \"{eval}\": {run}: {passed} of {of} held");
    }
    println!(
        "{} run(s) scored now, {} already scored before",
        done.scored.len(),
        done.already
    );
    Ok(0)
}

/// What the live scoring has found.
fn cmd_scores(path: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let program = load(path)?;
    let runs = flags.get("runs").map(String::as_str).unwrap_or("runs");
    let r = leash::scoring::report(&program, std::path::Path::new(runs));
    match flags.get("format").map(String::as_str) {
        None | Some("text") => print!("{}", leash::scoring::text(&r)),
        Some("json") => println!(
            "{}",
            serde_json::to_string_pretty(&r).map_err(|e| e.to_string())?
        ),
        Some(other) => return Err(format!("--format is `text` or `json`, not `{other}`")),
    }
    Ok(if r["met"] == true { 0 } else { 1 })
}

/// `leash trial <program> [name] [--runs DIR] [--since DATE] [--format json]`:
/// what each agent of the program's trials gave, on the runs that drew it.
fn cmd_trial(
    path: &str,
    name: Option<&str>,
    flags: &HashMap<String, String>,
) -> Result<i32, String> {
    let program = load(path)?;
    if let Some(n) = name {
        if !program.file.trials.iter().any(|t| t.name == n) {
            let known: Vec<&str> = program
                .file
                .trials
                .iter()
                .map(|t| t.name.as_str())
                .collect();
            return Err(match known.is_empty() {
                true => "this program has no `trial`".to_string(),
                false => format!(
                    "there is no trial `{n}`: this program has {}",
                    known.join(", ")
                ),
            });
        }
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let since = match flags.get("since") {
        None => None,
        Some(v) => Some(leash::costs::moment(v, false, now).map_err(|e| format!("--since: {e}"))?),
    };
    let runs = flags.get("runs").map(String::as_str).unwrap_or("runs");
    let r = leash::trial::report(&program, std::path::Path::new(runs), name, since);
    match flags.get("format").map(String::as_str) {
        None | Some("text") => print!("{}", leash::trial::text(&r)),
        Some("json") => println!(
            "{}",
            serde_json::to_string_pretty(&r).map_err(|e| e.to_string())?
        ),
        Some(other) => return Err(format!("--format is `text` or `json`, not `{other}`")),
    }
    Ok(0)
}

/// `leash costs <program> [--runs DIR] [--by ...] [--since DATE] [--until DATE]
/// [--format text|json|csv]`: what the runs in a folder spent.
///
/// `leash costs <RUN.jsonl> [--turns yes] [--format text|json|csv]`: one run,
/// its steps with the dearest first, or its turns in order.
fn cmd_costs(path: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    if path.ends_with(".jsonl") {
        return cmd_costs_of_run(path, flags);
    }
    if flags.contains_key("turns") {
        return Err("--turns is of one run: leash costs <RUN.jsonl> --turns yes".into());
    }
    let program = load(path)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let by = leash::costs::By::parse(flags.get("by").map(String::as_str).unwrap_or("workflow"))?;
    let since_ms = match flags.get("since") {
        None => None,
        Some(v) => Some(leash::costs::moment(v, false, now).map_err(|e| format!("--since: {e}"))?),
    };
    let until_ms = match flags.get("until") {
        None => None,
        Some(v) => Some(leash::costs::moment(v, true, now).map_err(|e| format!("--until: {e}"))?),
    };
    if let (Some(s), Some(u)) = (since_ms, until_ms) {
        if s >= u {
            return Err("--since is after --until".into());
        }
    }
    let format = flags.get("format").map(String::as_str).unwrap_or("text");
    if !matches!(format, "text" | "json" | "csv") {
        return Err(format!(
            "--format is `text`, `json` or `csv`, not `{format}`"
        ));
    }
    let o = leash::costs::Options {
        runs: flags
            .get("runs")
            .map(String::as_str)
            .unwrap_or("runs")
            .into(),
        by,
        since_ms,
        until_ms,
    };
    let r = leash::costs::report(&program, &o);
    match format {
        "json" => println!(
            "{}",
            serde_json::to_string_pretty(&r).map_err(|e| e.to_string())?
        ),
        "csv" => print!("{}", leash::costs::csv(&r)),
        _ => print!("{}", leash::costs::text(&r)),
    }
    Ok(0)
}

fn cmd_costs_of_run(path: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    tenant_guard(path, flags)?;
    // Said, not passed over: these choose among runs, and this is one.
    if let Some(f) = ["by", "runs", "since", "until"]
        .iter()
        .find(|f| flags.contains_key(**f))
    {
        return Err(format!(
            "--{f} is of the runs of a program (`leash costs <program> --{f} ...`), not of one run"
        ));
    }
    let by_turn = flags
        .get("turns")
        .is_some_and(|v| !matches!(v.as_str(), "no" | "false" | "off"));
    let r = leash::costs::run_report(path)?;
    match flags.get("format").map(String::as_str) {
        None | Some("text") => print!("{}", leash::costs::run_text(&r, by_turn)),
        Some("json") => println!(
            "{}",
            serde_json::to_string_pretty(&r).map_err(|e| e.to_string())?
        ),
        Some("csv") => print!("{}", leash::costs::run_csv(&r, by_turn)),
        Some(other) => {
            return Err(format!(
                "--format is `text`, `json` or `csv`, not `{other}`"
            ))
        }
    }
    Ok(0)
}

fn since_flag(flags: &HashMap<String, String>) -> Result<Option<u64>, String> {
    match flags.get("since") {
        None => Ok(None),
        Some(v) => Ok(Some(
            leash::expr::duration_ms(v)
                .filter(|m| *m >= 0)
                .ok_or(format!(
                    "--since is a duration like `90m`, `12h` or `30d`, not `{v}`"
                ))? as u64,
        )),
    }
}

fn scan_flags(flags: &HashMap<String, String>) -> Result<leash::learn::Scan, String> {
    let on = |name: &str| matches!(flags.get(name).map(String::as_str), Some("yes" | "true"));
    Ok(leash::learn::Scan {
        runs: flags
            .get("runs")
            .map(String::as_str)
            .unwrap_or("runs")
            .into(),
        since_ms: since_flag(flags)?,
        workflow: flags.get("workflow").cloned(),
        all_versions: on("all-versions"),
    })
}

/// What keeps being refused, and the change that would stop it.
fn cmd_learn(args: &[String], flags: &HashMap<String, String>) -> Result<i32, String> {
    let program = load(&args[0])?;
    let scan = scan_flags(flags)?;
    let runs = scan.runs.clone();
    let on = |name: &str| matches!(flags.get(name).map(String::as_str), Some("yes" | "true"));
    match (args.get(1).map(String::as_str), args.get(2)) {
        (None, None) | (Some("propose"), None) => {
            let min = match flags.get("min") {
                None => 3,
                Some(v) => v
                    .parse::<usize>()
                    .ok()
                    .filter(|n| *n >= 1)
                    .ok_or(format!("--min is a number from 1, not `{v}`"))?,
            };
            let mut r = leash::learn::analyze(&program, &leash::learn::Options { scan, min });
            if let Some(agent) = flags.get("judge") {
                if let Some(m) = program.missing_keys() {
                    return Err(m);
                }
                let mut host = leash::live::LiveHost::new(&program.file);
                let n = leash::learn::phrase(&mut host, &program, &runs, &mut r, agent)?;
                eprintln!(
                    "`{agent}` worded {n} criterion line(s); each question and answer is in {}",
                    leash::learn::log_path(&runs).display()
                );
            }
            let new = leash::learn::record(&r, &runs, &program.plan)?;
            let log = leash::learn::read_log(&runs);
            if on("json") {
                let rows: Vec<serde_json::Value> = r
                    .groups
                    .iter()
                    .map(|(g, p)| serde_json::json!({"task": g.task, "reason": g.reason, "count": g.count, "runs": g.runs,
                        "sources": g.by_source, "proposal": p.as_ref().map(|p| {
                            let mut j = p.json();
                            j["status"] = serde_json::json!(leash::learn::status_of(&log, &p.id));
                            j
                        })}))
                    .collect();
                println!(
                    "{}",
                    serde_json::to_string_pretty(
                        &serde_json::json!({"runs": r.runs, "groups": rows})
                    )
                    .map_err(|e| e.to_string())?
                );
            } else {
                print!("{}", leash::learn::text(&r, &log));
                if new > 0 {
                    println!(
                        "\n{new} proposal(s) written to {}. Nothing is changed: `leash learn {} show ID`, then `approve ID`, then `apply ID`.",
                        leash::learn::log_path(&runs).display(),
                        args[0]
                    );
                }
            }
            Ok(0)
        }
        (Some("list"), None) => {
            let all = leash::learn::list(&runs);
            if on("json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?
                );
            } else if all.is_empty() {
                println!("no proposal yet (leash learn {})", args[0]);
            }
            for p in &all {
                if !on("json") {
                    println!(
                        "{}  {:<9} {}: {}",
                        p["id"].as_str().unwrap_or(""),
                        p["status"].as_str().unwrap_or(""),
                        p["task"].as_str().unwrap_or(""),
                        match p["kind"] == "wording" {
                            true => format!(
                                "other words: {}",
                                p["line"].as_str().unwrap_or("").replace('\n', " ")
                            )
                            .chars()
                            .take(100)
                            .collect::<String>(),
                            false => p["line"].as_str().unwrap_or("").to_string(),
                        }
                    );
                }
            }
            Ok(0)
        }
        (Some("show"), Some(id)) => {
            let p = leash::learn::proposal(&runs, id).ok_or(format!("no proposal `{id}`"))?;
            println!("{}", p.because);
            print!("{}", leash::learn::patch_text(&program, &p)?);
            Ok(0)
        }
        (Some(verb @ ("approve" | "reject")), Some(id)) => {
            let who = flags
                .get("who")
                .cloned()
                .or_else(|| std::env::var("USER").ok())
                .unwrap_or_else(|| "owner".into());
            leash::learn::decide(&runs, id, verb == "approve", &who)?;
            println!("proposal {id} {}d by {who}", verb);
            Ok(0)
        }
        (Some("apply"), Some(id)) => {
            let (file, from, to) = leash::learn::apply(&program, &runs, id)?;
            println!(
                "proposal {id} applied to {file}\nversion {} -> {}",
                &from[..from.len().min(12)],
                &to[..to.len().min(12)]
            );
            println!("the new version is kept beside the journals; runs begun now are on it, runs under way finish on the one they began on");
            Ok(0)
        }
        _ => Err(
            "`leash learn <program> [list | show ID | approve ID | reject ID | apply ID]`".into(),
        ),
    }
}

/// The words of a task or of an agent, searched against an eval.
fn cmd_tune(path: &str, target: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let program = load(path)?;
    if let Some(m) = program.missing_keys() {
        return Err(m);
    }
    let number = |k: &str| -> Result<Option<usize>, String> {
        flags
            .get(k)
            .map(|v| {
                (v.parse::<usize>().ok())
                    .filter(|n| *n >= 1)
                    .ok_or(format!("--{k} takes a whole number, 1 or more, not `{v}`"))
            })
            .transpose()
    };
    let limit = match flags.get("limit") {
        None => None,
        Some(v) => {
            let m = leash::money::Money::parse(v)
                .map_err(|e| format!("--limit: {e} (`--limit \"2.00 USD\"`)"))?;
            let cents = 10i64.pow(leash::money::decimals(&m.currency).unwrap_or(2));
            Some((m.minor.saturating_mul(1_000_000) / cents, m.currency))
        }
    };
    let o = leash::tune::Options {
        by: flags.get("by").cloned(),
        eval: flags.get("eval").cloned(),
        limit,
        plays: number("plays")?,
        tries: number("tries")?.unwrap_or(8),
        times: number("times")?.map(|n| n as u32),
        parallel: number("parallel")?.unwrap_or(1),
        runs: flags.get("runs").map_or("runs", String::as_str).into(),
    };
    let r = leash::tune::run(&program, path, target, &o, &|l| eprintln!("{l}"))?;
    if flags.get("format").is_some_and(|f| f == "json") {
        println!(
            "{}",
            serde_json::to_string_pretty(&r).map_err(|e| e.to_string())?
        );
    } else {
        print!("{}", leash::tune::text(&r, path));
    }
    Ok(0)
}

/// How far each judge can be trusted, from what the owner decided.
fn cmd_judges(path: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let program = load(path)?;
    let num = |name: &str, default: f64| -> Result<f64, String> {
        match flags.get(name) {
            None => Ok(default),
            Some(v) => v
                .trim_end_matches('%')
                .parse::<f64>()
                .ok()
                .filter(|n| (0.0..=100.0).contains(n))
                .ok_or(format!("--{name} is a percentage, 0 to 100, not `{v}`")),
        }
    };
    let d = leash::judges::Options::default();
    let o = leash::judges::Options {
        scan: scan_flags(flags)?,
        max_false_yes: num("max-false-yes", d.max_false_yes)?,
        min: match flags.get("min") {
            None => d.min,
            Some(v) => v
                .parse()
                .map_err(|_| format!("--min is a number, not `{v}`"))?,
        },
    };
    let r = leash::judges::report(&program, &o);
    if matches!(flags.get("json").map(String::as_str), Some("yes" | "true"))
        || flags.get("format").is_some_and(|f| f == "json")
    {
        println!(
            "{}",
            serde_json::to_string_pretty(&r).map_err(|e| e.to_string())?
        );
    } else {
        print!("{}", leash::judges::text(&r));
    }
    // A judge that is flagged fails a `--check yes`, for a schedule or CI.
    let check = matches!(flags.get("check").map(String::as_str), Some("yes" | "true"));
    Ok(
        if check && r["flagged"].as_array().is_some_and(|f| !f.is_empty()) {
            1
        } else {
            0
        },
    )
}

/// Per task, across the finished runs: whether the agent holds it alone.
/// `leash calls`: every workflow started as a tool across the runs of a
/// folder, the newest last.
fn cmd_calls(path: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let program = load(path)?;
    let offered = leash::offered::offered(&program.file);
    let name = flags.get("workflow").map(String::as_str);
    if let Some(n) = name {
        let bare = leash::offered::unshown(n).unwrap_or(n);
        let bare = bare.strip_prefix("workflow.").unwrap_or(bare);
        // A workflow an agent wrote is named as it wrote it: any name may be one.
        if !leash::made::asked(&program.file)
            && !offered.iter().any(|(short, full)| {
                short == bare || full == bare || leash::offered::written(full) == bare
            })
        {
            let names: Vec<&str> = offered
                .iter()
                .map(|(_, full)| leash::offered::written(full))
                .collect();
            return Err(if names.is_empty() {
                "no task of this program is offered a workflow as a tool".to_string()
            } else {
                format!(
                    "--workflow {n}: no workflow of this program is offered as a tool by that name{} (offered: {})",
                    leash::check::near(bare, offered.iter().map(|(s, _)| s.as_str())),
                    names.join(", ")
                )
            });
        }
    }
    let since = match flags.get("since") {
        None => None,
        Some(v) => {
            let ms = leash::expr::duration_ms(v)
                .filter(|m| *m >= 0)
                .ok_or(format!(
                    "--since is a duration like `90m`, `12h` or `7d`, not `{v}`"
                ))? as u64;
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            Some(now.saturating_sub(ms))
        }
    };
    let runs = flags.get("runs").map(String::as_str).unwrap_or("runs");
    let state = flags.get("state").map(String::as_str);
    if let Some(s) =
        state.filter(|s| !matches!(*s, "running" | "waiting" | "done" | "failed" | "cancelled"))
    {
        return Err(format!(
            "--state {s}: running, waiting, done, failed or cancelled"
        ));
    }
    let found: Vec<leash::offered::Found> =
        leash::offered::across(std::path::Path::new(runs), name, since)
            .into_iter()
            .filter(|f| state.is_none_or(|s| f.call.state == s))
            .collect();
    if matches!(flags.get("json").map(String::as_str), Some("yes" | "true"))
        || flags.get("format").is_some_and(|f| f == "json")
    {
        let list: Vec<Value> = found.iter().map(|f| f.json()).collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({"calls": list}))
                .map_err(|e| e.to_string())?
        );
        return Ok(0);
    }
    if found.is_empty() {
        println!(
            "no workflow started as a tool{} in the runs under {runs}",
            name.map(|n| format!(" named `{n}`")).unwrap_or_default()
        );
        return Ok(0);
    }
    let when = |ms: u64| {
        chrono::DateTime::from_timestamp_millis(ms as i64)
            .map(|t| t.format("%Y-%m-%d %H:%M").to_string())
            .unwrap_or_default()
    };
    println!(
        "{:<20} {:<16} {:<30} {:<14} {:<12} {:<20} result",
        "run", "when", "workflow", "task", "agent", "state"
    );
    for f in &found {
        let c = &f.call;
        println!(
            "{:<20} {:<16} {:<30} {:<14} {:<12} {:<20} {}",
            f.run,
            when(c.at),
            leash::offered::written(&c.workflow),
            c.task.rsplit('/').next().unwrap_or(&c.task),
            c.agent,
            c.state_said(),
            c.result_said()
        );
    }
    println!(
        "\n{} call(s). `leash status <journal>` shows one where it stands; in the journal, every line of a call carries `call.key`",
        found.len()
    );
    Ok(0)
}

/// `leash runs`: the runs of a folder, and of the tenants and members under it.
fn cmd_runs(dir: Option<&str>, flags: &HashMap<String, String>) -> Result<i32, String> {
    let dir = match (dir, flags.get("runs")) {
        // With `--tenant`, `--runs` is that tenant's folder already.
        (_, Some(d)) if flags.contains_key("tenant") => d.clone(),
        (Some(_), Some(_)) => return Err("`leash runs DIR` or `--runs DIR`: not both".into()),
        (Some(d), None) => d.to_string(),
        (None, Some(d)) => d.clone(),
        (None, None) => "runs".into(),
    };
    let at = std::path::PathBuf::from(&dir);
    if !at.is_dir() {
        return Err(format!(
            "{dir}: no such folder. Runs are kept in `runs/` beside the program, or where `--runs` or `--journal` said"
        ));
    }
    let state = flags.get("state").cloned();
    if let Some(s) = state
        .as_deref()
        .filter(|s| !leash::runs::STATES.contains(s))
    {
        return Err(format!("--state {s}: {}", leash::runs::STATES.join(", ")));
    }
    let last = match flags.get("last") {
        None => 50,
        Some(n) => n
            .parse::<usize>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or("--last takes a number of runs, 1 or more")?,
    };
    let wanted = leash::runs::Wanted {
        state,
        workflow: flags.get("workflow").cloned(),
        tag: flags.get("tag").cloned(),
        since: since_flag(flags)?.map(|ms| leash::inbox::now_ms().saturating_sub(ms)),
        last,
    };
    let (runs, more) = leash::runs::list(&at, &wanted);
    if flags.get("json").is_some_and(|j| j == "yes" || j == "true")
        || flags.get("format").is_some_and(|f| f == "json")
    {
        let all = serde_json::json!({"runs": runs, "more": more});
        println!(
            "{}",
            serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?
        );
        return Ok(0);
    }
    if runs.is_empty() {
        println!("no such run in {}", at.display());
        return Ok(0);
    }
    let text = |v: &Value| v.as_str().unwrap_or("").to_string();
    let mut rows: Vec<[String; 5]> = vec![[
        "run".into(),
        "began (UTC)".into(),
        "workflow".into(),
        "state".into(),
        "cost".into(),
    ]];
    for r in &runs {
        let began = r["started_at"]
            .as_i64()
            .and_then(chrono::DateTime::from_timestamp_millis)
            .map(|t| t.format("%Y-%m-%d %H:%M").to_string());
        let cost: Vec<String> = r["cost"]["money"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(c, v)| format!("{} {c}", v.as_str().unwrap_or("")))
            .collect();
        rows.push([
            text(&r["journal"]),
            began.unwrap_or_default(),
            match &r["of"] {
                Value::Null => text(&r["workflow"]),
                // As the commands take it: `account("ana")`.
                of => {
                    let of = Value::String(of.to_string());
                    format!("{}({})", text(&r["workflow"]), leash::expr::short(&of, 40))
                }
            },
            text(&r["state"]),
            if cost.is_empty() {
                "-".into()
            } else {
                cost.join(", ")
            },
        ]);
    }
    let wide = |i: usize| rows.iter().map(|r| r[i].chars().count()).max().unwrap_or(0);
    let wide = [wide(0), wide(1), wide(2), wide(3), wide(4)];
    for (i, row) in rows.iter().enumerate() {
        let cells: Vec<String> = row
            .iter()
            .zip(wide)
            .map(|(c, w)| format!("{c}{}", " ".repeat(w - c.chars().count())))
            .collect();
        let why = match i {
            0 => String::new(),
            i => text(&runs[i - 1]["why"]),
        };
        println!("{}", format!("{}  {why}", cells.join("  ")).trim_end());
    }
    let mut by_state: Vec<(String, usize)> = vec![];
    for r in &runs {
        let s = text(&r["state"]);
        match by_state.iter_mut().find(|(n, _)| *n == s) {
            Some((_, n)) => *n += 1,
            None => by_state.push((s, 1)),
        }
    }
    let states: Vec<String> = by_state.iter().map(|(s, n)| format!("{n} {s}")).collect();
    println!("\n{} run(s): {}", runs.len(), states.join(", "));
    if more > 0 {
        println!("{more} older not looked at: `--last {}`", last * 4);
    }
    Ok(0)
}

/// `leash adopt`: a workflow an agent wrote in a run, kept as a file of the
/// program for a person to read, mend and keep. Nothing is written over.
fn cmd_adopt(path: &str, journal: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let program = load(path)?;
    let events = events_of(journal)?;
    let made: Vec<&Value> = events
        .iter()
        .filter(|e| matches!(e["kind"].as_str(), Some("workflow.made" | "task.made")))
        .collect();
    let name_of = |e: &Value| e["data"]["workflow"].as_str().unwrap_or("").to_string();
    let chosen: Vec<&Value> = match flags.get("workflow") {
        Some(w) => made.iter().copied().filter(|e| name_of(e) == *w).collect(),
        None => made.clone(),
    };
    let ev = match chosen.as_slice() {
        [one] => *one,
        [] if made.is_empty() => {
            return Err(format!(
                "{journal}: no agent made a task or a workflow in this run"
            ))
        }
        [] => {
            return Err(format!(
                "--workflow {}: no workflow of that name was made in this run (made: {})",
                flags.get("workflow").map(String::as_str).unwrap_or(""),
                made.iter()
                    .map(|e| name_of(e))
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
        }
        several => {
            // The same source made more than once is one workflow.
            let first = several[0]["data"]["source"].clone();
            if several.iter().all(|e| e["data"]["source"] == first) {
                several[0]
            } else {
                return Err(format!(
                    "this run made {} workflows ({}): say which with --workflow NAME",
                    several.len(),
                    several
                        .iter()
                        .map(|e| name_of(e))
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
        }
    };
    let source = ev["data"]["source"]
        .as_str()
        .ok_or("the journal holds no source for it")?;
    let (name, text) = leash::made::adopted(
        source,
        flags.get("as").map(String::as_str),
        ev["data"]["agent"].as_str(),
    )?;
    let taken = program.file.workflows.iter().any(|w| {
        w.name == name
            || w.name == format!("workflows::{name}")
            || w.name == format!("workflows::{name}::{name}")
    });
    if taken {
        return Err(format!(
            "the program has a workflow named `{name}` already: give it another with --as NAME"
        ));
    }
    let dir = program.root.join("workflows");
    let file = dir.join(format!("{name}.leash"));
    if file.exists() {
        return Err(format!(
            "{} is there already: nothing is written over (--as NAME for another name)",
            file.display()
        ));
    }
    let who = ev["data"]["agent"].as_str().unwrap_or("?");
    let task = ev["data"]["task"].as_str().unwrap_or("?");
    let run = events
        .first()
        .and_then(|e| e["data"]["id"].as_str())
        .unwrap_or("")
        .to_string();
    let header = format!(
        "// Written by agent {who} in task {task}, run {run} ({}).\n// Read it before you keep it: from here on it is part of the program.\n",
        ev["addr"].as_str().unwrap_or("")
    );
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    std::fs::write(&file, format!("{header}{}\n", text.trim_end()))
        .map_err(|e| format!("{}: {e}", file.display()))?;
    println!(
        "wrote {}: workflow `{name}`, written by agent {who} in task {task}. `leash check {path}` reads it with the program",
        file.display()
    );
    Ok(0)
}

fn cmd_steps(path: &str, flags: &HashMap<String, String>) -> Result<i32, String> {
    let program = load(path)?;
    let num = |name: &str, default: f64| -> Result<f64, String> {
        match flags.get(name) {
            None => Ok(default),
            Some(v) => v
                .trim_end_matches('%')
                .parse::<f64>()
                .ok()
                .filter(|n| (0.0..=100.0).contains(n))
                .ok_or(format!("--{name} is a percentage, 0 to 100, not `{v}`")),
        }
    };
    let d = leash::steps::Thresholds::default();
    let thresholds = leash::steps::Thresholds {
        holds_first_try: num("holds-first-try", d.holds_first_try)?,
        holds_escalation: num("holds-escalation", d.holds_escalation)?,
        hand_over_escalation: num("hand-over-escalation", d.hand_over_escalation)?,
        hand_over_first_try: num("hand-over-first-try", d.hand_over_first_try)?,
        min_runs: match flags.get("min-runs") {
            None => d.min_runs,
            Some(v) => v
                .parse()
                .map_err(|_| format!("--min-runs is a number, not `{v}`"))?,
        },
    };
    let since_ms = match flags.get("since") {
        None => None,
        Some(v) => Some(
            leash::expr::duration_ms(v)
                .filter(|m| *m >= 0)
                .ok_or(format!(
                    "--since is a duration like `90m`, `12h` or `7d`, not `{v}`"
                ))? as u64,
        ),
    };
    let on = |name: &str| matches!(flags.get(name).map(String::as_str), Some("yes" | "true"));
    let o = leash::steps::Options {
        runs: flags
            .get("runs")
            .map(String::as_str)
            .unwrap_or("runs")
            .into(),
        since_ms,
        workflow: flags.get("workflow").cloned(),
        all_versions: on("all-versions"),
        thresholds,
    };
    let r = leash::steps::report(&program, &o);
    if on("json") || flags.get("format").is_some_and(|f| f == "json") {
        println!(
            "{}",
            serde_json::to_string_pretty(&r).map_err(|e| e.to_string())?
        );
    } else {
        print!("{}", leash::steps::text(&r));
    }
    Ok(0)
}

/// The events of a journal, and a word about the lines of it that are none:
/// a damaged file is not shown as a sound one.
fn events_of(journal: &str) -> Result<Vec<serde_json::Value>, String> {
    let events = leash::trace::read(journal)?;
    tell_unread(journal);
    Ok(events)
}

fn tell_unread(journal: &str) {
    let n = leash::trace::unread(journal);
    if n > 0 {
        eprintln!("leash: {n} line(s) of {journal} cannot be read, and are left out: what a crash cut short, or a damaged file (`leash audit PROGRAM {journal} --verify` tells which)");
    }
}

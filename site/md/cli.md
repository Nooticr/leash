## CLI reference

Every command of `leash help`. A program is a `.leash` file, or a directory holding a `main.leash`.

### Check, test and play

- `leash check <program>`: What the compiler refuses.
- `leash analyze <program> [--json yes] [--deny warnings]`: Every error at once, and what is legal but probably not meant: each with a code and a place.
- `leash test <program> [--holes fail|off|ask]`: Plays the program's `test` blocks, then says which wrong results its checks would let through.
- `leash eval <program> [--eval NAME] [--times N] [--parallel N] [--model MODEL] [--against A,B,C] [--out REPORT.json]`: Plays the `eval` blocks on the real models. Exits 1 when a score is under its `at least`.
- `leash plan <program> [--workflow NAME]`: The plan, its addresses and its fingerprint.
- `leash explain <program> [--test NAME] [--task NAME] [--unsaid yes]`: What the program leaves to the engine, then what each agent is sent, word for word.
- `leash new <dir> [--agent anthropic|local]`: A program to start from.
- `leash run [program] [workflow] [name=value …]`: Plays a workflow. `--as ROLE`, `--input JSON`, `--context JSON`, `--journal RUN.jsonl`, `--quiet yes`, `--stream yes|thinking`, `--view tree|lines`, `--unchecked fail`, `--background yes`. With no program, the one in this directory; with no workflow, `main`.
- `leash fmt <file-or-dir> [--check yes]`: One layout for every program.
- `leash lsp`: A language server on stdin and stdout, for an editor.

### Runs

- `leash answer <RUN.jsonl> <ask-id> <approve|reject|retry|provide|abort> --as ROLE [--value JSON]`: A person's answer to a waiting question.
- `leash cancel <program> <RUN.jsonl> --as ROLE [--reason TEXT] [--spawned yes]`: Stops a run. Each workflow under way plays its `on cancel`.
- `leash status <RUN.jsonl> [program] [--watch yes] [--view tree|lines]`: Where a run stands. `--watch` keeps it up to date until the run ends.
- `leash audit <program> <RUN.jsonl>`: Was the whole plan played?
- `leash history <RUN.jsonl>`: The points of a run one can go back to.
- `leash trace <RUN.jsonl> [--to URL] [--out FILE] [--service NAME]`: The run as OpenTelemetry spans (OTLP/JSON). `leash run --trace URL` sends it when the run ends.
- `leash fork <program> <RUN.jsonl> --to NEW.jsonl (--at EVENT | --set STEP=JSON) [--as ROLE]`: A new run: this one as it stood after an event, or with a step's result changed.
- `leash migrate <program> <RUN.jsonl> [--as ROLE] [--dry-run yes]`: Carries a waiting run over to the program as it is now.
- `leash versions <program> [--runs DIR]`: The versions of the program that runs are on, and how many.
- `leash versions prune <program> [--runs DIR] [--dry-run yes] [--ended yes]`: Removes the versions no run needs.
- `leash prune <program> [--runs DIR] [--dry-run yes]`: Carries out `keep journals` and `redact` on finished runs.

### Serving, schedules and teams

- `leash serve <program> [--port 7700] [--host 127.0.0.1] [--runs DIR] [--stream yes] [--open yes]`: The HTTP server. It also fires schedules.
- `leash schedule <program>`: When each scheduled workflow begins next.
- `leash team <program> [--runs DIR]`: The team's goal, figures, targets and runs.
- `leash emit <program> <signal> --as ROLE [--value JSON] [--id ID] [--runs DIR]`: Says from outside that something happened. It begins what listens and wakes the runs waiting for it. `--id` makes a retried delivery one signal.
- `leash tick <program> [--runs DIR]`: Begins the runs of signals gathered over their window. `leash serve` does it by itself.
- `leash notes <program> [workflow]`: The notes of every workflow, or one. `set NAME JSON` and `clear [NAME]` edit them.
- `leash carried <program> [queue]`: The queues and what is in each state. `release`, `ready`, `drop` and `close` act on an item.
- `leash docker <program> [--name NAME] [--port 7700] [--force yes]`: Writes a Dockerfile, a .dockerignore and a compose.yaml beside the program.

### Keys, models and tools

- `leash doctor <program>`: The keys and addresses this machine must hold, and the model servers it needs.
- `leash models`: The models a program can name: `hub::text::qwen_0_5b`, …
- `leash models lock <program>`: Writes `models.lock`: each model of the hub as it is today (file, commit, sha256).
- `leash models check <program>`: Has a locked model changed on the hub?
- `leash prepare <program> [--rebuild yes]`: Fetches the models and builds their servers now, not at the first run.
- `leash tools lock <program>`: Writes `tools.lock`: each MCP tool as its server describes it today.
- `leash tools check <program>`: Has a locked tool changed on its server?

> **Exit codes.** `0` done, `2` waiting for a human, `3` cancelled, `1` failed or refused. `leash run --unchecked fail` ends in `4` when the run took a text no check read. Keys and addresses come from the environment, from a `.env` beside the program, or from `--env-file FILE`, which wins over both.

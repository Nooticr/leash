<p align="center"><img src="assets/logo-256.png" alt="Leash" width="128"></p>

<h1 align="center">Leash</h1>

<p align="center"><b>A programming language for agent workflows.</b><br>
The engine holds the order of the work and decides when a task is done. The agent never does.</p>

<p align="center">
<a href="https://nooticr.github.io/leash/docs/">Documentation</a> ·
<a href="SPEC.md">Specification</a> ·
<a href="examples/">Examples</a> ·
<a href="https://nooticr.github.io/leash">Website</a>
</p>

---

An agent that is given a list of steps will skip one, stop early, or say "done"
when it is not. A longer prompt does not fix that: the model is still the one
holding the list.

In Leash the list is the program. The compiler turns it into a fixed plan, the
engine walks that plan one step at a time, and a task is finished only when the
checks written beside it pass. The agent does the work inside a step; it cannot
choose the next step, drop one, or declare itself done.

## Install

Linux and macOS:

```bash
curl --proto '=https' --tlsv1.2 -sSf https://nooticr.github.io/leash/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://nooticr.github.io/leash/install.ps1 | iex
```

The script downloads the binary of your system from the
[latest release](https://github.com/nooticr/leash/releases/latest), checks its
SHA-256, puts it in `~/.leash/bin` and adds that folder to your `PATH`
(`--no-modify-path` to skip). From source: `cargo install --path .`. See
[Install](https://nooticr.github.io/leash/book/ch01-01-installation.html) for the options.

```bash
leash --version
leash new hello && cd hello     # a program to start from
leash new --list                # or start from one of the examples: leash new desk --from triage
leash test                      # plays its test: no model, no key, no network
leash run name=Ana              # plays its workflow `main`
```

## An example

```
agent writer { provider: local  model: hub::text::qwen_3b }
use roles { owner }

task welcome(name: Text, company: Text) -> note: Text {
  goal: "Write one friendly sentence to {name}, who just joined {company}, welcoming them"
  ensure note.contains(name)         else "the note names the person"
  ensure note.contains(company)      else "it names the company"
  ensure note.words <= 30            else "at most thirty words"
}

main(name: Text = "Ana", company: Text = "Atelier Nord") {
  agent: writer
  on fail { retry 2  notify owner "The note did not get there"  abort }
  run welcome(name, company) -> note
  return note
}
```

Save it as `main.leash` in a directory and run `leash run name=Ana`. The engine
fetches the model once and starts it on this machine, asks it for the note, and
checks the note against the three `ensure`s. If the note runs to 60 words, the
engine refuses it, tells the model what it measured, and the model tries again.
After two more refusals the owner is told. Nothing ends in silence.

`leash check` shows what the compiler refuses, `leash plan` the fixed plan, and
`leash test` plays the program's tests with scripted answers in place of the model.
A [first workflow](https://nooticr.github.io/leash/book/ch02-00-support-desk.html) walks
through all of it with real output.

## Key ideas

- **The order is fixed before anything runs.** A program compiles to a plan in
  which every step has an address; a run refuses to continue on a program whose
  plan changed.
- **A task is done when its checks pass.** A result must have the declared type
  and satisfy every `ensure`. The engine checks, never the agent.
- **Nothing is skipped without a person knowing.** A failure retries, then notifies
  or asks a declared role. The compiler refuses an `on fail` that tells nobody.
- **A run survives a crash.** Every event goes to an append-only journal, and a
  resumed run skips what the journal already holds.
- **A finished run can be proved.** `leash audit` reads a journal against the plan
  and says whether every step was played, in order.
- **Runs that would meet take turns.** `lock account(id: Text)` and `hold account(id)
  { ... }`: one run at a time for each account, whichever process plays it; many
  readers and one writer, or at most two at once, by a word more. `uuid()` names what a
  run makes, and gives the same name when the run is played again.
- **People and access are in the program.** Who starts a run, who watches it and
  who decides is written next to the steps.
- **Tests and evals are in the language.** `leash test` plays the whole loop with no
  model and says which wrong results the checks would let through; `leash eval`
  says how often real models get it right, and what that costs.
- **Models are named, not wired.** Hosted models (Anthropic, OpenAI-compatible
  servers), models on your machine fetched and served by the engine
  (`hub::text::qwen_3b`), and models on AWS Inferentia.
- **Tools come from MCP servers or HTTP APIs**, with contracts, a lock, and a rule
  that text from outside cannot reach a tool that acts.
- **One binary.** `leash serve` runs a program as an HTTP server (REST and a
  socket), with a page to follow its runs and answer their questions if you ask
  for it (`--view yes`); `leash docker` writes the image.

What Leash does not promise: that the model is clever. A model that cannot meet a
check fails the task, loudly, and a person is told. The guarantee is that this is
never mistaken for success. [What it does not do yet](https://nooticr.github.io/leash/docs/status.html)
is listed in the documentation.

## Read more

| | |
|---|---|
| [Documentation](https://nooticr.github.io/leash/docs/) | install, a first workflow, the language guide, agents and models, tools, people, teams, tests and evals, running and deploying, CLI reference |
| [`SPEC.md`](SPEC.md) | the language reference |
| [`examples/`](examples/) | programs from a hello (`examples/hello`) and a first agent (`examples/start`) to a team (`examples/company`), an organization of programs in one workspace (`examples/org`) and agents that buy (`examples/shop-checkout`, `examples/cross-border`) |
| [`compare/`](compare/README.md) | published agent workflows in Python, LangGraph and Leash, played for real and marked the same way |
| [`stress/`](stress/README.md) | the test bench for real models, with fault injection, and its results |
| [`python/`](python/README.md) | `leashlang`, to run Leash workflows from a Python application: start a run, read its result, answer its questions |
| [`editors/vscode`](editors/vscode/) | the VS Code extension (`nooticr.leashlang` on the Marketplace and Open VSX): colours, snippets, and the analyzer (`leash lsp`) as you type |

`cargo test` plays the examples' tests and the language's edge cases.

## Licence

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option. Unless you say otherwise, any contribution you submit for
inclusion in Leash is licensed as above, with no additional terms or conditions.

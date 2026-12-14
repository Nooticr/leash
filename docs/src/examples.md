# Examples

The programs in [`examples/`](https://github.com/nooticr/leash/tree/main/examples). Each is a directory with a
`main.leash`; `cargo test` keeps all of them compiling, and `leash test examples/<name>`
plays the tests each one carries, with no model and no network.

| Path | What is there |
|---|---|
| [`examples/start`](https://github.com/nooticr/leash/tree/main/examples/start/) | a first agent: a model from Hugging Face, run on this machine |
| [`examples/hello`](https://github.com/nooticr/leash/tree/main/examples/hello/) | computing and printing, no agent |
| [`examples/welcome`](https://github.com/nooticr/leash/tree/main/examples/welcome/) | the same note with a hosted model and a person's yes |
| [`examples/chain`](https://github.com/nooticr/leash/tree/main/examples/chain/) | three calls in a row, in three lines: the short way to ask an agent |
| [`examples/report`](https://github.com/nooticr/leash/tree/main/examples/report/) | large texts: a document read in pieces, a prompt kept in a file, a report held to its plan |
| [`examples/brief`](https://github.com/nooticr/leash/tree/main/examples/brief/) | a brief from a page of notes: facts read, a plan, sections written side by side, a lead and a title. Eight model calls, the program played and killed for real in `compare/` |
| [`examples/tour`](https://github.com/nooticr/leash/tree/main/examples/tour/) | every construct on this page, in one program |
| [`examples/verified`](https://github.com/nooticr/leash/tree/main/examples/verified/) | tools under contract, with their lock |
| [`examples/inbox`](https://github.com/nooticr/leash/tree/main/examples/inbox/) | a mailbox whose mail cannot reach a tool that acts: untrusted text, `acts`, `require`, `limit total` |
| [`examples/refund-rules`](https://github.com/nooticr/leash/tree/main/examples/refund-rules/) | refunds an agent may give alone, with word, after a yes, or never: rules the owner moves while the program runs, within the bounds in the code |
| [`examples/house-rules`](https://github.com/nooticr/leash/tree/main/examples/house-rules/) | a care desk whose agent holds every reply to rules written once: German only, no promised date, an AI disclosure, moderation, a token limit |
| [`examples/agent-policies`](https://github.com/nooticr/leash/tree/main/examples/agent-policies/) | what each agent may do and how much, over time: `policy for` an agent, limits per hour and per customer, a refund that needs two people and not the one who began the run, and business hours |
| [`examples/data-policy`](https://github.com/nooticr/leash/tree/main/examples/data-policy/) | what a model is sent and where the engine may go: `mask` (the model reads `[email#1]`), `deny ... to model/tool`, `egress allow` and `egress deny private`, `spotlight`, a `quarantined` reader, and the compiler refusing a task that can leak |
| [`examples/small`](https://github.com/nooticr/leash/tree/main/examples/small/) | a workflow written for the smallest models |
| [`examples/triage`](https://github.com/nooticr/leash/tree/main/examples/triage/) | `enum`, `fn`, `match` and `?`: a desk that sorts what comes in |
| [`examples/outline`](https://github.com/nooticr/leash/tree/main/examples/outline/) | a type that holds itself, `Page<T>`, a tuple, methods and a trait: an outline measured by the program |
| [`examples/agents`](https://github.com/nooticr/leash/tree/main/examples/agents/) | several agents in one workflow, each with its inputs and its own `on fail` |
| [`examples/skills`](https://github.com/nooticr/leash/tree/main/examples/skills/) | an agent with skills: two folders in the format of Agent Skills, listed by name and description and loaded by the agent only when it needs them |
| [`examples/memory`](https://github.com/nooticr/leash/tree/main/examples/memory/) | what a desk remembers of each customer, knows of its policies and has been told in a ticket: `memory`, `knowledge` and `session`, read before the model is asked and written after the checks pass |
| [`examples/tenants`](https://github.com/nooticr/leash/tree/main/examples/tenants/) | one program serving many client businesses: a typed `tenant` profile read from `tenants/<id>.json`, a `quota`, per-tenant runs, notes and board in `runs/tenants/<id>/`, and tests for two tenants |
| [`examples/learning`](https://github.com/nooticr/leash/tree/main/examples/learning/) | an employee that improves from what its customers and owner say, with no change to the model and none to the program behind the owner's back: `lessons` (what was refused, shown on the next run), a `rubric` judged criterion by criterion, `leash learn` (proposed rules, applied only when approved) and `leash judges` (a judge against the owner) |
| [`examples/variants`](https://github.com/nooticr/leash/tree/main/examples/variants/) | the same work on several models: agents that start from one another, and one eval made into three |
| [`examples/machine`](https://github.com/nooticr/leash/tree/main/examples/machine/) | files, programs and a model from the hub |
| [`examples/studio`](https://github.com/nooticr/leash/tree/main/examples/studio/) | a voice memo heard, answered, read aloud and given a picture: four small models, each of a kind |
| [`examples/sdr`](https://github.com/nooticr/leash/tree/main/examples/sdr/) | an agent exposed to the outside at `/sdr`, over REST and a socket |
| [`examples/handoff`](https://github.com/nooticr/leash/tree/main/examples/handoff/) | a task handed to a remote agent, with a local one behind it |
| [`examples/project`](https://github.com/nooticr/leash/tree/main/examples/project/) | a program over folders: workflows, tasks and tools as modules |
| [`examples/modules`](https://github.com/nooticr/leash/tree/main/examples/modules/) | one task or one workflow per file, put together with `run`: a classifier, a branch, a refund desk with a person in the loop |
| [`examples/outreach`](https://github.com/nooticr/leash/tree/main/examples/outreach/) | a complete program in several files |
| [`examples/company`](https://github.com/nooticr/leash/tree/main/examples/company/) | a team: signals, shared figures, a goal |
| [`examples/org`](https://github.com/nooticr/leash/tree/main/examples/org/) | an organization: a workspace of four members (care, finance, shipping and a shared `types`) that talk by signals, with a checked contract and `leash org` |

## Beyond the examples

| Path | What is there |
|---|---|
| [`stress/`](https://github.com/nooticr/leash/blob/main/stress/README.md) | the test bench for real models, and its results |
| [`compare/`](https://github.com/nooticr/leash/blob/main/compare/README.md) | five published agent workflows in four versions (the published Python, Leash's short forms, Python with checks, Leash with checks), each played for real on two models and marked the same way: what was right, what it cost, and what readers new to the language could and could not read in it |
| [`compare/complex/`](https://github.com/nooticr/leash/blob/main/compare/complex/README.md) | one workflow of real size (eight quotes, a policy, a review loop, a manager asked twice) in Leash, Python and LangGraph, played sixty times and killed thirty: what each got right, what it cost, how much code the requirements took, and what went wrong while writing it |
| [`compare/race/`](https://github.com/nooticr/leash/blob/main/compare/race/README.md) | the same workflow written by three agents from one spec, each alone, in Leash, Python and LangGraph: who handed in first, how each program did when played forty times by a harness it never saw, and what each agent found while writing; then the Leash program tuned with `run_python` and `worked_out`, right in 20 runs of 20 with thinking on and with it off |
| [`editors/vscode`](https://github.com/nooticr/leash/tree/main/editors/vscode/) | syntax colouring and the file icon |

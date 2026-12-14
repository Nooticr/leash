# In the repository

The source is at [https://github.com/nooticr/leash](https://github.com/nooticr/leash). The engine is a Rust crate; the language is specified in
[SPEC.md](https://github.com/nooticr/leash/blob/main/SPEC.md).

| Path | What is there |
|---|---|
| `src/parser.rs`, `src/check.rs`, `src/types.rs` | from text to a checked program |
| `src/plan.rs`, `src/runtime.rs`, `src/journal.rs`, `src/audit.rs` | the plan, the engine, the journal, the proof |
| `src/live.rs` | real models, MCP servers, HTTP APIs |
| `src/catalogue.rs`, `src/hub.rs`, `src/serve_local.rs` | the models a program can name, fetching one, serving it on this machine |
| `src/server_build.rs`, `src/tools.rs` | building a model's server the machine does not have, once; the build tools the engine fetches for itself |
| `src/media.rs` | models that hear, speak and draw: the three requests, and the files they make |
| `Dockerfile`, `src/container.rs` | the engine's image, and what `leash docker` writes for a program |
| `src/serve.rs`, `src/schedule.rs`, `src/board.rs` | the server, schedules, the team's figures |
| `src/endpoint.rs` | what an exposed workflow answers: the card, OpenAPI, the socket's frames |
| `src/flow.rs` | where each agent value goes, and whether its failure would be heard |
| `src/taint.rs` | where text from outside goes, and the tools that act it must not reach |
| `src/analyze.rs`, `src/lsp.rs` | the analyzer, and the language server that speaks for it |
| `src/names.rs` | where a name is written, and the changes that give it another (find references, rename) |
| `src/offers.rs` | what could be written at a place (completion) |
| `src/testing.rs` | the tests written in Leash |

```bash
cargo test      # the examples' tests and the language's edge cases
```

The code is licensed under either of Apache-2.0 or MIT, at your option
(`LICENSE-APACHE`, `LICENSE-MIT`).

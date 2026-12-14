## Install

Get the `leash` command on your PATH. The one-line installer is planned. Today you build from the repository.

### The installer (planned)

This is the install line the project plans to publish. It does not work yet: the address is not live.

_planned · not published yet_

```sh
curl --proto '=https' --tlsv1.2 -sSf https://nooticr.github.io/leash/install.sh | sh
```

### From the repository, today

Leash is written in Rust and builds with `cargo`. From a checkout of the repository:

```sh
cargo install --path .          # puts `leash` on your PATH
leash help                      # every command
```

### What the first run fetches

A workflow that asks nothing of an agent needs no agent, no key and no network. A workflow that uses a model on this machine needs two things, and the engine fetches both the first time and keeps them:

- the model, from Hugging Face, at a pinned commit and checked against a SHA-256;
- the model's server, [llama.cpp](https://github.com/ggml-org/llama.cpp)'s `llama-server`. A `llama-server` already on the machine is used as it is. Otherwise the engine builds one, and fetches its own CMake and compiler if the machine has none.

```sh
leash prepare examples/start    # do that waiting ahead of the first run
leash doctor  examples/start    # the keys and servers this program needs, and which are missing
```

### Keys

Keys live in a `.env` file beside the program, never in the program. A line is `NAME=value`. `--env-file FILE` wins over both the environment and `.env`. `leash doctor ` lists the keys a program names and says which are missing.

_examples/welcome/.env_

```text
ANTHROPIC_API_KEY=…
```

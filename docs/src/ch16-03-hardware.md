# Models on your own hardware

An agent's model does not have to be a provider's API. It can be a file on
the machine that runs the program, a server on a graphics card in your own
network, or a chip in your cloud account. You reach for that when the data
may not leave your network, when a small model is good enough and costs
nothing a call, or when the machine has no way out at all.

For the program, the difference is one or two lines of an agent. Everything
else, the checks, the retries, the escalation to a bigger model, the tests
and the evals, is the same. This section covers the three ways a model runs
on your own hardware, and the command that says what a machine has and
lacks.

## A model file on this machine: `provider: local`

*Listing 16-2: the sorter on a model of this machine, or on a vLLM server (desk/main.leash)*

```leash
use roles { owner, support }

agent here {
  provider:   local
  model:      "models/qwen3-1.7b-q8_0.gguf"
  serve:      "llama-server -m {model} --port {port} --ctx-size 8192 --threads 4"
  thinking:   off
  max_tokens: 800
}

agent gpu {
  provider:   openai
  url:        VLLM_URL
  model:      "Qwen/Qwen3-8B"
  thinking:   off
  max_tokens: 1024
}

type Kind = "refund" | "question" | "other"

workflow main(message: Text, brain: Agent = here) -> Kind {
  agent: brain
  access { run: [support, owner] }
  on fail { retry 1  notify owner "No kind for: {message}"  abort }
  kind: Kind = task sort {
    goal:      "What does this customer want? {message}"
    unchecked: ok
  }
  return kind
}
```

`agent here` is `provider: local`. For such an agent, the engine:

1. **finds the model**: `model:` is a GGUF file (a path from the program's
   folder, as here), or a model of the hub by name (below);
2. **starts its server** on a free port of this machine, with the command in
   `serve:`, or with llama.cpp's `llama-server` by default, and waits until
   it answers;
3. **talks to it** over the OpenAI protocol, one JSON object a turn, the
   reply held to the task's shape by the server where it can;
4. **stops it**, with all it started, when the run is over or interrupted.

The engine carries no model runtime of its own: inference is the server's.

- **`serve:`** is any command that serves an OpenAI-shaped API, written
  with `{model}` and `{port}`. The default for a text model is `llama-server
  -m {model} --port {port} --ctx-size 8192`; give your own to change the
  context length or the threads.
- **`thinking: off`** keeps models that can think (Qwen3, Gemma 4) from
  doing so. On a processor, thinking costs time (Qwen3 1.7B, one sorting
  turn: 44 seconds with it, 10 without), so a small local model is usually
  best with it off.
- **`max_tokens`** bounds each answer.

### Models by name

A model of the hub can be named instead of downloaded by hand. The engine
carries a small catalogue of open models that run on a laptop, each checked
against its repository on Hugging Face:

```bash
leash models
```

```text
hub::text  a model that answers in words; served by `llama-server` (llama.cpp)
  qwen_0_5b     491 MB  Qwen2.5, 0.5B: the smallest that follows an instruction; one choice a task
                        Qwen/Qwen2.5-0.5B-Instruct-GGUF
  qwen_1_5b     1.1 GB  Qwen2.5, 1.5B: short structured results on a laptop
                        Qwen/Qwen2.5-1.5B-Instruct-GGUF
  qwen_3b       2.1 GB  Qwen2.5, 3B: tools and longer results
                        Qwen/Qwen2.5-3B-Instruct-GGUF
  qwen3_0_6b    639 MB  Qwen3, 0.6B: small, and can think before it answers
                        Qwen/Qwen3-0.6B-GGUF
  qwen3_1_7b    1.8 GB  Qwen3, 1.7B
                        Qwen/Qwen3-1.7B-GGUF
  qwen3_4b      2.5 GB  Qwen3, 4B: the most able of this list on a machine without a graphics card
                        Qwen/Qwen3-4B-GGUF
  ...
```

(The list goes on with SmolLM2, Gemma 3 and 4, Llama 3.2 and Phi; then the
models that hear, speak and draw.) A name from it is written as a path:

```leash,fragment
agent here { provider: local  model: hub::text::qwen3_1_7b  thinking: off }
```

Any other model of the hub is written out by its repository and a part of
its file's name:

```leash,fragment
agent gemma4 { provider: local  model: hub::text("unsloth/gemma-4-E4B-it-GGUF", "Q8_0") }
```

The compiler refuses a catalogue name it does not have, and lists those it
has:

```leash,fails
agent here { provider: local  model: hub::text::qwen9  thinking: off }

workflow main(m: Text) -> Text {
  agent: here
  return m
}
```

```text
main.leash:1:38: the catalogue has no `hub::text::qwen9`. `hub::text` has: qwen_0_5b, qwen_1_5b, qwen_3b, qwen3_0_6b, qwen3_1_7b, qwen3_4b, smollm_360m, smollm_1_7b, gemma_1b, gemma_4b, gemma4_e2b, gemma4_e4b, gemma4_12b, llama_1b, llama_3b, phi_mini, phi4_mini, phi4. Any other model of the hub is written out: `hub::text("owner/name", "file")`
```

A model is fetched once into `~/.cache/leash/models` (or
`LEASH_MODELS`), kept only when its size is the one the hub announced;
`HF_TOKEN` is sent for gated models, `LEASH_HUB_URL` names a mirror.
`leash models lock <program>` pins each model's file and checksum in
`models.lock`, and `leash models check` says when one changed on the hub.
`leash clean` frees the disk (`--keep <program>` keeps that program's
models).

### Nothing to install first

A server the machine has is used as it is. One it lacks is **built by the
engine** the first time a model of its kind runs: the sources of
`llama-server` are fetched from llama.cpp at a commit written in the engine,
and built with CMake, for this processor (and for a graphics card where
Metal, CUDA or Vulkan is there to build for). It is kept under
`~/.cache/leash/servers` and paid once per machine: on four processors,
about four minutes for `llama-server`. A machine with no compiler is given
the engine's own (CMake, Ninja, and Zig's clang), fetched once at fixed
versions and checksums.

`leash prepare <program>` does the building and fetching now, so that the
first run does not wait, and so that a machine can go offline afterwards.
In a container, `leash docker` adds what the build needs to the image and
keeps the built servers and models on a volume.

| Variable | What it changes |
|---|---|
| `LEASH_MODELS` | where models are kept |
| `LEASH_SERVERS` | where built servers and the engine's tools are kept |
| `LEASH_BUILD` | `off`: never build, a missing server is an error; `latest`: today's sources |
| `LEASH_GPU` | `off`, or `cuda`, `vulkan`, `metal` to ask for one |
| `LEASH_TOOLS` | `machine`: build only with the machine's tools; `own`: with the engine's |
| `LEASH_GIT=off` | sources as archives, where no git gets through |
| `LEASH_SOURCES_URL`, `LEASH_TOOLS_URL` | mirrors of the sources and of the tools |

## A server you run: vLLM and other OpenAI-compatible servers

A model too large for the machine that runs the program, or one that many
programs share, is served by a server of its own: vLLM on a graphics card,
Ollama, LM Studio, llama.cpp started by hand. They speak OpenAI's protocol,
and an agent reaches them with `provider: openai` and the server's address.
That is `agent gpu` of Listing 16-2:

- **`url: VLLM_URL`** names a variable, not an address: the address is the
  machine's, given in the environment or a `.env`, and different in
  development, in a container and in a cluster. A literal address also
  works (`url: "http://127.0.0.1:8000/v1"`).
- **`model:`** is the name the server serves the model under. vLLM answers
  404 for any other.
- **`tool_calls: json`** is for a server or a model with no tool calls of
  its own: the engine describes the tools in the prompt and reads one JSON
  object a turn. vLLM with a tool parser does not need it.
- `key:` names the variable of a key, for a server that asks for one.

The engine sends each request with the shape of the one object the model
may write; a server that decodes under a schema then cannot write anything
else. Servers take this in different ways, and the engine asks the
strictest first, steps down when the request is refused, and remembers what
worked for that server and model. Where a server leaves the model's
thinking in its answer (vLLM with no reasoning parser), the engine reads the
object after it.

## AWS Inferentia

llama.cpp does not use an Inferentia chip: on an `inf2` instance, a
`provider: local` model runs on the processor. The chip is reached through
AWS's Neuron SDK and a server built on it, vLLM for Neuron (or
optimum-neuron's), which speaks the OpenAI protocol. That server loads a
compiled model onto the chip, which takes minutes, so it is started once and
kept running, apart from the program, and the agent names its address:

```leash,fragment
agent small {
  provider:   openai
  url:        "http://127.0.0.1:8000/v1"
  model:      "Qwen/Qwen3-4B"          // the name the server serves it under
  tool_calls: json
  thinking:   off
  max_tokens: 1024
}
```

- **Which models.** AWS keeps models compiled for Neuron ahead of time
  (`aws-neuron/optimum-neuron-cache` on the hub; `num_cores: 2` is an
  `inf2.xlarge`): Qwen3 from 0.6B to 8B, Qwen2.5, Llama 3, Granite 3.1,
  SmolLM3, Phi-3 mini. Gemma is not among them; community builds of Gemma 4
  E2B and E4B exist and are unproven.
- **A fixed length.** A model compiled for Neuron has a fixed length (often
  2048 or 4096 tokens, the prompt and the answer together), and a longer
  request is refused with an error. Give `max_tokens`, keep `max_turns`
  low, and give a task little to read. Some servers answer only 256 tokens
  when `max_tokens` is not given; a result cut short says so and is not
  read.
- **What the engine does not need.** A server that ignores
  `response_format` is asked in words, as one that refuses it is.
  `chat_template_kwargs` (how `thinking: off` is said) is honoured by vLLM
  and harmlessly ignored by others.
- **Readiness.** The server is ready when `GET /v1/models` answers; a
  request made while it is loading is tried again a few times, then fails
  the attempt.

`leash doctor` says when a machine has a Neuron device (`/dev/neuron0`)
that its `provider: local` servers do not use.

## What a machine has: `leash doctor`

`leash doctor <program>` reads the program and the machine, and says, for
each agent, what is there and what is missing: its key, its address, and
for a local model whether its server is on the machine, built by the engine
(and for what), or yet to be built. On Listing 16-2:

```bash
leash doctor .
```

```text
agent gpu                OPENAI_API_KEY             not set (a local model may not need it)
agent gpu (its address)  VLLM_URL                   MISSING
agent here               local models/qwen3-1.7b-q8_0.gguf, answers in words; served by `llama-server`: not on this machine: the engine builds it at the first run (minutes, once)
agent gpu                openai Qwen/Qwen3-8B at $VLLM_URL
```

It exits with 1, since `VLLM_URL` is missing. With a model named from the
catalogue and an address written out, as on an `inf2` machine:

```text
agent inf2               OPENAI_API_KEY             not set (a local model may not need it)
agent here               local Qwen/Qwen3-1.7B-GGUF (Q8_0), answers in words; served by `llama-server`: not on this machine: the engine builds it at the first run (minutes, once)
agent inf2               openai Qwen/Qwen3-4B at http://127.0.0.1:8000/v1
host 127.0.0.1                          agent inf2
```

The last line lists the hosts the program reaches. With `--transport URL`,
`leash doctor` also says how a NATS connection will go
([NATS and several machines](ch16-02-nats.md#credentials)).

## In a deployment

`leash deploy` can run the model server next to the members, or point them
at one that exists. A `[model.NAME]` table of `deploy.toml` becomes the
variable `NAME_URL` that the agents name (or the variable given in `var`);
its other fields, `port` (8080), `path` (`/v1`), `storage`, `cache_path`
(`/models`), `env` and `limits`, are listed with every field in
[Containers and `deploy.toml`](ch16-01-deploy.md#modelname). For the `gpu` agent with `url:
LLM_URL`:

*Listing 16-3: a vLLM server in the deployment (desk/deploy.toml)*

```toml
name  = "desk"
image = "registry.example.com/desk:2.1.0"

[secrets]
keys = ["LEASH_TOKEN", "HF_TOKEN"]

[model.llm]
image   = "vllm/vllm-openai:v0.9.2"
args    = ["--model", "Qwen/Qwen3-8B", "--max-model-len", "8192"]
port    = 8000
storage = "40Gi"
env     = ["HF_TOKEN"]
limits  = { "nvidia.com/gpu" = "1" }
```

```bash
leash deploy . --target kubernetes --check yes
```

```text
compiled 1 member(s); 0 test(s), 0 failed
no --runs-snapshot: the migration of waiting runs is not held to the new version
warning: member `desk` can use OPENAI_API_KEY (agent gpu) and is not given it
./deploy/kubernetes versus what is there:
  + new file Dockerfile (26 lines)
  + new file Dockerfile.dockerignore (14 lines)
  + new file examples/secrets.example.yaml (11 lines)
  + new file kustomization.yaml (6 lines)
  + new file member-desk.yaml (125 lines)
  + new file model-llm.yaml (111 lines)
ok: 6 would be written to ./deploy/kubernetes
```

`model-llm.yaml` runs the image with its arguments, the GPU limit, a volume
for the downloaded weights and startup and readiness probes, and the member
is given the server's address inside the cluster:

```yaml
- name: LLM_URL
  value: "http://desk-llm:8000/v1"
```

For an existing server (vLLM on an Inferentia instance, a shared GPU box),
write `url = "https://vllm.internal.example/v1"` in place of `image`, and
the members are given that address. An address of this machine
(`127.0.0.1`, `localhost`) is refused, since inside a container it is the
container itself; a model reached over plain HTTP outside
the cluster's network is a warning. `provider: local` models need no table:
each member's container builds and fetches them at its first run and keeps
them on its `models` volume (`models_storage` in `[member.NAME]`).

## How fast, and how good

A model on a processor is slower than an API, and a small model gets more
wrong. Measure both before you choose, on your own cases, with an eval
([Evals](ch14-02-evals.md)): `against` plays the same cases on each model,
one loaded at a time, and reports the scores, the time a run and the tokens
a second. The repository's `compare/care` did that for a customer care desk
on four processors at Q8_0: Gemma 4 E4B held every bar at 65 to 85 seconds
a run, Qwen3.5 2B took 34 seconds and missed some. An agent with `on fail {
retry 2  escalate to care ... }` keeps the small model for what it holds and
hands the rest to a bigger one, with everything refused so far
([Variants, fallbacks and agent values](ch05-03-variants.md)).

## Summary

A program goes to production as an image that cannot be built from a
broken program, with its runs on a volume and its keys given by name. `leash
deploy` writes the whole deployment, for Compose or Kubernetes, from one
`deploy.toml` checked against the programs, and refuses what would play a
run twice or send a secret in clear. Members of a workspace run on machines
of their own, talking through NATS JetStream, each signal taken once in
effect, over TLS with NKey or JWT credentials named by file. And the models
can be yours too: a GGUF file served by llama.cpp, an OpenAI-compatible
server such as vLLM, or an Inferentia chip behind vLLM for Neuron, with
`leash doctor` to say what a machine still lacks. The
[appendices](appendix-01-reference.md) list every construct and command in
full.

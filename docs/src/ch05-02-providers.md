# Providers and models

The `provider:` of an agent is the door its model is reached through. There
are five, and between them they reach any model you are likely to use: a
hosted API, any server that speaks the OpenAI protocol, a program of your own
behind a URL, a model the engine serves on this machine, and another Leash
program. This section takes them in turn and ends with models that hear,
speak and draw.

Whatever the door, the rest of the program does not change. A task's goal,
its checks, its retries, its tools and its journal are the same for a hosted
model and for one on your laptop. That is what lets you start on a small local
model, measure where it falls short, and move one task, or one agent, to a
bigger model with a one-line change.

| `provider` | What it is |
|---|---|
| `anthropic` | Claude's Messages API. |
| `openai` | Any endpoint that speaks the OpenAI protocol: OpenAI's own, and most servers you run yourself (Ollama, LM Studio, llama.cpp's server, vLLM). |
| `http` | Any program behind a URL: it receives one turn as JSON and answers `{"text", "calls"}`. |
| `local` | A model the engine fetches once and serves on this machine. |
| `remote` | A workflow another Leash server exposes: the whole task is handed to it. |

## `anthropic`

*Listing 5-14: Claude, with a price (desk/main.leash)*

```leash
agent writer {
  provider: anthropic
  model:    "claude-haiku-5-5"
  key:      ANTHROPIC_API_KEY
  thinking: low
  price { input: "1.00" output: "5.00" currency: USD }
}

main(name: Text = "Ana") {
  return task "One friendly sentence thanking {name} for an order"
}
```

`model:` is Anthropic's id for the model. `thinking:` maps to the API's own
setting: a level, or `off`. `off` is refused for a model that thinks on every
call. Anthropic takes `stop`, but no `seed`. `price` is per million tokens; add `cached: "0.10"`
for a token read back from the provider's cache.

Claude models from 4.7 on take no `temperature`, `top_p` or `top_k` either. Their API refuses the
request, so the compiler refuses the program:

*Listing 5-14a: a temperature for a model that takes none*

```leash,fails
agent writer { provider: anthropic  model: "claude-haiku-5-5"  key: ANTHROPIC_API_KEY  temperature: 0.3 }

main(name: Text = "Ana") {
  return task "One friendly sentence thanking {name} for an order"
}
```

```text
main.leash:1:7: agent `writer`: `temperature` is not taken by claude-haiku-5-5: Claude models from 4.7 on sample their own way, and refuse a request that says another. Leave it out, and say in `system` or in the goal how much the answers may differ
```

An older one, such as Claude Haiku 4.5, takes a `temperature` from 0 to 1, or a
`top_p`, while it does not think.

Claude models can also search the web by themselves, with this same key and
no other account. One line says so, and a task then has `web_search` like any
tool:

*Listing 5-14b: an agent that looks things up (desk/main.leash)*

```leash
use roles { owner }
use tools { web_search }

web_search { protocol: anthropic  most: 3  allow: ["docs.python.org"] }

agent claude { provider: anthropic  model: "claude-haiku-5-5" }

main(question: Text = "When did Python get match statements?") -> Text {
  agent: claude
  task look -> answer: Text {
    prompt: "Answer from the Python documentation, naming the page: {question}"
    tools: [web_search]
    requires: [web_search]
    ensure answer.contains("https://") else "name the page it comes from"
  }
  return answer
}

test "the answer names its page" {
  run main() as owner
  tool web_search returns "1. What's New In Python 3.10\n   https://docs.python.org/3/whatsnew/3.10.html"
  task look calls web_search(query: "python match statement")
    then returns "In 3.10 (https://docs.python.org/3/whatsnew/3.10.html)."
  expect called web_search 1 time
  expect done
}
```

`most` is how many searches one answer may make; `allow` keeps them to these
sites. What was searched for and what was found is in the journal, and each
search is in the money the run cost. For another provider's agent, or where
somebody must approve a search, name a search service instead:
[web_search](appendix-01-reference.md#web_search).

What every call of a task starts with (its tools and the system text) is
marked for Anthropic to keep, and so is the conversation of a task from one
turn to the next: a skill the model loaded, or a long tool answer, is paid
for in full once and read back at a tenth of the price or less on every
later turn. Nothing has to be said for it; `leash status` shows how many
tokens were read back from the cache and written to it, and the money
counts them at their own prices.

A task in a loop shares more than that from one item to the next: its
checks, and the words its goal begins with. How much depends on how the goal
is written, since only what comes *before* the first value of the item can
be read back. This task says what is always asked first, and the item last:

*Listing 5-15: a goal whose instructions every item shares (desk/main.leash)*

```leash
agent writer {
  provider: anthropic
  model:    "claude-haiku-5-5"
  key:      ANTHROPIC_API_KEY
}

type Kind = "refund" | "delivery" | "other"

main(letters: List<Text> = ["Where is my parcel?", "I want my money back."]) {
  let policy = "Refunds are paid within 30 days, to the card that paid."
  let kinds = for letter in letters parallel 4 {
    kind: Kind = task sort_letter {
      goal: """
        Sort a customer's letter. One that asks for money back is a refund;
        one that asks when a parcel comes is a delivery; anything else is
        other. When a letter asks for both, it is a refund.
        The shop's policy: {policy}

        The letter:
        {letter}
        """
      unchecked: ok
    }
    yield kind
  }
  return kinds.join(", ")
}
```

The policy is read outside the loop, so it is the same for every letter and
is shared along with the instructions. Had the goal opened with
`Sort this letter: {letter}`, nothing after those words would be. An opening
under 200 characters is not kept apart: it would save next to nothing.

In a `parallel` loop, the first call goes ahead of the others by the time
its answer takes to begin, two seconds at the most: they then read back what
it wrote, instead of each writing it.

## `openai`, and the servers that speak its protocol

The `openai` door is the most general. OpenAI's own API is one server behind
it; so is any program that answers `POST /v1/chat/completions`. Most local
model servers do: Ollama, LM Studio, llama.cpp's `llama-server`, vLLM. Point
`url:` at the server and give the model the name the server knows it by:

*Listing 5-16: a model served by Ollama on this machine (desk/main.leash)*

```leash
agent office {
  provider:   openai
  url:        MODEL_URL
  model:      "qwen2.5:1.5b"
  tool_calls: json
}

main(name: Text = "Ana") {
  return task "One friendly sentence thanking {name} for an order"
}
```

- `url: MODEL_URL` is the name of a variable. On a laptop it holds
  `http://127.0.0.1:11434/v1`; in a container, another host. `leash run`
  refuses to start without it.
- `key:` is left out, so none is sent. `OPENAI_API_KEY` is OpenAI's: it goes
  to OpenAI's own address, never to one you write in `url:`. A server that
  wants a key is given the one you name: `key: OPENROUTER_KEY`.
- `tool_calls: json` is for models and servers with no tool calls of their
  own. The engine describes the tools in words, asks for JSON, and reads one
  object a turn, `{"tool": name, "args": {...}}`. Nothing else changes: the
  tool allowlist, the gates and every `ensure` apply as for any model.

OpenAI's own service keeps the beginning of what it was sent by itself, and reads it back at a lower price: there is
nothing to ask for, and nothing to set. The engine sends what does not change first, and says which calls belong
together (`prompt_cache_key`), so that they go where their beginning is held. How much was read back is in `leash
status`; `price { … cached: "0.125" }` counts it at its price.

Where the server can hold a reply to a JSON schema, the engine sends one: the
shape of the result, or of one tool call. A model decoding under that schema
cannot hand in a text where a number was wanted, or call a tool that does not
exist. The engine tries the strictest way the server takes first, and
remembers what worked for that server and model.

### OpenAI's Responses API

OpenAI's own service has a second, newer interface. A model that reasons works
better over it: what it thought before it called a tool goes back to it on the
next turn, where the older one drops it. One line asks for it:

*Listing 5-16b: a reasoning model, asked over the newer interface (desk/main.leash)*

```leash
use roles { owner }

agent desk {
  provider:   openai
  model:      "gpt-5.4-mini"
  key:        OPENAI_API_KEY
  interface:  responses
  thinking:   medium
  max_tokens: 4000
}

/// Says how many of an article are left.
workflow in_stock(article: Text) -> Int {
  return if article == "lamp" { 3 } else { 0 }
}

main(question: Text = "Can I have two lamps?") -> Text {
  agent: desk
  task reply -> answer: Text {
    goal: "Answer the customer: {question}"
    tools: [in_stock]
    requires: [in_stock]
    ensure answer.words <= 60 else "sixty words at the most"
  }
  return answer
}

test "the stock is looked up first" {
  run main() as owner
  task reply calls in_stock(article: "lamp") then returns "Yes: we have three."
  expect result == "Yes: we have three."
}
```

- The reasoning comes sealed. The journal keeps it as it came, and only the
  model can read it.
- Nothing is left with OpenAI: each request holds the whole conversation, and
  says that it is not to be kept. `parameters: { store: true }` lets it be kept.
- `stop` and `seed` are refused, since this interface has neither.
- Other servers have it too. Name yours in `url:`, as in Listing 5-16.

Everything else of the program stays as it is, and a [variant](ch05-03-variants.md)
can go back with `interface: chat`.

### Models that Oracle's cloud keeps

Oracle's Generative AI service serves Llama, Cohere, Gemini, GPT and others, and is asked in a form of its
own. `interface: oci` writes it:

*Listing 5-16c: a model in Oracle's cloud (desk/main.leash)*

```leash
use roles { owner }

type Kind = "damage" | "delivery" | "other"

agent clerk {
  provider:  openai
  interface: oci
  url:       "https://inference.generativeai.us-chicago-1.oci.oraclecloud.com"
  model:     "meta.llama-3.3-70b-instruct"
  oci { identity: machine }
  headers { "opc-compartment-id": ORACLE_COMPARTMENT }
}

main(message: Text = "My lamp came broken.") -> Kind {
  agent: clerk
  task sort -> kind: Kind {
    goal: "What is this message about? {message}"
    unchecked: ok
  }
  return kind
}

test "a broken lamp is damage" {
  task sort returns "damage"
  run main() as owner
  expect result == "damage"
}
```

- `url` is the address of the service in your region.
- `oci` signs each request. `identity: machine` goes by the machine the program runs on; `oci { profile: "DESK" }` goes
  by a profile of `~/.oci/config`, and [four settings](ch08-01-declaring.md#a-service-that-wants-more-than-a-key) by a key.
- `opc-compartment-id` says whose request it is. The service wants it with each one, so `leash check` does too.
- For a model on a cluster of your own, `model` is the id of its endpoint: `"ocid1.generativeaiendpoint…"`.
- `parameters` go by Oracle's names: `parameters: { topK: 20 }`.

An agent that you built in Oracle's cloud is [asked as a whole](#an-agent-built-in-oracles-cloud).

### vLLM, and AWS Inferentia

A model on an accelerator llama.cpp does not use is reached the same way,
through a server built for that hardware. On an AWS `inf2` instance, that is
vLLM for Neuron (or optimum-neuron's server), which speaks the OpenAI
protocol. It loads a compiled model onto the chip, which takes minutes, so it
is started once and kept running, apart from the program:

*Listing 5-17: Qwen3 4B on an Inferentia chip, through vLLM (desk/main.leash)*

```leash
agent neuron {
  provider:   openai
  url:        "http://127.0.0.1:8000/v1"
  model:      "Qwen/Qwen3-4B"
  tool_calls: json
  thinking:   off
  max_tokens: 1024
}

main(name: Text = "Ana") {
  return task "One friendly sentence thanking {name} for an order"
}
```

Three things matter on such a server. `model:` must be the name it serves
(vLLM answers 404 to any other). A model compiled for Neuron has a fixed
length, often 2048 or 4096 tokens for the prompt and the answer together, so
give `max_tokens`, keep `max_turns` low, and give a task little to read. And
`thinking: off` is passed to the model's chat template, which vLLM honours.
Which models AWS keeps compiled, and how to start the server, is in
[Models on your own hardware](ch16-03-hardware.md).

## `http`: any program behind a URL

When the "model" is a program of your own, a rules engine, a model behind a
gateway with its own protocol, a stub for a demonstration, the `http` door
sends it each turn as one JSON document and reads its answer.

*Listing 5-18: an agent that is a program of your own (desk/main.leash)*

```leash
use roles { owner }

agent writer {
  provider: http
  url:      "http://127.0.0.1:8765/turn"
  system:   "You write for the customers of a small pottery shop."
  on fail { retry 1  notify owner "No thank-you note"  abort }
}

main(name: Text = "Ana") {
  note: Text = task thanks {
    goal: "One friendly sentence thanking {name} for an order"
    ensure note.contains(name)   else "the sentence names the customer"
    ensure note.words >= 5       else "a sentence, not a name"
  }
  return note
}
```

The program at that URL receives a POST with the agent's name and model, the
task, its address and attempt, the system prompt, the conversation so far,
the values the task reads and the tools it may call. It answers with what the
model would have said: `{"text": "...", "calls": [{"id", "name", "args"}]}`.
Handing in the result is a call to the tool `submit`, with the result under
its name: `{"name": "submit", "args": {"note": "..."}}`. A program that knows what the turn used says it
beside that, `"usage": {"input_tokens": 412, "output_tokens": 38}` (or the two fields alone): the costs, the
limits on tokens and the traces count it.

Here is a run against a small script that hands in `"Ana"` first, then a
sentence:

```bash
leash run desk --view lines
```

```text
#1    1             main             run.started         main by owner  plan 2e4d9ecc6d35…
#2    1             main             workflow.started    
#3    1.1           thanks           task.started        attempt 1  agent writer
#4    1.1           thanks           turn.asked          turn 0 of writer
#5    1.1           thanks           agent.turn          turn 0 -> submit
#6    1.1           thanks           ensure.passed       note.contains(name)
#7    1.1           thanks           ensure.failed       note.words >= 5
#8    1.1           thanks           task.attempt_failed output: ensure failed: note.words >= 5 (note.words is 1): a sentence, not a name
#9    1.1           thanks           task.started        attempt 2  agent writer
#10   1.1           thanks           turn.asked          turn 0 of writer
#11   1.1           thanks           agent.turn          turn 0 -> submit
#12   1.1           thanks           ensure.passed       note.contains(name)
#13   1.1           thanks           ensure.passed       note.words >= 5
#14   1.1           thanks           task.done           by writer  Thank you, Ana, for your order!
#15   1             main             workflow.done       
#16   1             main             run.done            Thank you, Ana, for your order!
-- done
"Thank you, Ana, for your order!"
```

And here is the second turn the program received, with the tools cut down to
their names:

```text
{
  "agent": "writer",
  "model": "",
  "thinking": null,
  "task": "thanks",
  "path": "main/thanks",
  "attempt": 2,
  "turn": 0,
  "system": "You write for the customers of a small pottery shop.",
  "messages": [
    {
      "role": "user",
      "text": "One friendly sentence thanking Ana for an order\n\nWhat you can read:\n{\n  \"name\": \"Ana\"\n}\n\nWhen `note` is ready, call `submit` with it. Nothing else counts as finishing.\n\n`note` is accepted only if every one of these holds:\n- note.contains(name): the sentence names the customer\n- note.words >= 5: a sentence, not a name\n\nYour earlier attempts at this task were rejected:\n- attempt 1: ensure failed: note.words >= 5 (note.words is 1): a sentence, not a name\nThe result must get past all of these at once."
    }
  ],
  "inputs": {
    "name": "Ana"
  },
  "tools": [
    "calc",
    "submit"
  ]
}
```

The engine did the checking, not the program behind the URL: an `http` agent
is held to the task's type and checks exactly as a model is. `temperature`,
`top_p`, `stop` and `seed`, when the agent sets them, arrive as a `settings`
object. With `key:`, the key is sent as `Authorization: Bearer`.

## `local`: models the engine serves

A `local` agent names a model, and the engine does the rest: it fetches the
model from Hugging Face into a cache, starts a server for it on a free port of
this machine, waits until it answers, and stops it when the run ends. No
model runtime is built into the engine; the serving is done by open servers,
llama.cpp's `llama-server` for text models.

### The catalogue

The engine carries a small catalogue of open models that run on a laptop,
each pinned to its repository. A model of the catalogue is named by a path
that says what it does, then which one it is: `hub::text::qwen_0_5b`.
`leash models` prints it. Here is the text part:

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
  smollm_360m   386 MB  SmolLM2, 360M: to try a workflow end to end in seconds
                        HuggingFaceTB/SmolLM2-360M-Instruct-GGUF
  smollm_1_7b   1.1 GB  SmolLM2, 1.7B
                        HuggingFaceTB/SmolLM2-1.7B-Instruct-GGUF
  gemma_1b      806 MB  Gemma 3, 1B
                        ggml-org/gemma-3-1b-it-GGUF
  gemma_4b      2.5 GB  Gemma 3, 4B
                        ggml-org/gemma-3-4b-it-GGUF
  gemma4_e2b    3.1 GB  Gemma 4 E2B: 2.3B at work of 5.1B; a system role, thinks when let
                        unsloth/gemma-4-E2B-it-GGUF
  gemma4_e4b    5.0 GB  Gemma 4 E4B: 4.5B at work of 8B; a system role, thinks when let
                        unsloth/gemma-4-E4B-it-GGUF
  gemma4_12b    7.1 GB  Gemma 4, 12B: the most able Gemma here; slow on a processor alone
                        unsloth/gemma-4-12b-it-GGUF
  llama_1b      808 MB  Llama 3.2, 1B
                        bartowski/Llama-3.2-1B-Instruct-GGUF
  llama_3b      2.0 GB  Llama 3.2, 3B
                        bartowski/Llama-3.2-3B-Instruct-GGUF
  phi_mini      2.4 GB  Phi-3 mini, 3.8B
                        microsoft/Phi-3-mini-4k-instruct-gguf
  phi4_mini     2.5 GB  Phi-4 mini, 3.8B: Microsoft's small one; no thinking
                        unsloth/Phi-4-mini-instruct-GGUF
  phi4          9.1 GB  Phi-4, 14B: Microsoft's; slow on a processor alone
                        microsoft/phi-4-gguf
```

The same command lists `hub::speech_to_text`, `hub::text_to_speech` and
`hub::text_to_image`, covered at the end of this section. A name the catalogue
does not have is refused, with the names it has:

*Listing 5-19: a model the catalogue does not have*

```leash,fails
agent writer { provider: local  model: hub::text::qwen_9b }

main(name: Text = "Ana") {
  return task "One friendly sentence thanking {name} for an order"
}
```

```text
main.leash:1:40: the catalogue has no `hub::text::qwen_9b`. `hub::text` has: qwen_0_5b, qwen_1_5b, qwen_3b, qwen3_0_6b, qwen3_1_7b, qwen3_4b, smollm_360m, smollm_1_7b, gemma_1b, gemma_4b, gemma4_e2b, gemma4_e4b, gemma4_12b, llama_1b, llama_3b, phi_mini, phi4_mini, phi4. Any other model of the hub is written out: `hub::text("owner/name", "file")`
```

### Any other model, and naming one once

Any other model of the hub is written out by its repository and a part of its
file name; a model several agents share is named once at the top of the file
with `let`:

*Listing 5-20: local models three ways (desk/main.leash)*

```leash
use roles { owner }

let small = await hub::text::qwen3_1_7b

agent here {
  provider: local
  model:    small
  thinking: off
}

agent gemma {
  provider: local
  model:    hub::text::gemma4_e2b
  context:  8192
}

agent phi {
  provider: local
  model:    hub::text("unsloth/Phi-4-mini-instruct-GGUF", "Q4_K_M")
}

main(name: Text = "Ana") {
  agents: [here, gemma, phi]
  on fail { retry 1  notify owner "No note"  abort }
  let a = task "One friendly sentence to {name}"
  let b = task "Say this again, shorter: {a}" { by: gemma }
  let c = task "Say this again, in five words: {b}" { by: phi }
  return c
}
```

- `let small = await hub::text::qwen3_1_7b` at the top of a file names a
  model, once, for several agents. At the top of a file, `let` names models
  and nothing else.
- `hub::text("unsloth/Phi-4-mini-instruct-GGUF", "Q4_K_M")` is any GGUF model
  of the hub. The second text is a part of the file's name, or a pattern with
  `*`, and must name one file; a refusal lists those there are. A third text
  names a second file some models need beside the first.
- `agents: [here, gemma, phi]` lists the workflow's agents; the first does
  every task that names none, and `by:` gives a task to another. See
  [Variants, fallbacks and agent values](ch05-03-variants.md).

`leash doctor` says what each local model needs on this machine:

```text
This program names no key and no variable
agent here               local Qwen/Qwen3-1.7B-GGUF (Q8_0), answers in words; served by `llama-server`: not on this machine: the engine builds it at the first run (minutes, once)
agent gemma              local unsloth/gemma-4-E2B-it-GGUF (gemma-4-E2B-it-Q4_K_M), answers in words; served by `llama-server`: not on this machine: the engine builds it at the first run (minutes, once)
agent phi                local unsloth/Phi-4-mini-instruct-GGUF (Q4_K_M), answers in words; served by `llama-server`: not on this machine: the engine builds it at the first run (minutes, once)
```

### What the engine does for a local model

- **Fetching.** A model is downloaded once, into `~/.cache/leash/models` (or
  the folder `LEASH_MODELS` names), and kept only if its size is the one the
  hub announced. `HF_TOKEN` is sent for gated models. `leash clean` removes
  downloaded models.
- **Serving.** A `llama-server` already on the machine is used as it is. One
  that is missing is built from llama.cpp's sources the first time, at a
  version pinned in the engine, for the processor it runs on (and for a
  graphics card when the machine can build for one), and kept under
  `~/.cache/leash/servers`. `leash prepare <program>` does the fetching and
  building ahead of the first run, so a machine can then go offline.
- **The command.** By default a text model is served with
  `llama-server -m {model} --port {port} --ctx-size 8192`. `serve:` replaces
  it with any command that serves the OpenAI protocol, written with `{model}`
  and `{port}`.
- **Context.** `context: N` starts the server with `--ctx-size N`, and the
  engine refuses to send a turn that cannot fit, before any time is spent.
- **Thinking.** Qwen3 and Gemma 4 can think before they answer. `thinking:
  off` keeps it out, any level lets it in, and no `thinking` leaves the
  server's default, which is to think. Thinking costs time on a processor (a
  sorting turn of Qwen3 1.7B took 44 seconds with it, 10 without), so a small
  local model is usually best `thinking: off`. Phi-4, Phi-4 mini and Gemma 3
  do not think, and the setting changes nothing for them.
- **System prompts.** Gemma 4, Phi-4 and Phi-4 mini have a system role of
  their own; Gemma 3 has none, and its chat template puts the system text at
  the head of the first user turn. The engine leaves that to each model's
  template.

A task given to a small local model is worded for small models: what it may
read first, then its checks in the program's words (`else "..."`), and the
task itself last. The house-rules listing of
[Declaring an agent](ch05-01-declaring.md#house-rules) shows that order. Why
it matters, measured, and how to run models on your own hardware, including
graphics cards and Inferentia, is in
[Models on your own hardware](ch16-03-hardware.md).

## `remote`: another Leash program

An agent need not be a model at all. `provider: remote` names a workflow that
another Leash server exposes (see [Serving](ch15-02-serving.md)). The task is
handed over whole, done there with that program's own model, tools, checks
and people, and what comes back is the task's result here.

*Listing 5-21: a task handed to another program (desk/main.leash)*

```leash
use roles { owner }

type Outreach { company: Text, message: Text }

agent writer { provider: local  model: hub::text::qwen_0_5b }

agent sdr(seller: Text) {
  provider: remote
  url:      SDR_URL
  key:      SDR_KEY
  timeout:  5m
  on fail { retry 1  escalate to writer  notify owner "No message"  abort }
}

main(company: Text = "Nord") {
  out: Outreach = task reach {
    by:   sdr("Atelier Nord")
    goal: "Qualify {company} and draft the first message to it."
    ensure out.message.contains(company)
  }
  return out.message
}
```

- The agent's inputs are the inputs of the workflow on the other side, by
  name: `seller` here is `seller` there. If that workflow has an input named
  `goal`, it receives the task's goal.
- What comes back is held to the task's type and its `ensure`s here, as a
  model's answer would be. A remote agent is trusted no more than a local one.
- A run that fails there, an address that does not answer, or a result
  refused here is a failed attempt, and `on fail` plays: here, one retry,
  then the task goes to the local `writer`.
- `timeout:` is how long a task waits for the other side (10 minutes unset).
  When it passes, or this run is stopped, the other side is told to stop the
  run it began.
- `model`, `system`, `thinking`, `max_tokens` and `tool_calls` are the other
  program's to say, and are refused here:

```text
main.leash:7:7: agent `sdr` is `remote`: `model` is said by the workflow on the other side, which has its own agents; here it takes `url`, `key` (or `oauth`, `basic`, `digest`, `aws`, `oci`), `headers`, `timeout`, `poll`, `max_turns`, `price` and `on fail`
```

### What a gateway wants said

Many teams put a gateway in front of their models, or in front of their agents, and it wants a
word of its own in every request: which team asks, which project pays, a key of the gateway
beside the key of the model. `headers` says it, in any agent: a text, or the NAME of the variable
that holds it, always so for a key.

*Listing 5-21b: two agents behind one gateway (main.leash)*

```leash
use roles { owner }

agent writer {
  provider: openai
  url:      "https://gateway.example.com/v1"
  model:    "small"
  key:      MODEL_KEY
  headers { "X-Team": "growth"  "X-Gateway-Key": GATEWAY_KEY }
}

agent reviewer from writer {
  model: "large"
  headers { "X-Team": "quality" }
}

main(topic: Text = "autumn") {
  agents: [writer, reviewer]
  let draft = task "One sentence on {topic}"
  return task "Correct this: {draft}" { by: reviewer }
}
```

An agent written `from` another says its headers too, but for one it writes itself: `reviewer`
sends the same `X-Gateway-Key`, and its own `X-Team`. `leash doctor` lists the variables.

### A model behind a sign-in

A model that a cloud keeps, or that your company keeps behind its own sign-in, is not asked with a `key`. The agent then takes the same blocks as
[an `api`](ch08-01-declaring.md#a-service-that-wants-more-than-a-key), in place of the `key`, and says its `url`:

*Listing 5-34: two clouds, each signed in to in its own way (main.leash)*

```leash
use roles { owner }

aws cloud { id: CLOUD_ID  secret: CLOUD_SECRET  session: CLOUD_SESSION }

agent clerk {
  provider: anthropic
  model:    "claude-haiku-5-5"
  url:      "https://bedrock-mantle.eu-west-1.api.aws/anthropic"
  aws:      cloud
}

agent sorter {
  provider: openai
  model:    "google/gemini-2.5-flash"
  url:      "https://europe-west1-aiplatform.googleapis.com/v1/projects/acme/locations/europe-west1/endpoints/openapi"
  oauth {
    token: "https://oauth2.googleapis.com/token"
    client: SORTER_ACCOUNT  signs: SORTER_PRIVATE_KEY  grant: assertion
    scopes: ["https://www.googleapis.com/auth/cloud-platform"]
  }
}

type Kind = "bill" | "question" | "other"

main(mail: Text = "Where is my parcel?") -> Text {
  access { run: [owner] }
  task sort -> kind: Kind { by: sorter  goal: "What kind of mail is this: {mail}"  ensure kind != "bill"  on fail { notify owner "a bill came" } }
  task write -> reply: Text { by: clerk  goal: "Answer this {kind}: {mail}"  ensure reply.words <= 80  on fail { notify owner "no answer" } }
  return reply
}

test "a question is answered" {
  task sort returns "question"
  task write returns "It arrives tomorrow."
  run main() as owner
  expect result == "It arrives tomorrow."
}
```

- `clerk` is Claude in Amazon's cloud. Each request is signed with an access key, and the key is not sent. The region is read off the host.
- `sorter` is a model in Google's. The engine signs who it is with the private key of a service account, is given a token for an hour, and renews it.
- `basic`, `digest` and `oci` stand there too, or the name of a sign-in, as `aws: cloud` here. A variable may be `per tenant`.
- On a machine of that cloud, neither needs a key: `aws { identity: machine }`, and `oauth { identity: google  scopes: ["https://www.googleapis.com/auth/cloud-platform"] }`. [A program on a cloud's own machine](ch08-01-declaring.md#a-program-on-a-clouds-own-machine) says how.
- An agent that starts `from` another is let in as it is.

### An agent built with something else

The other side need not be a Leash program. Many frameworks speak
[Agent2Agent](https://a2a-protocol.org) (A2A), an open protocol in which an
agent publishes a card that says what it does and how to call it. Give
`url:` the address of such an agent, and the task goes to it:

*Listing 5-22: a task handed to an agent of another kind (desk/main.leash)*

```leash
use roles { owner }

type Price { item: Text, amount: Money }

agent pricing(item: Text) {
  provider: remote
  url:      "https://agents.example.com"
  key:      PRICING_KEY
  timeout:  5m
  on fail { retry 1  notify owner "No price for {item}"  abort }
}

main(item: Text = "Oak table") {
  price: Price = task quote {
    by:   pricing(item)
    goal: "Give the price of {item}, delivered."
    ensure price.amount > 0 EUR
  }
  return "{price.item}: {price.amount}"
}
```

- The engine reads the card at the address, under it, or at the root of its
  host (`/.well-known/agent-card.json`), and speaks the version it names, 1.0
  or 0.3.
- The agent is sent the goal and the checks in words, the shape of the answer
  as JSON, and its inputs by name. What it hands over is read as a `Price` and
  held to the `ensure`, like any other result. When it is refused, the next
  attempt says why.
- An agent that asks a question back has it answered by a workflow of yours,
  if the task names one ([below](#when-the-other-agent-asks-back)). If not, the attempt fails with its question in
  the reason.
- A card cannot send your task, or your key, to another host: the program says
  which host it speaks to.
- While it works, the engine asks how the task stands: after a quarter of a
  second, then less and less often, every five seconds in the end. An agent
  that takes hours, or counts what it is asked, is asked as often as you say:
  `poll: 1m`, from 100ms to 1h and less than the `timeout`.

#### When the other agent asks back

A good agent asks when it does not know: which size, which address, whose
signature. `questions:` in the task names the workflow that answers. It is
given what the agent asks and returns the answer, which goes to the same
task over there:

*Listing 5-22b: a question from the other side, answered from the order or by a person (desk/main.leash)*

```leash
use roles { buyer }

type Order { item: Text, size: Text? }
type Price { item: Text, amount: Money }

agent pricing(item: Text) {
  provider: remote
  url:      "https://agents.example.com"
  key:      PRICING_KEY
  on fail { notify buyer "No price for {item}"  abort }
}

workflow reply(question: Text, choices: List<Text>, order: Order) -> Text {
  if question.contains("size") {
    if order.size.exists { return order.size }
  }
  ask buyer -> said: Text { label: "The pricing agent asks" show: [question, choices.join(", ")] }
  return said
}

main(order: Order) {
  price: Price = task quote {
    by:        pricing(order.item)
    goal:      "Give the price of {order.item}, delivered."
    questions: reply(order: order)
    ensure price.amount > 0 EUR
  }
  return "{price.item}: {price.amount}"
}

test "the size is in the order" {
  task quote calls reply(question: "Which size?") then returns Price { item: "Coat", amount: 90 EUR }
  run main(order: Order { item: "Coat", size: "M" }) as buyer
  expect result == "Coat: 90.00 EUR"
}

test "the address is asked of a person" {
  task quote calls reply(question: "Where to?") then returns Price { item: "Coat", amount: 95 EUR }
  answer said with provide "12 Quay Street"
  run main(order: Order { item: "Coat" }) as buyer
  expect result == "Coat: 95.00 EUR"
}
```

- The question goes in the first `Text` the task does not give; `choices` holds the
  words it may be answered with, where the other side is a Leash program that asks
  for one of a few.
- The person may take a day. Nothing of your program needs to run meanwhile,
  and the agent's `timeout` does not count that time.
- The question is a stranger's text: the workflow may show it, compare it, and hand
  it to an agent that has no tool that acts. The compiler refuses to let it choose
  what such a tool is given.
- One attempt answers 12 questions at most. If there is no answer, the task over
  there is told to stop, and the attempt fails with the reason.

#### The same conversation, and an answer as it comes

An agent of this kind gives each conversation a name. `work(quote).conversation` is the one the
task `quote` was done in, and `conversation:` gives it to a later task, which then goes on where
the first one ended:

*Listing 5-22c: a price, then a word about it in the same conversation (desk/main.leash)*

```leash
use roles { buyer }

type Price { item: Text, amount: Money }

agent pricing {
  provider: remote
  url:      "https://agents.example.com"
  key:      PRICING_KEY
  on fail { notify buyer "No price"  abort }
}

main(item: Text = "Oak table") {
  price: Price = task quote {
    by:   pricing
    goal: "Give the price of 40 pieces of {item}."
    ensure price.amount > 0 EUR
  }
  reason: Text = task explain {
    by:           pricing
    goal:         "Why is it that much?"
    conversation: work(quote).conversation
    ensure reason != ""
  }
  for line in reason.sentences as it comes { say line }
  return "{price.amount}: {reason}"
}

test "a price and its reason" {
  task quote returns Price { item: "Oak table", amount: 3600 EUR }
  task explain returns "Oak is dear this year. The price holds for a week."
  run main() as buyer
  expect result == "3600.00 EUR: Oak is dear this year. The price holds for a week."
}
```

- The name is a `Text?`: none where the agent gave none, and `conversation: none` begins a new
  one. Kept in a [memory](ch12-01-memory.md), it takes the conversation up again another day.
  How long an agent remembers is its own to say.
- An agent whose card says it streams is read as it writes: by a loop `as it comes`, as here, by a
  page or a route that streams, or by `leash run --stream yes`. A connection that breaks loses
  nothing: the engine looks at the task there until it is done.
- An agent of your own program remembers with a [session](ch12-01-memory.md#sessions-what-was-said-in-a-conversation) or with `history:`. A workflow that another
  Leash program exposes keeps no conversation.

#### An agent built in Oracle's cloud

Oracle's cloud runs agents too, each with a model, instructions and knowledge that you gave it there. Such an
agent is `remote` with `interface: oci`, and its `url` is the address of its endpoint:

*Listing 5-22e: a stockroom that calls back, and asks for a yes (shop/main.leash)*

```leash
use roles { buyer }

agent stockroom {
  provider:  remote
  interface: oci
  url:       "https://agent-runtime.generativeai.us-chicago-1.oci.oraclecloud.com/20240531/agentEndpoints/ocid1.genaiagentendpoint.oc1..stock"
  oci { identity: machine }
  on fail { retry 1  notify buyer "The stockroom did not answer"  abort }
}

/// How many of an article are on the shelf.
workflow on_shelf(article: Text) -> Int {
  return if article == "oak table" { 3 } else { 0 }
}

/// What it wants a yes to is put to the buyer.
workflow agree(question: Text) -> Text {
  ask buyer -> yes: Bool { label: "The stockroom asks"  show: question }
  return if yes { "APPROVE" } else { "DENY" }
}

main(article: Text = "oak table") -> Text {
  task look -> found: Text {
    by:        stockroom
    goal:      "Is there an {article}, and when can it be sent?"
    tools:     [on_shelf]
    questions: agree
    ensure found.words <= 60
  }
  task ask_on -> why: Text {
    by:           stockroom
    goal:         "What do the house rules say about sending it?"
    conversation: work(look).conversation
    ensure why != ""
  }
  return "{found} {why}"
}

test "the shelf is looked at, and the buyer says yes" {
  task look calls on_shelf(article: "oak table")
    then calls agree(question: "Look into the lorries' plan?")
    then returns "Three. They can go out on Monday."
  answer yes with provide true
  task ask_on returns "Furniture goes by carrier."
  run main() as buyer
  expect result == "Three. They can go out on Monday. Furniture goes by carrier."
}
```

- Each task is a session there, and `conversation:` goes on in the one of an earlier task.
- An agent there may have functions that its caller plays. They are the task's `tools:`, by the same names. Leash
  holds each call to its types and its limits, as it does for a model.
- Before one of the agent's own tools acts, it may ask for a yes. `questions:` names the workflow that answers.
  The words it takes are `APPROVE` and `DENY`.
- What the agent cites from its knowledge is in the run's journal, beside its answer.

A `task` waits for what the agent hands over. To begin a task there and go on with something else, to
look at it later or to be called back, call the agent
[as a service](ch08-01-declaring.md#an-agent-that-is-a-service).

The other way round, `a2a: yes` in an `expose` makes a workflow an agent that
others can call: see [Serving](ch15-02-serving.md#an-agent-to-others-a2a).

[`examples/sdr`](https://github.com/nooticr/leash/tree/main/examples/sdr/) and
[`examples/handoff`](https://github.com/nooticr/leash/tree/main/examples/handoff/)
are the two sides of a pair of Leash programs.

## Models that hear, speak and draw

A model that writes down a recording, one that reads a text aloud and one
that draws are agents too, and their work is a task like any other, with a
result, `ensure` and `on fail`. Their catalogue paths say what they do:

*Listing 5-23: a voice memo answered aloud (desk/main.leash)*

```leash
agent ear    { provider: local  model: hub::speech_to_text::whisper_tiny }
agent voice  { provider: local  model: hub::text_to_speech::tiny_voca }
agent writer { provider: local  model: hub::text::qwen_0_5b }

main(memo: Audio = "memo.wav") {
  agent: writer
  task hear -> said: Text {
    by:    ear
    reads: [memo]
    ensure said.words >= 2
  }
  task answer -> reply: Text {
    goal: "Answer this voice memo in one friendly sentence: {said}"
    ensure reply.words <= 30
  }
  task speak -> spoken: Audio {
    by:   voice
    goal: "{reply}"
    ensure spoken.exists
  }
  return spoken
}
```

A model that hears reads the one `Audio` its task `reads:` and hands in a
`Text`, or a `Text?`, which is `none` when nobody speaks in it; one that speaks hands in an `Audio`, one that draws an `Image`, each a
file the engine writes under `out/<run>/`. They are served by whisper.cpp and
stable-diffusion.cpp, which the engine builds as it builds llama.cpp. A hosted
service with the same API is an `openai` agent with `does: speech_to_text`,
`text_to_speech` or `text_to_image`; `voice:`, `size:` and `language:` are
passed to it. These models take no `system`, `thinking`, `tool_calls` or
`tools`. The details are in
[Models that hear, speak and draw](appendix-01-reference.md#models-that-hear-speak-and-draw).

## Files a model sees

A task shows its model the files it reads, and the files its tools hand back:
a site photo, a voice memo, a short video, a PDF plan, a spreadsheet, a 3D
part. Below, the reviewer reads all of them. A tool that answers a picture
(an MCP server's `image` part, an `api` that answers a PNG, a workflow offered
as a tool that draws) has it shown to the model with its answer, so that the
model sees what it just made.

*A model shown every kind of file*

```leash
agent ear  { provider: openai  does: speech_to_text  model: "speech-model" }
agent eyes { provider: anthropic  model: "vision-model"  key: ANTHROPIC_API_KEY  hears: ear }

main(plan: Document = "plan.pdf", site: List<Image> = [], walk: Video = "walk.mp4",
     memo: Audio = "memo.wav", part: Model3D = "part.glb") -> Text {
  agent: eyes
  task review -> notes: Text {
    reads: [plan, site, walk, memo, part]
    goal:  "Say what on the site differs from the plan"
    ensure notes.words >= 20
  }
  return notes
}
```

What goes as the file itself depends on the provider. Anthropic is sent the
photos and the PDF as they are. The memo is not something Anthropic is sent:
`hears: ear` has it written down first, and the words go instead. The video
becomes stills, taken by `ffmpeg` (one a second, eight at most), and what is
said in it. The 3D part becomes what the engine works out of it (its meshes,
vertices, faces and bounds) with its text form. An `openai` agent takes
pictures, PDFs on OpenAI's own service, and recordings where it says
`takes: [image, pdf, audio]`; an `http` agent gets each file it `takes:` in a
`files` list; a model the engine serves gets words only.

Without `hears:`, the program is refused where it is read: a recording would
reach Anthropic in no form. `max_file:` and `max_turn_files:` set how much
an agent is shown (20 MB a file and 32 MB a turn unless they say). The journal
names each file by its path, type, size and digest, and never keeps its bytes.
The whole table is in
[Files a model sees](appendix-01-reference.md#files-a-model-sees).

The [next section](ch05-03-variants.md) uses several of these agents at once:
variants of one agent, a small model that hands a failed task to a large one,
and agents passed around as values.

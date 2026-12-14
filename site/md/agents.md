## Agents and models

An agent is a model behind a provider. It does the work inside a step. It cannot choose the next step or declare itself done.

### A hosted model

`provider` is `anthropic`, `openai` (any compatible server, local models included), or `http`. Two more are for the engine's own models and for other Leash programs: `local` and `remote`. A key is the name of a variable, read from the environment or `.env`.

_agent with a price_

```leash
agent worker {
  provider: anthropic
  model:    "claude-haiku-5-5"
  key:      ANTHROPIC_API_KEY
  price { input: "0.10" output: "0.50" currency: USD }   // per million tokens
}
```

A `price` is what lets the policy limit money: every agent needs one in that currency.

### A model on this machine

`provider: local` runs an open model through llama.cpp on this machine. The engine downloads the model once, starts its server when the run needs it, and stops it when the run is over.

_examples/start/main.leash_

```leash
// The model: fetched once, then read from a cache on this machine.
let model = await hub::text::qwen_0_5b

agent here(company: Text) {
  provider: local
  model: model
  system: "You write for {company}: short, warm, and never more than asked."
  on fail {
    retry 2
    notify owner "The note for {company} did not get there"
    abort
  }
}
```

```sh
leash test examples/start       # 1 test, 0 failed
leash run  examples/start       # first time: builds the server (a few minutes), downloads ~0.5 GB
```

### The catalogue

A model is named from a small catalogue of open models that run on a laptop: Qwen, Gemma 3 and 4, Phi-3 and Phi-4, Llama 3.2, SmolLM2. `leash models` lists it. An editor offers it after `hub::`. A model not in the catalogue is written out by its Hugging Face repository.

- `hub::text::qwen_0_5b`: Qwen2.5, 0.5B. The smallest that follows an instruction. (491 MB)
- `hub::text::qwen_3b`: Qwen2.5, 3B. Tools and longer results. (2.1 GB)
- `hub::text::qwen3_4b`: Qwen3, 4B. The most able of the list on a machine without a graphics card. (2.5 GB)
- `hub::text::smollm_360m`: SmolLM2, 360M. To try a workflow end to end in seconds. (386 MB)
- `hub::text::gemma4_e4b`: Gemma 4 E4B. A system role; thinks when let. (5.0 GB)

_other kinds of model_

```leash
agent other  { provider: local  model: hub::text("bartowski/Llama-3.2-1B-Instruct-GGUF", "Q4_K_M") }
agent ear    { provider: local  model: hub::speech_to_text::whisper_tiny }
agent voice  { provider: local  model: hub::text_to_speech::tiny_voca }
agent brush  { provider: local  model: hub::text_to_image::sdxs }
```

The path says what the model does: answer in words, write down a recording, read a text aloud, draw. Each kind is served by its own open server (llama.cpp, whisper.cpp, stable-diffusion.cpp), which the engine starts, stops and builds the first time. `leash models lock` writes a `models.lock` so that a repository that changes under a model changes nothing that runs.

### Inputs, several agents, and one agent from another

An agent takes inputs, as a workflow does. A workflow can name several agents; the first does every task that names nobody. An agent can carry its own `on fail`. An agent is also a value of type `Agent`, handed to a workflow or chosen by a task.

_examples/variants_

```leash
agent qwen from haiku {            // everything else is Haiku's
  provider: local
  model:    hub::text::qwen3_1_7b
  key:      none                   // `none`: say nothing, whatever the base says
  price:    none
}
```

An agent can say what its model holds and cannot do (`context: 4096`, `tools: none`). A turn that cannot fit is not asked, and goes up to the agent behind it.

### AWS Inferentia

llama.cpp does not use an Inferentia chip. On an `inf2` instance the chip is reached through AWS's Neuron SDK and a server built on it, vLLM for Neuron, which speaks the OpenAI protocol. That server is started once and kept running, apart from the program, because loading a compiled model onto the chip takes minutes. The agent names its address:

_agent for a Neuron server_

```leash
agent small {
  provider:   openai
  url:        "http://127.0.0.1:8000/v1"
  model:      "Qwen/Qwen3-4B"          // the name the server serves it under
  tool_calls: json
  thinking:   off
  max_tokens: 1024
}
```

- `model` is the name the server serves. vLLM answers 404 for any other.
- A model compiled for Neuron has a fixed length, often 2048 or 4096 tokens, prompt and answer together. Give `max_tokens`, keep `max_turns` low, and give a task little to read.
- AWS keeps models compiled ahead of time: Qwen3 (0.6B to 8B), Qwen2.5, Llama 3, Granite 3.1, SmolLM3, Phi-3 mini. Gemma is not among them.

### A remote agent

`provider: remote` is a task handed to a workflow that another Leash program exposes. The answer is held to this task's type and `ensure`s like a local model's, and a failure there is a failed attempt here. [`examples/sdr`](#expose) and `examples/handoff` are the two sides.

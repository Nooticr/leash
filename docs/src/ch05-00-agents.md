# Agents and models

Some work a program cannot compute: a friendly reply to a complaint, the gist
of a long report, whether a message is a refund request or a question. That
work goes to a model. In Leash, a model is reached through an **agent**: a
declaration that says which model, behind which provider, with which
settings, and what happens when its work fails.

An agent does the work *inside* a step. A workflow's task says "write a
thank-you sentence to Ana, and it must name her"; the agent writes it; the
engine checks it against what the task demands and either takes it or tells
the agent why not. The agent never decides what happens next, never declares
itself done, and never calls a tool the program did not offer it. Keeping the
model inside the step is what lets the rest of the program stay a plan
([The plan](ch04-02-the-plan.md)).

Because an agent is a declaration, everything about it is in the file and
nothing is in a dashboard: the model, the system prompt, the temperature, the
price per million tokens, the key's *name* (never the key), the rules it is
held to, the tools it may touch. Change the model of a program and the diff
says so. Swap a hosted model for one on your own laptop and only the agent
block changes.

This chapter declares agents and plugs them into workflows.

- [Declaring an agent](ch05-01-declaring.md) covers the `agent` block and every
  setting, agent inputs, house rules, skills, `quarantined`, and a policy for
  one agent.
- [Providers and models](ch05-02-providers.md) covers the five providers:
  hosted models, any server that speaks the OpenAI protocol (Ollama, vLLM, a
  server on AWS Inferentia), any program behind a URL, the engine's own
  catalogue of models served on your machine with llama.cpp, and another Leash
  program.
- [Variants, fallbacks and agent values](ch05-03-variants.md) covers agents
  written `from` others, several agents in one workflow, handing a failed task
  up to a stronger model with `escalate to`, and agents passed around as
  values.

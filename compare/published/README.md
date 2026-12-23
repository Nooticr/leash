# Thirty-four published workflows, written by readers of the book

The other pages of this folder were written by whoever knows Leash best. This one asks what
somebody else can do with it. AI agents that had never seen Leash were given the book, the
compiler and the pages where other projects show their workflows, and told to read nothing
of this repository. They chose the workflows, the most demanding ones by instruction, wrote each
with its tests, tried to break what they had written, and said for each:

- **full**: it does all that the page's workflow does;
- **partly**: it runs, and something of the original is missing;
- **not possible**.

These are their words, and not ours. No verdict was changed after something was mended.

| | Workflows | Full | Partly | Not possible | Refused by the compiler on the way |
|---|---|---|---|---|---|
| First readers, three of them | 24 | 7 | 17 | 0 | 41 times |
| Another reader, after the repairs, on ten of those seventeen | 10 | 5 | 5 | 0 | 21 times |

Their 201 tests are played by this project's own (`tests/published.rs`).

## What each found

"Missing" is what the reader said was missing on the day. **Since** says where it stands now;
where nothing is said, it is still so. What was added after the second round has not been
judged by anybody else.

| Workflow | First | Second | Missing |
|---|---|---|---|
| [Saga](https://docs.temporal.io/design-patterns/saga-pattern) (Temporal): [first](first/temporal-saga/main.leash), [second](second/temporal-saga/main.leash) | partly | **full** | A cancelled run could not take back what it had done. **Since:** `undo` |
| [Entity workflow](https://docs.temporal.io/design-patterns/entity-workflow) (Temporal): [first](first/temporal-entity/main.leash), [second](second/temporal-entity/main.leash) | partly | partly | A run could not begin afresh and go on for years (**since:** `begin again`). A query waits behind a slow command; a command to a deleted account waits its twenty seconds for the answer that will not come |
| [Event accumulator](https://docs.temporal.io/design-patterns/event-accumulator) (Temporal): [first](first/temporal-accumulator/main.leash), [second](second/temporal-accumulator/main.leash) | partly | **full** | As above, `begin again` |
| [Sliding window](https://docs.temporal.io/design-patterns/sliding-window) (Temporal): [first](first/temporal-sliding-window/main.leash), [second](second/temporal-sliding-window/main.leash) | partly | **full** | As above; and a window whose size is an input. **Since:** `parallel n` |
| [Human in the loop](https://www.inngest.com/docs/durable-execution/durable-agents/human-in-the-loop) (Inngest): [first](first/inngest-approval-loop/main.leash), [second](second/inngest-approval-loop/main.leash) | partly | **full** | The program could not read how many turns were taken |
| [Sub-agents](https://www.inngest.com/docs/durable-execution/durable-agents/sub-agent-delegation) (Inngest): [first](first/inngest-sub-agents/main.leash), [second](second/inngest-sub-agents/main.leash) | partly | partly | The model had to copy the callback address (**since:** `tools: [delegate(callback: asked.callback)]`). A result could not go to an address given with the request (**since:** `post "{to}"`) |
| [Fault tolerance](https://docs.langchain.com/oss/python/langgraph/fault-tolerance) (LangGraph): [first](first/langgraph-fault-tolerance/main.leash), [second](second/langgraph-fault-tolerance/main.leash) | partly | partly | No true number of attempts (**since:** `tries`); a race waited for a slow call it had lost (**since:** not for one that only reads). No idle timeout or heartbeat, no retry chosen by a condition of the program's own, no time limit for one item of a loop |
| [Dreaming](https://docs.langchain.com/langsmith/python/managed-agents-dreaming) (LangSmith): [first](first/langsmith-dreaming/main.leash), [second](second/langsmith-dreaming/main.leash) | partly | partly | One nightly hour for everybody. A message that comes while memory is being put in order waits |
| [Tool approval](https://openai.github.io/openai-agents-python/human_in_the_loop/) (OpenAI Agents SDK): [first](first/openai-tool-approval/main.leash), [second](second/openai-tool-approval/main.leash) | partly | partly | A no ended the task, and calls were shown one at a time (**since:** `refused skip`, both). "Always yes" is for the whole program and not for one run |
| [Work in the background of a conversation](https://docs.crewai.com/v1.15.54/en/guides/flows/conversational-flows) (CrewAI): [first](first/crewai-background-jobs/main.leash), [second](second/crewai-background-jobs/main.leash) | partly | **full** | A race lost signals: a fault, mended |
| [Flight booking](https://pydantic.dev/docs/ai/examples/complex-workflows/flight-booking/) (Pydantic AI): [first](first/pydantic-flight-booking/main.leash) | **full** | | |
| [Guardrails](https://openai.github.io/openai-agents-python/guardrails/) (OpenAI Agents SDK): [first](first/openai-guardrails/main.leash) | **full** | | |
| [Feedback in a person's own words](https://docs.crewai.com/v1.15.54/en/learn/human-feedback-in-flows) (CrewAI): [first](first/crewai-human-feedback/main.leash) | **full** | | |
| [Handoffs, one desk with three hats](https://docs.langchain.com/oss/python/langchain/multi-agent/handoffs-customer-support) (LangChain): [first](first/langchain-handoffs/main.leash) | **full** | | |
| [Personal assistant](https://docs.langchain.com/oss/python/langchain/multi-agent/subagents-personal-assistant) (LangChain): [first](first/langchain-personal-assistant/main.leash) | **full** | | |
| [Dynamic sub-agents, a tournament](https://docs.langchain.com/oss/python/deepagents/dynamic-subagents) (LangChain): [first](first/langchain-dynamic-subagents/main.leash) | **full** | | |
| [Stale issues](https://n8n.io/workflows/2468) (n8n): [first](first/n8n-stale-issues/main.leash) | **full** | | |
| [Watch agent](https://docs.langchain.com/langsmith/python/managed-agents-watch-mode) (LangSmith): [first](first/langsmith-watch-agent/main.leash) | partly | | Its check-in tools became fields of a result |
| [Asynchronous sub-agents](https://docs.langchain.com/oss/python/deepagents/async-subagents) (LangChain): [first](first/langchain-async-subagents/main.leash) | partly | | New instructions interrupt the sub-agent, and cannot wait for it to be done; no status for one that ran out of time |
| [Time travel](https://docs.langchain.com/oss/python/langgraph/use-time-travel) (LangGraph): [first](first/langgraph-time-travel/main.leash) | partly | | It is done from the command line (`leash fork`), and not from a program |
| [Slack lead qualifier](https://pydantic.dev/docs/ai/examples/slack-lead-qualifier/) (Pydantic AI): [first](first/pydantic-slack-lead/main.leash) | partly | | The path `/` was refused (**since:** taken). A second analysis of one address keeps the first |
| [Cancel and resume a stream](https://pydantic.dev/docs/ai/examples/streaming/cancellation/) (Pydantic AI): [first](first/pydantic-cancel-resume/main.leash) | partly | | What a model had written when it was stopped is lost |
| [Handoffs](https://openai.github.io/openai-agents-python/handoffs/) (OpenAI Agents SDK): [first](first/openai-handoffs/main.leash) | partly | | The next agent does not see the tool calls of the one before |
| [Deep research](https://n8n.io/workflows/2878) (n8n): [first](first/n8n-deep-research/main.leash) | partly | | No pages with a form to fill in |

## What it was worth

The readers found more faults than missing words, and the worst were ones that the project's
own tests had passed over. A workflow offered to an agent as a tool, which failed, was begun
again each time its run was taken up, and charged a card twice. Untrusted text lost its mark
through some methods. A race threw away signals. Under a lock, a run decided on what it had
read before it had the lock. The [changelog](../../CHANGELOG.md) has them all.

Counted as code, without tests, comments or blank lines, in the second round, beside the
Python of the same page: the saga takes 30 lines against 26, the entity 72 against 63, the accumulator 68
against 44, the sliding window 45 against 66. Leash is no shorter for these. What its lines
have besides is a run that goes on after a crash, and a check before it starts.

## What this does not say

- **The readers are AI agents, and not people.** They read a long book without tiring, which
  few people do. What a person makes of the language is not known from this.
- **No real model was asked**, and no real service. The tests say what the models answer; the
  programs of the second round, and some of the first, were also run against servers put up
  for it on the same machine, and killed in the middle of a run.
- **The pages are those of seven projects.** They show what these find worth showing.
- One line of one program was taken out since: `first/openai-guardrails` sent itself a
  signal in a test, to get round a fault that is mended. Otherwise only the layout is
  changed (`leash fmt`).

## Play them again

```bash
leash test compare/published/second/temporal-saga
```

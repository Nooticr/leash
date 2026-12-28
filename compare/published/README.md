# Published workflows, written by readers of the book

The other pages of this folder were written by whoever knows Leash best. This one asks what
somebody else can do with it. In twenty-five rounds, AI agents that had never seen Leash were given the book, the
compiler and the pages where other projects show their workflows, and told to read nothing
of this repository. What they found missing or broken was then repaired, and the next round began with others.
Here are the 170 programs they wrote, of 125 workflows, with their verdicts, and the 1,011 in which forty-eight others wrote the patterns of published catalogues and tried what is new.

**In short.** All 170 run, and none of the workflows was out of reach as a whole. Few are the original in everything: of what
somebody outside can notice, the last round found 89% the same or as good as the same, on pages nobody had tried and after a second reader
of six of the twelve, and called one thing in 279 not possible. For the six that were read twice it is 82%, and that is the figure to go by.
Of the 152 patterns of the Workflow Patterns Initiative, the last to rate each found 150 with direct support and 2 with partial support. Of the 52 that Google Cloud, Microsoft, AWS and Camunda
publish, 51 and 1; all 55 of the Enterprise Integration Patterns have it. None of these is without any. **What other languages of this kind have is another matter:** of the 39 things in the
Open Workflow Specification, the last to rate each found every one met in full, and so with the 31 in the Amazon States Language; of the 35 in the Open Agent Specification, 31 are in full and 4 in part. None is missing altogether.
Some of it was added since, and that has not been rated by anybody.

## The first and the second round

The readers chose the workflows, the most demanding ones by instruction, wrote each
with its tests, tried to break what they had written, and said for each:

- **full**: it does all that the page's workflow does;
- **partly**: it runs, and something of the original is missing;
- **not possible**.

These are their words, and not ours. No verdict was changed after something was mended.

| | Workflows | Full | Partly | Not possible | Refused by the compiler on the way |
|---|---|---|---|---|---|
| First readers, three of them | 24 | 7 | 17 | 0 | 41 times |
| Another reader, after the repairs, on ten of those seventeen | 10 | 5 | 5 | 0 | 21 times |

The tests of all these rounds are played by this project's own (`tests/published.rs`).

### What each found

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

## The third and the fourth round

After more repairs, readers who had seen none of this wrote those that had been partly
written once more, and in the fourth round eight that nobody had tried, chosen by them for
being hard. They were asked to be strict: **full** only "if nothing that the page's workflow does is missing or
bent". What they reached by another road counts against it here, even where nobody outside
would notice.

| | Workflows | Full | Partly | Not possible |
|---|---|---|---|---|
| Third round, two readers | 8 | 0 | 8 | 0 |
| Fourth round, four readers | 20 | 1 | 19 | 0 |

| Workflow | Third | Fourth | Missing in the last of them |
|---|---|---|---|
| [Entity workflow](https://docs.temporal.io/design-patterns/entity-workflow) (Temporal): [third](third/temporal-entity/main.leash), [fourth](fourth/temporal-entity/main.leash) | partly | partly | It began afresh after a number of rounds fixed beforehand (**since:** `events()`). A command that is answered is a workflow of its own, with signals |
| [Fault tolerance](https://docs.langchain.com/oss/python/langgraph/fault-tolerance) (LangGraph): [third](third/langgraph-fault-tolerance/main.leash), [fourth](fourth/langgraph-fault-tolerance/main.leash) | partly | partly | A wait that grows by another factor than two (**since:** `backoff 2s by 3`), the number of the attempt (**since:** `work(x).attempts`), an idle limit (**since:** `quiet:`). A step does not send heartbeats itself, nor reads that its server is stopping |
| [Time travel](https://docs.langchain.com/oss/python/langgraph/use-time-travel) (LangGraph): [third](third/langgraph-time-travel/main.leash), [fourth](fourth/langgraph-time-travel/main.leash) | partly | partly | Nothing went past a step that had not ended (**since:** `leash fork --set` of that step). What is gathered is replaced, not added to |
| [Cancel and resume a stream](https://pydantic.dev/docs/ai/examples/streaming/cancellation/) (Pydantic AI): [third](third/pydantic-cancel-resume/main.leash), [fourth](fourth/pydantic-cancel-resume/main.leash) | partly | partly | No program at a terminal (**since:** `leash run --stream yes`, Esc). Tool calls that were cut are not in the history the next turn reads |
| [Sub-agents](https://www.inngest.com/docs/durable-execution/durable-agents/sub-agent-delegation) (Inngest): [third](third/inngest-sub-agents/main.leash), [fourth](fourth/inngest-sub-agents/main.leash) | partly | partly | The number of turns could not be read (**since:** `work(x).turns`); a parent did not go on without a part that failed (**since:** `run … { on fail { skip } }`) |
| [Tool approval](https://openai.github.io/openai-agents-python/human_in_the_loop/) (OpenAI Agents SDK): [third](third/openai-tool-approval/main.leash), [fourth](fourth/openai-tool-approval/main.leash) | partly | partly | A call that had its yes waited for the others to be decided (**since:** each goes when it has its own). The engine adds words of its own to a refusal |
| [Handoffs](https://openai.github.io/openai-agents-python/handoffs/) (OpenAI Agents SDK): [third](third/openai-handoffs/main.leash), [fourth](fourth/openai-handoffs/main.leash) | partly | partly | By another road only: a handoff is a form of the result, and not a tool called `transfer_to_refunds`; what tools answered comes to the next agent as text |
| [Deep research](https://n8n.io/workflows/2878) (n8n): [third](third/n8n-deep-research/main.leash), [fourth](fourth/n8n-deep-research/main.leash) | partly | partly | No sliders, no form in two steps, no words of one's own on a button. Markdown to HTML took 35 lines (**since:** `to_html`) |
| [Dreaming](https://docs.langchain.com/langsmith/python/managed-agents-dreaming) (LangSmith): [fourth](fourth/langsmith-dreaming/main.leash) |  | **full** |  |
| [Watch agent](https://docs.langchain.com/langsmith/python/managed-agents-watch-mode) (LangSmith): [fourth](fourth/langsmith-watch-agent/main.leash) |  | partly | The check-ins to come of every conversation stand in one note, of 64 KB at most; one comes up to ten seconds late |
| [Asynchronous sub-agents](https://docs.langchain.com/oss/python/deepagents/async-subagents) (LangChain): [fourth](fourth/langchain-async-subagents/main.leash) |  | partly | A model that would not answer was asked twelve times (**since:** `declined`); no headers for a remote agent (**since:** `headers`). LangGraph's own Agent Protocol is not spoken |
| [Slack lead qualifier](https://pydantic.dev/docs/ai/examples/slack-lead-qualifier/) (Pydantic AI): [fourth](fourth/pydantic-slack-lead/main.leash) |  | partly | No request without a signature, no 422, no page at `/` (**since:** `route`); no trace with its prompts while it runs (**since:** `leash serve --trace`). No web search comes with the language: it is a tool to declare |
| [Voice agent](https://docs.langchain.com/oss/python/langchain/voice-agent) (LangChain): [fourth](fourth/langchain-voice-agent/main.leash) | – | partly | No sound goes in or out while it is being said |
| [Handoff from a realtime call](https://pydantic.dev/docs/ai/examples/realtime/realtime-handoff/) (Pydantic AI): [fourth](fourth/pydantic-realtime-handoff/main.leash) | – | partly | As above: no realtime model |
| [Simulation agent](https://docs.temporal.io/ai/cookbook/durable-simulation-agent-nvidia-python) (Temporal): [fourth](fourth/temporal-simulation-agent/main.leash) | – | partly | The reader left out the queue for graphics cards and the bundle of evidence |
| [Delayed callback](https://docs.temporal.io/design-patterns/delayed-callback) (Temporal): [fourth](fourth/temporal-delayed-callback/main.leash) | – | partly | A caller's JSON could not be sent on as it was (**since:** `body payload`). Signals sent at the same moment were lost: a fault, mended |
| [MapReduce tree](https://docs.temporal.io/design-patterns/mapreduce-tree) (Temporal): [fourth](fourth/temporal-mapreduce-tree/main.leash) | – | partly | A workflow could not run itself (**since:** `depth`) |
| [Interview by forms](https://n8n.io/workflows/2566) (n8n): [fourth](fourth/n8n-interview-forms/main.leash) | – | partly | No address with an input in it, no page of the program's own (**since:** `route`). No words of one's own on a button |
| [Checkpoints](https://docs.crewai.com/en/concepts/checkpointing) (CrewAI): [fourth](fourth/crewai-checkpointing/main.leash) | – | partly | No agent whose words are not kept (**since:** `record: result`), nor only the newest runs (**since:** `keep journals last 1000`) |
| [Lead and specialists](https://www.inngest.com/docs/labs/agents/recipes/agent-teams) (Inngest): [fourth](fourth/inngest-agent-teams/main.leash) | – | partly | The specialists are those the program lists: none is found by itself in the other apps |

## The fifth round and those after it: page by page, thing by thing

"Partly" says little: it is the same word for a missing button and for a missing step. From the fifth round on, each reader
first wrote down, from the page alone and before any Leash, everything the original does that **somebody outside its
code can notice**: who uses it, who calls it, the services it calls, who operates it. Then they wrote the program, and
said of each of those things whether it is

- the **same**;
- the same by **another road**: written otherwise, and nobody outside would notice;
- **different**: it is done, and somebody would notice;
- **left out**: it can be done, and the reader did not;
- **not possible**.

The pages were not chosen: they were drawn at random, by a number written down beforehand, from the workflows the seven
projects publish. In the seventh round, only from the 122 that no reader had tried before, in the eighth from the 106 that were left, in the ninth
from 90, in the tenth from 73, and in the twelfth from 61. One page of the ninth and one of the twelfth were no longer there (404), and the next number took their place.
(The eleventh round judged the tenth's programs again, and wrote none.)

| | Workflows | Things | Same | Same or by another road | Not possible |
|---|---|---|---|---|---|
| Fifth, as the readers gave them | 20 | 434 | 68% | 82% | 14 |
| Fifth, after a second reader | 20 | 447 | 62% | 75% | 13 |
| Sixth, as the readers gave them | 16 | 368 | 79% | 93% | 2 |
| Seventh, as the readers gave them | 16 | 345 | 69% | 80% | 8 |
| Eighth, as the readers gave them | 16 | 362 | 74% | 88% | 2 |
| Eighth, after a second reader | 16 | 378 | 70% | 81% | 2 |
| Ninth, as the readers gave them | 16 | 328 | 75% | 91% | 3 |
| Ninth, after a second reader | 16 | 342 | 68% | 85% | 4 |
| Tenth, as the readers gave them | 12 | 245 | 76% | 90% | 1 |
| Tenth, after a second reader | 12 | 263 | 71% | 82% | 1 |
| Twelfth, as the readers gave them | 12 | 265 | 90% | 96% | 1 |
| Twelfth, after a second reader | 12 | 279 | 85% | 89% | 1 |

**These figures are kinder than the truth.** In the fifth round, ten of the twenty programs were read again by somebody who
had not written them. The second readers found 13 things that the first had not listed, 25 verdicts that were too kind and one that was
too harsh, and the share fell from 82% to 75% with half of the programs read. In the eighth, six of the sixteen were read again: 16 things that were not listed,
17 verdicts too kind, 3 too harsh, and for these six the share fell from 92% to 77%. Most of the 17 were the program's doing (a check that the page does not have,
a wait with an end), and not something that Leash could not say; but the program is what somebody meets. In the ninth, eight were read again: 14 things not listed, 17 verdicts too
kind (two of them only the same where it is another road), 3 too harsh, and for these eight the share fell from 91% to 81%. In the tenth, six were read again: 18 things not listed, 16 verdicts too kind,
2 too harsh, and for these six the share fell from 89% to 75%. In the twelfth, six were read again: 14 things not listed, 10 verdicts too kind,
none too harsh, and for these six the share fell from 95% to 82%. The sixth and the seventh were not read a second time.
**Nor do the rounds make a curve**: the sixth had pages that earlier rounds had led to repairs for, and those after it had none
of those. It is these five that say what a page nobody has looked at will find.

### The fifth

A star marks a program that was read a second time; its figures are the second reader's.

| Workflow | Same | Another road | Different | Left out | Cannot | What somebody would notice |
|---|---|---|---|---|---|---|
| [Entity workflow](https://docs.temporal.io/design-patterns/entity-workflow) (Temporal): [program](fifth/temporal-entity/main.leash) | 21 | 3 | 1 | · | · | A question that fell in the moment one run hands over to the next was told that nobody was there (**since:** it is there throughout) |
| [Updatable timer](https://docs.temporal.io/design-patterns/updatable-timer) (Temporal): [program](fifth/temporal-updatable-timer/main.leash) | 19 | · | · | · | · |  |
| [Pick first](https://docs.temporal.io/design-patterns/pick-first) (Temporal): [program](fifth/temporal-pick-first/main.leash)\* | 7 | 1 | 7 | · | · | What lost the race worked on at its service (**since:** its connection is closed). A refusal (422) counts at once, where Temporal tries every failure again |
| [Polling](https://docs.temporal.io/design-patterns/polling) (Temporal): [program](fifth/temporal-polling/main.leash) | 16 | 3 | 3 | · | · | Another server takes a dead one's runs over after 20 seconds and not 2. Each poll leaves lines in the journal |
| [Fairness](https://docs.temporal.io/design-patterns/fairness) (Temporal): [program](fifth/temporal-fairness/main.leash)\* | 11 | 2 | 3 | 3 | · | A cap for one key is on how many are done at once, not on how many are begun in a time |
| [MapReduce tree](https://docs.temporal.io/design-patterns/mapreduce-tree) (Temporal): [program](fifth/temporal-mapreduce-tree/main.leash)\* | 12 | 1 | 6 | · | · | A part of the tree was no run of its own (**since:** `spawn` of the workflow itself, with `depth`) |
| [Delayed callback](https://docs.temporal.io/design-patterns/delayed-callback) (Temporal): [program](fifth/temporal-delayed-callback/main.leash)\* | 15 | 4 | 4 | · | · | Only an `https://` address is called back, unless the policy names the host |
| [Claim check](https://docs.temporal.io/ai/cookbook/claim-check-pattern-python) (Temporal): [program](fifth/temporal-claim-check/main.leash) | 15 | 3 | 7 | · | · | Each step that needs the text fetches it by its key; nothing does it unseen. The page of a run shows the key |
| [Coding agent](https://www.inngest.com/docs/labs/agents/recipes/coding-agent) (Inngest): [program](fifth/inngest-coding-agent/main.leash)\* | 13 | 2 | 7 | · | · | The code has no network and saw no `.git` (**since:** it reads the history). One folder for all runs (**since:** `folder:`) |
| [Lead and specialists](https://www.inngest.com/docs/labs/agents/recipes/agent-teams) (Inngest): [program](fifth/inngest-agent-teams/main.leash)\* | 10 | 4 | 7 | 1 | · | Tools had other names for the model, `workflow_list_agents` (**since:** their own). Agents of other apps are found by their address, not by what they do |
| [Batching](https://www.inngest.com/docs/durable-execution/flow-control/batching) (Inngest): [program](fifth/inngest-batching/main.leash) | 11 | 5 | 2 | · | · | The fifth event was written up to 2 seconds late: a fault, mended |
| [Sub-agents](https://www.inngest.com/docs/durable-execution/durable-agents/sub-agent-delegation) (Inngest): [program](fifth/inngest-sub-agents/main.leash) | 20 | 3 | 5 | · | · | An answer in plain words was refused (**since:** taken). An input could not be named `task` (**since:** it can) |
| [Voice agent](https://docs.langchain.com/oss/python/langchain/voice-agent) (LangChain): [program](fifth/langchain-voice-agent/main.leash) | 6 | 3 | 7 | 1 | 6 | No sound goes in or out while it is being said: a recording comes in, and an answer goes out, whole. (**Since:** each sentence can be spoken while the next is written, `as it comes`) |
| [Rubric](https://docs.langchain.com/oss/python/deepagents/rubric) (LangChain): [program](fifth/langchain-rubric/main.leash)\* | 16 | 6 | 7 | · | · | A second message to a conversation at work is refused with a 409. What the judge said is not in the conversation |
| [Functional API](https://docs.langchain.com/oss/python/langgraph/functional-api) (LangGraph): [program](fifth/langgraph-functional-api/main.leash) | 13 | 5 | 4 | · | · | `null` was no answer (**since:** it is). A run that failed goes on as another run |
| [Agentic RAG](https://docs.langchain.com/oss/python/langgraph/agentic-rag) (LangGraph): [program](fifth/langgraph-agentic-rag/main.leash)\* | 11 | 3 | 9 | · | 1 | Texts are cut by words and not by tokens; what is indexed is indexed again by the next run. A missing key was not asked for (**since:** it is) |
| [Watch agent](https://docs.langchain.com/langsmith/python/managed-agents-watch-mode) (LangSmith): [program](fifth/langsmith-watch-agent/main.leash) | 19 | 3 | 2 | · | · | A message that nobody follows up leaves a run in the list |
| [Slack lead qualifier](https://pydantic.dev/docs/ai/examples/slack-lead-qualifier/) (Pydantic AI): [program](fifth/pydantic-slack-lead/main.leash)\* | 19 | 4 | 5 | · | 1 | The model reads the values twice, in the goal and beside it (**since:** `prompt:`). The prompt cache cannot be set, it is the engine's to ask for |
| [Stream whales](https://pydantic.dev/docs/ai/examples/streaming/stream-whales/) (Pydantic AI): [program](fifth/pydantic-stream-whales/main.leash)\* | 9 | 3 | 4 | · | 5 | The table is there when it is whole, not row after row (**since:** a loop over its rows, `as it comes`; a line said is not redrawn) |
| [Data analyst](https://pydantic.dev/docs/ai/examples/data-analytics/data-analyst/) (Pydantic AI): [program](fifth/pydantic-data-analyst/main.leash) | 12 | 3 | 3 | · | · | DuckDB draws the tables the model reads, and not Pandas |
| **20 workflows, 447 things** | **275** | **61** | **93** | **5** | **13** | |

### The sixth

| Workflow | Same | Another road | Different | Left out | Cannot | What somebody would notice |
|---|---|---|---|---|---|---|
| [Updatable timer](https://docs.temporal.io/design-patterns/updatable-timer) (Temporal): [program](sixth/temporal-updatable-timer/main.leash) | 21 | · | · | · | · |  |
| [Simulation agent](https://docs.temporal.io/ai/cookbook/durable-simulation-agent-nvidia-python) (Temporal): [program](sixth/temporal-simulation-agent/main.leash) | 25 | 4 | 2 | 1 | · | A decision that was none ("maybe") was taken and asked for again (**since:** refused to whoever gives it). The model is named in the program or by a flag, not by a variable |
| [Email sequence](https://www.inngest.com/docs/examples/email-sequence) (Inngest): [program](sixth/inngest-email-sequence/main.leash) | 15 | 3 | · | · | · |  |
| [Deferred scoring](https://www.inngest.com/docs/agent-evals/deferred-scoring) (Inngest): [program](sixth/inngest-deferred-scoring/main.leash) | 18 | 5 | 1 | · | · | Feedback that comes early is kept, where the original misses it. The throttle was left out |
| [SQL agent](https://docs.langchain.com/oss/python/langchain/sql-agent) (LangChain): [program](sixth/langchain-sql-agent/main.leash) | 22 | 5 | 2 | · | · | The model reads the checked query beside its own, and not in its place |
| [Router](https://docs.langchain.com/oss/python/langchain/multi-agent/router-knowledge-base) (LangChain): [program](sixth/langchain-router/main.leash) | 25 | 1 | 1 | · | · | What the tools answered at an earlier turn is not sent again |
| [Functional API](https://docs.langchain.com/oss/python/langgraph/functional-api) (LangGraph): [program](sixth/langgraph-functional-api/main.leash) | 20 | 4 | 1 | · | · | A run that failed goes on as another run |
| [Agentic RAG](https://docs.langchain.com/oss/python/langgraph/agentic-rag) (LangGraph): [program](sixth/langgraph-agentic-rag/main.leash) | 16 | 4 | 3 | · | · | As in the fifth round. An index kept in a file was cut at 200,000 characters: a fault, mended |
| [Watch agent](https://docs.langchain.com/langsmith/python/managed-agents-watch-mode) (LangSmith): [program](sixth/langsmith-watch-agent/main.leash) | 18 | 4 | · | · | · |  |
| [Heartbeat](https://docs.langchain.com/langsmith/python/managed-agents-heartbeats) (LangSmith): [program](sixth/langsmith-heartbeat/main.leash) | 17 | 4 | 1 | · | · | A service has one key for the program, not one for each person |
| [Bank support](https://pydantic.dev/docs/ai/examples/conversational-agents/bank-support/) (Pydantic AI): [program](sixth/pydantic-bank-support/main.leash) | 12 | 3 | 1 | · | · | The model is changed by a flag, not by a variable |
| [Handoff from a realtime call](https://pydantic.dev/docs/ai/examples/realtime/realtime-handoff/) (Pydantic AI): [program](sixth/pydantic-realtime-handoff/main.leash) | 10 | 3 | 2 | · | 1 | No realtime model: each thing said comes as a whole recording |
| [Hierarchical crew](https://docs.crewai.com/en/learn/hierarchical-process) (CrewAI): [program](sixth/crewai-hierarchical-crew/main.leash) | 12 | 3 | 3 | · | · | A limit on requests ended the run (**since:** `else wait`). At its last turn an agent lost all it had (**since:** it hands in what it has) |
| [LinkedIn posts, approved by e-mail](https://n8n.io/workflows/4005) (n8n): [program](sixth/n8n-linkedin-approval/main.leash) | 16 | 3 | 1 | · | · | A picture went out by `curl` (**since:** an `api` tool sends files) |
| [Interview by forms](https://n8n.io/workflows/2566) (n8n): [program](sixth/n8n-ai-interview/main.leash) | 17 | 4 | 1 | · | 1 | A page could not tell a robot by its `User-Agent` (**since:** `headers`) |
| [Prospects on WhatsApp](https://n8n.io/workflows/5449) (n8n): [program](sixth/n8n-cold-calling/main.leash) | 26 | 3 | 3 | · | · | Text files are cut in pieces by the program itself. What was answered does not change whom it looks for |
| **16 workflows, 368 things** | **290** | **53** | **22** | **1** | **2** | |

### The seventh

| Workflow | Same | Another road | Different | Left out | Cannot | What somebody would notice |
|---|---|---|---|---|---|---|
| [Issue triage](https://www.inngest.com/docs/labs/agents/recipes/issue-triage) (Inngest): [program](seventh/inngest-issue-triage/main.leash) | 17 | 1 | 2 | · | 1 | `Accept: application/vnd.github+json` was refused (**since:** it is sent). An error of GitHub's is told in the engine's words |
| [SQL from a question](https://pydantic.dev/docs/ai/examples/data-analytics/sql-gen/) (Pydantic AI): [program](seventh/pydantic-sql-gen/main.leash) | 13 | 2 | 4 | · | 1 | `leash run . "find me errors"` was no request (**since:** it is). The cache of the prompt cannot be asked for with an OpenAI model |
| [Hard rules around a model](https://docs.temporal.io/ai/cookbook/guardrails-hard-rules-python) (Temporal): [program](seventh/temporal-guardrails/main.leash) | 16 | 2 | 3 | · | · | Three attempts were up to twelve requests (**since:** `tries:` on an agent). A piece of work handed in while the server is down is refused, and not kept |
| [Weather over MCP](https://docs.temporal.io/ai/cookbook/hello-world-durable-mcp-server) (Temporal): [program](seventh/temporal-weather-mcp/main.leash) | 17 | · | 6 | · | · | The server was called `leash`, and a tool answered with a run as JSON (**since:** its own name, and the result). `run_look`, `run_answer` and `run_cancel` are listed beside the two tools |
| [Reviewer of pull requests](https://www.inngest.com/docs/labs/agents/recipes/pr-reviewer) (Inngest): [program](seventh/inngest-pr-reviewer/main.leash) | 17 | · | 6 | · | · | The token could not be given to a program of the machine (**since:** `env:`). What the agent runs has no network. A session keeps what was said, not the commands |
| [Chat in a page](https://pydantic.dev/docs/ai/examples/conversational-agents/chat-app/) (Pydantic AI): [program](seventh/pydantic-chat-app/main.leash) | 9 | 3 | 10 | · | 4 | No script ran in a page, and no form in parts was read (**since:** `scripts:`, both). Half an answer was kept as whole: a fault, mended. A `route` answers once it is done, and does not stream: an `expose` does (**since:** `streams` on a `route`) |
| [Pictures by a form](https://n8n.io/workflows/2417) (n8n): [program](seventh/n8n-flux-image/main.leash) | 15 | 2 | 2 | · | · | The number of a picture begins again when the folder of runs is lost |
| [Content writer](https://docs.langchain.com/oss/python/deepagents/content-builder) (LangChain): [program](seventh/langchain-content-builder/main.leash) | 14 | 3 | 9 | · | · | The model is written in the program (**since:** `model: A_VARIABLE`). The page made for a workflow holds one exchange, and not a conversation. The sub-agent stands in the program, not in a YAML file |
| [Summary with retrieval](https://www.inngest.com/docs/examples/ai-agents-and-rag) (Inngest): [program](seventh/inngest-summarize-content/main.leash) | 10 | 3 | 3 | · | · | Names have `_` where the original has `-` |
| [Long-term memory](https://docs.langchain.com/oss/python/langchain/long-term-memory) (LangChain): [program](seventh/langchain-long-term-memory/main.leash) | 13 | 2 | 3 | · | 1 | A program could not write, search or filter a memory without a model, and kept it in one note of 64 KB (**since:** `recall`, `remember`, `where`). What is remembered is kept in the folder of runs, and in no database of one's own |
| [An agent at a browser](https://docs.langchain.com/langsmith/python/managed-agents-browser-use) (LangChain): [program](seventh/langchain-browser-use/main.leash) | 16 | 5 | 3 | · | · | An endpoint has one key for all: who the person is, the application says |
| [Roast of a landing page](https://n8n.io/workflows/3100) (n8n): [program](seventh/n8n-landing-roast/main.leash) | 10 | 2 | 3 | · | · | Only `https://` was read, no redirect was followed, and letters other than UTF-8 were broken (**since:** all three). Each page shown is a run in the list |
| [A person decides](https://docs.langchain.com/oss/python/langchain/human-in-the-loop) (LangChain): [program](seventh/langchain-human-in-the-loop/main.leash) | 25 | 3 | 1 | · | · | What an agent had done in a run that was stopped is not in the next one's conversation |
| [Assistant on WhatsApp](https://n8n.io/workflows/2466) (n8n): [program](seventh/n8n-whatsapp-bot/main.leash) | 18 | 3 | · | · | 1 | Meta's first `GET` was not answered (**since:** `verify:`) |
| [Durable agent](https://docs.temporal.io/ai/cookbook/openai-agents-sdk-python) (Temporal): [program](seventh/temporal-durable-agent/main.leash) | 11 | 5 | 4 | · | · | A model has no limit of time for one answer, only for its silence. An attempt that is made again asks the model from the beginning (**since:** `timeout:` on an agent, and a retry goes on from the turn that was lost) |
| [Files on one host](https://docs.temporal.io/design-patterns/worker-specific-taskqueue) (Temporal): [program](seventh/temporal-same-host-files/main.leash) | 17 | 3 | 1 | · | · | A host that is down costs an attempt before another is asked |
| **16 workflows, 345 things** | **238** | **39** | **60** | **0** | **8** | |

### The eighth

A star marks a program that was read a second time; its figures are the second reader's.

| Workflow | Same | Another road | Different | Left out | Cannot | What somebody would notice |
|---|---|---|---|---|---|---|
| [Token streaming](https://www.inngest.com/docs/patterns/durable/durable-token-streaming) (Inngest): [program](eighth/inngest-token-streaming/main.leash) | 18 | 5 | 7 | · | 2 | A browser could not be given a short-lived key to its stream, and a door did not show a run that the program had begun (**since:** a pass). Calls of one turn were made one after another (**since:** side by side). Nothing marks the end of a turn |
| [Flash sales](https://www.inngest.com/docs/patterns/flow/flash-sales-and-bursty-workflows) (Inngest): [program](eighth/inngest-flash-sales/main.leash) | 22 | 2 | · | · | · |  |
| [Chatbot that searches the web](https://n8n.io/workflows/1959) (n8n): [program](eighth/n8n-search-chatbot/main.leash) | 12 | 2 | 3 | · | · | A key could go in a header only, and an input had no name and no description of its own for the model (**since:** all three) |
| [Chat pages over AG-UI](https://pydantic.dev/docs/ai/examples/ag-ui/) (Pydantic AI): [program](eighth/pydantic-ag-ui/main.leash)\* | 19 | 1 | 13 | 1 | · | The events were Leash's own, which a page written for AG-UI does not read (**since:** `ag_ui: yes`). A page cannot bring tools of its own. Twelve turns are the most, unless the program says more. A check that fails twice ends the run |
| [Custom workflow](https://docs.langchain.com/oss/python/langchain/multi-agent/custom-workflow) (LangChain): [program](eighth/langchain-custom-workflow/main.leash) | 14 | · | 2 | · | · | A record was embedded whole, its key too, and again by each process (**since:** `recall … of`, and vectors are kept) |
| [Deep agent](https://docs.langchain.com/oss/python/langchain/deep-agent-from-scratch) (LangChain): [program](eighth/langchain-deep-agent/main.leash) | 14 | 2 | 6 | · | · | No sandbox on another machine, and nothing can be installed in the one there is. The keys of eight models were needed to use one (**since:** the one used). A conversation is cut by its turns, not by its size |
| [Life manager on Telegram](https://n8n.io/workflows/8237) (n8n): [program](eighth/n8n-voice-assistant/main.leash)\* | 21 | · | 2 | · | · | The webhook was made known by hand (**since:** a run as the server starts). A service that answers 500 is asked six times (`tries: 1` asks once) |
| [Priorities](https://docs.temporal.io/design-patterns/priority-task-queues) (Temporal): [program](eighth/temporal-priority/main.leash)\* | 15 | 2 | 3 | · | · | A priority out of range was given a run that failed (**since:** refused at the door, in the program's words). No figure for each level (**since:** there is). A step waits 30 days, not for ever |
| [A first model](https://pydantic.dev/docs/ai/examples/getting-started/pydantic-model/) (Pydantic AI): [program](eighth/pydantic-first-model/main.leash) | 9 | 2 | 2 | · | · | The keys of three providers, for one (**since:** one). The tokens could not be read by the program (**since:** `work(x).tokens_in`) |
| [Errors not to try again](https://docs.temporal.io/design-patterns/non-retryable-errors) (Temporal): [program](eighth/temporal-non-retryable-errors/main.leash)\* | 12 | 4 | 6 | · | · | A 400, 401, 403 or 409 is not tried again, where the original tries it. A 200 without its number was read as a refusal (**since:** `-> HttpReply` keeps the status). An order's number has a form that the original does not ask for |
| [Deep research](https://docs.langchain.com/oss/python/deepagents/deep-research) (LangChain): [program](eighth/langchain-deep-research/main.leash) | 20 | 5 | 5 | · | · | Searches of one turn were made one after another (**since:** side by side). A search that fails is told to the agent and does not end the run. No conversation goes on after the report. `fetch_page` has its own `User-Agent` |
| [Questions as Slack forms](https://docs.langchain.com/langsmith/python/managed-agents-agent-owned-interrupts) (LangSmith): [program](eighth/langsmith-slack-interrupts/main.leash) | 18 | 11 | 2 | · | · | What a form carries is not encrypted: there is no method for it. The Slack app is one's own to make |
| [Large datasets](https://www.inngest.com/docs/patterns/durable/process-large-datasets-without-starting-over) (Inngest): [program](eighth/inngest-large-datasets/main.leash)\* | 24 | 2 | 7 | · | · | A run under way stays on the code it began with. 110 pages began under a limit of 100 (**since:** 100: a fault, mended). An `api` waits 60 seconds unless told otherwise. A lock for each customer is no lock for all of them |
| [Instagram posts from trends](https://n8n.io/workflows/2803) (n8n): [program](eighth/n8n-instagram-trends/main.leash)\* | 18 | 4 | 5 | · | · | A video without a caption ends the run, where the original has dropped the videos by then. An error of the database ends the run once it is told |
| [Fast, then slow](https://docs.temporal.io/design-patterns/fast-slow-retries) (Temporal): [program](eighth/temporal-fast-slow-retries/main.leash) | 14 | 1 | 2 | · | · | What `say` tells was not in the server's log, nor a figure of the program on `/metrics` (**since:** both) |
| [Figures of retries](https://docs.temporal.io/design-patterns/retry-metrics) (Temporal): [program](eighth/temporal-retry-metrics/main.leash) | 14 | 1 | 2 | · | · | As above. A figure has the labels one gives it, and not the engine's usual ones |
| **16 workflows, 378 things** | **264** | **44** | **67** | **1** | **2** | |

**Judged again: what the seventh had found lacking.** Two other readers took the 68 things of the seventh round that were not the same, with the
book and the compiler of the day of the eighth, and changed the programs where there was now a way. They found 28 the same, 15 the same by another road,
22 still different and 2 not possible (the cache of an OpenAI prompt, and a header `Accept` of one's own, **since:** taken); one was
not on its page at all. One thing that had been called the same was not.

### The ninth

A star marks a program that was read a second time; its figures are the second reader's.

| Workflow | Same | Another road | Different | Left out | Cannot | What somebody would notice |
|---|---|---|---|---|---|---|
| [A swarm that goes on talking](https://docs.langchain.com/langsmith/python/managed-agents-swarm) (LangSmith): [program](ninth/langsmith-swarm/main.leash) | 18 | 2 | · | · | · |  |
| [An agent that keeps goals](https://docs.langchain.com/langsmith/python/managed-agents-goal-oriented) (LangSmith): [program](ninth/langsmith-goals/main.leash)\* | 18 | 3 | 4 | · | 1 | The web search that a model's provider makes itself cannot be asked for: another service is needed, and its key (**since:** Anthropic's models search by themselves, `web_search { protocol: anthropic }`; not those of other providers). A goal's file is a copy, and what one writes in it by hand changes nothing. An answer over 400 words ends the run, and so does a message that Slack refuses for a minute |
| [Retries within a fixed time](https://docs.temporal.io/design-patterns/fixed-wall-time-retries) (Temporal): [program](ninth/temporal-wall-time-retries/main.leash) | 14 | · | 2 | · | · | The two minutes begin with the run's first step, not while it waits for its place. The operator is told by a `notify`, and the server's log had no line (**since:** the run that failed, and its step) |
| [Questions to a set of pages](https://docs.langchain.com/oss/python/deepagents/rag) (LangChain): [program](ninth/langchain-rag/main.leash)\* | 21 | 5 | 4 | 1 | · | A judge that says no four times leaves no answer. Two judged criteria for a rubric, which could not be shown the sources (**since:** `rubric grounded with [found]`). Indexing and asking are two commands |
| [Long-running activity](https://docs.temporal.io/design-patterns/long-running-activity) (Temporal): [program](ninth/temporal-long-activity/main.leash) | 17 | 2 | 1 | · | · | The record keeps every line that was read and sent: 29 MB for a file of 0.9 MB |
| [The loop of an agent and its tools](https://www.inngest.com/docs/durable-execution/durable-agents/agent-tool-loops) (Inngest): [program](ninth/inngest-agent-loop/main.leash)\* | 12 | 3 | 2 | · | · | The tools are shapes of the answer, so that the program can count and stop between two turns: the request offers no `tools`. The budget is looked at after the last answer, and not before |
| [Newsletter from six feeds](https://n8n.io/workflows/3986) (n8n): [program](ninth/n8n-newsletter/main.leash) | 15 | 3 | 1 | · | · | What was read outlives a restart, where the original forgets it |
| [Clean-up after a cancelled import](https://www.inngest.com/docs/examples/cleanup-after-function-cancellation) (Inngest): [program](ninth/inngest-cleanup-cancelled/main.leash)\* | 10 | 4 | 1 | 1 | · | `leash cancel` with no server up cancelled the run, and began no clean-up (**since:** it does) |
| [Markdown while it is written, at a terminal](https://pydantic.dev/docs/ai/examples/streaming/stream-markdown/) (Pydantic AI): [program](ninth/pydantic-stream-markdown/main.leash) | 9 | 1 | 5 | · | 1 | Line by line, and not word by word; nothing is drawn again in place, code has no colours. It asked for the keys of all three models (**since:** of those it can reach, and that of one is said to be enough where it chooses). An OpenAI model is not asked to keep its prompt |
| [Sub-agents](https://docs.langchain.com/oss/python/deepagents/subagents) (LangChain): [program](ninth/langchain-subagents/main.leash)\* | 15 | 10 | 9 | 1 | 1 | A helper called as a tool is not given the conversation so far, and so shares no kept prompt with the one that calls it. The files are real ones. Who approves a call cannot change it. While a helper hands in a record, nothing of it is seen. What it wrote before a call was refused stays written |
| [Questions about a video](https://pydantic.dev/docs/ai/examples/data-analytics/twelvelabs-video-agent/) (Pydantic AI): [program](ninth/pydantic-video-agent/main.leash) | 10 | 2 | 2 | · | 1 | A missing key is told in the engine's words, and not in the program's. A faulty call is sent back three times, and not twice. An OpenAI model is not asked to keep its prompt |
| [Chat with models on one's own machine](https://n8n.io/workflows/2384) (n8n): [program](ninth/n8n-local-chat/main.leash)\* | 6 | 3 | 4 | 1 | · | `OPENAI_API_KEY`, where the machine has one, was sent to the address of the local model (**since:** an agent asked elsewhere names its key). An answer that is refused is asked for with other words. The page is open to whoever reaches it, 600 messages an hour |
| [The loop of a durable agent](https://docs.temporal.io/ai/cookbook/agentic-loop-tool-call-claude-python) (Temporal): [program](ninth/temporal-agentic-loop/main.leash) | 23 | 5 | 2 | · | · | A tool that is not there is told to the model, where the original's run stops. An answer of two texts is both, and not the first |
| [A first agent](https://n8n.io/workflows/6270) (n8n): [program](ninth/n8n-first-agent/main.leash)\* | 12 | 8 | 1 | · | · | Each text was cut at 1,000 characters, since a conversation over 64 KB failed (**since:** 512 KB, and past that its oldest turns go) |
| [The wait that the service names](https://docs.temporal.io/design-patterns/delayed-retry) (Temporal): [program](ninth/temporal-delayed-retry/main.leash) | 18 | · | 1 | · | · | What a service says as it fails is cut at 300 characters |
| [Help desk](https://www.inngest.com/docs/labs/agents/recipes/support-assistant) (Inngest): [program](ninth/inngest-support-assistant/main.leash)\* | 16 | 5 | 5 | · | · | A model that ended without a word was asked everything again, and the customer read two replies (**since:** it is asked for its words). A tool's rule was told to the model the wrong way round (**since:** put right). Three calls alike are one |
| **16 workflows, 342 things** | **234** | **56** | **44** | **4** | **4** | |

**Judged again: what the eighth had found lacking.** Two other readers took the 45 things that the readers of the eighth round had not called the same, with the
book and the compiler of the day of the ninth. They found 22 the same, 16 the same by another road, 7 still different and none not possible. They also played those they doubted
most among the ones that had been called the same, and would call seven of them different.

### The tenth

A star marks a program that was read a second time; its figures are the second reader's.

| Workflow | Same | Another road | Different | Left out | Cannot | What somebody would notice |
|---|---|---|---|---|---|---|
| [An agent for the weather, and its page](https://pydantic.dev/docs/ai/examples/getting-started/weather-agent/) (Pydantic AI): [program](tenth/pydantic-weather-page/main.leash)\* | 20 | 3 | 7 | · | · | A tool that fails is told to the model, which answers once more before the run stops. One wrong call that the model put right fails the run too: the program asks that every call went well. A count of wrong calls cannot be set. A trace has no address nor status of a call that went well. The answer comes line by line. What was called shows while it works, and not after |
| [Workflows as tools, from a chat](https://n8n.io/workflows/3770) (n8n): [program](tenth/n8n-mcp-server/main.leash) | 23 | 3 | 3 | · | 1 | MCP over its old transport (SSE) is not spoken. The list of tools is in the engine's own store, and not in Redis, where others read it. One key for the chat, and not the accounts of n8n |
| [Guardrails](https://docs.langchain.com/oss/python/langchain/guardrails) (LangChain): [program](tenth/langchain-guardrails/main.leash)\* | 23 | · | 8 | · | · | The run's record holds a reply as the model wrote it, before it was redacted, and so do the words beside a tool call. Two calls held at once are answered one by one. A yes is given to a run, and not to a conversation; it outlives a restart |
| [Structured output, two steps](https://docs.temporal.io/ai/cookbook/structured-output-openai-responses-python) (Temporal): [program](tenth/temporal-clean-data/main.leash) | 22 | 3 | 1 | · | · | The page of a run called the step by its name in the program, and not by its `label` (**since:** it does) |
| [One reminder, put off](https://www.inngest.com/docs/examples/scheduling-one-off-function) (Inngest): [program](tenth/inngest-one-reminder/main.leash) | 8 | 2 | 1 | · | · | A name with a hyphen: the operator sees `send_reminder`, and `send-reminder` as its label |
| [A bot on Telegram](https://n8n.io/workflows/4696) (n8n): [program](tenth/n8n-telegram-bot/main.leash) | 14 | 3 | · | · | · | The program read the header with the bot's secret by itself (**since:** `webhook … from telegram`) |
| [Data analyst](https://docs.langchain.com/oss/python/deepagents/data-analysis) (LangChain): [program](tenth/langchain-data-analyst/main.leash)\* | 15 | 4 | 5 | · | · | What the agent had called for earlier turns came to it as a text, cut (**since:** as the calls they were; still 1,000 characters of each answer). `--view lines` cuts what it prints. A tool that is a workflow was said to *take a while and wait for a person* (**since:** only one that may). Code runs in a sandbox of this machine, which can read the machine's public files |
| [A service's own limit, held for all](https://docs.temporal.io/design-patterns/downstream-rate-limiting) (Temporal): [program](tenth/temporal-downstream-rate/main.leash)\* | 7 | 5 | 4 | 2 | · | The next in line for a lock came up to a second late, so 100 calls took 23 seconds and not 20 (**since:** at once). A server killed with the lock in its hand held the others up for 20 seconds. Not written: a limit that is changed while it runs |
| [A colleague's own tools, once they signed in](https://www.inngest.com/docs/labs/agents/recipes/mcp-assistant) (Inngest): [program](tenth/inngest-mcp-assistant/main.leash)\* | 12 | 5 | 9 | · | · | Only the tools that the program names are offered, and not what the server lists today. A person's keys are in files of the server, and not in Redis. A refresh token replaced at each use was lost (**since:** kept). The words of the first answer are the program's, and not the model's |
| [An agent that stays with a team](https://docs.langchain.com/langsmith/python/managed-agents-persistent-agent) (LangSmith): [program](tenth/langsmith-persistent-agent/main.leash) | 14 | 2 | 3 | · | · | A person may ask for an hour of a day, and for no other rhythm (**since:** `.next_cron`). An application connected later is not there until the program names its tools. Nobody hosts it for you |
| [A long list, page by page](https://docs.temporal.io/design-patterns/batch-iterator) (Temporal): [program](tenth/temporal-batch-iterator/main.leash)\* | 19 | · | 2 | · | · | The line of each page is on the run's record, and not in the server's log |
| [Doctors who ask one another](https://pydantic.dev/docs/ai/examples/complex-workflows/medical-agent-delegation/) (Pydantic AI): [program](tenth/pydantic-medical-triage/main.leash) | 9 | · | 1 | · | · | A last answer that was refused began again with nothing of what the specialists had said, and paid them twice (**since:** `retry 2 in place`) |
| **12 workflows, 263 things** | **186** | **30** | **44** | **2** | **1** | |

**Judged again: what the ninth had found lacking.** Another reader took the 55 things that the readers of the ninth round had not called the same, with the
book and the compiler of the day of the tenth, and found 31 the same, 20 the same by another road, 4 still different and none not possible. They would call one different that had
been called the same: a service that writes *retry after 9s* in the words of its refusal, and in no header, is waited for as it says.

**Judged again, in an eleventh round: what the tenth had found lacking.** Three other readers took the 49 things that had been called different, left out or not possible in
these twelve programs, with the book and the compiler of that day. They found 24 the same, 16 the same by another road, 8 still different and one not possible. Six of the
twelve programs then did all that their page does; six did it but for these nine things:

| Still different | Since |
|---|---|
| A name with a hyphen is not a workflow's | the operator may write it (`--workflow send-reminder`); what the records show is `send_reminder` |
| The runs of a server that died wait up to 30 seconds for another | the book says how to look more often |
| How many times a call with wrong arguments is sent back cannot be set | no |
| A trace has no address nor status of a call that went well | no |
| What a model wrote before it was redacted stands so in the run's record | no |
| A page to talk on asks nobody to sign in with their account of the company | **added**: `signed_in: LOGIN_URL for "desk"  page: chat { client: PAGE_CLIENT }` |
| A workflow of n8n's is begun through its webhook, and not by n8n as a part of its own | no: n8n has no such call from outside |
| Nobody hosts it for you | no |
| Not possible: MCP over its old transport (SSE), for a client that speaks no other | **added**: such a client is given `/mcp/sse` |

The readers call these a little thing to those who use the originals, but for the last, which is a lot to who has such a client. They also found three faults that no list had asked for, and
these were mended: a test that said `expect waiting` passed for a run that had ended; a failure of a service inside a workflow used as a tool was of no kind; and with 300 runs
waiting for one lock, its turns slowed down to one a second.

### The twelfth

A star marks a program that was read a second time; its figures are the second reader's.

| Workflow | Same | Another road | Different | Left out | Cannot | What somebody would notice |
|---|---|---|---|---|---|---|
| [Approval](https://docs.temporal.io/design-patterns/approval) (Temporal): [program](twelfth/temporal-approval/main.leash)\* | 24 | · | 5 | · | · | A decision for a request that is not there is taken and wakes nobody (a route could say so: `approval.status(id).alive`). Where the letter to the manager cannot be sent, the run fails instead of trying on. The first decision counts, and not the last |
| [Signal with start, a cart](https://docs.temporal.io/design-patterns/signal-with-start) (Temporal): [program](twelfth/temporal-signal-with-start/main.leash)\* | 13 | · | 3 | 1 | · | A list of the runs did not say whose cart each is (**since:** `cart("c1")`). Each asking of `get_items` is a run in that list (`GET /runs/cart("c1")` is not). Adding grew slow with the cart, and nine of 1,500 additions sent by sixteen callers at once were refused (**since:** all are taken, in a tenth of the time) |
| [Personal assistant](https://n8n.io/workflows/4723) (n8n): [program](twelfth/n8n-assistant/main.leash)\* | 29 | · | 3 | · | · | An agent may take 12 rounds, and its answer be longer, where the page leaves both at the other project's defaults. The date in the sheet has no milliseconds |
| [Search in a documentation](https://pydantic.dev/docs/ai/examples/data-analytics/rag/) (Pydantic AI): [program](twelfth/pydantic-rag/main.leash) | 18 | 4 | 1 | · | · | A word the program does not know is answered with the engine's own list of workflows |
| [The status of a run, and what it gave](https://www.inngest.com/docs/examples/fetch-run-status-and-output) (Inngest): [program](twelfth/inngest-run-status/main.leash)\* | 16 | · | 2 | · | · | The version a run is of was a text of the program's (**since:** `run_version()`). Moments are to the second. A service that is down for an instant is asked again, where the original gives up |
| [Early return](https://docs.temporal.io/design-patterns/early-return) (Temporal): [program](twelfth/temporal-early-return/main.leash) | 22 | 1 | · | · | · | |
| [What each model call used](https://www.inngest.com/docs/examples/ai-metadata-quickstart) (Inngest): [program](twelfth/inngest-ai-metadata/main.leash)\* | 13 | 2 | 4 | · | 1 | The trace did not name the provider (**since:** it does). What a run used is always on its record. One call alone could not be left out of the trace (**since:** `trace: no`). The server did not say at its start that it sends traces (**since:** it does). A Google model has no price unless the program gives one |
| [Films made by a model, and put on YouTube](https://n8n.io/workflows/4846) (n8n): [program](twelfth/n8n-veo3-youtube/main.leash) | 24 | 2 | 1 | 1 | · | A row that failed did not stop the others (**since:** it does). Left out: a column that the original may empty |
| [Messages sent while it answers](https://docs.langchain.com/oss/python/langchain/frontend/message-queues) (LangChain): [program](twelfth/langchain-message-queues/main.leash) | 24 | · | 1 | · | · | A message of more than 30,000 characters was refused (**since:** a record of a memory holds 512 KB, and not 64) |
| [Playbooks](https://docs.langchain.com/langsmith/python/managed-agents-playbooks) (LangSmith): [program](twelfth/langsmith-playbooks/main.leash) | 25 | 2 | · | · | · | |
| [Parallel execution](https://docs.temporal.io/design-patterns/parallel-execution) (Temporal): [program](twelfth/temporal-parallel/main.leash) | 15 | · | 1 | · | · | More than 2,000 activities at once are refused by the original, and here they are done |
| [Leave, and come back to an answer](https://docs.langchain.com/oss/python/langchain/frontend/join-rejoin) (LangChain): [program](twelfth/langchain-join-rejoin/main.leash)\* | 15 | · | 6 | · | · | As above, a message of more than 30,000 characters (**since:** 512 KB). The page this reader wrote loses its place when one leaves before having written, and does not ask again when the feed is refused; an answer of more than 4,000 words is refused by a check the original does not have |
| **12 workflows, 279 things** | **238** | **11** | **27** | **2** | **1** | |

### The thirteenth: by somebody else's list

What a language must be able to say is best not asked of its authors. The [Workflow Patterns
Initiative](http://www.workflowpatterns.com) lists what workflow systems were found to need, with a criterion for each pattern, and has rated
products by it. Four readers who had seen nothing of this were given its pages, the book and the compiler. Each took a part, wrote every pattern in
Leash, tried it, and rated it by the criterion as it is written: `+` direct support, `+/-` partial support, `-` none.
Their words are in [`control`](thirteenth/control/RATINGS.md), [`data`](thirteenth/data/RATINGS.md),
[`resources`](thirteenth/resources/RATINGS.md) and [`exceptions`](thirteenth/exceptions/RATINGS.md), with the 64 programs.

| | Patterns | `+` | `+/-` | `-` |
|---|---|---|---|---|
| Control: how steps follow, split, meet and stop | 43 | 23 | 19 | 1 |
| Data: who sees what, and how it passes | 40 | 31 | 9 | 0 |
| Resources: who does the work | 43 | 17 | 26 | 0 |
| Exceptions: what to do when it goes wrong | 26 | 17 | 9 | 0 |
| **All** | **152** | **88** | **63** | **1** |

Beside the best that the initiative itself gave, by the same criteria, among the sixteen, twelve and eleven products it rated:

| | Leash, by these readers | The most `+` | | |
|---|---|---|---|---|
| Control | 23 `+`, 19 `+/-`, 1 `-` | UML activity diagrams 25, 5, 13 | BPMN 24, 9, 10 | XPDL 24, 9, 10 |
| Data | 31 `+`, 9 `+/-`, 0 `-` | COSA 21, 5, 14 | FLOWer 20, 12, 8 | BPMN 18, 4, 18 |
| Resources | 17 `+`, 26 `+/-`, 0 `-` | COSA 24, 6, 13 | Oracle BPEL 23, 5, 15 | FLOWer 22, 2, 19 |

Read these with care. The products are those of 2003 to 2007, and none of them is what people compare Leash with today; nobody has rated Temporal or LangGraph by this
list that we know of. The hands are not the same either: the initiative's authors rated the products, and AI agents rated Leash, one for each part, with no second reader.
In the eighth, ninth, tenth and twelfth rounds a second reader took off between five and ten points in a hundred.

Leash does the most about data, and the least about people: a system made for an office knows who is in it, what each can do and who is free, and Leash
knows roles. One pattern has no support: a merge that finds out whether another branch may still come (38). Leash's own page had been kinder than the reader
for control: 30 of the 43 *as they are described*, where the reader gives 23.

**Since:** a question for one person, or for anyone but these; taking it in hand and passing it on; queues that people work, and a list of what waits for each; a word to
the program when an item is late or closed ([Work given to people](../../docs/src/ch11-08-people.md)). That is meant for the patterns 1, 5, 7, 14, 21, 22, 23, 27 and 30 of
the resources. An agent says what it is good for, a program gives the work to the first that is free, to each in turn or to any by chance, and a step can ask
who did an earlier one ([Who does the work](../../docs/src/ch12-05-who.md)): for 3, 7, 8, 15, 16 and 17. For the exceptions, every run of a workflow is stopped at once. For control: a branch that comes `after` others, or after some of them, or is left out; a loop that goes on after the first few (`once`) and that takes
items while others are under way; a `return` that ends the workflow from anywhere, and a `stop` that ends some branches of it
([Side by side](../../docs/src/ch11-05-side-by-side.md)); a wait until something the program keeps is as it says, and one that hears only what is
said from now on ([Waiting](../../docs/src/ch11-02-waiting.md)). That is meant for 6, 9, 15, 18, 23, 25, 26, 28, 30, 31, 34, 36, 37, 38, 41 and 43, and for 39 of the data. The 19 faults the four found are mended too, and most of what they said of messages and pages; six tests that showed a fault say the contrary now, each marked in its file. Nobody has rated
any of it again: the figures above are those of the day.

### The fourteenth: the same list again, by others

Five more readers, none of whom had seen Leash or was told that it had been rated before. Four took the 152 patterns between them, as in the
thirteenth. The fifth rated again a quarter of them, drawn at random before anybody had begun, without knowing what the others had said. Their words are in
[`control`](fourteenth/control/RATINGS.md), [`data`](fourteenth/data/RATINGS.md), resources [1 to 22](fourteenth/resources/RATINGS-1-22.md) and
[23 to 43, with the exceptions](fourteenth/resources/RATINGS-23-43.md), and the [second reading](fourteenth/second/RATINGS.md), beside 82 programs.

| | Patterns | `+` | `+/-` | `-` | `+` in the thirteenth |
|---|---|---|---|---|---|
| Control | 43 | 34 | 9 | 0 | 23 |
| Data | 40 | 32 | 8 | 0 | 31 |
| Resources | 43 | 23 | 19 | 1 | 17 |
| Exceptions | 26 | 19 | 7 | 0 | 17 |
| **All** | **152** | **108** | **43** | **1** | **88** |

**The second reader gave the same rating to 37 of the 38**, and a higher one to the other (resource 18, early distribution). So the figures are not one reader's
mood; both are AI agents all the same, and may be wrong alike. The draw named two exceptions by codes that the pages do not have, a mistake of ours: the reader took the ones
they stood nearest to, and the comparison is with those.

What had no support is the resources' 35, *pre-do*: work done ahead of its turn, before it is anybody's. In the thirteenth it was the control's 38, which has partial
support now.

What they found partly met, and why: Leash has blocks and no arrows, so branches of a `parallel` cannot run into one again and again (control 8), nothing is entered from
two sides (10), what a `stop` ends is a branch with a name (25), and a merge cannot be come back to (38). People stood in no list, so a name mistyped waited for ever; nobody but
who holds a piece of work could give it to another; time took nothing away; a person's list was in the order of arrival, and all of it was seen by all of a role; half an answer was lost.
A task had no condition of its own, nothing the program kept could begin a run, a lock was not tied to what it is for, and to do a step over took a second run beside the first.

**Since:** all of the last two sentences ([Work given to people](../../docs/src/ch11-08-people.md), [`require`](../../docs/src/ch06-01-tasks.md#what-must-hold-before-it-require),
[`when` and `on change`](../../docs/src/ch12-03-notes.md#something-changed-when-and-on-change), [`guards`](../../docs/src/ch12-04-locks.md#what-a-lock-is-for-guards),
[`--instead`](../../docs/src/ch15-01-runs.md#the-same-case-again---instead)), and `cancel every`, a typed `use context` and signals `kept` as long as a program says. The control's 8, 10, 25 and
38 are as they were. The faults the five found are mended.

### The fifteenth: the same list a third time

Five more, chosen and told as the fourteenth's were. Their words are in
[`control`](fifteenth/control/RATINGS.md), [`data`](fifteenth/data/RATINGS.md), resources [1 to 22](fifteenth/resources/RATINGS-1-22.md) and
[23 to 43, with the exceptions](fifteenth/resources/RATINGS-23-43.md), and the [second reading](fifteenth/second/RATINGS.md), beside 115 programs.

| | Patterns | `+` | `+/-` | `-` | `+` in the fourteenth | `+` in the thirteenth |
|---|---|---|---|---|---|---|
| Control | 43 | 36 | 7 | 0 | 34 | 23 |
| Data | 40 | 36 | 4 | 0 | 32 | 31 |
| Resources | 43 | 33 | 10 | 0 | 23 | 17 |
| Exceptions | 26 | 23 | 3 | 0 | 19 | 17 |
| **All** | **152** | **128** | **24** | **0** | **108** | **88** |

**The second reader gave the same rating to 35 of the 38** drawn for them, a higher one to two (control 28, and a resource that is not there) and a lower one to one (an offer made again to somebody else).

What they found partly met, and why:

- **Control.** Leash has blocks and no arrows, as before: 8, 10, 25 and 38, and what is begun again and again while it is still under way (28, 31, 33) is
  written with a loop and a lock, not with a word of its own.
- **Data.** What every part of a case works on had to be handed from workflow to workflow (5); a program's own tools cannot be what a task's `reads:` copies in and out (29);
  a task did not say what it locks (31); and what the program remembers began no step inside a run (39).
- **Resources.** A person's authority is the role in each question (4); the compiler did not know who answers to whom (10); a person's list was sorted by four things and by nothing
  of the work's own (25); work passed on could not begin afresh (31), or be laid aside unless the program had said so (32); and
  no piece was handed to somebody already begun, nor the next one after it (36 to 39). Help came only from one's own role (43).
- **Exceptions.** To begin a piece of a person's work again (SRS), and to go back to a named point (RBK), take a loop of the program's own.

They also found some two dozen faults, the worst of them a note that two branches of one run wrote and one lost.

**Since:** `notes … per run` (5), `holds` and `guards` (31), `wait until` over what is remembered (39), a list of `people` whose chain is checked, with `above` and `under` (10), more that `access` decides,
and for each workflow (4), a list sorted and searched by the work's own fields (25), `pass … fresh` (31), `suspend` for anything in somebody's hands (32), `begin at once` and `--then` (36 to 39),
and help from anybody of the people (43): all in [Work given to people](../../docs/src/ch11-08-people.md), [Notes](../../docs/src/ch12-03-notes.md) and
[Locks](../../docs/src/ch12-04-locks.md). Control is as it was, and so are data 29 and RBK. The faults are mended, but for one the book tells of: a run may hear a signal
said in the instant before it was asked for. Five tests in four of the programs said that something was refused, or showed a
fault, and say what happens now, each with a line that tells so. What the readers wrote to show what the compiler refuses, or a fault alone, is not here.

### The sixteenth: the patterns that others publish for agents

The initiative's list is from before there were agents of this kind. Three makers of clouds have since published what they hold a system of agents to need, and Camunda a set of whole processes to
model: [Google Cloud](https://cloud.google.com/architecture/choose-design-pattern-agentic-ai-system) (11 patterns), [Microsoft](https://learn.microsoft.com/en-us/azure/architecture/ai-ml/guide/ai-agent-design-patterns)
(5 ways to put agents together, and 7 things that all of them need), [AWS](https://docs.aws.amazon.com/prescriptive-guidance/latest/agentic-ai-patterns/introduction.html) (21) and
[Camunda](https://camunda.com/bpmn/examples/) (8). Two readers wrote these 52 in Leash, and three others rated the data, the resources and the exceptions once more. Control was not rated again: nothing in it had changed.

These pages have no criterion of their own, so one was written before anybody began. The reader first notes all that the page asks for: who takes part, what passes between them, what decides who comes next, when it ends, and
each safeguard it names. `+` is for all of it, written directly and seen at work in a test; `+/-` where a part is missing, or is made by code of the program's own that stands in for what the page takes for granted; `-` where the
heart of it cannot be written. What no language gives, a browser or a speech engine, counts by whether a program can work with one as the page says.

| | Rated | `+` | `+/-` | `-` | `+` in the fifteenth |
|---|---|---|---|---|---|
| Data | 40 | 38 | 2 | 0 | 36 |
| Resources | 43 | 41 | 2 | 0 | 33 |
| Exceptions | 26 | 23 | 3 | 0 | 23 |
| **All of the initiative's but control** | **109** | **102** | **7** | **0** | **92** |
| Google Cloud | 11 | 10 | 1 | 0 | |
| Microsoft | 12 | 9 | 3 | 0 | |
| AWS | 21 | 20 | 1 | 0 | |
| Camunda | 8 | 8 | 0 | 0 | |
| **All that is published for agents, and the processes** | **52** | **47** | **5** | **0** | |

**A second reader gave the same rating to all 40** that had been drawn for them before anybody began, 27 of the 109 and 13 of the 52. Among those 40 are 3 of the 12 that were partly met.

Their words are in [`data`](sixteenth/data/RATINGS.md), resources [1 to 22](sixteenth/resources/RATINGS-1-22.md) and
[23 to 43, with the exceptions](sixteenth/resources/RATINGS-23-43.md), [Google and Microsoft](sixteenth/agents/RATINGS-GOOGLE-MICROSOFT.md),
[AWS and Camunda](sixteenth/agents/RATINGS-AWS-CAMUNDA.md), and the [second reading](sixteenth/second/RATINGS.md), beside 133 programs.

What they found partly met, and why:

- **Agents that hand a task on, and agents that talk** (Google's swarm, Microsoft's group chat and handoff). It could be written, and was: with a loop of the program's own that carried who comes next, and a list
  to which it added each line. No agent handed over by itself, no conversation was shared, and tools and knowledge belonged to a task and not to an agent.
- **A circuit breaker for an agent** (Microsoft, reliability). An agent whose service was down was asked again by every run.
- **Speech** (AWS). A recording is heard once it is whole, and an answer is spoken sentence by sentence. Sound does not come and go while it is made.
- **Data.** Nothing holds a case to its folders (6); a program's own tools are not what a task copies in and out (29).
- **Resources.** Who may do a piece of work was said only in the question that hands it out (4); of what a person had done before, only how often (9).
- **Exceptions.** A person who falls ill with work in hand (*Resource Unavailability*), beginning a piece of a person's work again (SRS), going back to a named point (RBK).

What they called closest among those with `+`: AWS's collaboration of agents, written with shared notes and no talk; its saga, where an earlier step is done again by a loop; and Camunda's *reassigning user tasks*, where the
question was put anew and what the first person had begun was lost.

**Since:** [`handoffs`, `speakers`](../../docs/src/ch08-05-together.md) and tools and knowledge of an agent's own; [`rest: 10m after 5 failures`](../../docs/src/ch10-02-kinds.md); `access { answer … }`, and `worked` for one step,
within a time, with what was declined (4, 9); somebody `away` with a cover, work that begins anew after a time, and a program that passes an open question on with what was begun
([Work given to people](../../docs/src/ch11-08-people.md)). Speech, 6, 29 and RBK are as they were. Nobody has rated any of this again. The faults they found are mended; the worst was a judge whose address is in a variable: what
runs had read and given went to its maker's address instead. One reader found it by its own trial runs, which sent words of its own making, with a key that is none, towards a provider's address before it saw it.

### The seventeenth: messages between systems, and a whole other language

Three things were rated: what had changed since the sixteenth (8 patterns for agents, 13 of the initiative's); the 55 [Enterprise Integration Patterns](https://www.enterpriseintegrationpatterns.com/patterns/messaging/toc.html)
that every message broker is measured by; and the [Open Workflow Specification](https://open-workflow-specification.org/) of the Cloud Native Computing Foundation, a language for workflows, thing by thing of its reference: 39. The
criterion was that of the sixteenth. For the specification it is a hard one: `+` only where each property that its reference lists for the thing can be said, or something that does the same.

| | Rated | `+` | `+/-` | `-` |
|---|---|---|---|---|
| Patterns for agents, those that changed | 8 | 5 | 3 | 0 |
| Of the initiative's, those that changed | 13 | 10 | 3 | 0 |
| Enterprise Integration Patterns | 55 | 47 | 8 | 0 |
| Open Workflow Specification | 39 | 12 | 25 | 2 |
| **All** | **115** | **74** | **39** | **2** |

**A second reader** rated 29 of them, drawn before anybody began, and gave another rating to 3: expressions `+` for `+/-`, AsyncAPI `+/-` for `-`, and running a workflow by name and version `+/-` for `+`.

Their words are in [`agents`](seventeenth/agents/RATINGS.md), [`resources`](seventeenth/resources/RATINGS.md), [`workflow`](seventeenth/workflow/RATINGS.md), integration patterns
[1 to 18, 31 to 36, 48 to 55](seventeenth/integration/RATINGS-01-18-31-36-48-55.md) and [19 to 30, 37 to 47](seventeenth/integration/RATINGS-19-30-37-47.md), and the
[second reading](seventeenth/second/RATINGS.md), beside 143 programs. What they wrote to show what the compiler refuses, or a fault alone, is not here, nor are five that read a package from a folder of theirs.

What they found partly met or missing, and why:

- **Agents.** A person cannot lead a conversation of agents, or be one of its speakers (Microsoft's group chat). A tool whose service is down was asked again by every run (its reliability). Sound does not come and go
  while it is made (AWS, speech).
- **The initiative's.** As in the sixteenth: 29, *Resource Unavailability* and RBK. Data 6, resources 4 and 9 and the exception SRS are `+` since.
- **Integration patterns.** No broker's own protocol (8). A signal had no time after which it is worth nothing (17), no envelope whose content is sealed (31), no record of the ways it had come (51); what is left over
  could not be cleared by a condition (55). A rule that arrives as data is worked out by code of the program's own (21). Several steps on what the program keeps were not all or nothing (39). A
  worker could not take from a queue only what it wants (44).
- **The specification.** No gRPC (11) and no AsyncAPI (12). Of the 25 in part, most lacked one or two properties: no version, title or tags of a program (1), no named policies for retries and failures (3), no wait that grows by a
  fixed step (30), no headers of the reply and no `HEAD` (9), no OpenAPI document read (10), no `stdin` for a program (23, 24, 26), no `basic`, `digest` or token exchange (33), a failure that is a
  text and not a value (21, 29, 35), no attributes on a signal and no CloudEvents (18, 20, 36), no JSON Schema read (39), no `goto` (32), no second language for expressions (7).

They also found some thirty faults and unclear messages; those that gave a wrong result are mended.

**Since:** [`rest`](../../docs/src/ch10-02-kinds.md#the-service-of-a-tool) of an `api` or of tools; [expiry, attributes, CloudEvents and `trail`](../../docs/src/ch11-01-signals.md) (17, 51, 18, 20, 36);
[`seal` and `sign`](../../docs/src/ch12-04-locks.md) (31); [`together`](../../docs/src/ch12-03-notes.md) (39); a condition on what is taken from a queue, and what is left over cleared (44, 55); a program's version, title and tags (1);
[failure policies by name, failures as values](../../docs/src/ch10-01-on-fail.md) (3, 21, 29, 30, 35); headers of a reply, `HEAD` and a redirect read, and [an OpenAPI document written out as an `api`](../../docs/src/ch08-01-declaring.md) by `leash tools add` (9, 10); `stdin`, `env` and what a
process gave back (23, 24, 26); four more ways to sign in (33); [rules in a type, and a type from a JSON Schema](../../docs/src/ch03-02-types.md) (39). A broker is reached through a gateway that speaks HTTP, which the book now says how
to do. As they were: 8, 21 (the pattern), 29, *Resource Unavailability*, RBK, speech, gRPC, containers, `goto`, a second expression language, and a person who leads a talk. The next round rated it again. Two programs compared what may be none,
which is refused in a listener's `skip` too since, and say it otherwise, each with a line that tells so.

### The eighteenth: what was not whole, and what was

Five readers, who again had the book and the compiler alone, rated the 41 things that the last to rate them had not called whole, and 12 that they had, drawn at random and put among the others. They were told
nothing of what had been said of any. The criterion was the same.

| | Rated | `+` | `+/-` | `-` |
|---|---|---|---|---|
| Of the initiative's | 5 | 3 | 2 | 0 |
| Patterns for agents | 4 | 2 | 2 | 0 |
| Enterprise Integration Patterns | 15 | 12 | 3 | 0 |
| Open Workflow Specification | 29 | 3 | 24 | 2 |
| **All** | **53** | **20** | **31** | **2** |

**Of the 41, ten are whole now**: five integration patterns (17, 31, 39, 44, 55), *Resource Unavailability*, Microsoft's patterns for reliability, and running a script, a shell command and what a run gives back. **Of the 12 that were, two are not**, to these readers:
what a workflow takes held to a schema (2: only from a file beside the program), and timeouts (5: none on a whole workflow, nor on several steps). That is a correction of the seventeenth and not a change of the language: nothing was taken away.

**A second reader** rated 13 of them, drawn before anybody began, and gave another rating to one: AsyncAPI `+/-` for `-`, as the second reader before.

Their words are in [`workflow`, 1 to 18](eighteenth/workflow/RATINGS-01-18.md) and [20 to 39](eighteenth/workflow/RATINGS-20-39.md), [`integration`](eighteenth/integration/RATINGS.md), [`resources`](eighteenth/resources/RATINGS.md) (data and
exceptions too), [`agents`](eighteenth/agents/RATINGS.md) and the [second reading](eighteenth/second/RATINGS.md), beside 81 programs. What they wrote to show what the compiler refuses, or a fault alone (`tries`, `tmp`, `probe`, `bugs` in their words), is not here.

What they found partly met or missing, and why:

- **The specification.** No time for a whole workflow, a `run` or several steps (5, 8, 30). A failure without a title (21, 35), and a policy that cannot ask which step failed (29). An event whose `id` goes out changed, whose
  data is always JSON, and of which the hearer cannot read the type (6, 18, 20, 36). No version of the language in a program, and `metadata` that is one word for each name (1). Sign-ins and timeouts that cannot be named (3). No other language
  for expressions (7). A query or headers given as a map (9). A program does not name an OpenAPI document (10), nor choose a method of A2A (13) or read lists and prompts over MCP (14). No lifetime of a container (22). No step by name to
  go to (32). No sign-in page, and no assertion made elsewhere (33). No key for an address that is worked out (38). Hooks that hold neither steps nor a condition (37). A schema at an address, or in another format (39). gRPC (11) and AsyncAPI (12) not at all.
- **Integration patterns.** No broker's own protocol (8). Rules that arrive while it runs are code, or another program's (21). What was sent to another program does not carry where it had been (51).
- **The initiative's, and agents.** As before: 29, RBK, a person who leads a talk (Microsoft), and speech (AWS).

They also found some fifteen faults and a good many unclear messages; those that gave a wrong result are mended.

**Since:** [`try within 2h`, and `within` on a `run`](../../docs/src/ch10-01-on-fail.md#so-long-and-no-longer-try-within) (5, 8, 30); the title of a failure and the step it came from, in a policy's condition too (21, 29, 35); an event's own id, type and kind of
content, sent and read (6, 18, 20, 36); numbers worked out in `expires`, `due` and `limit`; what `leash analyze` had left unsaid of a schema (2, 39). The rest is as it was, some of it on purpose: Leash is one language, whose expressions the compiler checks, and a key goes to the one
service it is for. Nobody has rated any of this again.

### The nineteenth: the whole specification once more

Five readers, who had the book and the compiler alone. Three rated all 39 things of the Open Workflow Specification, those that had been whole too; a fourth rated 13 of them again, drawn at random before anybody began;
the fifth rated the 14 patterns that the last to rate them had called partly met. They were told nothing of what had been said of any. The criterion was the same. This time there were real message brokers on the machine, and a
Docker, to try things with.

| | Rated | `+` | `+/-` | `-` |
|---|---|---|---|---|
| Open Workflow Specification | 39 | 29 | 10 | 0 |
| Of the initiative's, those partly met | 9 | 5 | 4 | 0 |
| Enterprise Integration Patterns, those partly met | 3 | 2 | 1 | 0 |
| Patterns for agents, those partly met | 2 | 0 | 2 | 0 |
| **All** | **53** | **36** | **17** | **0** |

**The second reader** gave another rating to one of the 13: how a failure is told (35), `+/-` for `+`.

Their words are in [`workflow`, 1 to 13](nineteenth/workflow/RATINGS-01-13.md), [14 to 27](nineteenth/workflow/RATINGS-14-27.md) and [28 to 39](nineteenth/workflow/RATINGS-28-39.md), the
[second reading](nineteenth/second/RATINGS.md), and the [patterns](nineteenth/control/RATINGS.md) of every kind, beside 89 programs. What they wrote to show what the compiler refuses, or a fault alone (`bugs`, `t`, `bad-…`, `bug-…` in their words), is not
here, nor are the programs that read a package or a document from a folder or an address of theirs, and one schema after the other to see which are held to.

What they found partly met, and why:

- **The specification.** AsyncAPI over 4 of the 19 protocols it names (12). Of an Agent2Agent message, what it refers to, its extensions and its metadata cannot be said (13). The address and the headers of an MCP server are the same for
  every call (14). A package brings no tools and no agents, so a function kept elsewhere that calls a service is declared again by each program (15, 25). A run cannot listen until several events have come (20). A sign-in cannot carry a value of the run, such as a
  caller's token, and an `events` block signs in with a key alone (33). Of a failure of the engine's own, neither where it began nor a code (35, the second reader). `around` stands around no `let`, `if`, `match` or `fail` (37). A document at an address
  is fetched with a key alone (38). Of a JSON Schema, what is not a record is not a type, and several rules are not held to (39).
- **The initiative's.** Only a branch can be stopped by name, and not a step in the middle of a sequence (25). No branch goes to a place in another (38). A question put to a person takes no copy of what is kept, and gives none back (29). What a run wrote in notes and queues stays when it goes back (RBK).
- **Integration patterns, and agents.** What an event has come through is not sent with it (51). A person can be neither a speaker nor the leader of a talk (Microsoft). Sound does not come and go while it is made (AWS, speech).

They also found some fifteen faults, and some twenty-five messages or lines of the book that misled them. One was a wrong result: in a workspace, a run begun by two signals of two members had them the wrong way round. Another ended the compiler: a multiplication in a line that hears a broker. Those are mended.

**Since:** [Redis, MQTT 5, AMQP 1.0, Amazon SQS and SNS, Google Pub/Sub, WebSockets](../../docs/src/ch15-02-serving.md#a-message-broker-kafka-rabbitmq-mqtt-sqs-and-others), and Avro and Protobuf messages (12); the rest of an Agent2Agent message (13); an address, headers and arguments that a run works out, for an MCP server too (14);
packages that bring their tools and agents, where the program names them (15, 25); `until signal a and b` (20); a sign-in with a value of the run, and events and documents signed in to in every way (33, 38); where each failure began, and a code for the engine's own (35);
`around` for every kind of step (37); a value held to the whole of a JSON Schema, and Avro types (39); people who speak in a talk and lead it; [`trail: shared`](../../docs/src/ch15-02-serving.md#from-one-program-to-the-next-trail-shared) (51); and
[`undo` alone](../../docs/src/ch10-03-undo.md#what-leash-keeps-it-puts-back-undo-alone) for what is kept in notes, memories and queues (RBK). As they were: 25, 38 (the pattern), 29 and speech. Two programs counted the steps that an `around` leaves out, and count them otherwise since, each with a line that tells so.

### The twentieth: what was not whole, and two more languages

Five readers, who had the book and the compiler alone. Two rated what the last to rate them had not called whole: ten things of the Open Workflow Specification, an eleventh on which the nineteenth's two readers had disagreed, and seven patterns.
Eleven things that had been whole were drawn at random and put among them. The other three rated two languages that nobody had held Leash to: the [Amazon States Language](https://states-language.net/spec.html), which AWS Step Functions
plays, cut into 31 things, and the [Open Agent Specification](https://oracle.github.io/agent-spec/26.3.1/) of Oracle, cut into 35. The list of things was made from the two pages before anybody began. They were told nothing of what had been said of any,
and the criterion was the same: `+` where all that the page asks for can be had without going round it.

| | Rated | `+` | `+/-` | `-` |
|---|---|---|---|---|
| Open Workflow Specification, not whole before | 11 | 8 | 3 | 0 |
| Patterns, partly met before | 7 | 3 | 4 | 0 |
| Whole before, drawn at random | 11 | 11 | 0 | 0 |
| Amazon States Language | 31 | 26 | 5 | 0 |
| Open Agent Specification | 35 | 15 | 20 | 0 |
| **All** | **95** | **63** | **32** | **0** |

Nobody read any of them a second time in this round.

Their words are in [`workflow`](twentieth/workflow/RATINGS.md), [`control`](twentieth/control/RATINGS.md) (the patterns, and what was drawn), [`states`](twentieth/states/RATINGS.md), and `agent-spec`, [1 to 20](twentieth/agent-spec/RATINGS-01-20.md) and
[21 to 35](twentieth/agent-spec/RATINGS-21-35.md), beside 92 programs. What they wrote to show what the compiler refuses, or a fault alone (`try`, `refused`, `real`, `bugs`, `bug-…` in their words), is not here, nor are the programs that read a package or a document
from a folder or an address of theirs, nor any key or certificate.

What they found partly met, and why:

- **The Open Workflow Specification.** Four protocols of AsyncAPI's nineteen that no `events` block speaks: Pulsar, STOMP, Mercure, Anypoint MQ (12). An issuer's address with a place to fill in, and `digest` or OAuth where a tool server, another agent or a broker takes neither (33). The
  address of a document that is worked out in the run, or that of another agent (38).
- **The patterns.** Only a branch can be stopped by its name, not a step in the middle of a sequence (25). No branch goes back into another (38). What a person is asked takes no copy of what is kept, and gives none back (29). Sound does not come and go while it is made (AWS, speech).
- **The Amazon States Language.** A number of more than 15 digits, or beyond a thousand million million, is carried and not reckoned with (4). Where a setting is given a value it does not take (`within -3s`), the failure has no code to catch it by (7). Nothing cuts a list by its size
  in bytes (25). A loop stops after so many failures *in a row* or a part of all, written in the program, and not after so many in all, nor at a number worked out (29). One hash of the five, and a random number without a seed (31).
- **The Open Agent Specification.** What an agent and a tool set could not say: notes for people beside them (1), a setting of the model that Leash does not know (7, 20), a certificate of one's own to show, or an authority of one's own (7, 24, 31), a part of a service as what may be reached (11, 20),
  that a server's tool must be there and take what the program says (12), more tries for a tool server (31), a pause before the next try that may be anything from nothing to the whole of it (8), instructions *added* to those of the agent it comes from (6). Who may hand a talk to whom is one list for all (25). A sign-in goes on where the place does not say that it checks the
  proof (30). A trace goes to one place, and carries what a service said in its refusal (34). A score is yes or no, and no model gives one (35). What is not there at all, or on purpose otherwise: `/v1/responses` and the signed requests of Oracle's cloud (7, 24); a value that stands where an output is
  missing, and a number that turns into a text by itself (2); one conversation that all share unasked (15); a store that the program writes to with SQL (27); a summary that the engine decides on (28); a year's notice before a word goes (29); a new kind of step from a plug-in (32); a key written in the
  program (33).

They also found some twenty faults, and as many messages or lines of the book that misled them. The worst: a value that doubles again and again used up all memory and ended the process, with every run in it; a key that a service said back reached the program, the model and the terminal; a mask of the policy was not kept in traces that carry the words.
Those are mended, and the [changelog](../../CHANGELOG.md) has them all.

**Since:** [`metadata`](../../docs/src/ch05-01-declaring.md) on an agent and a tool set (1); [`+=`](../../docs/src/ch05-03-variants.md) in a variant (6); [`parameters`](../../docs/src/ch05-01-declaring.md) for what Leash does not know (7, 20);
[`tls`](../../docs/src/ch08-01-declaring.md) for a certificate and an authority of one's own (7, 24, 31); more ways of spreading tries (8); an address with a path in what may be reached (11, 20); what a server's tool takes, held to what the program says, and a tool that is gone (12);
[arrows in `handoffs`](../../docs/src/ch08-05-together.md) (25); `pkce: required` (30); `tries` for a tool server (31); several places for a trace, with no customer's words unless asked for (34); a score that is a number, or a model's, and runs that were played as cases (35); the other four hashes, and
`random` with a seed (31 of the States Language); [a `trip` that counts in all](../../docs/src/ch03-05-control-flow.md#several-items-at-once), or at a number of the run (29), a list cut by its bytes (25), and a code for a setting that is given what it does not take (7 of the
States Language); [a `db` that changes rows](../../docs/src/ch08-08-databases.md#a-change-made-once) (27 of the Agent Specification). The next round rated it.

### The twenty-first: the Agent Specification again, and what was not whole

Three readers, who had the book and the compiler alone. Two rated the whole of the Open Agent Specification once more, 1 to 17 and 18 to 35. The third rated the three things of the Open Workflow Specification and the five of the Amazon States
Language that the twentieth had not called whole, and seven that it had, put among them. None was told what had been said before, and the criterion was the same.

| | Rated | `+` | `+/-` | `-` | The round before |
|---|---|---|---|---|---|
| Open Agent Specification | 35 | 22 | 13 | 0 | 15 and 20 |
| The two workflow languages, not whole before | 8 | 3 | 5 | 0 | 0 and 8 |
| The two workflow languages, whole before | 7 | 7 | 0 | 0 | 7 and 0 |
| **All** | **50** | **32** | **18** | **0** | |

So 37 of the 39 things of the Open Workflow Specification are met in full, and 28 of the 31 of the Amazon States Language. Each thing was read by one reader.

Their words are in `agent-spec`, [1 to 17](twentyfirst/agent-spec/RATINGS-01-17.md) and [18 to 35](twentyfirst/agent-spec/RATINGS-18-35.md), and in [`workflow`](twentyfirst/workflow/RATINGS.md), which holds `states` too, beside 63 programs. As before, what they wrote to show a refusal or a
fault alone (`probes`, `refused`, `bugs`, `try` in their words) is not here, nor are the scripts and most of the stand-ins of their real runs, nor any key or certificate. Three programs that need such a file, a repository or a server of theirs are left out with them
(07, 32 and O38).

What they found partly met, and why:

- **The Agent Specification.** Signing in to a model at Oracle's cloud as the machine, or at Google's with the file it gives (7, 24). A value of the call within a header or a body, and the method or the document's address as a value (11, 20). What was said in a talk between an agent and a person was lost to the
  conversation that all share (15). A certificate that is not believed was asked three times (20). No pause of one's own between two looks at a remote agent (24). Oracle's databases, a client's certificate for Postgres, a store in memory in the place of the real one (27). A long message of a person, and
  what a session brings from earlier runs, were not summed up by a setting (28). A year's notice before a word goes (29). PKCE without a hash, and the address that people come back to (30). New *kinds* of things from a plug-in (32). A key written in the program (33). A step was told to a trace only once it had ended (34). A case by its
  id, cases from a service, how many judges at once, what each score took (35).
- **The workflow languages.** Three protocols of nineteen (JMS, IBM MQ, Solace), a message that does not go out as a failure of the step, and what waited in a queue before the run began (O12). A document whose address is worked out in the run (O38). Very large and very small numbers (S4). A `trip` that stops *above* a
  share, not at it (S29). An id of version 4 (S31).

They found faults too. The worst: a key that two services share was cut out of what the first of them said back, and not the second; a test let two branches write one note, where every real run failed; a number like 1.5e-20 was read as 0 without a word. Those are mended, and the
[changelog](../../CHANGELOG.md) has them all.

**Since:** signing in [as the machine](../../docs/src/ch08-01-declaring.md#a-program-on-a-clouds-own-machine) at four clouds (7, 24); [a body and headers written out](../../docs/src/ch08-01-declaring.md#a-body-and-headers-written-out), and a method that the call says (11, 20); a talk's words in [the conversation of the workflow](../../docs/src/ch12-01-memory.md#one-conversation-for-a-whole-workflow) (15); an unknown
certificate asked once (20); `poll` for a remote agent (24); a client's certificate for a database (27); [`long_messages`](../../docs/src/ch05-01-declaring.md#summing-up-what-is-long), sessions summed up, and `reuse … at most` (28); [`redirect`](../../docs/src/ch08-06-accounts.md#what-the-service-has-to-know) (30);
[steps told to a trace as they begin](../../docs/src/ch15-02-serving.md#traces), with what each gave (34); [cases by id and from a service](../../docs/src/ch14-02-evals.md#cases-from-a-database-or-a-service), and [what each score took](../../docs/src/ch14-02-evals.md#what-each-score-took) (35); `emit … sent within` (O12); numbers of any size, to fifteen digits (S4); `trip over` (S29);
`uuid(4)` (S31). Nobody has rated any of this again.

Left as it is, on purpose: a key in the program, PKCE without a hash, a kind of step that a package invents. Oracle's databases and the three protocols have no driver here. And a year's notice is a promise that only the owner of the project can make.

### The twenty-second: what was not whole, once more

One reader, who had the book and the compiler alone. It rated 15 of the 18 things that the twenty-first had not called whole, and three that it had, put among them. It was told nothing of what had been said of any. The criterion was the same.

| | Rated | `+` | `+/-` | `-` | The round before |
|---|---|---|---|---|---|
| Open Agent Specification, not whole before | 11 | 5 | 6 | 0 | 0 and 11 |
| The two workflow languages, not whole before | 4 | 3 | 1 | 0 | 0 and 4 |
| Whole before | 3 | 3 | 0 | 0 | 3 and 0 |
| **All** | **18** | **11** | **7** | **0** | |

So the 31 things of the Amazon States Language are met in full, 27 of the 35 of the Open Agent Specification, and still 37 of the 39 of the Open Workflow Specification. Three were not asked about again, since nothing had changed there: versions and plug-ins (29 and 32 of the Agent Specification), and documents whose
address is worked out in the run (O38).

**Two of the eleven need a word.** A request whose method is a value of the call (`method "{verb}"`) was added while the reader was at work, and it was handed the newer compiler. With the one it began with, 11 and 20 stood at `+/-` for that alone. It says so itself, under both. It was also stopped once by a limit on its use, and went on
after it with the same notes.

[Its words](twentysecond/RATINGS.md) stand beside 16 programs. The two that need a certificate of a server that no longer runs (7 and 24) are left out, as are what shows a refusal alone, the stand-ins and the scripts of its real runs, and every key.

What it found partly met, and why:

- **The Agent Specification.** Oracle's own form of asking a model, and an endpoint that serves one model for one client (7). An agent that Oracle's cloud runs (24). Oracle's databases, and a store in memory that takes SQL (27). A service that is no MCP server and says itself where people sign in, and PKCE without a hash (30).
  A key written in the program (33). In a trace: how the model was asked to write, a word added to a conversation, and the pieces of an answer as they come (34).
- **The Open Workflow Specification.** The correlation id that a message of MQTT 5 has a place for (O12).

It found a grave fault too: a tool that writes to a database, `once` for each order, took the write as made when the program had been pointed at another database since. The run said it was written, and no row was there. That is mended, and the [changelog](../../CHANGELOG.md) has the rest.

**Since:** [models](../../docs/src/ch05-02-providers.md#models-that-oracles-cloud-keeps) (7) and [agents](../../docs/src/ch05-02-providers.md#an-agent-built-in-oracles-cloud) in Oracle's cloud (24), held to Oracle's own library and not tried there; [`issuer: discover`](../../docs/src/ch08-06-accounts.md#a-server-that-says-where-people-sign-in-issuer-discover) for any
`api` (30); settings and memory in [traces](../../docs/src/ch15-02-serving.md#traces) (34); correlation ids and the place of an answer, over MQTT 5 and AMQP (O12). Nobody has rated any of this again.

Left as it is: Oracle's databases have no driver here, and the pieces of an answer were in no trace (they can be since: `--trace-events pieces`). A key in the program and PKCE without a hash are refused on purpose.

### The twenty-third: what was left, and seven new features

One reader, who had the book and the compiler alone. First it rated what the last to rate each had not called whole: six things of the Open Agent Specification, two of the Open Workflow Specification and three patterns, with three things that had been whole,
drawn at random and put among them. It was told nothing of what had been said of any. The criterion was the same. Then it used, as somebody would who opens the book for the first time, seven features that nobody outside had seen, and tried to break them.

| | Rated | `+` | `+/-` | `-` | Before |
|---|---|---|---|---|---|
| Open Agent Specification, not whole before | 6 | 4 | 2 | 0 | 0 and 6 |
| Open Workflow Specification, not whole before | 2 | 2 | 0 | 0 | 0 and 2 |
| Patterns, partly met before | 3 | 0 | 3 | 0 | 0 and 3 |
| Whole before, drawn at random | 3 | 3 | 0 | 0 | 3 and 0 |
| **All** | **14** | **9** | **5** | **0** | |

So the 39 things of the Open Workflow Specification are met in full, and 31 of the 35 of the Open Agent Specification. Of the three patterns, nothing had changed, and nothing did. Versions and plug-ins (29 and 32 of the Agent Specification) were not asked about again.

Its words are in [`RATINGS.md`](twentythird/RATINGS.md) and [`FEATURES.md`](twentythird/FEATURES.md), beside 24 programs that are played with the others. Left out, as before, are what shows a refusal or a fault alone, the program that reads documents from an address of its own (O38), the stand-ins, the scripts and records of its real runs, and every key
and certificate. The words name some of these. One more, [`P27-datastores`](twentythird/with-a-database/P27-datastores/main.leash), wants a Postgres for its tests.

**Of the seven features, two held in all that it tried**: `leash test --crash`, and `wait until !other.status(id).alive`. In the others, and beside them, it found nine faults, the first two of them grave:

- A key with a `+` or a `/` in it, that a service said back as an address writes it, stood readable in the run's record, its trace and the terminal. (In 2.8.0 too.)
- `leash test --orders` never turned around the branches of a `parallel` that have names, and said `ok` to the hotel that sells its last room twice.
- `on fail` for two kinds counted its retries for each, and not together.
- `run begun` played a run that had been cancelled before.
- A record inside a `draft` had to be given whole. Half an answer was kept with a name that is no field, and spoiled the answer after it. A wrong answer to a question that was asked again was told that it had been answered. An empty list or text could not be sent from the page.
- One lost request to a `remote` agent used up its whole time.

These are mended, each with a test of its own, and so are some ten messages and lines of the book that misled it. Nobody has looked at any of it again. It asked no real model and no cloud: its stand-ins, and a Postgres and a broker on the same machine.

### The twenty-fourth: work that is ended early

One reader, who had the book and the compiler alone. It rated one pattern once more, *Cancel Region* (25), since `stop` had come to reach a step inside another branch. Then it was asked to break what ends work early: `stop`, `race`, `first`, `while`, a time limit, `leash cancel`, and
what is played then, `undo` and `on cancel`. It wrote 65 programs, and ran some of them against a service on the same machine, with the run killed again and again.

**The pattern stays at `+/-`.** `stop` ends whatever stands in another branch of a `parallel` around it, at any depth. It does not reach a step in another way of the same `race`, in the items of its own loop, inside a workflow that is `run`, or later in its own line. For these the program is written another way. So it is still
149 and 3 of the 152.

[Its words](twentyfourth/RATINGS.md) stand beside the 29 programs that pass today, also with the run killed at each line and with what is side by side turned around. The others it wrote are left out: they show a refusal, or something the book had not said and now does, or expect what is not so, or need its service.

**It found eight faults, some of them grave.** What had been booked by a way that lost its race could stay booked, with nobody told. `on error` was played for work that was stopped, each time the run was taken up. An `undo` was cut off by the time limit that had called for it, or played with no lock. A signal was lost with the work that had
heard it. They are mended, and the [changelog](../../CHANGELOG.md) has each. So are the messages and lines of the book that it says misled it, and a named `if` can be stopped now, as other blocks can. Two further faults came to light while these were mended: a `try` that began again found its queue empty, and `leash fork` repeated calls beside the step it went back to.

Its own programs were played again after that, the ones with a service too. Of those left out, nothing that still fails is a fault to us, and [the book](../../docs/src/ch11-05-side-by-side.md#what-becomes-of-the-others) says of each what happens. Nobody from outside has looked at it since.

### The twenty-fifth: the same pattern, and the same trouble

One reader, who had the book and the compiler alone, and was not told what had been said of either. `stop` had come to reach a step in another way of a `race`, and in the other items of a loop. It rated *Cancel Region* (25) once more, and then tried to break what ends work early, first of all the new reach.
Five of its programs it ran against a slow service on the same machine, more than 600 times in all, most of them killed or told to stop in the middle.

**The pattern is `+`.** One `stop` ended seven steps of different kinds, in a sequence, an `if`, a loop, a `race` and a nested `parallel`, and the rest went on. So it is 150 and 2 of the 152. What `stop` does not name it weighed too, a step inside a `run` and what comes later in its own line, and did not count it against the pattern.

[Its words](twentyfifth/RATINGS.md) stand beside the 80 programs that pass today, also with the run killed at each line. Seven of these it had written and not played; we did.

**It found three faults, and three places where the book left somebody wrong.** Two branches that stopped each other at the same moment could both be stopped, and one of them still sent its order. A `once` was left out where a `stop` named its loop, and what it is given had lost the mark of text from outside. An `undo` could take locks
in an order in which two runs wait for each other for ever. One of the programs it had not played showed a fourth: a loop over a queue, stopped by its name, kept what it had taken. All are mended, each with a test. The twelve programs it left for what falls due at one moment were played 40 times each, and all held.
Where an `undo` stands ahead of a call that is stopped by its name, `leash analyze` says now that it is not played. Nobody from outside has looked at any of this since.

## What is still not whole

What the last reader of each called partly met, all rounds together, and why it stands so. None is missing altogether.

| What | From | Why it stands |
|---|---|---|
| A branch goes back to a place in another, in any shape of loops | pattern 38 | A program is made of blocks, and that is what lets the compiler say what is held, undone and paid at each line. A net can be written, with signals, as the reader did |
| Any step takes a copy of a source and gives it back at its end | data pattern 29 | It is so for a memory and a task. For a database or a service the program writes the two halves, for only it knows what to do when somebody else wrote between them |
| Sound that comes and goes while it is made | AWS, speech | No model is asked over a line that stays open both ways |
| Oracle's databases | Agent Specification 27 | There is no driver for them here. A service or an MCP server in front of one is the way |
| A year's notice before a word goes | Agent Specification 29 | A promise that only the owner of the project can make |
| New kinds of steps from a plug-in | Agent Specification 32 | On purpose: what the compiler does not know it cannot check. A package brings workflows, tools and agents |
| The pieces of a tool's answer in a trace | Agent Specification 34 | A tool of a program answers whole. (Added since, and rated by nobody: a model's turn is told to a trace as it begins, and with `--trace-events pieces` each piece of its answer) |

On purpose otherwise, where the readers called the whole met: a key is never written in a program, and a sign-in is always made with a hashed proof (PKCE with S256).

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
- **"Since" is our word**, but for the seventh, the eighth, the ninth and the tenth round, where other readers judged it: of 68 things that had not been the same, 43 were by then, of 45, 38, of the ninth's 55, 51, and of the tenth's 49, 40.
- **What was changed in the programs since**, beside the layout (`leash fmt`): `first/openai-guardrails` sent itself a
  signal in a test, to get round a fault that is mended. `first/langchain-async-subagents` says `.vouch` three times, for texts
  that the compiler now holds to be somebody else's. `sixth/langgraph-functional-api` had a `main` that nothing used.
  And six tests of five programs (`langgraph-fault-tolerance` of the first three rounds, `inngest-issue-triage`, `langchain-browser-use`
  of the seventh) kept an answer for a call that was never made, which a test may no longer do in silence.
  `seventh/temporal-weather-mcp` said that its tool may answer nothing (`-> Json?`), and then an address that is not there (404)
  is that nothing, in a run and now in a test too: it says `-> Json`, and is asked again as its page has it.
  `eighth/temporal-fast-slow-retries` returned `slow ?? ""` where `slow` is never none, which is refused now: it returns `slow`.
  `fifth/temporal-claim-check` and `fifth/inngest-coding-agent` gave an id that no step makes, and `ninth/langsmith-goals` kept two records in the order in which they
  would be read, where the last kept is now the newest.
  `seventh/pydantic-sql-gen` sent a history whose `role` was any text, which was always refused and had slipped through: it has a type of two now.
  `twentieth/agent-spec/29-version` looked for "Leash 2.8" in its result, the version of that day: it looks for "Leash 2." now.
- The texts, prompts and styles in these programs are those of the pages they follow, and belong to their authors.

## Play them again

```bash
leash test compare/published/second/temporal-saga
```

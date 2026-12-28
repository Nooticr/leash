# Knowledge

A support desk must answer from the shop's policies, not from what a model
thinks a shop's policy usually is. And it must be able to say which policy
it answered from, so that a check, and later a person, can verify it. A
`knowledge` source is text the program holds, found by the engine before the
task's model is asked, and given to the task as numbered passages. The model
cites them by id, and an `ensure` checks that every cited id was among those
given.

This section gives the desk of [the previous section](ch12-01-memory.md) the
shop's policies.

## The files

The policies are plain Markdown files in the program's folder:

```text
main.leash
kb/policies/returns.md
kb/policies/shipping.md
```

`kb/policies/returns.md` holds:

```text
# Returns

You may return an item within 30 days of delivery, unused and in its box.
Return shipping is free for orders over 50 euros; below that, the customer
pays it.

## Refunds

A refund goes back to the card the customer paid with, within 5 business
days of our receiving the parcel. We never refund to a different card, an
account or in cash.

## Damaged items

An item that arrived damaged is replaced or refunded at once, with no need to
send it back. Ask for a photo of the damage first.
```

and `shipping.md` the shipping times and what happens to a lost parcel.

## A source, and a task that knows it

*Listing 12-7: answering from the policies (main.leash, with its `kb` folder)*

```leash,fragment
use roles { owner }

agent care {
  provider: openai
  url:      "http://127.0.0.1:9/v1"
  model:    "qwen2.5:0.5b"
}

knowledge policies {
  from:  "kb/policies/*.md"
  index: bm25
}

type Answer { text: Text, sources: List<Text> }

workflow ask(question: Text) -> Text {
  agent: care
  on fail { ask owner "Answer this question yourself" { retry | provide | abort } }
  task answer -> a: Answer {
    goal:  "Answer from the policies: {question}"
    knows: [policies top 3 about question]
    ensure a.sources.len >= 1                        else "cite at least one passage"
    ensure a.sources.all(s => policies.contains(s))  else "cite only the passages you were given"
    ensure a.text.words >= 3
  }
  return a.text
}

test "an answer cites what it was given" {
  run ask(question: "When is my refund paid back to my card?") as owner
  task answer returns Answer { text: "Within 5 business days of our receiving the parcel.", sources: ["returns.md#refunds"] }
  expect done
  expect event knowledge.retrieved in answer
}

test "a passage it was not given is refused" {
  run ask(question: "When is my refund paid back to my card?") as owner
  task answer returns Answer { text: "Within 90 days.", sources: ["returns.md#ninety"] }
  answer answer with abort
  expect failed
  expect event ensure.failed in answer
}
```

This listing is a whole program, but it reads files beside it, so it is
shown as a fragment here; it passes `leash check` in its folder.

The declaration has this form:

```leash,fragment
knowledge <name> {
  from:  "<path or glob, from this file's folder>"
  index: bm25
  lock
}
knowledge <name> { from tool <set>.<tool> }
```

- `from: "kb/policies/*.md"` is a path or a glob (`*`, `?`, `**`), read from
  the folder of the file that declares the source. A file outside the
  program's folder is refused.
- `index: bm25` is the index: passages ranked by the words they share with
  the question (below). `index: meaning by embedder` ranks them by what they
  mean ([By meaning](#by-meaning)).
- `lock`, optional, pins each file by its hash (below).

And the task says what it knows:

```leash,fragment
knows: [<source> top <N> [about <words>]]
```

`knows: [policies top 3 about question]` asks the engine to find the three
passages that best answer the words of `question`, before the model is
asked, and put them in front of the agent. With no `about`, the words are
the task's goal.

In the task's goal, `ensure`s and `reads`, `policies` is then a
`List<Text>`: the ids of the passages found. That is what makes the second
`ensure` possible: `a.sources.all(s => policies.contains(s))` says that every
source the answer cites was among the passages given. A model cannot cite a
policy it was not shown, and an answer that invents one is refused, as the
second test shows.

## Passages and their ids

The engine cuts each file at its Markdown headings (a long part also at blank
lines, past about two hundred words). Each passage has an id: the file's
name, then `#`, then the heading's slug. `returns.md` gives three:
`returns.md#returns`, `returns.md#refunds` and `returns.md#damaged-items`.
The id is what a model cites, what a check reads, and what a person looks up.

`leash knowledge` shows what a source holds, and what it would find:

```bash
$ leash knowledge . check
policies: 2 file(s), 5 passage(s)
$ leash knowledge . search policies "when is my refund paid back to my card"
```

```text
returns.md#refunds                5.732  ## Refunds

A refund goes back to the card the customer paid with, within 5 busi…
returns.md#damaged-items          0.897  ## Damaged items

An item that arrived damaged is replaced or refunded at once, …
shipping.md#lost-parcels          0.875  ## Lost parcels

A parcel that has not arrived 10 working days after it left is …
```

## Found by BM25

The passages are ranked by BM25: a passage scores higher when it shares more
of the question's words, and rarer words count for more. The words are taken
in lower case, plurals taken off, the words every text has left out, and a
heading counts twice. It is written in plain Rust inside the engine, with no
service to call and no model: **the same words and the same files give the
same passages in the same order**, on every machine. A passage that shares
no word with the question is not an answer, so fewer than `top` may be found.

BM25 is the default for a reason: it can be explained, played again and
audited, and it needs no model. Ranking by words has a cost you should know: a
question phrased unlike the policy finds the wrong passage. Asked "how long
does a refund take", the same source ranks the shipping times first, because
they share "takes"; "when is my refund paid back to my card" finds the refund
passage. `leash knowledge search` is the way to try the questions your
customers ask.

## By meaning

When your customers' words are not the policy's, rank the passages by what
they mean. An agent that `does: embedding` turns each passage and each
question into a vector of numbers, and the passages whose vectors point the
same way as the question's come first:

```leash,fragment
agent embedder { provider: local  model: hub::embedding::nomic_embed_v1_5 }

knowledge policies {
  from:  "kb/policies/*.md"
  index: meaning by embedder
}
```

`hub::embedding::nomic_embed_v1_5` is an 84 MB model the engine serves with
`llama-server --embeddings`, as it serves a model that answers in words; an
`openai` agent with a `url` and `does: embedding` reaches any server that
answers OpenAI's `/embeddings`. Every passage is now an answer, the nearest
first, so "cash credited when?" can find the passage on refunds, which shares
none of its words. The passages are embedded once, and again only where the files change: what the
model made of them is kept in `board.json.vectors/`, beside the runs (delete it and it is made again). The question
is embedded each time, and the journal keeps what the task was given (`knowledge.retrieved`
with `"index": "meaning"`), so a run played again asks no model.

`leash test` asks no model either: a stand-in that hashes each word plays the
embedding agent, and finds the passages that share words. A test checks what
your program does with the passages; how well a model finds them is measured
by playing the program on the questions you expect.

## On the journal

The search is made once, as the task begins, and goes on the journal as
`knowledge.retrieved`. Here is a real run, with the owner answering in the
model's place:

```bash
$ leash run . ask question="When is my refund paid back to my card?" --journal runs/q1.jsonl
```

```text
#1    1             ask              run.started         ask by owner  plan caa6b226a3f2…
#2    1             ask              workflow.started    
#3    1.1           answer           knowledge.retrieved policies: 3 passage(s) for "When is my refund paid back to my card?"
#4    1.1           answer           task.started        attempt 1  agent care
#5    1.1           answer           turn.asked          turn 0 of care (qwen2.5:0.5b)
#6    1.1           answer           task.attempt_failed unavailable: agent `care`: http://127.0.0.1:9/v1/chat/completions could not be reached (Connection Fail
#7    1.1           answer           ask.waiting         owner: Answer this question yourself  [retry | provide | abort]
-- waiting for a human
   1.1  owner: Answer this question yourself  [retry | provide | abort]
```

```bash
$ leash answer runs/q1.jsonl 1.1 provide --as owner --value '{"text":"Within 5 business days of our receiving the parcel.","sources":["returns.md#refunds"]}' --program .
recorded: owner answered `provide` to 1.1. Run again with the same journal to continue.
$ leash run . ask --journal runs/q1.jsonl
```

```text
-- resuming: 8 event(s) already in the journal
#9    1.1           answer           ensure.passed       a.sources.len >= 1
#10   1.1           answer           ensure.passed       a.sources.all(s => policies.contains(s))
#11   1.1           answer           ensure.passed       a.text.words >= 3
#12   1.1           answer           task.done           by owner  {"text":"Within 5 business days of our receiving the parcel.…
#13   1             ask              workflow.done       
#14   1             ask              run.done            Within 5 business days of our receiving the parcel.
-- done
"Within 5 business days of our receiving the parcel."
```

The `knowledge.retrieved` line holds the source, the words asked, `top`, and
for each passage its id, the hash of its text, its score and the text itself.
Its data, from `runs/q1.jsonl` (cut short):

```text
{"source": "policies", "index": "bm25", "query": "When is my refund paid back to my card?", "top": 3, "untrusted": false, "chunks": [{"id": "returns.md#refunds", "sha": "b4019b6833c4cafdb24ccf448388e5587a41fe4c7b6f567286c2c6e5e40d8dda", "score": 5.732, "text": "## Refunds\n\nA refund goes back to the card the customer paid with, within 5 business\ndays of our receiving the parcel. We never refund to a different card, an\naccount or in cash."}, …
```

So what a run was given is what its journal says, whatever happens to the
files later. A run that is resumed or played again finds the passages there
and does not search again.

## The files are the program: `knowledge.lock`

A changed refund policy changes what the desk answers. Leash treats the files
of a source as part of the program: every file is read as the program is
read, the plan's fingerprint covers each file's path and hash, a kept version
of the program copies them, and a run goes on with the files it began with.

`lock` goes one step further: a person says "these files, exactly". Add it to
the source:

```leash,fragment
knowledge policies {
  from:  "kb/policies/*.md"
  index: bm25
  lock
}
```

With no lock file yet, the program is not loaded:

```bash
$ leash check .
knowledge `policies` says `lock`, and there is no knowledge.lock: `leash knowledge <program> lock` writes it
1 error(s): nothing was run
$ leash knowledge . lock
policies: 2 file(s) locked
written to /…/knowledge.lock
$ cat knowledge.lock
# knowledge.lock: the files each knowledge source holds, by hash. `leash knowledge <program> lock` writes it.
policies	kb/policies/returns.md	92072548e50430a866df1febd88a54a63f2685aaf755fe214d6ab91fc0ef4ff0
policies	kb/policies/shipping.md	1246e1ef234bd2215ffd210727e092ea47f756ef490e85b959870a446af31fb6
$ leash check .
ok: 1 workflow(s), 1 agent(s), 2 test(s) in 1 file(s)
$ leash knowledge . check
policies: 2 file(s), 5 passage(s), locked
```

(`leash knowledge lock .`, in the order `leash models lock` and `leash tools
lock` are written, does the same.)

`knowledge.lock` is committed with the program. Someone edits a policy
without locking it again:

```bash
$ echo "Ask for a photo of the damage first, always." >> kb/policies/returns.md
$ leash check .
knowledge `policies`: `kb/policies/returns.md` is not the file knowledge.lock pinned (its hash changed)
if the change is meant, `leash knowledge <program> lock` pins the files as they are now
2 error(s): nothing was run
```

A file changed, added or taken away stops the program from loading, and says
which. Running `leash knowledge . lock` again is the person's yes to what is
now in the files, and the change shows in review like any change to the
code.

## Knowledge from a tool

Some knowledge lives in a service: a help centre, a wiki. A source can be
asked of a tool:

*Listing 12-8: knowledge asked of a tool (main.leash)*

```leash
agent care { provider: local  model: hub::text::qwen_0_5b }
use roles { owner }

api crm {
  url: "https://crm.example/api"
  tool search_articles(query: Text, limit: Int) -> Text get "/articles" "Search the help articles."
}

knowledge articles { from tool crm.search_articles }

type Answer { text: Text, sources: List<Text> }

workflow ask(question: Text) -> Text {
  agent: care
  on fail { retry 1  notify owner "unanswered"  abort }
  task answer -> a: Answer {
    goal:  "Answer from the help articles: {question}"
    knows: [articles top 3 about question]
    ensure a.sources.len >= 1                         else "cite a source"
    ensure a.sources.all(s => articles.contains(s))   else "cite only the articles you were given"
    ensure a.text.words >= 3
  }
  return a.text
}

test "an answer cites what it was given" {
  run ask(question: "How long does a refund take?") as owner
  tool search_articles returns "[{\"id\": \"a-1\", \"text\": \"Refunds take five business days.\"}]"
  task answer returns Answer { text: "Five business days.", sources: ["a-1"] }
  expect done
  expect event knowledge.retrieved in answer
}
```

The engine calls the tool before the model, with `query` (the words asked)
and, if the tool takes one, `limit` (the `top`). The tool takes `query:
Text`, only reads, and has a contract. The call goes through the policy's
gates and limits like any call, and is on the journal as one. What it
answers is read as passages: a list of texts, of records with `id` and
`text` (or `title` and `body`), or plain text, a passage a paragraph.

There is one difference that matters. Files in the program's folder are the
program's own text. What a service answers is **untrusted**: someone outside
wrote it. So a task given such passages is a task that reads untrusted text,
and may not be offered a tool that acts:

*Listing 12-9: knowledge from a tool, and a tool that acts (main.leash)*

```leash,fails
use roles { owner }
agent care { provider: local  model: hub::text::qwen_0_5b }
api crm {
  url: "https://crm.example/api"
  tool search_articles(query: Text, limit: Int) -> Text get "/articles" "Search the help articles."
  tool tag_article(query: Text) -> Text once post "/tags" "Tag an article."
}
type Answer { text: Text, sources: List<Text> }
knowledge articles { from tool crm.search_articles }
workflow ask(question: Text) -> Text {
  agent: care
  on fail { retry 1  notify owner "unanswered"  abort }
  task answer -> a: Answer {
    goal:  "Answer from the help articles: {question}"
    knows: [articles top 3 about question]
    tools: [tag_article]
    ensure a.sources.all(s => articles.contains(s))
  }
  return a.text
}
```

```text
main.leash:13:8: task `answer` reads untrusted text (knowledge `articles`, which comes from the tool `crm.search_articles`) and is offered `crm.tag_article`, which acts. What a task reads can tell its agent what to call, and with what: give the tool to a task that reads nothing untrusted and hand it values the program has checked, or have a person approve each call (`approve tool_call crm.tag_article by <role>` in the `policy`)
```

And the tool of a source must only read:

*Listing 12-10: a source asked of a tool that acts (main.leash)*

```leash,fails
use roles { owner }
agent care { provider: local  model: hub::text::qwen_0_5b }
api crm {
  url: "https://crm.example/api"
  tool search_articles(query: Text, limit: Int) -> Text get "/articles" "Search the help articles."
  tool tag_article(query: Text) -> Text once post "/tags" "Tag an article."
}
type Answer { text: Text, sources: List<Text> }
knowledge articles { from tool crm.tag_article }
main(x: Text = "a") { return x }
```

```text
main.leash:9:11: knowledge `articles`: `crm.tag_article` acts: a tool the engine calls before a model is asked only reads (`get`, or `reads` on a `post`)
```

A task that names a source the program does not have is refused too
(`knows: [policies]`: no knowledge source of that name).

## Summary

- A `knowledge` source is text the program holds: files of its folder, or a
  tool that reads.
- `knows: [source top N about words]` finds passages by BM25 before the model
  is asked; the same words and files always give the same passages.
  `index: meaning by <agent>` finds them by what they mean instead.
- Passages have ids (`returns.md#refunds`); an `ensure` over the source's
  name checks that every citation was among those given.
- The files are part of the program; `lock` and `knowledge.lock` pin them by
  hash.
- What a tool answers is untrusted.

The next section, [Notes and carried work](ch12-03-notes.md), covers what a
workflow keeps for itself between its own runs.

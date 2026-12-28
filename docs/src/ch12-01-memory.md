# Memory and sessions

A `memory` is what a program learns about one *subject* (one customer, one
order, one repository) and needs the next time it meets that subject. A
`session` is the same idea for one conversation: the last turns of what was
said. Both are read by the task that needs them, before its model is asked,
and written by the engine after the task's checks have passed. A model never
writes them directly.

This section builds a support desk that remembers each customer.

## Declaring a memory

*Listing 12-1: a desk that remembers its customers (main.leash)*

```leash
use roles { owner }

agent care {
  provider: openai
  url:      "http://127.0.0.1:9/v1"
  model:    "qwen2.5:0.5b"
}

type Lang = "en" | "de" | "fr"

type Profile {
  customer_id: Text
  language:    Lang?
  visits:      Int
  last_words:  Text untrusted
}

memory customer: Profile by customer_id {
  keep 365d
  redact emails after 30d
  erase on request
}

type Ticket { customer_id: Text, text: Text untrusted }
type Reply  { text: Text, language: Lang }

workflow handle(ticket: Ticket) -> Text {
  agent: care
  on fail { ask owner "Answer this ticket yourself" { retry | provide | abort } }
  task reply -> r: Reply {
    goal: "Answer {ticket.text}. They came {customer.visits} time(s) before."
    reads:     [customer(ticket.customer_id)]
    remembers: customer(ticket.customer_id) {
      language,
      visits:     customer.visits + 1,
      last_words: ticket.text
    }
    ensure r.text.words >= 3 else "a sentence, not a word"
  }
  return r.text
}
```

As in the [chapter on failures](ch10-01-on-fail.md), the agent points at an
address where nothing listens, and `on fail` asks the owner to write the
answer. That lets us play real runs with no model: the owner's answer goes
through the same checks, and the same memory, as a model's would.

### The record

`Profile` is the record kept for each customer. Its fields are chosen so that
a customer nobody has written about yet still has a value, the *blank* of its
type: nothing in a text, 0 in a number, false, an empty list, `none` in an
optional. So each field is a `Text`, an `Int`, a `Bool`, a list, an optional,
or a record of these. `language` is one of a few texts, so it is written
`Lang?`: none until someone writes it.

`last_words` holds what the customer wrote. That text came from outside the
program, and a model that read it may have been told what to say: it is
*untrusted* ([Untrusted text and acting tools](ch08-02-untrusted.md)). Keeping
it for a year does not make it the program's own. So the field says
`untrusted`, and a later task that reads the memory is treated as reading
untrusted text.

A record holds what the next run must know, **512 KB at most** as JSON: a long message and its answer; a task or a step that would write more fails, and says so.
A list that grows with every message does not belong in one record: keep a record for each message, under a key of its own
(`remember message(uuid()) { thread  text }`), and read them back with
[`recall message where message.thread == thread`](#reading-and-writing-without-an-agent).

### The declaration

The form:

```leash,fragment
memory <name>: <record type> by <field> {
  keep <duration>
  redact <emails | phones | cards | ibans | ssns>, … after <duration>
  erase on request
}
```

- `customer` is the memory's name; `Profile` its record; `by customer_id`
  the field that names a subject, a text or a number.
- `keep 365d` drops a subject nobody has written about for a year.
- `redact emails after 30d` takes these kinds of personal data out of what is
  kept, thirty days after the last write.
- `erase on request` lets a person forget one subject on demand (below).

The three settings are optional; each is a promise the program makes about
what it keeps, written where everyone who reads the program sees it.

### Reading: `reads`

`reads: [customer(ticket.customer_id)]` gives the task a value named
`customer`, of type `Profile`: the record of that customer, as it stands when
the task begins. The goal reads it (`{customer.visits}`), and so may the
`ensure`s and the `remembers`. The agent is shown it along with the rest of
what the task reads. The read happens once, before the first attempt, and
goes on the journal with the version it had.

A task that needs the record only sometimes says when: `reads: [chat(ticket.id) when
sort == "follow_up"]`. The condition is a `Bool` the program holds, worked out as the task
begins. Where it is false nothing is read, and the task is given what it would find if
nothing were kept: a blank record, an empty conversation, an empty list for `similar(q)
top 3 when …`. The task is written once, and its agent is not shown, or charged for, a
history it has no use for.

### Writing: `remembers`

`remembers: customer(ticket.customer_id) { … }` says what the task proposes
to keep, field by field:

- `language` alone is short for `language: r.language`, the field of the
  task's result with the same name;
- `visits: customer.visits + 1` is any expression of the program;
- `last_words: ticket.text` keeps the ticket.

The proposal is worked out **only when the task's result is in and every
`ensure` has passed**. A reply that failed its checks, or a task that was
abandoned, writes nothing. Then the engine writes the record, held to the
version the task read: if another run wrote this customer in the meantime,
the write fails, on record, and nothing is overwritten. A task may write several
memories, a `remembers` for each: all of them are written, or none is.

That failure ends the run, whose model has answered already: no `on fail` tries it again,
since the answer was made from what is no longer so. Where two runs for one customer are
to be expected (two messages in a minute), have them take turns with a
[lock](ch12-04-locks.md) around the task. The second then reads what the first wrote:

```leash,fragment
lock mind(customer: Text)
...
hold mind(ticket.customer_id) {
  task reply -> r: Reply { ... reads: [customer(ticket.customer_id)]  remembers: ... }
}
```

## A real run

A first ticket from customer `c-42`:

```bash
$ leash run . handle --input '{"ticket":{"customer_id":"c-42","text":"Where is my parcel?"}}' --journal runs/t1.jsonl
```

```text
#1    1             handle           run.started         handle by owner  plan 7ecf17a90e0b…
#2    1             handle           workflow.started    
#3    1.1           reply            memory.read         customer c-42: version 0
#4    1.1           reply            task.started        attempt 1  agent care
#5    1.1           reply            turn.asked          turn 0 of care (qwen2.5:0.5b)
#6    1.1           reply            task.attempt_failed unavailable: agent `care`: http://127.0.0.1:9/v1/chat/completions could not be reached (Conne
#7    1.1           reply            ask.waiting         owner: Answer this ticket yourself  [retry | provide | abort]
-- waiting for a human
   1.1  owner: Answer this ticket yourself  [retry | provide | abort]
```

Line 3: the customer was read before the model was asked, at version 0,
which means nobody has written about them. The owner answers in the agent's
place:

```bash
$ leash answer runs/t1.jsonl 1.1 provide --as owner --value '{"text":"Your parcel left on Monday and arrives tomorrow.","language":"en"}' --program .
recorded: owner answered `provide` to 1.1. Run again with the same journal to continue.
$ leash run . handle --journal runs/t1.jsonl
```

```text
-- resuming: 8 event(s) already in the journal
#9    1.1           reply            ensure.passed       r.text.words >= 3
#10   1.1           reply            task.done           by owner  {"text":"Your parcel left on Monday and arrives tomorrow.","…
#11   1.1           reply            memory.written      customer c-42: now version 1
#12   1             handle           workflow.done       
#13   1             handle           run.done            Your parcel left on Monday and arrives tomorrow.
-- done
"Your parcel left on Monday and arrives tomorrow."
```

The order is the point: the `ensure` passed (line 9), the task was done
(line 10), and only then was the memory written (line 11). `leash memory`
shows what is kept:

```bash
$ leash memory . --runs runs
customer         memory   1 subject(s), named by `customer_id`, erase on request
$ leash memory . list customer --runs runs
c-42                 version 1 2026-12-14 19:51:02Z
$ leash memory . show customer c-42 --runs runs
`customer` for `c-42`: version 1, written 2026-12-14 19:51:02Z by 1a2761bbc42-430-0
{
  "customer_id": "c-42",
  "language": "en",
  "visits": 1,
  "last_words": "Where is my parcel?"
}
```

The same customer writes again, in another run:

```bash
$ leash run . handle --input '{"ticket":{"customer_id":"c-42","text":"And my refund?"}}' --journal runs/t2.jsonl
```

```text
#1    1             handle           run.started         handle by owner  plan 7ecf17a90e0b…
#2    1             handle           workflow.started    
#3    1.1           reply            memory.read         customer c-42: version 1
#4    1.1           reply            task.started        attempt 1  agent care
#5    1.1           reply            turn.asked          turn 0 of care (qwen2.5:0.5b)
#6    1.1           reply            task.attempt_failed unavailable: agent `care`: http://127.0.0.1:9/v1/chat/completions could not be reached (Conne
#7    1.1           reply            ask.waiting         owner: Answer this ticket yourself  [retry | provide | abort]
-- waiting for a human
   1.1  owner: Answer this ticket yourself  [retry | provide | abort]
```

This time the task read version 1, so its goal said "They came 1 time(s)
before". Once answered, the record is at version 2, with `visits: 2` and
`last_words: "And my refund?"`.

Within one run, a subject the run has already read or written is not asked
of the store again: a second task of the same run sees what the first one
stored. A run that is resumed, or played again, reads the journal and does
not reach the store at all.

## Forgetting a customer

A customer asks to be forgotten. Because the memory says `erase on request`,
a person may do it:

```bash
$ leash memory . erase customer c-42 --runs runs
erased `customer` for `c-42`: now version 3; 2 journal(s) of finished runs lost what they held of it
$ leash memory . show customer c-42 --runs runs
`customer` for `c-42`: erased (version 3, 2026-12-14 19:51:06Z)
```

An erasure writes a *tombstone*: a version that holds nothing, read
afterwards as the blank, and counted as a write, so that a run that had read
the subject before cannot write over the erasure. It also takes the
subject's value out of what finished journals under `--runs` hold of it (the
`memory.read`, the `memory.written`, and what `task.done` proposed), leaving
the events and their order. The erasure is itself on record, in
`memory.erasures.journal` beside the runs. What a task *made* of the value (a
reply that quotes it, or the ticket the run was given as input) is the run's
own input and result, and is held by the policy's `keep journals` and
`redact`.

A memory that does not say `erase on request` cannot be erased by hand:

```bash
$ leash memory . erase customer c-42 --runs runs
`customer` does not say `erase on request`: a memory that a person may ask to have forgotten declares it, so that the program a run was planned from says so
```

The program says what may be forgotten, so that the plan the people read is
what the engine does. On a server, the same commands are `GET /memory`,
`GET /memory/customer/c-42` and `DELETE /memory/customer/c-42`, a name written as addresses write
it (`ana%40shop.com`). The answer says whether there was anything: `"existed": true`.

## What the compiler refuses

The rules above are checked before anything runs.

Untrusted text into a field that is not marked so:

*Listing 12-2: keeping a ticket in a trusted field (main.leash)*

```leash,fails
use roles { owner }
agent care { provider: local  model: hub::text::qwen_0_5b }
type Profile { customer_id: Text, visits: Int, last_words: Text }
type Ticket { customer_id: Text, text: Text untrusted }
memory customer: Profile by customer_id { keep 365d }
workflow handle(ticket: Ticket) -> Text {
  agent: care
  on fail { retry 1  notify owner "unanswered"  abort }
  task reply -> r: Text {
    goal: "Answer {ticket.text}"
    reads:     [customer(ticket.customer_id)]
    remembers: customer(ticket.customer_id) { visits: customer.visits + 1, last_words: ticket.text }
    ensure r.words >= 3
  }
  return r
}
```

```text
main.leash:12:5: `remembers: customer` writes untrusted text into `last_words`: the field `text` of `Ticket`, marked untrusted. A memory is read by a later run as the program's own: mark `last_words` `untrusted` in `Profile`, narrow the text to a choice type, or say why it is safe with `.vouch("...")`
```

A write without a read, which could not be held to a version:

*Listing 12-3: remembering a subject the task did not read (main.leash)*

```leash,fails
use roles { owner }
agent care { provider: local  model: hub::text::qwen_0_5b }
type Profile { customer_id: Text, visits: Int, last_words: Text }
type Ticket { customer_id: Text, text: Text untrusted }
memory customer: Profile by customer_id { keep 365d }
workflow handle(ticket: Ticket) -> Text {
  agent: care
  on fail { retry 1  notify owner "unanswered"  abort }
  task reply -> r: Text {
    goal: "Answer {ticket.text}"
    remembers: customer(ticket.customer_id) { visits: customer.visits + 1 }
    ensure r.words >= 3
  }
  return r
}
```

```text
main.leash:11:16: task `reply` writes `customer` without reading it: a write is held to the version the task read, so add `customer(ticket.customer_id)` to its `reads`
```

A field the record does not have:

*Listing 12-4: a field that is not there (main.leash)*

```leash,fails
use roles { owner }
agent care { provider: local  model: hub::text::qwen_0_5b }
type Profile { customer_id: Text, visits: Int, last_words: Text }
type Ticket { customer_id: Text, text: Text untrusted }
memory customer: Profile by customer_id { keep 365d }
workflow handle(ticket: Ticket) -> Text {
  agent: care
  on fail { retry 1  notify owner "unanswered"  abort }
  task reply -> r: Text {
    goal: "Answer {ticket.text}"
    reads:     [customer(ticket.customer_id)]
    remembers: customer(ticket.customer_id) { mood: "fine" }
    ensure r.words >= 3
  }
  return r
}
```

```text
main.leash:12:5: `remembers: customer`: `Profile` has no field `mood`
```

And a key field the record does not have:

*Listing 12-5: naming subjects by a missing field (main.leash)*

```leash,fails
use roles { owner }
type Profile { name: Text, visits: Int }
memory customer: Profile by customer_id { keep 365d }
main(x: Text = "a") { return x }
```

```text
main.leash:3:8: memory `customer` names its subjects by `customer_id`, and `Profile` has no such field
```

A task that is open (`explore`) may not `remembers`: remember what the picked
candidate says, in a task after it.

## Reading and writing without an agent

`reads` and `remembers` belong to a task, and a task asks a model. Much of what a program remembers has no
model in it: a page counts a visit, a button takes a preference back, a workflow looks somebody up to choose a
branch. Three steps do that: `recall`, `remember` and `forget`.

*Listing 12-5a: visits, likes, and who comes often (main.leash)*

```leash
use roles { owner, customer_app }

type Person {
  id:     Text
  name:   Text
  visits: Int
  likes:  List<Text>
}

memory people: Person by id {
  keep 365d
  erase on request
}

session chat by person { window 20 turns }

// A page that somebody opens: no agent has a part in it.
workflow visit(id: Text, name: Text) -> Text {
  recall people(id) -> before
  remember people(id) { name  visits: people.visits + 1 }
  return match before {
    none   => "Hello, {name}. Your first visit."
    person => "Hello again, {name}. Visit {person.visits + 1}."
  }
}

workflow likes(id: Text, what: Text) -> Int {
  remember people(id) { likes: (people.likes + [what]).unique }
  recall people(id) -> now
  return now?.likes?.len ?? 0
}

workflow regulars() -> List<Text> {
  recall people where people.visits >= 3 top 50 -> often
  return often.map(p => p.name)
}

workflow forget_me(id: Text) -> Text {
  forget people(id)
  return "Nothing is kept of you."
}

test "a visit is counted" {
  given people("u-1") = Person { id: "u-1", name: "Ana", visits: 2, likes: [] }
  run visit(id: "u-1", name: "Ana") as owner
  expect result == "Hello again, Ana. Visit 3."
  expect people.first.visits == 3
}

test "a stranger is one" {
  run visit(id: "u-9", name: "Bo") as owner
  expect result == "Hello, Bo. Your first visit."
}

test "a thing is liked once" {
  given people("u-1") = Person { id: "u-1", name: "Ana", visits: 2, likes: ["tea"] }
  run likes(id: "u-1", what: "tea") as owner
  expect result == 1
}

test "who comes often" {
  given people("u-1") = Person { id: "u-1", name: "Ana", visits: 9, likes: [] }
  given people("u-2") = Person { id: "u-2", name: "Bo", visits: 1, likes: [] }
  run regulars() as owner
  expect result == ["Ana"]
}

test "nothing is left" {
  given people("u-1") = Person { id: "u-1", name: "Ana", visits: 9, likes: [] }
  run forget_me(id: "u-1") as owner
  expect people.len == 0
}
```

```bash
leash run . visit id=u-1 name=Ana --runs runs
leash run . visit id=u-1 name=Ana --runs runs
```

```text
"Hello, Ana. Your first visit."
"Hello again, Ana. Visit 2."
```

**`recall people(id) -> before`** looks the subject up at that moment. The answer is a `Person?`: `none` where nobody
wrote, or where the subject was forgotten. A task's `reads` gives a blank record there; a step lets you tell the two
apart. Reached again, in a loop, it looks again.

**`recall people where people.visits >= 3 top 50 -> often`** goes over all of them, and gives those the condition
holds for, the last written first. In the condition, `people` is the subject looked at. Without `top` it is 100 at most.
Where the memory says `recall by`, `recall cases similar(problem) top 3 -> near` finds the nearest in meaning, and the two go
together: `similar(problem) top 3 where cases.open`. A task's `reads` takes a `where` in the same way.

**`remember people(id) { … }`** writes the fields it names and leaves the others as they are. Inside the braces,
`people` is the record as it stands: `visits: people.visits + 1` adds to what is there. Should another run write between the
reading and the writing, the sum is worked out again on what that run left. Twenty runs at once count twenty visits, without a
lock.

That holds for a field worked out inside the braces. A value your workflow decided on earlier, from a record it had
recalled, is another matter: where somebody changed that field meanwhile, the step fails and says which run did, and
nothing is written over it. Put a [lock](ch12-04-locks.md) around the two where that may happen.

**`forget people(id)`** leaves nothing of the subject: the next `recall` finds `none`. It is the program that decides, so the memory
need not say `erase on request`. When it does, the subject also leaves the journals of finished runs, as in
[Forgetting a customer](#forgetting-a-customer).

A session has the same three: `recall chat(id) -> turns`, `remember chat(id) { user: words, assistant: answer }` adds a turn, and
`forget chat(id)`.

Each is on the journal, so a run that was stopped and goes on reads there what it had read, and writes nothing twice. What
came from outside is held as in a task: it is written only to fields marked `untrusted`, and names no subject.

### A person corrects what is kept

A person who corrects a record should not type it again. The question starts from what was
recalled (`draft`), and what comes back is remembered:

*Listing 12-5c: a new number for a customer (main.leash)*

```leash
use roles { clerk }

type Customer { id: Text, name: Text, phone: Text?, tags: List<Text> }

memory customers: Customer by id { keep 365d }

workflow correct(id: Text) -> Text {
  recall customers(id) -> before
  if before == none { return "nobody is kept as {id}" }
  ask clerk -> after: Customer {
    label: "Is this still right?"
    draft: before
    ensure after.id == id else "the id stays {id}"
  }
  remember customers(id) { name: after.name  phone: after.phone  tags: after.tags }
  return "{after.name}: {after.phone ?? "no number"}"
}

test "a new number, and the rest stays" {
  given customers("c-1") = Customer { id: "c-1", name: "Ana", phone: "12 34", tags: ["vip"] }
  run correct(id: "c-1") as clerk
  answer after with provide { phone: "56 78" }
  expect result == "Ana: 56 78"
  expect customers.first.tags == ["vip"]
}
```

The record stays free while the person thinks. If another run writes one of these fields meanwhile, the
`remember` fails and says so: nothing is written over. That is so where two people corrected different fields, since all three are written here,
and the second run fails with that person's answer on its record; `hold` a [lock](ch12-04-locks.md) around the three where nobody
else should write it for that long. [More on `draft`](ch09-01-ask.md#an-answer-that-starts-from-what-is-there-draft).

### A memory used as a value

A memory is not a value, and the compiler says what to write when it is used as one:

*Listing 12-5b: a memory used as a value (main.leash)*

```leash,fails
use roles { owner }
type Person { id: Text, name: Text, visits: Int }
memory people: Person by id { keep 365d }
workflow main(id: Text) -> Text {
  let person = people(id)
  return person.name
}
```

```text
main.leash:5:16: `people` is what the program remembers, and is read by a step of its own: `recall people(...) -> found`, then `found`; a task reads it with `reads: [people(...)]`
```

## Recalling by meaning

A memory is read for a key: the customer whose ticket this is. Sometimes the
task needs the subjects that are *like* this one instead: the cases solved
before that look like the problem in front of it. A memory that says `recall
by` an agent that `does: embedding` can be read that way:

```leash,fragment
agent embedder { provider: local  model: hub::embedding::nomic_embed_v1_5 }

type Case { id: Text, problem: Text, fix: Text }

memory cases: Case by id { recall by embedder }

task advise(problem: Text) -> fix: Text {
  reads: [cases similar(problem) top 3]
  goal:  "Fix {problem}. Fixed before: {cases}"
  ensure fix.words >= 2
}
```

`cases similar(problem) top 3` gives the task `cases`, a `List<Case>` of the
three subjects nearest the problem in meaning, the nearest first. What was
found goes on the journal as `memory.recalled`, with each subject's key,
version and score, so a run played again recalls nothing. A recall only
reads: the task may not `remembers: cases(...)`, since a write is held to the
one subject a task read for its key.

The problem is compared with the whole record, its `id` and its `fix` included. Say which fields count when the others only get in the
way: `memory cases: Case by id { recall by embedder of problem }`. Only those fields are sent to the embedding model.
What it made of them is kept beside the board, in `board.json.vectors/`, so a program started again sends the question alone.
A subject that is erased takes that with it.

In `leash test`, `given cases("c-1") =
Case { ... }` fills the memory, and the stand-in that hashes words plays the
embedding agent.

## Sessions: what was said in a conversation

A ticket goes back and forth. The customer's second message ("And my
refund?") makes sense only with the first. A `session` gives a task the last
turns of the conversation it belongs to, and keeps the turn it is about to
add, as a memory keeps a record.

*Listing 12-6: a memory and a session, with tests (main.leash)*

```leash
use roles { owner }

agent care {
  provider: openai
  url:      "http://127.0.0.1:9/v1"
  model:    "qwen2.5:0.5b"
}

type Lang = "en" | "de" | "fr"

type Profile {
  customer_id: Text
  language:    Lang?
  visits:      Int
  last_words:  Text untrusted
}

memory customer: Profile by customer_id {
  keep 365d
  redact emails after 30d
  erase on request
}

session chat by ticket {
  window 10 turns
  keep 30d
}

type Ticket { id: Text, customer_id: Text, text: Text untrusted }
type Reply  { text: Text, language: Lang }

workflow handle(ticket: Ticket) -> Text {
  agent: care
  on fail { ask owner "Answer this ticket yourself" { retry | provide | abort } }
  task reply -> r: Reply {
    history:   chat
    goal:      "Answer {ticket.text}. They came {customer.visits} time(s) before."
    reads:     [customer(ticket.customer_id), chat(ticket.id)]
    remembers: customer(ticket.customer_id) {
      language,
      visits:     customer.visits + 1,
      last_words: ticket.text
    }
    remembers: chat(ticket.id) { user: ticket.text, assistant: r.text }
    ensure r.text.words >= 3 else "a sentence, not a word"
  }
  return r.text
}

test "a returning customer, mid-conversation" {
  given customer("c-42") = Profile { customer_id: "c-42", language: "en", visits: 3, last_words: "" }
  given chat("t-1") = [ChatTurn { user: "Where is my parcel?", assistant: "It left on Monday." }]
  run handle(ticket: Ticket { id: "t-1", customer_id: "c-42", text: "And my refund?" }) as owner
  task reply when customer.visits == 3 && chat.len == 1 returns Reply { text: "Your refund reaches your card within five days.", language: "en" }
  expect done
  expect customer.first.visits == 4
  expect chat.first.len == 2
  expect chat.first.last.user == "And my refund?"
}

test "a reply that fails its checks leaves nothing behind" {
  run handle(ticket: Ticket { id: "t-2", customer_id: "c-7", text: "Hello?" }) as owner
  task reply returns Reply { text: "Hi.", language: "en" }
  answer reply with abort
  expect failed
  expect customer.len == 0
  expect chat.len == 0
}
```

The form:

```leash,fragment
session <name> by <key> {
  window <N> turns
  calls
  names
  summarized
  keep <duration>
  redact <kinds> after <duration>
  erase on request
}
```

- `session chat by ticket` declares a session named `chat`, whose
  conversations are named by a key, a text or a number. The key is given
  where the task reads it: `chat(ticket.id)`.
- `window 10 turns` is how many turns a task is given, and how many are
  kept: a conversation that grows past its window loses its oldest turns,
  unless the session is `summarized` (below).
- `keep`, `redact` and `erase on request` work as for a memory, and so does
  `leash memory`.

A session needs no record type. `chat` is a list of turns, oldest first, each
a `ChatTurn` (the session's name, capitalised, then `Turn`) with two fields,
`user` and `assistant`. A conversation with no turns yet is the empty list.
`remembers: chat(ticket.id) { user: ticket.text, assistant: r.text }` adds
one turn, after every `ensure` has passed, held to the version read, so two
runs on one conversation do not both add. `history: chat` sends the turns to
the model as the messages they were
([What was said before](ch05-03-variants.md#what-was-said-before-history)).

Both sides of a turn are untrusted: what a customer wrote, and what a model
made after reading it. A task that reads a session is a task that reads
untrusted text, and is not offered a tool that acts without a person's
approval ([Untrusted text and acting tools](ch08-02-untrusted.md)).

### What its tools answered: `calls`

A turn holds what was said and what was answered, and nothing of how the agent came to it. Asked *"which of
them was the cheapest?"*, an agent that had looked up five prices and named one has only the one. Say `calls`, and each
turn keeps what the agent called for it and what came back:

*Listing 12-2a: a second question on what was looked up (main.leash)*

```leash
use roles { owner }

agent clerk { provider: anthropic  model: "claude-haiku-5-5" }

api shop {
  url: "https://shop.example"
  tool price(of: Text) -> Text untrusted reads get "/prices" "The price of a thing."
}

session chat by person { window 10 turns  calls }

workflow talk(person: Text, text: Text) -> Text {
  agent: clerk
  task reply -> answer: Text {
    reads:     [chat(person)]
    remembers: chat(person) { user: text, assistant: answer }
    history:   chat
    goal:      "{text}"
    tools:     [price]
    ensure answer.words <= 80
  }
  return answer
}

test "the second question knows what the first one found" {
  run talk(person: "ana", text: "What is the best lamp?") as owner
  tool price when of == "tall lamp" returns "40 EUR"
  tool price when of == "small lamp" returns "15 EUR"
  task reply calls price(of: "tall lamp") calls price(of: "small lamp") then returns "The tall lamp."

  run talk(person: "ana", text: "And which is the cheapest?") as owner
  task reply returns "The small lamp, at 15 euros."
  expect told reply "15 EUR"
}
```

The turn has a third field for it, `calls: Text?`, a line for each call. The engine writes it, cuts what is long (1000 characters of
one answer, 8000 of a turn), and `history: chat` sends the calls back as the calls they were, each with its answer: the model
sees its own work, and not a report of it. (Where the task has no tools, they are words beside the turn.) It is what a service said: untrusted, like the
rest of the turn, and kept, redacted and erased with it. A `remember` step says it itself, `calls: work(reply).called`, or leaves it out.

### One conversation for a whole workflow

When every step of a workflow belongs to the same conversation, writing `reads:`, `history:` and `remembers:` on each is
work, and one that is forgotten leaves a hole. Say `conversation: talk` in the head of the workflow instead. Each task is then sent all that was said
before it, and what it was asked and what it answered are added after it:

*Listing 12-2b: a plan, a critic and a person in one conversation (main.leash)*

```leash
use roles { owner }

agent planner { provider: anthropic  model: "claude-haiku-5-5"  system: "You plan small events." }
agent critic  { provider: anthropic  model: "claude-haiku-5-5"  system: "You say what a plan forgets." }

session talk by run { window 40 turns  keep 30d }

workflow review() -> Text {
  conversation: talk
  task look -> gap: Text { by: critic  goal: "What does the plan forget?"  ensure gap.words <= 60 }
  return gap
}

main(topic: Text) -> Text {
  conversation: talk
  access { run: [owner]  decide: [owner] }
  task plan -> first: Text { by: planner  goal: "Plan {topic}."  ensure first.words <= 200 }
  run review() -> gap
  ask owner -> wish: Text { label: "Anything to change?"  show: gap }
  task revise -> plan: Text { by: planner  goal: "Write the plan again."  ensure plan.words <= 200 }
  task title -> name: Text { by: planner  conversation: none  goal: "A title for: {plan}"  ensure name.words <= 8 }
  return "{name}\n\n{plan}"
}

test "each is told what was said before" {
  run main(topic: "a tea for twelve") as owner
  task plan returns "Tea at four, two pots."
  task look returns "Nobody buys milk."
  answer wish with provide "Make it five o'clock" as owner
  task revise returns "Tea at five, two pots, and milk."
  task title returns "Tea at five"
  expect done
  expect told look "Tea at four"
  expect told revise "Nobody buys milk."
  expect told revise "Make it five o'clock"
  expect !told title "Make it five o'clock"
}
```

`leash explain` shows what `revise` is sent. The question of the critic is there though `review` is another workflow, because its
head says the same:

```bash
$ leash explain .
```

```text
main/revise  (agent planner, attempt 1)
  system
    | You plan small events.
    | 
    | `plan` is accepted only if every one of these holds:
    | - plan.words <= 200 (write about 160 words)
  said before, by the user
    | Plan a tea for twelve.
  said before, by the assistant
    | Tea at four, two pots.
  said before, by the user
    | What does the plan forget?
  said before, by the assistant
    | Nobody buys milk.
    | 
    | Anything to change?
  sent
    | Make it five o'clock
    | 
    | Write the plan again.
```

- A task adds its goal and its answer, a `say` its text, and an `ask` its label, what it shows and what the person answered.
- A task with [`speakers` or `handoffs`](ch08-05-together.md) also adds what each of them said on the way.
- A task or an `ask` with `conversation: none` is told nothing of it and adds nothing, as `title` above.
- A workflow played with `run` takes part only if its head says the same session. One that says nothing is told nothing.
- Steps side by side (`parallel`) are told what was said before they began, not what the others are saying.

With no key, the conversation is the run's own. It stays until `keep` lets it go, so give the session one: `keep 30d`. To go on in the next run, name
the conversation by what it is about:

```leash,fragment
main(ticket: Text, text: Text) -> Text {
  conversation: talk(ticket)
  …
}
```

In the workflow, `conversation` is that key: `recall talk(conversation) -> all` reads the turns, and `remember
talk(conversation) { user: "…"  assistant: "" }` adds one that no step said.

What people and models said is untrusted, so a task of such a workflow is not offered a tool that acts without a
person's approval. If only your own staff writes in it, say so, once for all its tasks: `conversation: talk(ticket).vouch("only our own desk writes there")`.
Or give the tool to a task with `conversation: none`, and hand it values the program has checked.

### Who said it: `names`

To a model, whatever was answered before looks like its own answer. With several agents in one conversation, that is wrong: the planner above is told that it said itself what the critic
said. Say `names` in the session, `session talk by run { window 40 turns  keep 30d  names }`, and a turn also keeps who
spoke: `by`, the agent that answered, and `from`, the person. Another agent's answer is then sent with its name before it, on the user's side:

```text
  said before, by the user
    | What does the plan forget?
    | 
    | critic: Nobody buys milk.
```

What a person said is sent with a name too: `owner: Make it five o'clock`.

### Summarizing what leaves the window

A long conversation forgets how it began. Say `summarized` and the turns that
leave the window are not let go: they wait beside it for a task that reads
them with `leaving` and keeps what it made of them in a memory.

```leash,fragment
session chat by ticket { window 10 turns  summarized }

type Notes { ticket: Text, summary: Text untrusted }
memory notes: Notes by ticket

task fold -> r: Text {
  goal:      "So far: {notes.summary}. Add what was said since: {chat}"
  reads:     [chat(ticket.id) leaving, notes(ticket.id)]
  remembers: notes(ticket.id) { summary: r }
  ensure r.words >= 5
}
```

`chat(ticket.id) leaving` gives the task the turns that left the window since
the last summary, oldest first, as a list of `ChatTurn`. Once `fold` has
passed its checks, its summary is written and those turns are let go, in one
step held to the version read: a turn that left meanwhile waits for the next
summary. The task that answers reads `notes(ticket.id)` beside
`chat(ticket.id)`.

The engine does not decide when to summarize, and asks no model on its own:
the program runs `fold` where it wants, after each reply or once a day. A step
can ask how many turns wait, which lets none of them go:

```leash,fragment
recall chat(ticket.id) leaving -> waiting
if waiting.len >= 5 { run fold(ticket.id) -> done }
```

The
compiler refuses a task that reads the leaving turns and writes no memory,
since what it read would be lost, and one that also adds a turn to the
conversation. The turns waiting are bounded: past 1000, or past what one
conversation may weigh (512 KB), the oldest go anyway. The window is held to the same weight, whatever is written
in it: a conversation is never refused for being long.

### Testing a conversation

`given chat("t-1") = [...]` says what was said before. A test can also play the
conversation itself, one `run` after the other, each finding what the one before it kept
([Several runs in one test](ch14-01-tests.md#several-runs-in-one-test)).

### Testing what is remembered

The tests use three lines that exist for memories and sessions:

- `given customer("c-42") = Profile { … }` sets what the memory held before
  the run; `given chat("t-1") = [ChatTurn { … }]` the turns of a
  conversation. Each `given` is written after the one above it, so a `recall` that gives the newest first gives the last of them
  first.
- `task reply when customer.visits == 3 && chat.len == 1 returns …` answers
  only if the task was given what we expect: the test fails if the read went
  wrong.
- `expect customer.first.visits == 4` reads the memory after the run, as the
  list of its subjects; `expect chat.first.len == 2` reads the turns of its
  first conversation.

The second test is the important one: a reply of one word fails its
`ensure`, the owner aborts, and **nothing is remembered**, neither the
customer nor the turn.

```bash
$ leash test . --holes off
```

```text
ok    a returning customer, mid-conversation  (13 events)
ok    a reply that fails its checks leaves nothing behind  (14 events)
2 test(s), 0 failed
```

A session makes no summary by itself: turns that leave its window are let go. A
program that must keep what mattered in them says `summarized`, and has a task
that reads them and writes a memory ([above](#summarizing-what-leaves-the-window)).

## Summary

- A `memory` keeps one typed record per subject; a `session` keeps the last
  turns of a conversation.
- A task `reads` them before its model is asked, and `remembers` what to
  keep; the engine writes it only after every `ensure` passed, held to the
  version read.
- `recall`, `remember` and `forget` are steps that do the same without a model.
- `conversation: talk` in the head of a workflow puts all its steps in one
  conversation.
- Untrusted text is kept only in fields marked `untrusted`.
- `keep`, `redact` and `erase on request` say what is kept, and for how
  long; `leash memory` shows and erases.

The next section, [Knowledge](ch12-02-knowledge.md), gives the same desk the
shop's policies to answer from.

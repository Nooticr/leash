# Protecting data

The previous section kept text from outside away from what acts. This one
looks the other way, at what goes *out*: a customer's address sent to a
model hosted by someone else, an IBAN given to a tool that has no use for
it, an API key pasted into a prompt, a request to an address on the
machine's own network. Leash handles these at two moments:

- **before the run**, the compiler follows data the program marks as
  private, as it follows untrusted text, and refuses the paths the policy
  shuts;
- **during the run**, the engine looks at every model turn and every tool
  call, with detectors for e-mail addresses, phone numbers, card numbers,
  IBANs and social security numbers, since a name in the program cannot tell
  what a customer typed into a free text.

The policy says what is allowed, once, for every run.

## Marking private data: `pii` and `secret`

`pii` and `secret` are written after a type, where `untrusted` is:

```leash,fragment
type Customer { id: Text, email: Text pii(email), iban: Text pii(iban), token: Text secret }
main(note: Text pii) -> Text { ... }
tool find(id: Text) -> Customer pii get "/customers/{id}" "Find a customer."
```

- `pii` alone says the value holds personal data of any kind; `pii(email,
  phone, card, iban, ssn)` names the kinds.
- `secret` says the value holds a secret.
- They go on a field of a type, on an input, or on a tool's answer.
- They say where a value may go, and not what the record of the run keeps: the [journal](ch15-01-runs.md) holds a value marked
  `secret` as it is, since a run that goes on after a stop needs it. Only the values of the machine's keys, and of a tenant's, are written
  there as `[secret:NAME]`. Keep the journals of such a program where you would keep the secret, and not for longer than you need
  (`keep journals 7d`).

The compiler follows them through `let`, `fn`, task results and loops. What
a value is made from carries what it holds. A value that can only be one of
the program's own (a `Bool`, a choice) carries nothing, and `.vouch("why")`
clears a value, with its reason listed by `leash check`.

## A task that can leak

A prompt injection that steals data needs three things at once: something
private to read, text from outside that tells the agent to send it, and a
way out. The compiler refuses a task that has all three:

*Listing 8-18: a task that reads private data and untrusted text, and may
reach the network*

```leash,fails
use roles { owner }

agent care { provider: local  model: hub::text::qwen_0_5b }

type Customer { id: Text, email: Text pii(email), memo: Text untrusted }

api crm {
  url: "https://api.crm.example/v2"
  tool find(id: Text) -> Customer reads get "/customers/{id}" "Find a customer."
  tool search(q: Text) -> Text reads get "/search" "Search the help centre."
}

main(id: Text = "c1") -> Text {
  agent: care
  call find(id: id) -> c: Customer
  said: Text = task write {
    goal:  "Write a short note for {c.email} that answers: {c.memo}"
    tools: [search]
    ensure said.words <= 60
  }
  return said
}
```

```text
main.leash:16:21: task `write` reads private data (the field `email` of `Customer`, marked private) and untrusted text (the field `memo` of `Customer`, marked untrusted), and is offered `crm.search` (it reaches api.crm.example). Text from outside can tell the agent to send what it read out through a tool: that takes all three. Have a person approve each call (`approve tool_call crm.search by <role>` in the `policy`), give the tool to a task that reads one of them, or hand the task only what it needs
      16 |   said: Text = task write {
         |                     ^^^^^
1 error(s): nothing was run
```

`search` only reads, and is refused all the same: a search is a request, and
what it asks for is a message that leaves the machine (`q:
"ana@example.com"`). A tool *reaches* the network when its set has an
address; the engine's own tools and programs of the machine do not. The
three fixes in the message:

- a person approves each call of the tool, in the policy;
- the tool goes to a task that reads only one of the two;
- the task is handed only what it needs. A task is handed every value its
  goal and its checks name, whole: `{c.email}` hands it the whole of `c`,
  memo included. `let to = c.email` first, then `{to}` in the goal, hands it
  the address alone.

## What a model is sent and a tool is given

The policy holds the lines that say what may go where. They name kinds of
data with the words of the engine's detectors: `emails`, `phones`, `cards`,
`ibans`, `ssns` (the singular works too), `pii` for all five,
`pii(email, iban)` for some, and `secrets` for the values of the machine's
keys.

```leash,fragment
policy {
  mask <kinds> before model [as tokens]
  deny <kinds> to model <* | <agent> | local>
  deny <kinds> to tool <pattern>
  allow <kinds> to model <* | <agent> | local>
  allow <kinds> to tool <pattern>
}
```

- **`mask emails before model`**: in everything a model is sent (its goal,
  what it reads, what tools answered), each address is replaced by a
  placeholder, `[email#1]`, the same for the same value. Where the model
  writes a placeholder back, in a call's arguments or in the result it hands
  in, the engine puts the real value back before the contract, the
  `require`s, the policy, the tool and the `ensure`s read it. A placeholder
  the model made up stands for nothing, and the call is refused.
- **`deny cards to model *`**: a turn that would send a card number is not
  made. The attempt fails as a shut gate does, with `data.denied` on the
  journal. `*` is every agent, `local` the models running on this machine,
  or an agent's name. Masked data is not looked for: after `mask`, none is
  left.
- **`deny pii to tool web.*`**: a call whose arguments hold such data is not
  made, and not put to a person (`tool.denied`, reason `data`).
- **`allow emails to tool crm.*`**: an exception to a `deny` written in the
  same place. An `allow` with nothing to be an exception to is refused.

Listing 8-19 masks addresses, keeps cards from every model, and keeps
personal data from every tool except the CRM's, whose work it is:

*Listing 8-19: masks and denials (main.leash)*

```leash
use roles { owner, clerk }

agent care { provider: local  model: hub::text::qwen_0_5b }

type Customer { id: Text, email: Text pii(email), iban: Text pii(iban) }

api crm {
  url: "https://api.crm.example/v2"
  tool find(id: Text) -> Customer reads get "/customers/{id}" "Find a customer."
  tool add_note(id: Text, text: Text) -> Text once post "/customers/{id}/notes" "Add a note to a customer's file."
}

policy {
  mask emails, phones before model
  deny cards, ssns to model *
  deny pii to tool *
  allow emails to tool crm.*
}

main(id: Text = "c1", issue: Text = "a late parcel") -> Text {
  agent: care
  access { run: [owner, clerk] }
  call find(id: id) -> c: Customer
  let to = c.email
  said: Text = task write {
    goal:     "Write a short note for {to} about {issue}, and add it to their file"
    tools:    [add_note]
    requires: [add_note]
    ensure said.contains(to)   else "it says who the note is for"
    ensure said.words >= 3     else "a sentence"
    ensure said.words <= 40    else "a short note"
  }
  return said
}

test "the model reads a placeholder and the file gets the address" {
  run main() as clerk
  tool find returns Customer { id: "c1", email: "ana@example.com", iban: "DE89370400440532013000" }
  task write calls add_note(id: "c1", text: "Note for [email#1]: your parcel is on its way.") returns "Wrote to [email#1] about the parcel."
  tool add_note when text.contains("ana@example.com") returns "ok"
  expect done
  expect result.contains("ana@example.com")
  expect event data.masked in write
}

test "a card number in the issue is never sent to a model" {
  run main(issue: "my card 4111 1111 1111 1111 was charged twice") as clerk
  tool find returns Customer { id: "c1", email: "ana@example.com", iban: "DE89370400440532013000" }
  expect failed
  expect event data.denied in write
}
```

The first test scripts an agent that writes `[email#1]`, the only form of
the address it ever saw. The tool line has a `when`: it answers only if the
real address reached the tool. The second test gives the issue a card
number; the turn is never made, and the run fails.

`leash check` prints the data lines of the policy, with `pii` spelt out,
and the tests pass:

```bash
leash check .
leash test .
```

```text
ok: 1 workflow(s), 1 agent(s), 2 test(s) in 1 file(s)
  what a model is sent, what a tool is given, where the engine may go:
    mask emails, phones before model
    deny cards, ssns to model *
    deny emails, phones, cards, ibans, ssns to tool *
    allow emails to tool crm.*
ok    the model reads a placeholder and the file gets the address  (20 events)
ok    a card number in the issue is never sent to a model  (12 events)
2 test(s), 0 failed
```

What the model was sent:

```bash
leash explain . --test "the model reads a placeholder and the file gets the address"
```

```text
test "the model reads a placeholder and the file gets the address"

main/write  (agent care, attempt 1)
  sent
    | Write a short note for [email#1] about a late parcel, and add it to their file
    | 
    | What you can read:
    | {
    |   "to": "[email#1]",
    |   "issue": "a late parcel"
    | }
    | 
    | When `said` is ready, call `submit` with it. Nothing else counts as finishing.
    | 
    | This task is done with `add_note`: call it before you hand in. You can hand in only after it has answered.
    | 
    | `said` is accepted only if every one of these holds:
    | - said.contains(to): it says who the note is for
    | - said.words >= 3: a sentence
    | - said.words <= 40: a short note
  to hand in (the shape the model is held to)
    | {"said":{"type":"string","minLength":1}}
  tools it may call: add_note
  the test has the agent answer
    | add_note({"id":"c1","text":"Note for [email#1]: your parcel is on its way."})

main/write  (agent care, attempt 1, turn 2)
  then, from the tool
    | add_note: ok
  the test has the agent answer
    | submit({"said":"Wrote to [email#1] about the parcel."})
```

The model never read `ana@example.com`. The `ensure said.contains(to)`
read the real address in the result, and passed. The journal keeps the
masked words the turn sent, and counts (`data.masked`), never the values.

The compiler applies the same lines to what it can see. A `call` that gives
a tool data the policy shuts out of it is refused before the run:

*Listing 8-20: an address given to a tool the policy shuts it out of*

```leash,fails
use roles { owner }

type Customer { id: Text, email: Text pii(email) }

api crm {
  url: "https://api.crm.example/v2"
  tool find(id: Text) -> Customer reads get "/customers/{id}" "Find a customer."
}
api ads {
  url: "https://ads.example"
  tool add_audience(email: Text) -> Text once post "/audience" "Add an address to an audience."
}

policy {
  deny pii to tool ads.*
}

main(id: Text = "c1") -> Text {
  call find(id: id) -> c: Customer
  call add_audience(email: c.email) -> r: Text
  return r
}
```

```text
main.leash:20:3: `call add_audience` is given email in its input `email` (the field `email` of `Customer`, marked private), which the policy does not let it have (`deny ... to tool`): leave it out, or mask it where a model reads it and say `allow` for the tools that need it
      20 |   call add_audience(email: c.email) -> r: Text
         |   ^^^^^^^^^^^^^^^^^
1 error(s): nothing was run
```

The lines may also be written in a `policy for <agent>`, where `to model`
is that agent's own model. A policy for one agent only tightens the
program's ([Approvals and gates](ch09-02-approvals.md#policy-for-one-agent)).

What the detectors do not catch: a name, a house address, a customer number
of the shop's own format. A model told a value in words ("the first
customer") is not stopped from repeating it. The detectors read text by what
it looks like, and nothing more.

## Where the engine may go: `egress`

The last line of defence is the network itself. `egress` lists the hosts the
engine may send requests to for the program:

```leash,fragment
policy {
  egress allow [<host>, "*.<domain>", "https://<host>/<path>/", "http://<host>", ...]
  egress deny private
}
policy for <agent> { egress allow [<host>, ...] }
```

- `egress allow` lists hosts by name (`api.crm.example`), or every name
  under a domain, in quotes (`"*.shop.example"`, which does not include
  `shop.example` itself). An address that comes with a call is held to `https://`; `"http://old.example"` lets that host be
  asked without it, and `"http://*"` any public one.
- `"https://api.crm.example/orders/"` names a part of a service: what is below
  that address, over that scheme and port, and nothing else of the host. It
  holds however an address is written: `/orders/../customers/1` and
  `/orders/%2e%2e/customers/1` are refused, and so is a redirect that leads
  there. Code in the sandbox can only be let to a whole host.
- `egress deny private` refuses loopback, link-local (`169.254.169.254`,
  where clouds serve their credentials), private ranges and the like,
  however the address is written. It is checked again on the address a name
  resolves to, and the call connects to that address, so a name cannot
  resolve to one address when checked and another when used.
- It holds for the `url` of every tool set, handler and agent, and for every
  argument a contract types `Url`. A host must be on every list that holds:
  an agent's list narrows the program's.

The compiler reads every address the program writes. One that no list
allows is refused:

*Listing 8-21: a tool set at a host `egress` does not allow*

```leash,fails
use roles { owner }

agent desk { provider: local  model: hub::text::qwen_0_5b }

api web {
  url: "https://help.shop.example"
  tool read_page(url: Url) -> Text untrusted get "/page" "Read a page of the help centre."
}

api tracker {
  url: "https://tracking.example.net"
  tool where_is(parcel: Text) -> Text get "/parcels/{parcel}" "Where a parcel is."
}

policy {
  egress allow ["*.shop.example"]
  egress deny private
}

main(page: Url = "https://help.shop.example/returns") -> Text {
  agent: desk
  call where_is(parcel: "P-1") -> at: Text
  return at
}
```

```text
main.leash:11:17: tools tracker is at https://tracking.example.net: `tracking.example.net` is not in `egress allow [*.shop.example]` (line 16). Name the host in the policy's `egress allow`, or change the address
      11 |   url: "https://tracking.example.net"
         |                 ^^^^^^^^^^^^^^^^^^^^
not checked until these are fixed: where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

Addresses the program does not write, such as the `Url` an agent passes to
`read_page`, are held by the engine as each call is made:

*Listing 8-22: an agent that reads pages, and one that is sent to the
machine's own network (main.leash)*

```leash
use roles { owner }

agent desk { provider: local  model: hub::text::qwen_0_5b }

api web {
  url: "https://help.shop.example"
  tool read_page(url: Url) -> Text untrusted get "/page" "Read a page of the help centre."
}

policy {
  egress allow ["*.shop.example"]
  egress deny private
}

main(page: Url = "https://help.shop.example/returns") -> Text {
  agent: desk
  summary: Text = task read {
    goal:  "Summarise {page} in one sentence"
    tools: [read_page]
    ensure summary.words >= 3   else "a sentence"
    ensure summary.words <= 40  else "one sentence"
  }
  return summary
}

test "a page of the help centre is read" {
  run main() as owner
  task read calls read_page(url: "https://help.shop.example/returns") returns "Items may be returned within 30 days."
  tool read_page returns "Returns: 30 days."
  expect done
}

test "an address of the machine's own network is refused" {
  run main() as owner
  task read calls read_page(url: "http://169.254.169.254/latest/meta-data") returns "Nothing to report."
  expect failed
  expect event tool.denied in read
}
```

The second test has the agent pass the cloud metadata address. The call is
refused (`tool.denied`, reason `egress`), and the task fails at once, as at
a shut gate, with no retry. (Where the agent itself says where a call goes, as
the `to` of `post "{to}"`, it is told of the refusal and may try another
address.) `leash doctor` lists each host the program
names and what the policy says of it:

```bash
leash doctor .
```

```text
this program names no key and no variable
agent desk               local Qwen/Qwen2.5-0.5B-Instruct-GGUF (q4_k_m), answers in words; served by `llama-server`: not on this machine: the engine builds it at the first run (minutes, once)
web                      https://help.shop.example
egress allow [*.shop.example]
egress deny private
host help.shop.example                  tools web  allowed
```

A model provider's own default address is not one the program wrote and is
not held to the list; an agent that names a `url` is.

[`examples/data-policy`](https://github.com/nooticr/leash/blob/main/examples/data-policy/main.leash)
puts the three layers together on one desk: masking and denials, egress,
and a quarantined reader with spotlit mail. The Reference has the exact
rules under [Data in flight](appendix-01-reference.md#data-in-flight),
[egress](appendix-01-reference.md#egress) and
[pii, secret and spotlight](appendix-01-reference.md#pii-secret-and-spotlight).

## Summary

A tool is declared with a contract in the program's own words, and every
call to it, by the engine or by an agent, is held to that contract, to its
`require`s and to the policy before it leaves. Text from outside is marked
`untrusted`, and the compiler refuses every path from it to a tool that
acts, unless the program narrows it to its own words, picks among its own
values, vouches for it in writing, or puts a person in front of each call.
Private data is marked `pii` or `secret`; the policy masks it from models,
denies it to tools, and keeps the engine to the hosts it lists.

Several of these ways out end with a person: `approve tool_call ... by
owner`. The next section, [Agents that buy](ch08-04-buying.md), is where that
matters most: calls that spend money.

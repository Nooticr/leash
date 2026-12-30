# Declaring tools

A declaration tells the program where a tool lives and what it is: what it
takes, what it answers, whether it changes something. This section declares
the shop's API, calls it from the program and from an agent, holds its
arguments to conditions, and then covers the other places tools come from:
an MCP server, the engine itself, the programs of the machine, and the
application's own hooks.

## A service with an HTTP API: `api`

Most services a workflow touches have an HTTP API and no MCP server. An
`api` block turns each request into a tool:

*Listing 8-1: the shop's API, called by the engine (main.leash)*

```leash
type Order { number: Text, cents: Int }

api shop {
  url: SHOP_URL
  key: SHOP_TOKEN
  tool find_order(order: Text) -> Order                get  "/orders/{order}"         "Find an order by its number."
  tool refund(order: Text, cents: Int) -> Text once    post "/orders/{order}/refund"  "Refund an order, in cents."
}

main(order: Text = "A-17") {
  call find_order(order: order) -> found: Order
  call refund(order: found.number, cents: found.cents) -> receipt: Text
  say "{found.number}: {found.cents.to_money} - {receipt}"
}
```

The form of the block:

```leash,fragment
api <name> {
  url: "<base address>" | <VARIABLE>
  [key: <VARIABLE> | basic { ... } | digest { ... } | oauth { ... }]
  [header: "<header name>" | query: "<name>" | cookie: "<name>"]
  [headers { "<header name>": "<text>" | <VARIABLE> ... }]
  [timeout: <duration>]
  [quiet: <duration>]
  [tries: <N>]
  tool <name>(<input>: <type> [= <default>], ...) -> <type> [once] [acts | reads] <get|post|put|patch|delete|head|options> "<path>" "<description>"
  ...
}
```

- `api shop` names the set. The policy speaks of its tools as `shop.refund`,
  `shop.*`.
- `url:` is the base address, written out in quotes or given as the NAME of
  a variable of the machine (`SHOP_URL`), for a service that is not at the
  same place everywhere.
- `key:` is the NAME of the variable that holds the token, never the token:
  a key written in quotes is refused. The key is sent as `Authorization:
  Bearer ...`, or in the header `header:` names (`header: "X-Api-Key"`). A service that
  takes its key in the address says under which name: `query: "api_key"` sends
  `...?q=tea&api_key=...`. That address is shown nowhere, neither in a message nor in the journal. `cookie: "SESSION"` sends it as a cookie. A service that wants
  another word than `Bearer` before it (`Authorization: Token ...`, `Bot ...`) has the word in the variable: with
  `header: "Authorization"`, what `SHOP_KEY` holds is sent as it is. For a name and a password, or a
  sign-in, see [below](#a-service-that-wants-more-than-a-key).
- `headers { "Notion-Version": "2022-06-28" }` is what the service wants said in every
  request, whatever the call: a text, or the NAME of a variable (`"X-Org": ORG_ID`). `"Accept": "text/plain"` asks for
  another form of the answer, where the service offers several.
- `timeout:` is how long one call may take (60s if unset). A call with no
  answer in that time is tried again, then fails.
- `quiet:` is how long nothing at all may come while a call is waited for. A long answer
  that comes in pieces is let come; one that stopped is given up ([A step that takes too
  long](ch10-02-kinds.md#a-step-that-takes-too-long-and-one-that-has-stopped)).
- `tries:` (here, and in a set of `tools`) is how many times the engine sends one call at most while the service is
  busy or briefly down: six if unset. With `tries: 1` it is sent once, and its failure
  is the program's to deal with ([When the engine tries
  again](ch10-02-kinds.md#a-passing-outage-transient)). The journal says how often a call was
  sent, where it was more than once (`tool.resent`).
- `rest: 10m after 5 failures` leaves the service alone for ten minutes once five calls in a row
  failed, counted over all the runs ([The service of a tool](ch10-02-kinds.md#the-service-of-a-tool)).
- Each `tool` line is one request: its name, its inputs and their types,
  `->` and the type of its answer, then the method, the path and the
  description an agent is told.

What an input is for is said in a `///` beside it, or on the line before. The agent is told it, with the default if there is one:

```leash,fragment
api search {
  url: "https://serpapi.com/search.json"
  key: SERPAPI_KEY
  query: "api_key"
  tool google(
    question: Text,       /// what to look for, in a few words
    most: Int = 5         /// how many results
  ) -> Json get "?engine=google&q={question}&num={most}" "Search the web."
}
```

The path may name an input otherwise than the service does (`q={question}`): the agent reads `question`. One that begins with `?`, or is empty
(`get ""`), is the `url` itself.

How a call becomes a request:

- An input named in the path (`{order}`) goes into the path, encoded as one
  segment: a value of `..` or `/` cannot reach another route. It is a `Text`, a
  number, a `Bool` or one of a few words.
- The other inputs go in the query for `get` and `delete`, where one that is
  `none` is left out, and in a JSON body for `post`, `put` and `patch`, where one
  that has `none` as its default and is not given is left out. A picture or
  another file is sent itself: [A file that is sent](#a-file-that-is-sent).
- A `delete` that must have a body says so: `delete "/files/{path}" as json` sends
  its other inputs as JSON. Any other method is named:
  `method "PROPFIND" "/files/{+path}"`. Where each call says which, write
  `method "{verb}"`, with an input whose type lists them:
  `type Verb = "GET" | "DELETE"`. Such a tool acts unless you mark it `reads`, and it
  sends what is not in the path as JSON.
- A list in a query is sent once for each value (`status=open&status=held`). A
  record is sent as its JSON.
- An input the service calls something else, or reads somewhere else, says so:
  [What the service calls it](#what-the-service-calls-it-as).
- A JSON answer is read as the value it is, and held to the answer type. Of
  a record, only the fields the type names are passed on.
- An input or an answer of type [`Json`](std/json.md) is any JSON value, for a
  service whose documents are not worth a type: `-> found: Json`, then
  `found.at("results.1.id")?.text`.
- Each call carries an `Idempotency-Key` header, the same key if the call is
  made again after a crash, so a service that honours it does the work once.

A variable comes from the environment, from a `.env` file beside the
program, or from `--env-file`. Without them nothing runs: `leash run` stops
before the first step and names each variable that is missing, and who
needs it. `leash doctor` lists them before you try:

```bash
leash doctor .
```

```text
tools shop               SHOP_TOKEN                 MISSING
tools shop (its address) SHOP_URL                   MISSING
shop                     $SHOP_URL
```

With the two variables set, against a small test server on this machine
that answers each order with `{"number": ..., "cents": 4500, "email": ...}`,
the run goes through. `--view lines` prints each event as it happens:

```bash
SHOP_URL=http://127.0.0.1:17923 SHOP_TOKEN=test-token leash run . --view lines
```

```text
#1    1             main             run.started         main  plan bf6b0e41b4f3…
#2    1             main             workflow.started    
#3    1.1           found            tool.called         shop.find_order({"order":"A-17"})
#4    1.1           found            tool.returned       ok  {"number":"A-17","cents":4500,"email":"ana@example…
#5    1.1           found            call.done           
#6    1.2           receipt          tool.called         shop.refund({"order":"A-17","cents":4500})
#7    1.2           receipt          tool.returned       ok  refunded A-17
#8    1.2           receipt          call.done           
#9    1.3           say              said                A-17: 45.00 - refunded A-17
#10   1             main             workflow.done       
#11   1             main             run.done            
-- done
""
```

The server received `GET /orders/A-17` with `Authorization: Bearer
test-token`, then `POST /orders/A-17/refund` with the body `{"cents":4500}`
and an `Idempotency-Key`. The `email` the server sent is not in `found`: an
`Order` has no such field.

### What the service calls it: `as`

An input goes to the service under its own name. When the service uses a name a
program cannot, or reads the value from the query of a `post` or from a header,
the input says it after its type:

```leash,fragment
api shop {
  url: SHOP_URL
  tool list_orders(
    status: List<Text>? = none,
    size: Int as "page[size]" = 20,
  ) -> List<Order> get "/orders" "Orders, newest first."

  tool change_order(
    order: Text,
    note: Text,
    dry: Bool as query "dry_run" = false,
    etag: Text as header "If-Match",
  ) -> Order patch "/orders/{order}" "Change the note of an order."
}
```

| Written | Where it goes |
|---|---|
| `as "page[size]"` | where it would go anyway, under that name |
| `as query "dry_run"` | in the query of the address, also of a `post` |
| `as header "If-Match"` | in a header of the request; with `none`, no header is sent |
| `as cookie "lang"` | in the request's `Cookie` header, beside the other cookies; with `none`, it is left out |
| `as query`, of a map | each entry in the query, under its key: `more: Map<Text, Text> as query` |
| `as headers`, of a map | each entry in a header, under its key |

An agent and a `call` use the input's own name. A header is one line of plain
text: a value with a line break in it fails the call before anything is sent. The
headers the engine writes itself (`Authorization`, `Content-Type`,
`Idempotency-Key` and a few more) cannot be inputs.

A map is for names you do not know when you write the program: filters a customer
defined, trace headers of the caller. It says nothing that the tool, the `api` or
the engine says already: a map that holds `Authorization`, or the name of another
input, fails the call.

### A body and headers written out

Some services want more than the inputs under their names. A GraphQL service is asked
everything with one `post`, whose body holds a query and, inside `variables`, what the
query reads. Write such a body after the path, as a value made of the tool's inputs:

*Listing 8-48: a question to a GraphQL service (main.leash)*

```leash
use roles { owner }

type Issue { title: Text  open: Bool }
type Found { issue: Issue? }
type Answer { data: Found?  errors: List<Json>? }

api tracker {
  url: "https://api.tracker.example"
  key: TRACKER_KEY
  tool issue(id: Text, asked_by: Text) -> Answer
    reads post "/graphql"
    body {
      query: r"query($id: ID!) { issue(id: $id) { title open } }",
      variables: { id: id }
    }
    headers { "X-Request": "issue-{id}", "X-Asked-By": asked_by }
    "One issue, by its id."
}

main(id: Text) -> Text {
  access { run: [owner] }
  call issue(id: id, asked_by: "desk") -> got: Answer
  if got.errors.exists { fail "the tracker refused: {got.errors.to_json}" }
  return got.data?.issue?.title ?? "no such issue"
}

test "an issue is found" {
  run main(id: "LEA-7") as owner
  tool issue returns { data: { issue: { title: "Leak in the cellar", open: true } } }
  expect result == "Leak in the cellar"
}

test "the tracker answers 200, and an error in it" {
  run main(id: "LEA-7") as owner
  tool issue returns { errors: [{ message: "Rate limited" }] }
  expect failed "Rate limited"
}
```

```text
ok    an issue is found  (8 events)
ok    the tracker answers 200, and an error in it  (10 events)
2 test(s), 0 failed
```

A GraphQL query has braces of its own, so it is a raw text (`r"…"`). A long one can have a file: with
`import "issue.graphql" as one_issue` at the top, the body says `query: one_issue`. For `main(id: "LEA-7")` the service receives:

```text
POST /graphql
X-Request: issue-LEA-7
X-Asked-By: desk

{"query":"query($id: ID!) { issue(id: $id) { title open } }","variables":{"id":"LEA-7"}}
```

The body is any value: a record, a list (`body ids.map(i => { id: i })`), what an `fn` gives (`body wrap(id)`) or a text.

| Written | What is sent |
|---|---|
| `body { name: name, by: "desk" }` | that JSON |
| `body { … } as form` | the fields of a form |
| `body { … } as xml "note"` | the XML element `<note>` |
| `body "…{id}…" as "application/xml"` | that text, announced as that type |
| `body none` | no body at all, not even `{}` |
| `headers { "X-Request": "issue-{id}" }` | that header; with `none`, no header is sent |

`body none` is for a request that only says what to do, such as `post "/orders/{id}/close" body none "Closes one."` A `post`
with no input left for its body sends `{}`, and some services refuse a body they did not ask for (HTTP 415).

Each input has to go somewhere. One that the path, the body or a header names goes there, and `leash check` refuses a
body that leaves an input out. An input with the default `none` that a call leaves out is no field of the body. Any
other `none` is sent as `null`.

Prefer a record to a text you put together yourself. In a record each value is written as JSON or XML needs it, whatever it
holds. In `body "<note>{words}</note>"`, words that hold a `<` change the document: `leash analyze` warns of it, and
`{words.escape_html}` mends it.

A `Secret` may stand in a body or a header, as it may be an input. The journal records the inputs of the call, with the secret
masked, and neither the body nor the headers.

### An address with parts that may be left out

An address may hold more than `{id}`. Many services write theirs in a standard form
([RFC 6570](https://www.rfc-editor.org/rfc/rfc6570)), and Leash reads the same:

*Listing 8-44: orders by state and by tag (main.leash)*

```leash
use roles { owner }

type Order { id: Text  total: Money }

api shop {
  url: "https://api.shop.example/v1"
  key: SHOP_KEY
  tool orders(state: Text?, tags: List<Text>, limit: Int?) -> List<Order> get "/orders{?state,tags*,limit}" "Orders, newest first."
  tool folder(parts: List<Text>, kind: Text?) -> Text get "/files{/parts*}{?kind}" "What a folder holds."
}

main(late: Bool = true) -> Int {
  access { run: [owner] }
  call orders(state: if late { "late" } else { none }, tags: ["gift", "fragile"], limit: none) -> all: List<Order>
  call folder(parts: ["2026", "may"], kind: none) -> files: Text
  return all.len
}

test "what is not said is left out" {
  tool orders returns [{ id: "A-1", total: 12.00 EUR }]
  tool folder returns "2 files"
  run main() as owner
  expect result == 1
  expect called orders(state: "late", tags: ["gift", "fragile"]) 1 times
}
```

```text
ok    what is not said is left out  (10 events)
1 test(s), 0 failed
```

The service receives `GET /v1/orders?state=late&tags=gift&tags=fragile`, then `GET /v1/files/2026/may`: what is
`none` is left out with its name.

| Written | What it is for |
|---|---|
| `{?state,limit}` | inputs that go in the query, after a `?` |
| `{&state}` | the same, where the query has begun: `/orders?lang=en{&state}` |
| `{?tags*}` | each item of a list by itself. Without the `*`, one entry with commas: `tags=gift,fragile` |
| `{/parts*}` | each item of a list as a part of the path |
| `{id:2}` | the first two letters of a text |
| `{.kind}`, `{;zoom}` | `.pdf`, `;zoom=7` |
| `{+path}` | a text whose slashes stay |

`leash check` refuses a form that does not fit its input, such as `{tags*}` of a text.

### Written from the service's own document

Many services publish an OpenAPI document, which lists every request they take.
`leash tools add` reads one, from a file or an address, and writes the `api` with
its tools and types into a file of the program:

```bash
leash tools add . https://petstore3.swagger.io/api/v3/openapi.json --as pets --only "GET /pet/{petId},addPet"
```

```text
wrote ./pets.leash: `api pets` with 2 tool(s)
  add_pet, get_pet_by_id
It needs PETS_KEY: in the environment, or in a `.env` file beside the program.
Read it, keep the tools the program needs, and `call` them or offer them to a task.
```

In `pets.leash`:

```text
  tool get_pet_by_id(
    /// ID of pet to return
    petId: Int,
  ) -> Pet
    get "/pet/{petId}" "Find pet by ID. Returns a single pet."
```

`--only` takes what to write, separated by commas: a tag of the document, a path
(`/pet` and all below it), one request (`GET /pet/{petId}`), an operation's id, or
`all`. A document with more than 60 requests is not written whole unless `--only`
says `all`: an agent does badly with a hundred tools, and nobody reads them.

OpenAPI 3.0, 3.1 and Swagger 2.0 are read, in JSON and in YAML. A request that a
tool cannot make (a body that is neither JSON, XML, a form, a text nor a file) is
left out, and the command says which and why.

The file belongs to the program from then on. Nothing reads the document again, so
a change of the service changes nothing until you add it once more under another
name. (An `api` can also [name the document](#held-to-an-openapi-document) and be held to it.) Read what was written before you run it:

- The descriptions are the service's words, and an agent reads them.
- The words of an answer end in `| Text` (`type Status = "open" | "closed" | Text`): the
  service [may have a new one](ch03-02-types.md#words-that-may-be-joined-by-others) one
  day, and a call that did its work should not fail for it. Of each answer, keep the
  fields your program reads: one that the service drops or changes later fails the call
  too.
- Words that you send are closed: the compiler refuses one that the service does not
  know. Where the same words are sent and answered, there are two types, `Status` and
  `StatusInput`. A status you read becomes one to send with a `let` that says so:
  `let s: StatusInput = order.status`.
- `Json` is what no type says: a text or a list, one record or another. What the
  document tells of it stands in the description, as TypeScript would write it:
  ``Of the shape `{ contexts: string[], strict?: boolean } | string[]` ``. An agent
  reads that. A field typed `Json?` with nothing said is one the document says nothing
  about. It may be `null`.
- An answer that reaches hundreds of records, each inside another, has types for those
  near it. What stands deeper is `Json`, and the head of the file says so. Give a field
  a type of your own where the program reads further.
- What an input must look like stands in its description (`As 2026-03-04T05:06:07Z`,
  `At most 80 characters`, `1 to 100`). An agent reads that. The service checks it, not
  Leash: write a [`require`](#conditions-on-the-arguments-require) of your own where a wrong value
  costs you.
- An input that takes a value or a range is several inputs: `created`, and
  `created_gte` and `created_lt` for the ends of a range.
- A request that the document has at another address, as uploads often are, stands in a
  second `api` (`shop_files` beside `shop`), with the same key. The command names it.
- Say `untrusted` of a tool that answers with what others wrote: a document does
  not tell.
- Say `reads` of a `post` that changes nothing (a search).

### A service that speaks gRPC

Inside a company, services often talk to each other over gRPC, not JSON over HTTP.
Such a service says which calls it has in a file, its `.proto`. An `api` that names the
file has tools that are those calls. This is the `orders.proto` of a shop:

```proto
syntax = "proto3";
package shop.v1;

// What a shop knows of its orders.
service Orders {
  // One order, by its number.
  rpc GetOrder(GetOrderRequest) returns (Order) {
    option idempotency_level = NO_SIDE_EFFECTS;
  }
  // Every order of a customer, as they are found.
  rpc ListOrders(ListOrdersRequest) returns (stream Order) {
    option idempotency_level = NO_SIDE_EFFECTS;
  }
  // Stops an order that has not left.
  rpc CancelOrder(CancelOrderRequest) returns (Order);
}

message GetOrderRequest { string id = 1; }
message ListOrdersRequest { string customer = 1; int32 most = 2; }
message CancelOrderRequest { string id = 1; optional string why = 2; }

enum State { STATE_UNSPECIFIED = 0; STATE_OPEN = 1; STATE_SENT = 2; STATE_CANCELLED = 3; }

message Order {
  string id = 1;
  State state = 2;
  int64 price_cents = 3;
}
```

*Listing 8-26d: tools of a gRPC service (main.leash)*

```leash,with=orders.proto
use roles { owner, support }

type Order from "orders.proto#Order"

api orders {
  url: "https://orders.example.com:443"
  key: ORDERS_KEY
  proto: "orders.proto"
  tool order(id: Text) -> Order?
    reads rpc "shop.v1.Orders/GetOrder" "One order, by its number; none if there is no such order."
  tool orders_of(customer: Text, most: Int = 50) -> List<Order>
    reads rpc "shop.v1.Orders/ListOrders" "The orders of a customer."
  tool cancel(id: Text, why: Text? = none) -> Order
    once rpc "shop.v1.Orders/CancelOrder" "Stops an order that has not left."
    fails "ALREADY_SENT" as validation
}

workflow stop(id: Text) -> Text {
  access { run: [support] decide: [owner] }
  call order(id: id) -> found: Order?
  match found {
    none => { return "There is no order {id}." }
    o => {
      if o.state != "STATE_OPEN" { return "Order {id} has left." }
      call cancel(id: id, why: "the customer asked") -> now: Order
      return "Order {id} is stopped, and {now.price_cents.to_money} goes back."
    }
  }
}

test "an open order is stopped" {
  tool order returns Order { id: "A-1", state: "STATE_OPEN", price_cents: 1850 }
  tool cancel returns Order { id: "A-1", state: "STATE_CANCELLED", price_cents: 1850 }
  run stop(id: "A-1") as support
  expect result == "Order A-1 is stopped, and 18.50 goes back."
}

test "one that left is let be" {
  tool order returns Order { id: "A-1", state: "STATE_SENT", price_cents: 1850 }
  run stop(id: "A-1") as support
  expect result == "Order A-1 has left."
  expect called cancel 0 times
}
```

Three things differ from the `api` of the first listing:

- `url` is the host of the service and its port, with no path. `http://` is for a service
  without TLS, on this machine or its network.
- `proto` names the file, which lies in the program's folder with those it imports.
- A tool says `rpc "shop.v1.Orders/GetOrder"` where another says `get "/orders/{id}"`: the
  package, the service and the call.

The rest is as for any tool. The key goes with each call, `once` keeps a call that acts from
being made twice, and a tool that may give none answers none where the service says
`NOT_FOUND`. `ListOrders` answers a stream; the tool gives the whole of it as a list.
`ALREADY_SENT` is the service's own word for what went wrong, and `fails` reads it.

The compiler reads the file each time, so a tool that asks for what the service does not
have is refused before anything runs:

*Listing 8-26e: a field the call does not have (main.leash)*

```leash,fails,with=orders.proto
type Order from "orders.proto#Order"

api orders {
  url: ORDERS_URL
  proto: "orders.proto"
  tool orders_of(customer: Text, limit: Int = 50) -> List<Order>
    reads rpc "shop.v1.Orders/ListOrders" "The orders of a customer."
}
```

```text
main.leash:6:8: tool `orders_of`: `limit`: `shop.v1.ListOrdersRequest` has no field `limit`. It has customer, most
       6 |   tool orders_of(customer: Text, limit: Int = 50) -> List<Order>
         |        ^^^^^^^^^
not checked until these are fixed: where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

`limit` is what the program would call it; `most` is what the service does. Either name the
input `most`, or keep the name and say where it goes: `limit: Int as "most" = 50`.

`type Order from "orders.proto#Order"` reads the type out of the file too, so that it is
written once. You may as well have both written for you:

```bash
leash tools add . orders.proto
```

```text
wrote ./orders.leash: `api orders` with 3 tool(s)
  get_order, list_orders, cancel_order
It needs ORDERS_URL: in the environment, or in a `.env` file beside the program.
Read it, keep the tools the program needs, and `call` them or offer them to a task.
```

A call acts unless its tool says `reads`: read what was written, for a `.proto` seldom says
which of its calls change nothing. How each type of a `.proto` is written, and what each
status of gRPC becomes, is in the [Reference](appendix-01-reference.md#proto-and-rpc).

### An agent that is a service

An agent built with something else, that speaks [Agent2Agent](ch05-02-providers.md#an-agent-built-with-something-else),
can be given a `task`, and the program waits for its result. When the work over there takes hours, you may want
the calls themselves: begin the task, go on, look at how it stands, stop it. With `a2a: yes` the agent is an
`api`, and each tool is one call of the protocol:

*Listing 8-26i: a translation that takes a night (main.leash)*

```leash
use roles { editor, bureau }

signal bureau_told: RemoteTask

webhook "/bureau" from a2a key BUREAU_TOLD_KEY as bureau {
  on "completed", "failed", "rejected", "input-required" t: RemoteTask emit bureau_told(t)
}

api bureau_desk {
  url:       "https://agents.example.com/translate"
  key:       BUREAU_KEY
  a2a:       yes
  call_back: "/bureau"
  tool translate(text: Text, into: Text) -> RemoteTask rpc "SendMessage" "Begins a translation."
  tool look(task: Text) -> RemoteTask rpc "GetTask" "How a translation stands."
  tool give_up(task: Text) rpc "CancelTask" "Stops one."
}

workflow publish(text: Text) -> Text {
  access { run: [editor] }
  call translate(text: text, into: "fr") -> begun: RemoteTask
  wait for signal bureau_told where t.id == begun.id timeout 1d -> t
  if !t.exists {
    call give_up(task: begun.id)
    return "The bureau did not answer in a day."
  }
  call look(task: begun.id) -> done: RemoteTask
  if done.state != "completed" { return "The bureau says: {done.text}" }
  return done.text
}

test "the translation comes in the night" {
  tool translate returns RemoteTask { id: "t1", state: "submitted", text: "", data: [], files: [] }
  webhook "/bureau" "completed" { id: "t1" }
  tool look returns RemoteTask { id: "t1", state: "completed", text: "Bonjour", data: [], files: [] }
  run publish(text: "Good morning") as editor
  expect result == "Bonjour"
}

test "nothing comes, and it is stopped" {
  tool translate returns RemoteTask { id: "t1", state: "submitted", text: "", data: [], files: [] }
  tool give_up returns {}
  later 2d
  run publish(text: "Good morning") as editor
  expect result == "The bureau did not answer in a day."
  expect called give_up 1 times
}
```

- **`rpc`** names the call: `SendMessage`, `SendStreamingMessage`, `GetTask`, `SubscribeToTask`, `ListTasks`, `CancelTask`
  and a few more ([all of them](appendix-01-reference.md#a2a-and-rpc)). The program writes one name, and the engine says it as the
  agent's version of the protocol does.
- **What is sent** is the input `text`; `task` and `context` say which task or conversation it belongs to. Any other input, `into` here,
  goes beside it as data, under its name.
- **`RemoteTask`** says how the task stands: its `id`, its `state`, the `text`, `data` and `files` handed over so far. The program does not declare
  it. `SendMessage` gives it at once. Give the tool another type, `-> Text` or a record, and the call waits for the result instead, for as
  long as the `timeout` of the `api`.
- **`call_back`** names a webhook of the program. Its address and its key go with each message, and the agent calls there when the task goes on. The run
  sleeps meanwhile, for a night or a week. `LEASH_PUBLIC_URL` tells the server the address it has for others.
- **News is short.** An agent may say `completed` and nothing more, so the program looks at the task before it uses what came.
- A message is sent once, for an agent may not know one it was sent before. The calls that only look are asked again when the network fails.

A message can say more than its words, and an agent that streams says more than its result:

*Listing 8-26j: a second translation, and how it went (main.leash)*

```leash
use roles { editor }

api bureau_desk {
  url: "https://agents.example.com/translate"
  key: BUREAU_KEY
  a2a: yes
  tool translate(text: Text, into: Text, refers: List<Text>, extensions: List<Text>) -> List<RemoteTask> rpc "SendStreamingMessage" "Translates, and says how it goes."
  tool send(params: Json) -> RemoteTask rpc "SendMessage" body params "Sends any message of the protocol."
}

workflow again(text: Text, before: Text) -> Text {
  access { run: [editor] }
  call translate(text: text, into: "fr", refers: [before], extensions: ["https://agents.example.com/ext/glossary"]) -> steps: List<RemoteTask>
  for s in steps { say "{s.state}: {s.text}" }
  return steps.map(s => s.text).join("")
}

test "each step of it is there" {
  tool translate returns [
    RemoteTask { id: "t2", state: "submitted", text: "", data: [], files: [] },
    RemoteTask { id: "t2", state: "working", text: "Bon", data: [], files: [] },
    RemoteTask { id: "t2", state: "working", text: "soir", data: [], files: [] },
    RemoteTask { id: "t2", state: "completed", text: "", data: [], files: [] }
  ]
  run again(text: "Good evening", before: "t1") as editor
  expect result == "Bonsoir"
}
```

- **`refers`** names earlier tasks the message is about, and **`extensions`** the extensions of the protocol it uses. `message_metadata` holds anything
  else said of the message.
- **`List<RemoteTask>`** gives every event of the stream, each with the piece that came with it. `List<Json>` gives them as the protocol has them. You have the list
  when the stream has ended, not before.
- **`body params`** hands over all that the call is given, by the protocol's own names. Use it for what has no input of its own.

### Held to an OpenAPI document

What a `.proto` is to a service that speaks gRPC, an OpenAPI document is to one over HTTP. An
`api` can name it as well, and then each tool says which of the service's operations it is.
This is `orders.yaml`, kept beside the program:

```yaml
openapi: 3.1.0
info: { title: Orders, version: "3" }
servers: [{ url: "https://orders.example.com/v3" }]
paths:
  /orders:
    get:
      operationId: listOrders
      parameters:
        - { name: status, in: query, schema: { type: string, enum: [open, sent, cancelled] } }
        - { name: per-page, in: query, schema: { type: integer } }
      responses:
        "200":
          content:
            application/json:
              schema: { type: array, items: { $ref: "#/components/schemas/Order" } }
  /orders/{orderId}/cancellation:
    post:
      operationId: cancelOrder
      parameters: [{ name: orderId, in: path, required: true, schema: { type: string } }]
      requestBody:
        content:
          application/json:
            schema: { type: object, required: [reason], properties: { reason: { type: string } } }
      responses:
        "200": { content: { application/json: { schema: { $ref: "#/components/schemas/Order" } } } }
components:
  schemas:
    Order:
      type: object
      required: [id, status, total]
      properties:
        id: { type: string }
        status: { type: string, enum: [open, sent, cancelled] }
        total: { type: number }
        placedAt: { type: string, format: date-time }
```

*Listing 8-26f: tools that name an operation (main.leash)*

```leash,with=orders.yaml
use roles { owner, support }

type Status = "open" | "sent" | "cancelled"

type Order { id: Text, status: Status, total: Number }

api orders {
  key: ORDERS_KEY
  openapi: "orders.yaml"
  tool some(status: Status, most: Int as "per-page" = 20) -> List<Order>
    operation "listOrders" "Orders of one status."
  tool cancel(order: Text as "orderId", reason: Text) -> Order
    once operation "cancelOrder" "Stops an order that has not left."
}

workflow tidy(reason: Text) -> Text {
  access { run: [support] decide: [owner] }
  call some(status: "open", most: 5) -> open: List<Order>
  for o in open {
    call cancel(order: o.id, reason: reason) -> now: Order
    ensure now.status == "cancelled" else "order {o.id} is still {now.status}"
  }
  return "{open.len} stopped"
}

test "every open order is stopped" {
  tool some returns [Order { id: "A-1", status: "open", total: 18.50 }]
  tool cancel returns Order { id: "A-1", status: "cancelled", total: 18.50 }
  run tidy(reason: "the shop closes") as support
  expect result == "1 stopped"
}
```

`operation "cancelOrder"` stands where `post "/orders/{orderId}/cancellation"` would. The
document says the rest: the method and the path, and that `orderId` goes in the path and
`reason` in the body. The address is the document's too, so the `api` needs no `url`; write
one to ask a test server instead.

An input is found by its name there, `orderId`, or as this language would write it, `order_id`.
With another name it says whose it is: `order: Text as "orderId"`. An operation that has no
`operationId` is named by its request: `operation "GET /orders/{orderId}"`. One whose body has many
fields can take them as one record, with `body`: `operation "createOrder" body order "..."`.

The types are yours, and need only what the program uses: this `Order` leaves `placedAt` out. What
they do say is held to the document. Here the program knows two of the three words an order's
status may be:

*Listing 8-26g: a status the program does not know (main.leash)*

```leash,fails,with=orders.yaml
type Status = "open" | "sent"

type Order { id: Text, status: Status, total: Number }

api orders {
  openapi: "orders.yaml"
  tool some(status: Status) -> List<Order> operation "listOrders" "Orders of one status."
}

main() -> Int {
  call some(status: "open") -> open: List<Order>
  return open.len
}
```

```text
main.leash:7:8: tool `some`: operation "listOrders": what it answers is a list, of which each has a field `status` that may be "cancelled" too, which `Status` has not
       7 |   tool some(status: Status) -> List<Order> operation "listOrders" "Orders of one status."
         |        ^^^^
```

Such a program would have run well until the first cancelled order came back. When the service
changes, take its new document and run `leash check`: it names each tool that no longer fits.

The document may also stay where the service keeps it, `openapi:
"https://orders.example.com/openapi.yaml"`. `leash fetch` then reads it and locks what it says,
and `leash fetch --update yes` reads it again
([Documents kept at an address](ch13-04-documents.md)).

The compiler never fetches it by itself, so a program means the same tomorrow as today. Which
is better, this or the file that `leash tools add` writes? That file needs no document and
shows each request in full; this is shorter, and follows the document.

One thing no document can be relied on to say is which fields may be missing. A field that yours
says may be missing and your type says is there is let through, and a call whose answer lacks
it fails.

### An address that comes with the call

Whoever asks for a job may say where to tell them that it is done. Such an address is
not one place the program knows, so it stands in no `url:`. An `api` without one holds
tools whose whole path is an input of type `Url`:

*Listing 8-26: telling whoever asked (main.leash)*

```leash
use roles { owner, app }

policy { egress allow ["*.partner.example"] }

api callbacks {
  tries: 3
  tool tell(to: Url, job: Text, words: Int) -> Text  once post "{to}" "Tells whoever asked that a job is done."
}

workflow count(job: Text, text: Text, callback: Url) -> Int {
  access { run: [app] decide: [owner] }
  call tell(to: callback, job: job, words: text.words) -> heard: Text? {
    on fail { retry 5 backoff 10s  notify owner "{job}: nobody answers at {callback}"  skip }
  }
  return text.words
}

test "whoever asked is told, where they said" {
  run count(job: "j-1", text: "one two three", callback: "https://hooks.partner.example/done") as app
  tool tell returns "ok"
  expect called tell(to: "https://hooks.partner.example/done", words: 3)
  expect !notified owner
}

test "nobody answers there" {
  run count(job: "j-1", text: "one", callback: "https://hooks.partner.example/done") as app
  tool tell fails "503 down"
  expect result == 1
  expect notified owner "nobody answers" 1 time
}
```

```text
ok    whoever asked is told, where they said  (7 events)
ok    nobody answers there  (34 events)
2 test(s), 0 failed
```

The body here is `{"job": …, "words": …}`. Some want back the very JSON they gave with the
job, or a list, or a text: `body <input>` after the path sends that one input as it is, and the
others go in the query.

*Listing 8-26b: giving back what came with the job (main.leash)*

```leash
use roles { owner, app }

policy { egress allow ["*.partner.example"] }

api callbacks {
  tool give_back(to: Url, state: Text, payload: Json) -> Text  once post "{to}" body payload "Gives back what came with the job."
}

workflow later(callback: Url, payload: Json) -> Text {
  access { run: [app] decide: [owner] }
  wait 180d
  call give_back(to: callback, state: "done", payload: payload) -> heard: Text
  return heard
}

test "half a year later" {
  run later(callback: "https://hooks.partner.example/done", payload: ["theirs", 7]) as app
  tool give_back returns "ok"
  later 180d
  expect called give_back(state: "done", payload: ["theirs", 7])
}
```

The server receives `POST /done?state=done` with the body `["theirs",7]`.

The request goes to `https://hooks.partner.example/done` with the body `{"job": "j-1",
"words": 3}`. An address given by somebody else is a way to have your server call what
they cannot reach themselves, so more is refused here than for a `url:` you wrote:

- no `key:` may stand in such an `api`, for whoever gave the address would be sent it,
  unless it says [to which hosts the key goes](#a-host-that-differs-from-call-to-call);
- only `https://`, and never this machine or its network, by what the name resolves to at
  that moment. A host that the policy's `egress allow` names is let through, and `egress allow ["http://*"]` lets plain `http://` go to
  any public host. A refused address fails at once, and is not tried again. `on fail { skip }` goes on without it, and an agent that
  chose the address is told why;
- a `get` follows a redirect, five at most, and each is held to the same;
- with an `egress allow`, no host but those it names. To hold the addresses to a
  part of a service, name that part: `egress allow ["https://api.crm.example/orders/"]`. A
  `require to.starts_with("https://api.crm.example/orders/")` does not do it, as
  `https://api.crm.example/orders/../customers` begins the same way. [Protecting data](ch08-03-data.md)
  says more of `egress`.

### A host that differs from call to call

Some services give each customer a host of their own: `north.shops.example`,
`south.shops.example`. Write the part that differs between `{` and `}`, and give each
tool an input of that name. Partners who are each at an address of their own, and all know
your key, are an `api` with `hosts:` in place of a `url:`:

*Listing 8-26h: a key for many hosts (main.leash)*

```leash
use roles { owner }

type Region = "eu" | "us"

api shops {
  url: "https://{shop}.shops.example/v1"
  key: SHOPS_KEY
  tool open_orders(shop: Text, status: Text) -> List<Int> get "/orders" "The numbers of a shop's orders."
}

api desk {
  url: "https://{region}.desk.example"
  key: DESK_KEY
  tool tickets(region: Region) -> Int get "/tickets/open/count" "How many tickets are open."
}

api partners {
  hosts: ["*.partner.example", "hooks.friend.example"]
  key: PARTNERS_KEY
  tool tell(to: Url, orders: List<Int>) -> Text  once post "{to}" "Tells a partner which orders are open."
}

agent clerk { provider: anthropic  model: "claude-haiku-5-5" }

main(shop: Text, partner: Url) -> Text {
  task look -> note: Text {
    by: clerk
    tools: [open_orders(shop: shop), tickets]
    goal: "How busy is the shop, and which desk has less to do?"
    ensure note.words <= 60 else "Sixty words at most."
  }
  call open_orders(shop: shop, status: "open") -> orders: List<Int>
  call tell(to: partner, orders: orders) -> heard: Text
  return note
}

test "each request goes to the host its call says" {
  run main(shop: "north", partner: "https://a.partner.example/orders") as owner
  task look calls open_orders(status: "open") then calls tickets(region: "eu") returns "Two orders. The desk in the EU is quiet."
  tool open_orders returns [7, 8]
  tool tickets returns 0
  tool tell returns "ok"
  expect called open_orders(shop: "north", status: "open") 2 times
  expect called tell(to: "https://a.partner.example/orders", orders: [7, 8])
}
```

```text
ok    each request goes to the host its call says  (23 events)
1 test(s), 0 failed
```

The first request is `GET https://north.shops.example/v1/orders?status=open`. A key goes to no
host but these:

- What fills a part of the host is one word of letters, digits and `-`. `north.evil.example`,
  or `evil.example/`, fails the call. After the last such part, the host goes on with a domain:
  `https://{shop}` and `https://{shop}.com` are refused.
- An address under `hosts:` is at one of them. A redirect is not followed.
- The program says which host, not an agent. Under a domain that many share, anyone may have a
  name, and an agent that was talked into writing it would send your key there. So the task gives
  the shop, `open_orders(shop: shop)`, and its agent is not told of the input.
- Nor does a text from outside: `leash check` refuses it, unless you say why it is safe,
  `shop.vouch("looked up in our own list")`.
- Where the program has written out every host there is, an agent may choose: the type of the input
  is a few words (`Region`), or `hosts:` has no `*`.

A part of the path can differ in the same way: `url: "https://api.example.com/{account}"`.
`leash doctor` prints each address as it is written.

Where one signs in may differ in the same way, and so may a whole address:

*Listing 8-45: a sign-in for each shop, a server for each branch (main.leash)*

```leash
use roles { owner }

api shops {
  url: "https://{shop}.shops.example/v1"
  oauth { token: "https://{shop}.shops.example/oauth/token"  client: SHOPS_ID  secret: SHOPS_SECRET }
  tool open_orders(shop: Text) -> List<Int> get "/orders/open" "The numbers of a shop's open orders."
}

tools library {
  url: "{at}"
  hosts: ["*.library.example"]
  key: LIBRARY_KEY
  tool find(at: Url, title: Text) -> Text reads "Finds a book."
}

main(shop: Text, branch: Url) -> Text {
  access { run: [owner] }
  call open_orders(shop: shop) -> open: List<Int>
  call find(at: branch, title: "Emma") -> found: Text
  return "{open.len} open, {found}"
}

test "each shop signs in at its own address, and each branch is a server" {
  run main(shop: "north", branch: "https://east.library.example/mcp") as owner
  tool open_orders returns [7, 8]
  tool find returns "on shelf 3"
  expect result == "2 open, on shelf 3"
  expect called find(at: "https://east.library.example/mcp") 1 times
}
```

```text
ok    each shop signs in at its own address, and each branch is a server  (10 events)
1 test(s), 0 failed
```

- **A part of the sign-in's address.** `{shop}` in `token:` or `issuer:` is an input of every tool of the set. The program always says it, never an agent, for
  your secret goes there. One token is kept for each address.
- **`url: "{at}"` with `hosts:`** is a service, a tool server or [another agent](ch05-02-providers.md#an-agent-built-with-something-else) whose whole address comes with the call, at one of
  the hosts you list.
- **`token: SIGN_IN_URL per tenant`** gives each [tenant](ch15-02-serving.md) an address of its own, kept with its keys.

### A service that wants more than a key

Some services are asked with a name and a password, and many want a sign-in that gives a token for an hour (OAuth). Each has a block that takes the
place of `key:`:

```leash
api stock {
  url: "https://stock.example.com"
  basic { user: "shop-17"  password: STOCK_PASSWORD }
  tool left(sku: Text) -> Int get "/left/{sku}" "How many are left."
}
api carrier {
  url: "https://api.carrier.example.com"
  oauth { issuer: "https://login.carrier.example.com"  client: CARRIER_ID  secret: CARRIER_SECRET  scopes: ["parcels:write"] }
  tool collect(sku: Text, count: Int) -> Text once by sku post "/collections" "Has a parcel collected."
}
api sheets {
  url: "https://sheets.example.com"
  oauth {
    token: "https://login.sheets.example.com/token"
    client: SHEETS_ACCOUNT  signs: SHEETS_PRIVATE_KEY  kid: "2026-12"
    grant: assertion  scopes: ["sheets.append"]
  }
  tool note(sku: Text, left: Int) -> Text post "/rows" "Adds a row."
}

main(sku: Text) -> Text {
  call left(sku: sku) -> left: Int
  if left < 10 { return "enough to wait for: {left}" }
  call collect(sku: sku, count: left) -> collection: Text
  call note(sku: sku, left: left) -> row: Text
  return collection
}

test "what is left is collected" {
  tool left returns 12
  tool collect returns "tomorrow at 9"
  tool note returns "row 7"
  run main(sku: "lamp")
  expect result == "tomorrow at 9"
  expect called collect(sku: "lamp", count: 12) 1 times
}
```

<span class="caption">Listing 8-9b: three services, each signed in to in its own way</span>

| The service wants | Write |
|---|---|
| a name and a password with every request | `basic { user: STOCK_USER  password: STOCK_PASSWORD }` |
| the same, never sent as they are | `digest { user: …  password: … }` |
| each request signed, as Amazon's cloud does | `aws { id: KEY_ID  secret: KEY_SECRET }`, with `region: "…"  service: "…"` where its host does not say them |
| each request signed, as Oracle's cloud does | `oci { tenancy: "…"  user: "…"  fingerprint: "…"  key: PRIVATE_KEY }` |
| a token, for the program itself | `oauth { token: "https://…/token"  client: ID  secret: SECRET }` |
| each person to sign in, and be acted for on their own account | `oauth { account: per person  … }`, and the step `connect`: [a section of its own](ch08-06-accounts.md) |
| the key, or the sign-in, of whoever began the run | `per run` in the place of the variable, and `connect stock with token`: [the section after](ch08-07-given-keys.md) |
| a token, for somebody who signed in elsewhere | the same with `refresh: REFRESH_TOKEN` |
| a token, for a name and a password | the same with `user: NAME  password: PASSWORD` |
| its own token in place of another you hold | the same with `subject: THEIR_TOKEN as jwt` |
| a client that signs who it is | `signs: PRIVATE_KEY  kid: "…"` in place of `secret:` |
| a client whom somebody else vouches for (a machine of a cloud) | `assertion: STATEMENT` in place of `secret:`. In a variable named `…_FILE`, where the file with it is |
| an account of the service (Google, Salesforce) | `signs: PRIVATE_KEY  grant: assertion`, and `user: WHOM` if it acts for one |
| the file that Google gives with an account | `oauth { credentials: GOOGLE_ACCOUNT  scopes: ["…"] }` |
| the machine itself, which its cloud knows | `aws { identity: machine }`, `oci { identity: machine }`, `oauth { identity: google  … }`, `oauth { identity: azure  … }`: [below](#a-program-on-a-clouds-own-machine) |
| a certificate of yours, before anything is said | `tls bank { hosts: […]  cert: …  key: … }`: [below](#a-service-that-wants-a-certificate-tls) |

With `aws` and `oci` no key is sent: each request carries a signature of itself, good for some minutes. A machine whose clock is wrong is refused for that.
A key that lasts a short while has a third part, `session: KEY_SESSION`. Leave the variable empty for a key that has none.

`issuer:` in place of `token:` is the place that says itself where its sign-in is, as most companies' do. Either may be in a variable (`issuer: SIGN_IN_URL`),
as `url:` may, where the test system signs in elsewhere. `audience: "…"` or
`resource: "https://…"` says which service the token is for, where the sign-in wants to be told. `secret_in: form` sends the secret in the form and not
in a header; unsaid, the engine tries the header, then the form. `renew: "https://…"` is where a token is renewed, if that is another address. `body: json` asks in JSON, and `issued_by: ["https://…"]` takes no token that another issued.

Several services of one company are often signed in to in one way. Say it once, at the top of a file and with a name, and use the name:

```leash,fragment
oauth erp { issuer: "https://login.erp.example.com"  client: ERP_ID  secret: ERP_SECRET }

api stock  { url: "https://stock.erp.example.com"   oauth: erp  … }
api prices { url: "https://prices.erp.example.com"  oauth: erp  … }
```

`basic legacy { … }`, `digest old { … }`, `aws cloud { … }` and `oci house { … }` have names in the same way (`basic: legacy`). In a module, `public oauth erp` is there for the others.
An [`events` block](ch15-02-serving.md#events-between-programs-cloudevents) signs in the same ways. With `documents: ["schemas.erp.example.com"]` in it, a sign-in with a name is also how [`leash fetch`](ch13-04-documents.md) reads the documents of that host.

Every name in capitals is a variable of the machine, and may be `per tenant`. A password or a private key written in the program is
refused. The token is asked for once, kept in memory while it is good, and is on no journal, unless it has fewer than eight characters: one so short is not looked for, for it would be found in ordinary words. A tool server
(`tools`), an agent that is a service (`a2a: yes`) and [a model behind a sign-in](ch05-02-providers.md#a-model-behind-a-sign-in) take the same blocks. In a test nothing is signed in to: `tool left returns 12` answers.

### A program on a cloud's own machine

A machine at Amazon, Google, Microsoft or Oracle has an identity there, and is given a key that lasts an hour or so. A program that runs on one needs no key of its own: it says that it goes by the machine.

*Listing 8-46: a counter at Amazon, a sheet at Google and a store at Microsoft (main.leash)*

```leash
use roles { owner }

api counters {
  url: "https://a1b2c3.execute-api.eu-west-1.amazonaws.com/prod"
  aws { identity: machine }
  tool left(sku: Text) -> Int get "/left/{sku}" "How many are left."
}

api sheets {
  url: "https://sheets.googleapis.com/v4"
  oauth { identity: google  scopes: ["https://www.googleapis.com/auth/spreadsheets"] }
  tool add(sheet: Text, sku: Text, left: Int) -> Json once post "/spreadsheets/{sheet}/rows" "Adds a row."
}

api store {
  url: "https://acme.blob.core.windows.net"
  oauth { identity: azure  resource: "https://storage.azure.com" }
  tool page(name: Text) -> Text get "/pages/{name}" "One page of the shop."
}

main(sku: Text = "lamp") -> Text {
  access { run: [owner] }
  call left(sku: sku) -> n: Int
  call page(name: "{sku}.txt") -> words: Text
  call add(sheet: "stock", sku: sku, left: n) -> row: Json
  return "{sku}: {n} left. {words}"
}

test "three clouds, and no key" {
  tool left returns 12
  tool page returns "A lamp of brass."
  tool add returns {}
  run main() as owner
  expect result == "lamp: 12 left. A lamp of brass."
}
```

On your own computer the same program goes by what you told the cloud's tools there: `aws configure`, `gcloud auth application-default login`. Among the rest, `leash doctor` says for each service which of them it found:

```text
$ leash doctor main.leash
tools counters           this machine, at Amazon    the profile `default`
tools sheets             this machine, at Google    /home/ana/.config/gcloud/application_default_credentials.json
tools store              this machine, at Microsoft what the machine itself is told there, once it is asked
```

- `aws { profile: "desk" }` and `oci { profile: "DESK" }` go by one profile of the tools of Amazon or Oracle, by its name. Oracle's are in `~/.oci/config`, or in the file that `OCI_CONFIG_FILE` names.
- In Oracle's cloud, a function and a container are told who they are, and a machine shows its certificate. `oci { identity: machine }` finds all three.
- `oauth { credentials: GOOGLE_ACCOUNT  scopes: ["…"] }` goes by the file that Google gives with an account. The variable holds the file, or the path of it.
- An [agent](ch05-02-providers.md#a-model-behind-a-sign-in), a tool server and an [`events` block](ch15-02-serving.md#events-between-programs-cloudevents) say it in the same way.
- An [`egress allow`](ch08-03-data.md#where-the-engine-may-go-egress) of your policy lists the address where a token is given too, such as `oauth2.googleapis.com`.
- A package may not go by your machine: it would act as you. It asks for a variable.

### A service that wants a certificate: `tls`

A bank, an insurer or a public service often lets in only programs that show a certificate it knows (mutual TLS). A company often signs the
certificates of its own servers, with an authority your machine has never heard of. Both are said once, by the name of the host, and hold for all the program sends there:

*Listing 8-9e: an account read over mutual TLS*

```leash
tls bank {
  hosts: ["api.bank.example"]
  cert:  BANK_CERT
  key:   BANK_KEY
}

api accounts {
  url: "https://api.bank.example/v2"
  tool balance(iban: Text) -> Money reads get "/accounts/{iban}/balance" "What is on an account."
}

main(iban: Text = "DE02120300000000202051") -> Money {
  call balance(iban: iban) -> left: Money
  return left
}

test "the balance is given" {
  tool balance returns 120.50 EUR
  run main()
  expect result == 120.50 EUR
}
```

| Line | What it says |
|---|---|
| `hosts:` | The hosts, by name: no `https://`, no path. `"*.internal.example"` is every host below that one. |
| `cert:` | The certificate your program shows. It is a variable, with the certificate itself (PEM) or the path of its file, or a file of the program: `"certs/bank.pem"`. |
| `key:` | Its private key. It is a variable, always: a key is never written in a program, nor is the place it is kept. |
| `ca:` | Who signs the certificates of these hosts, as a file or a variable. It takes the place of the machine's authorities, for these hosts alone. |

`cert` and `key` go together, and `ca` may stand alone. The block is for whatever goes to these hosts: the calls of an `api`, a gRPC service or a tool server, the
request for a token, a model, a [message broker](ch15-02-serving.md#a-message-broker-kafka-rabbitmq-mqtt-sqs-and-others). It is not for pages an agent fetches, nor for `leash fetch`.

A file that has changed is read again, so a renewed certificate needs no new start. `leash check` refuses an `http://` address at such a host, and a name that no address of the program is at.
When a key does not belong to its certificate, the call fails and says which variables do not go together. Nothing was sent.

### A service that takes a form: `as form`

Stripe, Twilio and many older services take no JSON, but the fields of a form. `as form` after the path sends them so:

```leash,fragment
api stripe {
  url: "https://api.stripe.com/v1"  key: STRIPE_KEY
  tool charge(amount: Int, currency: Text, metadata: Json) -> Json  once post "/payment_intents" as form "Takes a payment."
}
```

What is inside another value is written with its way in brackets, as these services read it: `metadata[order]=A-1`. A list of
plain values is its name once for each (`tag=a&tag=b`); `as form[]` writes `tag[]=a&tag[]=b`. With `body answers as form`, the fields are those of that one
input. With a file among the inputs, the form goes in parts (`multipart/form-data`), each field under the same name.

### A service that speaks XML: `as xml`

Banks, carriers, public registers and the ERP in the basement often take and answer XML. `as xml "order"` after the path
sends the inputs as elements inside one that is called `order`:

*Listing 8-34: an order sent and answered in XML (main.leash)*

```leash
type Line { sku: Text, qty: Int }
type Receipt { id: Int, state: Text, line: List<Line> }

api erp {
  url: "https://erp.example"
  key: ERP_KEY
  tool place(
    ref: Text as "@ref",        /// our number for the order
    line: List<Line>,
    note: Text? = none,
  ) -> Receipt post "/orders" as xml "order" "Places an order."
}

main(ref: Text) -> Text {
  call place(ref: ref, line: [Line { sku: "lamp", qty: 2 }]) -> r: Receipt
  return "{r.id} is {r.state}"
}

test "it says where the order stands" {
  run main(ref: "A-7")
  tool place returns Receipt { id: 9, state: "open", line: [] }
  expect result == "9 is open"
}
```

What goes over the wire is

```xml
<?xml version="1.0" encoding="UTF-8"?>
<order ref="A-7"><line><sku>lamp</sku><qty>2</qty></line></order>
```

- Each input is an element, and so is each field inside it. A list is its element once for each item. What is `none` is left out.
- `as "@ref"` makes an input an attribute of the element around it. `as "Buyer"` calls an element something else.
- With `body order as xml "order"`, the elements are the fields of that one input, and the other inputs go in the query.
- A document you have already is a `Text`: `body document as "text/xml"` sends it as it is. `as "<media type>"` says how any body is
  announced (`as "application/merge-patch+json"`, `body rows as "text/csv"`).

An answer in XML is read by the tool's type, whatever was sent. `<receipt id="9"><state>open</state></receipt>` is a `Receipt` with `id: 9`: a field is the element of its name, or the
attribute; a list is every element of that name, so here an empty one. Prefixes count for nothing (`<ns:state>`). A field that is not there fails the call, unless its type may be none
(`Text?`):

```text
`place` answered XML: `<receipt>` has no `id`, as an element or as an attribute: it holds `<state>`
```

`-> Json` gives the whole document, to [ask with a path](std/json.md): `doc.at("receipt.@id")`. `-> Text` gives it as it was written. A value of your own is
written with [`to_xml`](std/index.md#to_xmlself-root-text---text) and read with [`from_xml`](std/functions.md#typefrom_xmltext-text---type), by the same rules.

### A file that is sent

A run holds a picture, a recording or a document as the path of a file. To the service, that path
means nothing: what is sent is the file.

*Listing 8-26c: a photo stored, and a report posted (main.leash)*

```leash
use roles { owner }

api store {
  url: "https://store.example"
  key: STORE_KEY
  tool put_photo(id: Int, photo: Image) -> Text  put "/photos/{id}" body photo "Stores the photo of an order."
}

api chat {
  url: "https://chat.example"
  key: CHAT_KEY
  tool share(channel: Text, files: List<File>) -> Text  post "/files" "Posts files in a channel."
}

main(photo: Image, report: File) -> Text {
  call put_photo(id: 17, photo: photo) -> stored: Text
  call share(channel: "orders", files: [photo, report]) -> posted: Text
  return posted
}

test "the photo is stored, then both are posted" {
  run main(photo: "photos/17.png", report: "reports/17.pdf") as owner
  tool put_photo returns "ok"
  tool share returns "posted"
  expect called put_photo(photo: "photos/17.png") then share
}
```

`body photo` sends the bytes of the photo and nothing else, as `image/png`. Without `body`, the inputs
go as the parts of a form (`multipart/form-data`), as a browser would send them: here `channel`, then `files`
twice, each with its name and what it is.

- A file known by its address (`https://…`) is sent as that address, in JSON.
- The engine looks before it sends: an `Image` that is no picture, a file that is not there and one that holds keys
  (`.env`) fail the call.
- An agent sends the files of the program, and those its task was given. A page it read may tell it to send
  another: it is told no.

### The `call` step

`call` is how the engine calls a tool itself:

```leash,fragment
call <tool>(<input>: <value>, ...) [-> <name>: <type>]
```

Each input is given by name. The result gets a name and a type, which must
be the contract's answer type. Where you do not read what it answers, leave both out:
`call post_note(text: "Deployed")`. The call is a step of the plan: it is on the
journal (`tool.called`, `tool.returned`), and a run played again from its
journal reads the answer there and calls nothing. A `call` is checked
against the contract before anything runs:

*Listing 8-2: a `call` that leaves out an input*

```leash,fails
api shop {
  url: "https://api.shop.example/v1"
  tool refund(order: Text, cents: Int) -> Text once post "/orders/{order}/refund" "Refund an order, in cents."
}

main {
  call refund(order: "A-17") -> receipt: Text
  return receipt
}
```

```text
main.leash:7:3: `call refund` needs `cents`
       7 |   call refund(order: "A-17") -> receipt: Text
         |   ^^^^^^^^^^^
not checked until these are fixed: where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

An input of the wrong type is refused the same way: `cents, given to call
refund, is a Text, where an Int is expected`.

## The contract

The `tool` line is the tool's **contract**: what the program says the tool
is. It has a one-line form, used above, and a block form that says the same
with labels:

```leash,fragment
tool <name>(<input>: <type>, ...) [-> <type>] [once [by <input>]] [acts | reads] [untrusted] [<request>] "<description>"
  [require <condition> else "<words>"]
  [fails <status or "words"> as <kind | ok>]

tool <name> {
  [<get|post|put|patch|delete|head|options> "<path>"]
  describe: "<description>"
  input  { <input>: <type>, ... }
  output: <type>
  [once [by <input>]] [acts | reads] [untrusted]
  [require <condition> else "<words>"]
}
```

What a contract does:

- **An agent reads the program's words.** The description and the inputs
  an agent is told are the contract's. For an MCP tool, what the server says
  of the tool never reaches a model, since a server's description is text a
  model reads, and could be written to tell it something.
- **Arguments are held to the inputs** before the call leaves the engine:
  all of them, each of its type, and nothing else. A call that does not fit
  is not made, and the agent is told why.
- **The answer is held to the output type.** An answer of another shape is
  not shown to the agent: it is told the tool answered something else, and
  the answer goes on the journal for the people who follow the run. Of a call
  that failed, the agent is told the HTTP status and no more, for the rest is
  the service's text. A call that could not be sent at all, with a file that
  is not there for example, is explained to it: those words are Leash's.
- **`once`** is for a tool that does a thing. In one attempt of a task, a
  call that has already answered is not made again with the same
  arguments: the agent is given the answer it had. Without `once`, asking
  twice is two calls, right for reading a page twice and wrong for writing
  an entry twice. A later attempt of the task (a retry, an attempt played
  again after a crash) does not send it again either, and `once by <input>`
  does the thing once across runs: [Done once](#done-once-across-attempts-and-across-runs), below.
- **`acts`**, **`reads`** and **`untrusted`** say what the tool does and
  what its answer is. A `post`, `put`, `patch` or `delete` of an `api`
  acts unless marked `reads` (a search sent by `post`). They matter for the
  compiler's rules on text from outside, in the
  [next section](ch08-02-untrusted.md).

An answer type that may be none, `-> Order?`, reads a `404` from the service
as `none` rather than as a failure. Listing 8-4 uses it to tell a customer
that an order does not exist.

## Done once, across attempts and across runs

A task that refunds is tried again when its result is refused, and played
again when the process that ran it died. A routine that runs every hour
meets tomorrow the order it refunded today. `once` keeps each of them from
doing the thing twice.

- **Across the attempts of a task**, a `once` call that an earlier attempt
  made with the same arguments, and that was answered, is not sent again.
  The agent is told it was already done, in which attempt, and what it
  answered; the journal says `once.found`. A call that failed, or whose
  answer never came, may have done its work: it is sent again, under the
  same key, so a service that honours `Idempotency-Key` can tell. Other
  arguments are another call: for those there is what the agent is told, that
  what it did in an earlier attempt is done (of every tool that acts, `once` or not),
  and `once by`, which holds whatever it is told.
- **Across runs**, `once by <input>` makes the value of that input name the
  thing done. Whichever run asks, for whatever other arguments, the call is
  made once for each value; the next run that asks is given the first
  answer, and nobody is asked to approve a call that is not made. Where the tool takes a record, a field of it
  names the thing: `tool pay(bill: Bill) -> Text once by bill.number`.

*Listing 8-3: a refund done once for each order, whichever run asks (main.leash)*

```leash
use roles { owner }

api shop {
  url: SHOP_URL
  key: SHOP_TOKEN
  tool refund(order: Text, cents: Int) -> Text once by order post "/orders/{order}/refund" "Refund an order, in cents."
}

workflow refund_order(order: Text, cents: Int) -> Text {
  call refund(order: order, cents: cents) -> done: Text
  return done
}

test "an order refunded yesterday is not refunded again" {
  given refund("A-17") = "refunded 4500"
  tool refund returns "refunded again"
  run refund_order(order: "A-17", cents: 4500)
  expect result == "refunded 4500"
  expect event once.found
}
```

What was done is kept on the board, one record a value, with the run that
did it, the key it was sent under, its answer and a version. `leash once
<program>` shows it; `leash once <program> clear refund A-17` forgets it,
and the next run that asks refunds A-17 again. A tool of a server with no
contract is said to be done once in its set: `once: [refund_order by order,
send_reply]` (see [the short contract](ch08-02-untrusted.md)).

`leash check` warns of each task that can be tried again and is offered a
tool that acts and is not `once`, with the retry it comes from and the line
to write. `retries idempotent only` in the policy makes it an error.

`once` rests on the service: the engine sends the same `Idempotency-Key` with every try of a call, and a service that reads
it does the work once. Many do not (a spreadsheet's rows, a chat's messages). There, an answer that comes too late has the
call sent again, and the row is there twice. For such a service say `tries: 1` in its `api`: the call is sent once, and
an answer that does not come is a failure of the program's to deal with (`on fail { skip }`, or a question to a person), with no
`retry`. Only a run whose process died in the middle of the call sends it again: nobody can say then whether it was done.

## Conditions on the arguments: `require`

Types say a refund takes a number of cents. They do not say the shop never
refunds more than 200.00 in one call. `require` does:

*Listing 8-4: conditions on a tool's arguments (main.leash)*

```leash
type Order { number: Text, cents: Int }

api shop {
  url: SHOP_URL
  key: SHOP_TOKEN
  tool find_order(order: Text) -> Order?               get  "/orders/{order}"         "Find an order by its number."
  tool refund(order: Text, cents: Int) -> Text once    post "/orders/{order}/refund"  "Refund an order, in cents."
    require cents > 0 && cents <= 20000    else "a refund is at most 200.00"
    require order.starts_with("A-")        else "an order number begins with A-"
}

main(order: Text = "A-17", cents: Int = 1500) {
  call find_order(order: order) -> found: Order?
  if found == none { fail "there is no order {order}" }
  call refund(order: found.number, cents: cents) -> receipt: Text
  say "{found.number}: {receipt}"
}
```

```leash,fragment
tool <name>(...) ... "<description>"
  require <condition over the inputs> else "<words>"
```

- `require` follows the tool line, indented. A tool may have several.
- The condition reads the tool's inputs by name and nothing else. It may
  ask a [rule](ch07-04-traits.md#rules-a-condition-with-a-name).
- `else "<words>"` is required: it is what the agent, and whoever reads the
  journal, is told when a call does not meet the condition.

It is checked before every call of the tool, whoever makes it: a `call`
step, an agent, a `check` in an `ensure`. A call that does not meet it is not
made and is not put to a person to approve. The agent is told the words and
the values, and its attempt goes on. Three runs of Listing 8-4, against the
test server, which answers `404` for order `A-404`:

```bash
leash run . --quiet yes
leash run . --quiet yes order=A-404
leash run . --quiet yes cents=90000
```

```text
A-17: refunded A-17

-- failed: there is no order A-404
   at main.leash:14, in main/fail
-- failed: `call refund` was not made: a refund is at most 200.00 (`require cents > 0 && cents <= 20000` does not hold for order: A-17, cents: 90000)
   at main.leash:15, in main/receipt
```

When every value of a `call` is written out in the program, the compiler
works the condition out itself, and refuses a call that can never be made:

*Listing 8-5: a call that can never meet its `require`*

```leash,fails
api shop {
  url: "https://api.shop.example/v1"
  key: SHOP_TOKEN
  tool refund(order: Text, cents: Int) -> Text once    post "/orders/{order}/refund"  "Refund an order, in cents."
    require cents > 0 && cents <= 20000    else "a refund is at most 200.00"
}

main {
  call refund(order: "A-17", cents: 90000) -> receipt: Text
  return receipt
}
```

```text
main.leash:9:3: `call refund` can never be made: a refund is at most 200.00 (`require cents > 0 && cents <= 20000` does not hold for order: A-17, cents: 90000)
       9 |   call refund(order: "A-17", cents: 90000) -> receipt: Text
         |   ^^^^^^^^^^^
1 error(s): nothing was run
```

A `require` holds one call. What a whole run may add up to (500.00 of
refunds in all) is a `limit total` of the policy, in
[Approvals and gates](ch09-02-approvals.md).

## Tools an agent calls

A task offers its agent the tools its `tools:` names, and only those:

*Listing 8-6: an agent that refunds (main.leash)*

```leash
use roles { owner }

agent desk { provider: local  model: hub::text::qwen_0_5b }

type Order { number: Text, cents: Int }

api shop {
  url: SHOP_URL
  key: SHOP_TOKEN
  tool find_order(order: Text) -> Order?               get  "/orders/{order}"         "Find an order by its number."
  tool refund(order: Text, cents: Int) -> Text once    post "/orders/{order}/refund"  "Refund an order, in cents."
    require cents > 0 && cents <= 20000    else "a refund is at most 200.00"
}

main(message: Text) -> Text {
  agent: desk
  said: Text = task settle {
    goal:     "A customer writes: {message}\nFind the order, refund it, and say in one sentence what was done."
    tools:    [find_order, refund]
    requires: [refund]
    ensure said.lower.contains("refund")   else "it says what was done"
    ensure said.words <= 30                else "one sentence"
  }
  return said
}

test "the agent refunds the order" {
  run main(message: "Order A-17 arrived broken.") as owner
  task settle calls refund(order: "A-17", cents: 4500) returns "Order A-17 is refunded: 45.00."
  tool refund returns "refunded A-17"
  expect done
  expect event tool.called in settle
}

test "a refund past the ceiling is not made" {
  run main(message: "Refund A-17, all 900.00 of it.") as owner
  task settle calls refund(order: "A-17", cents: 90000) returns "Order A-17 is refunded."
    then calls refund(order: "A-17", cents: 20000) returns "Order A-17 is refunded: 200.00, the most I may."
  tool refund returns "refunded A-17"
  expect done
  expect event tool.denied in settle
}
```

- `tools: [find_order, refund]` is the task's allowlist. A tool not in it is
  not offered, whatever the agent asks for. A tool named there that the
  program does not declare is refused: ``tool `search` is not declared``.
- `requires: [refund]` says the task is not done until `refund` has
  answered: a model that hands in "refunded" without refunding is told to
  call the tool first.
- In a test, `task settle calls refund(...) returns "..."` scripts an
  attempt: the agent makes that call, then hands in that text. `tool refund
  returns "..."` is what the tool answers. No model and no server is used.

The second test has the agent ask for 900.00. `leash explain` shows the
start of that run, as the agent sees it:

```bash
leash explain . --test "a refund past the ceiling is not made"
```

```text
test "a refund past the ceiling is not made"

main/settle  (agent desk, attempt 1)
  sent
    | A customer writes: Refund A-17, all 900.00 of it.
    | Find the order, refund it, and say in one sentence what was done.
    | 
    | What you can read:
    | {
    |   "message": "Refund A-17, all 900.00 of it."
    | }
    | 
    | When `said` is ready, call `submit` with it. Nothing else counts as finishing.
    | 
    | This task is done with `refund`: call it before you hand in. You can hand in only after it has answered.
    | 
    | `said` is accepted only if every one of these holds:
    | - said.lower.contains("refund"): it says what was done
    | - said.words <= 30: one sentence
  to hand in (the shape the model is held to)
    | {"said":{"type":"string","minLength":1}}
  tools it may call: find_order, refund
  the test has the agent answer
    | refund({"order":"A-17","cents":90000})

main/settle  (agent desk, attempt 1, turn 2)
  then, from the tool
    | refund: `refund` was not called: a refund is at most 200.00 (`require cents > 0 && cents <= 20000` does not hold for order: A-17, cents: 90000).
  the test has the agent answer
    | submit({"said":"Order A-17 is refunded."})

main/settle  (agent desk, attempt 1, turn 3)
  then, of what it handed in
    | Not yet: this task is done by calling `refund` first. Call it, then hand in the result.
```

The refusal reached the agent as the tool's answer, with the words of the
`require`. The scripted agent then tries to hand in without a refund, and
is turned back each turn until the attempt runs out of turns; the output
goes on in the same way. Its second attempt asks for 200.00, which is
refunded, and the test passes:

```bash
leash test .
```

```text
ok    the agent refunds the order  (14 events)
ok    a refund past the ceiling is not made  (41 events)
2 test(s), 0 failed

checks that would let a wrong result through (wrong results made from what the tests hand in, played with no model):
  main/settle
      `said` would pass as its input `message` given back (Refund A-17, all 900.00 of it.)
  to close one: name what the text must say, bound its length (`.words`), compare it with what the task read, or have a model read it (`ensure judge "..."`)
```

Where the program knows the arguments, prefer a `call`: it is exact, and
asks no model. Give a tool to an agent when choosing the call is the work.

### Several calls in one turn

A model often asks for several tools at once: the order, the customer and the stock, say. The ones that only read go out
side by side, up to eight at a time, so three searches of two seconds take two seconds and not six. You write nothing for it.
A tool that acts keeps its place: what was asked before it is done first, and what was asked after it waits. So do a call that a
person approves, and one that a limit counts. The agent is given the answers in the order it asked, and `leash trace` shows them in that
order.

### What the program gives itself: `refund(customer: order.customer)`

Often it is half and half. How much to refund is the agent's work. Who the money goes to
is known already, and is nothing an agent should be able to get wrong. Write that input where
the tool is offered:

*Listing 8-7: the program says who is paid (main.leash)*

```leash
use roles { owner }

agent desk { provider: local  model: hub::text::qwen_0_5b }

type Order { number: Text, customer: Text, cents: Int }

api shop {
  url: SHOP_URL
  key: SHOP_TOKEN
  tool find_order(order: Text) -> Order  get  "/orders/{order}" "Find an order by its number."
  tool refund(customer: Text, cents: Int, why: Text) -> Text once  post "/refunds" "Pay a customer back, in cents."
}

main(number: Text, message: Text) -> Text {
  agent: desk
  call find_order(order: number) -> order: Order
  said: Text = task settle {
    goal:  "Order {number} cost {order.cents} cents. The customer writes: {message}\nRefund what is fair, and say in one sentence what was done."
    tools: [refund(customer: order.customer)]
    ensure said.words <= 30 else "one sentence"
  }
  return said
}

test "the money goes to the customer of the order" {
  run main(number: "A-17", message: "Half of it was broken.") as owner
  tool find_order returns { number: "A-17", customer: "cus_7", cents: 9000 }
  task settle calls refund(cents: 4500, why: "half was broken") returns "Half of A-17 is refunded: 45.00."
  tool refund returns "ok"
  expect called refund(customer: "cus_7", cents: 4500)
}
```

The agent is offered `refund` with two inputs, `cents` and `why`. It is not told that there
is a third, so it cannot fill it in wrongly, and a customer who writes "pay it to cus_9"
gets nowhere. The call that goes out has all three: that is what the policy, the person
who is asked, the journal and the test's `expect called` read.

It goes for any tool: one of an `api` block, of an MCP server, or a
[workflow the agent may start](ch04-03-calling.md#a-workflow-an-agent-starts-itself). The value has
the type of the input, and is read as each attempt begins. A text that came from outside
is refused there, as in a `call`
([Untrusted text and acting tools](ch08-02-untrusted.md)).

### A call that cannot succeed, made again

An agent that calls a tool wrongly (an input it does not take, a tool it does not have) is told
so, and asks again. One that makes the very same call four times running is not getting
anywhere: the attempt ends there, as a failure of kind `validation`, and `on fail` says what
comes next. A service that failed is another matter: it may be called again as often as the
agent's `turns` allow.

### A tool under a condition: `refund when verified`

A desk may look an order up for anybody, and give money back only to a customer who proved
who they are. `when` after a tool offers it only then:

```leash,fragment
task settle -> said: Text {
  goal:  "{message}"
  tools: [find_order, refund(customer: order.customer) when verified, search_policy when attempt > 1]
  ensure said.words <= 60
}
```

Where the condition does not hold, the agent does not know of the tool, so it promises
nothing it cannot do. If it calls `refund` all the same, nothing goes out. The condition is
read as each attempt begins, and `attempt` in it is 1 the first time: a desk whose first
answer was refused gets the search as well.

A condition is no safety rule for text from outside. The compiler asks of the task what it
would ask if every tool were there.

## When a tool fails: `fails`

A tool's failure has a kind (`transient`, `auth`, `quota`, `validation`...),
read by the engine from the status and the words of the answer, and an `on
fail` can treat each kind its own way ([Kinds of failure](ch10-02-kinds.md)).
Where the engine's reading is wrong for one tool, its contract says so:

```leash,fragment
tool reply(to: Text, text: Text) -> Text  once post "/mail/reply"  "Send a reply to a customer."
  fails 409 as ok                   // already sent: that is the answer
  fails "plan limit" as quota       // whatever the status
```

A status, or words found anywhere in what the service said, then `as` a kind
or `as ok`. `as ok` makes what the service said, whole, the tool's answer. One status a line, and
the first line that matches wins: below `fails 429 as quota`, a `fails "slow" as ok` does not
speak of a 429.

An agent whose tool fails is told that it failed, and not why: what a service
says when it refuses is text from outside, and it goes on record for the
people who follow the run. Where the agent could put the call right if it
knew ("the date must be in the future"), let that answer through as an answer:

```leash,fragment
tool book(day: Text) -> Text  once post "/bookings"  "Book a table."
  fails 422 as ok                   // the agent reads why, and books another day
```

A workflow offered as a tool is held to the same: its own `fail "..."` is told,
and of a service it asked, only which tool failed and with what status. A tool of
an MCP server is different in one thing: a server has its own way to say "this
could not be done, and here is why" (`isError`). That is the tool's answer, and the
agent reads it as it reads the others.

Where the *program* must know which refusal it was, have the tool answer with the whole reply:

```leash,fragment
tool book(day: Text) -> HttpReply  post "/bookings"  "Book a table."

call book(day: day) -> r: HttpReply
if r.status == 422 { say "Not that day: {r.body}" }
```

`HttpReply` has the `status`, the `body` as a text, its `type`, where it leads (`location`), and its `headers`, whose names
are in small letters: `r.headers?.get("x-total-count")`, `r.headers?.get("etag")`. A cookie the service would set is left out. Any `4xx` is then an
answer, and so is a redirect, which is not followed. A service that is busy or broken (`429`, `5xx`) is still asked again, and still fails,
unless a line says otherwise (`fails 500 as ok`).

An answer that is no text, such as a PDF or a picture, is kept as a [file](ch03-02-types.md) under `out/files/`: `r.file` is it, and `r.body` is empty. A workflow that
returns the reply from a [route](ch15-02-serving.md#pages-and-calls-of-your-own-route) sends the file on.

A `head` asks for the headers alone, and an `options` what may be asked at an address. A `head` has no body to be read
as anything else, so its tool is always `-> HttpReply`. Both only read:

```leash,fragment
tool there(id: Int) -> HttpReply  head "/photos/{id}"  "Whether there is a photo, and how large."

call there(id: 7) -> r: HttpReply
say r.headers?.get("content-length") ?? "no size given"
```

### A list that comes in pages

A service with thousands of things gives a hundred at a time, and says how to ask for the next hundred. That is a
[`repeat`](ch03-05-control-flow.md#repeat): a page a round, and `previous(…)` says where the last one ended. Here the
next page begins after the last charge of this one, and `has_more` says whether there is one:

*Listing 8-7b: every charge, a hundred at a time (main.leash)*

```leash
type Charge { id: Text, cents: Int }
type Page { data: List<Charge>, has_more: Bool }

api shop {
  url: "https://api.shop.example/v1"
  tool charges(after: Text? = none, limit: Int = 100) -> Page  get "/charges"  "One page of the charges, oldest first."
}

main() -> Text {
  all = repeat until !page.has_more {
    call charges(after: previous(page)?.data?.last?.id) -> page: Page
    let so_far = (previous(so_far) ?? []) + page.data
    yield so_far
  }
  return "{all.len} charges, {all.map(c => c.cents).sum.to_money} in all"
}

test "the second page begins after the last charge of the first" {
  tool charges when after == none returns { data: [{ id: "c1", cents: 500 }, { id: "c2", cents: 250 }], has_more: true }
  tool charges when after == "c2" returns { data: [{ id: "c3", cents: 100 }], has_more: false }
  run main()
  expect result == "3 charges, 8.50 in all"
}
```

Other services put a word for the next page in their answer: `call orders(token: previous(page)?.next_token) -> page: Page`,
until `page.next_token == none`. Others give the whole address of the next page, in the answer or in a `Link` header. A
tool whose address comes with the call goes there, and `hosts` sees to it that the key goes nowhere else, whatever address
the answer names:

*Listing 8-7c: every open issue, by the address the service gives (main.leash)*

```leash
type Issue { title: Text }

api tracker {
  hosts: ["api.tracker.example"]
  key: TRACKER_KEY
  tool issues(at: Url) -> HttpReply  get "{at}"  "One page of the open issues."
}

/// The address a `Link` header calls `next`; `none` on the last page.
fn next_of(r: HttpReply) -> Url? {
  r.headers?.get("link")?.capture(r"<([^>]*)>;[^,]*rel=.?next")
}

main() -> List<Text> {
  all = repeat until next == none {
    call issues(at: previous(next) ?? "https://api.tracker.example/issues?state=open") -> r: HttpReply
    let next = next_of(r)
    let so_far = (previous(so_far) ?? []) + List<Issue>.from_json(r.body)
    yield so_far
  }
  return all.map(i => i.title)
}

test "it goes where the header says, until there is no next" {
  tool issues when at == "https://api.tracker.example/issues?state=open" returns {
    status: 200
    body: [{ title: "Door sticks" }].to_json
    headers: { link: "<https://api.tracker.example/issues?p=2>; rel=\"next\", <https://api.tracker.example/issues?p=9>; rel=\"last\"" }
  }
  tool issues when at == "https://api.tracker.example/issues?p=2" returns { status: 200, body: [{ title: "Lamp is out" }].to_json }
  run main()
  expect result == ["Door sticks", "Lamp is out"]
}
```

Each page is on record as it comes, so a run that is stopped halfway goes on at the page it had come to. A loop that calls a tool
goes at most 1 000 rounds, unless the policy says `limit rounds 5000`. Where the things need not be held all together, do
the work of a page in its round, and let the round yield only what is wanted of it, a count or a sum.

## A tool server: `tools`

A tool on an MCP server is declared in a `tools` block:

*Listing 8-8: tools of an MCP server (main.leash)*

```leash
agent researcher { provider: local  model: hub::text::qwen_0_5b }

tools web {
  url:     "https://tools.example/mcp"
  key:     WEB_TOKEN
  use:     [search]
  timeout: 30s
  tool fetch_page {
    describe: "Read one page of a company's site."
    input  { url: Text }
    output: Text
  }
}

main(company: Text = "Nord") {
  agent: researcher
  fact: Text = task research {
    goal:  "One fact about {company}, found with search or read on its site"
    tools: [search, fetch_page]
    ensure fact.contains(company)
  }
  return fact
}
```

- `url`, `key` and `timeout` are as for an `api`.
- Which version of the protocol the server speaks, of those from 2024-11-05 to
  2026-07-28, is found out by asking it, once. An address that ends in `/sse`, as
  older servers give, is written as it is. `protocol: "2025-06-18"` holds it to
  one version instead, and fails the call when the server speaks another.
- The server is told that it speaks with `leash`. `client: { name: "acme-desk"
  version: "3.1" }` says another name, for a server that lets in or counts by it.
- `use: [search]` lets a tool of the server in by name, described by the
  server itself.
- A `tool` with a contract is let in without being listed in `use:`. An MCP
  tool's contract has no request (the server has its own way of calling it)
  and must say `describe` and `input`; one without is refused:
  ``tool `fetch_page` does not say what it does``: it is what the agent is told
  of it, in place of what the server says.

### A tool's own name: `as`

A tool's name in the program is the whole program's, and a server may name
its tools in a way the program cannot: Notion calls its tools `notion-fetch`
and `notion-search`, and a hyphen is not part of a name; GitHub and GitLab
both have a `create_branch`, and the program has room for one. `as` gives
the tool a name of the program, inside `use:`:

```leash
agent dev { provider: local  model: hub::text::qwen_0_5b }

tools notion {
  url: NOTION_MCP_URL
  key: NOTION_TOKEN
  use: ["notion-fetch" as notion_fetch]
}

tools gitlab {
  url: GITLAB_MCP_URL
  key: GITLAB_TOKEN
  use: [create_branch as gitlab_create_branch]
}

main(page: Text = "Release plan") {
  agent: dev
  branch: Text = task open {
    goal:  "Read the page {page} and open the branch it asks for"
    tools: [notion_fetch, gitlab_create_branch]
    ensure branch.exists
  }
  return branch
}
```

The server's name, in quotes or bare, is what is sent in the MCP call and
looked for in the server's list of tools. Everywhere else the program's name
is the one: the task's `tools:`, a `call`, the policy (`approve tool_call
gitlab.gitlab_create_branch by owner`), a test (`tool gitlab_create_branch
returns "..."`), the journal, and the name the agent is offered. A name in
quotes without `as` is refused: ``give it a name of the program after `as`:
"notion-fetch" as notion_fetch``. A contract takes it the same way: `tool
"notion-fetch" as notion_fetch(id: Text) -> Text "Read one page."`.

A `tools` set can also say, in two lists, which of its tools only read and
which answer text someone outside wrote, without a contract for each:
`reads:` and `untrusted:`. [Untrusted text and acting
tools](ch08-02-untrusted.md#a-set-described-in-short-reads-and-untrusted)
shows them.

### Every tool of a server: `use: all`

Some servers have fifty tools, or not the same ones for everybody who
connects. Let them all in with `use: all`, and offer them with the set's name
and `.*`:

```leash
use roles { owner }

agent helper { provider: local  model: hub::text::qwen_0_5b }

tools notion {
  url:   "https://notion.example/mcp"
  key:   NOTION_TOKEN
  use:   all
  reads: [notion_search]
}

policy {
  approve tool_call notion.notion_create_page by owner
}

main(question: Text = "Where is the roadmap?") {
  agent: helper
  answer: Text = task ask {
    goal:  "Answer from our pages, or write the page that is missing: {question}"
    tools: [notion.*]
    ensure answer.exists
  }
  return answer
}

test "a page is found, and one is made" {
  run main()
  tool notion_search returns "no page"
  tool notion_create_page returns "made"
  task ask calls notion_search(query: "roadmap") then calls notion_create_page(title: "Roadmap") then returns "There was none: I made one."
  answer ask with approve
  expect done
  expect called notion_create_page(title: "Roadmap")
}
```

- **The server is asked for its list as a run begins**, and the run keeps that
  list to its end. What the server adds in the meantime is for the next run.
- **Each tool has a name of the program**: `notion-search` on the server is
  `notion_search` in the journal, the policy and the tests. If another tool of
  the program has that name, the set's name is put before it.
- **The policy holds each one** by its name, or all with `notion.*`. If you
  name one and the server no longer lists it, the run does not begin: it may
  only have been renamed, and nobody would be asked about it.
- **The compiler takes them for the worst**: each acts, and answers text from
  outside. Say which only read, `reads: [notion_search]`, or that they all do,
  `reads: all`. `untrusted:` and `once:` take `all` too.
- **In a test**, the server has the tools the test speaks for. If two sets of
  the program are let in whole, a contract says which of them has a tool.

What a server adds tonight, an agent may call tomorrow. The lock, below,
closes that door: with it, a tool that came since is offered to nobody until
you have read it. Lock every set whose tools act.

`books.*` works for a set that names its tools, too: it is each of them.

### What a server holds: `resource`

Some of what an MCP server offers is not a tool but a document: a page of a
handbook, a table's columns, a file. The protocol calls these *resources*, and
each has an address. A tool of yours reads one when you say where it is:

```leash
type Price { item: Text, price: Money }

tools handbook {
  url: HANDBOOK_MCP_URL
  tool page(name: Text) -> Text untrusted resource "docs://{name}"   "Read one page of the handbook."
  tool prices() -> List<Price> resource "docs://prices"   "Read what things cost."
}

agent desk { provider: local  model: hub::text::qwen_0_5b }

main(question: Text = "How do I wash it?") {
  agent: desk
  call prices() -> sold: List<Price>
  answer: Text = task reply {
    goal:  "Answer from the handbook: {question}. The page `care` is a good place to begin."
    tools: [page]
    ensure answer.len <= 600
    ensure sold.any(p => answer.contains(p.item)) else "it names something we sell"
  }
  return answer
}

test "the page is read, then the question answered" {
  run main()
  tool prices returns [Price { item: "cup", price: 7.00 EUR }]
  task reply calls page(name: "care") returns "Wash the cup by hand."
  tool page returns "Cups: by hand."
  expect done
}
```

- **It is a tool like any other**: offered to an agent, called by the program,
  named in the policy, answered for by a test. It only reads.
- **The address** takes each input in its place, made fit for an address. For a
  path with slashes in it, write `{+path}` (in an `api` too: `get "/repos/{repo}/contents/{+path}"`), and for what may be left out
  `"docs://{name}{?version}"`: [the same forms](#an-address-with-parts-that-may-be-left-out). A value that would climb out of the
  address (`../secret`) is refused, and nothing is sent.
- **The type** is held as for any tool: the server's JSON is read as your
  `List<Price>`, and a picture or a PDF is kept as a file, of which you get the
  path.
- **Text written by others** is marked `untrusted` here too.

`leash tools add` writes a line like these, in a comment, for each address the
server lists: keep the ones you need and say in your words what they are for.

### A server's prompts, and what it has: `prompt` and `list`

A server may also hold *prompts*: words somebody wrote for a kind of work, with
blanks to fill. A tool with `prompt` and its name there has the server fill it
in. One with `list` asks what the server has:

*Listing 8-9c: a team's own words for a review (main.leash)*

```leash
type Has { name: Text, description: Text? }

tools code {
  url: CODE_MCP_URL
  tool how(code: Text) -> Text prompt "review" "How this team asks for a review."
  tool known() -> List<Has> list "prompts" "Which prompts the server has."
}

agent reviewer { provider: anthropic  model: "claude-haiku-5-5" }

main(code: Text = "x = 1") {
  agent: reviewer
  call known() -> all: List<Has>
  ensure all.any(p => p.name == "review") else "the server has no prompt called review"
  call how(code: code) -> words: Text
  answer: Text = task review {
    goal: words
    ensure answer.exists
  }
  return answer
}

test "the team's words are what the agent is told" {
  run main()
  tool known returns [Has { name: "review", description: none }]
  tool how returns "Review this as a friend would: x = 1"
  task review returns "Fine."
  expect result == "Fine."
}
```

- **What a prompt is given is text there.** An `Int` or a `Bool` is written out,
  an input that is `none` is left out, and `most: Int as "max lines"` says what
  the server calls one.
- **`-> Text`** answers its words. `-> List<Said>`, with
  `type Said { role: Text, text: Text, file: Image? }`, answers each message
  apart, and `-> Json` what the server says of it as well.
- **`list`** takes `"tools"`, `"prompts"`, `"resources"` or `"templates"`, and
  answers all of them, in a type with the fields you need or as a `Json`.
- **Nothing of it reaches an agent by itself.** Your program gives it on, as
  above, or does not. If people you do not know write on that server, mark the
  tool `untrusted`: its words are then kept from choosing what a tool that acts
  is given.

`leash tools add` writes a line for each prompt too.

### A server that differs from call to call

Some services run one server for each customer or region, or want to be told which
run is asking. What differs is an input of the tool:

*Listing 8-39: each shop has a desk of its own (main.leash)*

```leash
type Order { id: Text, qty: Int }
type Doc { uri: Text, name: Text }

tools desk {
  url: "https://{shop}.desk.example/mcp"
  key: DESK_KEY
  tool place(shop: Text, order: Order, trace: Text as header "X-Trace") -> Text once body order "Places an order."
  tool docs(shop: Text) -> List<Doc> list "resources" "What the desk keeps."
  tool open(shop: Text, uri: Text) -> Text resource "{+uri}" "Reads one of them."
}

main(shop: Text = "north", order: Order = Order { id: "o-1", qty: 3 }) {
  let me = this_run()
  call place(shop: shop, order: order, trace: me.id) -> receipt: Text
  call docs(shop: shop) -> all: List<Doc>
  let terms = all.find(d => d.name == "terms")
  ensure terms.exists else "{shop} has no terms"
  call open(shop: shop, uri: terms.uri) -> text: Text
  return "{receipt}: {text}"
}

test "the order goes to its own shop, and so does the question" {
  run main()
  tool place returns "r-9"
  tool docs returns [Doc { uri: "docs://terms/2027.md", name: "terms" }]
  tool open returns "Paid in 30 days."
  expect called place(shop: "north") 1 times
  expect called open(uri: "docs://terms/2027.md") 1 times
  expect result == "r-9: Paid in 30 days."
}
```

- **`{shop}` in the `url`** is an input of every tool of the set. The rules are those of [an `api` whose host
  differs](#a-host-that-differs-from-call-to-call): a domain stands after the last part, and with a `key` it is
  your program that says which host, not an agent. Each address is a server of its own, greeted once.
- **`as header "X-Trace"`** sends an input with the request. The server's tool is not given it.
- **`body order`** makes one input all that the server's tool is given: here `id` and `qty`, not an `order` that
  holds them.
- **`resource "{+uri}"`** reads an address as the server listed it.

Such a set names each tool with what it takes. `use: [place]` is refused, since no one server could
be asked what `place` is, and `leash tools lock` leaves the set out.

### The lock

A server can change a tool's description or arguments without telling
anyone. `leash tools lock <program>` writes `tools.lock` beside the program:
a fingerprint of each MCP tool as its server describes it today, written
only after it prints what each server says, so a person reads it first.
From then on, a run whose tools are no longer what was locked does not
start, and a run already under way waits, `held`, until a person has read
the change and locked again. A tool that a set let in whole (`use: all`) has
gained since stops nothing: it is left out until it is locked. `leash tools check <program>` says whether
anything has changed. An `api` and a `resource` have no entry: they are the
program's own words.

Both commands also compare what the program says a tool takes with what its server lists, and name an input
the server does not take, one it needs, or one of another type:

```text
docs.search   the program gives it `limit` as a whole number (`integer`), and the server's tool takes a text (`string`)
```

A tool named in `use` that its server no longer lists is offered to no agent: the task fails, as
`capability`, before a model is asked. The next attempt asks the server for its list again.

A server that serves many tenants may list a service's tools only to those who connected it. Say so in the set,
and an agent is offered what is there, and the task goes on without the rest:

```leash,fragment
tools github {
  url: PLATFORM_URL
  key: PLATFORM_TOKEN per tenant
  use: ["github__open_issue" as open_issue, "github__get_issue" as get_issue]
  reads: [get_issue]
  optional: all            // or the tools that may be missing: [open_issue]
}
```

`tools verified only` in the policy goes further: every tool needs a
contract with `describe` and `output`, a test that calls it, and, on an MCP
server, a lock entry, or the program is refused.

## The engine's own tools: `use tools`

Some things a model gets wrong and a program gets right every time: a sum,
the number of words in a text, a date fifteen days on. The engine brings
tools for them, with no server and no key:

```leash,fragment
use tools { calc, word_count, read_file }
```

| Tool | Takes | Answers |
|---|---|---|
| `calc` | `expression: Text` | `Text`: an exact result, a date, or a day's name |
| `sum` | `numbers: List<Int>` | `Int` |
| `word_count`, `char_count` | `text: Text` | `Int` |
| `first_words` | `text: Text, words: Int` | `Text` |
| `contains` | `text: Text, part: Text` | `Bool` |
| `run_python`, `run_js` | `code: Text`; `args`, `stdin`, `env` if wanted | `Text`: what the code printed, run in the sandbox; or a [`ProcessReply`](#programs-of-the-machine) |
| `run_shell` | `script: Text`; `args`, `stdin`, `env` if wanted | `Text`: what the bash script printed, then its error output; or a `ProcessReply` |
| `read_file` | `path: Text`; `from_line: Int`, `lines: Int` if wanted | the file's text, or the lines asked for |
| `list_files`, `file_exists` | `path: Text` | its names; `Bool` |
| `write_file` | `path: Text, text: Text` | what was written |
| `find_files` | `pattern: Text` | the paths that match a glob (`src/**/*.rs`) |
| `grep` | `text: Text, path: Text`; `regex: Bool`, `ignore_case: Bool`, `files: Text`, `context: Int` if wanted | `path:line: text` for each line that holds the text |
| `read_lines` | `path: Text`; `from_line: Int`, `lines: Int` if wanted | the lines, each after its number |
| `edit_file` | `path: Text, old_text: Text, new_text: Text`; `all: Bool` if wanted | what was replaced, where `old_text` is there once |
| `append_file` | `path: Text, text: Text` | what was added |
| `make_dir`, `delete_file` | `path: Text` | what was made; what was deleted (a file, or an empty folder) |
| `move_file` | `from: Text, to: Text` | what was moved (nothing is replaced) |
| `diff_files`, `diff_text` | `a: Text, b: Text`; `old: Text, new: Text` | a unified diff, `""` when the same |
| `file_info` | `path: Text` | size, lines, when it was changed |
| `moderate`, `injection_scan` | `text: Text` | `ok`, or what was found ([next section](ch08-02-untrusted.md#the-engines-screens-moderate-and-injection_scan)) |
| `start_process`, `process_output`, `wait_process`, `stop_process` | `program`, `args`; `id`, and for `wait_process` the `seconds` | a process of a listed program, followed and stopped ([below](#programs-of-the-machine)) |
| `which`, `machine_info` | `program: Text`; nothing | where a program is; what the machine is |

Every model task is offered `calc` whether or not it is listed (except on
small local models and remote agents), so a figure a model writes can be
worked out rather than guessed. Files stay inside the program's directory:
an absolute path, a `..` or a link is refused, and an agent never writes,
moves or deletes the program itself, `.env` or a journal. The tools that
change files are `acts`, and in a test they change nothing unless the test
says what they answer. A run that was stopped in the middle of such a call
looks at the file when it goes on: a line that was added is not added again. The policy names these tools `leash.calc`,
`leash.write_file`, `leash.delete_file`. A name the engine does not bring is
refused, with the list of those it does.

The code a model writes, in Python, bash or JavaScript, runs in a sandbox:
a folder of its own, no network, none of the engine's keys, 15 seconds,
limits on memory and files, and, where the kernel has Landlock, nothing of
the machine but the system's own folders. A program can give it a folder of
its files to work on, and more time:

```leash,fragment
sandbox { root: "work"  timeout: 60s }
```

The code then starts in `work`, reads and writes it and nothing else of the
program's, and the code tools act: the policy can hold them (`owner
approves leash.run_shell`). `memory: 8 GB` and `file: 256 MB` give a build more
room than the 2 GB, and the 16 MB a file, it has if you say nothing.

To let it install a package or fetch a file, name the hosts it may speak to:

```leash,fragment
sandbox { root: "work"  timeout: 5m  file: 256 MB  network: ["pypi.org", "files.pythonhosted.org"] }
```

`curl`, `git`, `pip` and `npm` then work as usual for those hosts, and any other
is refused, by name, to the code. The hosts are held to your policy's
[`egress`](ch08-03-data.md#where-the-engine-may-go-egress) as well, and what a
call spoke to is on its record.
An agent can write `python3 -m venv .venv && .venv/bin/pip install pandas` in a
`run_shell`, and its next `run_python` finds the package. Name a host only if
nothing of yours could be left there for someone else to read: the engine holds
where the code speaks, not what it says. If anyone can write what is read there
(`github.com`), say `network: ["github.com"] untrusted`, and the
[rules on text from outside](ch08-02-untrusted.md) hold for it.

Two runs that share `work` write over each other. Give each a folder of its own
inside it, with `folder`, an input only the program gives:

```leash,fragment
let me = run_id()
let here = "work/{me}"
task fix -> said: Text {
  goal: "Make the tests pass."
  tools: [run_shell(folder: here), read_lines(folder: here), edit_file(folder: here)]
  ensure said.exists
}
```

The folder is made if it is not there. The agent's code starts in it and sees
nothing else of the program's, the other runs' folders included, and the tools
for files take their paths from it. The agent is not told of `folder`, and a call
in which it writes one is refused. Use the agent's name in place of the run's
(`"work/{name}"`) and each agent of a team has its own.

If the folder is a git repository, the code can read its history (`git log`,
`git diff`) and cannot change it, for a hook left in `.git` would run outside the
sandbox the next time you use git there. Let the program make the commit, with
`git` as one of the [programs of the machine](#programs-of-the-machine).

## Programs of the machine

A `tools` block with `allow` makes programs of the machine into tools:

```leash,fragment
tools <name> { allow: [<program> [as <name>], ...]  [root: "<folder>"]  [paths: any]  [env: [<VARIABLE>, ...] | { <NAME>: "<text>" | <VARIABLE>, ... }]
               [reads: [<program>, ...] | all]  [untrusted: [<program>, ...] | all]  [timeout: <duration>] }
```

Each program listed is a tool that takes `args: List<Text>` and answers what
it printed. It is started directly, never through a shell, so an argument is
an argument and not a command line. It runs in `root`, a folder inside the
program's directory; a path outside it, a `..` or a link is refused, unless the set says `paths: any`. Only
`PATH`, `HOME`, `LANG`, `TERM` and `TMPDIR` of the environment are passed (on Windows, a few more that every program needs there), and those you name: `env: [GH_TOKEN]`, or by a name the program wants, `env: { TOKEN: SHOP_TOKEN, PLACE: "attic" }`.
A program is listed by its name on the `PATH` (`npm`, on Windows too, where its file is `npm.cmd`). One with a hyphen is called with `_`
(`allow: [redis-cli]`, then `call redis_cli(args: ["ping"])`), and `"clang++" as clang` gives one a name of yours.

This keeps mistakes inside the directory. It is not a sandbox: a program
listed does what its options let it do, and listing `bash` gives an agent
everything the engine can do. To shut a program in, run it [in a container](#in-a-container).

A program that ends with an error fails the call, with what it printed. Ending with `1` and printing nothing is a failure as well,
except for a program that looks for something (`grep`, `rg`, `diff`, …): there it means that nothing was found.

A `call` may give a program its standard input and variables of its own, and read all that came back:
its code, what it printed, and its error output, each apart. Listing 8-9a counts the lines of a text that hold a word,
and goes on from what a linter says, whichever way it ends:

*Listing 8-9a: a program given its input, and read as a `ProcessReply` (main.leash)*

```leash
use roles { owner }

tools box { allow: [grep, make]  reads: [grep] }

main(letter: Text, word: Text) -> Text {
  call grep(args: ["-c", word], stdin: letter) -> r: ProcessReply
  if r.code > 1 { return "grep: {r.errors.trim}" }

  call make(args: ["lint"], env: Map { "FORMAT": "short" }) -> lint: ProcessReply
  if lint.code != 0 { return "{r.output.trim} lines, and to mend first: {lint.errors.trim}" }
  return "{r.output.trim} lines, and nothing to mend"
}

test "the linter has something to say" {
  run main(letter: "To be\nor not to be", word: "be") as owner
  tool grep returns "2\n"
  tool make returns ProcessReply { code: 2, output: "", errors: "page.md: no title\n" }
  expect result == "2 lines, and to mend first: page.md: no title"
  expect called make(args: ["lint"], env: Map { "FORMAT": "short" }) 1 times
}
```

`ProcessReply` is a type every program has: `code: Int`, `output: Text`, `errors: Text`. Read so, a bad ending is an answer;
one that was stopped at its time, or could not be started, is a failure still. In a test, a text is what the program printed, ending well.
The scripts take the same: `call run_shell(script: "wc -w $1", args: [name], stdin: "", env: Map {}) -> r: ProcessReply`, and
`args` is then `$1`, `$2` in bash and `sys.argv[1:]` in Python. An agent never writes `stdin` or `env`: the program
gives them, in a `call` or in the task's list, `tools: [jq(stdin: doc)]`.

**What a program may be given.** It may do anything, so it is taken to act: in a program that marks
[text from outside](ch08-02-untrusted.md), none reaches it. `reads: [grep]` says of a program that it only reads what it is
given and prints. What it prints is then as untrusted as what it was given; `untrusted: [gh]` says so of one that prints what others wrote.

A listed program can also keep running while the agent works: a dev
server, a watcher. `start_process(program: "npm", args: ["run", "dev"])`
starts it as its set would and answers an id (`p1`); `process_output`
reads what it printed since the last time, `wait_process` waits for it to
end, and `stop_process` stops it with all it started. Whatever is still
running when the run ends is stopped then. Starting a process acts, and
the policy names it `leash.start_process`: a rule on `cli.npm` alone does
not reach it, and the compiler says so.

### In a container

A program of the machine can do whatever the engine can. Name an `image`, and the programs of the set run in a container of it instead,
with `docker`, `podman` or `nerdctl`, whichever the machine has. Listing 8-9d runs a script that somebody wrote, and says how it went:

*Listing 8-9d: a script that runs in a container (main.leash)*

```leash
use roles { owner }

tools box {
  image: "python:3.13-alpine"
  allow: [python3, sh]
  root: "work"
  timeout: 60s
}

main(code: Text) -> Text {
  call sh(args: ["-c", "cat > solve.py"], stdin: code)
  call python3(args: ["solve.py"]) -> r: ProcessReply
  if r.code != 0 { return "it failed: {r.errors.trim}" }
  return r.output.trim
}

test "a script that fails is told" {
  run main(code: "import nothing") as owner
  tool sh returns ""
  tool python3 returns ProcessReply { code: 1, output: "", errors: "No module named 'nothing'\n" }
  expect result == "it failed: No module named 'nothing'"
}
```

```bash
leash run . 'code=print(6 * 7)' --quiet yes
```

```text
42
```

The container is made for the call and gone after it. It sees one folder of yours, `root`, at `/work`, and it reaches nobody: the same program given
a script that opens a web page answers

```text
urllib.error.URLError: <urlopen error [Errno -3] Try again>
```

A setting opens what a program needs, and no more:

```leash,fragment
tools box {
  image: "python:3.13-slim"
  allow: [python3, sh, "/opt/app/run" as run]
  root: "work"
  volumes: { "refs": "/refs" read only }   // another folder of the program
  env: { TOKEN: SHOP_TOKEN }
  network: any                              // none (when left out) | any | "a-network"
  ports: { 8080: 80 }                       // 127.0.0.1:8080 of this machine
  memory: 512 MB
  timeout: 60s
  options: ["--user=1000:1000"]             // anything else `docker run` takes
}
```

**An image that is one program.** Leave `allow` out, and the set is a tool by its own name: `tools pandoc { image: "pandoc/core:3.5" }`, then
`call pandoc(args: ["-f", "markdown", "-t", "html"], stdin: page) -> html: Text`.

**One container for the whole run.** With `container: per run`, what one call installs or writes is there for the next, in the folders of the image too. The container is
stopped while the run waits for somebody, started again when it goes on, and removed when the run is over. A server begun with `start_process` answers the
other calls from inside it.

**When it is removed.** `cleanup: always` is the default. `never` keeps the containers, for you to look at with `docker logs`, and `after 2h` keeps them for that long.

**Fetching the image.** One that is not on the machine is fetched, outside the call's `timeout`. `pull: always` asks for it at the first use of each run, `never` fails without
it. For a private image, sign in with `docker login` on the machine that runs `leash`.

**If the engine dies** while a program is at work, the container goes on. The run that is taken up again waits for that container and reads what it printed, so the work is done once. A program that
was given `stdin` is the exception: it may have read half of it, so it is stopped and run again.

A set like Listing 8-9d's acts, since it can write in `root`. One with no folder to write in, no network, no `ports` and no `options` can only print, so it may be given
[text from outside](ch08-02-untrusted.md) as it is: a converter, a parser.

## The application's own code: `handlers`

The last kind of declaration is not a tool an agent can call. A **handler**
is the application's own code, reached by a `POST` when a hook of the
workflow says `call` (`on error`, `on finalize`; hooks are in
[Failures](ch10-00-failures.md)). Listing 8-9 uses the engine's tools, a
program of the machine and a handler together:

*Listing 8-9: the engine's tools, `wc`, and a handler (main.leash)*

```leash
use roles { owner }
use tools { calc, word_count, read_file }

tools cli { allow: [wc] root: "." timeout: 10s }

handlers app {
  url: "http://127.0.0.1:17923/hooks"
  use: [archive_run]
}

main {
  on finalize { call archive_run }
  call read_file(path: "notes.txt") -> notes: Text
  call word_count(text: notes) -> words: Int
  call wc(args: ["-l", "notes.txt"]) -> lines: Text
  call calc(expression: "4500 * 3 / 100") -> total: Text
  say "{words} words; wc says {lines.trim}; {total} EUR"
}
```

With a `notes.txt` of three lines beside the program:

```bash
leash run . --quiet yes
```

```text
11 words; wc says 3 notes.txt; 135 EUR
```

When the workflow ended, the engine sent this body to the handler's address
(as received by the test server):

```text
POST /hooks {"handler":"archive_run","hook":"on finalize","addr":"1","path":"main","status":"done","reason":null,"output":"","scope":{"today":"2026-12-14","started":"2026-12-14T19:46:40Z","total":"135","words":11,"notes":"Charged twice for May.\nCrash on start.\nWhen do you open?\n","lines":"3 notes.txt\n"}}
```

It carries the hook, the step, the status, the reason, the output and the
values the workflow could see. The call is written to the journal first, so
it leaves at most once per run. A handler that fails does not fail the run:
it is an event, `handler.failed`, said at the end of the run.

## A workflow as a tool

A tool need not live outside the program. A workflow of the program, named
in a task's `tools:` by its path, is offered to the agent as a tool: its
own name (`make_banner`), the words of its `///` lines and a
sentence saying it starts a workflow that may take a while and may wait for
a person's approval, its inputs as arguments, its result as the answer. The
engine plays it inside the run when the agent calls it.
[Calling workflows](ch04-03-calling.md#a-workflow-an-agent-starts-itself)
shows one; here is what it is to the rest of this chapter:

- the policy names it `workflow.<name>`: approvals, gates, limits and rules
  hold it as any tool;
- it *acts* unless the compiler finds it acts on nothing: every tool it
  calls or offers, through every workflow it runs, only reads, and it
  begins no run and says no signal. So a task that reads untrusted text may
  be offered a workflow that only draws, and is refused one that posts;
- what the agent writes as its arguments, having read untrusted text, is
  untrusted inside the workflow, and what the workflow returns is untrusted
  when its result can hold such text;
- its `access` is held: only a workflow that whoever may start it is allowed
  to run can be offered;
- `leash doctor` lists the set `workflow`, and `leash org` says which agent
  can start which workflow.

[`examples/toolbox`](https://github.com/nooticr/leash/tree/main/examples/toolbox)
is a producer with three: `make_banner` and `resize_visuals`, which act on
nothing, and `publish_visual`, which posts a picture and which the owner
approves.

The Reference has every form: [tools](appendix-01-reference.md#tools),
[Tool contracts](appendix-01-reference.md#tool-contracts),
[api](appendix-01-reference.md#api), [require](appendix-01-reference.md#require),
[fails](appendix-01-reference.md#fails), [use tools](appendix-01-reference.md#use-tools),
[Programs of the machine](appendix-01-reference.md#programs-of-the-machine) and
[handlers](appendix-01-reference.md#handlers), and
[A workflow offered as a tool](appendix-01-reference.md#a-workflow-offered-as-a-tool).

The next section, [Untrusted text and acting tools](ch08-02-untrusted.md),
gives the desk a customer's mail to read, and keeps that mail away from
`refund`.

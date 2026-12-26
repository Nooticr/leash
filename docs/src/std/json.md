# Json

`Json` holds any JSON value: an object, a list, a text, a number, `true` or
`false`. It is for a document whose shape the program does not write down: the
answer of a service it needs two things of, a page it builds for one, the body of
a request it passes on.

Where the program works on a value, a [record type](../ch03-02-types.md) is
better: the compiler then knows each field, and what a model or a service hands
in is held to it. A `Json` is held to nothing. What one holds is asked of it by
its path, and each answer may be `none`.

```leash
use roles { owner }

type Page { id: Text, title: Text }

api notion {
  url: "https://api.notion.example/v1"
  tool search(query: Text) -> Json reads post "/search" "Finds pages."
  tool add_blocks(page: Text, children: List<Json>) -> Json patch "/blocks/{page}/children" "Adds blocks to a page."
}

fn block(kind: Text, words: Text) -> Json {
  { type: kind, rich_text: [{ type: "text", text: { content: words } }] }
}

main(topic: Text = "tides") -> Text {
  call search(query: topic) -> found: Json
  let id = found.at("results.1.id")?.text ?? ""
  if id == "" {
    return "no page about {topic}"
  }
  let page = Page.from_json(found.at("results.1") ?? {})
  call add_blocks(page: id, children: [block("heading_1", topic), { type: "divider", divider: {} }]) -> done: Json
  return "{page.title}: {done.at("added")?.int ?? 0} added"
}

test "two blocks are added to the first page found" {
  run main() as owner
  tool search returns { results: [{ id: "p1", title: "Tides", tags: ["sea", 4] }], next: none }
  tool add_blocks returns { added: 2 }
  expect result == "Tides: 2 added"
  expect called add_blocks(page: "p1")
}
```

The service is sent the blocks as JSON, and not as a text that writes them.

## Making one

Any value may stand where a `Json` is expected: a text, a number, a list, a map, a
record of the program. A record written there needs no type, `{ type: "divider" }`,
and a list may hold values of several kinds, `[1, "x", none]`, which it may not
anywhere else. A key that could not name a field goes in a `Map`:
`Map { "@type": "Order", "size.eu": 42 }`. An `Agent`, an `Approval` and `none` are not one; a field of a
record that is `none` is written `null`.

```leash
type Lead { name: Text, note: Text? }

main(lead: Lead = Lead { name: "Nord" }) {
  let a: Json = { lead: lead, tags: ["new", 3, true] }
  let b: List<Json> = [1, "x", { deep: [none] }]
  let c = Json.from_json("[1, 2, 3]")
  say a.to_json
  let d: Json = Map { "@type": "Order", "size.eu": 42 }
  say "{b.len} {c.len} {d.get("size.eu")?.int ?? 0}"
}

test "values become a Json, or a text is read as one" {
  run main()
  expect said "3 3 42"
}
```

`Json.from_json(text)` reads a text that writes JSON, and stops the run when it
does not. `T.from_json(j)` goes the other way: it makes a `Json` a value of a type
of the program, or stops the run and says which field is wrong.

## Reading one

| Method | Gives | |
|---|---|---|
| `.at(path)` | `Json?` | what stands at a path of keys and places, a dot between: `.at("results.1.title")`. Places are counted from 1, as lists are |
| `.get(key)` | `Json?` | what stands under one key, for a key that has a dot in it |
| `.text` | `Text?` | the text it is; none when it is anything else |
| `.int` | `Int?` | the whole number it is |
| `.number` | `Number?` | the number it is, whole or not |
| `.bool` | `Bool?` | the `true` or `false` it is |
| `.items` | `List<Json>` | what it lists; `[]` when it is no list |
| `.keys` | `List<Text>` | its keys, in the order they came; `[]` when it is no object |
| `.len` | `Int` | how many items or keys it has; 0 for anything else |
| `.kind` | `Text` | `"object"`, `"list"`, `"text"`, `"number"` or `"bool"`; `"none"` for a `null` in a list |

Nothing is turned into something else on the way: the `.int` of `"3"` is none, and
so is the `.text` of 3. A `null` under a key reads as what is not there. One in a list keeps its place in
`.items`: its `.kind` is `"none"`, and there is nothing in it. `j.title` is refused,
and the refusal says to write `j.at("title")`.

```leash
main(j: Json) {
  let first = j.at("orders.1")
  let names = (j.at("orders")?.items ?? []).filter_map(o => o.at("name")?.text)
  say "{first?.at("id")?.int ?? 0} {names.join(", ")} {j.kind}"
}

test "what is there, and what is not" {
  run main(j: { orders: [{ id: 7, name: "tea" }, { id: 8 }], more: none })
  expect said "7 tea object"
}
```

## Asking it with jq

[jq](https://jqlang.org) is a small language for picking values out of JSON and
putting them together anew. `.jq(…)` plays a jq program on a value:

```leash
type Line { sku: Text, qty: Int }
type Order { id: Int, lines: List<Line> }

main(order: Order, least: Int = 3) -> Text {
  let pieces = order.jq(r".lines | map(.qty) | add")?.int ?? 0
  let large = order.jq_all(r".lines[] | select(.qty >= $least) | .sku", least: least)
  let page = order.jq(r"""
    # what the shop's page is sent
    { order: .id, rows: [.lines[] | "\(.sku) x \(.qty)"] }
  """) ?? {}
  return "{pieces} pieces, {large.len} large, {page.at("rows.1")?.text ?? "-"}"
}

test "an order in three questions" {
  run main(order: { id: 7, lines: [{ sku: "tea", qty: 2 }, { sku: "cup", qty: 5 }] })
  expect result == "7 pieces, 1 large, tea x 2"
}
```

| Method | Gives | |
|---|---|---|
| `.jq(r"…")` | `Json?` | the one value the program gives; `none` when it gives nothing, or `null` |
| `.jq_all(r"…")` | `List<Json>` | every value it gives, in order |

Both are asked of a `Json` and of any other value: a record, a list, a map. A text is
read first: `Json.from_json(text)`.

**It is a raw text**, `r"…"`, written where it is asked. A raw text ends at its first `"`, so a jq program that
holds quotes is written between three, `r"""…"""`, on one line or on several.

**What comes with the run is given by its name.** `least: 3` is `$least` in the
program. It is given as a value, never put into the text, so what somebody wrote cannot
change what the program does.

`leash check` reads the jq program with the rest, and shows a mistake where it stands:

```leash,fails
main(order: Json) -> Text {
  let n = order.jq(r".lines | mpa(.qty) | add")
  return "{n?.int ?? 0}"
}
```

```text
main.leash:2:31: `.jq(...)`: jq has no function `mpa` (did you mean `map`?)
       2 |   let n = order.jq(r".lines | mpa(.qty) | add")
         |                               ^^^
1 error(s): nothing was run
```

It is held to the limits of the program: `limit steps` ends one that goes on without end, a
`within` around it and `leash cancel` stop it. An `error("…")` of its own
fails the step, with that text as the reason. What it gives is `untrusted` or private when
what it was asked of is, or a value it was given.

Its functions are those of jq 1.8. These things are different, on purpose:

- It reads its input and what it is given, and nothing else, so that a run played again from
  its record gives what it gave. There is no `now`, `env`, `input`, `debug` or `halt`: give it the moment:
  `let start = now()`, and then `.jq(r"…", at: start)`.
- Numbers are the [numbers of the language](numbers.md): `0.1 + 0.2` is `0.3`, `1.0` is written `1`, a whole number has 64 bits and
  any other 15 digits, and there is no `nan` and no `infinite`. One beyond them (`1.5e300`) is passed on as it is, and
  working something out with it fails the step.
- `test`, `match` and `sub` take the patterns of the language, with no look-around.
- `import` and `include` are not there: share a jq program by the `fn` that asks it.

Where the steps after it work on what comes out, make it a value of a type:
`Page.from_json(order.jq(r"…") ?? {})`. For one value at a known place, `.at("lines.1.sku")` is shorter.

## Changing one

As every value, a `Json` is made anew and never changed in place.

| Method | Gives | |
|---|---|---|
| `.with(path, value)` | `Json` | the same with a value at a path, in place of the one there. What the path names on its way is made when it is missing; a list may grow by one |
| `.without(path)` | `Json` | the same without what stands at a path |

```leash
main(j: Json = { title: "Q2", meta: { draft: true, by: "ana" } }) -> Json {
  return j.with("title", "Q3").with("meta.seen", ["bo", 2]).without("meta.draft")
}

test "a new one, with what changed" {
  run main()
  expect result == { title: "Q3", meta: { by: "ana", seen: ["bo", 2] } }
}
```

## What agents and callers do with it

A task may answer a `Json` (`-> out: Json`): the model is told that any JSON value
does, and only the task's `ensure`s hold it to anything (`ensure
out.at("title")?.text.exists`). An input, a signal, a note, a field of a record may
be one as well. On the command line an input is written as JSON:
`leash run . j='{"orders": []}'`.

A `Json` carries what its source carried. Made of a value with an
[untrusted](../ch08-02-untrusted.md) or [private](../ch08-03-data.md) field, all of it is untrusted, or
private, since its type no longer says which part is. Its `.kind`, its `.len` and a
`.bool` read from it are not. To keep the marks where they belong, make it a value
of a type first: `Page.from_json(j)`.

A program that declares a type `Json` of its own uses that one.

## See also

- [Map](map.md) for values of one type under texts.
- [`json_at`](functions.md#json_attext-text-path-text---text), which reads one
  value from a JSON text.
- [Declaring tools](../ch08-01-declaring.md) for what a tool takes and answers.

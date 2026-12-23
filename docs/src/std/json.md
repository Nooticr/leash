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
| `.kind` | `Text` | `"object"`, `"list"`, `"text"`, `"number"` or `"bool"` |

Nothing is turned into something else on the way: the `.int` of `"3"` is none, and
so is the `.text` of 3. A `null` reads as what is not there. `j.title` is refused,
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

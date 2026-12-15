# Keys and values

Many languages have a map (a dictionary, a hash): values found by a key,
with keys added and removed as the program runs. **Leash has no `Map`
type.** A type written `Map<Text, Int>` is refused as a type that is not
declared:

```leash,fails
main(prices: Map<Text, Int>) {
  say "{prices}"
}
```

```text
main.leash:1:14: type `Map` is not declared
```

The reason is what a workflow's values are for. Every value a model hands
in, a tool answers or a person provides is held to its type before anything
reads it, and the compiler refuses a field that does not exist, with the
fields the type has. A map whose keys are only known at run time would be the
one value where a misspelt key is not caught, and where a model can add a key
nobody asked for. So Leash gives the four things a map is used for each a
form of its own, every one typed.

| What you would use a map for | What Leash uses |
|---|---|
| a value with known names: a record, a config | a [record type](#known-keys-a-record-type) |
| a small table to look things up in | a [list of pairs](#a-table-to-look-up-a-list-of-pairs) and `find` |
| items counted or gathered by a key | [`group_by`](#gathering-by-a-key-group_by) |
| a JSON object whose keys come from outside | [`json_at`](#keys-that-come-from-outside-json_at) and `Type.from_json` |

## Known keys: a record type

When the keys are known when the program is written, they are the fields of
a record type. Each field has its own type, a field with `?` may be left
out, and a misspelt one is refused before anything runs. A record is
"changed" by making a new one with `...`: every field of the old one, then
those given.

```leash
type Limits { refunds: Int, emails: Int, note: Text? }

main {
  let base = Limits { refunds: 5, emails: 20 }
  let raised = Limits { ...base, emails: 40 }
  say "{raised.refunds} {raised.emails}"
}

test "a record is a map with known keys" {
  run main()
  expect Limits { ...Limits { refunds: 5, emails: 20 }, emails: 40 }.emails == 40
  expect Limits { refunds: 5, emails: 20 }.note == none
}
```

A record may also be written with no declared type, `{ tea: 250, cake: 400 }`.
Its fields are read the same way, but the compiler does not know them, so a
field that is not there reads as `none` at run time instead of being refused.
Declare the type wherever the value lives longer than a line.

## A table to look up: a list of pairs

A small table, keys to values, is a list of tuples, `List<(Text, Int)>`.
[`find`](list.md#findself-f-t--bool---t) looks a key up and gives the pair or
`none`; `?.1` reads the value of the pair found.

```leash
fn price(table: List<(Text, Int)>, item: Text) -> Int? {
  table.find((name, _) => name == item)?.1
}

main(item: Text = "cake") {
  let prices = [("tea", 250), ("cake", 400)]
  say "{price(prices, item) ?? 0}"
}

test "a list of pairs is looked up with find" {
  run main()
  expect price([("tea", 250), ("cake", 400)], "cake") == 400
  expect price([("tea", 250)], "pie") == none
}
```

To "add" a key, make a list with the pair in it (`table + [("pie", 300)]`).
To "remove" one, [`filter`](list.md#filterself-f-t--bool---listt) it out. To
keep one value per key, the last written winning, reverse the list and take
[`unique_by`](list.md#unique_byself-f-t--u---listt) the key. The keys are
[`map`](list.md#mapself-f-t--u---listu)`(p => p.0)`, the values
`map(p => p.1)`.

```leash
fn set(table: List<(Text, Int)>, key: Text, value: Int) -> List<(Text, Int)> {
  table.filter(p => p.0 != key) + [(key, value)]
}

main {
  let prices = set([("tea", 250), ("cake", 400)], "tea", 300)
  say prices.map((k, v) => "{k}={v}").join(" ")
}

test "a key is set by filtering it out and adding it" {
  run main()
  expect set([("tea", 250), ("cake", 400)], "tea", 300) == [("cake", 400), ("tea", 300)]
  expect set([("tea", 250)], "cake", 400).map(p => p.0) == ["tea", "cake"]
}
```

Looking up a list is a walk through it. A table of a few hundred entries is
fast; one of thousands belongs to a tool, or to
[knowledge](../ch12-02-knowledge.md).

## Gathering by a key: group_by

Counting or gathering items by a key, the other common use of a map, is
[`group_by`](list.md#group_byself-f-t--k---listk-listt): one pair for each
key, with the items that gave it, in the order the keys first appear.

```leash
type Ticket { id: Text, kind: Text }

fn counts(tickets: List<Ticket>) -> List<(Text, Int)> {
  tickets.group_by(t => t.kind).map((kind, group) => (kind, group.len))
}

main {
  let tickets = [
    Ticket { id: "1", kind: "bug" }
    Ticket { id: "2", kind: "billing" }
    Ticket { id: "3", kind: "bug" }
  ]
  say counts(tickets).map((k, n) => "{k}: {n}").join(", ")
}

test "group_by counts by a key" {
  run main()
  expect counts([Ticket { id: "1", kind: "bug" }, Ticket { id: "3", kind: "bug" }]) == [("bug", 2)]
}
```

## Keys that come from outside: json_at

When a tool or a file gives a JSON object whose keys are data (currency
codes, product ids), read one key with
[`json_at(text, path)`](functions.md#json_attext-text-path-text---text): a
dotted path of keys and places, which gives the value as a text, or `none`.
When the shape is known, declare it and read the whole with
[`Type.from_json`](functions.md#typefrom_jsontext-text---type).

```leash
type Rate { code: Text, per_100: Int }

main(rates: Text = "{\"USD\": 92, \"GBP\": 117}") {
  let usd = json_at(rates, "USD") ?? "0"
  say "USD {usd}"
}

test "json_at reads a key of a JSON object" {
  run main()
  expect json_at("{\"USD\": 92, \"GBP\": 117}", "GBP") == "117"
  expect json_at("{\"USD\": 92}", "CHF") == none
  expect Rate.from_json("{\"code\": \"USD\", \"per_100\": 92}").per_100 == 92
}
```

## See also

- [Records](../ch07-01-records.md) for declaring record types.
- [List](list.md) for every method on lists of pairs.
- [Built-in functions](functions.md#reading-data) for `json_at`, `csv_rows`
  and `Type.from_csv`.

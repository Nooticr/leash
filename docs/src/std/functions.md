# Built-in functions

A few things a program needs are not asked of one value, so they are not
methods: a list of numbers from one to another, a value written as JSON, a
file of the program's directory, the rows of a CSV. These are the built-in
functions. They are called like a program's own `fn`, by name with values in
brackets: `range(1, 5)`, `json_at(text, "a.b")`. Like every expression, they
are exact and pure: the same values give the same answer, on every machine,
and none of them calls a model or reaches the network. (`read`, `files` and
`file_exists` read the program's own directory, nothing else.) `uuid()` is not one
of them, since it is new each time: it is a step, [`let id =
uuid()`](../ch12-04-locks.md#a-name-nobody-else-has-uuid). Nor are [`random(1, 6)` and
`run_id()`](../ch12-04-locks.md#a-number-drawn-randoma-b-and-the-runs-own-name-run_id), nor `now()`, the
moment a step is reached: [`let at =
now()`](time.md#the-moment-a-step-is-reached-now).

Several of them are the same as a method, for whoever prefers to write it
that way: `div_round(a, b)` is `a.div_round(b)`, `date_in(t)` is
`t.to_date`. Each such pair is linked below.

A program's own `fn` with the same name as a built-in function comes first,
except for `range`, `min` and `max`, which cannot be taken:

```leash,fails
fn range(n: Int) -> List<Int> {
  [n]
}

main {
  say "{range(3)}"
}
```

```text
main.leash:1:4: `range` is a function of the language: choose another name
```

The values a function takes are given in order, without names. Giving the
wrong number of values, or a value of the wrong type, is refused by the
compiler.

---

## Numbers

### `range(from: Int, to: Int) -> List<Int>`

The whole numbers from `from` to `to`, **both included**: `range(1, 5)` is
`[1, 2, 3, 4, 5]`. When `to` is below `from`, the list is empty. More than
10,000 numbers stop the run: a plan stays finite.

```leash
main(pages: Int = 3) {
  for page in range(1, pages) {
    say "page {page} of {pages}"
  }
}

test "range includes both ends" {
  run main()
  expect range(1, 5) == [1, 2, 3, 4, 5]
  expect range(3, 3) == [3]
  expect range(5, 1) == []
}
```

### `min(a: Int, b: Int) -> Int`

The smaller of two numbers. The same as [`a.min(b)`](numbers.md#minself-other-int---int).

```leash
main(asked: Int = 120) {
  say "{min(asked, 100)}"
}

test "min" {
  run main()
  expect min(120, 100) == 100
  expect min(-3, 0) == -3
}
```

### `max(a: Int, b: Int) -> Int`

The larger of two numbers. The same as [`a.max(b)`](numbers.md#maxself-other-int---int).

```leash
main(left: Int = -5) {
  say "{max(left, 0)}"
}

test "max" {
  run main()
  expect max(-5, 0) == 0
}
```

### `abs(n: Int) -> Int`

A number without its sign. The same as [`n.abs`](numbers.md#absself---int).

```leash
main(change: Int = -350) {
  say "{abs(change)}"
}

test "abs" {
  run main()
  expect abs(-350) == 350
}
```

### `pow(n: Int, exponent: Int) -> Int`

`n` multiplied by itself `exponent` times; an exponent below zero, or a
result too large, stops the run. The same as
[`n.pow(exponent)`](numbers.md#powself-exponent-int---int).

```leash
main {
  say "{pow(10, 3)}"
}

test "pow" {
  run main()
  expect pow(10, 3) == 1000
  expect pow(7, 0) == 1
}
```

### `div_round(a: Int, b: Int) -> Int`

`a` divided by `b`, rounded to the nearest whole number, a half away from
zero, as accounts round. Dividing by zero stops the run. The same as
[`a.div_round(b)`](numbers.md#div_roundself-b-int---int).

```leash
main(total: Int = 1000, people: Int = 3) {
  say "{div_round(total, people)} each"
}

test "div_round" {
  run main()
  expect div_round(5, 2) == 3
  expect div_round(-5, 2) == -3
  expect div_round(1000, 3) == 333
}
```

---

## Amounts

### `scaled(text: Text, places: Int) -> Int?`

The number a text writes, times ten to `places`, read however it is written
(a currency around it, spaces or commas between thousands, a comma or a dot
for decimals). `none` when the text writes no number, when the number has
more decimals than `places`, or when `places` is outside 0 to 12. The same as
[`text.to_scaled(places)`](text.md#to_scaledself-places-int---int); with 2
places, [`text.to_cents`](text.md#to_centsself---int). The rules for which
mark is the decimal one are given there.

```leash
main(cell: Text = "1 060,50 €") {
  say "{scaled(cell, 2) ?? 0} cents"
}

test "scaled" {
  run main()
  expect scaled("1 060,50 €", 2) == 106050
  expect scaled("0.125", 3) == 125
  expect scaled("0.125", 2) == none
  expect scaled("abc", 2) == none
}
```

### `decimal(n: Int, places: Int) -> Text`

A whole number written with `places` decimals: `decimal(106050, 2)` is
`"1060.50"`. `places` must be 0 to 12. The same as
[`n.to_decimal(places)`](numbers.md#to_decimalself-places-int---text).

```leash
main(cents: Int = 106050) {
  say decimal(cents, 2)
}

test "decimal" {
  run main()
  expect decimal(106050, 2) == "1060.50"
  expect decimal(5, 2) == "0.05"
}
```

### `grouped(n: Int, places: Int) -> Text`

The same, with a comma between thousands: `grouped(106050, 2)` is
`"1,060.50"`. The same as
[`n.to_grouped(places)`](numbers.md#to_groupedself-places-int---text).

```leash
main(cents: Int = 106050) {
  say grouped(cents, 2)
}

test "grouped" {
  run main()
  expect grouped(106050, 2) == "1,060.50"
  expect grouped(1234567, 0) == "1,234,567"
}
```

### `padded(n: Int, width: Int) -> Text`

A whole number with zeros in front up to `width`: `padded(7, 3)` is
`"007"`. `width` must be 0 to 40. The same as
[`n.padded(width)`](numbers.md#paddedself-width-int---text).

```leash
main(number: Int = 42) {
  say "INV-{padded(number, 5)}"
}

test "padded" {
  run main()
  expect padded(42, 5) == "00042"
  expect padded(12345, 3) == "12345"
}
```

---

## Dates

Dates are texts written `YYYY-MM-DD`; see [Time and durations](time.md).

### `add_days(date: Text, days: Int) -> Text`

The date `days` after `date`; before it, for a number below zero. A `date`
not written `YYYY-MM-DD`, or not a real day, stops the run. The same as
[`date.add_days(days)`](text.md#add_daysself-days-int---text).

```leash
main(sent: Text = "2027-03-30") {
  say add_days(sent, 15)
}

test "add_days" {
  run main()
  expect add_days("2027-03-30", 15) == "2027-04-14"
  expect add_days("2027-01-01", -1) == "2026-12-31"
}
```

### `days_between(from: Text, to: Text) -> Int`

How many days from one date to another; below zero when `to` comes first.
The same as [`from.days_until(to)`](text.md#days_untilself-other-text---int).

```leash
main(sent: Text = "2027-03-30", paid: Text = "2027-04-05") {
  say "{days_between(sent, paid)} days"
}

test "days_between" {
  run main()
  expect days_between("2027-03-30", "2027-04-05") == 6
  expect days_between("2027-04-05", "2027-03-30") == -6
  expect days_between("2028-02-28", "2028-03-01") == 2
}
```

### `weekday(date: Text) -> Text`

The day of the week of a date, in English: `"Monday"`. A text that is not a
date stops the run. The same as [`date.weekday()`](text.md#weekdayself---text).

```leash
main(day: Text = "2027-04-05") {
  say weekday(day)
}

test "weekday" {
  run main()
  expect weekday("2027-04-05") == "Monday"
}
```

### `date_in(text: Text) -> Text?`

The first date a text writes, however it is written, as `YYYY-MM-DD`, or
`none`. A date that could be two (`05/04/2027`) is passed over. The same as
[`text.to_date`](text.md#to_dateself---text), where the forms it reads are
listed.

```leash
main(email: Text = "Delivered on March 28, 2027 at the back door.") {
  say date_in(email) ?? "no date"
}

test "date_in" {
  run main()
  expect date_in("Delivered on March 28, 2027") == "2027-03-28"
  expect date_in("28th of March 2027") == "2027-03-28"
  expect date_in("15 de mayo de 2027") == "2027-05-15"
  expect date_in("no date here") == none
}
```

---

## Reading data

### `json(value: T) -> Text`

Any value written as JSON: a record as an object, a list as an array, a
text quoted and escaped, `none` as `null`. Objects and arrays are laid out
over several lines, indented by two spaces. The same as
[`value.to_json`](index.md#to_jsonself---text).

```leash
type Lead { name: Text, size: Int }

main {
  say json(Lead { name: "Nord", size: 40 })
}

test "json" {
  run main()
  expect json({ a: 1 }) == "{\n  \"a\": 1\n}"
  expect json("x") == "\"x\""
  expect json(3) == "3"
}
```

### `json_at(text: Text, path: Text) -> Text?`

What a JSON text holds at a path: keys and places separated by dots, places
**counted from 1** (`"items.1.price"`). A text found is given as it is; a
number or a `true`/`false` as written; an object or a list as JSON on one
line. `none` when there is nothing at the path, when the path asks a place
of something that is not a list (or place 0), or when the text is not JSON.
An empty path gives the whole.

```leash
main(answer: Text = "{\"order\": {\"items\": [{\"sku\": \"A1\", \"qty\": 2}]}}") {
  say json_at(answer, "order.items.1.sku") ?? "no sku"
}

test "json_at follows a path" {
  run main()
  expect json_at("{\"a\": {\"b\": [10, 20]}}", "a.b.2") == "20"
  expect json_at("{\"a\": [{\"b\": true}]}", "a.1.b") == "true"
  expect json_at("{\"a\": [{\"b\": true}]}", "a") == "[{\"b\":true}]"
  expect json_at("{\"a\": 1}", "x") == none
  expect json_at("not json", "a") == none
}
```

### `csv_rows(text: Text) -> List<List<Text>>`

The rows of a CSV text **under its header** (the first row is left out),
each a list of its fields. Fields are separated by commas, or by the
semicolons or tabs that the header has more of: a spreadsheet writes
semicolons where the comma is in the numbers, as in most of Europe. (A first
line `sep=;`, which Excel understands, says so itself.) A field in double
quotes is read whole, commas and line breaks included, and `""` in it is one
quote. Spaces around a field that is not quoted are taken off. Blank lines
are left out.

```leash
main(data: Text = "name,city\nAna,Lyon\n\n\"Lima, Mia\",Porto") {
  say "{csv_rows(data).len} rows"
}

test "csv_rows" {
  run main()
  expect csv_rows("name,city\nAna,Lyon\n\n\"Lima, Mia\",Porto") == [["Ana", "Lyon"], ["Lima, Mia", "Porto"]]
  expect csv_rows("a\n\"say \"\"hi\"\"\"") == [["say \"hi\""]]
  expect csv_rows("name;due\nAna;12,50") == [["Ana", "12,50"]]
}
```

### `csv_header(text: Text) -> List<Text>`

The names in the first row of a CSV text; `[]` for an empty text.

```leash
main(data: Text = "name, city\nAna,Lyon") {
  say csv_header(data).join(" | ")
}

test "csv_header" {
  run main()
  expect csv_header("name, city\nAna,Lyon") == ["name", "city"]
  expect csv_header("") == []
}
```

### `Type.from_csv(text: Text) -> List<Type>`

The rows of a CSV text as values of a declared record type, each field taken
from the column of its name. Column names are matched capitals aside, with
spaces and dashes read as `_`: the column `Unit Price` fills the field
`unit_price`. A column the type does not have is left aside. A field with
`?` may have no column, or an empty cell, and is then `none`. A field of type
`Int` takes a whole number, a `Number` one with decimals (`12.5`; `12,50` too
where semicolons stand between the fields), a `Bool` a yes or a no (see
[Bool](bool.md#a-bool-from-outside)), a choice type one of its words. A
missing column or a cell of the wrong kind stops the run, naming the row and
the field: `` `Row.from_csv`, row 1, `unit_price`: `x` is not a whole number ``.

```leash
type Line { sku: Text, unit_price: Int, note: Text? }

main(data: Text = "SKU,Unit Price,Colour\nA1,250,red\nB2,990,blue") {
  let lines = Line.from_csv(data)
  say "{lines.len} lines, {lines.sum_by(l => l.unit_price).to_money}"
}

test "from_csv fills records by column name" {
  run main()
  expect Line.from_csv("SKU,Unit Price\nA1,250").at(1).unit_price == 250
  expect Line.from_csv("SKU,Unit Price\nA1,250").at(1).note == none
  expect Line.from_csv("").len == 0
}
```

### `Type.from_json(text: Text) -> Type`

`List<Type>.from_json(text)` gives a list of them, from a text that is a JSON list.

A JSON text as a value of a declared type, held to it: a field missing, a
field of the wrong type, or a text that is not JSON stops the run with the
reason (`` `Row.from_json`: the text is not JSON: … ``). To read a part of a
larger JSON text, give it [`json_at`](#json_attext-text-path-text---text)
first, or read the text as a [`Json`](json.md), which `from_json` takes too.

```leash
type Rate { code: Text, per_100: Int }

main(answer: Text = "{\"rate\": {\"code\": \"USD\", \"per_100\": 92}}") {
  let rate = Rate.from_json(json_at(answer, "rate") ?? "{}")
  say "{rate.code} {rate.per_100}"
}

test "from_json holds the text to the type" {
  run main()
  expect Rate.from_json("{\"code\": \"USD\", \"per_100\": 92}").per_100 == 92
  expect List<Rate>.from_json("[{\"code\": \"USD\", \"per_100\": 92}]").len == 1
}
```

### `Type.from_xml(text: Text) -> Type`

`List<Type>.from_xml(text)` gives a list of them, from the elements inside the first one, which
are all of one name. `Json.from_xml(text)` gives the document as it is, under the name of its first element.

An XML document as a value of a declared type, read by the names of the fields:

- A field is the element of its name, or, where there is none, the attribute.
- A list is every element of that name, in their order.
- `text`, where there is no element called so, is the words of the element itself.
- A field that may be none is none where the document lacks it. Another that is missing stops the
  run, and so do a field of the wrong type and a text that is not well formed.
- Prefixes count for nothing (`<cbc:ID>` is `ID`), and `line_no` is found under `line-no` too.

```leash
type Line { sku: Text, qty: Int }
type Order { id: Text, total: Money, line: List<Line>, note: Text? }

main(document: Text) -> Text {
  let order = Order.from_xml(document)
  return "{order.id}: {order.line.len} lines, {order.total}"
}

test "from_xml reads a document by the type" {
  run main(document: """
    <order id="A-7">
      <total currency="EUR">18.5</total>
      <line sku="k1" qty="2"/>
      <line><sku>k2</sku><qty>1</qty></line>
    </order>
  """)
  expect result == "A-7: 2 lines, 18.50 EUR"
  expect Json.from_xml("<a b='1'><c>2</c></a>").at("a.@b") == "1"
  expect List<Line>.from_xml("<all><l><sku>x</sku><qty>1</qty></l></all>").len == 1
}
```

To take a few words out of a long document, or out of one that is not well formed, ask
[the text itself](text.md#xml-and-feeds). [`to_xml`](index.md#to_xmlself-root-text---text) writes one.

### `labelled(text: Text, label: Text) -> Text?`

What follows a label and its `:` (or `=`) on the first line that has them:
`labelled(email, "Received")` reads `"Received: 2027-03-09"` as
`"2027-03-09"`. The same as
[`text.labelled(label)`](text.md#labelledself-label-text---text), where its
rules are given.

```leash
main(email: Text = "Subject: hi\nReceived: 2027-03-09") {
  say labelled(email, "Received") ?? "no date"
}

test "labelled" {
  run main()
  expect labelled("Subject: hi\nReceived: 2027-03-09", "Received") == "2027-03-09"
  expect labelled("Subject: hi", "Received") == none
}
```

---

## Who answers to whom

For a program that says who its [`people`](../ch11-08-people.md#who-the-people-are) are, each with an `under`: the name of whoever
they answer to. Both stop the run for a name that is none of them.

### `above(who: Text) -> List<Text>`

Everyone over one of the people: their own boss first, then that one's, and so on. Empty for whoever is at the top.

### `under(who: Text) -> List<Text>`

Everyone who answers to one of the people, those who do directly first.

```leash
use roles { owner, clerk, manager }

type Staff { name: Text, role: Text, under: Text? }

fn staff() -> List<Staff> {
  [
    Staff { name: "ana", role: "clerk", under: "mo" },
    Staff { name: "bo", role: "clerk", under: "mo" },
    Staff { name: "mo", role: "manager", under: "zoe" },
    Staff { name: "zoe", role: "owner", under: none },
  ]
}

people: staff()

main(who: Text = "ana") {
  say "{who} answers to {above(who).join(", then ")}"
}

test "up and down" {
  run main()
  expect above("ana") == ["mo", "zoe"]
  expect above("zoe").is_empty
  expect under("zoe") == ["mo", "ana", "bo"]
}
```

## Files of the program

These read the program's own directory, given a path from there. A path
that leads outside it is refused. Each read is done where the expression is
worked out, as the run gets there.

### `read(path: Text) -> Text`

A file as text: a text file as it is, a PDF by the text it shows, a Word
`.docx` by its paragraphs, a workbook (`.xlsx`, `.ods`) of one sheet as CSV.
One of several sheets is not guessed at: [`sheet`](#sheetpath-text-name-text---text)
names it. A text file is UTF-8, or UTF-16 that says so in its first two bytes;
one in other letters stops the run, which names
[`read_as`](#read_aspath-text-letters-text---text). A file that is not there stops the run
(`` `read`: `nope.txt`: No such file or directory ``); ask
[`file_exists`](#file_existspath-text---bool) first when it may not be.

```leash
main {
  let policy = if file_exists("policy.md") { read("policy.md") } else { "No policy written yet." }
  say policy.first_words(12)
}

test "read what is there" {
  run main()
  expect read("main.leash").starts_with("main {")
}
```

### `read_as(path: Text, letters: Text) -> Text`

A text file written in other letters than UTF-8, as older programs of Windows
write them: `"windows-1252"` for Western Europe, `"windows-1250"` for Central
Europe, `"shift_jis"`, `"gbk"` and the others that the
[Encoding Standard](https://encoding.spec.whatwg.org/#names-and-labels) names.
A file that is UTF-8 is read as UTF-8 whatever is named, so the program goes
on the day the other one is brought up to date.

```leash
type Client { nom: Text, solde: Number }

main {
  let clients = if file_exists("clients.csv") { Client.from_csv(read_as("clients.csv", "windows-1252")) } else { [] }
  say "{clients.len} clients"
}

test "the letters are named, and UTF-8 is read as it is" {
  run main()
  expect read_as("main.leash", "windows-1252") == read("main.leash")
}
```

### `sheet(path: Text, name: Text) -> Text`

One sheet of a workbook, `.xlsx` or `.ods`, as CSV: for
[`Type.from_csv`](#typefrom_csvtext-text---listtype),
[`csv_rows`](#csv_rowstext-text---listlisttext) and
[`csv_header`](#csv_headertext-text---listtext). Each cell is what it holds,
and not how the sheet shows it: a day is `2026-03-14`, a moment
`2026-03-15T09:30:00`, an amount `1250.5`, a yes `true`, a formula what it last
came to. An empty cell is an empty field, in its own column. A name that no
sheet has stops the run and lists those there are. The old `.xls` is not read:
save it as `.xlsx`.

```leash
type Client { name: Text, since: Text, balance: Number, vip: Bool }

main(book: Text = "clients.xlsx") {
  let clients = if file_exists(book) { Client.from_csv(sheet(book, "Clients")) } else { [] }
  for c in clients.filter(c => c.vip) { say "{c.name}, since {c.since}" }
}

test "no workbook yet" {
  run main()
  expect done
}
```

### `sheets(path: Text) -> List<Text>`

The names of a workbook's sheets, in their order, hidden ones too.

```leash
main(book: Text = "clients.xlsx") {
  let names = if file_exists(book) { sheets(book) } else { [] }
  say "{names.len} sheets: {names.join(", ")}"
}

test "no workbook yet" {
  run main()
  expect done
}
```

### `files(pattern: Text) -> List<Text>`

The paths of the program's files that match a pattern, where `*` stands for
any characters, `/` included: `files("data/*.csv")`. `*` reaches into
folders, so `files("*.leash")` finds the program's files in every folder
under it; the engine's own folders (`.leash`, and the `.versions` it keeps
beside the journals) are not looked in, nor are `.git`, `target` and
`node_modules`. The pattern is a glob: `**` for any folders, `?` for one
character, `{a,b}` for either (a brace written `\{` in a text:
`files("*.\{md,txt\}")`), `[abc]` for one of them.

```leash
main {
  for path in files("data/*.csv") {
    say path
  }
}

test "no data yet" {
  run main()
  expect files("data/*.csv") == []
}
```

### `file_exists(path: Text) -> Bool`

Whether a file or folder of the program's directory exists.

```leash
main {
  say "{file_exists("main.leash")}"
}

test "file_exists" {
  run main()
  expect file_exists("main.leash")
  expect !file_exists("nope.txt")
}
```

---

## Names that are always there

Some names are not functions but are always defined:

| Name | Is | Where |
|---|---|---|
| `today` | `Text`: the day the run began, `YYYY-MM-DD`, UTC | anywhere in a workflow; see [Time](time.md#the-day-the-run-began-today-and-started) |
| `started` | `Text`: the moment the run began, `YYYY-MM-DDTHH:MM:SSZ` | the same |
| `previous(name)` | what `name` was in the round or item before, or `none` | inside a `repeat` or a `for` that is not `parallel`; see [Control flow](../ch03-05-control-flow.md) |
| `round` | `Int`: the round of a `repeat`, from 1 | inside a `repeat` |
| `result` | what the run handed back | in a test's `expect` |
| `tenant` | the profile of the client business the run is for | in a program that declares `tenant`; see [Tenants](../ch15-04-tenants.md) |

The [Reference](../appendix-01-reference.md#previous-and-round) shows
`previous` and `round` at work.

---

## The engine's tools

The functions above are for the program. The **engine's tools** are for the
models: a small model gets a sum wrong and cannot count the words of its own
sentence, so the engine brings a few tools that do these things exactly, with
no server behind them. A program names those it wants with
`use tools { … }`; a task offers them to its agent with `tools: [calc]`, a
`call` step calls them itself, and `ensure check` can call them in a check.
The policy speaks of them as `leash.calc`, `leash.read_file`, and so on.

| Tool | Takes | Answers | Does |
|---|---|---|---|
| `calc` | `expression: Text` | `Text` | works out a sum exactly (below) |
| `sum` | `numbers: List<Int>` | `Int` | adds up whole numbers; a total too large is an error |
| `word_count` | `text: Text` | `Int` | the words of a text, as [`words`](text.md#wordsself---int) counts them |
| `char_count` | `text: Text` | `Int` | the characters of a text, as [`len`](text.md#lenself---int) counts them |
| `first_words` | `text: Text, words: Int` | `Text` | the first words, as [`first_words`](text.md#first_wordsself-n-int---text) |
| `contains` | `text: Text, part: Text` | `Bool` | whether a text holds a part, letter for letter |
| `read_file` | `path: Text` | `Text` | a file of the program's directory |
| `write_file` | `path: Text, text: Text` | `Text` | writes a file there, replacing it; an acting tool |
| `list_files` | `path: Text` | `List<Text>` | what a folder holds, a folder's name ending in `/` |
| `find_files` | `pattern: Text` | `List<Text>` | the paths that match, `*` for any characters |
| `grep` | `text: Text, path: Text` | `Text` | `path:line: text` for each line that holds the text |
| `file_exists` | `path: Text` | `Bool` | whether a file or folder exists |
| `run_python` | `code: Text` | `Text` | runs Python the model writes, with 15 seconds and no network unless [`sandbox`](../appendix-01-reference.md#sandbox) says otherwise, and answers what it printed. The program may give it `args`, `stdin` and `env`, and read a [`ProcessReply`](../ch08-01-declaring.md#programs-of-the-machine) |
| `moderate` | `text: Text` | `Text` | asks the moderation service the program names: `ok`, or `flagged` and why |
| `injection_scan` | `text: Text` | `Text` | asks the service the program names whether a text holds orders for a model |

Every model task is offered `calc` whether or not the program lists it, so
that a figure a model writes and was not given is worked out, not guessed.

`calc` takes numbers with decimals, `+ - * / %`, `^` for a power, brackets,
`round(x, places)` (a half away from zero), `floor`, `ceil`, `abs`, `min`,
`max`, `sum(a, b, …)`, and dates written `YYYY-MM-DD`: `2027-03-30 + 15` is
a date, `2027-04-05 - 2027-03-30` a number of days, `weekday(2027-04-05)` a
day's name. Every answer is exact: numbers are held as fractions, so
`(1340 - 26.80) * 1.17` is `1536.444`, and `7 / 2` is `3.5`. That last one
differs from `7 / 2` in a program, which is whole division and gives 3: the
tool is for a model's arithmetic, and a program that wants 3.5 divides a
[`Number`](number.md), `7.0 / 2`.

```leash
use tools { calc, sum, word_count, char_count, first_words, contains }

workflow figures() -> Text {
  call calc(expression: "round(2645.71 * 0.92, 2)") -> a: Text
  call calc(expression: "2027-03-30 + 15") -> b: Text
  call calc(expression: "7 / 2") -> c: Text
  call sum(numbers: [1, 2, 3]) -> d: Int
  call word_count(text: "one two  three") -> e: Int
  call char_count(text: "héllo") -> f: Int
  call first_words(text: "a b c d", words: 2) -> g: Text
  call contains(text: "Hello", part: "ell") -> h: Bool
  return "{a}|{b}|{c}|{d}|{e}|{f}|{g}|{h}"
}

test "the engine's tools answer exactly" {
  run figures()
  expect result == "2434.05|2027-04-14|3.5|6|3|5|a b|true"
}
```

See [Declaring tools](../ch08-01-declaring.md) for how tools are given to a
task, and the [Reference](../appendix-01-reference.md#use-tools) for the
files the file tools will not write.

## See also

- [Text](text.md), [Int](numbers.md) and [List](list.md) for the
  methods these functions mirror.
- [Reference: Built-in functions](../appendix-01-reference.md#built-in-functions).

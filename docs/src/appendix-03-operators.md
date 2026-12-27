# C. Operators

This appendix lists every operator and symbol of Leash: first the operators
of expressions, with how tightly each binds and the types it takes, then the
symbols that are part of the language's forms (`=>`, `->`, `...` and the
rest).

## Operators in expressions

From the one that binds **loosest** to the one that binds **tightest**. An
operator lower in the table is worked out first: `1 + 2 * 3` is `1 + (2 * 3)`,
and `a || b && c` is `a || (b && c)`. Brackets group anything differently:
`(1 + 2) * 3`.

| Level | Operator | Name | Takes | Gives | Example | Reads from |
|---|---|---|---|---|---|---|
| 1 | `a \|\| b` | or | `Bool`, `Bool` | `Bool` | `late \|\| urgent` | the left |
| 2 | `a && b` | and | `Bool`, `Bool` | `Bool` | `n > 0 && n < 10` | the left |
| 3 | `a == b` | equal | two values of one type | `Bool` | `kind == "bug"` | one per expression |
| 3 | `a != b` | not equal | two values of one type | `Bool` | `note != none` | one per expression |
| 3 | `a < b`, `a <= b`, `a > b`, `a >= b` | less, at most, more, at least | `Int`, `Int` | `Bool` | `reply.words <= 120` | one per expression |
| 4 | `a ?? b` | or else | `T?`, `T` (or `T?`) | `T` (or `T?`) | `note ?? ""` | the right |
| 5 | `a + b` | add, join | `Int`, `Int`; `Text`, any; any, `Text`; `List<T>`, `List<T>` | `Int`; `Text`; `List<T>` | `"n=" + 3` | the left |
| 5 | `a - b` | subtract | `Int`, `Int` | `Int` | `total - paid` | the left |
| 6 | `a * b` | multiply | `Int`, `Int` | `Int` | `qty * unit_cents` | the left |
| 6 | `a / b` | whole division | `Int`, `Int` | `Int` | `7 / 2` is 3 | the left |
| 6 | `a % b` | remainder | `Int`, `Int` | `Int` | `7 % 2` is 1 | the left |
| 7 | `!a` | not | `Bool` | `Bool` | `!sent` | |
| 7 | `-a` | minus | `Int` | `Int` | `-cents` | |
| 8 | `a.f` | field, or method that takes nothing | a record; any value | the field's type | `lead.name`, `t.len` | the left |
| 8 | `a.m(x, …)` | method | any value | the method's type | `t.split(",")` | the left |
| 8 | `a?.f`, `a?.m(…)` | field or method if there | `T?` | the field's type, `?` | `note?.len` | the left |
| 8 | `a.0`, `a.1` | part of a tuple, from 0 | a tuple | the part's type | `pair.1` | the left |
| 8 | `f(x, …)` | call | a function or an `fn` | its result | `range(1, 5)` | |

"Reads from the left" means `10 - 4 - 3` is `(10 - 4) - 3`, which is 3.
`a ?? b ?? c` reads from the right, `a ?? (b ?? c)`, which gives the first
of the three that is there.

```leash
fn n() -> Int? {
  none
}

main {
  say "{1 + 2 * 3} {(1 + 2) * 3} {10 - 4 - 3} {n() ?? 1 + 1}"
}

test "how operators bind" {
  run main()
  expect 1 + 2 * 3 == 7
  expect (1 + 2) * 3 == 9
  expect 10 - 4 - 3 == 3
  expect 20 / 2 / 5 == 2
  expect (n() ?? 1 + 1) == 2
  expect true || false && false
  expect 1 + 1 == 2 && 3 > 2
}
```

### What each level means

**`||` and `&&`** take a `Bool` on each side, nothing else, and work out
their right side only when they must: `false && x` and `true || x` never
read `x`. The compiler uses this: to the right of `note != none &&`, `note`
reads as a value that is there. See [Bool](std/bool.md#operators). The
words `not` and `and` are reserved, but are not operators.

**`==` and `!=`** compare two values of one type, whatever it is: numbers,
texts (letter for letter, capitals included), records and lists (all they
hold), tuples, choices, agents. Comparing values of two types (a number with
a text) is refused, and so is comparing a `T?` with a value: ask
`== none` first, or give a fallback with `??`. See
[Optional values](std/optional.md#what-the-compiler-refuses).

**`<`, `<=`, `>`, `>=`** order numbers, whole or not, and amounts of
[`Money`](std/money.md) in one currency. Texts are not ordered (`"b" > "a"` is refused); compare dates with
[`days_until`](std/time.md#comparing-dates) and put texts in order with
[`sort`](std/list.md#sortself---listt).

**One comparison per expression.** `a < b < c` is not read as two
comparisons; it is refused. Write `a < b && b < c`.

```leash,fails
main(n: Int = 5) {
  let inside = 0 < n < 10
  say "{inside}"
}
```

```text
main.leash:2:22: one comparison at a time: `0 < n && n < 10`
```

**`??`** gives its left side when it is there and its right side when it is
`none`, working out the right side only then. It binds tighter than the
comparisons and looser than `+`: `n ?? 0 + 1` is `n ?? (0 + 1)`, and
`n ?? 0 > 3` is `(n ?? 0) > 3`. On a value that is never `none`, it is
refused. See [Optional values](std/optional.md#a--b).

**`+`** adds two numbers, puts two texts end to end, and puts two lists of
one type end to end. A text and a number are not added: write the number into
the text, `"n={3}"`. Adding a `Bool` to a number, or two lists of different
types, is refused.

**`-`, `*`, `/`, `%`** take numbers. Of two `Int`s, `/` drops what is left,
towards zero (`-7 / 2` is −3); with a [`Number`](std/number.md) on either side
it does not (`7.0 / 2` is 3.5). `%` is what is left, with the sign of the left
side. An amount of [`Money`](std/money.md) may be multiplied by a number.
Dividing by zero stops the run, and so does a result too large for an `Int`:
nothing wraps around. Rounded division is
[`div_round`](std/numbers.md#div_roundself-b-int---int). See
[Int](std/numbers.md#operators).

**`!` and `-`** in front apply to what follows them, after its methods:
`-cents.abs` is `-(cents.abs)`, and `!t.is_empty` is `!(t.is_empty)`. A
number written with its sign is one value: `-5.abs` is `(-5).abs`, which
is 5.

**`.`, `?.`, calls** bind tightest and read from the left:
`name.trim.lower.to_words`. `?.` gives `none` and stops the chain when the
value before it is `none`. See [Standard library](std/index.md#how-a-method-is-called).

## Symbols of the language's forms

These are not operators: they do not compute a value, they are part of how a
declaration or a step is written.

| Symbol | Where | Meaning | Example |
|---|---|---|---|
| `=` | `let`, a default, a field of a setting | gives a name a value | `let n = 3`, `main(name: Text = "Ana")` |
| `:` | inputs, fields, settings | a type, or a field's value | `name: Text`, `goal: "…"`, `Lead { size: 3 }` |
| `?` | after a type | the value may be `none` | `note: Text?` |
| `->` | a workflow, an `fn`, a step | what it gives, and the name it is given | `-> Text`, `ask owner -> ok: Approval`, `call fetch(url: u) -> page: Text` |
| `=>` | a lambda; an arm of `match` | from what is given to what is made | `x => x * 2`, `"bug" => 5` |
| `\|` | choice types; patterns | one or the other | `type Kind = "bug" \| "billing"`, `"bug" \| "question" => 5` |
| `...` | a record | every field of another value, then more | `Lead { ...lead, size: 50 }` |
| `+=` | `post`, `note` | adds to a team metric or a note | `post refunds += 1` |
| `-=` | `post`, `note` | takes from it, where it is a number or an amount | `note shop.mugs -= 1` |
| `::` | a module's name; a model's name | a path: a declaration of another module, or a model of the engine's catalogue | `billing::invoice`, `hub::text::qwen_0_5b` |
| `<` `>` | types | the types a type is given | `List<Text>`, `Page<Lead>` |
| `{` `}` | blocks; records; inside a text | a block of steps; a record; a value written into a text | `"Hello, {name}"` |
| `[` `]` | lists | a list, or a setting that holds several | `[1, 2]`, `tools: [calc]` |
| `(` `)` | calls, inputs, tuples, grouping | | `range(1, 3)`, `("Nord", 40)`, `(a + b) * c` |
| `,` | lists, records, inputs | between items; optional where items are on their own lines | `[1, 2]` |
| `_` | patterns | anything, named nothing | `_ => "other"` |
| `//` | anywhere | a comment, to the end of the line | `// in cents` |
| `///` | before or after a field of a `type`, a shape of an `enum` or what a shape carries | the field's description, told to the model that fills it in | `/// in cents` |
| `\` | inside a text | an escape: `\n`, `\t`, `\r`, `\"`, `\\`, `\{`, `\}` | `"line\nnext"` |

Durations such as `30s`, `10m`, `48h` and `3d` are written as one word, a
number and a unit; see [Time and durations](std/time.md#durations).

## See also

- [Keywords](appendix-02-keywords.md), the reserved words.
- [Reference: Operators](appendix-01-reference.md#operators).
- [Control flow](ch03-05-control-flow.md) for `if` and `match`.

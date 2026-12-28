# Values and `let`

Most of a Leash program is about values: the message a task reads, the
words a model chose, the number of words in an answer, the price of an
order. This section shows how a value gets a name with `let`, why a name
can never be given a second value, how each kind of value is written, how
values are put into texts, and which operators combine them.

The running example is the smallest piece of a shop: an order of a few mugs,
and what it costs.

## Naming a value with `let`

*Listing 3-1: the cost of an order, worked out step by step (shop/main.leash)*

```leash
main {
  let quantity = 3
  let unit_cents = 1250
  let total_cents = quantity * unit_cents
  say "{quantity} mugs at {unit_cents} cents: {total_cents} cents"
  return "ok"
}
```

```bash
leash run shop --quiet yes
```

```text
3 mugs at 1250 cents: 3750 cents
ok
```

(With `--quiet yes`, `leash run` prints what the program says, then its
result: here `ok`.)

The form of `let` is:

```leash,fragment
let <name> = <value>
let <name>: <type> = <value>
```

- `let` starts the step.
- `<name>` is the name the value goes by in the steps after this one. A
  name is made of letters, digits and `_`, and starts with a letter or `_`.
  Any alphabet works (`rédacteur` is a name). By convention, names of values
  are in lower case with `_` between words, as in Rust: `unit_cents`, not
  `unitCents`. Do not use the language's own words (`task`, `if`, `match`
  and the others listed in [Appendix B](appendix-02-keywords.md)) as names.
- `: <type>`, if you write it, says what type the value must have. It is
  explained [below](#saying-the-type).
- `<value>` is any expression: a literal like `3`, another name, an
  arithmetic expression, a call to a function or a method.

A name can only be read *after* the `let` that makes it. The order of the
text is the order of the run, and the compiler refuses a name read before
anything produces it, as you saw in [Hello, world!](ch01-02-hello-world.md#checking-a-program).
A name made inside a block (a branch of an `if`, the body of a loop) stays
inside that block; [Control flow](ch03-05-control-flow.md) shows how a
value is handed out of one.

## A name is given once

Suppose shipping costs 500 cents, and you add it to the total the way you
would in most languages:

*Listing 3-2: adding to a total by assigning it again (shop/main.leash)*

```leash,fails
main {
  let quantity = 3
  let unit_cents = 1250
  let total_cents = quantity * unit_cents
  total_cents = total_cents + 500
  say "{total_cents} cents"
  return "ok"
}
```

```text
main.leash:5:3: `total_cents = ...` is no step: a name is made by `let total_cents = ...`, once, and is never given another value
       5 |   total_cents = total_cents + 500
         |   ^^^^^^^^^^^
not checked until these are fixed: the rules of the language, the types, where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

Leash has no assignment, and the compiler says what a name is made by
instead. A workflow is a list of steps, and a line that gives a name another
value is not one of them. Nor can you make the name again with a
second `let`, as Rust's shadowing would allow:

*Listing 3-3: giving the same name twice (shop/main.leash)*

```leash,fails
main {
  let quantity = 3
  let unit_cents = 1250
  let total_cents = quantity * unit_cents
  let total_cents = total_cents + 500
  say "{total_cents} cents"
  return "ok"
}
```

```text
main.leash:5:7: `total_cents` is already defined in this workflow
       5 |   let total_cents = total_cents + 500
         |       ^^^^^^^^^^^
not checked until these are fixed: where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

This is a deliberate choice, and it is worth knowing why. A run of a Leash
program may stop halfway (a person has not answered yet, the machine
restarted) and be played again later from its journal. The engine then walks
the plan from the top, works out every value again, and skips the steps the
journal already holds. For that to be safe, a name must mean one value for
the whole of a workflow: when you read `total_cents` anywhere, in a goal, in
a check, in the journal, it is the same number. A program with no
assignment is also easier to read: to know what a name holds, find its one
`let`.

The fix is to give the new value a new name, one that says what it is:

*Listing 3-4: each value with a name of its own, and the order as inputs (shop/main.leash)*

```leash
main(customer: Text = "Ana", quantity: Int = 3) {
  let unit_cents = 1250
  let total_cents = quantity * unit_cents
  let shipping_cents = 500
  let to_pay = total_cents + shipping_cents
  say "{customer}: {quantity} mugs, {to_pay.to_money} to pay"
  return to_pay.to_money
}
```

The quantity and the customer are now **inputs** of `main`, with defaults,
so they can be given on the command line. `to_pay.to_money` is a method of
`Int` that writes a number of cents as an amount with two decimals; the
[standard library page for numbers](std/numbers.md) lists the others.

```bash
leash run shop quantity=5 customer=Louis --quiet yes
```

```text
Louis: 5 mugs, 67.50 to pay
67.50
```

A name made inside a loop is the one exception that is not an exception:
each item of a `for` and each round of a `repeat` makes its names afresh,
because each item is a new piece of the run. You will see it in
[Control flow](ch03-05-control-flow.md).

### No values at the top of a file

There are no global variables in Leash. The top level of a file holds
declarations (`agent`, `type`, `fn`, `workflow` and the rest), and steps live
inside workflows. At the top of a file, `let` has one use only, which is to
name a model, and the compiler says so:

*Listing 3-5: a value named at the top of a file (shop/main.leash)*

```leash,fails
let shipping_cents = 500

main {
  say "{shipping_cents}"
  return "ok"
}
```

```text
main.leash:1:1: a value every workflow reads is an `fn` that takes nothing: `fn shipping_cents() -> Int = ...`, read as `shipping_cents()`; at the top of a file, `let` names a model (`let shipping_cents = await hub::text::qwen_0_5b`)
       1 | let shipping_cents = 500
         | ^^^
not checked until these are fixed: the rules of the language, the types, where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

A fixed value that several workflows share is a function with no inputs,
`fn shipping_cents() -> Int = 500`, called as `shipping_cents()`. Functions
are the subject of [Functions](ch03-03-functions.md).

## Saying the type

Every value has a type, and the compiler works it out from the value:
`3` is an `Int`, `"Ana"` is a `Text`. You can also say the type yourself,
after a colon. The compiler then holds the value to it:

*Listing 3-6: a value that is not of the type its `let` says (shop/main.leash)*

```leash,fails
main {
  let quantity: Int = "three"
  say "{quantity}"
  return "ok"
}
```

```text
main.leash:2:7: `quantity` is said to be an Int, and is given a Text
       2 |   let quantity: Int = "three"
         |       ^^^^^^^^
1 error(s): nothing was run
```

Most of the time you leave the type out. You write it in two cases. The
first is to say what an empty or missing value is: `let tags: List<Text> =
[]`, `let note: Text? = none`. The second matters more in Leash: a `let` with
a type can turn a text into a **choice type**, such as `type Kind = "refund"
| "question"`. `let kind: Kind = word` is accepted by the compiler, and when
the run gets there, the engine checks that `word` is one of the choices, and
fails the run there if it is not. [Types](ch03-02-types.md) explains choice
types and every other type.

A `let` can also take a pair of values apart, which [Types](ch03-02-types.md#tuples)
explains with tuples:

```leash,fragment
let (<name>, <name>) = <tuple>
```

## Writing values

Here is a value of each kind Leash has, written out as a literal:

*Listing 3-7: one literal of each kind (lit/main.leash)*

```leash
main {
  let count = 42
  let below = -7
  let name = "Ana"
  let sure = true
  let tags = ["new", "urgent"]
  let order = { id: "A-17", lines: 2 }
  let pair = ("Ana", 3)
  let note: Text? = none
  say "{count} {below} {name} {sure} {tags} {order} {pair} {note}"
  return name
}
```

```text
42 -7 Ana true ["new","urgent"] {"id":"A-17","lines":2} ["Ana",3] none
Ana
```

- **Whole numbers**: `42`, `-7`. They are of type `Int`, 64 bits.
- **Numbers that are not whole**: `0.87`, `-2.5`, `6.02e23`. They are of type `Number`
  (see [Types](ch03-02-types.md#numbers)).
- **Texts**: between double quotes, `"Ana"`. A text of several lines is
  written between three double quotes, [below](#texts-of-several-lines).
- **Booleans**: `true` and `false`.
- **Lists**: between square brackets, `["new", "urgent"]`. The commas are
  optional when the items stand on lines of their own.
- **Records**: between braces, `{ id: "A-17", lines: 2 }`: fields with
  names. With a type declared for it, a record is written with the type's
  name first, `Order { id: "A-17", lines: 2 }`.
- **Tuples**: between round brackets, `("Ana", 3)`: two values or more, side
  by side, with no names.
- **`none`**: no value, for a type that allows none (`Text?`).
- **Durations**, such as `30s`, `5m`, `2h` and `3d`, are written where a
  step takes one (`wait 3d`, a question's `timeout 48h`).

When a value that is not a text is written into a text, as the `say` above
does, lists, records and tuples are written as JSON. Each of these kinds is
explained in [Types](ch03-02-types.md).

## Values inside texts

You have already used the most common thing in Leash code: braces inside a
text, which write a value into it. They are how a task's goal gets the
message it is about, and how a `say` reports what happened. Inside the
braces goes any expression, not only a name:

*Listing 3-8: expressions inside a text (interp/main.leash)*

```leash
main(name: Text = "ana lopez", unread: Int = 3, note: Text? = none) {
  say "Hello, {name.upper}! You have {unread * 2} new messages."
  say "Your note: {note ?? "none given"}"
  say "Braces: \{ and \}; a quote: \"; a backslash: \\"
  say "JSON: {\"name\": \"{name}\", \"unread\": {unread}}"
  say "Two lines:\nthe second"
  return "ok"
}
```

```text
Hello, ANA LOPEZ! You have 6 new messages.
Your note: none given
Braces: { and }; a quote: "; a backslash: \
JSON: {"name": "ana lopez", "unread": 3}
Two lines:
the second
ok
```

The rules, line by line:

- `{name.upper}` calls a method, `{unread * 2}` computes. Anything that
  gives a value can go between the braces.
- An expression inside braces may hold a text of its own:
  `{note ?? "none given"}`. A value that may be none and is none is written
  `none`; `??` gives a value to write in its place.
- Eight escapes are recognised: `\{` and `\}` for literal braces, `\"` for a
  quote, `\\` for a backslash, `\n` for a new line, `\t` for a tab, `\r` for
  a carriage return, and `\u{E9}` for a character by its number (é). Any other backslash is refused (`\d`, for instance), so a typo does not slip
  into a goal unseen.
- A brace that cannot start a value is a plain brace, which makes JSON simple
  to write: a `{` followed by a quoted key, or a `{}`, is left as it is.

## Texts of several lines

Goals for models are often long. A text between three double quotes runs
over several lines, and is indented with the code around it:

*Listing 3-9: a text of several lines (multi/main.leash)*

```leash
main(name: Text = "Ana", items: List<Text> = ["a blue mug", "a teapot"]) {
  let letter = """
    Dear {name},

    Your order holds:
      {items.join("\n  ")}

    Thank you for "shopping" with us.
    """
  say letter
  return "ok"
}
```

```text
Dear Ana,

Your order holds:
  a blue mug
  a teapot

Thank you for "shopping" with us.
ok
```

The line where the opening quotes stand and the line of the closing quotes
are not part of the text, and neither is the margin that all its lines
share: here, the four spaces before `Dear`. Indentation beyond the margin is
kept, as the two spaces before `a blue mug` show. A single `"` inside is
part of the text, and braces write values as in any text. A new line in it is
`\n` on every system, whatever ends the lines of the file it stands in.

## Operators

Values are combined with operators, which mostly do what they do in other
languages:

*Listing 3-10: the operators (ops/main.leash)*

```leash
main(a: Int = 7, b: Int = 2, note: Text? = none) {
  let sum = a + b
  let whole = a / b
  let rest = a % b
  let negative = -a / b
  let both = a > b && !(b == 0)
  let either = a < 0 || b < 0
  let words = ["one"] + ["two", "three"]
  let joined = "tea" + "pot"
  let size = note?.len ?? 0
  say "{sum} {whole} {rest} {negative} {both} {either} {words.len} {joined} {size}"
  return "ok"
}
```

```text
9 3 1 -3 true false 3 teapot 0
ok
```

| Operators, from loosest to tightest | Meaning |
|---|---|
| `a \|\| b` | or |
| `a && b` | and |
| `==  !=  <  <=  >  >=` | comparison |
| `a ?? b` | `a`, or `b` when `a` is none |
| `+  -` | add and subtract; `+` also joins two texts or two lists |
| `*  /  %` | multiply, whole division, remainder |
| `!x`  `-x` | not, minus |
| `x.f`  `x?.f`  `x.m(...)`  `x.0` | a field, a field if there, a method, a part of a tuple |

A few of them need a word more:

- **`/` is whole division.** `7 / 2` is `3`, and the remainder is `7 % 2`.
  Division rounds toward zero, so `-7 / 2` is `-3`. The built-in
  `div_round(a, b)` rounds to the nearest instead.
- **`!`, `&&` and `||` take `Bool` values only.** Leash has no "truthy"
  values: `if count` is refused; write `if count > 0`. The words `and`, `or`
  and `not` are not operators.
- **`==` and `!=` work on any two values of the same type**, records and
  lists included. Values of different types are never equal, and the
  compiler refuses to compare them (Listing 3-11, below).
- **One comparison per expression.** `a < b < c` is refused; write
  `a < b && b < c`.
- **`??` and `?.`** are for values that may be none, explained in
  [Types](ch03-02-types.md#optional-values).

*Listing 3-11: a number compared with a text (cmp/main.leash)*

```leash,fails
main(count: Int = 1, answer: Text = "1") {
  let same = count == answer
  say "{same}"
  return "ok"
}
```

```text
main.leash:2:20: `==` compares an Int with a Text: they are never equal
       2 |   let same = count == answer
         |                    ^^
1 error(s): nothing was run
```

To compare them, turn one into the other's type: `answer.int == count`, or
`"{count}" == answer`.


Brackets group as usual: `(a + b) * c`. The full table, with every case, is
[Appendix C](appendix-03-operators.md).

### When a value cannot be worked out

Some expressions pass the compiler and still have no value when the run gets
to them: a division by zero, a number too large for 64 bits, the fifth item
of a list of three. Leash does not make up a value for them. The run fails
at that step, and says why:

```bash
leash run ops2 b=0 --view lines
```

for this program:

*Listing 3-12: a division that may be by zero (ops2/main.leash)*

```leash
main(a: Int = 7, b: Int = 2) {
  say "{a} / {b} is {a / b}"
  return "ok"
}
```

```text
#1    1             main             run.started         main  plan 54017a13e8ff…
#2    1             main             workflow.started    
#3    1             main             workflow.failed     this `say` holds a value that cannot be worked out: 7 / 0: nothing can be divided by zero
#4    1             main             run.failed          this `say` holds a value that cannot be worked out: 7 / 0: nothing can be divided by zero
-- failed: this `say` holds a value that cannot be worked out: 7 / 0: nothing can be divided by zero
   at main.leash:2, in main/say
```

`leash run` exits with status 1. A number that grows past the largest `Int`
fails the same way ("is too large a number"), rather than wrapping round to
a negative one. When a value may legitimately be missing, such as the first
item of a list that may be empty, the method gives an optional value instead
of failing, and the program says what stands in for it; see
[Optional values](ch03-02-types.md#optional-values).

## Summary

`let` gives a value a name for the steps after it, once: there is no
assignment, so every name means one value for the whole workflow, and a run
played again computes the same values. A `let` may say the type it expects.
Values are written as literals, put into texts with braces, and combined with
operators that refuse to mix types. Next, [Types](ch03-02-types.md) looks at
each kind of value in turn.

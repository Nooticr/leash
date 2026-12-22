# Functions

A `let` names a value. A **function** names a computation, so that it can be
written once and used wherever it is needed: in several workflows, in the
goal of a task, in the checks that decide whether a model's answer is
accepted. In Leash a function is declared with `fn`, and it is **pure**: it
reads its inputs and nothing else, and gives a value. It never calls a
model, a tool or a person. That restriction is what lets a function be used
anywhere, including inside an `ensure`, and it is what keeps a run that is
played again from its journal exactly the same.

The running example works out what an order of mugs costs, with shipping.

## Declaring and calling a function

*Listing 3-27: two functions, and calls to them (shop/main.leash)*

```leash
fn shipping_cents(total_cents: Int) -> Int = if total_cents >= 5000 { 0 } else { 500 }

fn to_pay(quantity: Int, unit_cents: Int = 1250) -> Int {
  let total = quantity * unit_cents
  total + shipping_cents(total)
}

main(quantity: Int = 3) {
  say "{quantity} mugs: {to_pay(quantity).to_money}"
  say "5 mugs: {to_pay(5).to_money}"
  say "3 teapots: {to_pay(3, unit_cents: 2400).to_money}"
  say "by name: {to_pay(unit_cents: 800, quantity: 2).to_money}"
  return to_pay(quantity).to_money
}
```

```bash
leash run shop --quiet yes
```

```text
3 mugs: 42.50
5 mugs: 62.50
3 teapots: 72.00
by name: 21.00
42.50
```

Shipping costs 5.00 below 50.00 and nothing above, so three mugs (37.50)
pay it and five (62.50) do not.

A function has two forms. The long one has a body between braces:

```leash,fragment
fn <name>(<input>: <type> [= <default>], ...) -> <type> {
  let <name> = <value>
  ...
  <value>
}
```

and the short one is a single expression after `=`:

```leash,fragment
fn <name>(<input>: <type> [= <default>], ...) -> <type> = <value>
```

Their parts:

- `fn` declares a function. Functions are declared at the top of a file,
  never inside a workflow, and in any order: `to_pay` calls
  `shipping_cents`, and could as well be written above it.
- `<name>` starts with a small letter, as names of values do. A capital
  letter begins a type or the shape of an enum, and the compiler refuses an
  `fn` named with one.
- The inputs, between brackets, each with a type, and optionally a default
  after `=`. A function may have no inputs at all: `fn shipping_flat() ->
  Int = 500` is how a program shares a fixed value, since there are no
  global variables ([Values and `let`](ch03-01-values.md#no-values-at-the-top-of-a-file)).
- `-> <type>` is the type of the value it gives. Unlike a `let`, a function
  always says its types, at both ends: they are what other code relies on.
- The body. In the long form it holds `let`s, each read by the lines after
  it, and ends with the value, on its own line, with no keyword before it.
  `total + shipping_cents(total)` is the value `to_pay` gives.

There is no `return` in a function. A function works out one value, and the
last line is it; `return` is a step, and ends a workflow. The compiler says
so if you write one:

*Listing 3-28: `return` inside a function (shop/main.leash)*

```leash,fails
fn with_vat(cents: Int) -> Int {
  return cents + cents / 5
}

main { return "{with_vat(100)}" }
```

```text
main.leash:2:3: `return` is a step, and an `fn` works a value out without one: steps go in a workflow (`name = if ... { ... yield ... }`, `match ... { ... => { ... } }`)
       2 |   return cents + cents / 5
         |   ^^^^^^
not checked until these are fixed: the rules of the language, the types, where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

To give one value or another, a function uses an `if` or a `match` as its
value, as `shipping_cents` does. Both are explained in
[Control flow](ch03-05-control-flow.md).

### Giving inputs

A call gives inputs in order, `to_pay(5)`, by name, `to_pay(unit_cents: 800,
quantity: 2)`, or the first ones in order and the rest by name,
`to_pay(3, unit_cents: 2400)`. An input with a default may be left out.
Names make a call with several numbers readable: `to_pay(3, 2400)` says less
than `to_pay(3, unit_cents: 2400)`.

The compiler checks each call against the function: the inputs it is given,
their types, and the inputs it is missing.

*Listing 3-29: a call with an input of the wrong type (shop/main.leash)*

```leash,fails
fn to_pay(quantity: Int, unit_cents: Int = 1250) -> Int = quantity * unit_cents

main { return "{to_pay("three")}" }
```

```text
main.leash:3:17: `quantity`, given to `to_pay`, is a Text, where an Int is expected
       3 | main { return "{to_pay("three")}" }
         |                 ^^^^^^
1 error(s): nothing was run
```

### The type of the result

The value a function gives must be of the type it declares. The compiler
checks it where the function is declared, not only where it is called:

*Listing 3-30: a function that gives another type than it says (shop/main.leash)*

```leash,fails
fn label(cents: Int) -> Text = cents * 2

main { return label(100) }
```

```text
main.leash:1:4: what fn `label` gives is an Int, where a Text is expected
       1 | fn label(cents: Int) -> Text = cents * 2
         |    ^^^^^
1 error(s): nothing was run
```

Here the fix is to write the number into a text: `= "{cents * 2}"`, or
`= (cents * 2).to_money`.

## Functions are pure

A function reads its inputs, and nothing else. It cannot read a name of the
workflow that calls it:

*Listing 3-31: a function that reads a name of a workflow (greet/main.leash)*

```leash,fails
fn greeting(name: Text) -> Text = "Hello, {name}, from {company}"

main(company: Text = "Atelier Nord") {
  return greeting("Ana")
}
```

```text
main.leash:1:57: `company` is read before anything produces it
       1 | fn greeting(name: Text) -> Text = "Hello, {name}, from {company}"
         |                                                         ^^^^^^^
not checked until these are fixed: where each agent's failure goes, where text from outside goes
1 error(s): nothing was run
```

Inside the function, `company` is not a name at all: the function's world
is its inputs. The fix is to make it one, `fn greeting(name: Text, company:
Text)`, and pass it.

Nor can a function ask a model, call a tool or put a question to a person.
Those are steps (`task`, `call`, `ask`), and steps live in workflows. The
same goes for the names the engine gives a run, such as `today`: the day a
run began is a fact about the run, not about the inputs, so a function that
needs it takes it as an input.

This is what purity buys:

- **The same inputs always give the same value.** So nothing a function
  does is written to the journal, and a run played again from its journal
  gets the same values without asking anyone anything.
- **A function can be called anywhere a value goes**: in a `let`, in a
  `say`, in another function, in the goal of a task, and in the checks of a
  task, where calling a model would make no sense.
- **A function can be tested by reading it.** It has no hidden inputs.

Anything heavier than a pure computation (reading a database, calling a
service) is a tool, which a workflow calls with `call`, or which a model is
offered in a task; tools are [Chapter 8](ch08-00-tools.md).

## Functions in a task's checks

Here is where a function earns its keep in Leash. A task's `ensure` lines are
expressions, so they can call functions. The amount a reply must quote is
worked out once, by `to_pay`, and the same function writes it into the goal
and checks it in the answer:

*Listing 3-32: a function used in a task's goal and in its check (reply/main.leash)*

```leash
agent clerk { provider: local  model: hub::text::qwen_0_5b }

fn shipping_cents(total_cents: Int) -> Int = if total_cents >= 5000 { 0 } else { 500 }

fn to_pay(quantity: Int, unit_cents: Int = 1250) -> Int {
  let total = quantity * unit_cents
  total + shipping_cents(total)
}

main(customer: Text = "Ana", quantity: Int = 3) {
  agent: clerk
  let reply = task "Tell {customer} what their {quantity} mugs cost, shipping included: {to_pay(quantity).to_money}" {
    ensure reply.contains(to_pay(quantity).to_money)   else "the amount, as written"
    ensure reply.words <= 40                           else "at most forty words"
  }
  return reply
}

test "the reply gives the amount with shipping" {
  run main(customer: "Ana", quantity: 3)
  task reply
    returns "Hello Ana, your three mugs cost 37.50."
    then returns "Hello Ana, your three mugs cost 42.50 with shipping."
  expect done
  expect event ensure.failed in reply
}
```

```bash
leash test reply
```

```text
ok    the reply gives the amount with shipping  (14 events)
1 test(s), 0 failed
```

The first scripted reply forgets the shipping, quotes 37.50, and is refused,
because `to_pay(3)` is 42.50; the second is accepted. A model that gets the
sum wrong is caught by the same code that made the sum. Tasks and their
checks are [Chapter 6](ch06-00-tasks.md); a check that is a yes or no
question with a name of its own, a `rule`, is
[`ensure`: what done means](ch06-02-ensure.md).

## Recursion

A function may call itself, and two functions may call each other:

*Listing 3-33: functions that call themselves (sums/main.leash)*

```leash
fn sum_to(n: Int) -> Int = if n == 0 { 0 } else { n + sum_to(n - 1) }

fn sum_from(n: Int, total: Int = 0) -> Int = if n == 0 { total } else { sum_from(n - 1, total + n) }

main(n: Int = 10) {
  say "1 + ... + {n} = {sum_from(n)}"
  say "the same, again: {sum_to(n)}"
  return "ok"
}
```

```text
1 + ... + 10 = 55
the same, again: 55
ok
```

Both add the numbers from 1 to `n`, but not in the same way, and the
difference shows with a large `n`:

```bash
leash run sums n=300000 --quiet yes
```

```text
1 + ... + 300000 = 45000150000
-- failed: this `say` holds a value that cannot be worked out: `sum_to` went 250000 calls deep without giving a value, the policy's `limit depth` (the default is 250000; `limit depth unlimited` lifts it): a call that comes last in an `fn` costs no depth, one that something is done with afterwards stays open until it gives its value
```

In `sum_to`, the call `sum_to(n - 1)` is not the last thing done: its value
is then added to `n`. So every call stays open until the ones below it give
their values, and 300 000 calls are open at once. The engine counts them,
and stops the run past 250 000 (the policy's `limit depth`, which a program
can raise in its `policy` block; see the
[Reference](appendix-01-reference.md#policy)). It stops the run
cleanly, with the function's name, rather than crashing the process: the
calls are kept on a stack the engine holds in memory, so the limit is the
same on every machine.

In `sum_from`, the call `sum_from(n - 1, total + n)` is the last thing the
function does, with the running total carried as an input. A call in that
place (a *tail call*) replaces the call it is in, and costs no depth at all:
`sum_from` runs as long as it must, in no room. When a function must recurse
deeply, write it so.

A function may walk a list the same way: do something with the first item,
and hand the rest to itself.

```leash
fn longest_run(xs: List<Int>, last: Int, now: Int, best: Int) -> Int =
  if xs.is_empty {
    max(now, best)
  } else {
    let x = xs.at(1)
    if x == last {
      longest_run(xs.skip(1), x, now + 1, best)
    } else {
      longest_run(xs.skip(1), x, 1, max(now, best))
    }
  }

main(days: List<Int>) -> Int {
  return longest_run(days, -1, 0, 0)
}

test "the longest run of equal numbers" {
  run main(days: [3, 5, 5, 5, 2, 2])
  expect result == 3
}
```

`xs.skip(1)` does not copy the rest of the list, and neither does handing it
on: a call costs the same whether ten items are left or ten thousand. The same
holds for a record, for a list made longer with `+`, and for a chain of an
`enum`. Most walks need no function at all, though: look first at the methods
of [List](std/list.md), such as `sum_by`, `filter` and `group_by`.

Recursion is one of the two ways Leash computes without a fixed bound; the
other is the `repeat until` loop of [Control flow](ch03-05-control-flow.md).

## Built-in functions, methods and generic functions

Leash comes with built-in functions you call as you call your own:
`range(1, 5)`, `min(a, b)`, `max(a, b)`, `div_round(a, b)`, `decimal(n, 2)`,
`add_days("2027-03-30", 15)`, `json(value)` and more. They are listed in
[Built-in functions](std/functions.md). A function of your own with the same
name as a built-in one comes first, except for `range`, `min` and `max`.

Two forms extend `fn`, and have their own chapter,
[Generics, traits and methods](ch07-04-traits.md):

- a **method** is an `fn` written inside an `impl` block for a type, and
  called with a dot: `line.total()` instead of `total(line)`;
- a **generic** function takes a type as well as values,
  `fn first<T>(xs: List<T>) -> T?`, and is written once for every type.

## Summary

An `fn` names a computation. It is declared at the top of a file, says the
types of its inputs and of its result, and gives the value of its last
line; there is no `return`. It reads only its inputs and calls no model,
tool or person, which is why it can be called anywhere, a task's checks
included, and why a run played again gets the same values. It may call
itself; a call in tail position costs no depth, and other calls are limited
by the policy's `limit depth`. Next, [Comments](ch03-04-comments.md).

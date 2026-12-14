## Turing complete, and its limits

Leash can compute anything a machine can. What a run may spend is bounded anyway, and each limit says so when it is reached.

### What makes it complete

A value that can grow without end (a list, a text, an `enum` that holds itself), a choice (`if`, `match`), and a step that may be repeated as often as the data says: an `fn` that calls itself, or a `repeat until` with no `up to`. `examples/universal` is a Brainfuck interpreter and a machine of counters written in the language, and the test suite plays them, an Ackermann function, and a recursion a hundred thousand calls deep.

_examples/universal_

```leash
enum Cells { End  Cell(value: Int, next: Cells) }
type Tape { left: Cells, here: Int, right: Cells }

fn peek(c: Cells) -> Int = match c { End => 0  Cell(v, _) => v }
fn rest(c: Cells) -> Cells = match c { End => End  Cell(_, n) => n }
```

```sh
leash run examples/universal brainfuck program="+++++++++[>++++++++<-]>."
```

Like any language run on a machine, it is Turing complete up to what the machine has: a whole number is 64 bits, and a result too large for it is an error, not a wrap. A workflow cannot run itself, directly or through another. What a recursive workflow would do, a `repeat until` or an `fn` does.

### The limits

A program that was meant to end and does not must not hold a server or a bill for ever. Limits count what the program does, not what the machine has, so the same program reaches the same limit at the same call on a laptop and on a server.

- `limit steps`: The expressions one evaluation works out (a `let`, a condition, a goal's text, an `ensure`). (default 200 000 000 · `limit steps N` or `unlimited`)
- `limit depth`: The calls of `fn`s open at once. A call in tail position is not counted. (default 250 000 · `limit depth N` or `unlimited`)
- `limit rounds`: The rounds of one `repeat until` with no `up to`. (default 1 000 if its steps call a model, a tool or a person; 1 000 000 if they only compute)
- `up to N`: The rounds of one `repeat up to N until`. (its own number)
- `limit turns`: Model turns per run. (none by default; 1 000 when a model loop has no `up to` and no `limit turns`)
- `limit money`: What a run spends. Every agent needs a `price` in that currency. (none by default · `limit money "2.00" USD`)
- `budget`: Credits and time of one workflow. (none by default)
- `a stop`: The owner telling the run to stop. (`leash cancel`)

_policy_

```leash
policy {
  limit steps 100000000
  limit depth 250000
  limit rounds 5000
  limit turns 300
  limit money "2.00" USD
}
```

A limit is not a failure of the language but of the program. A policy that says `limit steps unlimited` and `limit depth unlimited` allows everything a machine can do.

### Long loops and the journal

Every round of a `repeat until` is on the journal, about 150 bytes for a round that only computes. A loop of a million rounds is a journal of 150 megabytes. The journal is not compacted, on purpose: it is the proof that every step was played. To keep no record of each round, put the work in an `fn` and loop outside it, or `spawn` a run for each batch.

Pure code (`fn`, `rule`, any expression) writes nothing to the journal. A computation that goes on is stopped from outside like any step, and the run ends `cancelled`.

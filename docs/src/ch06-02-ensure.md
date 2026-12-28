# `ensure`: what done means

`ensure` says when a result is ready. Inside a task it is checked on every
result the agent hands in; among a workflow's steps it is checked on what the
tasks made. This section covers the conditions an `ensure` can state, the
words after `else`, the engine's own checks that come before yours, a check
that asks a tool, and what happens to a refusal: who is told, and in which
words.

## The forms

```leash,fragment
ensure <condition> [else "<plain words>"]
ensure check <tool>(<input>: <value>, ...)<.method or comparison> [else "<words>"]
ensure judge ... [else "<words>"]
```

- A plain **condition** is a computation the engine does: true or false, the
  same every time, free. It may read the result, the workflow's values, and
  the program's `fn`s and `rule`s; it calls no tool and no model. Most checks
  should be of this kind.
- **`check`** calls a tool and reads its answer. The call goes through the
  policy's gates and is written to the journal like any call. It is allowed
  only in an `ensure`.
- **`judge`** asks a model whether the result meets a criterion. It is the
  subject of the [next section](ch06-03-judges.md).
- `else "..."` is the check in plain words. The agent is told those words with
  the check, and they are the reason given when the check fails. After a `check`, `{answered}` in them is
  what the tool said ([What the tool of a check said](#what-the-tool-of-a-check-said-answered)).

## A task held by its checks

The running example is the returns desk of the pottery shop: a customer asks
how long they have to return something, and the answer must quote the shop's
returns page word for word.

*Listing 6-8: an answer held to computed checks and to a tool (desk/main.leash)*

```leash
use roles { owner }

agent writer { provider: local  model: hub::text::qwen_1_5b }

tools web {
  url: "https://tools.example/mcp"
  tool fetch_page(url: Text) -> Text   "Read one page of the shop's site."
}

type Answer { reply: Text, quote: Text }

rule short(t: Text, most: Int) = t.words <= most && !t.contains("!!")

main(question: Text = "How long do I have to return a teapot?") {
  agent: writer
  on fail { retry 2  notify owner "A customer question went unanswered"  abort }

  answer: Answer = task reply {
    goal:  "Answer this customer from our returns page, https://shop.example/returns: {question}"
    tools: [fetch_page]
    fix:   Answer { ...answer, reply: answer.reply.trim }
    ensure answer.reply.words >= 6                  else "a sentence or two, not a word"
    ensure short(answer.reply, 50)                  else "at most fifty words, and calm"
    ensure answer.quote.words >= 4                  else "quote a whole phrase of the page"
    ensure check fetch_page(url: "https://shop.example/returns").contains(answer.quote)
                                                    else "the quote is copied word for word from the page"
  }

  ensure !answer.reply.lower.contains("guarantee")   else "no guarantee is given to a customer"
  return answer.reply
}

test "a made-up quote is refused, the second answer passes" {
  run main()
  tool fetch_page returns "Items can be returned within 30 days of delivery, unused and in their box."
  task reply
    returns Answer { reply: "You have two months to send the teapot back.", quote: "two months for every return" }
    then returns Answer { reply: "You can send it back within 30 days of delivery, unused and in its box.", quote: "within 30 days of delivery" }
  expect done
  expect event ensure.failed in reply
  expect result.contains("30 days")
}
```

Take the parts one at a time.

**A record result.** The task hands in an `Answer` with two texts, and each
`ensure` reads a field. A field that does not exist is refused by the
compiler, with the fields the type has; at run time, a comparison with
something that is not there is an error, never a quiet "not equal".

**A `rule`.** `rule short(t: Text, most: Int) = ...` names a condition once,
at the top of the file, so that "short and calm" means the same everywhere it
is asked: in an `ensure`, an `if`, a gate, another rule. A rule is a pure
condition on what it is given: it reads nothing else, calls no tool and no
model. The agent is told what the rule means, not only its name.

**The `fix`.** Before any check, the engine replaces the result with what the
`fix` gives: here the same record with its reply trimmed. The agent is told
its result will be fixed.

**A `check`.** The last `ensure` fetches the returns page and holds the quote
to it. A quote the model made up cannot pass, whatever it says. The tool is
called through the policy, with a key so that a run played again does not
call it twice, and its answer is on the journal.

**A workflow `ensure`.** The `ensure` after the task is a step of `main`. It
reads what the task made; if it does not hold, `main` fails with its `else`
words. Unlike a task's checks, it has no attempts to retry: a workflow's
`ensure` is a last guard, not a conversation with a model.

## Order: what is checked, and when

When the agent hands a result in, the engine checks it in this order, and the
first refusal ends the attempt:

1. **The type.** A result of another shape, a word that is not one of a
   choice type's, a field missing from a record: refused.
2. **The engine's own refusals.** A text with nothing in it (unless the task
   says `empty: ok`, or the result is a `Text?`: it is `none` then); a text that is the task's goal said back, one of its
   checks said back, its system text, the name of the result itself (`note`), or a placeholder such as `<note>`.
   These are never results, in any program.
3. **The fixes**, in order.
4. **The `ensure` lines**, in the order written: those the engine computes,
   then `check`s, then judges, so that no tool or model is asked about a
   result a computation would refuse.

All checks pass: the task is `done`, and its result is bound.

## When a check fails

A refused attempt is not the end of the task. The engine writes the refusal
to the journal, and the task's **failure policy** decides what comes next:
its own `on fail`, else its agent's, else its workflow's. With none anywhere,
the engine's own holds: three attempts in all, then the run fails, with the
reason, and whoever started it is told.

Here is a task with no `on fail`, played against an agent that keeps
answering "Sorry.":

*Listing 6-9: a task left to the engine's own policy (desk/main.leash)*

```leash
agent desk { provider: local  model: hub::text::qwen_1_5b }

main(message: Text = "My teapot arrived cracked. Can I have my money back?") {
  let reply = task "A short, kind reply to: {message}" {
    ensure reply.words >= 8    else "two sentences, not a word"
    ensure reply.words <= 60   else "at most sixty words"
  }
  return reply
}
```

With the agent switched to `provider: http` and a script that plays it:

```text
#1    1             main             run.started         main  plan da4511ece039…
#2    1             main             workflow.started    
#3    1.1           reply            task.started        attempt 1  agent desk
#4    1.1           reply            turn.asked          turn 0 of desk
#5    1.1           reply            agent.turn          turn 0 -> submit
#6    1.1           reply            ensure.failed       reply.words >= 8
#7    1.1           reply            ensure.passed       reply.words <= 60
#8    1.1           reply            task.attempt_failed output: ensure failed: reply.words >= 8 (reply.words is 1): two sentences, not a word
#9    1.1           reply            task.started        attempt 2  agent desk
#10   1.1           reply            turn.asked          turn 0 of desk
#11   1.1           reply            agent.turn          turn 0 -> submit
#12   1.1           reply            ensure.failed       reply.words >= 8
#13   1.1           reply            ensure.passed       reply.words <= 60
#14   1.1           reply            task.attempt_failed output: ensure failed: reply.words >= 8 (reply.words is 1): two sentences, not a word
#15   1.1           reply            task.started        attempt 3  agent desk
#16   1.1           reply            turn.asked          turn 0 of desk
#17   1.1           reply            agent.turn          turn 0 -> submit
#18   1.1           reply            ensure.failed       reply.words >= 8
#19   1.1           reply            ensure.passed       reply.words <= 60
#20   1.1           reply            task.attempt_failed output: ensure failed: reply.words >= 8 (reply.words is 1): two sentences, not a word
#21   1.1           reply            task.failed         output: ensure failed: reply.words >= 8 (reply.words is 1): two sentences, not a word
#22   1             main             workflow.failed     main/reply: ensure failed: reply.words >= 8 (reply.words is 1): two sentences, not a word
#23   1             main             run.failed          main/reply: ensure failed: reply.words >= 8 (reply.words is 1): two sentences, not a word
-- failed: main/reply: ensure failed: reply.words >= 8 (reply.words is 1): two sentences, not a word
   at main.leash:4, in main/reply
```

Look at the reason: `reply.words >= 8 (reply.words is 1): two sentences, not
a word`. It has three parts: the check as written, what the engine measured,
and the `else` words. That is what a person reads when a run fails, and what
the next attempt is told. Retries, escalation to another agent, and asking a
person instead are the subject of [`on fail`](ch10-01-on-fail.md).

## What the next attempt is told

Every attempt after the first is sent what was refused before, and why. In
Listing 6-8, the test's first answer invents a quote. `leash explain` shows,
word for word, what the agent is sent on each attempt as the test plays it:

```bash
leash explain desk
```

```text
test "a made-up quote is refused, the second answer passes"

main/reply  (agent writer, attempt 1)
  sent
    | Answer this customer from our returns page, https://shop.example/returns: How long do I have to return a teapot?
    | 
    | What you can read:
    | {
    |   "question": "How long do I have to return a teapot?"
    | }
    | 
    | When `answer` is ready, call `submit` with it. Nothing else counts as finishing.
    | 
    | `answer` is accepted only if every one of these holds:
    | (Before these are looked at, `answer` is replaced by `Answer { ...answer, reply: answer.reply.trim }`.)
    | - answer.reply.words >= 6: a sentence or two, not a word
    | - short(answer.reply, 50): at most fifty words, and calm
    | - answer.quote.words >= 4: quote a whole phrase of the page
    | - check fetch_page(url: "https://shop.example/returns").contains(answer.quote): the quote is copied word for word from the page
    |   where short(t, most) means: t.words <= most && !t.contains("!!")
  to hand in (the shape the model is held to)
    | {"answer":{"type":"object","properties":{"reply":{"type":"string"},"quote":{"type":"string"}},"required":["reply","quote"]}}
  tools it may call: fetch_page
  the test has the agent answer
    | submit({"answer":{"reply":"You have two months to send the teapot back.","quote":"two months for every return"}})

main/reply  (agent writer, attempt 2)
  sent again, with this added
    | Your earlier attempts at this task were rejected:
    | - attempt 1: ensure failed: check fetch_page(url: "https://shop.example/returns").contains(answer.quote): the quote is copied word for word from the page
    | The result must get past all of these at once.
  the test has the agent answer
    | submit({"answer":{"reply":"You can send it back within 30 days of delivery, unused and in its box.","quote":"within 30 days of delivery"}})
```

(The output begins with the defaults the program leaves to the engine; that
part is cut here.) Three things to notice:

- **The checks are part of the request.** The agent is told, before it
  writes, every condition its result must meet, each with its `else` words,
  the fix, and what `short` means. A model cannot meet a condition it was
  never shown.
- **The refusal is part of the next request.** Attempt 2 is a new
  conversation: the same task, with every earlier refusal added, so the model knows what to
  change. It is told all of them, not only the last. What its tools answered is not in it, and it calls again
  the ones it needs. `retry 2 in place` in the `on fail` keeps the conversation instead, as
  [Retry in the same conversation](ch10-01-on-fail.md#retry-in-the-same-conversation-in-place) shows.
- **What was done stands.** A reply that was sent, a file that was written: attempt 2 is told what attempt 1 did outside
  the program, call by call, and not to do it again. A model that called its tools
  and ended without a word is asked for the words in the same conversation, before any of this.
- **The `else` words carry the meaning.** Small models follow
  `"the quote is copied word for word from the page"` far better than
  `check fetch_page(...)`. Write `else` for every check a model has to meet.

A judge's reason, a house rule's refusal and a person's "no" are added to
the next attempt the same way.

## What the tool of a check said: `answered`

An agent that writes code is held to its tests, and the tests are a command:

```leash,fragment
ensure check run_shell(script: patch).contains("0 failed") else "the tests pass"
```

When this fails, the agent is told "the tests pass", and not which one did not. What the command printed is on
the journal, and is not passed on by itself: a tool may answer what is not the agent's to read. To pass it on, say
`{answered}` in the `else` words.

*Listing 6-25: a script held to what it prints (main.leash)*

```leash
use roles { owner }
use tools { run_shell }

agent coder {
  provider: anthropic
  model:    "claude-haiku-5-5"
  on fail { retry 3  notify owner "The script does not work yet"  abort }
}

workflow adder(numbers: List<Int>) -> Text {
  agent: coder
  task write -> script: Text {
    goal: "A bash script that prints the sum of these numbers, and nothing else: {numbers}"
    ensure check run_shell(script: script).trim == "{numbers.sum}"
           else "it prints the sum. It printed: {answered}"
  }
  return script
}

test "the second script is written from what the first one printed" {
  run adder(numbers: [1250, 750]) as owner
  task write returns "echo 1250 + 750" then returns "echo $((1250 + 750))"
  tool run_shell when script == "echo 1250 + 750" returns "1250 + 750"
  tool run_shell returns "2000"
  expect result == "echo $((1250 + 750))"
  expect told write "It printed: 1250 + 750"
}
```

What the second attempt is sent, from `leash explain`:

```text
adder/write  (agent coder, attempt 2)
  sent again, with this added
    | Your earlier attempts at this task were rejected:
    | - attempt 1: ensure failed: check run_shell(script: script).trim == "{numbers.sum}" ("{numbers.sum}" is "2000"): it prints the sum. It printed: 1250 + 750
    | The result must get past all of these at once.
  the test has the agent answer
    | submit({"script":"echo $((1250 + 750))"})
```

- `answered` has the type the tool's contract gives its answer: of a tool `lint(text: Text) -> Verdict`, `{answered.why}` is the
  field. Where the tool failed (a script that ended with an error), it is the reason, with what was printed.
- An answer of several lines is quoted line by line, behind a `|`, so that none of them reads as one of your own. Of one longer than 12,000
  characters the middle is left out: the end is where a test run says how many failed.
- It stands for one tool. An `ensure` that asks two cannot say it: write an `ensure` for each.
- The agent reads it as if it had called the tool itself. If the tool is [`untrusted`](ch08-02-untrusted.md), an agent that can act is refused by the
  compiler, as it is with that tool in its `tools`.
- In a workflow's own `ensure`, which no agent reads, it goes into the reason the run failed.

A tool that was not there has answered nothing, and the result may be right. The agent and the reason of the failure are told so, with no word of
the service's own: `ensure failed: check price(sku: sku) == cents (not known: the tool it asks did not answer, HTTP 503): it is the price of the shop`.

## `should`: better so, and not refused for it

Some conditions are about tidiness: a note for the next step had better stay
under 400 words, but a good one of 433 is no reason to lose the run. Write
those with `should`:

```leash,fragment
task week -> note: Text {
  goal: "Sum up this week for the team: {report}"
  ensure note.words >= 10    else "a paragraph at least"
  should note.words <= 400   else "at most 400 words"
}
```

The agent is told both from the start, with a length to aim at below the bound
(`write about 320 words`). When the note passes every `ensure` and not the
`should`, the agent is asked once more in the same conversation, its text in
front of it: what does not hold, what was measured, mend it. That is one turn,
not an attempt: no tool is called again and `on fail` does not play. Then the
better of the two is taken, and the journal says what it falls short of
(`should.unmet`). A length passed by a tenth or less (433 words for 400) is
taken as it is, and on the record: writing the whole note again costs more than
the 33 words. Keep `ensure` for what cannot be used otherwise: the length a
service refuses, a figure that is a safety rule.

A text an `ensure` refuses as too long is treated with the same care: the next
attempt is shown it and told to shorten it, not to write another.

## A result in the wrong form

A field left out says nothing of the work. When a result does not have its
type, the agent is told what is wrong and asked to put that right, once an
attempt, in the same conversation: no attempt is spent. A record that comes as
a text, its JSON or the parts of a tool call written out, is read as the
record when it then has exactly the type; the journal says so
(`output.fixed`), and your checks run on it as on any other.

## What a run says it did not check

A check is exact about what it reads and silent about the rest:
`note.contains(name)` is passed by the name alone. To make that visible,
`leash test` takes the right result each test hands in, makes wrong ones from
it (the input given back, "I'm sorry, I can't help with that.", the first word
alone, a text that does not stop), and plays each against the task's type, its
fixes, the engine's refusals and every computed `ensure`, with no model. What
gets through is said. For Listing 6-8:

```bash
leash test desk
```

```text
ok    a made-up quote is refused, the second answer passes  (25 events)
1 test(s), 0 failed

held by a `judge` or a `check` alone (a model or a tool is asked, and is not played here; nothing computed stands in the way):
  main/reply
      nothing computed reads what `answer.quote` says
      `answer.reply` is held by it against its input `question` given back (How long do I have to return a teapot?); an answer beside the point (I'm sorry, I can't help with that.)
```

The quote is read only by the `check`, and the reply's checks would take the
question said back. Closing a gap is usually one line:

| So that the text | Write |
|---|---|
| is a sentence, not a word or a name | `ensure note.words >= 8` |
| stops | `ensure note.words <= 40`, or `fix: note.first_words(40)` |
| is not what the task read, given back | `ensure reply.lower != question.lower` |
| names what it must name | `ensure note.contains(name)`, with a floor on its length |
| is taken from a source | `ensure check fetch_page(url: source).contains(quote)` |
| means what it must mean | `ensure judge "the reply answers this question: {question}"` |

A real run does the same for each result it accepts, and says at its end
which texts no check read. Here is the end of a run of a workflow whose one
task is `let reply = task "A short, kind reply to: {message}"`, with no
`ensure`:

```text
-- taken as handed in: no check of its task read what these say, and a wrong answer there
   would have ended this run the same way
     main/reply  `reply`
   to hold one: an `ensure` in its task (`leash test` says which wrong results get through);
   to say a text is free: `unchecked: ok` beside its `ensure`; `--unchecked fail` makes this a failure
```

`leash run --unchecked fail` turns that into exit code `4`, for a pipeline
that reads exit codes and not lines. `done` never hides that nothing looked.

## What an expression can say

An `ensure` is an expression of the language: comparisons (`==`, `!=`, `<`,
`<=`, `>`, `>=`), `&&`, `||` and `!`, whole-number arithmetic, `.exists` on
anything, and the methods of each type: `.words`, `.len`, `.contains(x)`,
`.contains_any(list)`, `.starts_with(x)`, `.lower`, `.language` on text;
`.len`, `.all(x => ...)`, `.any(x => ...)`, `.sum` on lists; and many more.
They are listed in the [Standard library](std/index.md), with the
[Operators](appendix-03-operators.md). Anything heavier, such as calling a
service or parsing a page, is a tool, and a `check`.

The [next section](ch06-03-judges.md) covers what no expression can say: whether
a text means what it should.

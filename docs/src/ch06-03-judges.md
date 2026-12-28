# Judges

Some conditions cannot be computed. "Promises nothing the product cannot do",
"answers the question that was asked", "warm, not pushy": no expression over
the words of a text decides these. A **judge** is a model asked whether a
result meets such a criterion. It answers yes or no and, for a no, says in a
sentence what to change; the agent that wrote the result is told that
sentence on its next attempt.

A judge is a model, so it can be wrong, it costs a turn, and it can be talked
round. Leash treats it as the weakest kind of check and builds the rest of
this section around spending it well: a task cannot rest on judges alone; a
judge can be another, stronger model than the writer; several judges can
vote; a cheap judge can go first; a step that has earned trust can be judged
on a sample of runs; and a list of criteria can be judged one by one.

## `ensure judge`

```leash,fragment
ensure judge "<a criterion, said plainly>" [else "<words>"]
ensure judge by <agent> "<a criterion>" [else "<words>"]
ensure judge by [<agent>, <agent>, ...] [quorum N | cascade] "<a criterion>"
       [with [<value>, ...]] [sample <N>% | sample every <N> [after N] [back N]] [else "<words>"]
ensure judge [by <agent> | by [<agent>, ...] [quorum N]] rubric <name> [with [<value>, ...]] [else "<words>"]
```

- `ensure judge "..."` asks the agent that did the task.
- `by <agent>` asks another agent of the program instead, under its own
  policy, limits and price. The usual shape is a small, cheap writer and a
  larger judge.
- A judge is sent its own `system` text, before what it is asked: `critic` in Listing 6-17 reads as the
  shop's owner would.
- The criterion is in quotes, and may name values: `"{product}"`.
- `else "..."` is said to the writer with the judge's own reason.
- The other parts (`quorum`, `cascade`, `with`, `sample`, `rubric`) each have a
  section below.

A judge only works inside a task, and a task cannot rest on it alone. It needs
at least one check the engine computes:

*Listing 6-10: a task held by a judge alone*

```leash,fails
agent writer { provider: local  model: hub::text::qwen_0_5b }

main(name: Text = "Ana") {
  note: Text = task thanks {
    goal: "One friendly sentence thanking {name} for an order"
    ensure judge "the sentence is friendly"
  }
  return note
}
```

```text
main.leash:4:21: task `thanks` rests on `judge` alone: add a check the runtime computes itself
```

The computed check is the floor: a length, a name the text must contain, a
word it must not. The judge stands on it for what words cannot say. Since the
engine checks computed `ensure`s first, a result that a computation refuses
never costs a judge's turn.

## A small writer, a larger judge

Here is the product copy desk of
[`examples/judge`](https://github.com/nooticr/leash/tree/main/examples/judge/),
cut to two tasks. A small local model writes; Claude models judge.

*Listing 6-11: one judge, then three with a quorum (desk/main.leash)*

```leash
use roles { owner }

agent writer {
  provider: local
  model:    hub::text::qwen_1_5b
  system:   "You write short product copy, in plain words."
  on fail { retry 2  escalate to expert  notify owner "No copy got past the judge"  abort }
}

agent expert {
  provider: anthropic
  model:    "claude-opus-5-5"
  key:      ANTHROPIC_API_KEY
  system:   "You are a strict editor. When you say no, you say in one sentence what to change."
  on fail { retry 1  notify owner "The expert gave no verdict"  abort }
}

agent critic {
  provider: anthropic
  model:    "claude-sonnet-5-5"
  key:      ANTHROPIC_API_KEY
  system:   "You read replies to customers as the customer would."
}

agent checker {
  provider: anthropic
  model:    "claude-haiku-5-5"
  key:      ANTHROPIC_API_KEY
  system:   "You check that a reply says what happens, and when."
}

main(product: Text = "a hand-thrown mug", case: Text = "Order 4412 arrived broken.") {
  agent: writer

  copy: Text = task describe {
    goal: "Write two sentences of copy for {product}."
    ensure copy.words <= 40   else "at most forty words"
    ensure judge by expert "the copy is warm, and promises nothing {product} cannot do"
      else "warmer, and no promise"
  }

  reply: Text = task refund {
    goal: "Write a short reply to this customer: {case}. Offer a refund and say when it arrives."
    ensure reply.words <= 60    else "at most sixty words"
    ensure judge by [expert, critic, checker] quorum 2
      "the reply offers the refund and says when it arrives" else "say what happens, and when"
  }

  return "{copy}\n\n{reply}"
}

test "a no comes with its reason, and the second try passes" {
  run main()
  task describe returns "Buy now, it will change your life!"
    then returns "A mug thrown by hand, warm to hold. Each one a little different."
  judge describe by expert returns false "too pushy: it promises what a mug cannot do"
  judge describe by expert returns true
  task refund returns "We are sorry. Your refund is sent today and arrives in three days."
  judge refund by expert returns true
  judge refund by critic returns true
  expect done
  expect event ensure.failed in describe
  expect event judge.voted in refund
}

test "after two refusals the expert writes it" {
  run main()
  task describe returns "Buy it!" then returns "Buy it now!" then returns "Buy it today!"
    then returns "A mug thrown by hand, warm to hold."
  judge describe by expert returns false "pushy"
  judge describe by expert returns false "still pushy"
  judge describe by expert returns false "pushy again"
  judge describe by expert returns true
  task refund returns "Your refund arrives in three days."
  judge refund by expert returns true
  judge refund by critic returns true
  expect done
  expect event task.attempt_failed in describe
}
```

`describe` is judged by `expert`. The writer's `on fail` gives it three
attempts, then hands the task to `expert`, who then writes as well as judges;
the second test plays exactly that. In a test, `judge describe by expert
returns false "..."` is what the judge says, line after line in the order it
is asked, so the whole loop runs with no model.

`leash explain` shows what the writer is told after the judge's no: the check,
the judge's reason in brackets, then the `else` words.

```bash
leash explain desk --test "a no comes with its reason, and the second try passes" --task describe
```

```text
test "a no comes with its reason, and the second try passes"

main/describe  (agent writer, attempt 1)
  system
    | You write short product copy, in plain words.
  sent
    | What you can read:
    | {
    |   "product": "a hand-thrown mug"
    | }
    | 
    | `copy` is accepted only if every one of these holds:
    | - at most forty words
    | - warmer, and no promise
    | 
    | Your task: Write two sentences of copy for a hand-thrown mug.
  to hand in (the shape the model is held to)
    | {"copy":{"type":"string","minLength":1}}
  the test has the agent answer
    | submit({"copy":"Buy now, it will change your life!"})

main/describe  (agent writer, attempt 2)
  sent again, with this added
    | Your earlier attempts at this task were rejected:
    | - attempt 1: ensure failed: judge by expert "the copy is warm, and promises nothing {product} cannot do" (too pushy: it promises what a mug cannot do): warmer, and no promise
    | The result must get past all of these at once.
  the test has the agent answer
    | submit({"copy":"A mug thrown by hand, warm to hold. Each one a little different."})
```

(The first part of the output, the defaults, is cut.) The judge's turn is its
own: priced at its agent's price, under its agent's policy, and on the
journal under its name (`agent.turn` with `judge: true`). A judge of a media
kind (`does:`) cannot judge; a `quarantined` agent may, but only its yes or no
leaves it.

## A quorum

`refund` asks three judges. `by [expert, critic, checker] quorum 2` holds when
two of them say yes; with `quorum` left out, all must. The judges are asked
one after the other, each without seeing the others' verdicts, and the asking
stops as soon as the outcome is decided: once two have said yes, the third is
not asked and not paid for. When the check fails, the writer is told the
reasons of every judge that said no.

Here is `refund` played with the four agents switched to `provider: http` and
a script that plays them: the writer's first reply gives no date, and two of
the three judges say no.

```text
#1    1             main             run.started         main by owner  plan c93e0254cead…
#2    1             main             workflow.started    
#3    1.1           refund           task.started        attempt 1  agent writer
#4    1.1           refund           turn.asked          turn 0 of writer
#5    1.1           refund           agent.turn          turn 0 -> submit
#6    1.1           refund           ensure.passed       reply.words <= 60
#7    1.1           refund           turn.asked          expert: its verdict
#8    1.1           refund           turn.asked          critic: its verdict
#9    1.1           refund           turn.asked          checker: its verdict
#10   1.1           refund           agent.turn          judge by expert: the reply offers the refund and says whe…  (true)
#11   1.1           refund           agent.turn          judge by critic: the reply offers the refund and says whe…  (false)
#12   1.1           refund           agent.turn          judge by checker: the reply offers the refund and says whe…  (false)
#13   1.1           refund           judge.voted         1 of 3 (quorum 2): refused
#14   1.1           refund           ensure.failed       judge by [expert, critic, checker] quorum 2 "the reply offers the refund and says when it arrives"  (critic: it never says when the refund arrives; checker: no date for the refund)
#15   1.1           refund           task.attempt_failed output: ensure failed: judge by [expert, critic, checker] quorum 2 "the reply offers the refund and says when it arrives" (critic: it never says when the refund arrives; checker: no date for the refund): say what happens, and when
#16   1.1           refund           task.started        attempt 2  agent writer
#17   1.1           refund           turn.asked          turn 0 of writer
#18   1.1           refund           agent.turn          turn 0 -> submit
#19   1.1           refund           ensure.passed       reply.words <= 60
#20   1.1           refund           turn.asked          expert: its verdict
#21   1.1           refund           turn.asked          critic: its verdict
#22   1.1           refund           agent.turn          judge by expert: the reply offers the refund and says whe…  (true)
#23   1.1           refund           agent.turn          judge by critic: the reply offers the refund and says whe…  (true)
#24   1.1           refund           judge.voted         2 of 3 (quorum 2): passed
#25   1.1           refund           ensure.passed       judge by [expert, critic, checker] quorum 2 "the reply offers the refund and says when it arrives"
#26   1.1           refund           task.done           by writer  We refund you today; it arrives in three days.
#27   1             main             workflow.done       
#28   1             main             run.done            We refund you today; it arrives in three days.
```

On the second attempt `checker` is never asked: two yes were in. A
`judge.voted` event records each vote, the quorum, who was left out and the
outcome. A judge that gives no answer, or cannot be asked (a limit, a kind of
data its policy denies), counts as a no. A judge's turn already on the journal
for the same question and result is read back on a resumed run, never asked
again.

The quorum is between 1 and the number of judges:

*Listing 6-12: a quorum larger than the judges*

```leash,fails
agent writer { provider: local  model: hub::text::qwen_1_5b }
agent a { provider: anthropic  model: "claude-haiku-5-5"  key: ANTHROPIC_API_KEY }
agent b { provider: anthropic  model: "claude-sonnet-5-5"  key: ANTHROPIC_API_KEY }

main(product: Text = "a mug") {
  agent: writer
  copy: Text = task describe {
    goal: "Two sentences about {product}."
    ensure copy.words <= 40
    ensure judge by [a, b] quorum 3 "the copy is honest"
  }
  return copy
}
```

```text
main.leash:10:28: `quorum 3` of 2 judge(s): the quorum cannot be more than the judges
```

## A cascade

A quorum asks up to all its judges. A **cascade** asks the cheap one first
and the next only when needed: `by [haiku, sonnet] cascade` asks `haiku`; if
it says yes and is sure, that is the verdict; if it says no, or yes but not
sure, `sonnet` is asked, and the last judge asked decides. "Not sure" is an
optional word a judge in a cascade may add to its verdict (`sure: false`); a
judge that leaves it out is sure.

*Listing 6-13: a cascade, a sampled judge, and a judge that looks (desk/main.leash)*

```leash
use roles { owner }

agent junior {
  provider: local
  model:    hub::text::qwen_1_5b
  on fail { retry 2  notify owner "No copy got past the checks"  abort }
}

agent haiku  { provider: anthropic  model: "claude-haiku-5-5"   key: ANTHROPIC_API_KEY }
agent sonnet { provider: anthropic  model: "claude-sonnet-5-5"  key: ANTHROPIC_API_KEY }
agent expert { provider: anthropic  model: "claude-opus-5-5"    key: ANTHROPIC_API_KEY }

main(product: Text = "a hand-thrown mug", frame: Image = "frames/first.png") {
  agent: junior

  caption: Text = task caption {
    goal: "Write a caption for a photo of {product}."
    ensure caption.words <= 30   else "at most thirty words"
    ensure judge by [haiku, sonnet] cascade
      "the caption promises nothing {product} cannot do" else "no promises"
  }

  tagline: Text = task tagline {
    goal: "Write a tagline for {product}."
    ensure tagline.words <= 8   else "at most eight words"
    ensure judge by expert "the tagline is honest about {product}" sample every 4 after 10 back 20
  }

  shot: Text = task shot {
    goal: "Say in one sentence what the photo shows of {product}."
    ensure shot.words <= 30   else "at most thirty words"
    ensure judge by sonnet "the photo shows {product}" with [frame]
  }

  return "{caption}\n{tagline}\n{shot}"
}

test "the cheap judge is sure, the next is not asked" {
  run main()
  task caption returns "A mug made slowly, for slow mornings."
  judge caption by haiku returns true
  task tagline returns "Made by hand."
  judge tagline by expert returns true
  task shot returns "A ceramic mug on a wooden table."
  judge shot by sonnet returns true
  expect done
  expect event judge.voted in caption
}

test "the cheap judge is not sure, so the next decides" {
  run main()
  task caption returns "Guaranteed to keep your coffee hot all day."
    then returns "A mug made slowly, for slow mornings."
  judge caption by haiku returns true unsure
  judge caption by sonnet returns false "a mug cannot keep coffee hot all day"
  judge caption by haiku returns true
  task tagline returns "Made by hand."
  judge tagline by expert returns true
  task shot returns "A ceramic mug on a wooden table."
  judge shot by sonnet returns true
  expect done
  expect event task.attempt_failed in caption
}

test "a trusted step is judged one run in four, and this one is not" {
  run main()
  trusted tagline
  task caption returns "A mug made slowly."
  judge caption by haiku returns true
  task tagline returns "Made by hand."
  judge tagline by expert returns false "never asked: this run is not sampled"
  task shot returns "A ceramic mug on a wooden table."
  judge shot by sonnet returns true
  expect done
  expect event judge.sampled in tagline
}
```

In the second test `haiku` says yes but is not sure (`returns true unsure`),
so `sonnet` is asked, says no, and decides: the attempt fails, with `sonnet`'s
reason alone. On the next attempt `haiku` is sure, and `sonnet` is not asked.

`cascade` takes two judges or more, in the order they are asked, and does not
go with `quorum`: a quorum counts yes votes and a cascade lets one judge have
the last word, and neither means anything inside the other.

*Listing 6-14: a cascade with a quorum*

```leash,fails
agent writer { provider: local  model: hub::text::qwen_1_5b }
agent a { provider: anthropic  model: "claude-haiku-5-5"  key: ANTHROPIC_API_KEY }
agent b { provider: anthropic  model: "claude-sonnet-5-5"  key: ANTHROPIC_API_KEY }

main(product: Text = "a mug") {
  agent: writer
  copy: Text = task describe {
    goal: "Two sentences about {product}."
    ensure copy.words <= 40
    ensure judge by [a, b] quorum 2 cascade "the copy is honest"
  }
  return copy
}
```

```text
main.leash:10:37: `cascade` and `quorum` together: a cascade asks the next judge only when the one before said no or was unsure, and the last asked decides; a quorum counts yes votes. Keep one
```

## Sampling

A judge that has said yes run after run on the same step is spending turns to
confirm what the record already shows. `sample` judges a share of runs once a
step has earned trust:

- A step is **trusted** after `after N` judged runs in a row that passed
  (default 10).
- Then only `sample 10%` of runs, or `sample every 4` (one run in four), is
  judged. The others pass on the computed checks.
- The first no ends the trust: the next `back N` runs (default 20) are all
  judged.

`tagline` in Listing 6-13 is written in full: `sample every 4 after 10 back
20`. The record is kept where the engine keeps what a program's runs share
(the team's board), per check. A step is named by its task, its fingerprint
and the check, so **a changed task starts with no record** and is judged in
full again. Each run's decision is made once and written on the journal
(`judge.sampled`), so a run played again never decides anew. Whether a run
falls in a `10%` share is worked out from the run's id, so tests use `every N`
and say the record with `trusted tagline` (and `trusted tagline since 3` for
three runs gone by without a judge); the third test above plays a run that is
passed over.

`sample` needs a named judge, since an unnamed one has no record to be named
by:

*Listing 6-15: a sampled judge with no name*

```leash,fails
agent writer { provider: local  model: hub::text::qwen_1_5b }
agent a { provider: anthropic  model: "claude-haiku-5-5"  key: ANTHROPIC_API_KEY }
agent b { provider: anthropic  model: "claude-sonnet-5-5"  key: ANTHROPIC_API_KEY }

main(product: Text = "a mug") {
  agent: writer
  copy: Text = task describe {
    goal: "Two sentences about {product}."
    ensure copy.words <= 40
    ensure judge "the copy is honest" sample 10%
  }
  return copy
}
```

```text
main.leash:10:39: `sample` is for a judge that is named: `ensure judge by expert "..." sample 10%`, found `sample`
```

It composes with `cascade`, `quorum` and `with`, and does not lift the rule
that a task needs a computed check: a sampled-out run still passes those.
`leash steps` says, step by step, how many runs were judged and how many were
passed over; see [the next section](ch06-04-learning.md).

## A judge that looks: `with`

`with [frame]` shows the judge the values listed, beside the result: an
`Image` (a picture file) or a `Url` of a picture is shown as a picture; any
other text is shown in words (a transcript of a recording, for instance), and a record or a list as its fields. In
Listing 6-13, `sonnet` is shown the photo and asked whether it shows the
product. A file that is missing or is not a picture is a no that says so, and
no judge is asked.

A judge is shown the result and the criterion, and not what the task read. Where the criterion speaks of that, name it: `with [handbook]`, for a task that `knows: [handbook top 3]`, shows the
passages the agent was given, so that *"says only what the passages say"* can be judged.

Any judge may be shown texts. Only an `anthropic` agent, or an `openai` agent not asked for JSON text
(`tool_calls: json`), can be sent pictures:

*Listing 6-16: a local judge shown a picture*

```leash,fails
agent writer { provider: local  model: hub::text::qwen_1_5b }
agent a { provider: anthropic  model: "claude-haiku-5-5"  key: ANTHROPIC_API_KEY }
agent b { provider: anthropic  model: "claude-sonnet-5-5"  key: ANTHROPIC_API_KEY }

main(product: Text = "a mug", frame: Image = "f.png") {
  agent: writer
  copy: Text = task describe {
    goal: "Two sentences about {product}."
    ensure copy.words <= 40
    ensure judge by writer "the frame shows the product" with [frame]
  }
  return copy
}
```

```text
main.leash:10:21: judge `writer` is shown media (`with [frame]`) and its provider (`local`) cannot be sent pictures: only `anthropic` and `openai` agents can
```

A picture cannot be masked, so a judge whose policy masks or denies some kind
of data to its model is not shown pictures either.

## A rubric

A business holds its copy to several criteria: its voice, its honesty, its
taste. Written as one long criterion they blur; a judge says no and nobody
knows which part failed. A **rubric** names the criteria once, at the top of a
file, and each is judged as a question of its own.

```leash,fragment
rubric <name> {
  "<a criterion>"
  must "<a criterion>"
  should "<a criterion>"
}
```

A criterion is a `must` unless it says otherwise: one that does not hold
refuses the result. A `should` is judged, reported and told to the writer,
and refuses nothing alone. A rubric holds at least one `must`.

*Listing 6-17: copy judged against a rubric (desk/main.leash)*

```leash
use roles { owner }

rubric brand_voice {
  "speaks as 'we', never as 'I'"
  must "promises nothing the product cannot do"
  should "uses at most one emoji"
}

agent writer {
  provider: local
  model:    hub::text::qwen_1_5b
  on fail { retry 2  notify owner "No copy got past the checks"  abort }
}

agent critic {
  provider: anthropic
  model:    "claude-sonnet-5-5"
  key:      ANTHROPIC_API_KEY
  system:   "You read copy as the shop's owner would, and say in one sentence what to change."
}

main(product: Text = "a hand-thrown mug") {
  agent: writer
  copy: Text = task describe {
    goal: "Write two sentences of copy for {product}."
    ensure copy.words <= 40   else "at most forty words"
    ensure judge by critic rubric brand_voice
  }
  return copy
}

test "a rubric names the criteria that failed" {
  run main()
  task describe returns "I made this mug, and it keeps tea hot for a week."
    then returns "We make this mug by hand. It holds a good cup of tea."
  judge describe by critic returns false "it says 'I'"
  judge describe by critic returns false "a mug cannot keep tea hot for a week"
  judge describe by critic returns true
  judge describe by critic returns true
  judge describe by critic returns true
  expect done
  expect event task.attempt_failed in describe
  expect told describe "speaks as 'we', never as 'I'"
}
```

`ensure judge by critic rubric brand_voice` takes the place of a criterion in
quotes. What the judge needs beside the copy is named after it, and shown with every
question: `rubric brand_voice with [price_list]`. The judge is asked three questions, one per criterion, so the test
gives `critic` three answers per attempt, in the order the criteria are
written. The writer is shown the criteria before it writes, and the refusal
names the ones that failed:

```text
main/describe  (agent writer, attempt 1)
  sent
    | What you can read:
    | {
    |   "product": "a hand-thrown mug"
    | }
    | 
    | `copy` is accepted only if every one of these holds:
    | - at most forty words
    | - speaks as 'we', never as 'I'
    | - promises nothing the product cannot do
    | - (preferably) uses at most one emoji
    | 
    | Your task: Write two sentences of copy for a hand-thrown mug.
  to hand in (the shape the model is held to)
    | {"copy":{"type":"string","minLength":1}}
  the test has the agent answer
    | submit({"copy":"I made this mug, and it keeps tea hot for a week."})

main/describe  (agent writer, attempt 2)
  sent again, with this added
    | Your earlier attempts at this task were rejected:
    | - attempt 1: ensure failed: judge by critic rubric brand_voice (rubric brand_voice not met: fails "speaks as 'we', never as 'I'" (it says 'I'); fails "promises nothing the product cannot do" (a mug cannot keep tea hot for a week))
    | The result must get past all of these at once.
  the test has the agent answer
    | submit({"copy":"We make this mug by hand. It holds a good cup of tea."})
```

That is part of `leash explain desk --task describe`. With a list of judges
and a `quorum`, the quorum is read for each criterion. A rubric of `should`
lines only is refused, since it could not refuse anything:

*Listing 6-18: a rubric that cannot refuse*

```leash,fails
agent writer { provider: local  model: hub::text::qwen_1_5b }
agent a { provider: anthropic  model: "claude-haiku-5-5"  key: ANTHROPIC_API_KEY }
agent b { provider: anthropic  model: "claude-sonnet-5-5"  key: ANTHROPIC_API_KEY }
rubric voice { should "uses at most one emoji" }

main(product: Text = "a mug") {
  agent: writer
  copy: Text = task describe {
    goal: "Two sentences about {product}."
    ensure copy.words <= 40
    ensure judge by a rubric voice
  }
  return copy
}
```

```text
main.leash:4:8: rubric `voice` has only `should` criteria: a rubric holds at least one `must`, or it could not refuse anything
```

`public rubric` shares one with the other members of a workspace, and house
rules take `ensure judge rubric NAME` too.

## Is the judge any good?

A judge that cannot say no is no check, and `leash test` cannot tell, because
in a test the judges' answers are scripted. It says so: after the tests, it
lists the wrong results that only a judge stands against.

```bash
leash test desk
```

```text
ok    a rubric names the criteria that failed  (30 events)
1 test(s), 0 failed

held by a `judge` or a `check` alone (a model or a tool is asked, and is not played here; nothing computed stands in the way):
  main/describe
      `copy` is held by it against its input `product` given back (a hand-thrown mug); an answer beside the point (I'm sorry, I can't help with that.); its first word alone (We)
  to know whether a judge holds them: `leash test --holes ask` asks it for real
```

`leash test --holes ask` puts each of those wrong results to the judge, for
real, along with the right result its test hands in, three times each, and
says how often it got them right. Two habits help a judge: say the criterion
plainly and in the positive ("the reply answers this question"), and give it
a computed floor so it only has to decide what words cannot. How a judge does
over time, against what the owner decided, is `leash judges`, in the
[next section](ch06-04-learning.md).

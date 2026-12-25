# Approval and other built-in types

Besides [`Text`](text.md), [`Int`](numbers.md), [`Bool`](bool.md),
[`List<T>`](list.md) and [optional values](optional.md), Leash has a few
types that exist for what a workflow does: a person's approval, an agent
handed around as a value, a web address, a recording, a picture, and a few
values side by side. This page describes each. The full list of the
language's types is:

| Type | Holds | Page |
|---|---|---|
| `Text` | a text | [Text](text.md) |
| `Int` | a whole number, 64 bits | [Int](numbers.md) |
| `Number` | a number that need not be whole, `0.87`, worked out in decimal | [Number](number.md) |
| `Money` | an amount with its currency, `18.50 EUR` | [Money](money.md) |
| `Duration` | a length of time, `90s`, `1h30m` | [Time and durations](time.md#durations) |
| `Bool` | `true` or `false` | [Bool](bool.md) |
| `List<T>` | values of one type, in order | [List](list.md) |
| `Map<Text, T>` | values of one type under texts, in the order the keys came | [Map](map.md) |
| `Json` | any JSON value, for what the program writes no type for | [Json](json.md) |
| `T?` | a `T`, or `none` | [Optional values](optional.md) |
| `Approval` | a person's yes, from an `ask` | [below](#approval) |
| `Agent` | an agent, with what it was given | [below](#agent) |
| `Url` | a web address | [below](#url) |
| `Audio`, `Image` | a recording, a picture, by the path of its file | [below](#audio-and-image) |
| `Video`, `Document`, `Model3D`, `File` | a video, a document, a 3D model, any file, by its path | [below](#video-document-model3d-and-file) |
| `(A, B, …)` | a tuple: a few values, each of its own type | [below](#tuples) |

Every other type is declared by the program: a record (`type Lead { … }`), a
choice of a few texts (`type Kind = "bug" | "billing"`), an `enum`. See
[Custom types](../ch07-00-custom-types.md). There is no `Float` and no date
type: see [Number](number.md) and [Time and durations](time.md)
for why, and what to use.

The names of the built-in types are taken: a program's own type cannot be
called `Text`, `Int`, `Bool`, `Url`, `Audio`, `Image`, `Video`, `Document`,
`Model3D`, `File`, `Approval`, `List` or `Map`. `Money`, `Number`, `Duration` and
`Json` are not: a type the
program gives that name is used in place of the built-in one.

## Approval

An `Approval` is the answer a person gives to an `ask` that asks them to say
yes: a step that waits for a role to approve, then lets the run go on. It is
what puts a human between a model's work and what that work does.

```leash
use roles { owner }

workflow publish(post: Text) -> Text {
  ask owner -> ok: Approval {
    label: "Publish this post?"
    show: post
  }
  return "published: {post}"
}

test "an approval lets the run go on" {
  run publish(post: "Spring sale starts Monday.") as owner
  answer ok with approve
  expect done
  expect result == "published: Spring sale starts Monday."
}

test "a rejection ends the run" {
  run publish(post: "Spring sale starts Monday.") as owner
  answer ok with reject
  expect failed
}
```

What the parts do:

- `ask owner` asks a person who has the role `owner`. The run waits, for
  days if need be, at no cost.
- `-> ok: Approval` names the answer `ok` and says it is an approval: the
  person is offered *approve* and *reject*.
- `label` is the question, fixed text. `show` is the value the person is
  shown with it, here the post.

A person who answers *reject* does not give `false`: the `ask` step fails,
and the run fails with `rejected by owner`, unless an `on fail` says what
happens instead. So once the step is past, `ok` is always a yes, and a
condition on it would have a branch never taken: `if ok { … } else { … }`
is refused (`` the condition of the `if` is an Approval, which is always a
yes once its `ask` is past ``), and so is `ok` in any other condition. An
approval is a gate, not a choice; to let a person choose between ways
forward, ask for a value (`-> choice: Route`, with `Route` a type of a few
words).

`Approval?` is refused: a person's answer is always there once the step is
past (`an Approval is a person's yes or no: there is always one`). An
`ask` can also have a `timeout`; see [Approvals and gates](../ch09-02-approvals.md).

In a test, `answer ok with approve` or `answer ok with reject` is the
person's answer. On the command line, `leash answer <RUN.jsonl> <ask-id>
approve --as owner` gives it to a waiting run.

## Agent

`Agent` is the type of an agent used as a value: handed to a workflow as an
input, kept in a list or a record, chosen by an `if`, a task or a person. An
agent declared with `agent senior { … }` is a value written `senior`, in a
workflow as in a test, wherever no value bears that name; `senior()` is the
same, and `senior(<what it takes>)` gives it its inputs. Where an
agent works (`agent:`, `by:`, `escalate to`), an `Agent` value may be named.

```leash
agent junior { provider: local  model: hub::text::qwen_0_5b }
agent senior { provider: local  model: hub::text::qwen3_4b }

workflow pick(size: Int) -> Agent {
  let chosen = if size > 1000 { senior } else { junior }
  return chosen
}

workflow describe(who: Agent = junior) -> Text {
  let same = who == senior
  return "{who} {same} {who.to_text}"
}

test "an agent is a value" {
  run pick(size: 5000)
  expect result == senior
}

test "an agent shows as its name" {
  run describe(who: senior)
  expect result == "senior true senior"
}
```

Two agent values are `==` when they are the same agent given the same
inputs. Written into a text, an agent is its name. From the command line, an
`Agent` input is given by name: `leash run . who=senior`. An `Agent` has no
methods of its own beyond those of [every value](index.md#methods-on-every-value).
See [Variants, fallbacks and agent values](../ch05-03-variants.md).

## Url

A `Url` is a web address. It is a text: every [Text](text.md) method works
on it, a text stands where a `Url` is wanted and the other way round. Saying
`Url` tells a reader, a model and a tool contract what the text is. It adds
one method, also asked of a `Text`:

### `host(self) -> Text`

The host of the address: after `://`, before the first `/`, `?` or `#`,
without a `user@` in front or a `:port` behind.

```leash
main(site: Url = "https://ana@nord.example:8080/about?x=1") {
  say site.host
}

test "host" {
  run main()
  expect "https://ana@nord.example:8080/about?x=1".host == "nord.example"
  expect "https://nord.example".is_url
}
```

A `Url` is not checked to be an address when it is made; ask
[`is_url`](text.md#is_urlself---bool) where that matters.

## Audio and Image

An `Audio` is a recording and an `Image` a picture, each known by the path of
its file: `"memo.wav"`, `"out/r1/cover.png"`. They are what models that hear,
speak and draw take and hand in. A model that writes down speech reads the
`Audio` its task `reads:` and hands in a `Text`; one that speaks hands in an
`Audio`; one that draws hands in an `Image`, written by the engine under
`out/<run>/`.

Both are texts underneath and have every [Text](text.md) method (most
usefully `ends_with(".png")` and `exists`). A text stands where either is
wanted. A recording never stands where a picture is wanted.

```leash
main(memo: Audio = "memo.wav", cover: Image = "cover.png") {
  say "{memo.ends_with(".wav")} {cover}"
}

test "a file by its path" {
  run main()
  expect "memo.wav".ends_with(".wav")
}
```

See [Providers and models](../ch05-02-providers.md) for the agents that use
them.

## Video, Document, Model3D and File

Files of other kinds, each known by the path of its file too:

- `Video`: `.mp4`, `.mov`, `.webm`, `.mkv`, `.avi`, `.m4v`, `.mpeg`, `.mpg`.
- `Document`: a PDF, an office file (`.docx`, `.xlsx`, `.pptx`, `.odt`,
  `.ods`, `.odp`, and the old `.doc`, `.xls`, `.ppt`, which cannot be read),
  or a file of text (`.md`, `.txt`, `.csv`, `.tsv`, `.json`, `.jsonl`,
  `.html`, `.xml`, `.yaml`, `.toml`, `.log`, `.rtf`, `.tex`).
- `Model3D`: `.gltf`, `.glb`, `.obj`, `.stl`, `.ply`, `.usdz`, `.usda`, `.usd`.
- `File`: any file. A value of each type above is a `File` too.

Like `Audio` and `Image`, they are texts underneath: a text stands where one
is wanted, and is refused when it does not end as the kind's files do. A task
that `reads:` one shows it to its model: as the file itself where the
provider takes it, else as its text, its stills or what the engine works out
of it; see [Files a model sees](../ch05-02-providers.md#files-a-model-sees).

```leash
main(plan: Document = "plan.pdf", part: Model3D = "part.glb", any: File = "data.bin") {
  say "{plan.ends_with(".pdf")} {part} {any}"
}

test "files by their paths" {
  run main()
  expect "plan.pdf".ends_with(".pdf")
}
```

## Tuples

A tuple holds a few values side by side, each of its own type:
`(Text, Int)` is a text and a number. It is written `("Nord", 40)`, with two
values or more. Tuples are what [`enumerate`](list.md#enumerateself---listint-t),
[`zip`](list.md#zipself-other-listu---listt-u),
[`partition`](list.md#partitionself-f-t--bool---listt-listt) and
[`group_by`](list.md#group_byself-f-t--k---listk-listt) give, and what
[`.to_map`](map.md#making-a-map) makes a map of.

A tuple's parts are read by place with `.0`, `.1`, … **counting from 0**, as
Rust does. (Lists count from 1; tuples do not.) More often a tuple is taken
apart by a pattern: in a `let`, a `for`, a lambda or a `match`.

```leash
fn describe(pair: (Text, Int)) -> Text {
  let (name, size) = pair
  "{name} has {size} people"
}

main {
  let lead = ("Nord", 40)
  say describe(lead)
  for (i, name) in ["Ana", "Louis"].enumerate {
    say "{i}. {name}"
  }
}

test "tuples are read by place from 0, or taken apart" {
  run main()
  expect ("Nord", 40).0 == "Nord"
  expect ("Nord", 40).1 == 40
  expect describe(("Sud", 3)) == "Sud has 3 people"
}
```

Two tuples are `==` when each part is. A tuple has no methods of its own
beyond those of [every value](index.md#methods-on-every-value).

## See also

- [Types](../ch03-02-types.md) for how types are written and checked.
- [Reference: Built-in types](../appendix-01-reference.md#built-in-types).

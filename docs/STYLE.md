# How the Leash book is written

The book is modelled on *The Rust Programming Language* and on the Rust
standard library docs. Read a chapter of each before writing:
<https://doc.rust-lang.org/book/ch03-00-common-programming-concepts.html>,
<https://doc.rust-lang.org/book/ch06-00-enums.html>,
<https://doc.rust-lang.org/std/string/struct.String.html>.

## A chapter

1. **`ch05-00-workflows.md`: the chapter page.** What the thing is *for*,
   before any syntax: the problem it solves, when you reach for it, and what
   the chapter will build. Two to five short paragraphs, then the list of
   its sections. No construct is used before it is explained.
2. **One file per section** (`ch05-01-…md`, `ch05-02-…md`). A section:
   - opens with one or two sentences on what this construct is for;
   - builds **one running example** step by step, as Rust does with its
     guessing game and its `Rectangle`: each listing changes the last one a
     little, and the text says what changed and why;
   - gives the **form** in a `leash,fragment` block, then explains each part
     of it in words;
   - shows **what the compiler refuses**, with the real message (see
     Listings), and how to fix it;
   - shows **real output** when something runs (`leash run`, `leash test`,
     `leash audit`…), copied from a real run, never invented;
   - links forward and back with plain links, never "as we will see".
3. **The last section is `Summary`**: three to six sentences on what the
   chapter gave the reader, and a link to the next chapter.

## Listings

Every listing is checked by `python3 docs/check-listings.py` (it runs
`leash check` on each one, and `leash test` where it has tests). The info string of the fence says what it is:

| Fence | Meaning |
|---|---|
| ` ```leash ` | a whole program; `leash check` must accept it, and its tests must pass |
| ` ```leash,fails ` | a whole program the compiler must refuse; the next block, ` ```text `, holds the refusal exactly as printed |
| ` ```leash,fragment ` | a part of a program or a syntax form; not checked |
| ` ```leash,unplayed ` | a whole program whose tests need a file or a folder that the page does not hold; checked, its tests not played |
| ` ```leash,with=staff.json ` | a whole program that reads a file beside it, which the nearest block above that is no program and no output holds |
| ` ```bash ` / ` ```text ` | a command / its output, copied from a real run |

A listing is numbered and named in an italic line just above it, as Rust
does: `*Listing 5-2: a workflow with an input (main.leash)*`. A listing that
is a whole program should be one: prefer a short whole program to a fragment.

## Words

- English, plain and precise. Short sentences. Present tense. "You".
- Say what a thing *does* and *why*, then *how*. Never a list of features
  without the reason for each.
- One term per idea, as the compiler spells it (`task`, `ensure`, `run`,
  `journal`…). Define a term the first time it appears.
- No marketing, no "simply", no "just", no "powerful", no emoji.
- Every claim is true of the compiler in this repository. When unsure, try
  it with `target/release/leash` and write what it does. Where SPEC.md and
  the compiler differ, the compiler is right: note the difference in the
  report, do not paper over it.
- Link to the [Reference](appendix-01-reference.md) and to the
  [Standard library](std/index.md) for exhaustive lists; the book explains,
  the reference lists.

## Standard library pages (`std/`)

One page per type, like `std::string::String`: what the type is for, how to
make one, then **every method**, each with its signature as a heading
(`### len(self) -> Int`), one paragraph on what it does and on its edge
cases (empty, none, out of range), and a checked example.

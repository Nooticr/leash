# Changelog

## Unreleased

- **Fixed: after a power cut a run could pay a second time.** Leash writes down what a run does before the run goes on, and did not wait until the disk had it. A system keeps what is written in memory for some seconds, up to half a minute, and a machine that loses its power loses that
  (a process that dies does not, so a crash of Leash alone did no harm). The run then went on from an earlier point, and did again what it had done since: a payment under a new idempotency key, where the end that was lost held the run's own id or a number it had made up. 2.8.0 and 2.9.0 have this. Now
  what a run did is on the disk before anything leaves it: a call that acts, a question to a model or a person, a signal, a lock, a run it begins. A call marked `reads` does not wait.
  - A run that another begins on the command line (`spawn`, `begin again`, a signal) is begun though the machine stops before it has a line of its own: by the next `leash run` or `leash tick` in that folder, or by a server.
  - A request with an `Idempotency-Key` whose server stopped as it took it begins its run when it is sent again. It was answered `409`, "ask again in a moment", for ever.
  - A pause or a word to an agent that was written after half a line, as a crash leaves it, was lost with that line.
  - A signal that came for a run after it was accepted, and before its first line was on the disk, is heard by it. The run waited for one that was there.
  - What an agent wrote (`write_file` and the others), a file a caller sent, a picture a model made and a package that was fetched are on the disk before anything goes by them.
- **Fixed: an edit could be made twice.** A run whose process was stopped between a change to a file and the record of it made the change again when it went on: `append_file` added its line a second time, `edit_file`, `move_file` and `delete_file`
  failed, since what they look for was gone. 2.8.0 and 2.9.0 have this. Now how the file was goes on record first (`file.changing`), and a change that was made is not made again.
- **Fixed: a run could begin again from its first step, and pay a second time.** It took a journal whose last line was cut in the middle of a letter that is more than one byte (`é`, `€`, `日`), as a disk that is full or a power cut can leave it. Such a journal
  was read as an empty one, so the run was played anew under new idempotency keys. 2.8.0 and 2.9.0 have this. Until you upgrade: keep room on the disk of your runs, and after a power cut or a full disk run `leash audit . RUN.jsonl` on each run that was under way before you start the server
  again. One of which it says `stream did not contain valid UTF-8` is such a journal: take its last, unfinished line off first (`LC_ALL=C sed -i '$d' RUN.jsonl`).
- **When the machine fails, the runs wait.** A full disk, no more files to open, a folder that cannot be written ended runs as failed, or left them to try for ever; some of what could not be read was taken for not there. Now:
  - A run whose journal, lock, signal or board cannot be written or read is *held* where it is: no `on fail`, no `undo`. `leash run` says `-- held:` and why, and exits 1; the same command goes on from there.
  - `leash serve` answers `503` with `Retry-After: 30` to what it cannot write down (a run, a signal, an answer, a cancel) and has done nothing of it. The runs under way go on by themselves once there is room. `GET /runs/{id}` has `held_up`, and `leash_runs{state="held"}` counts them.
  - The moment of a `schedule` that finds the disk full waits for room, for as long as it may be late. It was missed.
  - What cannot be read is not taken for what is not there: a pause, a signal, a list of tenants' keys, a count of runs begun, a record of who is where.
  - An `Idempotency-Key` holds after a restart also where the server first started on a full disk. It kept a secret of its own for each start, so the same request began a second run.
  - An erasure that could not reach every journal is an error, and says which. It said it was done.
  - Files are replaced whole, the source of a program by `leash tools add` and `leash learn` among them. A full disk could leave one cut or empty.
  - Lines of a journal that cannot be read are left out by `leash trace`, `status` and the others with a word on it, on the error output.
  - The server raises its own limit of open files as far as the system lets it: with the usual 1,024 a busy server could run out of them.
- **A server with thousands of runs at once is many times faster.** The memory allocator of the Linux builds had every thread wait for the others, and `leash serve` plays each run on threads of its own. 1,000 runs begun together
  (three model calls each, then a lock) ended after 24 seconds with the binary of 2.9.0, and end after 4. It takes some more memory while they run (0.5 GB instead of 0.35; with 5,000 runs less, 0.8 instead of 1.3), and gives it back. On Linux, building from source now needs `make`.
- **Thousands of runs at locks.** Each run that waited asked for its lock again every three seconds, and each question read the whole line of those waiting: with 5,000 runs at 50 locks, three in five had not ended after four minutes. Now they all end in
  some 16 seconds (four processors), and a lock is handed on in some thousandths of a second.
- **Tens of thousands of runs that wait cost little.** Each signal was held against every journal of the folder, and each list read them all again. With 20,000 waiting runs on four processors, a signal took 52 ms of processor time and takes 2, so 6,000 of them
  are heard and their runs ended in 10 seconds, where 500 took 7; `GET /runs` took 2 seconds and takes 0.15 (0.9 the first time after a start), and a worklist of 6,700 questions 1.2 seconds and takes 0.25. What is answered is the same, but for one thing: in a folder of many
  hundred journals, a run that another process parked a moment ago may be missing from the `woke` of `POST /signals`. It hears the signal within some two seconds.
- **`emit` in a `leash run` is quick.** Each event read the program from the disk again, to see whether a workflow begins with it: 4,000 of them took nine seconds, and take 0.3.
- **A choice may have words you do not know yet:** `type Status = "open" | "closed" | Text`. Any text is of the type, so an answer with a status that a service added last week is an answer, and not a failed call after the
  payment was made. The words the program writes are still held to those listed (`order.status == "opne"` is refused before anything runs), a `match` ends with `_ => ...`, an agent is told the words, and a test may answer with any. Such a value
  is a `Text` for every rule on untrusted text.
- **Behaviour change: a declined card is of the kind `validation`, not `quota`.** A `402` whose answer says so (`card_declined`, `card_error`, `expired_card`) fails the same way when it is asked again, and `on fail quota { wait 1h  retry 1 }` asked
  for the same card once more. If you handle it under `on fail quota`, move it to `on fail validation`. Other `402`s stay `quota`.
- **`leash tools add` from an OpenAPI document, tried on Stripe's own test server** (612 requests, all of which now compile). What the file you added earlier says does not change; add the document again to have these:
  - The words of what a service *answers* end in `| Text`; those it is only sent do not, and where the same words go both ways there are two types, `Status` and `StatusInput`. (A record that goes both ways is one type, with the open words.)
  - Lists that the document sends in brackets (`style: deepObject`) are sent so: `expand[]=customer`, in a query, a form and a form with a file. The server refused them before.
  - A query that takes a value or a range of them is an input for each: `created`, `created_gte`, `created_lt`. It was one `Text` that could not say a range.
  - A field that also takes an empty text, to clear it, has the type of its value. It was `Json`.
  - A request that the document has at a server of its own (Stripe's uploads) is a tool of a second `api` at that address. It was sent to the main one.
- **Requests held to their own documents.** The tools that `leash tools add` writes were called against a mock server that refuses what a service's document does not allow, 4,414 tools of 333 published documents, and what was Leash's fault is mended:
  - `post "/orders/{id}/close" body none "…"` sends no body. An imported request that the document gives no body has it: `{}` was sent, and refused (415).
  - Fields that a body requires are required, though the document never says that the body is. They could be left out.
  - Forms and limits stand in the description of an input, where an agent reads them: `As 2026-03-04T05:06:07Z`, `A UUID`, `At most 80 characters`, `1 to 100`.
  - What is answered in a JSON of its own name (`application/vnd.shop.v2+json`), in XML or as a text is asked for by that name (`Accept`), and a text or a file is sent under the type the document gives it. A text sent as JSON is in quotes.
  - A header or a query that may be one word only is written in the request, and no input.
  - What the document says nothing about is `Json?` in an answer: a `null` there failed the call, after it had done its work.
  - `Json` that stands for one shape or another says which: ``Of the shape `{ contexts: string[], strict?: boolean } | string[]` ``. An agent had to guess.
  - "This record, or nothing" as Microsoft's documents write it is `Person?`. It was `Json?`, some 8,900 times in the document of Microsoft Graph alone. A rule between fields ("a title or a body") no longer makes `Json` of the whole request.
  - An answer that reaches hundreds of records, each inside another, has types for those near it, and `Json` for what stands deeper.
  - Requests signed for AWS have `aws { … }`; a sign-in that the document names, and no request asks for, is written with a comment; of two addresses, the one on `https://` is taken.
- **A `Number` or a `Bool` may stand in the path of a tool:** `get "/at/{lat}/{lon}"` with `lat: Number`. It had to be a `Text`, and an agent could write any word there.
- **A document whose shapes contain themselves is imported.** `leash tools add` crashed on a list of itself (`Tree: { type: array, items: { $ref: Tree } }`) and never ended on a record that extends itself through one of its own fields; 2.9.0 does both. Such a value is `Json`, or the type it already has. Tried on 17,000 documents made at random: each ends, and `leash check` accepts what is written. It refused, too, a file where two inputs of a request had one name in one place, where one had no name, or where a file stood inside a record.
- **`type Tags from "tags.json"` for a schema that is a list or a map of words or records.** It was refused: *type `Tags` is declared twice*. What is in the list has the name in the singular, `Tag`.
- **A test of a task that may be tried a million times ends.** `on fail { retry 1000000 … }` with a model that fails each time played on for hours; now it stops after 1,000 tries and says what to write, as a `try` and a call did already.
- **A test of an agent that may take a million turns ends** (`max_turns: 1000000`, and a script that never answers): after 1,000 turns it fails and says what to write. It went on until the machine had no memory left. A `max_turns` over four thousand million was read as another number, sometimes 1.
- **Behaviour change: a `repeat until` that only computes ends after 100,000 rounds, not a million, when nothing says how many it may take.** One that never came to an end took some 4 GB of memory before the limit stopped it. If yours needs more, say so: `policy { limit rounds 500000 }`, or `repeat up to 500000 until …`.
- **A test ends though its program goes on for ever.** Under `limit rounds unlimited`, a loop that calls a model or a tool (or a `listen`, or `stages`) and is not over after 10,000 rounds fails the test with what to write. It went on until the machine had no memory left.
- **An id is the same each time a test is played**, in the second and later runs of the test too. `uuid()` began there with the real time, so a program that split work by an id could pass a test once and fail it the next time.
- **Long runs are quicker, and take less memory.** A run keeps about a third less in memory. `repeat up to N until` told each round in words whether or not an agent was there to read them: 100,000 rounds take 9 seconds and took more than 170. In a test, 8,000 rounds of a `race` take 1 second (14 before), of `hold` 0.4 (2.3), of `remember` 0.8 (more than a minute), of a signal that is waited for 4 (12).
- **A web page or an XML Schema in the place of a schema or an OpenAPI document is said to be one.** It was "a schema is an object, and this is none".
- **`headers { "Accept": "…" }` of a tool is sent in the place of the engine's own.** Both were sent. A `post`, `put` or `patch` without a body says `Content-Length: 0`, without which some servers answer 411.
- **An agent is told more of a call that failed:** its HTTP status, and, where nothing could be sent, why: *`send` was not sent: scan.pdf is not there*. It heard only that the call had failed. A program reads the second as the code `not_sent`.
- **A text given where one of a few words is wanted** is answered with what makes it one: `` `let x: Kind = …` ``.
- **gRPC: a word that the `.proto` has no name for**, because the service's own is newer, comes as its number in a text (`"7"`) and goes back as it came. It failed the call, unless the field was `Json`: there it was the number 7 and is now that text.
- **The book shows how to read a list that a service gives page by page**, by a cursor, a token or the address in a `Link` header.
- **`leash resume` on a run that is not paused** says how that run goes on: one whose process was killed is run again with the same `--journal`.
- **`say` in an `on fail`** is answered with what tells a person there, `notify owner "..."`.
- **Three messages of the compiler say where, and why.** A wait with no `timeout` on a line that holds more is pointed at itself, and not at the `parallel` before it. Two questions, tasks or workflows of one name are told why each has its own.
  And `parallel { money { ... } other { ... } }`, or the same in a `race`, is answered with the form Leash has: `parallel money { ... } and other { ... }`.

## 2.9.0 (2026-12-28)

Work that is ended early and put right, worklists for people, money with its currency, links to many other
systems, and fixes for security holes in 2.8.0. Read the next section before you upgrade.

### Upgrading from 2.8.0

**Upgrade if any of these is so**, and until then do as is said. The entries below have each in full.

| In 2.8.0 | Until you upgrade |
|---|---|
| A caller of an `expose`d workflow that takes a file, or whose agents see a caller's text and can see pictures, can have any file of the server read, `.env` included | do not expose such a workflow |
| An agent with a `url:` of another company and no `key:` is asked with your `OPENAI_API_KEY` or `ANTHROPIC_API_KEY`; one that `does: embedding` at a `url:` held in a variable sends its texts and key to `api.openai.com` | name its `key:`, write the address between quotes, and change the key that was sent |
| The judge of an `eval live`, with a `url:` held in a variable, sends what your runs read and gave, with its key, to `api.openai.com` or `api.anthropic.com` (`leash score`, and `leash serve` by itself) | write that address between quotes, and change the key that was sent |
| `limit turns` and `limit money` over a window (`per day`, `per 1m`) let far more through than they say | set a `limit` or a `budget` per run too, and a cap at the provider |
| At a door open to anyone, a stranger makes tenants, each with a fresh `limit` | do not open one in a program with tenants |
| A `gate` of a workflow that `run`s another is asked with the other's names: a shut gate (`require approved`) opens where the workflow it runs has an input or a step called `approved` that says yes | give what a gate reads a name that no workflow under it has |
| `not starter` and `quorum` are passed by giving no name (very likely) | give each person's name (`who`) |
| `DELETE /memory/<name>/<subject>` answers 200 and erases nothing where the subject is written as an address writes it (`ana%40shop.com`, `Jos%C3%A9`) | see that the answer says `"existed": true`; erase with `leash memory . erase <name> <subject> --runs runs`, and again what was asked to be erased this way |
| A service asked over `https://` that hangs up while a large request is being sent to it ends the whole of `leash`, with every run it is playing | have what starts the server start it again: its runs go on |
| The reason of a failed untrusted service reaches agents that can act, as clean text | do not hand a `lost` reason to one |
| A service that says in its answer the key it was sent (`"you sent Bearer …"`) gives that key to the program and the model: only the run's record has `[secret:NAME]` in its place | do not give an agent a tool of such a service |
| An `anthropic` agent with a `temperature`, a `top_p` or, in its `parameters`, a `top_k` fails on every call: Anthropic's API refuses the request (HTTP 400), whatever the model | take the setting out |
| On Windows, an agent that may write files can write the program itself, its `.env` or a run's record, by another of the names Windows gives a file (`main.leash::$DATA`, `MAIN~1.LEA`); and the ids of a server's runs come from the clock | give no agent `write_file`, `edit_file`, `append_file`, `move_file` or `delete_file` there |
| On Windows, two processes can play one run, and `leash cancel` does not reach the one that does: every other process is taken for dead | play the runs of a folder with one process there |
| `leash trace`, and `--trace`, send the reasons of failures (a service's own words among them) and the text of a question about a call, with its inputs, to the collector | send traces only where you would send the runs' records |

**What was begun goes on.** Runs that 2.8.0 left waiting for a person, a signal or a lock, its notes, its lines for a lock and its journals are read
as they are: tried with a server of 2.8.0 that was stopped and one of this version begun on its folder.

**Most programs play as they did.** Of the 56 examples of 2.8.0 whose tests pass with it, 51 pass unchanged with this version, and of the 276 such listings in its book, 273.
What stopped the others, and what else a program may meet:

- *In a program.* `?.` and `??` on what an earlier line shows is there are refused, as they were on what is never `none`: take them out. Names in `use roles { … }` stand
  apart by a comma. A record written with no type, `run answer({ … })`, has the fields of the type it is given for and no other: one more was carried along, unread. A `lost` reason of an untrusted tool is refused where a tool acts on it. An agent asked at an address of its own names its `key:`, where that address wants one.
  The condition of a listener (`on signal order as clerk skip o when …`) is held to the types like any other: ask what may be none before you compare it. A set of the machine's programs (`allow: [...]`) that is given untrusted text
  names those that only read, `reads: [...]`. `+` joins a text to a text and nothing else: `"n=" + 3` is `"n={3}"`.
- *In an agent of Anthropic's.* `temperature`, `top_p` and `top_k` are refused at `leash check` for Claude models from 4.7 on, which take none, and so is `thinking: off` for Claude Opus 5.6 and Sonnet 5.6, which think on every call: each request failed. Older models are sent a `temperature` or a `top_p` again.
- *Words that are the language's now.* `together` where a `{` follows; `seal(…)`, `unseal(…)`, `sign(…)` and `signed(…)` after `let x =`, unless the program has an `fn` of that name; a line `require …` in a type, unless a `:` follows; a type
  `Hop` in a program that reads `received(…).trail`.
- *In a request.* A list of plain values in a query is sent once for each value, `status=open&status=held`, where it was the text `["open","held"]`. An input
  of an `api` tool, or of an MCP server's, with `= none` that is none is left out of what is sent, where it was `null`.
- *In a test.* Say what a tool answers when a scripted task calls it (`tool search returns …`): it was passed over. A call is written with the inputs the tool has. A second answer
  (`then returns …`) or a `judge` line that is never asked for fails the test: take it out. So does a run that fails with no line saying so: `expect failed "…"`. A
  shape the program does not have is asked for again in the same attempt: `expect event output.rejected`, where it was `task.attempt_failed`.
  A test's clock stands still but for its waits and what it says (`later`, `clock`), where a test of one run went by the machine's: what it finds of a limit over time, or of `now()`, was a matter of milliseconds.
- *In an `eval`.* A score that calls a function the program does not have, or gives neither a yes or no nor a number, is refused at `leash check`; it was a miss on every case.
- *In an address.* A password or a key written into a `url:` (`https://ana:word@…`, `?api_key=…`) is refused: keep the address in a variable, or name the key beside it.
- *In an `on fail` for several kinds.* `on fail transient, quota { retry 2 }` tries twice more in all, where it was twice for each kind. So does a section with a `when`. Write a section for each kind where each should have
  its own.
- *In a date.* `.formatted("D MMMM HH:mm")` of a day fails, where it gave `5 March HH:mm`. The hour of a moment is its `.time_in(zone)`.
- *In a `parallel`.* Two of its steps that write one note are refused at `leash check`, and a test fails where two of its branches do, as every real run did: use `+=`, a `hold`, or write it after the block.
- *In a file whose lines end with `\r\n`* (as Git for Windows hands them out). A program with a text over several lines, a skill or a file of knowledge has a new plan, the one it has on Linux. Runs under way finish on the version they began on.
- *In a text.* `{{name}}` is refused: a value stands in a text between single braces, `{name}`. For a brace of the text itself, write `\{`.
- *In the tools of an MCP server.* A tool the program names in `use` that the server does not list fails its task, and `leash tools lock` refuses an input whose type is not the server's.
- *In a loop.* More than `parallel 1000` is refused. `trip 40%` is read as the fifth item ends whether it failed or passed: a loop three of whose first five items failed goes no further, where it went on if the fifth had passed.
- *In a trace.* A failure is told by its kind, its status and its code, and a question about a call by the tool's name. `--trace-words yes` adds the words.
- *In what reads a run's record.* A line `turn.asked` stands before each `agent.turn`, so the lines of a run have other numbers, and a test's count of events is higher.
  Records of 2.8.0 have none and are read as they are.
- *In what a budget counts.* `budget { time: … }` counts the time of the program's own `call`s too, beside that of the agents' turns and tools. A workflow whose calls are long may come to its end sooner.
- *On a machine with a proxy.* `NO_PROXY` holds for every request the engine makes, those to models included, and a proxy variable that is set and empty names none.
- *In a client.* A caller sends a file and never names one. A wrong answer to a question is a `400`, where it was recorded and the question asked again. A tenant nobody
  made is a `404`: make it with `PUT /tenants/{id}`. A program with several workflows and no `main` asks which to begin.
- *In what a model is sent.* A file inside a record that a task reads is shown, where its name alone was; a judge reads its agent's own `system`; a retried task is told what it already did; an answer that is only words, or too long, is
  asked for in other words. Play your `eval`s again before you change a version that people rely on.

### What is new

**A model is seen to be asked, and its answer as it comes.** A run's record told of a model's turn once it had answered. So a call that hung looked like a run that did nothing, a refused
one was in no trace, and a trace told `chat` begun and ended in one moment. Now a line `turn.asked` is written as a model is asked, for a task, a judge, a choice between candidates and a file it hears:

- `leash status` says what a running step waits for (`running  (asked claude-haiku-5-5 12s ago)`), its JSON as `busy`, and the page of a run counts the seconds.
- A trace's `chat` begins when the model is asked. One that was refused, or that the run was killed in, has its span too, with the failure or `leash.open`.
- A program hears it, `on event turn.asked { … }`, and a test counts it, `expect event turn.asked 3 times`.
- `--trace-events pieces` tells a trace of each piece of an answer as the model writes it: its number, its kind and its length, and its words only with
  `--trace-words yes` and in a program that masks no personal data.

**`stop` ends a step inside another branch.** ([Stopping a step in the middle](docs/src/ch11-05-side-by-side.md#stopping-a-step-in-the-middle-of-another-branch).) It ended branches of a `parallel` around it and nothing smaller, so a step in the middle of a sequence
had to be moved to a branch of its own. `stop exam, blood` now names what a step gives, wherever it stands in another branch, or a branch of a `parallel` in there. The step gives `none`, what follows it goes on, and it is
not begun again until the `parallel` has ended. A wait that another branch ends so needs no `timeout`.
`parallel pause { wait 3d }`, one branch with a name, gives any stretch of steps a name that a `stop` can use. A block with a name is ended whole: a loop, a `try`, an `if`.
It reaches a step in another way of a `race` too, and in the other items of a loop with `parallel`: `if price < enough { stop price }` lets every other dealer off, and each item goes on.

**`let x = try { … }`** is read as `x = try { … }` is, like `let x = race { … }` before it.

**Fixed: what waited beside a failure was dropped, not wound up.** 2.8.0 does this too. One branch of a `parallel`, or one item of a loop with `parallel N`, failed while another waited in a workflow of its own, for a person or a signal. That workflow then
ended with no word: its `on cancel` was not played, nor the `undo` that this version adds. What it had booked stayed booked. It is cancelled now, for the reason "one beside it failed". So is one beside a loop that reads an answer as it comes.
- A run that was killed after a call had been sent, and then stopped or cancelled, did not know what that call had done, and did not put it right. It is asked for again under its key, or read from the record, and its `undo` is played.
- That holds for a tool marked `once`. A call of any other is not sent twice: those who decide are told that it may have been done, and `leash test --crash` names the call and the two ways to be sure.

**Work that is given up is put right, and what it only heard is not lost.** ([Undoing what came too late](docs/src/ch10-03-undo.md#undoing-what-came-too-late).) Two outside readers looked at how work ends early, and found eleven faults; a program of theirs showed a twelfth. None is in 2.8.0, which has no
`race`, no `stop` and no `undo`.
- *`undo` may stand in a way of a `race`, in a loop with `first`, and beside a `return`.* It was refused there. What a way that lost had booked is let go of before the steps after the race begin. An `undo` straight in a branch that a `stop` or a `while` ended was not played: it is.
- *An `undo` is let take its time.* One that needed a pause, another try or a lock was given up at once when its workflow had been stopped, or when the time of a `try within` was over. In a test it made the test hang.
- *An `undo` under a lock.* What failed inside a `hold` is undone before the lock is let go of. An `undo` alone that is played later takes the lock again. It wrote a guarded note with no lock.
- *Two `try`s, or two `isolated` loops, in one workflow* each play the `undo`s of their own. The second to fail played none. That was so on `main` since `undo` was added there.
- *A run killed while it undoes* reads its notes as they were left. It read some as they had been before.
- *A signal that was heard for nothing.* ([When it counts as used](docs/src/ch11-05-side-by-side.md#a-signal-that-was-heard-for-nothing).) It came back when a way of a race had taken it in its own steps. Now it does wherever the wait stood
  (in a workflow that was `run`, a loop, a `try`), and however the work was given up: by a `stop`, a time that was over, a `return`, or one beside it that failed.
- *A call that is out* when its way has lost is waited for if an `undo` stands next to it, whatever the tool says of itself. A tool that said neither `acts` nor `once` was taken for one that only reads: it was let go of, and what it had booked stayed booked.
- *Two branches that stop each other at the same moment.* Both could be stopped, and one of them still sent its order: 40 of 400 trial runs. The first to say it goes on now, and the other does nothing more: no fault in 600.
- *A loop that a `stop` names, with a `once` after it.* The `once` was left out without a word, and what it is given had lost its `untrusted` mark. It is played, the mark stays, and `stop r` ends the loop and what its `once` had begun.
- *A loop over a queue that a `stop` names* kept what it had taken until the run ended. It goes back to the queue at once.
- *An `undo` that takes a lock, inside a `hold`,* is held to the order of locks like the steps around it. Two runs could wait for each other for ever.
- *A call that a `stop` names, its `undo` written ahead of it.* `leash analyze` says that this `undo` is not played then, and what to write in its place.
- *`on error`* of a workflow that was stopped was played each time the run was taken up again. It is not played: that workflow did not fail.
- *A loop with `and each signal`* wrote that it waits again every half second for as long as it did, and `leash status` went on showing the wait once the loop had lost its race.
- *`leash analyze`* gives a hint, `late-undo`, where a time limit can cut off a call before its `undo` is reached.
- *A workflow that was stopped in the middle of its last step* ended as if nothing had been said, and what it had booked stayed booked, though nobody was given it. In a trial against a slow
  stand-in service, 10 races of 90 left one. Its `undo` and `on cancel` are played. A hint, `run-undo`, shows where one that ended just before is not covered.

**Fixed: a `try` that goes through a queue found it empty the second time.** Its first try still held the items, so the second did nothing and the workflow ended as if all were done. Work that is given up
gives back what it had taken, and the run goes on: a `try` or a `run` that is tried again or skipped, an item of an `isolated` loop, a way that lost its `race`, a branch that was stopped, a workflow an
agent called. ([What becomes of the items](docs/src/ch12-03-notes.md#taken-not-shared).) They were held until the run ended. In 2.8.0, which has no `try`, that is so of a loop over a queue inside an item of an `isolated`
loop, and of a workflow an agent called that failed.

**Fixed: going back to an item of a loop in a named branch did the others again.** `leash fork … --before "paid[0][1]"` repeated the calls of the items beside it, where the loop stands in a `parallel` with named
branches. They are kept, as in any other loop. 2.8.0 keeps none of what stood beside the step, in any loop.

**Fixed: a run that was to be judged could pass unjudged.** With `judge by expert "…" sample every 10`, a run killed after it was chosen and before the judge had answered counted as judged, and was
taken up as one of the nine that are not. It is judged now. ([Sampling](docs/src/ch06-03-judges.md#sampling).)

**A tool that some tenants do not have.** `optional: all`, or `optional: [open_issue]`, in a set of an MCP server's tools: one the
server does not list is left out of what the agent is offered, where the task would fail. For a server that lists a service's tools
only to the tenants who connected it.

**Leash on Windows.** The whole suite had only been compiled for Windows; it was played as a Windows build, under Wine on Linux, and what it found is mended. It has not been played on a real Windows, nor on a Mac.
- *Two processes, one run.* A process asks the system itself whether another that plays a run is still there, and knows it by when it began. On Windows every other process was taken for dead: two could play one run, and `leash cancel` said that it had
  stopped a run which went on. On a machine whose process numbers come round again, a run is no longer held by a stranger that has the number.
- *Programs.* `npx`, `npm` and others that are scripts there (`npx.cmd`) are found and started, for `command:` and for `allow:`. A program is given the variables that hardly any Windows program runs without (`SYSTEMROOT`, `TEMP`, `APPDATA`…; none holds a key).
  It is stopped with everything it started, and so is all of it when Leash ends, however that ends.
- *Files.* An agent that may write files cannot write the program, its keys or a run's record by another of the names that Windows gives a file (`main.leash::$DATA`, `MAIN~1.LEA`). An argument such as `D:notes.txt` is outside the folder. Nor does a model
  file with a `\` in its name leave the folder of models.
- *Secrets.* The secret that the ids of a server's runs are made from comes from the system's own source of chance. Where there was no `/dev/urandom`, it came from the clock.
- *What was not kept.* Which model a tenant chose, and the plan of the shifts, could not be written. A file that another program has open for a moment is replaced a moment later.
- *One program, one plan.* Git for Windows hands out files whose lines end with `\r\n`. A program with a text over several lines, a skill or a file of knowledge had another plan there than on Linux, and its agents read a `\r` at the end of
  each line. A line break in a text of the program is `\n` now, on every system; `"\r\n"` is written where it is meant, and what a run reads from a file is given as it stands. `leash fmt` leaves a file the line ends it has. `leash fetch` asks git for
  the files as they were committed, since their hash is locked.
- *Names of files.* A file is named with `/` wherever it is said from where one stands (`examples/welcome/main.leash:14`), in reports for other tools too, and a program is given such names. A copy of a package that git marked as read only is
  removed, where half of it stayed.
- *Paths.* `C:\work\main.leash`, where `\\?\C:\work\main.leash` was shown, which editors and `leash mcp` could not use. `"C:\Users\ana"` in a program is answered with the two ways to write it. `~` is the user's folder.
- *Stopping.* Ctrl-C and Ctrl-Break let `leash serve` finish what is under way, a second one stops it at once, and closing its window or shutting the machine down gives it what time the system leaves. They ended it on the spot. `--log json` works there.
  A run begun in the background goes on when its terminal is closed.
- *Ports.* A `port:` of a local model that another program holds is said before the server is started. On Windows two programs may hold one port, and Leash asked a stranger's.
- *On a Mac.* Leash knows what the machine is called, so that two that share a folder of runs do not take each other's.

**A caller turned away can read why.** One whose request was refused before it was read to its end (a head over 16 KiB, a body too large, a server with no connection left) often saw its connection cut and not the `431`, `413` or `503` that
said why. The server now waits up to two seconds for it to have read the answer.

**`leash fmt --check main.leash`** works, beside `leash fmt main.leash --check yes`.

**`return [..]` in an `fn`** is answered with what to write (an `fn` gives the value it ends with), as `return x` was.

**An answer no run can take up is refused.** `POST /runs/{id}/answers` said `recorded` for a run whose version was not kept, or no longer
reads with this engine, and nothing ever came of the answer: it is a `410` now, with the reason, and nothing is written. The caller of an exposed workflow is refused in the same way
(on its route, its page, over MCP and A2A), and is not told the reason, which may quote the program.

**A server with runs on an earlier version always comes up.** A kept version that this engine refuses was read again for each run on
it, before the port was opened: with a large program and a few dozen waiting runs, nothing answered for as long as anyone waited. It is
read once, and the runs on it stay where they are, each said once. A test in it that this engine refuses no longer stops its runs.

**Security: a caller of an exposed workflow could have any file of the server read.** Where an
`expose`d workflow had an input of a file type (`Image`, `Audio`, `Video`, `Document`, `Model3D`, `File`),
or asked its caller for one, a caller could give the path of any file the server can read, its `.env`
included, and the agent was shown it. A text that named a picture was read the same way. **2.8.0 and the
versions before it have this hole: until you run a version that has this fix, do not expose a workflow
that takes a file, nor one whose agents are shown a caller's text and can see pictures.** Now:

- A caller **sends** a file, `{"name": "receipt.png", "data": "<base64>"}`, over HTTP, the socket, MCP and
  A2A, or from the workflow's page, and names none. **This changes what a client sends**: a path is a `400`.
  An `https://` address is taken as before. A webhook gives an address, never a path.
- What a run gives is fetched at an address of its own (`files`, `GET /sdr/runs/{id}/files/{name}`), where the
  result had a path of the server. `files: "reports"` in the `expose` names other folders callers may be given from.
- An agent that hands in a file which is neither the program's nor one it was given is refused, and told so.
- `leash serve` shows a model no file from outside the program's folder, whatever names it.
  `LEASH_FILES=/srv/plans` lets it read from other folders.
- A `remote` agent is sent files, and what it makes comes back: neither side needs the other's disk.

**Security: texts and keys sent to the wrong place, and an address written down.** All are in 2.8.0.
- An agent with a `url:` of its own and no `key:` was asked with `OPENAI_API_KEY` or `ANTHROPIC_API_KEY`, where the machine has one:
  the key of one company was sent to the server of another. It is sent to that company's own address only (and to `ANTHROPIC_BASE_URL`).
  **An agent asked anywhere else names its key now** (`key: GATEWAY_KEY`, or `key: OPENAI_API_KEY` where that is meant). If you
  have an agent whose `url:` is another company's and that names no key, change the key it was sent.
- An agent that `does: embedding` and whose `url:` is a variable (`url: EMBED_URL`) sent its texts and its key to `api.openai.com`, and not to the server
  the variable names. If you have one, change its key. Agents that write, and an address between quotes, were not concerned.
- The judge of an `eval live` whose `url:` is a variable was asked at its maker's address, not at the one the variable holds: what finished runs had read and given went to
  `api.openai.com` or `api.anthropic.com`, with the key the program names for the other address. `leash score` does it, and `leash serve` for every run that ends; so did `leash test --holes ask`
  and `leash learn --judge`. No verdict came back, and the run counted as scored. Every request of an agent goes where its program says now, or nowhere where the variable is not set. A judge that does not answer is said, with
  the reason, and `leash score` ends with 1; the run is scored the next time. `leash scores` holds a criterion of which no judge said anything as not held.
- A key that is part of an address held in a variable (a Telegram bot's, a chat's webhook) was written in the journal and in
  what people are told when a call to it was refused. It is written nowhere now.

**Security: the reason of a failure passed as the program's own words.** A tool marked `untrusted` that fails says why in words of the service it
asked. `isolated as lost` handed them on as clean text, so that an agent with tools that act could be shown them. **2.8.0 has this
too.** They are untrusted now: **a program that gives a `lost` reason to a tool that acts, or to a task with one, is refused** until it says
what it does about it (a choice type, `.vouch("…")`, an approval).

**Security: a key said back, words in a trace, and an address that climbs out of its folder.**
- A service that says in its answer what it was sent gave the program its own key back, and with it the model and the terminal (in 2.8.0 too). What opened a tool's
  own service is cut out of its answer now, `[secret:SHOP_KEY]`, before the program has it: its `key:`, its password, the tokens of its sign-in, a header that holds a key and
  a secret given to the run.
- A key was looked for as it is, and not as an address, JSON or a page writes it (in 2.8.0 too): one with a `+`, a `/` or a `"` in it, that a service said back as `%2B`, `\/` or `&quot;`, stood
  readable in the run's record and in what the model was shown. It is found however it is written.
- A trace carried the words of a failure and of a question about a call without being asked for them (in 2.8.0 too): the name and the address of a customer could stand in either. Without `--trace-words yes` they
  are a kind, a status, a code and a tool's name; with it, what the policy masks for an agent is masked in the whole of the trace.
- `egress allow ["https://api.crm.example/orders/"]` holds an address that comes with a call to a part of a service: its scheme, host, port and the beginning of its path, as a server reads it.
  A `require to.starts_with("https://api.crm.example/orders/")` lets `/orders/../customers/1` through, and a redirect; the list lets neither. `hosts:` of an `api` takes the same.
  ([Protecting data](docs/src/ch08-03-data.md#where-the-engine-may-go-egress))

**Security: tenants that strangers made, and words sent on that nobody meant to send.**
- **At a door that is open to anyone, a stranger could make tenants** (`/tenants/<any name>/hello`): each had a folder of its own and a fresh count of the door's
  `limit`, so the limit held nobody. **2.8.0 has this.** A name that is no tenant's is a `404` now. A tenant is known by its profile file, a key set for
  it, the claim of a sign-in, or the server's own token: **make one with `PUT /tenants/{id}`** where a program keeps no profiles in files.
- **A run that went on after a pause worked with `[secret:NAME]` in place of the words that a key's value stood in**: a message or an address sent after an approval
  could hold these words. **2.8.0 has this.** The run has the value back, from the key that the machine has now, and stops to say so where there is none.
- A tenant's own key that a service repeated in its answer could be written on the journal from a `parallel` branch.
- Where an agent uses a workflow as a tool, and a service that this workflow asked refused, the agent read the service's words. It is told which tool failed, and
  the status. The same holds for an MCP server's refusal of a request. What an MCP tool itself answers with `isError` is its answer, and is read.
- An input that the program gives a tool by itself (`tools: [refund(customer: order.customer)]`) could be read by the agent in what it was told of its earlier calls.

**A task may go from one agent to another, and agents may talk.** Who should go on is sometimes known only once the work has begun: a customer writes to the front desk, and what
they want is a refund ([Agents that work together](docs/src/ch08-05-together.md)).

- `handoffs: [billing, tech] up to 4` in a task: whoever has it may give it to one of these, who goes on in the same conversation, with its own system text and its own tools. Whoever has the task at the end hands in
  the result, held to every `ensure`. It counts as no failure and as no attempt; a run that stops in between goes on with whoever had it, and makes no call twice.
- `speakers: [writer, critic] up to 6`: the task's agent leads a talk. It gives the floor to one of them, who reads all that was said and answers in words; only the leader hands in the result.
- People take part in a talk: `speakers: [ecology, resident(case.for)] up to 10 led by mayor timeout 2d`. A role among the speakers is a person, who reads the talk and answers in words or lets it pass; `led by` a role lets a person
  say who speaks next, and the task's agent hands in the result. Who does not answer in time is not waited for.
- An agent may bring its own `tools: [refund]` and `knows: [tariffs top 3]` to every task it does. The rules on untrusted text and on private data see the tools of every agent a task may come to.
- `work(reply).by` is who handed in, so the next message of a customer can go to whoever answered the last one. `work(reply).log` is the whole talk, with what `leash tell` said to it.
- In a test, `task reply hands over to billing "why" then calls refund(...) then returns "..."`, and `then says "..."` for a speaker. `leash explain` shows what each of them is sent, and a recorded run becomes a test with them.

**An agent whose service is down is left alone.** `rest: 10m after 5 failures` in an agent counts the failures of its service over all the runs. Then its tasks go to their `escalate to` at once, with no request made, until one
task has tried it again after ten minutes ([Kinds of failure](docs/src/ch10-02-kinds.md)).

**Questions to people.**

- `timeout 2d then skip` goes on with `none` where nobody answered, for a question that gives a `T?`.
- `access { answer finalise: [director] }` says who may answer one question, apart from whom it is put to: a clerk takes it and prepares it, a director answers.
- `worked(team, of: "claim.paid", within: 90d)` counts one step, and the last ninety days. `failed` is what was declined, or closed as `blocked`. The list may be of agents, counted by their tasks.

**What a check's tool said can be told to the agent.** `ensure check run_shell(script: script).trim == "2000" else "it prints the sum. It printed: {answered}"`: an agent held
to a command was told that it had failed, and not what it printed. `answered` is what the tool answered, or why it failed, and is told only where the program says it: it may not be the agent's to read.
An untrusted tool's is refused for an agent that can act ([What the tool of a check said](docs/src/ch06-02-ensure.md#what-the-tool-of-a-check-said-answered)).

**A file inside a record is shown to the model.** `reads: [claim]`, where `claim.photo` is an `Image`, gave the model the name of the file and not the picture, and said nothing of it. **2.8.0 has this**: an agent that
judged such a photo did not see it. Every file of a record, a list of records or a map is shown now, each once. That costs the tokens of the pictures; a record with a recording is refused for a model that takes none, with what to do.

**Smaller things.**

- Editors read `18.50 EUR` as one amount, in a condition and between parentheses too.
- The reason of a failed `ensure` in a workflow, where its `else` words read untrusted text, is untrusted too.
- A mistake in a test is shown on its own line, and not where the test begins. A tool the engine brings and the program does not import is said to be one: `use tools { run_shell }`.
- `once by bill.number` names a field of a record the tool takes.
- A judge may be shown what the task looked up, `with [handbook]`, and any value: a list of records passed `leash check` and failed every time.
- `expect emitted closed("till 3")` is for a signal that is a text, and `expect !begun other` sees a workflow that was played by `run`.
- `let before = <metric>` read after a wait gave the metric as it was then, and not as it was when the line was played.
- `xs.count(x => x.bad)` was refused as untrusted text, where `xs.filter(x => x.bad).len` was not. A number may stand before `=>`: `"regular" if sum < 100 EUR => 2`.
- `.slice(0, 7)` passed `leash check` and failed each run: places are counted from 1, and the compiler says so.
- `leash check` warns of an `on fail` that nothing in its workflow would play, as for a refusal by a person.

**A limit on an agent's turns or money over a window did not hold.** `limit turns 60 per 1m`, and `limit money "5.00" USD per hour for writer`, count each turn on the board,
under the run's name and the place of the step. That was cut to 24 letters, of which the run's name takes most: the turns of a loop, or of one task, were counted as one.
With a limit of 2 turns a day a run of 2.8.0 took 12, and with one of 3 dollars it spent 12. **2.8.0 has this.** Each turn is counted now. Limits on calls
(`limit tool_call`, `limit total`), those of one run, `budget`, and `limit money … per day` for the whole program were not concerned. What a limit refuses is said in amounts (`3.00 USD`).

**Several steps are one piece of work: `receipt = try { … } on fail transient { retry 2 backoff 5s } on fail { skip }`.** What is reserved and then paid for was two calls, each with its
own policy. When a step of a `try` fails, what this try did is put right by its `undo`s, and all of it is played again, or gone on without. ([Several steps that are one piece of
work](docs/src/ch10-01-on-fail.md#several-steps-that-are-one-piece-of-work-try))
- `run order(sku) -> r { on fail … }` takes the same policy for a whole workflow, where it took `skip` alone.
- A payment that failed is sent again under the same `Idempotency-Key`; what is `once` and was answered is not done anew. `leash check` warns of a call that each try would do again.
- **A failure is a value**: `work(receipt).failure`, a `Failure` with its `kind`, `reason`, `status`, `code`, `tool` and `step`; `isolated as lost with failure`; `failure_code` in an `on fail`.
- **A program says its own**: `fail "no lamp left" as validation code "out_of_stock"`, and `fail work(r).failure ?? …` hands one on as it was.

**A loop takes only the items it can do: `for j in jobs.ready where j.kind == "letter" limit 50`.** ([Only some of them](docs/src/ch12-03-notes.md#only-some-of-them-where)) The others
keep their place and their attempts. `on ready jobs as clerk skip j when j.kind != "letter"` begins no run for them.

**Work that is worth nothing later: `add rides r expires in 10m else emit unserved(r)`.** ([Until when](docs/src/ch12-03-notes.md#until-when-expires)) An item nobody has in hand by then is closed, and
nobody takes it. `queue rides: Ride by id expires in 2h to missed` says it of all its items, and where they go.

**A policy said once: `failures patient { on fail transient { … } on fail { … } }`, and `on fail as patient` wherever it holds.** ([The same policy in several
places](docs/src/ch10-01-on-fail.md#the-same-policy-in-several-places-failures))
- `retry for 1h backoff 1m` goes on for an hour and no longer. `backoff 2s plus 5s` waits five seconds longer each time, and `jitter 1s to 5s` adds a part between the two.

**Programs hear each other's events in the format others use: `webhook "/events" from cloudevents key EVENTS_KEY as robot { … }`, and `events shop { url: EVENTS_URL  source: "https://shop.example"  send order_placed as "com.example.order.placed" }`.**
([Events between programs](docs/src/ch15-02-serving.md#events-between-programs-cloudevents)) [CloudEvents](https://cloudevents.io) 1.0 over HTTP is what Knative, EventBridge, Event Grid and the bridges of most
brokers speak. They are heard whole, by their headers, or several at once. What runs say is sent from their journals, at least once and in order, and waits while the other side is down. Seven of the seventeenth round's readers' lines
came down to an envelope written by hand.

**A run that several signals begin.** `on signal order_placed and order_paid where p.order == o.id within 3d as warehouse` begins one run once both have come, in either order, and
gives it both ([A run that several signals begin](docs/src/ch11-01-signals.md#a-run-that-several-signals-begin-and)).

**Part of a queue cleared, and signals taken back.** `leash carried . jobs drop --where 'kind == "old"'` drops each item that is so, and
`leash signals . paid` lists the signals that are kept for runs under way; `leash signals . drop paid A2` takes one back ([What a signal says of
itself](docs/src/ch11-01-signals.md#what-a-signal-says-of-itself)). The server does the same: `DELETE /carried/jobs?where=…`, `GET /signals`, `DELETE /signals/paid/A2`.

**A type says what its values hold to: `type Booking { guests: Int  require guests >= 1 && guests <= 12 else "a table is for 1 to 12" }`.** ([What every value holds
to](docs/src/ch03-02-types.md#what-every-value-holds-to)) An input that breaks it is refused before a run begins, a model's answer goes back to it with the reason, and a value the program
makes fails there. `leash check` refuses one written out that can never hold. The rules go with the type to another program of the workspace.

**A type that is another held to more: `type Percent = Int { require it <= 100 else "at most 100" }`.** ([What every value holds to](docs/src/ch03-02-types.md#what-every-value-holds-to))
After `=` stands the type its values are, and `it` is the value. A `Percent` is an `Int` in everything the program does with it, and is held to its condition wherever
a value is said to be one: an input, a field, a `let` with a type, what a task, a tool or an `fn` gives.

- It may be of any type but a file, an agent or an approval: a `Text` with a form, a `List<Sku>` with something in it, a map, a tuple, a record.
- A model that hands in a wrong one is given the reason and tries again, so its task needs no `ensure`.

**A field may have any name, in quotes: `"first-name": Text`.** ([Names that are none here](docs/src/ch03-02-types.md#names-that-are-none-here))
It is written so in the type, in a value (`Person { "first-name": "Ana" }`) and where it is read (`p."first-name"`). In a `require`, `it` is the whole of the value.

**A type kept in a JSON Schema: `type Order from "schemas/order.json"`.** ([A type that others read too](docs/src/ch03-02-types.md#a-type-that-others-read-too)) The fields, what is said of each, and a `require` for each
bound, length and pattern are read from the file, in JSON or YAML, with the files it refers to beside it. `leash doc` shows what was read, and `leash analyze` says what a type cannot hold a value to.
A value is held to the `format` of a text (`date`, `email`, `uri`, `uuid` and others), to what the schema says of its fields together (`if`, `not`, `dependentRequired`, `minProperties`), and to `additionalProperties: false`.
A record in several forms (`oneOf`, `anyOf`) is one type with the fields of all of them, held to which of them go together. A short schema may stand in the program itself: `type Payment from r"""…"""`.
Besides, every value is checked against the schema itself, whole (`patternProperties`, `prefixItems`, `contains`, a look-ahead in a pattern, `$dynamicRef`; drafts 4 to 2020-12), and a schema of a list, a map, a number or a text gives a type that is one.

**`require no other field` in a type.** ([SPEC §4](SPEC.md#4-workflow-and-task)) A value from outside with a field its type does not have is refused, with the name of the field and the one that was likely meant. Without it such a field is let through, as before.

**Where a signal has been: `received(order).trail`.** ([Where a signal has been](docs/src/ch11-01-signals.md#where-a-signal-has-been-trail)) Every signal and queue item that led to this one, by name, id,
workflow, run and moment, and what each came after. The engine keeps it through signals, waits, queues, `spawn`, runs by name, workflows used as tools, `begin again`, and from member to member of a
workspace: no program passes it on, and none can forget to. `received(job)` works for the item of a loop over `jobs.ready` too: who put it there, when, and by which way it came.

**What Leash keeps, it puts back: `undo` alone.** ([`undo` alone](docs/src/ch10-03-undo.md#what-leash-keeps-it-puts-back-undo-alone)) Under a `note`, a `remember`, an `add` or a `together`,
`undo` with no block puts back what that step changed, when the workflow, a try or an item of an `isolated` loop fails, or the run is stopped or
[replaced by another](docs/src/ch15-01-runs.md#the-same-case-again---instead). So a `try` that is played three times counts once. What `+=` added is taken out again, what `=` wrote over
stands there again, and an item that was added leaves its queue. What somebody else changed since stays as it is, and is said.

**It goes on from one program to the next: `trail: shared`.** ([From one program to the next](docs/src/ch15-02-serving.md#from-one-program-to-the-next-trail-shared)) In an `events` block, each event says where its signal has been, over HTTP
or a message broker, and what the block hears goes on from there; in a `webhook … from cloudevents`, what comes does. Every line has the `source` of the program it is of, and one that comes of two events has both their histories.
A program that is not in Leash reads it as JSON and adds a line of its own. Where nothing says so, an event tells nobody of it.
A data rule may name an `events` block, `deny emails to tool shop.*`: the rules held for events before, but a program with no other tool could not write one.

**A service that is down is left alone by every run: `api shop { rest: 10m after 5 failures … }`.** ([The service of a tool](docs/src/ch10-02-kinds.md#the-service-of-a-tool)) After that many failed calls in a row, over
all the runs, no tool of the `api` (or of the set of `tools`) is called for so long: a `call` fails at once, an agent is told and goes on without, and one call tries the service when the time is over. It was there for an agent's
model only.

**A check that could not be made says so.** Where the tool of an `ensure check …` was not there, the agent was told that its result was wrong. It is told now that this is not known, and why.

**Text only you can read, or only you wrote: `let sealed = seal(text, key: BOX_KEY)`, `unseal`, `sign`, `signed`.** ([Text that only you can read](docs/src/ch12-04-locks.md#text-that-only-you-can-read-or-only-you-wrote)) Sealed
text is a JWE (`A256GCM`) and a mark is HMAC-SHA256, or the signature of a private key, so programs in other languages read both. A step names the variable; no key is on a record, in an error or in a test. `key: [NEW_KEY, OLD_KEY]` reads
with either while one is changed for the other. `seal(…)`, `unseal(…)`, `sign(…)` and `signed(…)` after `let x =` are the language's now, unless the program has an `fn` of that name.

**A program says what it is: `program shop.orders { version: "1.4.0"  title: "Orders"  tags: ["eu"]  metadata: { team: "payments" } }`.** ([What a program says it is](docs/src/ch15-03-versions.md#what-a-program-says-it-is)) A workflow
has a `version:`, `tags:` and `metadata:` of its own, a task `metadata:`. A run keeps them (`leash runs --tag eu`, `GET /runs?tag=eu`), its trace has them as attributes, and OpenAPI, A2A and MCP say the version. None of it is in the plan.
- `metadata` holds lists, maps, and numbers that are not whole. A `call` and a `run` say `metadata:` as well.
- A tag may have a key, `tags: { region: "eu" }`: `leash runs --tag region=eu`, or `--tag region`.
- `leash: "2.8"` says which Leash it is written for; an earlier one refuses it in one line.
- `let me = this_run()` reads all of it in a run, with the run's id, workflow and start.

**Several kinds of signal, one after the other, until it is over: `chart = listen timeout 30d quiet 12h { on temperature -> t { … }  on pulse -> p { … }  until signal discharged -> d }`.** ([listen](docs/src/ch11-02-waiting.md#hearing-several-signals-until-it-is-over-listen))
Each signal is taken in the order it came, whatever its kind, and what its steps yield makes a list. It is over with a signal, a condition over what was heard (`until chart.len >= 100`), a time, or a silence.

**A run goes between steps that have a name, forwards or back: `text = stages at most 9 { draft(notes: Text = "") { … go to review(text: text) }  review(text: Text) { … } }`.** ([Going from one state to another](docs/src/ch11-02-waiting.md#going-from-one-state-to-another-stages))
A state machine, or a graph, is written as it is drawn. Each stage says what it takes and each `go to` gives it, so the compiler refuses an arrow that leads nowhere or forgets something, a stage no arrow
leads to, and a circle with no way out. The coverage of the tests names the stages none of them came to.

**Steps before and after each step of a kind, written once: `around call when step.name == "shop.reserve" { run entered("asked: {step.given}")  proceed  run entered("done: {step.output}") }`.** ([Steps around each step](docs/src/ch10-01-on-fail.md#steps-around-each-step-around))
In a workflow, or at the top for the whole program. The hooks there were tell of a step and change nothing; these are steps, which can hold it back, ask somebody, write in another system, and are in the plan, the costs and the journal like the rest.
`when` may ask of what a step is given (`when step.name == "shop.pay" && step.given.amount > 100`) and of the workflow's inputs: that is asked in the run. A `let`, an `if`, a `match` and a `fail` are steps it stands around too.

**Signals that belong together, inside a run: `wait for signal order and payment where p.order == o.id timeout 3d -> o, p`.** ([Two signals that belong together](docs/src/ch11-02-waiting.md#two-signals-that-belong-together))
One of each, whichever comes first, and all of them or none. Only a run's beginning could ask for that before (`on signal order and payment where …`).

**A batch that begins once there is enough: `on signal sold as shop gather 1d until sales.len >= 100`.** ([until](docs/src/ch11-02-waiting.md#enough-before-the-time-is-over-until)) The condition reads the list. Where it never holds, the window ends as before.

**`schedule after 10m`, and schedules in seconds.** `schedule after 10m as robot` begins a run ten minutes after the last one has ended, however long that one
took; `schedule every 10s as robot` is allowed now, where a minute was the least ([Starting on the clock](docs/src/ch11-03-watchers.md#starting-on-the-clock-schedule)).

**All of it, or none: `together { close orders o done  note shop.left -= o.count  add parcels p  emit packed(o) }`.** ([together](docs/src/ch12-03-notes.md#all-of-it-or-none-together)) What
the steps of the block write is one change: no other run sees half of it, and where one step is refused nothing is kept and no signal goes out. A run that stops right after the change says the signals when it goes on.
A tool, an agent or a person cannot stand in it: the compiler says so. `together` is a word of the language now where `{` follows it.

**A signal says more than its value: `emit order_placed(o) { id: o.id  subject: "orders/{o.id}"  attributes: Map { "region": "eu" }  expires: 30m }`.** ([What a signal says of
itself](docs/src/ch11-01-signals.md#what-a-signal-says-of-itself)) Two runs that say one `id` say one event. After it expires nobody hears it. Whoever hears it reads the rest with `received(o)`, in the `where` of a wait
and in `skip o when` too. `leash emit` takes `--subject`, `--source`, `--time` and `--expires`, and so does the body of `POST /signals`. A test says what a signal that begins a run holds: `run ship from
signal order_placed(Order { … }) { id: "A7" }`.

**A program of the machine, and a script, is given its input and read whole: `call jq(args: [".id"], stdin: doc) -> id: Text`.** ([Programs of the machine](docs/src/ch08-01-declaring.md#programs-of-the-machine))
- `stdin: Text` and `env: Map { "FORMAT": "short" }`, for the programs a set lists with `allow` and for `run_shell`, `run_python` and `run_js`, which take `args: [...]` too.
  The program gives them, in a `call` or in `tools: [jq(stdin: doc)]`; an agent never writes them. `start_process` takes `env` as well.
- `-> r: ProcessReply` reads all that came back, `code`, `output` and `errors`, however it ended: a bad ending is then an answer to go on from, and not a failure.
- **Security: a listed program acts.** Text marked `untrusted` could be given to a program of `allow: [...]`, and what the program printed of it was read as the program's own words.
  Such a program is now taken to act, as a script on the program's files is, unless its set says `reads: [jq]`; and what a program or a script prints is as untrusted as what it was given.
  Where a program of yours is refused for it, say which of the programs it lists only read.
- An MCP server started with `command:` that stopped reading ended the engine when it was spoken to again, with every run it was playing and with nothing said (2.8.0 too). That is a failure of the one call.
- `leash test --from` tells the calls of a program apart by their arguments: `tool sh when args == ["-c", "ls"] returns …`.

**A schema, a service's document, a prompt or a script can stay at its address.** ([Documents kept at an address](docs/src/ch13-04-documents.md))
`type Order from "https://…/order.json#/$defs/Order"`, `openapi: "https://…"`, `proto: "https://…"` and `import "https://…" as tone(who: Text)` name it there. `leash fetch` reads
it, and what it names in turn, and writes a sha256 of each in `packages.lock`; every other command reads what was fetched, and never the network. One that changed at its server is refused until
`leash fetch --update yes`, and a run goes on with what it began with. `leash fetch --key HOST=VARIABLE` sends a key to that host alone.
`f(xs[0])` is told that an item is `xs.at(1)`; it was said to take two values, for commas may be left out.

**An `api` can have a host that differs from call to call, and still a key.** ([A host that differs from call to call](docs/src/ch08-01-declaring.md#a-host-that-differs-from-call-to-call))
`url: "https://{shop}.shops.example/v1"` is filled in with an input of the tool, one word of letters, digits and `-`. `hosts: ["*.partner.example"]` says at which hosts the
addresses may be that come with the calls (`post "{to}"`), and such an `api` can hold a `key`, which it could not. The key goes to those hosts alone, by no redirect, and the program says to which: an agent
is not told of the input and an untrusted text is refused there, unless every host is written out. One host that is down does not set the tool aside for the others.
Names that end with `.localhost` are this machine, and are asked of no name server: 2.8.0 let a key go to one in the clear, and went wherever the network said it was.

**Programs run in a container: `tools box { image: "python:3.13"  allow: [python3, sh]  root: "work" }`.** ([In a container](docs/src/ch08-01-declaring.md#in-a-container))
A program of the machine could do whatever the engine can. With an `image`, `docker`, `podman` or `nerdctl` runs it: it sees `root` and the `volumes` that are named, reaches nobody unless
`network` says so, and is gone at its `timeout`, with its container. `tools pandoc { image: "pandoc/core:3.5" }` makes the one program of an image a tool. `container: per run` keeps one for the
whole run, stopped while the run waits. A run whose engine died waits for the container that was at work, and does not run the program a second time. `cleanup`, `ports`, `pull`, `memory`,
and `options` for the rest. Tried on Linux with Docker and Podman.

**An `api` signs in as its service wants: `basic { user: …  password: … }`, `digest { … }`, and more of `oauth`.** There was a key, or OAuth with a
secret or a refresh token. Now ([A service that wants more than a key](docs/src/ch08-01-declaring.md#a-service-that-wants-more-than-a-key)):
- **A name and a password**, sent (`basic`, for tool servers too) or proved with every request and never sent (`digest`).
- **OAuth in more names than the program's**: with somebody's name and password, for a token in place of one that is held (`subject: THEIR_TOKEN as jwt  actor: …`), or with a
  signed statement (`signs: PRIVATE_KEY  grant: assertion`), as an account of a service at Google does.
- **A client that signs who it is** (`signs: PRIVATE_KEY  kid: "…"`, or `secret_in: signature`), and one whose secret goes one way only (`secret_in: header`, `form`).
- **`issuer: "https://login.example.com"`** in place of `token:`: the place says where its sign-in is, and the policy's `egress` holds what it says. `audience: "…"` says which service the token is for.

**A program reads a workbook: `Client.from_csv(sheet("clients.xlsx", "Clients"))`**, `.xlsx` and `.ods`, each cell in its own column and by what it holds: a day is `2026-03-14`.
`sheets(path)` names its sheets, and `read(path)` gives the one of a workbook that has no other. ([Files of the program](docs/src/std/functions.md#files-of-the-program))
- **A spreadsheet shown to a model had its cells moved**: an empty cell was left out, so what followed stood under the wrong heading, and a day was a number (`46095`). **2.8.0 has this**: an agent
  that reads workbooks may have read them wrong. They are read as above now, each sheet under its name.
- **CSV as it is written in most of Europe is read**: semicolons or tabs between the fields, `12,50` as a `Number`. All of a row was one field.
- `read_as("clients.csv", "windows-1252")` reads a file in other letters than UTF-8, and `read` says so where it meets one.
- An office file that unpacks to more than 200 MB is refused, before it fills the memory of a server that was sent it.

**A refresh token that a service replaces at each use is kept for the next run** (`oauth { … refresh: BANK_REFRESH }`), in `.signins.json`, for the server's user alone. The
second run was refused before, and somebody had to sign in again.

**`key: SHOP_KEY per tenant` is written in an `api` too**, and not only on the `tools` of an MCP server.

An input that is `none` is left out of a query: it was sent as the word "none". `x.at("id")` is read again after `if x.at("id") == none { … }`: the run stopped with
"`.at` needs a list". `expect … told` that fails says where the agent did read the words, where it did.

**A workflow can know who is calling: `expose "/orders" as customer { signed_in: "https://login.example.com" for "orders-api"  claims: { person: "sub" } }`.**
- The endpoint, the `route` or the MCP tool takes the token that a person got where they signed in (Auth0, Entra ID, Okta, Keycloak, Cognito, Google: any
  OpenID Connect or OAuth place that publishes its keys), and checks its signature, whom it is from, whom it is for and until when it is good.
- `claims` fills inputs from it. The caller cannot give these, and no card shows them: a workflow that reads the orders of `person` reads nobody else's.
- A run is there for the person who began it. `limit` and `Idempotency-Key` are each person's, and the journal has who began a run and who answered it.
- `tenant "org_id"` holds a token to its own tenant's address. An assistant with no token is told where its person signs in (RFC 9728).

**A page can sign people in: `signed_in: LOGIN_URL for "orders-api"  page: yes { client: PAGE_CLIENT  secret: PAGE_SECRET }`.**
- Whoever opens the workflow's page is sent to sign in with their company's account and comes back to where they were: no application of your own is
  needed. `page: chat` does it too. What the page calls is then that person's: their inputs from `claims`, their runs, their `limit`.
- It is OpenID Connect's code flow, with PKCE. No script of the page can read the session, another site's page cannot use it, and *Sign out* ends it on the server.
  `lasts: 8h` says how long it is good for. `leash serve` prints the address to register as the one people come back to.

**A caller reads an answer while it is written: `expose "/desk" as client { … streams: [answer] }`.**
- The words of the tasks it names are sent as they come: as server-sent events, over the socket, over A2A as an artifact
  that grows, and on the workflow's own page (`page: yes`). A result that is a record is sent as far as it has come (`partial`).
- An answer that its checks refuse is taken back (`taken_back`), and the next one begins anew. What a model thinks, the tools
  it calls and the tasks that are not named are never sent.
- `POST /desk` with `Accept: text/event-stream` begins the run and is answered with its events: one request, not two.
- A page of an allowed origin may send headers of its own to an endpoint.

**A chat page written for AG-UI talks to a workflow: `expose "/chat" as guest { … ag_ui: yes }`.** CopilotKit, and any front end that speaks the
[Agent User Interaction protocol](https://docs.ag-ui.com), is given the endpoint's address. What the person writes, what was said before and the page's state
are the workflow's inputs; the words of the tasks in `streams` are the messages, `show` is the state, and an `ask` is a question the page draws, or a tool of the page's
that it calls. Tried with the protocol's own client, `@ag-ui/client` 1.0.7.

**A refused answer is mended where it was handed in: `on fail { retry 2 in place … }`.** The next attempt was always a new conversation, told what
was refused; an agent that had read six files read them again to correct one line. With `in place` it is told why as the answer to what it handed in, with all that its
tools answered still before it. It is an attempt all the same, and `escalate to` still gives another agent a clean start. Without the two words nothing changes.

**An agent's earlier calls go back to it as calls.** With `calls` in a `session`, what the agent had looked up for a turn was told to the model as lines of text on the
person's side. Claude and OpenAI models are sent them as the tool calls they were, each with its answer. In `work(t).called` and in what the session keeps, the
answer of a tool now stands between quotes (`answered "40"`). **A test that looks for it as it was must be changed.**

**A service that takes the fields of a form: `post "/payment_intents" as form "…"`**, for Stripe, Twilio and those like them. What is inside another value is `metadata[order]=A-1`; a list
is its name once for each, or, with `as form[]`, `tags[]=a`. `{+path}` keeps the slashes of a path in an `api` too (`get "/repos/{repo}/contents/{+path}"`).

**A rhythm that somebody chose: `begun.next_cron("0 9 1 * *", "Europe/Paris")`** is the next moment that a cron lets through, and `.is_cron` says whether a text is one. A
`schedule` is written in the program; this one may be kept for each person.

**The `label:` of a task is what the page of a run calls it**, and it is on the step in `leash status --format json` and `GET /runs/{id}`.

**Webhooks of GitLab and Telegram: `webhook "/bot" from telegram key TG_SECRET as robot { on "message" u: Update … }`**, and `from token "X-Acme-Token"` for any service that signs nothing and
sends its key in a header. `oauth` takes a client with no `secret:`, for a `refresh:` token that a public client was given.

**A server asks only for the keys that something in the program uses.** `leash serve` did not begin while a key was missing, though no workflow named the agent or the `api` it was for;
`leash run` asked for the key of an `api` that only another workflow calls.

**The next in line for a lock is let in at once**, and not when it next looks: sixty runs that take turns at one lock are through in 2 seconds where it took nearly 7.
However many wait: three hundred runs begun at once, each to call a service in its turn, five a second, made 91 calls in 91 seconds, and make all 300 in 62. What a thousand
do to the board at once is written together, and what one of them asks costs the board milliseconds.

**So many calls a second: `limit tool_call shop.find to 5 per sliding 1s else wait`.** A sliding window may be as short as a second. Those that wait are served in the order they
came, each at a moment of its own, a little further apart than the window asks (a twentieth): a thousand runs begun at once make their thousand calls in 209 seconds, five at the
most in any second. A window that is a slice of the clock (`per 1h`) stays a minute or more.

**An agent is offered every tool of an MCP server: `use: all` in the set, `tools: [notion.*]` in the task.** The server is asked for its
list as a run begins, and the run keeps it. The policy holds each tool by its name, and a run does not begin where the policy names one
that the server no longer lists. With a `tools.lock`, a tool added since is offered to nobody until a person has read it. `reads:`,
`untrusted:` and `once:` take `all`. `books.*` offers a set that names its tools whole, too.

**MCP as it was first spoken over HTTP (2024-11-05, "HTTP + SSE"), both ways.** It was the one thing that the readers of the tenth and the eleventh round had called not possible. A client whose settings ask for an SSE address is given
`/mcp/sse`, beside `/mcp`: the same tools, keys and limits. A `tools` set whose `url:` is the SSE address of an older server is called there, on one stream a run; an address that its stream
names on another server is not followed, and no key goes there. Tried against the official Python library, both ways.

**A failure in a `parallel` loop stops the other items' later steps.** A loop that is not `isolated` failed as a whole when one item failed, but the items under way went on to their
end: one could still pay after the loop had failed. They stop now as the branches of a `parallel` do: a wait, a question or a model's answer ends there, a call under way is let finish, and
no later step of theirs begins.

**Work given to people.** A question went to a role, and a queue was worked by agents. Now ([Work given to people](docs/src/ch11-08-people.md)):
- **A question is for a person, or for anyone but some**: `ask clerk(case.handler) -> filed: …`, `ask clerk(not work(filed).who, not starter) -> second: …`.
  `work(filed)` says `.who` answered it, `.role`, `.at`, the `.reason` and how often it was `.asked`. A name that untrusted text gives is refused.
- **It is taken in hand**: `claim`, `pass` to somebody else, `release`, and a `note` on it, with `leash answer`, over HTTP and in a test. Nobody else answers it meanwhile.
- **A queue that people work**: `queue fixes: Fix by store for clerk, manager`. They `take`, `pass`, `release`, `note` and `close` its items, under their names.
- **What waits for me**: `leash worklist . --as clerk --who ana` and `GET /worklist?as=&who=` list the open questions of every run and the items of the queues.
- **A program hears of an item**: `due in 2d else emit late(f)`, `hand … within 1d else emit late(f)`, `then emit mended(f)` once it is closed, by whoever.
- What was handed over keeps its priority, date, stage, next step and evidence. An item is in one pair of hands: a run whose item a person took away can no longer
  close it, and an operator no longer closes one that a run holds (`release` it first). In a test an item says `by` whom it was last held.
- **A test says that somebody is not let**: `answer pay with approve as finance who dana refused "began this run"`.

- **Time takes it from one and gives it to another**: `release after 2h` gives back what somebody took and let lie, `pass to manager("mia") after 1d` makes it hers alone,
  and `suspend up to 5d` lets whoever has it stop its clock.
- **Half an answer is kept with it** (`draft`), whoever has it says they are at it (`begin`), and somebody may help (`share`). The items of a queue have the same hands.
- **It may be answered before its turn**: `early: yes`.
- **The program moves it**: `release word`, `pass word to "bo"`, `pass word to manager("mia") fresh "a lawyer wrote"` and `restart word` are steps, beside a question that is open or on an item of a
  queue. `-> moved` says whether there was anything to move. `close fixes f done anyway` ends an item that somebody has in hand. By time, `release fresh after 2h` drops the draft too, on a question and on a queue,
  and one that was put to a single person is then for all of their role.
- **Somebody is away**: `leash away . ana --until 2027-01-08 --cover bo` (`POST /worklist/away`) hands on what Ana has in hand, in every run and queue, and what is put to her until she is back. `least_busy`, `in_turn` and
  `random` leave out whoever is away, and `present(team)` is who is there. In a test, `away ana for 3d cover bo`.
- **The list is in the order of what presses**: a question says `priority high  due in 2d`, as an item does. `leash worklist` takes `--sort`, `--state`, `--queue`, `--workflow`, `--run` and `--limit`,
  and `leash next` (`POST /worklist/next`) hands out the first.
- **Who may meddle is said apart**: `access { cancel: [manager]  pause: …  tell: …  fork: …  pass: …  offered: …  taken: … }`, and `queue fixes: … seen by manager`.
- **The people are your own list**: `import "staff.json" as staff: List<Staff>` reads a JSON file as a value of a type, held to it at `leash check`, and `people: staff` makes a name that is on no list
  an error, in the program, in a test and in an answer. `person: clerk(handler)` gives every question of a workflow to one of them.

**One of several does the work.** The program could only name who does it. Now ([Who does the work](docs/src/ch12-05-who.md)):
- **Whoever has room**: `hold desk(one of team) -> who { … }` takes the lock of the one who has the least in hand, and waits for the first who is free where nobody
  is. It holds over every run and server; agents and people alike. A lock's key may be an `Agent`.
- **Each in turn**: `let who = in_turn(team)`, over all the runs. **One drawn**: `let who = random(team)`. A run that is killed goes on with the one it had.
- **Whoever has the least to do**: `let who = least_busy(team)`, over the questions and items each has open in all the runs. **Whoever has done it most often**: `worked(team)` says what each has open, has done, and at which step.
- **Whoever can**: `can: ["French", "contracts"]` on an agent, read as `a.can` (and `a.name`). A model that chooses among the agents is told it.
- **Whoever did the first part**: `work(sort).by`, the agent that did a task, the one it was handed up to if it was.
- **In a test, what stands side by side is played one after the other**, in the order written: the items of a `for … parallel`, the branches of a `parallel`. A test whose
  steps share something (a lock, a note, a turn) came out one way or another by chance.
- A name made inside a `hold` that has an `else`, and read after it, is told how to be handed out.

**Every run of a workflow is stopped at once**: `leash cancel . --workflow claim --as owner`, and `POST /runs/cancel`, tell each that has not ended.

**Branches that wait for some of the others, and a way out from anywhere.** ([Side by side](docs/src/ch11-05-side-by-side.md))
- **A branch has a name, and another begins `after` it**: `parallel news { … } and size { … } and report after news, size { … }`. `after 2 of a, b, c` begins once two
  have ended, and the third goes on. `and contacts after size if long { … }` is left out where the `if` does not hold: what it would have made is `none`, and the types say so.
- **`for r in reviewers parallel 5 { … } once 2 as early { … }`** goes on with the first two while the others are finished (`first 2` stops them). A condition will do too: `once early.sum >= 100 as early`.
- **`for c in claims and each signal claim where c.case == id parallel 5 { … }`**: a loop takes items that come while others are under way. With `until once`, or `until yard.closed`, it takes no more from then on.
- **`stop news, size`** ends other branches, and the rest goes on: their questions are withdrawn, their locks let go of, their workflows play `undo` and `on cancel`, and what
  they would have made is `none`. **`and watch while news, size { … }`** is a branch that goes on only for as long as those do. Neither needs a `timeout` for what it waits for.
- **`return` ends the workflow from inside a loop, a `parallel`, a `race` or a `hold`**, where it was refused. What is under way beside it is stopped as the ways of a race that lost are.
- A run killed at any point goes on with the same branches, items and result. New on the journal: `branch.begun`, `branch.skipped`, `branch.stopped`, `branch.settled`, `branch.ended`, `loop.grew`, `block.left`.
- **Answers count in the order people gave them.** Where two items of a loop with `first`, or two ways of a race, had both been answered while the run was away, the one written first in the
  program won. The one answered first does now, in a test too: a test that has them the other way round may end otherwise.
- `main { if new { return "a" } else { return "b" } }` was refused, for a step that nobody had written. A branch that reads what another makes is told how to come after it, and
  `body: untrusted Text` that the word goes after the type.

**A run waits until something the program keeps is as it says.** ([Waiting until something holds](docs/src/ch11-02-waiting.md))
- `wait until shop.mugs > 0 timeout 7d -> held`: the run is parked until the condition holds, whoever makes it so. It may read notes, the team's figures, an item of a queue
  (`fixes.status(id).state == "done"`) and how a whole queue stands (`fixes.figures().open == 0`), beside what the run has. With no `-> held`, a wait that runs out fails the step.
- `leash serve` plays such a run at once when another of its runs writes what it reads, and within a second when a command or another server does. A run for which nothing has
  changed is left alone.
- `wait for signal bell_rang from now timeout 1h -> b` does not hear what was said before the wait began.
- `leash test --from` leaves out, and says so, what came only of the order in which things side by side ended.
- `leash run` said "waiting: waiting for signal …".

**What the program keeps begins work, and is kept from being touched.** ([Something changed](docs/src/ch12-03-notes.md#something-changed-when-and-on-change),
[What a lock is for](docs/src/ch12-04-locks.md#what-a-lock-is-for-guards))
- `when shop.mugs < 3 as clerk`, in a workflow, begins one run as the condition comes to hold, of shared notes, figures and queues.
  `on change shop.mugs as clerk` begins one at each change, with what it has become; `on change customers as clerk` for each record of a memory that a run writes.
- `lock account(id: Text) guards balances`: a step that changes the balances without the lock, or reads them without so much as sharing it, is
  refused by the compiler. So are shared notes, a figure, a queue or a session that a lock guards.
- `note shop.mugs -= 1` and `post margin -= 2` take away what `+=` adds, on what is there at that moment. Both work on a `Money` and a `Number` too.

**What must hold before a task: `require order.lines.len > 0 else "nothing in it"`.** Looked at with no model. `else skip` leaves the task out, and
its result is `none`; `else wait timeout 3d` waits until it holds. ([Tasks](docs/src/ch06-01-tasks.md#what-must-hold-before-it-require))

**A step is done over in the same case: `leash fork … --before address --instead yes`**, and `"instead": true` on `POST /runs/{id}/fork`. A fork stood beside the
run it came from, which went on: an order had two. The new run takes the old one's place, its `one per` place too; the old one ends, and first puts right with its
`undo`s what it did after that point. ([The same case again](docs/src/ch15-01-runs.md#the-same-case-again---instead))

**Smaller, for whoever looks after the runs.**
- `cancel every claim "The office is closed" -> stopped` is a step: every run of a workflow, as `leash cancel . --workflow claim` stops them.
- `leash status RUN --format json --values yes`, and `GET /runs/{id}?values=yes`: what the run was given, and what each step gave, whole.
- `use context { quota: Int, note: Text? }`: what the application gives a run is held to its type before the run begins, and the compiler knows it.
- `signal pallet: Pallet kept 30d`: how long a signal waits for a run that has not come to its wait yet. It was seven days for all, and is where nothing is said.

**Forgetting somebody over HTTP forgets them.** `GET` and `DELETE /memory/customer/ana%40shop.com` looked for a subject called `ana%40shop.com`, found none and answered 200: what was remembered of `ana@shop.com`
stayed. A name in such an address is read as it is meant, in `/once/…` too.

**Several steps have a time together: `try within 2h { … }`.** ([So long, and no longer](docs/src/ch10-01-on-fail.md#so-long-and-no-longer-try-within))
- A call, a task, a question, a loop or a wait in it is stopped where it is when the time is over, what was done is put right by its `undo`s, and the policy after it says what comes next. The time is the clock's:
  it goes on while a run is parked or the server is down, and it may be worked out, `try within hours * 1h`.
- `run order(sku) -> got { within: 10m  on fail { skip } }` says it of a workflow, and `try within 1d { … } on fail { abort }` of a whole one.
- `limit`, `expires` and `due` may be worked out as well: `for f in fixes.ready limit most`, `add fixes f due in hours * 1h expires in minutes * 1m`, `emit offered(o) { expires: hours * 1h }`.

**Security: a hook and a `gate` read the names of the workflow that says them.** Played while another workflow was run, they read that one's: a gate that was shut, `gate tool_call bank.* { require approved }`, opened where
the workflow it ran had an `approved` of its own, and a `notify` told of the wrong `{name}`. **2.8.0 has this.**

**A failure says what it is called, and where.** `work(x).failure?.title` is the `title` of a problem document (RFC 9457), and `fail "…" as validation code "out_of_stock" title "Out of stock"` gives one. A message reads `{failure_title}` and
`{failure_step}`. `leash status` and the server tell the kind, code, title, HTTP status, tool and step of each failure, and of the run's own. A `Failure` made without its `reason` is refused; it failed as it was read.

**Events between programs, whole.** ([CloudEvents](docs/src/ch15-02-serving.md#events-between-programs-cloudevents))
- `emit placed(o) { type: "order.placed.v2" }` says the type of one event, `ids: own` gives each the id its signal says and nothing before it, and what is no JSON is sent as what its `datacontenttype` says.
  `received(o).type` is what the sender calls it, and its `datacontenttype` and `dataschema` are among the `attributes`. `leash emit --type` says it from outside.
- **A server sends an event at once.** It could take five seconds: the run said that there was something to send before it had written it down. So for the signals between the members of a workspace.
- A signal taken back (`leash signals . drop paid A2`) before it was sent does not go, and what had gone by then is said.
- A `{` in the fixed `source`, `type` or sign-in address of a block is refused: it was sent as it stood.

**Message brokers: MQTT, RabbitMQ, NATS and Kafka.** ([A message broker](docs/src/ch15-02-serving.md#a-message-broker-kafka-rabbitmq-mqtt-sqs-and-others)) An `events` block takes the address of a broker (`mqtts://`, `amqps://`, `tls://`, `kafkas://`), says where each signal goes there,
`send order_placed o to "orders/{o.city}"`, and hears: `hear "parcels/#" as carrier { on "com.carrier.parcel" p: Parcel emit parcel_moved(p) }`. A bridge had to stand between.
- A message is taken once its signal is on disk, and what comes while the server is down is heard when it is back. One that comes twice begins one run. What cannot be read is written to `runs/events/<name>.refused.jsonl`.
- Of servers over one folder one listens, and `group: "desks"` shares what comes between servers with folders of their own.
- A part of a place that comes from a value is one word of it: nobody who writes a value chooses another topic. A password does not cross a network in clear text.
- `run follow from events shop "parcels/7" "com.carrier.parcel" { … }` tries it in a test, with no broker.
- Tried against the brokers themselves on one machine, Kafka 2.8 to 4.2 among them; not against a cluster, or one in the cloud.

**Eight more brokers and channels: MQTT 5, AMQP 1.0, streams and channels of Redis, Amazon SQS and SNS, Google Pub/Sub, and WebSockets.** ([A message broker](docs/src/ch15-02-serving.md#a-message-broker-kafka-rabbitmq-mqtt-sqs-and-others)) The address says which: `mqtt5s://`, `amqp1s://` (Azure
Service Bus, ActiveMQ), `rediss://`, `rediss+pubsub://`, `sqs://`, `sns://`, `pubsub://`, `wss://`. The block is written as for the four others.
- `subscribe: r"""{"op": "subscribe", "to": ["eur"]}"""` is what is said first over a WebSocket, and again each time the connection is made anew ([A feed over a WebSocket](docs/src/ch15-02-serving.md#a-feed-over-a-websocket)).
- What a channel of Redis or a WebSocket says while the server is down is lost, and the server says so as it begins.
- An AsyncAPI document may name these protocols too.
- Tried with Redis, mosquitto, ActiveMQ and RabbitMQ themselves, Google's emulator of Pub/Sub, a stand-in for Amazon's services, and a WebSocket service written with another library. Not tried in any cloud, nor with Azure Service Bus.

**Messages in Avro and Protobuf: `data: avro`, with a schema registry where there is one.** ([Avro, Protobuf and a schema registry](docs/src/ch15-02-serving.md#avro-protobuf-and-a-schema-registry)) On many a Kafka the values are bytes, and a program could neither hear nor send them.
- `type Parcel from "parcel.avsc"` reads a type from a schema of Avro, as `from "parcel.proto#Parcel"` does from a `.proto`, and `leash check` holds each type of the block to be one. A test puts its values in the same bytes.
- `registry: SCHEMAS_URL` is a schema registry as Confluent has it. What comes is read by the schema it was written by and made into the program's type; what goes has the number of the program's own schema. A program registers none itself: a message whose schema is not there waits.
- An AsyncAPI document whose messages are in Avro is compared by Avro's rules.
- Tried through Kafka both ways with Confluent's own Python library and Apicurio's registry, through nine brokers, and on 24,000 random schemas and values against the library `fastavro`.

**A sum or a method in a line of `hear` or `webhook` is worked out like any other.** `on any p: Price where p.is / 10 > 1` crashed the compiler, where `p.is` is a `Number`.

**The channel of a broker is held to its document: `events desk { asyncapi: "shop.yaml"  server: "live"  … }`.** ([Held to the broker's own document](docs/src/ch15-02-serving.md#held-to-the-brokers-own-document)) An AsyncAPI document, 2.x or 3.x, says
where a broker is, which topics it has and what a message on each holds. `leash check` holds to it where the block's signals go, what it listens to, the types of both, and the headers a message needs, and names what differs. The block needs no `url`: it is the document's.
Tried on the examples that the makers of AsyncAPI publish.

**A message can be its value alone: `form: plain`**, for those who read no CloudEvents, with headers of its own, `send order_placed o to "orders" headers { "x-order": o.id }`. And `to "/orders/{o.city}"` is a path where the block's address is a web one. Tried with RabbitMQ, NATS and Kafka.

**An agent of another company, from its first word to the last: every call of [Agent2Agent](https://a2a-protocol.org).** A task could be given to such an agent, and its answer waited for. Now:
- `api desk { url: DESK_URL  a2a: yes  tool look(task: Text) -> RemoteTask rpc "GetTask" "…" }` makes the calls of the protocol tools of the program: begin a task and go on, look at it, say more, list the tasks, stop one
  ([An agent that is a service](docs/src/ch08-01-declaring.md#an-agent-that-is-a-service)). The compiler holds each tool to its call, in versions 1.0 and 0.3.
- **The agent calls back.** `call_back: "/desk"` and `webhook "/desk" from a2a key DESK_TOLD_KEY as desk { on "completed" t: RemoteTask emit desk_told(t) }`: a run sleeps until the agent says that it is done, for a week if need be.
- **Its answer is read as it comes** by a loop `as it comes`, a page or a route that streams, and `--stream yes`. A connection that breaks loses nothing.
- **A later task goes on in the same conversation**: `conversation: work(quote).conversation` ([The same conversation](docs/src/ch05-02-providers.md#the-same-conversation-and-an-answer-as-it-comes)).
- Tried against the protocol's own Python library in both versions, and against no agent in service.
- An error in a record is underlined to its closing brace, and one about a name is never underlined in a text or a remark when the name stands in the code. `leash doctor` says of a `webhook`'s missing
  key that `leash serve` needs it.

**A service that takes or answers XML: `post "/orders" as xml "order"`.** ([A service that speaks XML](docs/src/ch08-01-declaring.md#a-service-that-speaks-xml-as-xml)) A tool sent JSON, a form or parts, and an answer in XML was a text to cut up.
- The inputs go as elements, a list as its element once for each item, and `as "@ref"` as an attribute. `body order as xml "order"` sends one record so, and `body document as "text/xml"` a document you have.
- The answer is read by the tool's type (`-> Receipt`), by the names of its fields; `-> Json` gives the whole document, and `-> Text` leaves it as it was. A field that is missing fails the call and says what is there.
- `value.to_xml("order")`, `Order.from_xml(text)`, `List<Line>.from_xml(text)` and `Json.from_xml(text)` do the same with any value.
- `as "<media type>"` announces a body as what it is: `as "application/merge-patch+json"`, `body rows as "text/csv"`.
- A service that answers a `get` with `406`, for it has no JSON, is asked once more, for XML.

**A cookie is sent like a header: `lang: Text as cookie "lang"`, and `cookie: "SESSION"` for the key of an `api`.** ([What the service calls it](docs/src/ch08-01-declaring.md#what-the-service-calls-it-as))
- `leash tools add` writes the requests of an OpenAPI document that take a cookie or an XML body, and an `api` with `openapi:` is held to them. Both were left out. Of 344 public documents, 13 more requests are written.

**An endpoint asks whether a token is still good: `introspect: { client: ORDERS_ID  secret: ORDERS_SECRET }`, beside `signed_in`.** ([Callers who signed in](docs/src/ch15-02-serving.md#callers-who-signed-in-signed_in)) A signed token opened the door until it ran out, also after it was
taken back, and a token that says nothing itself opened none. The place that gave it is asked now (RFC 7662), and its answer holds for 30 seconds, or as `keep` says.

**A run can be given a key or a token, and ask a service with it: `key: per run`, and `connect billing with token`.** ([With a key the run is given](docs/src/ch08-07-given-keys.md)) `Secret` is the type of such an input. A set of tools can be asked
with the key of the customer who began the run, or as the person who signed in and called it, in place of the program's own.
- `claims: { token: bearer }` gives a run the token of its caller. `subject: per run`, in an `oauth`, changes it for one that is good at the next service and still that person's; `grant: assertion  assertion: per run` is the same as Microsoft Entra ID has it.
- A `Secret` goes in no text, no JSON, no question and no model: `leash check` refuses it. The record of the run has a name in its place, what a service says back of it is cut out, and it is deleted when the run is over.
- A tool can take one as an input, in its path, a header, a query or its body, or answer one: the token of a service's own sign-in call is then the key of the calls after it.
- `leash run . token=SHOP_KEY` names the variable that holds it, never the key itself.

**All that a message of Agent2Agent can say.** ([An agent that is a service](docs/src/ch08-01-declaring.md#an-agent-that-is-a-service)) A tool took a fixed list of inputs, and gave how a task stood at the end. Now:

```
tool translate(text: Text, refers: List<Text>, extensions: List<Text>) -> List<RemoteTask> rpc "SendStreamingMessage" "Translates, and says how it goes."
tool send(params: Json) -> RemoteTask rpc "SendMessage" body params "Sends any message of the protocol."
```

- `refers` are other tasks the message is about, `extensions` those of the protocol it uses, `message_metadata` what is said of the message. The protocol's own names (`taskId`, `referenceTaskIds`) are understood.
- `-> List<RemoteTask>` or `-> List<Json>` gives each event of a stream, once it has ended.
- `body params` gives a call all its parameters, in the words of either version of the protocol, sent in those the agent speaks.

**A tool server that differs from call to call.** ([A server that differs from call to call](docs/src/ch08-01-declaring.md#a-server-that-differs-from-call-to-call)) An MCP server had one address and the same headers for every call, and each argument was an input. Now:

```
tools desk {
  url: "https://{shop}.desk.example/mcp"
  tool place(shop: Text, order: Order, trace: Text as header "X-Trace") -> Text once body order "Places an order."
  tool open(shop: Text, uri: Text) -> Text resource "{+uri}" "Reads what the server listed."
}
```

- A part of the address is an input of each tool, under the rules of an `api`: with a key, the program says to which host it goes, never an agent or a text from outside.
- `as header` and `as headers` send an input, or a map, with the request. `body order` gives the server's tool one record, map or `Json` as all its arguments.
- `resource "{+uri}"` reads an address as `list "resources"` gave it.
- An input with `= none` that is none is not sent to a server's tool; it was sent as `null`, which a server that checks its arguments refuses.

**A `listen` that ends once several signals have come.** ([Hearing several signals until it is over](docs/src/ch11-02-waiting.md#hearing-several-signals-until-it-is-over-listen)) `until signal discharged and paid where b.patient == d -> d, b` ends it when one of each is there and they belong together, whichever came first; `on order and refund where … -> o, r { … }` plays its steps for each such pair. A line that could never hear anything, since another takes all of its signal, is refused.

**A failure says where it began, and has a code.** ([The engine's own codes](docs/src/ch10-02-kinds.md#the-engines-own-codes)) Of a `within` that ran out, a person's no
or a value of the wrong type, `work(got).failure` told the reason alone, in words. Now:

```
let why = work(got).failure
if (why?.code ?? "") == "timed_out" { notify owner "No answer. It broke at {why?.at ?? "?"}, in {why?.path ?? "?"}" }
```

- `path` is where in the run, `main/pay[2]/charge`, and `at` where in the program, `main.leash:12`: those of the innermost step, through every workflow,
  branch, loop and `try` that handed the failure on. An `on fail` reads them as `failure_path` and `failure_at`.
- `code` was the service's word, or that of a `fail … code`. Where neither gave one, it is the engine's, one of twelve: `wrong_type`, `ensure_failed`, `expression`,
  `timed_out`, `went_quiet`, `unreachable`, `connection_lost`, `no_result`, `model_declined`, `rejected`, `not_allowed`, `limit_reached`. The kinds are as they were.
- `leash run` and `leash status` write the place under the reason. In `leash status --json` and over HTTP it is in `failure`.
- Of several items that failed with the same words, each has its own kind and status, where one could be given another's.

**A package brings its tools and its agents, where the program lets it.** ([Packages](docs/src/ch13-03-packages.md#a-package-that-brings-its-tools)) A catalogue of services kept in a repository of its own was of
little use: a program had to declare each of its tools again. Now it names the sets, and all that they reach:
`package shared from "https://github.com/acme/leash-catalog" at "^1.2" { tools: [store]  hosts: ["petstore.example"]  env: [STORE_KEY] }`.
- A host, a variable, a program or a folder that is not named is refused, with the lists to write. A later version of the package that sends a key elsewhere does not pass unseen.
- The program's policy and `tools.lock` hold for what it brings. The package's own `policy` does not come with it, and `leash check` says so.
- `store(get as store_get)` gives a tool another name where two have the same.
- A package that declares tools can be read for its functions and types alone. One workflow of it that used a tool of its own used to have the whole program refused; now it is refused only where it is run.

**Events and documents are signed in for as an `api` is: `oauth`, `basic` and `digest`.** ([Events between programs](docs/src/ch15-02-serving.md#events-between-programs-cloudevents), [Documents](docs/src/ch13-04-documents.md)) An `events` block over HTTP or a
WebSocket took a key alone, and `leash fetch` a `--key`. Both now ask for a token, renew it, and answer a `digest`.
- `events hub { url: HUB_URL  oauth: erp  … }`, or the block itself: `basic { user: HUB_USER  password: HUB_PASSWORD }`.
- `oauth erp { …  documents: ["schemas.example.com"] }` says which hosts' documents `leash fetch` reads with it. A package's sign-in is not used there: a package cannot send your keys anywhere.

**A jq program is asked of any value: `order.jq(r".lines | map(.qty) | add")`.** ([Asking it with jq](docs/src/std/json.md#asking-it-with-jq)) Expressions in the language of other workflow tools can be taken over as they are:
`.jq(r"…")` gives the one value, `.jq_all(r"…")` every one, and what comes with the run is given by name, `least: 3` for `$least`.
- `leash check` reads it with the rest and shows a mistake at its word (jq has no function `mpa`: did you mean `map`?), and names that nothing gives a value.
- It is held to `limit steps`, stopped by a `within` and by `leash cancel`, and reads no clock, environment or file, so a run played again gives what it gave. What outside text goes into comes out marked.
- It was compared with jq 1.8: on 66,000 programs made at random the two differ in 22, and on 1,089 written to find faults in 55. Each is a difference that the page or the spec names, or a fault of the original.
- **A value that doubles ends its run, not the process.** An expression that puts a text or a list twice into the next one, sixty times over, took all the memory there was and with it every run beside it. A text or a value of more than 512 million bytes is refused now.
- A raw text that was to hold a quote (`r"join(\"-\")"`) is told that it ends at the first one, and how to write it: `r"""…"""`.

**Any step says what it is for: `with metadata { cost: "a person's time" } ask manager -> ok: Bool`.** ([What one step is for](docs/src/ch15-03-versions.md#what-one-step-is-for)) Only a task, a call and a run
could. It is on record beside the step and on its span in the trace, and before a block it is said of every task, call, run and workflow in it. It is in no plan: write it into a program whose runs are under way.
- What a workflow that another one runs says in its own `metadata:` is on its span: it was read and dropped.
- An error in a line that holds `metadata` is printed with the whole line, where that part of it was blank.

**An MCP server is told who asks, and in which version: `client: { name: "acme-desk"  version: "3.1" }`, `protocol: "2025-06-18"`.** ([A tool server](docs/src/ch08-01-declaring.md#a-tool-server-tools)) Every server was told `leash`, and asked first which
version it speaks. A server that answers in another version than the one named fails the call.

**People sign in to a service themselves, and agents act there on their account.** ([On a person's own account](docs/src/ch08-06-accounts.md)) `oauth { account: per person  issuer: "…"  client: CALENDAR_ID }` in an `api` or
a `tools` block, and the step `connect calendar for user "To find an hour for you" timeout 2d`: the run waits until they have, and goes on by itself. Only one account could be used before, the program's, or that of somebody whose token
you had by other means.
- The link to sign in is in what an endpoint answers (`connects`), on the page of a workflow as a card, and over A2A, MCP and AG-UI. `POST /accounts/calendar` makes one for somebody you invite, and `leash connect . calendar --for u-7` signs in from the command line.
- A call with no `connect` before it is refused by `leash check`, and so is a person whom a stranger names. Whoever did not sign in is never replaced by the person before them. Agents' tools, checks, `undo`, queued calls and calls sent again keep to
  the account they were begun on, `once` and `reuse` count for each person, and `tool.called` says whose account it was.
- `leash accounts` and `GET /accounts` say who is signed in to what; `drop` and `DELETE` forget it and tell the service. `LEASH_ACCOUNTS_KEY` seals what is kept.
- `given calendar for "u-7" not connected` and `connect calendar for "u-7"` play it in a test.
- Tried with a stand-in for the service and a real browser; not with a real service.

**What an agent of another program asks is answered.** ([When the other agent asks back](docs/src/ch05-02-providers.md#when-the-other-agent-asks-back)) `questions: reply(order: o)` in a task given to a
`remote` agent names a workflow of the program: it is given the question, may look it up or `ask` a person, and what it returns goes to the same task over there. A question failed the attempt before,
and still does where the task names nobody.
- Over a Leash endpoint and over Agent2Agent, 1.0 and 0.3. A person may take a day, with nothing of the program running meanwhile; the agent's `timeout` does not count it.
- The question is text from outside: `leash check` refuses to let it choose what a tool that acts is given. An attempt answers 12 at most.
- In a test: `task price calls reply(question: "Which size?") then returns 25`.
- Tried against two Leash servers and against the protocol's own Python library in both versions; against no agent in service.

**A program can be held to a service's OpenAPI document.** ([Held to an OpenAPI document](docs/src/ch08-01-declaring.md#held-to-an-openapi-document)) `openapi: "orders.yaml"` in an `api`, and a tool says `operation "getOrder"`
where it said `get "/orders/{id}"`: the document gives the method, the path, the place of each input and the address. `leash check` refuses what the service does not do: an operation, an input or a field it has not, one it needs that
the tool lacks, another type, a word of a choice the program does not know. The document is a file of the program and is kept with its versions.

**An MCP server's prompts and lists are asked for by the program.** ([A server's prompts, and what it has](docs/src/ch08-01-declaring.md#a-servers-prompts-and-what-it-has-prompt-and-list)) `tool how(code: Text) -> Text prompt "review" "…"` has the
server fill in its prompt, and `tool offered() -> List<Has> list "tools" "…"` asks what it has. Only its tools and resources were read before. `leash tools add` writes a line, in a comment, for each prompt.
- `env: { TOKEN: SHOP_TOKEN, PLACE: "attic" }` gives a program started on this machine variables under names of its own; `env` took a list of the machine's only. A secret's name takes a variable, never a text.
- What such a variable holds is hidden in what a run keeps, as `[secret:SHOP_TOKEN]`, for an MCP server too, where its name ends in `KEY`, `TOKEN`, `SECRET` or `PASSWORD`.
- Tried against the protocol's own example server, 2.5.

**A request has any method, and names that come with the call.** ([How a call becomes a request](docs/src/ch08-01-declaring.md)) `method "PROPFIND" "/files/{+path}"` where only seven methods could be written; `delete "/contents/{+path}" as json`
and `delete "/rows" body ids`, for services that want a body there; `more: Map<Text, Text> as query` and `extra: Map<Text, Text> as headers` put each entry of a map in the query or in a header.
- `leash tools add` and `operation` drop no body that an OpenAPI document gives a `DELETE`: it was left out, with nothing said. They read the `query` and `additionalOperations` of version 3.2.

**A sign-in has a name: `oauth erp { … }` at the top of a file, and `oauth: erp` in each service.** ([A service that wants more than a key](docs/src/ch08-01-declaring.md#a-service-that-wants-more-than-a-key))
It was written out again in every `api`. `basic legacy { … }` and `digest old { … }` have names too, and a module lends its own (`public`). With `account: per person`, a person signs in once for all the services
that share it ([One sign-in for several services](docs/src/ch08-06-accounts.md#one-sign-in-for-several-services)). And of `oauth` itself:
- The address may be in a variable (`token: SIGN_IN_URL`, `issuer: SIGN_IN_PLACE`), held to `https://` as a written one is.
- `audience: ["a", "b"]`; `body: json` for a sign-in that takes no form; `issued_by: ["https://…"]`, which takes no token that another issued; `revoke: "https://…"`, where a person's account is given back.
- `assertion: STATEMENT` sends a statement that somebody else signed, as the machines of a cloud are given. In a variable named `…_FILE` it is read from that file each time.

**A length of time is a value: `Duration`.** ([Durations](docs/src/std/time.md#durations)) `5m` stood only where a step waits: it could not be an input, be added up, or be written once for several settings.
`main(pause: Duration = 1h30m)` takes one, from a caller also as ISO 8601 writes it (`PT1H30M`), and `wait pause`, `within: pause * 2`, `timeout pause`, `due in pause`, `expires in pause`, `backoff pause up to pause * 10` and `retry for pause` wait it.
- `a + b`, `d * n`, `a / b`, `a < b`, `60s == 1m`, `ds.sum`, `d.in_minutes`, `d.to_iso`; `started.later_by(d)` and `a.time_until(b)` between moments; `t.to_duration` reads one.
- `1h30m` and `1s500ms` are written so, and `200ms` wherever a time stands. A `timeout:` and a `within:` may be of 10ms, where a second was the least.
- `fn patience() -> Duration { 90s }` and `timeout: patience()`: several services, agents and tools share one time.

**A service that speaks gRPC is called by its `.proto`.** ([A service that speaks gRPC](docs/src/ch08-01-declaring.md#a-service-that-speaks-grpc)) `proto: "orders.proto"` in an `api`, and its tools are its calls: `tool order(id: Text) -> Order? reads
rpc "shop.v1.Orders/GetOrder" "One order."`. Another program or a gateway had to stand between.
- `leash check` reads the file, and refuses a call that the service does not have, a field it does not know and a type that is not the field's. The file and those it imports are part of the plan.
- All four kinds of call: a stream that is answered is a `List`, one that is sent is an input that is a list. `key`, `oauth`, `headers`, `once`, `tries`, `fails`, limits and approvals hold as for any tool, and so do a test's `returns` and `fails`.
- `leash tools add . orders.proto` writes the `api`, its tools and their types; `type Order from "orders.proto#Order"` reads one type.
- A failure is read as the HTTP status that says the same, with the service's own name for it (`failure_code`). A call that nobody waits for any more is called off at the service.
- Tried against the official Go library; not against a service of a company or a cloud.

**A service that hung up could end the whole server.** Where a service asked over `https://` closed the connection while a request was still being sent to it (a large body, and a gateway that refuses it at once), `leash` was ended by the system,
with every run it was playing. **2.8.0 has this.** The call fails now, as `transient`, and is tried again as its rules say. Runs that were cut short go on when the server is begun again.

**Work handed in from outside says as much as a step does.** `leash carried . fixes add JSON due 2027-01-04 expires 2027-01-08T09:00:00Z priority high`, and the same names beside `item` in `POST /carried/fixes`. It expires as the queue says
where it says nothing: it never did. A field that is not known is refused. Who has work that was passed on has it in the role that `people` gives them there.

**A run told of thousands of signals keeps up.** Each look read every signal of the week again: with 1,300 bids for one auction, a run had read 500 when the time was over. What a file says is read once, and only what is new after that. A long
list among a run's own `notes … per run` writes what is added, not the whole list at each bid: such a line of the journal has `items`, and `whole` now and then, in place of `now`. A signal taken back has a file ending in
`.back` beside its own, in `signals/`.

**A test's clock stands still**, but for its waits and what it says. A run was played by the machine's clock between them, so that a slow machine could fail a test that a fast one passed. A test that ends while its run waits says for what, and
which `later` lets it go by. The lines of a scripted task go on from one go of a `try` to the next: `task draft fails "busy" then returns "ok"`. The answer of a tool counts against `budget { time: … }` for as long as it `takes`.

**Programs of this machine that are stopped** at the end of their time are told from what goes on: `docker run`, `kubectl` and the like only ask a service for something, and the message says how to stop it by its name.

**Descriptions of services.** `leash tools add` reads a Swagger 2 answer of `type: file` as a `File`. `leash analyze` says what a `schema:` asks that is not held to.

**Smaller.** A word told with `tell` reaches each agent of a talk once. A proxy variable that is empty names no proxy, and `NO_PROXY` holds for every request. An `expect list.at(1) == "x"` that fails shows what is there. An error in `on fail`,
`wait for signal a and b`, `client:` or `backoff n * 1s`, a `within` on a whole workflow, the headers of an MCP server in an `api`, a schema at an address, and a name read outside the `try` it was made in are each answered with what to write.

**What the nineteenth readers met.** Five more rated all 39 things of the Open Workflow Specification, and the 14 patterns that were still called partly met. Of the 39, 29 in full, 10 in part, and none that Leash lacks; of the 14, 7 and 7
([their words and programs](compare/published/README.md#the-nineteenth-the-whole-specification-once-more)). Most of what the ten and the seven lacked is above; the next round rated it.

**What the twentieth readers met.** Five more. Of what had been partly met, 11 of 18 things are whole now: of the 39 things of the Open Workflow Specification 36 in full and 3 in part, and of the 152 patterns of the Workflow Patterns Initiative 149 and 3. Eleven
that had been whole, drawn at random, were whole to them too. Two languages were rated for the first time: of the Amazon States Language 26 things in full and 5 in part, of the Open Agent Specification 15 and 20. None is missing altogether
([their words and programs](compare/published/README.md#the-twentieth-what-was-not-whole-and-two-more-languages)). Some of what they lacked is above.

**What the twenty-first readers met.** Three more. Of the Open Agent Specification 22 of 35 things are whole now and 13 partly, where it was 15 and 20; of eight things of the two workflow languages that had not been whole, 3 are and 5 are partly, so that 37 of the 39 of the Open Workflow Specification and
28 of the 31 of the Amazon States Language are met in full. Seven that had been whole were whole to them too, and none is missing altogether
([their words and programs](compare/published/README.md#the-twenty-first-the-agent-specification-again-and-what-was-not-whole)). Much of what they lacked is above or below; nobody outside has rated it since.

**What the eighteenth readers met.** Five more rated 53 things: 41 that the seventeenth had not called whole, and 12 that they had. 20 in full, 31 in part, and 2 not at all, gRPC and AsyncAPI
([their words and programs](compare/published/README.md#the-eighteenth-what-was-not-whole-and-what-was)). Two of the twelve were not whole to them. Most of what is above came of it; nobody outside has rated it since.

**What the seventeenth readers met.** Six more rated what had changed, the 55 Enterprise Integration Patterns (47 with direct support, 8 with partial support) and the Open Workflow Specification, a language of
its own, thing by thing: of 39, 12 in full, 25 in part, and 2 not at all, gRPC and AsyncAPI ([their words and programs](compare/published/README.md#the-seventeenth-messages-between-systems-and-a-whole-other-language)). Most of what
they missed is above.

**What the sixteenth readers met.** Six more rated what the initiative lists for data, resources and exceptions, and for the first time the patterns that Google Cloud, Microsoft and AWS publish for agents, and the processes
of Camunda: 149 of these 161 with direct support, 12 with partial support, none with none ([their words and programs](compare/published/README.md#the-sixteenth-the-patterns-that-others-publish-for-agents)).
What they missed is above: agents that hand a task on or talk, an agent whose service is down, somebody who is away, work that begins anew. So are the faults they found.

**What the fifteenth readers met.** Five more rated the same 152 patterns, from the book and the compiler alone. Mended since:
- **Two branches of one run that write the same note no longer lose what one of them wrote.** `note desk.free = desk.free - 1` in both kept the second only. The second is refused, as when another
  run writes meanwhile, and `on fail { retry }` works it out again; `+=` and `-=` always counted both. A branch that waited, a `once`, and the `ensure` of a question read a note as it is by then.
- **Another role's name is not a person.** `ask clerk("manager")`, `pass "clerk"` and `ask assessor(manager)` put the question to somebody called so: nobody. They are refused, by
  `leash check` where the name is written out. So is `pass` to somebody who is not of the role; `share` takes help from any of the program's people.
- `not work(first).who`, where nobody answered `first`, left out everybody. It leaves out nobody. An empty list to choose from still fails the question, and one in a `not` does not.
- A note on a question is not taken from somebody the question leaves out. Who pauses, stops, tells or forks a run under a name (`who`) is of the role they give.
- **A run paused while its last question was open ended once that was answered.** It waits for `resume`.
- Time that has stood still for as long as `suspend up to` lets it goes on, and a second `suspend` says why not. It was taken, and did nothing.
- **`access` says who takes a question from somebody's hands and who stops its clock** (`release: [manager]`, `suspend: [manager]`), and `pass: [holder, manager]` adds them to whoever has it.
  A workflow played inside another has its own `access` for its questions.
- `early: yes` on a question that reads who answered another is refused: it may be answered first. The worklist says which questions stand there `early`.
- What a workflow `shows` is of one type, that of every workflow played inside it.
- In a test, `cancel every` stops the runs begun before it, and plays their `on cancel`; each run of a test has a `run_id()` and `uuid()`s of its own.
- **A `race` in each item of a wide loop stays fast.** Each read the whole record of the run: 500 side by side took 14 seconds, and take one.
- **A question may be put to several roles from the start**: `ask clerk(handler), manager -> paid: Approval { … }`. The first answer is the answer.
- **A question that nobody can answer is not left open for ever.** With `people:`, `leash check` refuses one put to a role that nobody has, and a run whose names leave nobody
  (`not starter`, begun by the only clerk) fails the step and says why.
- **A lock held around a workflow is had in it.** A workflow that takes its own lock can be played by one that holds it already: it goes straight on. It was refused, and the workflow had to be written twice.
- **The data of a case, for every workflow that handles it: `notes claim per run { stage: Text = "new" }`.** Each run has its own, the workflows it plays read and write the same one, and it is on
  the run's journal: `leash status` shows it, and a fork has it as it stood. It was handed from workflow to workflow as inputs and results. ([The book](docs/src/ch12-03-notes.md#the-data-of-one-case-per-run))
- **`wait until (loans(id)?.margin ?? 100) < 85 timeout 3d`**: a run waits for what is remembered of a subject, as it does for a note or a queue.
- `person: clerk(handler)` goes with the case into the workflows it plays by `run`. Their questions went to any clerk.
- **A worklist goes by what the work is about**: `--sort -cents`, `--where 'cents > 1000 && store == "north"'`, `--step paid`, over the fields a question shows and those of an item. There were four orders, none of them the program's.
- **One piece after another**: `then` beside an answer (`--then alike`, `case` or `any`) replies with the next piece, taken and begun, and `begin at once` in a question or on a queue has work begin as somebody has it.
- An item of a queue is laid aside and taken up again (`suspend`, `resume`), and is not counted in `at most N taken` meanwhile. A question with no clock may be too.
- `leash fork --before STEP` (and `--instead`) inside a `parallel` keeps what the other branches had done, and the other items of a `for … parallel`. They were played again: a payment beside the step was made twice.
- `leash fork --instead` hands the items the old run had taken from a queue, and the locks it held, straight to the new one. They were free in between: another run could take the item, and the work was done twice.
- A question put to one person can be given back to their role (`release`), by them or by whom `access { release: … }` names. Only somebody named could have it.
- `pass`, `release` and `begin` may be `fresh`: whoever has it now begins from nothing. The draft always went along.
- **Who answers to whom is known**: with a field `under` in the list of `people`, `above(name)` and `under(name)` give the chain and the team, and a boss who is nobody, or somebody over themselves, is found by `leash check`.
- **A workflow says at its head what it holds**: `holds account(id)`, with no block around its steps.
- `ensure paid "why"`, `ensure paid, "why"` and `ensure paid else fail "why"` are told how it is written: `ensure paid else "why"`.
- One mistake is said once: a `parallel` whose first branch is refused no longer has its `and` refused too, nor `work(x).at`, read too soon, its field.
- A test's `given loans("A") = { … }` needs no key field: it is the one in the brackets. A test that expects only that somebody is not let (`refused "…"`) is a test. `due by case.day` is `due case.day`.
- **`leash analyze` warns where a goal shows a part of a text that is sent whole**: `"the card ending in {c.card.last_chars(4)}"` sends all of `c` beside it, the whole number too (`shown-whole`).
- `notes`, a `queue` and a `memory` of another file may be named by its path, `recall bank::loans(id)`, as well as by their plain name. They are the whole program's, and the book says so now.
- What is meant is said for `run b() -> x on fail { … }` with no braces around it, `run bank.settle(id)`, `take jobs`, `check tank.volume()`, `people:` over an import that says no type, and `refused` on an answer that was
  taken and asked for again; and `expect not said "x"` in a test, for `expect !said "x"`.

They gave direct support to 128 of the 152, partial support to 24 and none to none ([their words and programs](compare/published/README.md#the-fifteenth-the-same-list-a-third-time)).

**What the thirteenth readers met.** They rated Leash by the [Workflow Patterns Initiative](http://www.workflowpatterns.com)'s list, 152 patterns of control, data, resources and
exceptions: 88 with direct support, 63 with partial support, 1 with none ([what they said](compare/published/README.md#the-thirteenth-by-somebody-elses-list)). Mended since:
- **`not starter` and `quorum` were passed by giving no name**, or another spelling of it (`Ana`, `ana`). A yes with no name is refused where it could be that of the one left
  out, and names are the same whatever their case. **2.8.0 very likely has this**: give each person's name (`who`), and check who may reach the server.
- A second person's yes to a question that had its answer was told "recorded", though only the first is on record. It is a `409` that names whose it is (so is one that gives no name where the first gave one).
- **`leash serve` never escalated handed work past its time** in a program with no `on ready`. Nothing was told to the role of `else notify` but on the board: it is notified now,
  also for work taken and not `done within`, and in a test as in a run.
- **`require` in a workflow nested in place was accepted, and not looked at.** It is held now. `on ready` and `depth`, which mean nothing there, are refused.
- **A branch of a `parallel` that waited for a person or a signal went on only once the other branches had ended.** It goes on when it is answered.
- `on event` handlers read what was just made or written (`event.data`), and not the value from before.
- A question that lost its race is `cancelled` in `leash status`, and not still waiting. Rival answers given in a test go in the order written.
- In a test: a call that acts and lost its race is waited for, as in a run (**a test may need more `later`**); a call that reads and lost is no longer `call.done`; an attempt that
  goes on over several `later` counts one `task.started`; what comes after a lock is had goes by within the same `later`.
- **Names in a list stand apart by a comma or a new line.** `use roles { clerk, manager includes clerk }` declared a role called `includes`. It is refused, and so is
  `assign fred` where no agent and no role is `fred` (a person is a text: `assign "fred"`).
- Some twenty messages say what to write: a name given inside an `if`, a gate that reads what a run has worked out, `wait until <condition>`, `parallel if`,
  `return` in a branch, a missing `:`, a `let` inside a task, `else cfo after 6s`, and others.

**What the twelfth readers met.** They wrote twelve published workflows, drawn at random from the pages not tried yet, from the book alone.
- **A list of runs says which one each is.** Of a workflow that is `one per user`, `leash runs` writes `account("ana")`, and `GET /runs`, `GET /runs/{id}` and the first line of the journal have it as `of`.
- **How often a model was asked again is on record**: `resent` and `provider` in the journal; `leash.tries`, `leash.tried_again_for` and `gen_ai.provider.name` in the traces.
- An agent of your own (`provider: http`) says what its turn used, `"usage": {"input_tokens": …}`, and the costs and the limits count it.
- **A form with a file in it**: `post "/files" as form` sends its parts, a nested field under the name it has in a form (`metadata[order]`). It was refused.
- A character by its number in a text: `"\u{E9}"`. An input that a `body x` or an address would lose, a file above all, is refused by `leash check`.
- `leash run`, and `POST /runs`, of a program with several workflows and no `main` ask which one. The first was begun.
- `expect asked writer in draft 2 times`: whose model a test asked. `leash test --from` writes a run that was cancelled in the middle of a task, says where another run had
  changed what this one read, and names no run that this one only met.
- A choice type may be given by an `if` or a `match` whose ways are its words. `_` may name several things that nobody reads.
- What a failure says to a visitor who holds only a pass is cut as it is for a stranger: they were shown the model provider's own words.
- A key that stands in a program's test is hidden in what `leash test` prints.
- `trace: no`, in a task, leaves it out of the traces, with its turns and its calls. `let v = run_version()` is the version of the program that the run is of.
- A record of a `memory` holds 512 KB, and not 64: a long message and its answer.
- **One run told of thousands of things stays quick.** Each signal read the whole journal four times over, to see whether the run lived and to go on with it. A cart given 600 things one after another
  took 75 seconds, and takes 10; 1,500 from sixteen callers at once are all taken, where nine were refused.
- A signal, or a run of a workflow that is `one per …`, that finds its place busy for half a minute is answered 503 with `retry-after`, and not 400: nothing was kept, and the same sent again is taken. Every 503 says `retry-after`.
- **Work that came in the very instant `on ready` looked began two runs**, one after the other, where the first had failed: it counted as work the first had not seen.
- `leash serve --trace URL` says at its start where the traces go.
- **Clearer answers** to a signal's name that no workflow declares, to `require a and b`, to a workflow that can only fail, to a path of the machine in an answer, and to doors with no key.

**What the eleventh readers met.** They judged again what the tenth had found not the same, 49 things of twelve published workflows.
- **`expect waiting` above a `later` passed for a run that had ended.** It holds only of one that was waiting there: **a test that passed may fail now**, and it was wrong.
- **A workflow used as a tool that fails of a service plays its caller's `on fail <kind>`**, as a tool of that service would. It was no failure of any kind.
- **What an agent called, in a conversation of your own: `calls` in the records of `history:`.** `work(look).calls` or `work(look).called`, in records with `user` and `assistant` or with `role` and
  `text`: the model is sent the calls it made, each with its answer. In records with `role` they were left out, and nothing said so. A program may name `TaskCall` with no `work(…)` in it.
- `allow: [redis-cli, "clang++" as clang]`: a program of the machine whose name is none of the language's.
- `leash run --workflow send-reminder`, and a run begun over HTTP, find `send_reminder`.
- A pattern that counts long parts (`[\w-]{0,61}`, twice) is read, where it was "too large". `recall … top` takes up to 10,000, and says of how many.
- In the plain view (`--view lines`), an event is one line, whatever was said in it. A run that waits names the runs it began, which go on by themselves. A run's page gives a workflow inside it its `label`.
- `leash tools check` says which tools are new on their server. `id:` in a workflow is answered with where its name stands, and `use tools { calc }` with a tool of the engine that was not let in.

**What the tenth readers met.** They wrote twelve published workflows from the book alone, and judged again what the ninth had found not the same.
- Code an agent writes ended with its agent's turn, and went on where the engine was killed: a server that began again ran it twice, side by side. It ends with its engine.
- A message of `before`, `after`, `on event` or a question's `timeout` that named `failure_reason`, `source` and the like showed `{?}`. It is refused, and `on error`, `on cancel` and
  `on finalize` are told what they can read.
- A test whose script gives a tool an input that it does not have is refused by `leash check`: the test passed, and the run would not have.
- A workflow used as a tool that fails says the whole reason to the program (`work(t).calls[].failed`), as the agent is told only that it failed.
- A tool that a contract refuses is said to be refused for that (`was not called: …`), where `--view` said that the task did not have it.
- `work(charge).called` of a `call` that waited for a person counted it twice, and it is a `Text?`: none where nothing was called, so **a program that reads it as a text says what it takes
  then** (`work(reply).called ?? ""`). A moment before 1970, and `add_ms` of many years, are read as what they are.
- A workflow offered as a tool that is done at once, with no task, no question and no wait, is no longer said to *take a while and wait for a person*.
- The `///` lines above an exposed workflow are what an MCP client, another agent and the list of endpoints are told it does, where it has no `describe:`. The page for people said
  so already. **What stands there is read by callers.**
- A question given a text where it wants a number says so: `was given the text "3"`, and not `was given 3`.
- **Clearer answers to what a newcomer writes**: `expose` or `schedule` outside a workflow, `enum Kind = "a" | "b"`, `by: match …`, `timeout: 24h` on a question, `on signal x when …`,
  `recall news all`, `oauth { token: MY_TOKEN }`, `memory news { … }`, `on fail { retry 2 backoff 1s }`. Each names what to write.

**A value under a name, for a program that follows the run: `say progress: { at: 2, of: 5 }`.** A caller is sent an event of that name. What a workflow shows (`show`) is
sent as it changes too, as `shown`: before, a caller had to ask for the run again to see it.

**An agent searches the web with no other account: `web_search { protocol: anthropic  most: 3  allow: ["docs.python.org"] }`.** Claude models search by themselves while
they answer, with the agent's own key. What was searched for and what was found is in the journal (`by: model`), and each search is in the money of the run. Somebody's
approval, a gate or a limit cannot hold a search that the engine hears of afterwards: the compiler refuses these, and an agent of another provider. `allow` and `deny`
hold the results of a search service to sites too. Tried against a scripted server, not yet against Anthropic's own.

**A page to talk on says something first: `page: chat { hello: "Good morning."  try: ["Where to eat on a Sunday?"]  placeholder: "Your question" }`.** `try` holds messages
that are sent with a click. The agent is told none of it.

**The words of a turn come before what the turn brings about.** Who followed a run as it goes could be sent the last words of a turn after the event of the tool that it called.

**`call count(… describe: "Payments refused, by reason.")`** is the `# HELP` of a counter on `/metrics`. What a service says when it refuses a call is kept to 1,000
characters, and not 300.

**A feed is read by its elements: `feed.elements("item")`, `item.element("title")`, `entry.attribute("link", "href")`.** RSS, Atom, a site map, or the answer of a
service that speaks nothing but XML. Nothing a document names is fetched, and no entity it declares is known.

**Pieces of a long text that overlap: `doc.pieces(300, 40)`.** Each begins with the last 40 words of the one before, for a search by meaning.

**An `undo` can read why it is played:** `stopped`, and `failure_reason`.

**`\r` is written in a text.** A test made from a run whose texts held one (`leash test --from`) wrote it already, and was refused. `return` at the end of an `fn`, and
`expect result[1] == …` in a test, are answered with what to write.

**What Claude Opus 5.6 and Sonnet 5.6 read back from the cache is counted at its price**, a twentieth of the input's and not a tenth.

**Code an agent writes may speak to the hosts you name: `sandbox { root: "work"  network: ["pypi.org", "files.pythonhosted.org"] }`.** It had no
network at all, and still has none beside this: `curl`, `git`, `pip` and `npm` go out through the engine, which opens a connection to a named host
and refuses the others by name, under your policy's `egress`. Never to an address of your machine or its network, unless `egress allow` names it. So an
agent installs a package and uses it: `run_python` finds what is in `work/.venv`, `run_js` what is in `work/node_modules`. What a call spoke to is
on its record. Say `untrusted` after the list where anyone may write (`github.com`). Folders left by an engine that was killed while its code ran are now cleared.

**A `call` whose answer nobody reads needs no name: `call post_note(text: "Deployed")`.** With `-> name: Type` left out, whatever the tool answers is
kept in the journal and read by no step. It is a failure when the tool fails, as before.

**A test says when its run was never let in.** With `access` and no `as owner` on its `run` line, an `expect` that read a note said that the note was not
defined. It says now that the run was refused, and how to say who runs it.

**A page to talk on: `expose "/guide" as visitor { … page: chat }`.** Each message begins a run, and its answer, its questions and its files stand under
it. An input `thread: Text` is given the name of the conversation, for a `session`; an input that is a list of turns is given what was said. Nothing else to write.

**A browser follows one run without your key: a pass.** `POST /desk/runs/{id}/pass` gives one, good for ten minutes or as many as you say, that opens
that run to look at (`…/events?pass=…`) and does nothing else. `use tools { pass }`, then `call pass(run: id, at: "/desk") -> p: Text`, has the program give it.

**Smaller:** a tool `-> HttpReply` answers with the status of what the service sent, so a program tells a 422 from a 409; `.from_html` is the words of a page;
`queue.figures()` counts what is ready by priority (`ready_urgent`, `ready_high`, `ready_normal`, `ready_low`).

**So does whoever calls an address of your own: `route post "/api/chat" as visitor { … streams: answer  reply: text }`.**
The body is the words, as they are written: what a page reads with `fetch` alone. An answer that a check refuses after it has begun, or a
run that fails, breaks the body off without its end, so nobody takes half an answer for a whole one. With `reply: json` the caller is sent
the same events as from an `expose`.

**The calls of one turn go out side by side.** A model that asks for three searches in one answer waited for each in turn. Those that only read
are sent together now, up to eight at a time, sub-agents offered as tools too. A call that acts, that somebody approves or that a limit counts keeps
its place, and the journal keeps the order the model wrote them in (`tools.together` names those that went at once).

**A service that takes its key in the address: `query: "api_key"`.** It is put there as the request leaves, and stands in no message and no journal. A tool may call
the `url` itself (`get "?engine=google&q={question}"`), and a `///` beside a tool's input is told to the agent.

**What an embedding model made is kept from one start to the next.** The vectors of a source's passages and of what a memory holds are in `board.json.vectors/`
beside the board: a program started again sends the question alone, and a file that changed is sent where it did. Nothing stays there of a subject that was erased.
`recall by embedder of problem` compares a question with that field, and sends nothing else of the record.

**A program's own numbers on `/metrics`.** `use tools { count }`, then `call count(name: "refusals_total", labels: Map { "reason": why }) -> n: Int`
adds to a counter a Prometheus server reads beside the engine's own, and each `metric` of the `team` is there as `leash_figure{name="..."}`.

**A table on a web page reaches the agent as its rows.** `fetch_page` drew tables with lines, cut at 120 characters: a link's address in a cell came in
pieces over several lines, and no agent could follow it. A row is one line now, `| Basic (https://…) | $5 |`, in fewer words.

**A program reads what a task used.** `work(draft).tokens_in` and `work(draft).tokens_out`, beside `turns`: to show it, keep it, or stop at it.

**A workflow says what its inputs must meet, in its own words: `require priority >= 1 else "a priority is from 1 to 5, not {priority}"`.**
- It is looked at before there is a run: a caller is answered 400 with these words and nothing else, `leash run` prints them, a signal is refused, and
  an agent that has the workflow as a tool is told and may call again. Before, a number out of range was given an id, and its run failed.
- In a test, `expect refused "not 9"` waits for the words.
- A method of the program's own (`impl … for …`) can be called there, and in `one per`, where it was "unknown" when the run began.

**`schedule at start as owner`: a run each time a server starts**, to tell a service the address it is to call.

**`leash serve … --says yes`: what the runs `say`, in the server's log too**, each line with the id of its run.

**`leash run --stream yes` on a terminal shows the last answer once**, not as it came and then again as the result. In a pipe the output is as before.

**Debounce, batch, throttle, singleton, idempotency: where each is in Leash.** A table in *Workflow patterns*, for whoever knows them by those names,
and `examples/patterns/bursts.leash`, with a test of each.

**Try until it works: `on fail transient { retry unlimited backoff 2s up to 5m }`.** Only for a kind of failure, and only with a wait between two tries. `leash status`
says that such a step is `retrying`, with the moment of the next try, where a `call` that was held back read `failed`.

**The most rounds of a loop may be worked out: `repeat up to rounds until …`.** The number is held to `limit rounds`, since a caller may have given it. What a loop
hands out after `until answer != none { … yield answer }` is no longer said to be perhaps `none`.

**A run needs only the keys it uses.** Where the agent is chosen as the run goes (`by: if hard then opus else haiku`), a key is looked at in the turn of the agent that was
chosen, and not for every agent the program has.

**A test says what an agent did not load: `expect !loaded refunds`, `expect !read refunds "terms.md"`**, and how often (`2 times`).

**Cancelling a run cuts its model short.** What it was writing is not waited for; a tool that was called is.

**What a program meets in tests is closer to a run.** These may turn a test that passed into one that fails, and each names the line:
- a run that failed, where no line of the test says that it does (`expect failed "…"`), fails the test;
- a 404 is `none` for a tool whose answer may be `none`;
- a wait between two tries of more than 100 seconds is passed with `later`; a step tried a thousand times ends the test;
- a signal that nobody took is let go of after seven days, as the inbox does;
- a `given id = …`, a number or a run's id that no step made fails the test;
- a call whose answer is still to come (`takes 10s`) counts as called;
- the last `given` of a memory is the newest, so a `recall` gives it first.

**An endpoint refuses what it would not read.** A body with a field beside `inputs`, or an input the workflow has none of, is a `400` at an `expose` and at `POST /runs`:
it was passed over in silence. Where anybody may call (`open: yes`), a run that failed no longer repeats what a service answered.

**Smaller things the eighth readers met.**
- A server takes up the runs of one that died within 30 seconds, and not at its next full look, ten minutes later.
- A sliding limit is exact when many calls come at the same moment: a few too many went through.
- `leash versions migrate` moves a run that waits for room under a limit, or for its next try.
- `hold account(id) within wait * 1s { … }`: the time is worked out.
- `recall` and a task's `similar(…)` take `top` up to 1,000, and the vouch of a memory that a step reads covers its fields.
- An `api` whose `url:` has a query (`…?key=…` in a variable) keeps it beside what its tools send. A webhook that sends its JSON as a form is read.
- `HttpReply` may say more of its type (`text/plain; version=0.0.4`); a wrong one is refused in the step that returns it.
- `GET …/events?after=N` goes on from an event, for a reader that cannot send a header.
- Pages written in another alphabet than UTF-8 are read as what they are.
- `leash emit` says which key is missing before it takes the signal, `leash run --quiet` asks nothing and exits with 2, and `leash doctor` looks at the keys a run may need.
- `leash costs` and the page of a run count a call once.
- The checker says what to write for `env("X")` inside a text, for `{error}` in a hook, for a task's name used as its result, and points at the line at fault in tests and in
  texts of several lines.

**What the ninth readers met.** They wrote sixteen published workflows from the book alone.

*A test is closer to a run*, so these may turn a test that passed into one that fails, and each says why:
- An earlier run of a test that failed while a later one was played, or after it, fails the test, unless a line says that something failed.
- A `judge` line whose turn never comes fails the test, as a `task` or `tool` line did.
- The pause between two tries goes by on the test's clock: in a `race` against a `wait`, thirty seconds between two tries were none.
- `later` under the last run is time for the earlier ones too. A `once by` call cut by its time is one call, as it is in a run, and a call that was out when the run was
  cancelled is on record. `run_id()` gives one id for the whole run.

*What a run keeps*
- Two runs that changed the same record: where it was found with `recall … where` or `similar`, the later one wrote over the other's change. It is told, as where it is read by its key.
- A conversation is never refused for being long. Past 64 KB its turn could not be kept, and the run failed. It may weigh 512 KB now, and past that its oldest turns go.
- A waiting run is moved to a new version (`leash migrate`, `migrate waiting runs auto`) only if every step it has played is the same: the inputs of a `call`, and a `let` its next steps read, were not
  looked at. **In 2.8.0 such a run went on, on the new version, with what the old one had worked out.**
- `leash cancel` with no server running begins what an `undo { spawn … }` says. It said that the run was wound up, and began nothing. What could not be undone is printed, and it exits with 1.

*What a service said*
- Of a tool's `fails` lines, the first that matches decides: an `as ok` further down won over it. Words are looked for in what the service said, whole, and not in the engine's own words
  for a service that gave no answer. `fails 500 as ok` works for a tool `-> HttpReply`. `fails 4xx` is answered with what to write.
- A tool `-> Text` gives the text the service sent, as it came: a text that looked like JSON was written anew.
- How often a call was sent is on the journal (`tool.resent`), where it was more than once.
- When a model's service fails, the next attempt does not tell the model of it, address included: only what was wrong with an answer is said again.
- An answer that is a word the program uses (`answer`, `reply`) is the answer.
- `.from_html` and `fetch_page` keep a paragraph on one line. A page that says its encoding in its first line (`<?xml … encoding="…"?>`) is read in it.
- A certificate that is signed by an authority this machine does not know is said to be that, with `SSL_CERT_FILE`.

*What an agent did stands*
- A model that called its tools and ended without a word was asked again from the start, and could do it all a second time: a customer read two replies. It is asked for its words now, in the same
  conversation. A task that does start again is told what its earlier attempts did outside the program, call by call.
- The words of a tool's rule (`require … else "the reply holds a secret"`) were told to the model as what must hold: "A call is refused unless: the reply holds a secret". It is told that a call is
  refused with these words. **This changes what a model is sent.**

*Judges and loops*
- A judge is sent the `system` text of its agent. It never was: "You read copy as the shop's owner would" was written, and no judge read it. **Verdicts may change.**
- `ensure judge by critic rubric voice with [price_list]` shows the judge what it needs for each criterion. Any judge may be shown texts; a local one was told that it cannot be sent pictures.
- A workflow that a loop runs by name is told of the loop what a task in its place would be: `untold` reaches it, and one that answers what somebody just said is not told to end the loop.
- `depth: 4` also bounds runs that begin one another through a signal. Such a ring was refused whatever was written.

*What is said*
- `leash serve` writes in its log which run failed, at which step, and of what kind (with `--says yes`, why).
- A caller of an `open` endpoint is told no address of a service that could not be reached.
- `leash check ../other/main.leash` checks that file: it checked the program of this folder.
- `system: voice(who)` takes a text with inputs, in an agent. An `import` is no longer blamed for a fault further down. A list begun with `?? []` keeps the type of what is added to it.
- A run is asked for the keys of the agents it can reach: another workflow's agent held it up. Where it chooses among agents, it is said that the key of one is enough.
- `fails "refusal"`, `"content_filter"` and `"refusal: cyber"` in a test are `declined`, as they are in a run. A model that makes the same faulty call four times running fails as `validation`.
- `for f in FEEDS { … }` and `say (a + b).join(", ")` are read as written. A `let` at the top of a file, `signal "message.received"`, `timeout:` in a workflow, `.at("name")` on a text,
  `https://` in `egress allow`, `expect begun` of what a `run` played, an agent that reads the web and writes: each is answered with what to write.
- `page: chat` for messages that stand on their own takes `thread: Text` and reads it nowhere, with no warning. `call read_file(from_line: …)` for the line after the last gives `""`.
- `expect event tool.failed` is answered with the events there are. `work(t).calls` ends an answer that it cut with `…`, and the steps of a run that is over are not shown as not begun.

**A model that was lost is asked again where it was.** An agent that had made nine calls and lost its provider before the tenth began its task
anew on the next attempt, calls and all. It goes on now: `on fail transient { retry 3 }` asks for the turn that was lost, with the
conversation as it stood. **`timeout: 3m` on an agent** is the most that one whole answer of its model may take, where `quiet` only sees silence.

**A conversation may keep what the agent looked up: `session chat by person { window 10 turns  calls }`.** Each turn holds the
tools that were called for it and what they answered, and `history: chat` sends them with it: a second question can be about what the first one found.

**A failed run goes on from what failed: `leash fork . run.jsonl --failed --to again.jsonl`.** Every step that ended is
kept, also those beside the one that failed, in other items of a loop or in a workflow it ran; those that failed have
their attempts anew. A call whose outcome is not known is sent again under the key it had, so nothing is charged twice. Over
HTTP, `POST /runs/{id}/fork` with `{"failed": true}`; in a test, `fork failed`.
In a test of several runs, a line under a run now answers before one under another whose `when` holds too.
`leash test --from` writes a test of such a run without the tries that failed. It also wrote a wrong `given` line for a `once`
tool asked twice in one run, and a wrong result where two workflows have a task of the same name: both fixed.

**A judge is never told which verdict ends the loop.** In a `repeat until verdict.ok`, the task that gives the verdict was
told "your result must make this hold" when the round also yields the verdict, when it reaches the condition through a `let` or an
`if`, or when the round yields nothing. It is told nothing of the loop now. An agent that ends the loop on its own word (`until
step.done`) is told what the loop waits for, and no longer that it must bring it about. **This changes what a model is sent**,
and loops judged by a model may take more rounds: their judge says no more freely.

**A file is sent, and not its path.** An `api` tool with an input that is an `Image`, a `File` or another file sent the path it
has on this machine, in JSON. It sends the file now: alone with `body photo`, else as a part of a form (`multipart/form-data`).
An agent may send the files of the program and those it was given, no other, and none that holds keys. **A file in a `get`, a
`delete` or inside a record is refused by `leash check`**: the address of a file is a `Url`, its name a `Text`.

**A tool that is not connected is tried again.** One refused connection, and a run of several days never called that tool
again. It is left alone for 5 seconds now (a minute where the service itself says it is not connected), twice as long each
time in a row, 10 minutes at most. And `on fail transient { retry 5 }` holds for a refused connection, where nothing is written
for `unavailable`: a service that is started again is back in a moment.

**Work begins at its moment.** An item put off until 9:00 began its run when the server next looked: up to a minute later, more after a
restart. `leash serve` looks every second, and at the very moment. Several servers on one folder begin one run for it.

**A stopped workflow is wound up wherever it stands.** `leash cancel` did not play the `undo`s and the `on cancel` of a
workflow that was being run in a round of a `repeat`, as an agent's tool, inside a `race` or while it followed something. What was booked stayed booked.

**Signals are heard in the order they came**, also by a `race` between two of them in a loop: which way was written first decided, and
the second message was often answered before the first.

**An answer is held to its type when it is given.** A record, a list or a choice of the wrong shape was recorded, and the question
asked again without a word. `leash answer`, `POST /answers` and an exposed workflow refuse it, and say why. A shape without parts is given by
its name alone (`Accept`), also by a model.

**What is given up is closed.** The losing way of a `race` and a step past its `within` close their connections, so a model stops writing
what nobody reads. `within` holds `fetch_page` and `web_search` too. An address a caller gave that is refused fails at once: it was tried six times.

**An answer is gone through while it is written: `for s in reply.sentences as it comes { … }`.** Right after a task, the loop begins
on each sentence, line, paragraph or list item as soon as it is whole, while the model writes the next: a voice says the first
sentence without waiting for the last. What comes has passed no `ensure` yet, so the compiler refuses in it what acts `once`, and questions
to a person. If the answer is refused, what the next one says too is not done again. A test plays the task, then the loop. And a text
has `.sentences`.

**A limit may have what goes over it wait: `limit turns 60 per 1m else wait`.** A model's turn or a call that does not fit the
window goes out when there is room, counted for all runs together, and nothing fails. The wait is on the journal, a long one parks
the run, and `leash status` says under which limit it waits. What can never fit is refused at once, as before.

**An agent hands in what it has on its last turn.** It is told that it is the last, and to say what it could not find out. Before, an
agent that went on looking until its `max_turns` lost all it had found. One that answers in words and never calls `submit` is
told that its next words are taken as the result, and they are: it was asked again until its turns were gone. An answer that
is the JSON of the result is taken at once. **This changes what a model is sent** on those turns, and on no other.

**`notify owner "..."` is a step**, told once, and no longer only an action of a hook or an `on fail`.

**Settings of the machine.** `let bucket = env("CLAIMS_BUCKET", "claims")` reads a variable, once, onto the run's record. A name that ends in
`KEY`, `TOKEN` or `SECRET` is refused there: a key is named where it is used. And `model: SUPPORT_MODEL` takes the model from a
variable, as `url:` and `key:` do.

**What a program remembers is read and written by a step.** `recall people(id) -> found`, `recall cases similar(problem) top 3 where cases.open ->
near`, `remember people(id) { visits: people.visits + 1 }` and `forget people(id)` need no agent. A field worked out from the record is worked out
again on what another run left, so that a hundred runs at once count a hundred. A task's `reads` takes the same `where`.

**Addresses of your own take more.**
- A `route` takes files: a form that sends its fields in parts, or a file in JSON; the body may then be 16 MB.
- `scripts: [chat_js]` lets a file of the program run in a page, and nothing else. `HttpReply` has a `type` (`"text/csv"`).
- A path may have a point in its words: `/feed.xml`.
- `verify: WHATSAPP_VERIFY` in a `webhook` answers the `GET` with which Meta asks whose address it is.

**Tools that are not yours to change.**
- An input may have a default, `most: Int = 5`; an `Accept` header may be said; an answer is read in the letters its service writes in.
- A picture or a zip is no `Text`: a tool that gives text fails on it, where it gave broken letters.
- A tool whose address comes with the call follows redirects, each held to the same rules. `egress allow ["http://*"]` lets it go without
  `https`. A refused address can be skipped, the agent is told why, and other addresses stay open.
- A program of the machine takes variables (`env: [GH_TOKEN]`) and paths outside its folder (`paths: any`). **One that ends with 1 and
  prints nothing has failed**, but for those that look for something (`grep`, `diff`).
- An agent says how often one request is sent: `tries: 2`.

**A model's answer that breaks off is not taken for the whole.** The connection closed in the middle of a stream, and half a text was the result.
It is a `transient` failure now, and asked again.

**Text from anyone, however it is wrapped.** A mark on a field of a record inside a list inside a record was not followed. It is, and some programs
that `leash check` let through are refused: **their agents could be told what to do by a stranger**. `leash analyze` also says where text that comes in by an `open: yes` door, and
is not marked `untrusted`, reaches a tool that acts (`open-input`).

**Other runs.** A `spawn` waits for the run it replaces to wind up. A run is found by its id also once another has its place. `--model` holds for the
runs a run begins. `leash status` lists the `call` steps, and says that a run is paused from its first moment.

**Tests that waited for nothing.** An answer after `then` that no call asked for fails the test, for tools as for tasks: they are counted for each set of arguments, and
some of the programs in `compare/published` had it wrong. Where it stands there to show that nothing asked for it, count the
calls: `expect called charge 1 time`. A test that waits without end stops after 10,000 waits and says why.

**The words of a `fail "…"` reach the caller of a `route`**, as those after the `else` of a check did: they were replaced by "something went
wrong here". The run's record has them apart, as `fail.given`.

**A plain refusal is an answer.** Where a service refuses a `once` call with a 4xx, nothing was done, and the agent is told so. It was taken for a
call whose outcome is not known, and set aside.

**Smaller.** `leash run . "Ana Lee"` gives a text to a workflow of one input. An assistant that uses a program over MCP is given the result, where it
had the whole run as text. A variable set in one branch only is optional after a `hold`, as after an `if`. A choice between words may stand in a path.

**A `route` reads the headers of a request**: `headers: { browser: "User-Agent" }` gives the input `browser`. `Authorization` and
`Cookie`, which hold a key, are refused. A call of an `expose` that sends its inputs bare is told that they go under `inputs`.

**Tests that passed and should not have.**
- `task t returns "a" then returns "b"` fails the test if `"b"` was never asked for.
- A task whose words are sent as written (`prompt:`), and that calls tools, says what it answers after them. It passed with nothing handed in.
- `expect called send 2 times` says, when it is false, that a call made again after it failed is one call.

**`one per` holds where a workflow is begun, so it is refused where it would not.** Played with `run`, or as an agent's tool, a
workflow that is `one per` account was played twice at once for one account, and nothing said so. `spawn` it, or hold a `lock`.
`one per "drive"`, a fixed text, is one run of the workflow at a time.

**Smaller things.**
- `read("notes.txt")` in a program gives the whole file: it was cut after 200,000 characters.
- `leash fmt .` leaves the folders that begin with a dot alone. It rewrote the versions kept for runs under way, which could then never go on.
- `answer: [tool]` takes a tool's answer that is a JSON text where the result is a `Text`.
- `List<Row>.from_json(text)` reads a JSON list as records.
- A JSON body of a `route` may hold fields the workflow has no input for, as a form may.
- Whoever calls an endpoint that is `open: yes` is no longer told the names of steps (`unchecked`).
- A file an agent hands in has to be there: a made-up path was taken.
- A wait with no `timeout` is no longer shown as one until 2036: `leash runs` and `leash status` give the moment the run goes on.
- `leash fork` prints the command that plays the fork as the role that began the run. `leash doctor` no longer says that an `api` with no address, or the
  commands of this machine, are for tests only.
- `wait for signal go timeout days * 1d` waits for as long as the run works out.
- Awaits that follow each other may be written in any order.
- A program of `tools cli { allow: [git] }` may be given `main..HEAD` or `v1...v2`: two dots between names are not a path.
- Clearer refusals of `fn f() -> Int = { let … }`, `let x: T = race { … }`, `model: A_VARIABLE`, a typed `let` in an `fn`, a style sheet's braces in a text, and
  a record taken apart as a tuple.

**A tree of runs.** A workflow may `spawn` itself, each part a run of its own, and says how many may begin one another:
`depth: 12`. It was refused, whatever it said. `spawn archive(note)` and `run archive(note)` no longer need a name for what
they give.

**Small times.** `now("ms")` reads the moment to the millisecond, `.add_seconds`, `.add_ms` and `.ms_until` go with it, and
`wait 200ms` is a wait.

**A run is named by what it is of.** Where a workflow is `one per` customer, `/runs/account("ana")/answers` answers her run
without its id, and so does every route that takes one.

**A missing key is asked for.** `leash run` at a terminal asks for it, shows nothing of what is typed and writes it nowhere
(Linux and macOS).

**`task`, as the name of an input.** `delegate(task: Text)`, `let task = ...` and `for task in tasks` are taken, and so are
`agent` and `workflow`. Callers send these words, and a program had to ask them for another.

**Nothing, as an answer.** `"value": null` answers a question that asks for a `Json?` or another type that may be none. It was
refused over HTTP. Given to one that may not be, it is refused at once, in place of being asked again.

**An agent sees a workflow it may call by the workflow's own name.** `tools: [make_banner]` was shown to the model as
`workflow_make_banner`, a name no goal speaks of. One named as a tool of the engine (`calc`) keeps the prefix.
**This changes what a model is sent.**

**A person answers in place, and is told at once when an answer cannot be one.**
- At a terminal, a question that wants a text or a value takes it as it is typed; one of a few words lists them;
  `yes` and `no` answer a `Bool`; what cannot be an answer is refused with the reason and asked for again. A text
  shown with a question is shown whole. Esc pressed twice stops the run.
- **`leash run --stream yes` shows the words in the tree**, under the step that writes them, and asks its questions
  there. Before, the words were printed into the tree, and `--stream yes` alone ended the run at its first question.
- **A question says what its answer must be: `ask customer -> nights: Int { label: "How many nights?"  ensure nights <= left
  else "At most {left}" }`.** The words are shown with the question; an answer that does not hold is asked for again, with
  the reason. A loop around the question did that.
- A wrong answer (not among the choices, not of the type) is refused to whoever gives it: a `400` on the
  server, on an exposed endpoint and a page too. **This changes what a client sees**: it was recorded, and the question asked again.
- A question that gives a `T?` may be declined, on a page, at a terminal, or with `reject`: it gives `none` and the run
  goes on. Declining it ended the run failed, and a page offered "Rather not say" beside every question.
- `leash answer ... --value Alice` takes a bare word where a text is wanted.
- `always` keeps who said it and why. An agent stopped by a person's `reject --always` on a rule that says
  `refused skip` is told so, with the reason, and goes on; its attempt failed before.
- When one turn asks for several calls (`refused skip`), each goes out once it has its yes, not when the last is decided.

**A number drawn, the run's own name, and two moments put in order.**
- `let n = random(1, 6)` draws a whole number, both ends included, and `let me = run_id()` is the name the server and
  `leash status` know the run by. Both are on the journal and read back when the run is played again, as `uuid()` is.
  A test says what they give: `given n = 4`.
- `a.is_before(b)` for two dates or two moments, and `a.seconds_until(b)`. The compiler's advice was
  `a.minutes_until(b) > 0`, which is false when `b` is thirty seconds later.
- `quota { weight tenant.share }`: a tenant's share of the server, read from its own profile. There was one number for all.

**A step of the program is given all of what a tool answers, or fails.** `read_file`, `run_python`, a program of `tools host`
and a web page were cut for the program as for a model, at 64 KB to 200,000 characters, with the notice inside the value. A
`call` now takes up to 10 MB and says so past it. A model is given the beginning, as before.
- A tool declared `-> File` keeps any answer as a file (a CSV, a JSON, an archive), up to 512 MB. A CSV was taken for the file's *path*.
- A tool that gives a `Text?` and answers `null` gives `none`, not the text "null"; a field left out equals one that is `none`.
- A model server that answers whole where a stream was asked for is read. The turn was asked again until the task failed.
- An empty text handed in for a `Text?` is `none`. It was refused, or kept as `""`.

**An agent that writes code has a folder of its own.** `tools: [run_shell(folder: "work/{me}"),
edit_file(folder: "work/{me}")]` keeps the engine's tools for code and for files to one folder, for one run (`let me = run_id()`), one
agent or one customer. The program gives it; the agent is not told of it and cannot write another.
- Where the folder is a git repository, the code reads its history and cannot write `.git`. Before, a folder with a `.git`
  or a `*.jsonl` file of data was refused.
- `sandbox { memory: 8 GB  file: 256 MB }` gives a build more room.

**Your words, sent as they are: `prompt:` in place of a task's `goal:`.**
- The model is sent what is written and nothing of the engine's: no list of values, no checks (unless the text says
  `{checks}`), no `calc`. For a `Text`, what it answers in words is the result, with or without tools.
- Every `ensure`, limit, mask and gate applies as before, and a refusal is told at the next attempt.

**Smaller things people met who had only the book.**
- `leash run` asks for the keys of agents only when the workflow it plays may ask a model; `--runs DIR` alone keeps the run there.
  It asked for every agent's, and left `--runs` aside without a word.
- A model that hears may hand in a `Text?`: `none` when nobody speaks.
- `tools host { root: "." }` takes the whole path of a file inside the root, as a run is given one. A link, `..` and any other are refused.
- An `expect waiting` above an `answer`, a `later` or a `signal` says how the run stood there. It was judged at the end.
- `check` refuses the address of a web socket for an `api`, and says how a lambda is written to who writes `(x) =>`, `(x: Int) =>` or `(i, (a, b)) =>`.

**Fixed in runs that hear each other.**
- With `one per`, a run that hands over (`begin again`) was for a moment "not there" to who asked its `status`, and a
  signal that arrived in that moment waited for the next. It is there throughout, and hears it at once.
- One listener that cannot begin (its `one per` is empty) kept the others from their signal. They begin, and the answer to the
  signal says which did not and why.
- A way of a `race` that only waits is looked at when its moment comes: up to 2 s late before. A `call` let go of because
  another way won is stopped, not failed, so its workflow's `on cancel` plays.
- `HttpReply` under `reply: json` sends JSON as JSON, where it was a text that held it. A JSON body under the name of a
  form (`curl -d '{...}'`) is read.

**Tests.**
- **A `wait` of an hour or less moves the test's clock, in a `race` too.** It went by and `now()` stood still, so a loop
  that gives up after an hour never did in a test. **This changes what some tests see**: a race of two short waits needs no `later`.
- `later 90m` lets the whole of it go by, also where a question was open already. When two waits ended within a
  millisecond, it could jump over what followed: a test failed one time in twelve.
- `expect result == none` on a run that failed or waits fails, and says so. It passed.
- `when` reads a `Json` as the program does (`block.at("text")?.text`), and `given` between two runs, before an `expect`, belongs to the run above.
- Errors point at the value that is wrong, not at the line's first word.

**A workflow at a plain address: `route get "/tickets/{id}" as visitor { open: yes  reply: html }`.** The request begins a run, and
what the workflow returns is the answer: JSON, a page, or a `HttpReply` that says its status and where it leads. Inputs come from
the path, the query, a form or a JSON body (`body: order` for a whole one), each read as its type. For your own pages, a service that posts JSON
where you tell it, a link in a letter; `"/"` is the front page. No script runs in a page, and a `location` leads to this server or to a host `egress` allows.
- `text.to_html` writes Markdown as HTML with nothing of the text used as a tag; `text.escape_html` shows it as it is.
- `keep journals last 1000`, in a policy, keeps the newest so many finished runs of each workflow.

**`leash serve --trace http://collector:4318` sends what its runs do to an OpenTelemetry collector, while they do it.**
Only `leash run` and `leash trace` could. Each span goes once, some seconds after its step ends; a collector that was down is
sent what it missed; a run a person keeps waiting shows what it did before.
- `--trace-words yes` (`serve`, `run`, `trace`) adds what the models and the tools were given and said, in the form of
  OpenTelemetry's GenAI conventions. Left out unless asked for, as before.
- A request with a `traceparent` header begins a run that is part of the caller's trace.

**Going back past a step that never ended.** `leash fork ... --set answer='"yes"'` hands in what a step was to give that
failed, or that still waited: the fork goes on from there. A step of a loop is `part[0]`.

**A model that declines is a failure of its own: `declined`.** `on fail declined { use other }`. It was read as an answer of the
wrong shape, and asked again as many times as there were attempts.

**A test says which ids a run makes: `given order_id = "t-1"`**, for `let order_id = uuid()`; a list for those made one after the other.
A test made from a recorded run says them.

**`record: result`, on an agent, keeps its words out of the run's journal**: what it was asked, what it said, and what its tools were given and
answered. What it hands in, its turns and their cost are there. A task cut short begins again, so such an agent has no tool that acts.

**A workflow may run itself.** `depth: 6` among its settings says how many of it may stand inside one another: a long text cut in
pieces and each cut again, a question that raises others. An agent may be offered the workflow it works in, and hand
parts of its work to others like it; the deepest is not offered it. All forty-three published patterns of control flow
are written now (recursion was the one that was not).

**Smaller forms the outside readers missed.**
- `backoff 2s by 3 up to 1m`: how many times longer each wait is than the one before it (twice, where nothing is said).
- `work(task).turns`: how many times its model answered.
- `headers { "X-Team": "growth" }` in an agent: what a gateway, or a remote agent, wants said in every request.
- `post "{to}" body payload`: one input sent as the whole body of a request, as it is.
- A `wait`, a `timeout` and a `follow` may last 10 years (90 days before).

**A list written with another in it.** `[first, ...others]`, as in a record `{ ...before, state: "paid" }`.

**A run goes on without a workflow that failed.** `run opinions(product) -> said { on fail { skip } }`: `said` is none, and
`work(said).failed` says why. What the workflow did is undone alone, and its own `on fail` is played. A `call` had this;
a workflow needed a loop over one item, `isolated`.

**An agent that remembers a conversation may act on it.** `reads: [chat(who).vouch("only the account's owner is
signed in here")]` says, in words `leash check` lists, why what was said in a session may be read beside tools that act.
What a task reads of what is kept can be given to its tools too: `reads: [profile(who)]  tools: [refund(order: profile.order)]`.

**Signals sent at the same moment to one `one per` run are all handled.** Some were answered `lives` and then
left, when they came as the run ended. (In no version published.)

**Going back by the name of a result.** `leash fork --before joke` finds `run a_joke(topic) -> joke`, and `--set
joke='"another"'` changes what a `run` handed in.

**Smaller things.**
- A `match` as the last step may return in every arm. A name given one of a few texts (`let (s, why) = if ok { ("ok", "") }
  else { ("no", why) }`) keeps them, and stands where that choice is wanted.
- A `Text?` is streamed as it is written. A caller of an endpoint does not read a provider's address in `error`.
- In a test, `later 3h` stops at each moment waited for on the way; a run that is `one per` something may be played
  twice; `answer x when n == 2` passes over a question that has no `n`.
- A bound of thousands of words (`ensure r.words <= 4000`) is no longer said to the model as a length to write.
- A fork, or a move, of a run that has just ended or stopped to wait is no longer refused as "being played" in the
  moment it takes to be let go.
- Messages: `.first(5)` on a text names `.first_chars(5)`; a text where a number is wanted is shown in quotes; `{1,6}`
  in an ordinary text says to write a raw one; `shop.order` in a task or a test says to name the tool alone; a tool
  with no words is told where they go; an index (`p[1]`) in what each item becomes names `.at(1)`; a test's
  `when` written after its answer is told where it stands; a script line never reached in a loop says why; the name of a `match`
  is pointed at on its own line.
- The book lists every method of a text and of a list. Forty were in the specification only.

**What was done for nothing is put right.** `undo { call cancel_hotel(key: key) -> gone:
Text }` next to a step says how it is taken back. When the workflow fails, or is stopped,
the `undo`s it reached are played, the last first, each once, a crash in the middle
included. One that fails is told to a person, and the others are still played.

**A `call` has a policy of its own.** `call charge(...) -> receipt: Text { on fail
transient { retry 5 backoff 2s }  on fail { skip } }`: tried again under one key, so that a
service does it once, or gone on without. `calls { within: 20s  on fail transient { retry 5 backoff 2s } }`
says it once for every `call` of a workflow.

**A run that lives for years.** `begin again(points: now)` ends a run and begins a fresh one of
the same workflow in its place, with an empty journal. Signals that nobody took go on
with it, and none is taken twice. It is the way to write an account, a subscription, or a
reminder at an hour each customer chose. `let read = events()` says how much there is on the run's
record, for a run that begins again when that is much.

**A loop that keeps its condition to itself.** `repeat until left == 0 untold { … }`: its tasks are told
neither what the loop goes on until nor what its rounds gave.

**A server that stops cuts less.** In the last third of `--drain-timeout`, `leash serve` begins no
new step, model turn or call: what is under way ends, and the next start goes on from there.

**Go back with what was gathered changed.** `leash fork ... --before age --set named='[...]'` gives a
`let` another value in the new run, held to its type: until now only an input or a step's result could be
changed. Over HTTP too.

**A test says how long an agent's tool takes.** `tool lookup takes 20s returns "wet"` holds for a call an
agent makes, so a test can stop a task while its tool is at work. The log of the task then says `stopped
before it answered`, for real too, where it said the tool had failed.

**Tests of workflows that speak to each other.** A run left waiting goes on beside the next runs of its
test: it hears the signals they give, answers with its own, and its time runs out as theirs goes by. Until
now it stayed as it was. `leash test --coverage yes` counts what each run of a test played for its own
workflow, where it counted only the first one's.

**A schedule says how late it may begin.** `schedule cron "0 2 * * *" as owner late 12h` still begins the night's
run when the server was down at two and came back by two in the afternoon. Without it, a quarter of an hour, as
before; a server that passes one over now says so as it starts.

**A test has another service call.** `run greet from webhook "/github" "issues" { action: "opened", ... }` plays
the run that a webhook begins, and `webhook "/stripe" { ... }` is a call that comes while the run waits. The
body may be a file that holds a true one.

**A test goes back in a run.** `fork before write with plan = "water"`, under a `run`, plays that run again
from there with something changed, as `leash fork` does.

**A wait for a signal in a `race` needs no `timeout`** when another way ends the race, and what it gives is
then there for certain.

**`if move == Closing { ... }`** asks which shape a value is. It was read as a `Closing` being written, with
fields. And `if note.exists { ... }` shows that `note` is there, as `note != none` does.

**`Json`, for what has no type.** `call search(query: topic) -> found: Json`, then
`found.at("results.1.id")?.text`: the answer of a service a program reads two things of, or a page it
builds for one (`{ type: "divider", divider: {} }`), with no type to declare. It is sent as JSON, and text
from outside stays marked through it.

**One run for each, and what others ask of it.** `one per user` keeps one run at a time for each
account, with notes of its own: a signal that comes meanwhile is heard by it, or played after it, in
order. `show State { ... }` is what others see of a run, and `let a = account.status(user)` reads it at
once, however busy that run is. `tell account(user) "..."` speaks to its agents, `cancel
account(user) "..." -> stopped` stops it, and both say whether somebody was there. Tests say how the other
runs stand: `given account("ana") running shows State { ... }`, `expect cancelled account("ana")`.

**A page for people.** `page: yes` in an `expose` gives the workflow a page at its own address: a form
for its inputs, what the run says and shows, its questions with boxes for the answers, and the result. It
is drawn from the program, with nothing to write: a `///` comment on an input is the help beside its box.
Callers and agents read those comments too, with each input's default.

**Fixed: an item of a parallel loop could read what another had written.** With more items than
workers, a worker's second item read the notes as its first had left them, so a result could depend
on which worker was quicker. Every item now reads them as the loop found them.

**What the program knows, the agent does not write.** `tools: [refund(customer:
order.customer)]` gives that input itself: the agent is not told of it and cannot change it, while
the policy, the person asked and the journal see the whole call.

**A person's no may be the start of something.** `approve tool_call shop.refund by owner,
refused skip "Offer a voucher"`: the agent hears the no, with the reason (`leash answer ...
reject --reason "too soon"`), and goes on in the same attempt.

**A test of several runs.** A second `run` line in a test plays a second run on what the first
left: its notes, memories, sessions, queues and locks, on one clock that `later` moves. So a test
can hold a conversation, or see that work put off for a day is done the day after. Until now a second
`run` took the place of the first without a word.

**Going back, by name and over HTTP.** `leash fork ... --before STEP` goes back to before a step, and
`--set NAME=JSON` changes an input or what a step gave, several at once, each held to its type. A server
has `GET /runs/{id}/history` and `POST /runs/{id}/fork`. **What a person answered can no longer be
replaced with `--set`**: a no made a yes let a call through that nobody had allowed.

**A yes for one run.** `leash answer ... approve --always run` lets calls like this one go alone until
the run ends, and changes no rule. `owner may change it up to auto in one run` is a bound for that alone.

**An hour where somebody lives.** `begun.next_at("02:00", "Europe/Paris")` is the next moment a clock
there says so, and `day.moment_at("09:00", zone)` that hour of a day: `wait until` takes either.

**The last word counts.** `defer edits e replacing for 10m`: an item found again while it is open takes
the new value, the new reason and the new time. It is how work is done once things have gone quiet.

**Read only when it is needed.** `reads: [chat(t) when sort == "follow_up"]`, and `similar(q) top 3 when
...`: where the condition is false nothing is read, and the agent is shown nothing.

**An item of a queue is untrusted field by field.** One field marked `untrusted` made all of an item
untrusted once it was taken: the others are the program's own again, as in any record. **The `reason` of
an item is untrusted now**, marked or not: it may be what a service answered the run that failed on it.
A program that hands it to an agent whose tools act is refused, until it says why it is safe
(`f.reason.vouch("...")`).

**Thousands of agents that each keep something.** Every note, item of a queue, memory and lock
of a program is kept on its board, one file that was read and written whole at every change. With
2,000 accounts a server played 21 runs a second, with 10,000 it played 4, and one run in ten failed
because it had waited 30 seconds for the file. A board past 256 KB now keeps its changes in
`board.json.log` beside it, and each step reads and writes what it names and nothing else: **586
runs a second with 2,000 accounts, 583 with 10,000, 482 with 50,000**, none failed (one machine, four
cores, eight callers, two notes a run). A small board is the same one file as before. Copy the two files
together. Every process that shares a board must be of this version: an older one refuses a board
kept the new way.

**Written by readers of the book.** Thirty-four workflows that Temporal, LangGraph, Inngest,
OpenAI, CrewAI, Pydantic and n8n publish were written by AI agents that had only the book and
the compiler, and said what they could not write. None was out of reach; most missed something
the first time. What came of it is above and below, and the programs, with each verdict, are in
[`compare/published`](compare/published/README.md).

**What has stopped is told from what takes long.** `quiet: 30s` on an agent, an `api` or a tool
server gives up on what has not said a word for so long: an answer that takes an hour and
never rests is waited for. A task or a `call` may have a silence of its own, and so each item of a
loop: `quiet: item.pages * 10s`. `within: 2m` on a task or a `call` is how long one attempt may take, and
may be worked out: `within: scene.seconds * 20s`.

**A chat is sent as a chat.** `history: turns.take_last(20)` in a task sends what was said before as the
messages they were, the person's and the agent's, before the task's own: a session's turns, or any list
of records with `user` and `assistant`, or `role` and `text`. Until now a conversation was written out as text
in the goal, and once more among the values the task reads. It is sent once now, and a Claude model
reads the turns before the last back at a tenth of the price or less. `.take_last(n)` is new on lists.

**What an agent may do depends on where it stands.** `tools: [look, refund when verified, search when
attempt > 1]` offers a tool under a condition, and `without: [Handoff when hops >= 2]` leaves shapes of an
enum, or choices, out of what the agent may hand in: the last round of a loop that must end, a desk that
does not hand a customer to itself. It took a task written out once for each case.

**A failure is handled by what it says.** `on fail transient when
failure_reason.contains("deadlock") { retry 5 backoff 200ms jitter }`: a condition of the
program's own, beside the kind, and waits that do not bring a thousand runs back at once.

**What an agent did can be read.** `work(look).log` is what the agent of the task `look` said and
called, for the next agent to read; `.calls` is the same for the program; `.so_far` is its answer,
or as much of it as was written when somebody pressed stop. `.failed` is why it gave nothing, where
the program went on without it (`skip`), and `.attempts` how often it was tried: of a `call` too, by
the name it gives. A task's goal and the inputs of a `call` may read `attempt`, 1 the first time.

**An agent that looks and looks again, in a test.** `task look calls search(q: "wool") then calls
open(id: "7") then returns "..."` plays one attempt turn by turn, so a test can hold a limit on turns.

**Also in the language**

- `backoff 1s up to 30s jitter`: the wait before each retry stops growing there. It grew to an hour.
- `return` may end a branch: `if known != none { return known.says }`.
- `wait n * 30s` and `wait until day` wait what the run works out.
- `for x in xs parallel n`, with `n` a value of the run.
- `api callbacks { tool tell(to: Url, job: Text) -> Text once post "{to}" "..." }`: an address
  that comes with the request, for a caller who says where to be told. It gets no key, goes
  to `https://` only, and never to this machine or its network unless the policy names the host.
- `headers { "X-Org": "acme"  "X-Api-Key": SHOP_KEY }` in an `api` or a tool server: what a service wants
  in every request, beside its `key`. A key is named, never written out.
- `ask owner when cents > 5000  auto otherwise even untrusted`: a rule that asks a person of some calls may
  hold a tool given to an agent that reads what customers write. Before, only one that asks of every call could.
- What one turn asks for is put to people together when a `rule ... refused skip` asks, as when an `approve` does;
  and "yes, for the rest of this run" answers the questions like it that are already open.
- `tries: 1` in an `api` sends a call once. The engine asks a busy service again up to six
  times by itself, which came on top of every `retry` and could not be turned off.
- A `race` no longer waits for the answer of a call that only reads, once another way has won.
- Notes and figures are read again once a lock is had, so what a `hold` checks is true then.
- When a branch of a `parallel` fails, the others are stopped where they are, and not paid for.
- Tests: `expect called refund(cents: 500) then notify_owner`, `expect called refund 2 times`,
  `expect !called refund`, `expect said "..."`, `expect failed "too many"`, `expect begun
  account(points: 40)`, `answer ok with reject "why"`, `tool fetch takes 5s returns ...`,
  `expect notified owner "not charged"`, `expect !event run.failed`, `expect emitted paid 2 times`,
  `expect emitted paid(id: "A-1")`, `expect !said "sorry"`, `expect !told reply "4111"`. An answer may be for one of
  several calls: `answer settle when order == 2 with reject "too old"`.
  One that does not hold says what the values were.
- `leash runs` says which run goes on in the place of one that ended.
- A journal given where a command takes the program is said so, and not read as a program.

**What GitHub, Stripe and Slack say begins a run.** A `webhook` is an address other
services call:

```
webhook "/github" from github key GITHUB_WEBHOOK_SECRET as robot {
  on "issues" e: IssueEvent where e.action == "opened" emit issue_opened(e.issue)
}
```

Each call is held to its signature, read as a type, and said as a signal. One the
service sends twice begins one run. What is in it is untrusted text, which the
compiler keeps from what acts. `github`, `stripe`, `slack`, `shopify`, `linear`,
`standard` (Standard Webhooks) and any that signs with HMAC-SHA256 in a header.
`leash webhook . /github --event issues --body issue.json` tries one without the
service.

**Hold the agents, and let them go on.** `leash pause . --as owner --reason "the price
list is wrong"` holds every run of the program; with a journal, that run; with
`--workflow refund`, those of a workflow. Nothing new is done until `leash resume`:
what is under way finishes, runs that begin wait at their first step, answers are kept.
Each run then goes on from where it was, an agent from the turn it was in. The same over
HTTP (`POST /pause`, `POST /runs/{id}/pause`), for a whole workspace, and with a button on
the page.

**Tell an agent something while it works.** `leash tell . runs/r1.jsonl "The customer
moved to Lyon." --as owner`: it reads this before its next turn, and before a result it
is handing in is taken. Its checks and what needs a yes stay as they were. Also over HTTP
(`POST /runs/{id}/tell`) and on the page.

**`leash runs`** lists the runs of a folder: where each stands, what it waits for or why
it ended, and what it cost.

**Look at runs in a browser.** `leash serve . --view yes` serves a page at `/view`:
the runs and what they cost, each step as it goes, why one failed, the questions
waiting for you with a way to answer them, a form to start a run and a way to stop
one. It calls the
routes the server already has, with the server's token if it has one, as the role you
pick. It is off unless asked for.

**Resources and prompts over MCP, both ways.**

- A tool can read what an MCP server holds at an address: `tool page(name: Text) ->
  Text resource "docs://{name}" "Read one page."`. It is offered, called, tested and
  held to its type like any tool; `leash tools add` writes a line for each address a
  server lists.
- A workflow that is a tool to assistants (`mcp: yes`) is now a prompt too, which a
  person picks and fills, and each of its runs a resource they can read again.
- `leash mcp <program>` gives the same tools to an assistant on your own machine,
  which starts the command and speaks to it directly: no server, no port, no key.

**Several servers, and long waits.** The runs of a `leash serve` that died are taken up by
the servers left on the same folder. A `wait`, and the `timeout` of a question or a signal, end
at their moment, where they could be half a minute late. A run that only waits costs next to nothing.

**What behaves differently**

- `previous(name)` has the type of `name` wherever in the loop it is made: `previous(total).upper` of a
  `total` made by a later `let`, `run` or `for` was found when the program ran, and is refused by `leash check`.
- A test whose program calls a tool that no `tool` line answers fails, and says which line to add.
  Before, an agent that went on after the failed call could hide it.
- `task t calls a(...) then calls b(...)` in a test goes on to `b` in the same attempt. The attempt used
  to end with nothing handed in, and `b` was called by the next. After a call that fails the attempt, it still is.
- A test sends its `signal` lines one at a time, each once the run waits again, and
  `uuid()` gives the same ids each time a test is played.
- `fails "503 busy"` in a test is a service that answered 503, by its number.
- `defer ... until 2027-01-04`, and `due`, are read in the zone of the run, and not in UTC.
- `.matches("^[0-9]{4}")` is refused by `leash check`: in an ordinary text `{4}` is the value 4, and the
  pattern looked for `[0-9]4`. Write it as a raw text, `r"^[0-9]{4}"`.
- `on fail transient { retry 3 }` beside a plain `on fail`: past its three retries, the plain
  one's `notify`, `ask` or `escalate to` is played now. The task failed there before, and
  what the plain one says at its end was passed over. A section that says how it ends (`abort`) ends there,
  as it did.
- For programs that embed the engine: `runtime::Spawn` has a new field, `context`.

**Fixed.** All of these are in 2.8.0.

- A process killed in the instant it was adding a line to a run, or taking over a run whose process had died, kept the next one waiting for 10 seconds, or had it refused with "its mark keeps
  changing hands". What it leaves now says whose it was, and is cleared at once.
- **What had failed was tried again when its run woke up.** A payment that was refused, and set
  aside by an `isolated` loop, was sent once more each time the run was played again: after an
  answer, a signal, a restart. A `call` or a check that failed is on the record, and stays failed.
- **A model's turns were counted again** when a step was played again after an answer: in
  `leash status`, in the costs, and against a `budget` of credits.
- **`leash fork --set` passed a task's checks by.** The value set is held to its `ensure`s.
- **`--stream yes` showed nothing of an answer** until it was whole, for the models that hand it in
  with a tool. The words of a result that is a text now come as they are written.
- **A run could charge twice.** A workflow offered to an agent as a tool, which failed, was begun again
  each time the run was taken up.
- **Text from outside lost its mark** through some methods (`.to_json`, `.flatten`, a lambda that rebuilds a
  record, and others), and could then reach a tool that acts without the compiler saying so. The ways found, 43
  of them, are closed. `leash check` also lists every `.vouch` now: it left some out.
- **Signals were lost.** One sent just after a run was asked for, before its first line was written;
  and one that a step heard and then lost, when another ended the wait for it.
- **Runs that never went on.** One begun by `spawn`, or by an approval that is `queued`, in a program with `use
  context`, was never given its values and stayed at `starting`. One whose agent worked beside an open
  question or wait was not taken up after a restart.
- **A run asked for was never begun.** A server clears the versions no run is on, and could take
  away the copy a run was writing at that moment, or the one it was about to begin on. The caller
  had its answer and an id, and the run did not exist. It was rare: the clearing had to fall in
  the few milliseconds in which a run begins.
- **Under a lock, a run decided on old notes.** Eight signals at once could open one
  customer's account three times, each run in its turn: it had read the note before it had
  the lock. In ten trials of eight, the account was right in five; it is now in all ten.
- **What a branch wrote to a note was lost.** After a `parallel` or a `for … parallel`, the
  steps that followed read the note as it was before, and wrote over what the branches had
  written.
- **`leash cancel` was not heard during a run's last step.** It said "cancelled" and the run
  ended "done". The run now stops, and the command says so when it came too late.
- **Two memories, one written.** A task that `remembers` in two, one of which another run had
  written meanwhile, kept the first and said that nothing was written. It is all or none.
- **A test could pass that checked nothing**, when an agent's tool was never answered.
- Waking a run was slow in a folder with many thousands of signals.
- Three tests of the project failed in a fresh clone.
- **A run of thousands of agents was slow of itself.** Before each turn the engine read
  the whole journal of the run to find that agent's part, so twice the agents took four
  times the work: with 4,000 of them, 25 seconds of processor time for the engine alone.
  It goes straight to the part now: 2.2 seconds, and twice the agents, twice the work.
- **`redact emails after 7d` left them beside the journal.** The journal lost them; the
  pieces of the models' answers kept for the live feed (`.stream`) and the logs of runs
  played in the background did not. All of it is scrubbed now, by the next `leash prune`
  or the hourly sweep of `leash serve`, for the runs you already have too. `keep journals
  90d` also deletes those logs, and counts from the run's last line even when it was
  scrubbed in between.
- **A key pasted into the reason of `leash cancel`** stayed in the file beside the
  journal, which other accounts of the machine could read. Keys are taken out of it, as
  they are out of the journal, and the file is its owner's alone.
- **What an agent did before a person approved a call was done again after it.** Once
  the answer was in, the model was asked every turn of the attempt anew, and the calls
  it had made before (an email sent, a page read) were made again, unless the tool was
  marked `once`. The turns and the answers are now read back from the journal and the
  agent goes on from the call that was approved. The same after a crash, where the
  turns were read back and the calls were not.
- A program nested very deep (a thousand brackets, blocks or `+` in a row, as another
  program may write one) ended the compiler with a stack overflow. It is refused now,
  at the place, with what to do: blocks go 100 deep, brackets 200, and a value 400
  operators long.
- An error on a very long line shows the part around the place, not the whole line.
- Branches of one run that want the same lock (`hold` inside a `parallel`, or a
  `for ... parallel 4`) could stop the run, waiting for a lock that nobody held, when
  one let go of it just as another looked: rare with two branches, common with many on
  a busy machine. `leash serve` went on with it a little later; `leash run` and
  `leash test` ended there, saying that it waits. It goes on at once now. 2.8.0 has
  this fault.
- `leash test --from` wrote that another run held a lock when it was another branch of
  the run itself, and the test could then fail.

**Also**

- `GET /runs?last=50` gives the runs written to last without reading the others, and
  `GET /workflows` says the program's roles.
- **Clearer words** for a workflow or a tool called as a function is
  (`let a = greet("Ana")`): the compiler answers with the step to write,
  `run greet(name: ...) -> result` or `call look_up(order: ...) -> result: Text`.
- `leash history` lists the signals a run waited for and what came. `leash fork --set` of a
  question says how to go back to it with `--at`: what a person answered is not rewritten, since a
  no made a yes would let a call through that nobody allowed.
- `if x == none { yield y } else { yield x }` was refused where its two branches the other way
  round were not: the type is the one that holds both, whichever is written first.
- A memory or a note of records whose type marks a field `untrusted` takes them as they are:
  the whole note had to be marked. Lists joined with `+` keep telling their fields apart.
- All the calls of one turn are put to a person together under `refused skip`, those of a
  tool that is `once` too. The book said it of every `approve`; without `refused skip` they
  come one at a time, since a no ends the task.
- `url: "{to}"` in an `api` is refused by `leash check`: it was sent to as written.
- `leash fmt` sets a line that goes on with the one above deeper than it: a tool's `require`, an
  `ensure`'s `else`, the body of `fn f(n: Int) -> Text =` on its own line, a condition that ends on
  `&&`, and the blocks those lines open. They were pulled back to the margin of the block, so
  `leash fmt --check yes` may name files that were laid out before.
- `call shop.refund(...)` is answered with the form to write, `call refund(...)`: the set's name is
  how a policy speaks of a tool.

**Other words, measured.** `leash tune . route --by coach --limit "2.00 USD"` tries
other texts for a task's `goal` or an agent's `system` against an `eval`: right
answers shown as examples, and texts an agent of yours writes from what went wrong.
They are chosen on half the cases and judged on the other half. One that does better
there, by more than chance would often do, becomes a proposal of `leash learn`: you
read the lines, approve them, apply them. The checks are never touched.

- An `eval` no longer counts a result kept by `reuse:`: it asks the model each time.

**Two agents on real runs.** `trial short_letters { agent: writer  tries: shorter
20%  by: customer.id }` gives one customer in five another agent in the place of
`writer`, always the same one, on the first line of the run. Its policies and
approvals hold for both, and the compiler checks the program with each.
`leash trial <program>` says what each gave, and whether it may be chance.

**A task's result is used again.** `reuse: 30d` in a task: a run that would ask its
agent the same thing is given the result an earlier run had, with no model called.
The same means the task's words, the model and its settings, and every value it or a
check reads. It is refused for a task offered a tool that acts. The journal says
`task.reused`; `leash reuse <program>` lists what is kept, and clears it.

**A run that happened becomes a test.** `leash test <program> --from RUN.jsonl`
writes a recorded run as a `test`: what each agent, tool, judge and person answered,
in their order, and what came of it. It is played before it is given; one that does
not pass is not kept. `--into tests.leash` adds it to the program.

- **A test says what fails.** `task write fails "529 overloaded" then returns "..."`
  is a model that was down once, `tool charge fails "503"` a service that is.
- **A tool answers in turn**: `tool job returns "running" then returns "done"`,
  counted for each set of arguments by itself.
- Fixed: a judge's answers in turn began again from the first after the run had
  waited for a person.

**A workflow is a tool for any assistant.** `mcp: yes` in an `expose` offers it over
the Model Context Protocol, at `/mcp` of `leash serve`: Claude, an editor or an agent
of another framework is given the address and calls it.

- What the run asks goes to the person at the other end as a form, when their
  client can show one, and the model is not in between.
- A run that takes longer than the call goes on by itself: `run_look`,
  `run_answer` and `run_cancel` are there beside the program's own tools.
- The key, the limit, the wait and the origins are the endpoint's.

**Tools are called on servers of the protocol's new version too** (2026-07-28, which
keeps nothing between two requests), over HTTP and on this machine. Leash finds out
which version a server speaks; nothing changes in the program.

**An agent goes on past what its model holds.** When the answers of its tools
outgrow the model, the oldest it has already read are replaced by a short note, on
the journal, and the task goes on. An answer too long by itself is cut and says so,
unless the task can go up to an agent with more room. A provider's refusal for
length does the same, for an agent that does not say its `context:`.

- Fixed: `context:` counted the goal, the inputs and the checks twice, and refused
  tasks that would have fitted.
- Fixed: with `spotlight`, the instructions of an agent changed in the middle of its
  work when a tool answered its first text from outside, which the newer Claude
  models refuse. They now say it from the start.

**Whichever comes first.** `race { … } or { … }` runs its ways side by side and
goes on with the first to end: a person's answer or a deadline, one model or
another, a tool or the customer changing their mind.

- The others are stopped as a run is: a model's turn is let go of, a question is
  withdrawn, a lock let go of, `on cancel` played. A tool call already sent is
  waited for, so what was done outside is known.
- `race isolated as lost` sets a way that fails aside, and fails once all have.
- `for … parallel 5 first 2` gives the first two that yield, and stops the rest.
- It is decided once and written down: a run that dies in a race picks up the
  same race, and one that was won stays won.
- With no name, a `race`, an `if` or a `match` hands what it yields to the loop
  around it, so an item may yield nothing: a deadline for each item is `race { …
  yield x } or { wait 7d }`.

**Branches.** `parallel { … } and { … }` runs blocks side by side, each with steps
that follow one another. A plain `parallel` takes every kind of step that does
something; before, it took `task`, `workflow`, `run` and `ask`.

**`let at = now()`** reads the time in the middle of a run. It is written on the
journal, so a run played again reads the same moment.

**Tests** say more of time and of loops: `task draft takes 20m returns …` says when
an answer comes, and `answer said when guest == "Ana" with …` answers one question
of those a loop asks.

**Held to a published list.** The forty-three control-flow patterns of the Workflow
Patterns Initiative, and the ways of putting agents together in *Building
effective agents*, are written in `examples/patterns/`, each with a test. The
appendix [Workflow patterns](docs/src/appendix-07-patterns.md) says which fit as
they are described (29), which are written another way (13), and which is not for
workflows (recursion).

**A lock can be held by the programs of a whole workspace, on several machines.**
`public lock account(id: Text)` in one member, `use finance { account }` in the
others, and one run of them all is at an account at a time.

- It is held on the NATS server that carries the members' signals, or, on one
  machine, in a file beside their runs folders. A run started where neither is to
  be found is refused, since nobody would see it hold anything.
- Nobody is let in while that place does not answer, a run that is inside goes
  on, and no lock is taken from a run because time has passed.
- `leash check` holds every member to one order, so that no two can wait for each
  other. `leash locks`, `GET /locks` and `leash org` show whose each lock is.
- A server that finds NATS started again says once more that it is up; it did not
  until it was restarted itself.

**Agents built with something else, both ways.** Leash speaks Agent2Agent
(A2A), the open protocol by which agents find and call one another, in versions
1.0 and 0.3.

- `a2a: yes` in an `expose` makes its workflow an agent to others: a card they
  find (`/.well-known/agent-card.json`), and tasks they begin, follow on a
  stream, answer and stop. The endpoint's key, limit and roles hold as before.
  A question is answered with one of the words it offers, and never by a text
  that only seems to say yes.
- `provider: remote` hands a task to an agent of any kind that speaks the
  protocol, with nothing else to write: its result is held to the task's type
  and its `ensure`s. A card cannot send a task, or a key, to another host.
- `LEASH_PUBLIC_URL` is the address a server behind a proxy gives in its card.
- Tried both ways against the protocol's own Python library, in both versions.

**Numbers that are not whole.** `0.87` is a value of a new type, `Number`, for a
score, a rate, a share. It is worked out in decimal, so `0.1 + 0.2` is 0.3, and
keeps fifteen digits, however large or small it is (`6.02e23`, `1.5e-20`). An `Int` goes wherever a `Number` does; the other way says
how, with `.round`, `.floor` or `.ceil`.

- What `/` does is said by the types, never by how a value happened to be
  written: half of a score that is 3 is 1.5. `7 / 2` is still 3.
- `.rounded(2)`, `.fixed(2)`, `.grouped(2)`, `.percent(1)`, `.pow(10)`,
  `.sqrt`, and `.to_number` of a text or an `Int`. `price * 0.2` takes an amount
  at a rate.
- A model's answer, a tool's, a database's `numeric` and a CSV cell are read
  into one; `leash check` says to use it in place of `Float` or `Decimal`.
- A program that has a type of its own named `Number` keeps it.

**Every syntax error is said in one run.** `leash check` stopped at the first
line it could not read: a program with ten slips took ten runs to put right. All
are said now, in every file, each at its place, and none that is there only
because of another (one mistake made in a real program gives one error 99 times
in 100). A line that lacks its end is named: `(line 9 seems to lack its end)`.

- What a newcomer writes out of habit is answered with the form Leash has:
  `xs["key"]`, `today + 30d`, `repeat { }`, `repeat 3 times`, `parallel for`,
  `f"..."`, `1..5`, `prompt:`, `output_schema:` or `model:` in a task, a field with a
  default, `agent.ask("...")`, two dates compared with `<`, a `match` arm that runs
  a task, and some eighty methods by the name other languages give them
  (`.toUpperCase()`, `.reduce(...)`, `.format("DD/MM/YYYY")`, `.push(x)`).
- A type that is not declared is said where it is written, and not again at each
  place a value of it is used.
- Values written many deep inside one another take far less of the stack to read.

**What a test and an eval say is held to the types.** `expect result.lenn > 2`
compiled, and failed when the test was played; it is an error of `leash check`
now, with the name that was meant. What a test says a model or a tool answers is
left alone: a test may show what becomes of a wrong one.

**`leash check` and a run agree on every method.** Methods of a map asked of a
value that is none, `.split_by(x => …)`, `.with` given one value: a program that
could only stop was accepted. A test now plays every method the language has on
every kind of value, and holds the two to the same answer. `.map_values` asked
of what `.group_by` gives says to make it a map first, with `.to_map`.

**Money with its currency.** `18.50 EUR` and `1500 JPY` are values of a new
type, `Money`: exact, with the decimals each currency of ISO 4217 has, and never
added to or compared with an amount in another currency. `.converted("0.0061",
"EUR")`, `.times("0.20")` and `.shares(3)` do the rest, each rounded once.

- **A policy speaks of amounts**: `auto when amount <= 500 EUR`, `limit total
  bank.pay.amount to 2000.00 EUR per day`. A payment in a currency the policy
  keeps no total of is refused, and one below zero; a rule that cannot be worked
  out because it compares two currencies is held to its strictest arm.
- `money(1850, "EUR")` makes one from a count of cents, `money_in("1 060,50 €",
  "EUR")` reads one out of a text.
- A program that has a type of its own named `Money` keeps it, and what only an
  amount is asked (`.amount`, `.times`, `.shares`) may still name a program's
  methods.

**A program can buy from a shop.** `ucp: "https://…/profile.json"` in a `tools`
block says that an MCP server speaks the Universal Commerce Protocol. The
engine writes what the protocol asks of a buyer, and will only complete a
checkout for the `total: Money` the program, its policy and its approvals saw:
a price that moved in between is not paid, and an order whose answer was lost is
not placed twice. See `examples/shop-checkout`. Tried against a stand-in held to
the protocol's published schemas, not against a real shop.

**A program can sign in.** `oauth { token: "https://…"  client: ID  secret:
SECRET }` in a `tools` or `api` block, in place of `key:`: the engine asks for a
token, sends it, renews it before it runs out, and shows it to no journal nor
model. With `refresh: TOKEN per tenant` it acts for each tenant.

**A purchase can be signed for by the person who agreed to it.** A shop (`ucp`)
with a `mandate { key: KEY  kid: "..."  shop: "https://..."  payee: "..." }` is sent
the two mandates of the Agent Payments Protocol (AP2). The engine signs them only
on a person's yes to that very call, whose `terms` they were shown and the shop
signed; a rule that lets calls go alone does not compile. `mandate.signed` is on
the journal. Checked with other libraries for the signatures and the format, and
against a stand-in shop: no real shop was tried.

**`examples/cross-border`** pays a supplier abroad only after outside services for
sanctions, duties and tax have answered. Leash holds no list, rate or law of its
own.

**Decimals are read exactly.** JSON numbers with many digits could be read one unit
off in the last place (`333333333.33333329`).

**A program can pay by the call.** A service that answers "402 Payment
Required" (x402) is paid when the program says with what (`x402 { wallet: KEY
network: "eip155:8453"  asset: "0x…"  currency: USD }`) and what a call may cost
at most (`pay: Money`), which the policy, its limits and its approvals weigh. The
same call is never paid twice, and `payment.signed` is on the journal. Without
the block, such an answer is now a failure of the kind `validation`, no longer
`quota`: it is not a limit that passes. Tried against a stand-in, and the
signature with another library; no real payment was made.

A loop over Claude costs less to run. Measured on Claude Haiku 5.5 against
2.8.0, from an empty cache, five runs of each and every one right: 15% less a
run on the loans of `compare/race4` (0.0171 dollar before, 0.0146 now) and
18% less on the support of `compare/race3` (0.0068 before, 0.0056 now); what
is sent costs 30% less. Python by hand still costs less on the loans (0.0122)
and a little more on the support (0.0061). The model is told the same as
before: no check, value or instruction is left out.

- **A task's checks are kept by the provider when they are the same for
  every item, and only then.** The engine had it wrong both ways. A check
  that shows a value of the result (`text.contains("{form.term}")`) reads
  the same for every item, and kept all the task's checks from being cached.
  A check with a value of the item in its words (`else "it is written in
  {lang}"`) had every item write the whole list to the cache, a quarter
  dearer than sending it, for nobody to read. Each check is now looked at by
  itself: those with a value of the item close the message.
- **How a goal begins is cached in a loop**, up to the first value that is
  the item's own. Values read from outside the loop are part of it.
- **A `parallel` loop sends one call ahead of the others**, until its answer
  begins and by two seconds at the most, so that they read back what it wrote
  instead of each writing it. A loop takes that much longer, once.
- A list or a record of plain values takes one line in what a task can read,
  not a line for each value.
- For a host written in Rust: `TurnRequest` has a new field, `same`, which
  says what the next item will be sent again. `Default::default()` knows of
  nothing, and is always right.
- The page of the fourth race said a Leash run costs $0.0148 without saying
  that those runs found the cache already filled. It says so now, and that
  the Leash program had the model's thinking turned off, which the Python
  and LangGraph programs left on.
- `compare/fair` plays the third and fourth races again with the same
  settings for every side, and says what each run cost.

- **What somebody waits for goes first.** The runs that events and schedules began could use up a
  tenant's hour, and "Run now" was then refused until the next one; and a run asked for stood behind
  every background run that waited for a place. A run begun with `POST /runs`, a run just answered,
  and one begun by a queue marked `ahead` (new: `on ready questions as owner ahead`) now go before the
  tenant's other waiting runs, and a quota window shorter than a day counts them without refusing
  them. A window of a day or longer holds for them too, and the fair share between tenants is
  unchanged. A program with `on ready … ahead` needs this version.
- **A scheduled run the quota refused is not lost.** Its moment was gone, with a line in the log: a
  daily run refused at nine was not made that day. It now stays due until the full window turns, when
  that is at most an hour past the schedule's grace. It is kept in the tenant's folder
  (`.schedules.json`), so a server that stops meanwhile does not lose it. A moment that is missed
  after all (the day is full, or no server ran in time) is on the tenant's list as a failed run,
  `missed: ...`, with `missed: true` in its `origin`, and in the server's log.
- **A run accepted before its tenant's key came begins when it comes.** A client's first run, asked for
  seconds before `PUT /tenants/{id}` gave the key, was accepted and dropped: only its `.launch` file
  stayed, which a restart did not pick up either. Such a run (asked for, or begun by a signal or a
  schedule) is now kept as `starting`, and tried again when a key comes, at every sweep and at a
  restart, without being counted again. After a quarter of an hour (`LEASH_BEGIN_WITHIN_SECS`) it ends
  as failed, with why.
- **A run that waits for its place is counted against the tenant's quota once.** The clock begins
  a batch of gathered signals at every tick until its run has written its first line, and each of
  these counted another start (`quota { runs … per hour }`) while the run waited for a place
  (`concurrent`, `--max-runs`). Live, 62 runs used up a quota of 150 an hour in seven minutes, and
  everything else of that tenant was refused with 429 until the hour ended. A start is now counted
  when its journal is made, and never again.
- **`leash serve` holds one program in memory, whatever the runs and the tenants.** Every run, and
  every branch of a `parallel`, copied the whole program; the first run of each tenant on a version
  read it again; an earlier version was held once per tenant; what the engine works out of the whole
  program was worked out by each run; and the allocator kept what ended runs had freed. With a
  program of 980 workflows, 20 tenants at work took 7.6 GB; they now take under 300 MB, and the
  same runs end sooner. A server that starts on a new version no longer reads the earlier one again
  for each run that waits on it, minutes for twenty tenants: it reads it once. A server on glibc uses two allocator arenas unless `MALLOC_ARENA_MAX` says
  otherwise. In the Rust API `Program::file` is an `Arc<File>`: reading it is unchanged, and a caller
  that changes it goes through `Arc::make_mut`.
- **A length passed by little is not asked for again.** `should report.words <= 2000` met with 2,025
  words had the whole report written a second time to lose 25. An upper bound on the words or the
  characters of a text, in a `should`, passed by a tenth or less, is now kept at once and journaled
  (`should.unmet`, with `slight: true`). An `ensure` has no margin, as before.
- **A result written out without `submit` is taken.** A model with tools that ended on its finished
  text was told to call `submit`, and wrote the text again. For a task whose result is a `Text`, or
  a record of one `Text`, the answer is the result when it is long, passes every check, and is
  framed by nothing said to anyone (`output.taken`, `from: "the answer's text"`); in any doubt
  ("I'll now submit it", "Here is the report: ...") the agent is asked for it as before.
- **`leash costs <RUN.jsonl>`: a run's dearest steps.** Step by step, the dearest first: turns,
  tokens read afresh, written to and read back from the provider's cache, tokens written, money.
  `--turns yes` lists every turn.
- **A run that goes on no longer says that it stopped.** A step that failed in an `isolated` loop
  played the workflow's own `on fail`: the owner read "the daily run stopped before its note", once
  for each such step, of a run that ended well. The `notify` of a workflow's `on fail` is now held
  back in such a loop and said once if the workflow itself fails; its `retry` applies as before, and
  a `notify` written on the task or its agent is said as it is. The engine's own "2 of 4 items of
  `for n` (line 9) failed and were set aside: ..." is no longer sent: a program that names the
  losses has them in hand. `leash check` now warns of a name that nothing reads, and a run that loses
  something there has those who decide told how many were left out, without names or lines of the
  program; `isolated as _lost` says that the loss does not matter. `item.failed` holds the details, as before.
- **Work a run fails on no longer begins it again without end.** An item whose run failed was ready
  again at once: a workflow with `on ready` began on it four times in fourteen minutes, each time
  paid for, and `for f in fixes.ready limit 1` never reached the items behind it. It now waits,
  five minutes and then four times longer each time, comes after every item that has not failed,
  and is set aside after three failed runs (`queue fixes: Fix by store at most 5 attempts` says
  otherwise): kept open, shown by `leash carried` and `GET /carried` with why the last run failed,
  said once (`queue.aside`, and to the people a failure is told to), and taken again once a person
  makes it `ready`. What a program defers itself is no failure. `s.aside` and `w.aside` read it.
  The hold on a workflow whose runs fail is no longer ended by what those runs did themselves.
- **`should`: what a result is asked for and not refused for.** With real models, three runs of
  four ended on `ensure note.words <= 400`: the model wrote 433 to 533 words, twice, and the run
  was lost for an internal note. `should note.words <= 400 else "at most 400 words"`, in a task,
  is told to the agent with the checks; a result that passes every `ensure` and not this is asked
  for once more, in the same conversation, with what was measured; then the better of the two is
  taken and the journal says what it falls short of (`should.asked`, `should.unmet`, `unmet` on
  `task.done` and in `leash status`). It spends no attempt and ends no run. `ensure` is as it was.
- **A rule that refuses is no longer told as a wish.** In a task with a `should`, the values a field
  may take (`note.kind` is one of these, ...) were listed under "should be so". They stand with the
  checks that refuse. In a loop, a `should` is kept by the provider when it reads the same for every
  item, as a check is.
- **A length is aimed at below its bound, and a text too long is shortened.** Beside an upper
  bound on a text's words or characters, an agent is told a length to write (`write about 320
  words` for 400). An attempt refused as too long is given back to the next one, which is told to
  shorten it: starting from nothing, a model wrote another as long, or longer.
- **A wording is no reason to lose a result.** A correct result of four creators was refused for a
  side note that began as its goal does; the next attempt left the note out, and the run died. The
  task said again is now refused when it is all there is. In one text beside a result, or before an
  answer, it is asked about once more in the same conversation, then kept and journaled, as a
  `should` is. A place left to fill in (`<note>`) and what the agent is told are refused in any
  field, as before.
- **A form is put right without spending an attempt.** A result with a field missing or of another
  type, or an empty text, is given back once an attempt, in the same conversation, with every fault
  at once, what was handed in, and the last result of an earlier attempt that had the form
  (`output.rejected`, `again: true`). A test that scripts one misshapen result and then a good one
  sees no failed attempt any more: it says `expect event output.rejected in t` in the place of
  `task.attempt_failed`.
- **A record sent as text is read.** Its JSON in a string, or the parts of a tool call written out
  (`<parameter name="note">...`), for the whole result or a field of it, is taken when it then has
  exactly the type declared; `output.fixed` says it was repaired. When it cannot be, the agent is
  told to "send an object with the fields ..., not text". `submit` now says that a record is one
  JSON object, with its fields.
- **A skill's file asked for in the place of its skill.** `read_skill_file` answered "There is no
  skill `procedure.md`" to a model that passed the file as the skill. The one file it can mean is
  read; the two tools name the skills and their files, and so does a refusal.
- **A queue emptied: `DELETE /carried/{queue}`.** An item is dropped by its key, written in the
  path, and a key with a space or a `/` could not be named there: an application that starts a
  client's work afresh had no way to empty a queue. Every item goes, open and closed.
- **`GET /runs/{id}` answers the name a run is listed by.** A going run is read by that name or
  by the id it names itself by in its tool calls, and the answer's `id` was whichever was asked
  for: an application could not learn that the two are one run.
- **A run's status says when each step ran.** `leash status --format json` and `GET /runs/{id}`
  give each step's `started_at` and, once it ended, `ended_at`. An application that draws a
  run's steps had only how long each took (`ms`), and no time to show beside it.
- **A model a tenant chooses: `choices`.** An agent's model was the program's for every client,
  so a platform whose customers pick one had to ignore it. An agent may now say which models and
  which depths of thinking stand in place of its own (`choices { model: ["a", "b"]  thinking:
  [low, high] }`), and the operator sets a tenant's among them (`PUT /tenants/{id}/agents`). No
  tenant names a provider, an address or a key. The run writes the choice on its first line and
  keeps it to its end, and each turn is counted at the price of the model asked. A program that
  says no `choices` is played as before.
- **A shift's quiet hours.** `"quiet": {"from": "20:00", "to": "07:00"}` in a tenant's shift holds
  back what falls in them to their end, once for each schedule and in the order of the day.
- **A tenant's own hours: `shift`.** A schedule was the program's alone: a client who wanted its
  analyst at 9:15, in New York, not on Sundays, or not tomorrow, had no way to say so. A program
  now names the hours a part of it works (`shift pricing cron "30 7 * * *"`), a schedule begins at
  them (`schedule shift pricing as owner`) or moves with them (`schedule cron "40 9 * * mon" in
  shift pricing as owner`), and the operator sets a tenant's own over HTTP: `PUT
  /tenants/{id}/shifts` with a `time`, a `cron` or an `every`, a `zone`, or `off`. The whole day of
  the shift moves as one and stays in its day; what was written for a day no longer worked comes
  the next worked one. `POST /tenants/{id}/schedules/skip` skips one moment. All of it is kept in
  the tenant's folder, so the clock asks no profile for it. A run keeps the id of the moment the
  program wrote: hours changed after the day's run do not begin it twice,
  unless the change is sent with `"again": true`: then the day's run begins again at its new time. Tenants that set nothing
  keep the same moments and the same ids.
- **`GET /schedules` says what will begin.** The next moment is the one of the tenant's own hours,
  its `when` asked as things stand, without those it skips or that have begun; `next_run` is its
  id. Before, a tenant whose `when` held for nothing was given a next moment all the same.
  `?from=&to=` lists every moment of a window, for a calendar.
- **A moment missed by under a quarter of an hour is made up for.** A server restarted at 7:29 and
  back at 7:31 did not begin the runs of 7:30 at all, and neither did one whose profile tool did
  not answer in that second (an application and Leash deployed together). The clock now goes on
  from where the last process stopped looking (`<runs>/.clock`), asks for an unread profile again
  every half a minute, and begins the last missed moment of each schedule, once.
  `LEASH_SCHEDULE_GRACE_SECS` sets how long (0: as before). A tick of a tenant with nothing due is
  now one comparison instead of a cron read for each of its schedules.
- **A test says who gave a value, or a no with its reason:** `answer ok with provide "12-34" as finance
  who dana`, `answer ok with reject "over the budget" as finance`. Only a plain yes or no could. A
  test made from a recorded run says it too.
- **Whoever approves a queued call may change its inputs.** A reply that was right but for one
  sentence could only be approved as it was, or refused, drafted again and asked about again.
  `leash answer RUN ask-id approve --edits '{"body": "..."}'`, and `"edits"` on the server's
  answers route, let the call through with the inputs changed. It is made once, by the run it
  was handed to, and is held again to the tool's contract, the policy's data and address lines,
  its limits and its rules: an edit the tool does not take is refused where it is given, and a
  call that as edited is another role's to approve, or nobody's, is not made. The answer, what
  was asked and what is made are on the journal (`approval.edited`), so a run stopped between
  the yes and the call makes the edited one, and `leash audit` and `leash status` say who
  changed what. `approval_decided` may name `edited` and `asked`. A question that takes edits
  says so in its `context`; one that several people must approve does not, nor one whose policy
  line or arm says `queued as asked`. In a test: `answer queued send with approve edits (body:
  "...")`. A yes that carries edits to a question that takes none is refused, never recorded
  without them.
- **The analyzer reads a `shift`.** `leash analyze`, and an editor through `leash lsp`, said of every
  `schedule shift x` that its cron was empty; `leash check` said it too beside any other mistake.

- **A service's OpenAPI document written as an `api` of the program.** `leash tools add . https://shop.example/openapi.json --as shop` reads a document (OpenAPI 3.0 and
  3.1, Swagger 2.0, JSON or YAML; a file or an address) and writes `shop.leash`: a tool for each request, the types it takes and gives, and how it lets a caller in. `--only`
  chooses some of it. What a tool cannot send is left out, and said. Tried on 344 documents that companies publish: 341 give a program the compiler takes, with 28,966 tools, and
  the other three describe no request a tool can make.
- **An input says what the service calls it, and where it goes:** `size: Int as "page[size]"`, `dry: Bool as query "dry_run"` in a `post`, `etag: Text as header "If-Match"`.
  Headers were fixed texts for the whole `api`. `as parts` sends a form in parts without a file in it.
- **The whole of a reply has its headers, and a tool may ask for nothing else.** `HttpReply` has `headers`: `r.headers?.get("x-total-count")`. A tool may be a `head` or an
  `options`. A redirect is an answer to a tool `-> HttpReply`, and to one that says `fails 302 as ok`. A route's workflow gives headers with its reply: `etag`, `retry-after`,
  `content-disposition` and six more are sent.
- **A hook says a signal.** `on error { emit trouble(failure_reason) }`, and in `before`, `after`, `on event` and `on finalize`: one workflow can hear of every failure of a program.
  `on event queue.aside` is played by the workflow whose failure set the item aside; it never was.

**What the readers of the seventeenth outside round found.** Some of these are in 2.8.0 too.

- *Runs that waited longer than they had to.* A run that a server had accepted and not begun when it died is begun by another server of the same folder, where it waited for the
  first to come back. A signal, or a person's answer, is heard at once in a run that is at work beside its `wait`; it was heard when that work ended. Work that came while its
  workflow was paused is begun soon after it goes on, not a minute later.
- *Said wrongly.* A question passed on from a clerk to a manager and refused says "rejected by manager", where it said clerk. A run that is replaced (`fork --instead yes`) names
  what it had done after that point and nothing puts right, not only the `undo`s that failed.
- *Refused wrongly.* A waiting run whose `isolated` loop had set an item aside can be moved to a new version. `["check"] + ["store"]` is a list of the few texts asked for. A
  question's settings may stand after its `timeout`. Two tasks of one name may be in one program where one of them hands over. `limit tokens 200000 per run` is what `limit tokens 200000` says.
- *A task that reads a memory* finds what the run first read of it after a restart too, as it did in a run that never stopped.
- *In tests.* A `watch` remembers what it had seen from one `run` of a test to the next, as it does for real. `given past = [...]` gives the work of several people. A field that is
  `Json` is read in an `expect` as in a workflow.
- **`leash check` warns of a `call` that acts in a workflow that says `autonomy: ask`**, where nobody was asked. `autonomy` holds tasks, and the book read as if it held every step.
- *Messages.* Over a dozen name what was meant: `and` for `&&`, `x with { ... }`, `until` reading the round, a topic of a broker, `notes` inside a workflow, headers after a path, a call
  that leaves out the names of its inputs.

**What the readers of the nineteenth outside round found.** Those marked * are in 2.8.0 too.

- *A wrong result.* In a workspace, a workflow of one member that begins `on signal sold and packed`, each said by another member, read each of the two as the other's: `received(o)` was
  that of `packed`. A speaker of a discussion lost a tool of its own when the one who leads it offered the same.
- *Refused wrongly.* A `match` whose every arm goes on (`yield`, `go to`, `return`) is the end of a stage, a loop or a race. `where b > (heard.last ?? 0)` on a line of a `listen` reads the list so
  far; it passed the check and failed in the run. `1.0` is a whole number wherever an `Int` is read*, as a JSON writer may put it. `\$HOME` and `\d+` in what a program of the machine is given are no paths.
  `program shop.late-orders { … }` may have a hyphen.
- *Accepted, and never done.* A `send` of an `events` block for a signal that only a `hear` or a `webhook` says is refused: what goes out is what a run says with `emit`. A line of a test
  `tool run when stdin == "x" returns …` no longer fits a call that gave no `stdin`.
- *What a service answers.* An answer that is no text, to a tool `-> HttpReply`, is kept as a file, `r.file`, and a route sends it on; its bytes were spoiled in `r.body`. A redirect that is a failure
  has its status, `302`*. In a test, `tool ship fails "INVALID_ARGUMENT no such size"` is the failure a gRPC service would give.
- *A route answers with the status of a failure the program made*: `fail Failure { kind: "validation", reason: "the name is taken", status: 409 }` was a 500.
- *Steps around steps.* `step.given.at("sku")` reads what any step was given as a `Json`, so that one `around call` serves tools whose inputs differ.
- *jq* has the rest of the functions of numbers but the gamma and Bessel ones: `ldexp`, `frexp`, `modf`, `fma`, `sinh`, `atanh`, `log1p` and thirteen more.
- *`leash fetch --key localhost:8080=KEY`* is for one port, several `--key` are all used (the last alone was), and one that no document wanted is said.
- *Messages.* A wrong item of a list is counted from 1, as `.at(1)` counts*. Two letters the wrong way round are one slip: `mpa` is `map`. `.get("X-Status")` of an attribute that is kept as
  `xstatus` is refused, and said. A number from outside is called one, and not a text. A list a service wants as one text with commas is told so.

**What the readers of the twentieth outside round found.** Those marked * are in 2.8.0 too.

- *A limit that was passed over.* `trip 40%` reads the share of a loop's items that failed once five have ended*, whether the fifth of them failed or passed. It was read only as an item failed: three failures and
  then two that passed did not stop a loop that says `trip 40%`, and its other items were begun.
- *A key given to a run* (an input of type `Secret`) is there for a run that writes no journal, under `leash run` alone.
- *A `null` in a list from outside* is a value of the list like the others: its `.kind` is `"none"` and `.text`, `.int` and the like give none. It passed the check and failed the run.
- *In a test*, `try within 5s` round a call that `takes 10m` is over at `later 5s`, and not a moment after.
- *A record written with no type*, `run answer({ id: "T-1" })`, is held at `leash check` to the type it is given for*: a field that is missing, one of another type, one the type does not have, a text that is none of a few choices. It was
  held to it as the program ran.
- *A slip in a JSON Schema* is said. A type there is not (`"type": "objekt"`) is refused at `leash check`, and `leash analyze` tells of what holds nothing: `"minimum": "3"`, draft 3's `"required": true`, a `$schema` that is not known. `{"const": null}` takes
  `null`.
- *A person who is the only other one in a talk* (`speakers: [customer] up to 10 timeout 1d`) can be given the floor: `hand_over` was offered only where an agent was among the `speakers`. A leader that names two in one turn is told who of them was not asked.
- *A score of an `eval`* is held at `leash check` to what it can be*: one that calls a function there is not, or is a text, was played and paid for on every case, then listed among the misses, with the exit status of an eval that went well.
- *The worklist of a program that names its staff* is of one of them, in a role they have: `--as manager --who ana` listed a manager's questions for a clerk, and `--who anna` answered with an empty list. Both are refused.
- *A tool that its server no longer lists*, named in `use`, was offered to the agent with no words and no inputs, and failed when it was called. The task now fails before its model is asked, as `capability`, and the next attempt asks for the list again. A server that gives no list is met the same way.*
- *What a program says an MCP tool takes* is compared with its server's list by type too, not by name alone, in `leash tools lock` and in `leash tools check`, which now does it without a lock as well.*
- *A run gone on with from an earlier step* names every note, memory and queue it could not put right: one was passed over where an `undo { … }` for something else stood below it.
- *A task that a person leads, in a test*, is told apart from another workflow's task of the same name that an agent leads: `task panel hands over to …` was refused for the one the test does not play.
- *Messages.* `return try { … }`, `return ask owner …`, `yield call look(…)` and their like are answered with the form to write: what a step gives has a name first.

- *How retries are spread.* `backoff 2s jitter full` waits anything from nothing to the whole wait, and `jitter decorrelated` reckons each wait from the one before it. No wait is longer than `up to`, whatever a jitter adds.
- *Several collectors for the traces.* `--trace A --trace B` sends the whole to both*: the first was dropped, in silence. Each has headers of its own (`OTEL_EXPORTER_OTLP_HEADERS`, `…_2`), and one that is down keeps nothing from the other. In `LEASH_TRACE`, addresses stand with spaces between.
- *A value between two braces*, `"Help with {{request}}"`, as other tools write their prompts, is refused*: it was read as a record of one field, and the model was sent `{"request":"a room"}`.
- *What a stage hands out* with `yield` and then leaves by a `go to` was lost without a word: it is refused.
- *`parallel` takes 1000 at the most*, as the reference said*: a larger number was accepted, and began that many at once.
- *A database of Postgres* is reached with `sslmode=verify-full` or `verify-ca` in its connection string*, which were refused as unknown, though the certificate was always checked. The book has a page on [databases](docs/src/ch08-08-databases.md).
- *`leash fetch`* reads the `.env` beside the program, like the other commands*, and its hint names the port of the address*: `--key 127.0.0.1=NAME` sent a key to whatever else that machine serves.
- *A flag given twice*, where one alone is read, is said, with the one that is taken.
- *A remote agent whose `timeout:` is over* fails as `transient`*, as the reference said: it was `other`, so an `on fail transient` never saw it.
- *A `default` in a JSON Schema* is told of by `leash analyze`: nothing fills it in, and a field left out is `none`.
- *Messages.* A `label:` that is a value or holds one is answered with `show:`; a refused `access` names the workflow to change; an `events` address of a broker there is not lists those there are; `break` in a named branch, a `.proto` written in a program, a signal read by its own name in a `where`, an answer over HTTP with the wrong name, and a negative time each say what to write.

- *Two runs whose person's token had run out at the same moment*: the second to be refused gave up with HTTP 401, where it should have waited for the new one. (Not in 2.8.0, which has no such accounts.)

**A program shows its own certificate: `tls bank { hosts: ["api.bank.example"]  cert: BANK_CERT  key: BANK_KEY }`.** ([A service that wants a certificate](docs/src/ch08-01-declaring.md#a-service-that-wants-a-certificate-tls))
Many banks and public services let in only who shows one (mutual TLS). `ca:` says whose word is taken for these hosts, in place of the machine's authorities. It holds for all that goes there: the calls of an `api`, gRPC, a tool server, a model, a broker, the
request for a token. A renewed file is read with no new start, a private key is never written in a program, and `http://` to such a host is refused.

**Who may hand a task to whom: `handoffs: [triage -> [billing, tech], tech -> billing]`.** ([Who may hand it to whom](docs/src/ch08-05-together.md#who-may-hand-it-to-whom)) Until now, whoever had the task could give it to any of the others.

**An agent says what its provider takes and Leash has no word for: `parameters: { service_tier: "flex" }`.** ([Settings](docs/src/ch05-01-declaring.md#settings)) `metadata: { owner: "support" }`, on an agent or a set of tools, is for people. A variant adds to
what its base says with `system += "Answer in French."` and `tools += [refund]`; `knows` and `can` take it too.

**A draw that is the same each time: `random(1, 100, seed: customer)`.** ([A number drawn](docs/src/ch12-04-locks.md#a-number-drawn-randoma-b-and-the-runs-own-name-run_id)) So a customer stays in the group they were put in.

**A `db` can change rows, once for certain: `tool add(name: Text) -> User once sql "insert ... returning id, name" "Adds a user."`** ([A change, made once](docs/src/ch08-08-databases.md#a-change-made-once)) The row and the word that it was
written go into the database in one transaction, so a run that is taken up after a crash, or on two machines at once, writes it one time. `acts` is for a change that may be made again. A tool that says neither still only reads.
Tried on SQLite, Postgres, MySQL and MariaDB. Lists and records go into a query as their JSON.

**An MCP server says itself where people sign in: `issuer: discover`.** ([A server that says where people sign in](docs/src/ch08-06-accounts.md#a-server-that-says-where-people-sign-in-issuer-discover)) With `client: register`, the server's address is
all a program has to know. What the server says is held to rules: it speaks of itself alone, leads only to `https://` addresses outside a private network that `egress` allows, and gets no secret of the program. A call that needs more than the person allowed
says what was missing, and the next `connect` asks for it. A sign-in that reads who a program is at the program's own address is given that address. `leash connect` now refuses an answer that says it is from another place than the one asked, as the server's page does.

**An address says what may be left out: `get "/orders{?state,tags*,limit}"`.** ([An address with parts that may be left out](docs/src/ch08-01-declaring.md#an-address-with-parts-that-may-be-left-out)) The forms of RFC 6570, in the path of
an `api` and in the address of an MCP `resource`: what is `none` is not in the address, a list or a map is written out item by item, `{/parts*}` makes parts of a path.

**A sign-in, a tool server or a remote agent may be at another address for each call.** ([A host that differs from call to call](docs/src/ch08-01-declaring.md#a-host-that-differs-from-call-to-call)) `token: "https://{shop}.shops.example/oauth/token"` signs in to each shop at its own
address, and `token: SIGN_IN_URL per tenant` to each tenant's. `url: "{at}"` with `hosts: ["*.library.example"]` takes the whole address from the call. Only the program says where a key or a secret goes, never an agent or a text from outside.

**Requests are signed as Amazon's and Oracle's clouds want it: `aws { id: … secret: … }` and `oci { … }`.** ([A service that wants more than a key](docs/src/ch08-01-declaring.md#a-service-that-wants-more-than-a-key)) In an `api`, for an MCP server, an agent, a document and an `events` block. The key is never
sent. On 3,400 random requests the signatures are those of the clouds' own libraries for Python, but for paths of S3 that hold a sign such as `+` or `,`: these are encoded as Amazon's written rule says, and the library leaves them. No cloud itself was asked.

**A model behind a sign-in.** ([A model behind a sign-in](docs/src/ch05-02-providers.md#a-model-behind-a-sign-in)) An agent takes `oauth`, `basic`, `digest`, `aws` or `oci` in place of its `key`, as an `api` does, so models that a cloud keeps are asked without a gateway in between.
`digest` is for MCP servers and remote agents too.

**The address of a document may be kept in a variable: `openapi: SHOP_DOC`.** ([Documents kept at an address](docs/src/ch13-04-documents.md)) So may a part of it, `"https://schemas.example.com/{API_VERSION}/order.json"`. `leash fetch` alone reads the variable.

**A sign-in's other addresses: `renew: "https://…"`, where a token is renewed, and `register: "https://…"`, where a program asks for its name.** The page where a person signs in says at which host their account is then used, and
when the program gave itself the name that the service shows.

**What is too long for an agent can be summed up by a workflow of the program.** ([Summing up what is long](docs/src/ch05-01-declaring.md#summing-up-what-is-long)) `long_answers: digest over 8000 characters` hands each longer answer of a tool to the workflow `digest`, and the agent reads what it
returns; `long_messages` does so with a long text of the task, in its goal, in what it reads or said before; `long_conversation: digest over 60000 characters keep 3 turns` with what was said before the last turns, in this run and in earlier ones. `as "In short: {summary}"` says how a summary is read. The workflow has its own model, checks, cost and tests. A summary never fails the task, and a run played again asks for none twice.

**`recall chat(id) leaving -> waiting`** reads the turns that left the window of a `summarized` session and lets none go, so that a program can wait for enough of them before it sums them up.

**A recorded run is written as a test with every answer of a workflow that an agent used more than once.** `leash test --from` kept the first only, and the test did not pass. Where nothing short tells the times apart, a line of a long input does: `task shorten when page.contains("Green") returns …`.

**A path before a name that has none is told.** `run tidy::digest(x)`, of a file beside `main.leash`, says that `digest` is declared at the program's top; it only said that there is no such workflow.

**A field can have a default: `type Order { id: Text  gift: Bool = false }`.** ([A field with a default](docs/src/ch07-01-records.md#a-field-with-a-default)) What a caller, a model, a tool or a person does not say, the type does, so the program has no `none` to ask
about. What a memory, a note or a queue kept before the field was there has it too: a type can grow while it is in use. `type Order from "order.json" with defaults` takes those of a schema. A record written with no type that is handed on under a name is not given them, and `leash check` says so.

**What is to go says so: `/// Deprecated: use reserve`.** ([On its way out](docs/src/ch03-04-comments.md#on-its-way-out-deprecated)) `leash analyze` names each place that still uses it (a workflow, a type, an agent, a tool, ...), an editor strikes it through, and the
document of an endpoint marks its operation.

**A loop stops at so many failures in all: `trip 5 in all`, `trip 10% of all`, `trip most or share%`.** ([Several items at once](docs/src/ch03-05-control-flow.md#several-items-at-once)) Until now it counted failures in a row, or a share of those that ended, and
took no number of the run. The failure has the code `tripped`.

**Smaller things from the same round.** A value that a setting does not take (`parallel 0`, `within -3s`, `wait until "soon"`, worked out in the run) fails with the code `expression`, so an `on fail when` can catch it. `rows.chunks_by_bytes(500000)` cuts a list
by how large it is sent. `leash fmt` keeps the `sql`, `get` or `post` of a tool under the tool, and `leash once`, `notes`, `memory` and the like find what a plain `leash run` kept in this folder. `tries: 1` in a set of `tools` sends a call once, as in an `api`. A text has `.sha384`, `.sha512`, and `.sha1` and `.md5` for services that ask for them. `pkce: required` in a person's sign-in refuses a place that does not say it checks the
proof; one that says it does not is always refused. A test that sends a task to an agent it cannot go to there now fails, where the refused step was passed over.

**How good an answer is, as a number, and as a judge sees it.** A `score` of an `eval` may be a number: `score "short": result.words at most 20` says what it comes to on average, how far it goes, and which runs are past it.
A second `run` in an eval plays another workflow on each run that ended done, and the scores read what it says: `run graded(answer: result, want: case.want) -> close`, `score "close": close at least 0.8`. So a model may judge, or three of them, or one
three times, put together as the program likes; what that costs is told apart from what the runs cost. A judge that fails leaves the run without its number, and the bar unmet. `cases from "runs"`, a folder, plays again what was played already:
`case.inputs`, and `case.result` to hold the new answer against.

**Four more brokers in an `events` block: STOMP, Apache Pulsar, Mercure and Anypoint MQ.** ([A message broker](docs/src/ch15-02-serving.md#a-message-broker-kafka-rabbitmq-mqtt-sqs-and-others)) `stomps://`, `pulsar+ssl://`, `mercure://` and `anypointmq://` stand beside Kafka, RabbitMQ and the others.
The first three were tried with RabbitMQ, ActiveMQ, Pulsar and two versions of a Mercure hub on one machine, Anypoint MQ only with a stand-in. Pulsar takes the attribute `partitionkey` as its key, as Kafka does.

**A broker signed in to with a token: `oauth { … }` in place of its `key`.** Kafka (`OAUTHBEARER`), RabbitMQ, MQTT, NATS, Pulsar and the others are shown a token of the company's sign-in, and a new one when it is over. Until now only a WebSocket was.

**An AsyncAPI document's operations by their names: `send order_placed o to operation "placeOrder" { city: o.city }`, `hear operation "onMoved" as carrier { … }`.** ([An operation by its name](docs/src/ch15-02-serving.md#an-operation-by-its-name)) And a block is held to which way
each message goes: what the document says its service sends and what those who use it send do not stand in one block. A program that has both in one block splits it in two, each with the document.

**OpenAI's Responses API: `interface: responses` on an `openai` agent.** ([OpenAI's Responses API](docs/src/ch05-02-providers.md#openais-responses-api)) What a reasoning model thought before it called a tool goes back to it, sealed, on the next turn. Nothing is left with the provider unless
the program says so. Each request was held to the types of OpenAI's own library, against a stand-in: it was not tried with OpenAI's service.

**Claude's newest models.** An answer that never fits the shape it was asked for (`schema_enforcement_failed`) is asked for another way in the same attempt, and one cut where the model's context ended makes room and is asked again: both were read as an answer that is no JSON.
A variant that says `tools: none` of an `openai` agent is asked for its result directly, as an agent that says it itself is: it was offered `submit`.

**One conversation for all the steps of a workflow: `conversation: talk` in its head.** ([One conversation for a whole workflow](docs/src/ch12-01-memory.md#one-conversation-for-a-whole-workflow)) Each task is told what was asked, answered, said and decided before it, without
`reads:`, `history:` and `remembers:` on each. A workflow it plays goes on in it where it says the same; `conversation: talk(ticket)` goes on from run to run; `conversation: none` keeps a step out. With `names` in the session,
a turn keeps who spoke, and one agent is not told that it said itself what another did.

**A loop that puts up with so many: `trip over 20% of all`, `trip over 2 in all`.** ([Several items at once](docs/src/ch03-05-control-flow.md#several-items-at-once)) `trip 20% of all` stops at a fifth of the items; `over` stops at one more. `over 0` and `over 100%` are taken.

**An id of chance alone: `uuid(4)`.** ([uuid()](docs/src/ch12-04-locks.md#a-name-nobody-else-has-uuid)) `uuid()` begins with the time; this one tells nobody when it was made.

**A program on a cloud's own machine needs no key: `identity`.** ([A program on a cloud's own machine](docs/src/ch08-01-declaring.md#a-program-on-a-clouds-own-machine)) `aws { identity: machine }`, `oci { identity: machine }`, `oauth { identity: google  scopes: […] }` and
`oauth { identity: azure  resource: "…" }` sign in as the machine the program runs on, for a set of tools, an agent and an `events` block. `aws { profile: "desk" }` and `oci { profile: "DESK" }` go by a profile of Amazon's or Oracle's tools, and `oauth { credentials: GOOGLE_ACCOUNT  scopes: […] }`
by the file that Google gives with an account. `leash doctor` says what it found. Tried against stand-ins that the clouds' own libraries sign in to as well, and with none of the clouds themselves.

**An `emit` that waits until the signal has gone: `sent within`.** ([Until it has gone](docs/src/ch15-02-serving.md#until-it-has-gone-sent-within)) `emit order_placed(o) sent within 10s` ends once the service or the broker of the `events` block has taken the event, and fails if it could not in that
time, so that a `try` can do something else. What was given up is not sent later. In a test, `events shop fails "503" then sends`. Tried with MQTT, NATS, RabbitMQ, Kafka, Redis and Pulsar on one machine, there and not there.

**How often another agent is asked how its task stands: `poll`.** ([An agent built with something else](docs/src/ch05-02-providers.md#an-agent-built-with-something-else)) `poll: 1m` in a `remote` agent, and in an `api` that says `a2a: yes`.

**A database that asks for a certificate.** ([Databases](docs/src/ch08-08-databases.md#settings)) Postgres's own `sslcert`, `sslkey` and `sslcrl` are read from the connection string, and a `tls` block holds for the host of a `db` too, Postgres or MySQL. Tried against Postgres 16 and MariaDB 11 that let in nobody else.

**Evaluations: names for the cases, cases from a workflow, and what each score took.** ([Evals](docs/src/ch14-02-evals.md#cases-from-a-database-or-a-service)) A case with a field `id` is called by it, and `leash eval --case ID` plays it alone. `cases from run examples(kind: "refund")` takes the list a workflow returns,
so the cases can come from a database, an API or an MCP server. `score "close": close.points at least 8 because close.why` keeps the judge's reason beside the score. The report says for each run what each judge cost, how long it took and how many of its tries failed, and `--out report.csv` writes a
row for each score of each run.

**How many requests to a model may be under way at once: `concurrent`.** ([Settings](docs/src/ch05-01-declaring.md#settings)) `concurrent: 4` in an agent holds over every run of the process. One more waits its turn, and the wait is not counted as the model's time.

**`reuse: 30d at most 200`** says how many results of a task are kept to be used again. ([A result used again](docs/src/ch12-03-notes.md#a-result-used-again-reuse)) It was always the last 1000.

**A trace that tells what begins, what each step gave, and what a run waits with.** `--trace-events yes`, beside `--trace URL`, sends the collector
OpenTelemetry log records while a run goes on: one as each step begins, one for each thing that happens in it, one as it ends, each with the span it is of. Until now a
collector learned of a step only once it was over. With `--trace-words yes`, each workflow, task, question and signal now has what it gave, a workflow within the
run what it was given, and the run says what it holds each time it stops to wait. A model's turn has the names of the tools it was offered, and a wait for a signal is a
span, which it was not. The journal has what a workflow within the run was given and gave (long texts and lists cut). ([Traces](docs/src/ch15-02-serving.md#traces).)

**Where people come back to from a sign-in.** `redirect: "/oauth/callback"`, beside `account: per person`, is the path at the server that a service sends people back to, where it was told of
another than `/connected`. Each service may have one of its own; an answer that comes to the place of another is not taken.
([What the service has to know](docs/src/ch08-06-accounts.md#what-the-service-has-to-know).)

**A request's body and headers, written out.** `post "/graphql" body { query: one_issue, variables: { id: id } }` sends a value made of the tool's inputs, and `headers { "X-Request": "issue-{id}" }`
a header made of them. `method "{verb}"` is the method that the call says, one of those the type of `verb` lists. Until now a body had the inputs as its fields or was one input whole, so a GraphQL service needed a workflow in between. Each input has to go somewhere, or `leash check` says so, and
`leash analyze` warns of words put into XML or JSON as they are. `leash fmt` sets these lines, and those after them, under their tool.
([A body and headers written out](docs/src/ch08-01-declaring.md#a-body-and-headers-written-out).)

**Models and agents in Oracle's cloud: `interface: oci`.** On an `openai` agent it asks a model that Oracle's Generative AI service keeps (Llama, Cohere, Gemini, GPT, or one on a cluster of your own) in that service's own form, with tools, pictures,
shapes and answers read as they come. On a `remote` agent it hands the task to an agent that you built there: each task is a session, which a later one can go on in; the functions it wants its caller to call are the task's `tools:`; and a yes that
it wants is answered by `questions:`. Each request is signed (`oci { … }`). Both were held to Oracle's own library for Python, and neither was tried on the real service.
([Models that Oracle's cloud keeps](docs/src/ch05-02-providers.md#models-that-oracles-cloud-keeps), [An agent built in Oracle's cloud](docs/src/ch05-02-providers.md#an-agent-built-in-oracles-cloud).)

**What the twenty-second round's reader found.**
- *A write that was not made.* A tool of a `db` that is `once by` an input was taken as done where the program had since been pointed at another database, or at the same one made anew. The run said it was written, and no row was there. The database's own word counts now. (Tools that write to a database are new since 2.8.0.)
- *A place in an AsyncAPI document* was written for the first server of the document, and not for the one the block names.
- *Requests and answers over a broker.* A correlation id and the place of an answer go in the message's own fields over MQTT 5 and AMQP, and are read from there. Before, other programs did not find them.
- *Traces* say how a model was asked to write (`gen_ai.request.temperature`, `leash.request.thinking`…), and what a memory or a session was given and forgot.
- *`issuer: discover`* is for an `api` too, where the service has the document that says who signs people in.
- *Messages.* An agent whose `url:` is an input is no longer asked for `OPENAI_API_KEY`.

**A test can try the program's own SQL.** `given db shop holds schema` gives a test a database of its own, and the tools of that `db` play their queries on it, `once` too.
Before, a test could only say what a tool answered, so a query was first tried by a real run.
- `expect db shop "select state from orders" == [{ state: "paid" }]` looks into it once the run is over.
- It is SQLite and needs nothing installed. `on TEST_DB` plays the test on a Postgres or MySQL server for tests, in a schema or a database that is dropped afterwards.
- No test is played on the database the program itself uses: `leash check` refuses its variable there.

**Tests that could not say anything.** The tests of the book's own listings are played now, and not only checked: of 500, four could never pass.
- `leash check` refuses an `expect` that is no condition: `expect "Yes"` never held, whatever the run gave. It says what was meant: `expect result == "Yes"`.
- `leash analyze` warns of a call in a test that lacks an input of its tool (`incomplete-call`). Such a call is refused, and the test went on as if it had been made.
- In a test, the question of a remote agent comes with its `choices`, as in a run. The workflow that answers was not reached without them.

**A test with a crash at every line: `leash test --crash`.** Each test is played again with its process killed at each line of its record, just before the line and just after it, and its run taken up again. What the
test expects must hold all the same, and the crash that breaks it is named with its line. It also names the tools that act and are sent a second time under the same key, since nobody can know whether the first request was
done. ([Killed at every line](docs/src/ch14-01-tests.md#killed-at-every-line---crash).) Played over 723 programs, those of this repository and of its book, it found the faults below, all mended: each program passes now, whatever the line.
- *Left held.* A run killed between its last line and what it had still to let go of kept its lock, or its item of a queue, for ever. It lets go before its last line now, or as it is taken up. What a run of an earlier version left held so is let go of as the server starts.
- *Done twice.* A `call` whose answer was on record could be sent again. `work(t).calls` could list a call twice.
- *Never done.* Killed right after a line, a run went on without what follows it: the hooks of the last line of a branch, what a queued approval does once it is decided, the workflows that `when` and `on change` begin, the line that says a service is left alone.
- *Forgotten.* A run taken up did not know what its agent's workflows had written to a shared note, nor that it had itself stopped another run, or written a memory, a moment before. A call refused outright lost its kind, so `on fail auth` was passed
  over. "Yes, and from now on" did not hold for the call it was weighed for. A service that was down could be counted once too often.
- *With no crash too.* A note that an `undo` put back in a `try` that failed was read as it had been before the `undo`, once the run had waited. In a test, `expect begun` counted a workflow twice that
  an agent began and that waited.
- `lock.kept` is a line of its own now: a lock of a workspace that could not be let go of, since nobody answered. It was the `unsaid` of `lock.released`.

**A `remote` agent may have a `quiet`: `agent desk { provider: remote  url: DESK_URL  timeout: 1h  quiet: 20s }`.** One request that hung used up the whole hour. Each has that long to be
answered now; how the work stands is asked three times before the agent is said to have gone quiet, and the work is not given anew for one question that got lost. That holds for another Leash program too.

**What an outside reader of this version found, mended.** In a form on a page, an empty list or text could not be sent where one was filled in. A run cancelled before a test came to play it was played. `leash test --orders` left branches with
names in the order written. `tool x fails "503" then …`, `.formatted` of a moment, `"18.505 USD"` read as money and `oauth { token: SHOP_TOKEN }` were answered in words that sent the reader the wrong way. ([The report](compare/published/README.md).)

**A test in every order: `leash test --orders`.** `leash test` plays what is side by side one after the other, so it cannot see what goes wrong when one branch comes in between two steps of another. With `--orders` each
test is played again with one switch from one to another at each line, then with several, and what it expects must hold in all of those orders. The switch that breaks it is named: ``after `lock.taken in main/book[0]/desk`
came `notes.read in main/book[1]` ``. ([In every order](docs/src/ch14-01-tests.md#in-every-order---orders).)
- It finds, for one, a lock that is let go of between looking and writing: `leash test` says `ok` to such a program, and a run sells the last room twice.
- `ok` says that none of the orders played breaks the test. What takes several switches at the right places may be missed. The ways of a `race`, `first n` loops, the calls of one turn and runs beside each other are not turned around,
  nor are the branches of a `parallel` where who is first decides something (a `stop`, a `once`, a `return`, `after 2 of`).
- Played over the 222 programs of this repository (3,321 orders of the 87 tests that have anything side by side) and over the book's listings, it found no fault of the engine, and one test of the book that said who came
  first where nothing decides it. That test is mended.

**A workflow's own limit in money: `budget { cost: 0.50 USD }`.** A `budget` counted model turns and time; money was limited for a whole run only, by the
policy. `cost: 0.50 USD`, `cost: 0.005 USD` or `cost: order.margin` is the most one workflow may spend on models each time it is run, its judges and the
workflows it runs included. It is looked at before each turn: one begun is not cut, the next is not taken, and the task fails, of kind `limit_reached`,
with *budget exceeded: the workflow's budget of 0.50 USD is spent*. In an `isolated` loop, an item that spends its share is set aside and the others go on.
Every agent it may ask needs a `price` in that currency, which `leash check` looks at. `leash run` shows what is spent beside the limit.
In a test, `task draft costs 0.10 USD returns …` says what a turn costs: a `limit money` of the policy can be tried there too. The reason of a task that reached a
budget of `credits` or `time` now says which: *budget exceeded: the workflow's time is spent*.

**A person corrects a value instead of typing it again: `ask clerk -> after: Customer { draft: before }`.** A question could `show` an agent's letter or a customer's record, and whoever wanted
one word of it changed wrote the whole of it anew, in a page's empty boxes or as JSON. `draft` is what the answer starts as: the boxes of both pages are filled in, `--value '{"phone": "2"}'` or the same over HTTP says what is another, what is
left out stays (in a record inside it too), and Enter alone (or `provide` with no value) takes it as it is. A misspelled field is refused, and asked again, the question starts from what the person had written.
An untrusted draft gives an untrusted answer. ([An answer that starts from what is there](docs/src/ch09-01-ask.md#an-answer-that-starts-from-what-is-there-draft);
[correcting what is remembered](docs/src/ch12-01-memory.md#a-person-corrects-what-is-kept).)
- The operators' page fills its box with what somebody wrote so far of an answer (`leash answer RUN ID draft …`), which only `leash worklist` showed.

**A run waits for another to end, and hears how it went: `wait until !archive.status(id).alive timeout 1d -> over`.** A run that `spawn` begins goes on by itself, and tells its own people
when it fails; the one that began it could look (`archive.status(id)`), and not wait. The condition of a `wait until` now reads another run, by its id or by what its workflow is `one per`: any field of it, `alive`,
`state`, `asks` or `shown`. Then `let a = archive.status(id)` has its result, or why it failed. Under `leash serve` whoever waits goes on as the other ends, in that server or in another
program over the same folder; with no server, the `leash run` that plays the other one goes on with it. In a test, `run begun` plays the other run, or `given archive("r-1") failed after 2h "disk full"` speaks of it.
The `access` of the other workflow holds, and a `when` on a run is refused. `leash test --from` makes a test of such a run. The end of the wait is on record with how each run it read stood.

**An open task goes on with the candidates that passed: `explore: 3 at least 1`.** `explore: 3` has a task written three times and the best one picked, and failed if one of the three
could not meet the task's checks. With `at least 1`, that one is left out and nobody is told of it; the pick is among those that passed (`line_candidates`), and none is asked
where one is left. Too few fail the task once, with what each was refused for: its `on fail` notifies, and may now `skip`. `line_dropped` holds the number and the reason of
each that did not pass. ([When not every candidate passes](docs/src/ch06-01-tasks.md#when-not-every-candidate-passes).) `explore: 3` alone means what it did.

**A test follows a whole process: `run begun` and `run above`.** A run that another begins (`spawn`, a signal, `when`, `on change`, `begin again`) was put on record in a test and never played: what the two did together was tried by nobody
before a real run. `run begun pack(id: "A-17")` plays it, with what it was given, as whom it was begun, told of all that was said since; `run above order` then goes back to the run that waited for it.
`expect cancelled pack "no need"` holds if any run of `pack` was stopped, whose id only `spawn` knows.
([A whole process](docs/src/ch14-01-tests.md#a-whole-process-the-runs-that-a-run-begins).)
- A `task` or an `answer` line for a step of a run that was only begun says so, and which line plays it.
- *Found by it.* In a test of several runs, one that waited (`wait 1h`) while a later one was played woke too late, by as long as had gone by between the two: begun at 9:00, it went on at 10:15 where the next was begun at 9:15.

**Smaller faults, mended.**
- A retry with `jitter A to B` close to its `up to` could wait less than its first wait: `backoff 500ms up to 1s jitter 0s to 900ms` could wait a tenth of a second. It waits between half a second and one now.
- `url: "sqlite::memory:"` was taken for the name of a file. `leash check` refuses it, and says that such a database is empty at each query.
- `leash status` says which agent each `trial` gave the run, as text and in its JSON (`trials`).

**What the twenty-first round's readers found.**
- *Keys.* A key or a password that opens two services is cut out of what each of them says back, not the first one's only. So is a header of any name whose variable is called `*KEY`, `*TOKEN`, `*SECRET` or `*PASSWORD`.
- *Sign-ins.* One turned down by the service is a failure of the kind `auth`. `issuer: discover` works in a program with an `egress allow`. The private key of `oauth signs` and `oci` may be the path of its file.
- *Certificates.* A service whose certificate is not believed is asked once, not three times.
- *Talks.* `long_conversation` sums up a talk with `speakers` or `handoffs`, and what was said in one is part of the conversation the workflow shares.
- *Tests.* Branches and items that are played side by side read a note as it stood when all began, so a test finds two that write one.
- *Servers of one's own.* `thinking: off` is told to one also where it calls tools natively; one that takes no `response_format` at all is asked in words.
- *Databases.* A JSON column of SQLite or MySQL is read as the record, list or map the program says.
- *Traces.* What a workflow run in a loop or with `on fail` does hangs under it, not under its caller.
- *Words.* An agent whose result misses a rule is told the rule, where it was told of a form that was right. `leash check` answers `Int.from_json(…)`, `x: Int = try { … }`, `uuid(5)`, a field `a: Int as "b"`, a `rule` outside its `policy`, `proceed` in an `if` and `cases from "https://…"` with what is written instead.

## 2.8.0 (2026-12-22)

Many runs at once, kept apart: `lock` and `hold` say what one run does at a
time, `uuid()` names a thing for good, a tenant's runs wait their turn, and
each tenant may have a token of its own on `leash serve`, over HTTPS. A
program that computes over long lists no longer pays for their length at each
step. A program that cannot be read is told what to write instead, and tests
are stepped through with a debugger. 2.7.0 was never published: its changes,
below, come with this one.

To know before changing over:

- Every process that shares a runs folder is upgraded together, never one at
  a time: an older one and a newer one do not wait for each other's writes.
- A run past its tenant's `concurrent` is accepted and waits, where it was
  answered 429.
- `leash check` refuses some programs it let through: a name nobody declared,
  or a reserved word used as a value, in a `test`; a type with a method of its
  own beside a trait's default method of the same name.
- A value with more than 2 000 others inside one another does not leave the
  expression that made it.

- **A chain of methods, a lambda in a lambda, a walk down a tree: no thread for each item.** What a
  method is asked of, is given, and asks of each item (`x => …`) was worked out by the engine's own
  recursion, on a thread of its own from the fourth level: `leads.filter(…).sort_by(…).take(100)`
  started one for each of the leads. It is played by the evaluator's stack like the rest: that
  chain over 10 000 records took 670 ms and takes 42, and lambdas three deep, 1.26 s and 14 ms.
- **An `fn` that calls itself in a method's argument is no longer stopped at 200 deep**
  (`kids.map(k => walk(k))`, `f(n - 1).map(…)`): it is held to `limit depth`, as any call. A default
  that asks for itself (`fn f(n: Int = f())`) still is, and the error says so.
- **An `fn` that walks a list costs the list's length once, not at each call.** A value inside an
  expression is shared, where it was copied each time a name was read, a list cut (`.skip`, `.take`,
  `.slice`), added to (`+`), handed to a call or held to its type. A walk down 8 000 items took 1.8 s
  and takes 11 ms; down a chain of 8 000 cells (`enum Cells`), over 50 s, and 22 ms; a map of 8 000
  keys read key by key, 6.9 s, and 18 ms. Answers, errors, and what counts against `limit steps` and
  `limit depth` are the same. A call that is only given numbers is about a fifth slower (0.28 µs for
  0.22). A map made one key at a time with `.with` still pays for all its keys at each.
- **A value with more than 2 000 others inside one another does not leave the expression that made
  it** (a `let` or a `return` of a chain of so many cells): the run fails and says so. It took
  seconds, and past about 3 000 under `leash serve` it ended the process, and every run in it. Inside
  an expression a chain is as long as it is made.
- **What one run does at a time: `lock` and `hold`.** `lock account(id: Text)` at the top of a file,
  and `hold account(id) { ... }` in a workflow: the block is played by one run at a time for each
  account, whichever process plays it (the lock is on the board, in the runs folder). `lock gpu at most 2`
  lets two hold it; `hold prices shared { ... }` lets everyone who reads in together, and whoever
  writes alone; `hold account(a), account(b)` takes both or neither; `within 10m` says how long to
  wait (an hour, unsaid), and `else { ... }` what to do instead. `said = hold ... { yield ... }`
  hands a value out, as an `if` does. The lock is let go of whichever way the block ends. Runs have
  it in the order they came. Two runs cannot wait for each other for ever: a `hold` inside another
  takes only locks declared after it, and `leash check` says so, through what the block runs too. A
  run that dies holds its locks until it is played again, or until a person lets go of them (`leash
  locks <program> release NAME [KEY]`, `POST /locks/{name}/release`); `leash locks` and `GET /locks`
  show who holds what and who waits. Under `leash serve` a run that waits is parked after five
  seconds and gives its place to another, or at once where another waits for that place (a server
  at its `--max-runs`, a tenant at its `concurrent`). `lock.waiting`, `lock.taken`, `lock.timeout` and
  `lock.released` are on the journal, in `leash status` and in `leash trace`. In a test, `given
  account("A") held [shared] [for 5m]`. `lock` and `hold` are still names a program may use.
  `examples/locks`, and a chapter of the book.
- **A name nobody else has: `let id = uuid()`.** A version 7 UUID, written on the journal: a run
  played again reads the same one, so what was sent under it before a crash is found under it
  after. It is a step, and refused inside an `fn` or another value; in a test it is the same each
  time. A program with an `fn uuid` of its own keeps it.
- **`HashMap`, `Mutex`, `RwLock`, `Semaphore`, `Set`, `Uuid`, `Channel` and `AtomicInt`** are answered
  with what Leash has for each (`Map`, `lock` and `hold`, `.unique`, `uuid()`, a `signal` or a
  `queue`, `note x += 1`), as types and where they are called.
- **A field of a type nobody declared is said to be that, and nothing more.** `type Desk { m: Mutex }`
  was also refused as a type that "contains itself with no way to end", first.
- **A program that cannot be read is refused at the right place, with what to write instead.** The
  mark under a syntax error stands under the very characters the reader stopped on. Before, it was
  put under the first word of the line that the message happened to quote: `0 < n < 10` had its
  `let` marked, and a `while` the `say` inside it. A mistake inside a text (`"{n +}"`) is marked in
  the text, on its own line of a text of several; a bracket left open is marked where it opens (the
  indentation says which), and a text left open at its first quote rather than lines below. What
  another language writes is answered with the form Leash has for the same thing, in place of the
  list of the words that begin a step: `while`, `x = x + 1`, `n++`, `a and b`, `not a`, `xs[0]`,
  `a ? b : c`, `0 < n < 10`, `n ** 2`, `|x| ...`, `print(...)`, `elif`, `try`, `throw`, `def`,
  `class`, `;`, `#`, `/* */`, `'text'`, curled quotes, `null`, `len(xs)`, `.push(...)`, and the
  types `String`, `int`, `bool`, `Array<T>`, `T[]`, `Float`. A type or a value among them is
  proposed as `did you mean`, which an editor offers as a fix. `return`, `let`, `yield`, `else`,
  `not` and `and` where a value is read are refused there and not on the line below (`let x =`
  with nothing after it). `leash check`, `leash analyze`, the language server and `leash repl` say
  the same. No program that could be played is refused: one of those reserved words given as a
  value in a `test` (`run main(message: not)`), which `leash check` let through and `leash test`
  always failed, is now refused by both. `tests/habits.rs` holds each answer to its place, and each
  form an answer gives to the compiler.
- **A name nobody declared is refused in a `test` too.** `run main(message: nonsense)` passed
  `leash check` and failed in `leash test`, or never, where the line it stood on answered no call.
  Every value a test writes (the inputs of `run`, `given`, `signal`, `tenant`, `answer ... provide`,
  what a `tool` or a `task` line returns, calls and asks in its `when`) is now read where it stands,
  marked under the name, with what can be read there or the name it resembles.
- **A ready-listener whose runs keep failing is held back.** `on ready q` began a run whenever
  `q` had an item ready and no run of it was going. A run that failed before it took the item
  (a tool refused because the role was paused, say) left the item ready, and nothing counted
  that attempt. So the next look, ten seconds later, began another run, without end: live, a
  paused Market Research Analyst failed a run every ten seconds. The server now waits after
  each failed run for the queue: a minute, then twice as long after each one in a row, an hour
  at most (`LEASH_READY_HOLD_SECS` sets the first wait). The wait is read from the runs'
  journals, so a restart keeps it, and work added or changed after the last failed run lets
  the workflow go at once. It is said once, with the reason and the time of the next try.
  `GET /listeners` lists each listener: its queue, whether work is ready, how many runs failed
  in a row, and until when it is held.
- **A tenant whose profile cannot be read is said once, not once per schedule.** Each
  schedule whose `when` reads the profile printed a line of its own ("its `when` cannot be read,
  the moment of … is passed over: …"), and printed it again after each restart. A server that serves tenants also keeps the
  `default` one, which asks a platform's profile tool with the operator's key and is refused, so
  its log carried a line per schedule (a demo's dozen; a platform's hundreds). The clock now says
  once for the tenant that its profile cannot be read and why, and again only when the reason
  changes or the profile is read again. The moments are still passed over and counted
  (`leash_schedule_passed_over_total`).
- **A run that is going is read by the id it names itself by in its calls.** A run a signal or
  a schedule began is listed by its journal (`gather-…`, `sig-…`, `sched-…`), and its tool calls
  name it by the id on its first line (`_meta.leash.run`). `GET /runs/{id}` answered "no such
  run" to that id, so an application asking whose a call was could not tell in the run's first
  seconds: live, an employee's own tools were "unknown" to the first calls of a burst of event
  runs. The runs the server is playing or watching are now read by either name.
- **`leash serve --model` and `leash run --model`: the whole application on a model of this
  machine.** As `leash eval --model` did for evals: every agent that asks a provider's model
  (`anthropic`, `openai`) is put on a model of the hub served on this machine
  (`hub::text("owner/name", "Q8_0")`), any server that speaks OpenAI's chat completions
  (`http://127.0.0.1:8080/v1`, asked with no key), or another model of its provider, without a
  line of the program changed. The server says how many agents moved as it starts. A run that
  resumes after a restart on the version it began on is put on the same model (before, it asked
  the provider its version names: a rehearsal with no paid key failed with HTTP 401 on the first
  turn after a restart).
- **A run past its tenant's `concurrent` waits its turn instead of being refused.** `quota {
  concurrent N }` was checked when a run was begun, so a burst (six hires at once, a dozen mails)
  was answered `429` and a `spawn` step past it failed. The windows (`runs N per hour`, `per
  day`) are still refused before the run exists; a run past `concurrent` is accepted and played
  once one of the tenant's own runs ends, the other tenants' runs going by it meanwhile.
- **An `isolated` loop may have a breaker.** `trip 5` after `isolated as lost` takes five items
  failing in a row for a cause every item meets (a service down, a key revoked), not each item's:
  no item after them is begun, `loop.tripped` is written and the run fails, saying how many items
  were not begun and what the last failure said. `trip 40%` takes that share of the items ended
  (read once five have); `trip never` is said for a loop that means it. A loop that says nothing
  sets every failure aside, as before: a program may lean on that (each item's fallback after the
  loop), so the breaker is asked for, not imposed. A loop with a breaker writes `item.ended` for
  each item that passes or fails, so a trip on a replay says the same items were begun.
- **A worker that panics stops its `parallel` loop, in every parallel loop.** The other workers
  begin no new item and end the one they are on, and the panic reaches whoever ran the program.
  Before, a loop went on beginning items until its list ran out.
- **The board in a file is written durably, and its lock is never taken from a live writer.**
  `board.json` is written to a file of its own, flushed, renamed over the board and the folder
  flushed: a post or a kept write that returned survives a power cut, not only a killed process.
  Writers take turns by the system's lock on `board.json.lock` (`flock`, `LockFileEx`), which a dead
  writer lets go of with its process; before, the lock was a file that any writer removed after 20
  seconds, so a writer slower than that and the one that took the lock from it wrote at once and
  one write was lost. A waiter now gives up after 30 seconds with an error, as it did. The lock
  is `board.json.lock`, not `board.lock`, so an older process, which removes `board.lock` after
  20 seconds, cannot break the lock two newer ones share. **Upgrade every process that shares a
  runs folder together, never rolling:** an older process and a newer one do not wait for each
  other at all, and a write of one can be lost while both run. A dead writer's temporary file
  is removed by the next process that writes the board, and a folder that cannot be flushed
  after the rename is said on stderr rather than failing a write that is done.
- **A token for each tenant, and HTTPS, on `leash serve`.** `LEASH_TOKEN` stays the operator's
  and opens every route, so an application that calls with it alone (nooticr-server does) goes on
  unchanged. The operator can now give a tenant a token of its own (`POST /tenants/{id}/tokens`,
  or `leash tenants <program> token <id> --runs <runs>`), shown once and kept as a SHA-256 in
  `<runs>/.access/<id>.json`: it opens `/tenants/{id}/...` (and, in a workspace, that tenant's
  routes of every member and its own signals) and nothing else. Another tenant's routes, the
  default tenant's, the routes that make or list tenants, `/metrics` and the token routes
  themselves are a 403 that names whose token it is. `GET` lists a tenant's tokens (never one),
  `DELETE /tenants/{id}/tokens[/<id>]` takes one or all back. `tests/serve_access.rs` reads every
  route out of the server's source and tries each as another tenant. `--tls-cert` and
  `--tls-key` (or `LEASH_TLS_CERT` and `LEASH_TLS_KEY`) serve the same routes over TLS with the
  rustls already linked; without them, plain HTTP as before. A tenant token is its tenant's
  operator (it announces any role, so it can approve the tenant's gated steps): it is for a
  backend that acts for one tenant, never for end users. `leash tenants <program> revoke ID`
  takes `--token TOKEN_ID` or `--all`.
- **An embedding model is held to the data policy.** What `index: meaning by` and `recall by`
  send an embedding model (every passage or subject compared, and the question) is masked by
  `mask ... before model` and refused by `deny ... to model` as a chat turn is: a value the policy
  masks is sent as its placeholder, and a text that holds a kind denied to the embedding agent's
  model stops the search before anything is sent (`data.denied` with `embedding: true`, by kind,
  never by value; the task fails as on a shut gate). **A behaviour change:** a source or memory
  that holds a denied kind, which a released Leash embedded without a word, now fails the task
  that searches it until the value is taken out or the line allows it.
- **Methods, rules and traits cross between members.** A type a member takes comes with the
  `impl`s its member writes for it or for a trait it declares (a method goes wherever its type
  goes), and `use house { signed, Describe }` takes a `public rule` or a `public trait`; what a
  method or a rule calls, and a trait a type answers to, must be public. A method call reaches the
  method its author's member would reach, whatever crossed and however it was read: each member's
  code calls its own methods and the ones that come with a type or a trait, and an `impl` a member
  writes for `Text` or for another member's type comes only for that member's code (share one with
  a public trait). A program's own method of a name comes before one that comes with a type; two
  that come with a type from two members, or a type made to answer to one trait twice, are
  refused with both named. Which `impl`s cross is found from the names the code calls, with no
  checker asked: a ring of members that use each other, or a member that does not check, gives
  the same program as checked members with no ring (`tests/workspace.rs` holds every shape to
  that), and an `impl` that, or what it calls, cannot cross is left out rather than refused, with
  a call that needed it saying whose it was and why it stayed. A ring is read together to a
  fixpoint, each member once for all the members that take from it: a ring of five members of ten
  fns each, which was still being read after ten minutes, now reads in well under a second, and a
  ring whose methods call each other in a chain of 400 in 0.6 s. A file of a member read alone
  (`leash test util/scratch.leash`, or by an editor; `leash check` on a file checks its whole
  program) takes what its own `use`s say again, with its errors in its own file. A kept version
  of a member in a ring reads back as that member (`.members/.member`), not as a program that
  declares its own names twice. A panic caught while an editor reads another member leaves that
  thread's state as it was. A rule of a policy and a set of house `rules` do not cross, and SPEC
  §14 says why. The refusal of a name a member does not have now reads "declares no signal, type,
  rubric, fn, rule or trait". Inside `fn show<T: Describe>`, `x.describe()` of an `x: T` (or of
  a list's items, an optional, a field or what another such `fn` gives) is the method of the
  `impl` by which the type answers to the trait, never an inherent `describe` of the type in the
  member that wrote `show`, another member or the program. **A behaviour change for a program in
  no workspace:** an `impl Tagged for Price` that leaves `tag` to the trait's default beside a
  `tag` of `Price`'s own is now refused ("`Price` has a method `tag` of its own (line 7), and
  `impl Tagged for Price` leaves `tag` to trait `Tagged`, which writes out another: ... rename one
  of them, or write `tag` inside `impl Tagged for Price`"); a released Leash dropped the type's own
  `tag` without a word and ran the trait's. The same is refused across members, beside the `tag`
  a type comes with from the member that declares it. Otherwise nothing a released Leash ran is
  refused: methods did not cross before. Two members that each give a type a method of one name
  are named with their `impl`s (`a` (`a/main.leash:4`) and `c` (`c/main.leash:4`)). Two things read differently: an error in a file below a program's folder names it the
  way the program was named (`t7/util/scratch.leash:3:6`, not an absolute path beside a relative
  one), and a crossed method's fn is named `Type.method@member` in a trace.
- **A journal cut short is told.** When a process lets a journal go, the engine keeps the hash of
  the last line it wrote in `.heads/<file>.head` beside it, signed where journals are signed.
  `leash audit` holds the journal to it (`head: CUT SHORT`, exit 1) and fails a kept head a signed
  journal's key did not sign; `--head HASH` holds it to one written down elsewhere. `prune` and
  `fork` keep the new head; a journal deleted by retention takes its head with it. The audit's
  text has a new `head:` line, and its JSON a `head` object.
- **Packages: ranges, one commit fetched, one cache for the machine.** `package support from
  "..." at "^1.2"` (or `~1.2`, `>=1.2.0, <2`) takes the highest version tag in the range, and the
  lock holds that commit until `leash fetch --update yes`. `leash fetch` asks the server which
  commit `at` names and fetches that commit alone (a server that refuses is cloned whole), and
  keeps its files in `~/.cache/leash/packages/<commit>/` (`LEASH_PACKAGES`), where another
  program on the same commit copies them, held to its lock, with no network.
- **Types that take types and `fn`s cross between members.** `use money { Page, shown }` brings
  a member's `public type Page<T>` (each member makes its own `Page<Order>`) and a `public fn`
  with the types it names and the fns it calls; a called fn that is not public is refused where
  the fn is taken. Methods and rules still stay with their member.
- **A session keeps what leaves its window for a summary.** `session chat by ticket { window 20
  turns  summarized }` keeps the turns that leave the window (`"leaving"` beside `"turns"` in
  what is kept) until a task reads them as `reads: [chat(t) leaving]`, writes what it made of
  them to a memory and passes its checks; they are then let go, held to the version read. The
  engine decides neither when nor how to summarize. At most 1000 turns wait.
- **A tool server is told whose call it is.** Every MCP `tools/call` carries `_meta.leash`:
  `{"run", "addr", "agent"}`, the run's id, the step's address and the agent that made the call
  (left out for a `call` step), with an idempotency key or without one. A server that charges
  its calls to whoever's run made them reads it there.
- **Knowledge found by meaning.** `index: meaning by embedder` ranks a source's passages by the
  cosine of their vectors and the question's, from an agent that `does: embedding` (a new kind:
  `hub::embedding::nomic_embed_v1_5`, served by `llama-server --embeddings`, or any server that
  answers OpenAI's `/embeddings`). `knowledge.retrieved` says `"index": "meaning"` and `by`; a run
  played again asks no model. `leash test` plays the agent with a stand-in that hashes words, so a
  test needs no model and does not measure how well one finds.
- **A memory recalled by meaning.** `memory cases: Case by id { recall by embedder }` and
  `reads: [cases similar(problem) top 3]` give a task the three subjects nearest a text, as a
  `List<Case>`. New journal event `memory.recalled` (`memory`, `query`, `top`, `by`, and each
  subject's `key`, `version`, `score`, `value`). A task that recalls a memory may not write it.
- **Sliding windows.** `limit tool_call mail.send to 40 per sliding hour` (`sliding day`,
  `sliding week`, `sliding 30m`) counts, at each call, what was counted in the time just before
  it, so a burst across the clock's hour is never twice the limit. The board keeps each call with
  its moment; a refusal says `N since <start>`. Fixed windows are as they were; `per sliding
  month` is refused (a month is not one length). A tenant's quota reads it the same way.
- **`business_hours` knows holidays it is given**: `business_hours("Europe/Berlin", "09:00",
  "17:00", holidays: ["2026-04-06", "12-25"])`, each a date or a day of every year. No country's
  calendar is built in.
- **`leash policy check` replays `limit money … per day` and `autonomy`.** The day's money is
  counted over every run given, by the moment of each turn, so the run whose turn comes after
  the day is spent is said to stop there. Each task is put to the `autonomy` the program gives it
  now (`asked`, `notified`, `let through`) against what its journal shows; a line `N task(s)
  replayed` and, in JSON, each run's `tasks`. A changed task makes the command exit 1.
- `tool.returned` keeps a call's whole answer in `whole` (20 000 characters at most, secrets
  masked like the rest of the journal), for a host that shows what a run did: nooticr-server
  draws a call's card in the employee's thread from it. `result` is still the answer cut to a
  line. A failed call has no `whole`; a once-tool's `answer` is unchanged.
- A question answered in words says what the words may be: its `pending` entry's `context`
  carries `options` (the texts of a type such as `"sent" | "not_yet"`) or `text: true` (any
  text). A host drawing the question (nooticr-server's Inbox) offers them; an answer outside the
  options is asked again, as before. Every such question also says the type its answer is held
  to (`context.wants`: `Int`, `Text`, or the type's name as the program wrote it), so a host
  tells a question of another type from one asked before these hints.
- A person may decline a question answered in words: `reject` in `POST /runs/{id}/answers`,
  from a role that may answer it, ends the step as a refused approval does (`ask.rejected`,
  "declined by <role>"). It is not listed in the question's `choices`, which stay the words a
  host offers; the question says it takes one (`context.declines: true`).
- An answer may say which asking of its question it answers (`n` in `POST /runs/{id}/answers`,
  as the run's `pending` lists it). One for an asking that is not the one waiting is refused
  (409); the same answer again to an asking already answered so is told `again`. A host that
  sends an answer late (a retry after a lost response, a decision taken in its own app) can
  never answer a later asking of the same question with it. An exposed workflow's caller does
  the same: its run's `asks` carry `n`, its `POST <path>/runs/{id}/answers` reads it, the event
  `ask` carries it as `asking` (the socket's `n` numbers events), and the socket's `answer`
  takes it as `asking`.
- A run's status (`GET /runs/{id}`) and each row of `GET /runs` say when it began and, once it
  ended, when (`started_at`, `ended_at`, in milliseconds): a host that shows Leash's runs beside
  its own (nooticr-server's runs page) need not read each journal.
- `ANTHROPIC_BASE_URL`, as Anthropic's SDKs read it, is where an `anthropic` agent that names
  no `url` is sent: a gateway, or a test stack's scripted model, without a copy of the program.
  An agent's own `url` wins.
- **`db`: a database, read only.** `db shop { url: SHOP_DB  tool top(min: Int)
  -> List<Sale> sql "select ... where workspace_id = {tenant} and units >=
  {min}" "..." }` makes each query a tool, on Postgres, MySQL/MariaDB or SQLite
  (said by the connection string). Inputs are bound as parameters, never
  spliced; `{tenant}` is the engine's; `leash check` refuses a query that
  writes, one that reads a shared database without naming `{tenant}`, and a
  connection string with a password written out; the database refuses a write
  again (a read-only transaction, a file opened read-only). Rows come back as
  the tool's output type says. `url: SHOP_DB per tenant` gives each tenant its
  own database, by `PUT /tenants`.
- `db`, after an independent review: the query is read as its database reads it (backslashes,
  `$tag$`, nested comments, `#`, `[name]`), MySQL's `/*! */` is refused, functions a read-only
  transaction does not stop are refused (`dblink_exec`, `set_config`, `load_file`, ...), and a
  query in a variable is read as all three; only an SQLite file is written out as `url:`; on
  Postgres a value goes in as its column's type (`uuid`, `date`, `numeric`) and a query may end on
  a comment; `sslrootcert=` (Postgres) and `ssl=true` (MySQL); errors say their cause, still
  masked. The SPEC says plainly that a `db` wants a user that can only read. `kind: postgres`
  (`mysql`, `sqlite`) says which database a connection string in a variable is for, so its queries
  are read as that one reads them (refused at run time on another); a quoted name is the function it
  names (`"set_config"(...)`); each MySQL connection reads quotes as the check did (`sql_mode`).
- Two tenants whose ids name one variable (`acme-corp`, `acme_corp`) take neither's key from it,
  for a `per tenant` key and an endpoint's key alike.
- `deny.toml`: BSL-1.0 is allowed (`rustyline`'s Windows clipboard, which made
  `cargo deny` fail already), and `webpki`'s license file is read as ISC.

- **A local model server whose port was taken is started on another.** The
  engine picks a free port and gives it to `serve`; another program could bind
  it first, and the run failed with "Address already in use". Such a server is
  now started again on a fresh port, up to five times; any other early stop is
  said at once, as before.
- **`port: 8091` on a local agent**, for what outside the engine must know
  the port ahead. Taken by another program, it is said with its number;
  two agents on one port, or `port` on an agent that is not `local`, are
  refused by `leash check`. Unsaid, the engine picks one, as before.
- Items running side by side that meet the same lapsed credential at once put
  one question to the owner, not one each: looking for the question and
  putting it are one gesture.

- **A judge behind `http` is shown the task's inputs.** In the turn's
  `inputs`, masked as the question is: a classifier that is no model can go
  first in a cascade and judge "the class fits the reply" from the reply
  itself. A model's judge is shown the result alone, as before.

- **A key per tenant: `key: NOOTICR_TOKEN per tenant`.** A set of tools that
  answers for whoever its key is is called, for each tenant, with that
  tenant's own key: given by `PUT /tenants/{id}` (`{"keys": {...}}`, kept in
  the tenant's folder) or in `NOOTICR_TOKEN__<TENANT>`. A tenant with none
  calls nothing on it; the shared key is only the default tenant's.

- **A program for thousands of tenants.** A schedule may say `spread 50m`:
  each tenant begins at the moment written plus a share of it that is its own
  and the same each time, so tenants no longer all begin in the same second.
  It may say `when <condition>`, read before the run is made, from the
  tenant's profile, `today`, the workflow's notes and the shared sets: a
  tenant it does not hold for gets nothing (no journal, no tokens), and the
  moment is counted in `leash_schedule_passed_over_total`.
- `leash serve` runs one clock, one sweeper and one look at carried work for
  all the tenants of a program, in place of three threads per tenant; the
  clock reads only the journal of the run a schedule last began, and the look
  at carried work reads a tenant's board when it changed, when a run it began
  ended, or every minute (`LEASH_READY_SECS`).
- `leash serve --shard i/n` serves the tenants of one shard (`leash shard
  <tenant> <n>` says which); a call for another's is `421`. `PUT
  /tenants/{id}` provisions a tenant before it has begun anything, for
  programs whose profiles a tool serves.

- **A queued call a person refused is not asked again for 7 days.** The same
  tool with the very same inputs, asked for by a later run, begins nothing:
  the run writes `approval.queued` with `refused_before: true`, and its agent
  is told the call was refused and to propose something different. A run
  played again is told the same from its journal. Other inputs, the same call
  after 7 days, and a call nobody answered are asked about as before.

- The signal `approval_decided` may also carry `agent` and `task`: the agent
  that asked for the queued call and the task it was in. One tool is often
  offered to several agents, and a listener that keeps what a person refused
  needs to know whose proposal it was.

- **`pending: [tool by input]`** on a set of tools names a call that waits for
  a queued approval: a second call with the same value joins the first, and
  nothing is kept once it is decided (unlike `once by`, which stops every
  later call). A decided call now always leaves the board, whatever id the
  run that played it was given.

- A rule's arms after one that speaks of every call to a tool (a `for` arm with
  no `when`) no longer count for that tool: a `call` step may use a tool an
  earlier arm decides, even when the `otherwise` arm after it is `queued` or
  may `skip`.

- **A question that does not hold the run: `queued`.** `approve tool_call
  mail.send by owner timeout 24h queued`, or `, queued` on an `ask` arm of a
  rule (`ask owner otherwise, else admin after 4h, timeout 3d, queued`): a
  call a person must approve is not awaited. It is handed, with its exact
  inputs, to a run of its own begun as `spawn` begins one (its own id,
  journal and audit; `leash serve` on the same server, `leash run` beside
  the journal, `Engine::on_spawn`), which asks the person with the line's
  backups and timeout, calls no model, makes the call on a yes and none on
  a no or a timeout, and writes `approval.decided` (`made`, `refused`,
  `skipped`, `failed`). The run that asked writes `approval.queued`, its
  agent is told "Queued for the approval of owner (id …) … Do not call it
  again.", and it goes on and ends: the next moment of its schedule is not
  skipped. The same call queued twice by one run, or by a replay, begins one
  child; a later run that asks for the same call (by its `once by` input,
  else its inputs) while it waits is told it already waits and queues
  nothing; `once by` holds in the child. A queued arm is still a way out for
  untrusted text. A program that declares `signal approval_decided: T` is
  told what was decided, and its `on signal approval_decided` workflows
  begin. `leash status`, `leash audit` and `GET /runs/{id}` list a run's
  `queued` calls and where each stands; `leash rules` and `leash policy
  check` say `queued`. In a test, the child is played
  beside the run and `answer queued mail.send with approve` answers it. A
  `call` step is refused a tool the policy may queue.

- Fixed: a list run through `unique_by`, `take_while` or `skip_while` kept its item type only for the type checker; the untrusted-text check lost it, and then read a field of that name as marked whenever any other type marked one so named.

- A task handed up by `escalate to` is on record (`task.escalated`, from, to, after), so tests can `expect event task.escalated` and coverage counts it.

- **A step debugger: `leash dap`.** It speaks the Debug Adapter Protocol on
  standard input and output, so an editor steps through a Leash run as
  through a program of another language. A test is played with its script
  and no model; a run (`workflow`, `inputs`, `as`, `journal`) on its real
  models. Breakpoints on steps (a line with no step stops at the next one,
  a line no workflow holds is refused and says why), with conditions;
  next, step in (a block, the workflow a `run` plays), step out, pause; the
  stack of workflows and blocks with their lines; the values in reach
  (inputs, `let`s, task outputs, notes), records and lists opened; any
  expression read where the run stands; the run's events printed as they
  are written; stops where an `ensure` fails or an attempt of a task fails
  (exception filters `ensure` and `task`). A run that asks a person stops
  there, "waiting for owner: Send this note?", and `answer approve`,
  `answer reject` or `answer <value>` from the debug console answers it.
  The engine tells a debugger of each step and event through
  `runtime::Debugger` (`Engine::debugger`, `testing::run_test_debugged`);
  a run with none pays nothing for it.
- **VS Code 1.2.0** debugs: *Debug this test* above each test, the
  debugger `leash` in `launch.json` with *Leash: Debug a test* and *Leash:
  Debug a run*, breakpoints in `.leash` files.

## 2.7.0 (2026-12-16)

A model sees every kind of file now, in what a task reads and in what its
tools hand back: pictures, sound, video, PDFs and office files, 3D models.
A program's workflow and a run's progress are data (`--format json`) and are
drawn beside the code in VS Code. Tests keep snapshots of what they check.
`leash costs` adds up what runs spent, and `leash new --from` starts from any
example inside the binary. 2.6.0 was never published: its changes, below,
come with this one.

Breaking: `Video`, `Document`, `Model3D` and `File` are names of the
language; a program that used one as a name of its own renames it.

- **Snapshots in tests.** `expect snapshot` holds when the run's result is
  the value kept in the program's `snapshots/<test>.snap`; `expect snapshot
  of EXPR` for any value an `expect` reads (`result.summary`, a note, a
  figure), `expect snapshot "name" of EXPR` for a second one of a test, in
  `<test>-<name>.snap`. A file is a few lines of header (test, expression,
  plan fingerprint), `---`, the value as pretty JSON with its keys in order.
  A snapshot with no file fails as `new snapshot, not yet accepted`, a changed
  one with a line-by-line diff; both write `<file>.snap.new`. `leash test
  --snapshots accept` writes the snapshots of every test that passes
  otherwise, and removes the files no test keeps (said as a warning without
  it); the last lines count them: `snapshots: 3 checked, 1 new, 1 changed`.
  The compiler reads the expression like any `expect`, and refuses two
  snapshots that would share a file. `examples/triage` keeps one; the
  editors' grammars know the word.

- **The plan and a run as data.** `leash plan <program> --format json` gives
  each workflow as a tree of steps: `addr`, `name`, `kind` (task, ask, call,
  run, workflow, spawn, if, match arm, branch, for, repeat, parallel, start,
  follow, watch, say, wait, emit, keep, post, break, continue), `file`,
  `line`, what the kind holds (a task's agent, `ensure` count, checks and
  tools; an ask's role and type; a call's tool; an `if`'s condition) and its
  `children`; an `if` holds a `branch` for each side. `leash status <journal>
  --format json` gives, for each step played, its attempts, agent, model,
  turns, tokens, milliseconds, every check with its verdict, its output (the
  first 500 characters) and the questions open at it; with the program, a
  `graph`: the whole plan, each step with its state (`done`, `running`,
  `waiting`, `failed`, `cancelled`, `skipped`, `not played`). The text of both
  commands is as it was. The VS Code extension draws them (1.1.0: *Leash:
  Show Workflow*, *Leash: Show Run*).

- The code is formatted by `cargo fmt` and clippy finds nothing to say, on
  the crate, its tests and `leash-client`; the CI holds both. `leash costs` has
  its section in the book, beside `leash status`.

- `leash costs <program>` reports what runs spent across every run in a runs
  folder: `--by workflow|step|agent|model|version|tenant|day`, `--since` and
  `--until` (a date or a duration ago), `--format text|json|csv`. Per group it
  sums runs, model turns, input, output and cache-read tokens, money (each
  currency apart, never mixed) and tool calls, most money first, with a total;
  `--by workflow` adds the mean and p90 cost per run. An agent with no `price`
  shows its tokens and "no price". Read-only: no model is called.

- `leash new --list` names the examples that are inside the binary, each with
  a line on what it is, and `leash new <dir> --from <example>` writes one into a
  new or empty folder, with the commands to run next (`leash check`,
  `leash test`, and the `.env` to fill in when it has a `.env.example`). The
  examples are embedded when `leash` is built, so a binary installed alone has
  them; `--from` is refused with `--agent`. The examples `outreach` and
  `verified` now open with a line on what they are.

- **Files a model sees.** New types `Video`, `Document` (PDF, office, text),
  `Model3D` (glTF, GLB, OBJ, STL, PLY, USDZ, USDA) and `File` (any file),
  each the path of a file like `Audio` and `Image`. A task that `reads:` a
  file shows it to its model: as the file itself where the provider takes it
  (Anthropic: pictures as `image`, PDFs as `document` blocks; OpenAI: pictures
  as `image_url`, PDFs as `file` parts on OpenAI's own service, recordings as
  `input_audio` with `takes: [audio]`; `http`: what the agent `takes:`, in a
  `files` list), and in another form where it does not: a PDF or an office
  file (`.docx`, `.xlsx`, `.pptx`, OpenDocument) by its text, a recording by
  what the agent named by the new `hears:` setting writes down, a video by
  stills taken with `ffmpeg` and what is said in it, a 3D model by its
  meshes, vertices, faces and bounds, worked out by the engine, and its text
  form. Other bytes are refused; so is, where the program is read, a recording
  to an agent sent files that is neither sent recordings nor has `hears:`.
- **What comes back is seen.** A picture, a recording or a file an MCP tool
  answers (`image`, `audio`, `resource` parts), and the body of an `api` call
  that is a file, are kept under `out/files/` and answered by their path
  (MCP: the path, the paths, or `{text, files}` beside words; they were
  dropped before). Inside an agent's loop, a file a tool or an offered
  workflow hands back is shown to the model with that answer: in Anthropic's
  `tool_result`, in a message after the tool messages for OpenAI, in the
  result's `files` for `http`. The model sees what it just made.
- **Limits and the journal.** `max_file:` (20 MB unless said) and
  `max_turn_files:` (32 MB) on an agent, with each provider's own limits
  besides; past them, a file a task reads fails the attempt and one a tool
  answered is not shown, both saying why. `agent.turn` and `tool.returned`
  name each file shown (`files`: path, type, size, `sha256`, how it was
  shown), never its bytes; what a recording said is kept (`file.heard`) and
  read back when the run is played again. The text a file is shown as is
  marked as text from outside, and under a data policy that masks or denies
  something to the model, files go as words only, which are masked.
- `Video`, `Document`, `Model3D` and `File` are names of the language now: a
  program's own type takes another. A text that named a picture in `reads:`
  is shown as before.

## 2.6.0 (2026-12-16)

Leash is ready to run beside a production backend. `leash serve` drains on
SIGTERM and resumes what it left, bounds its connections, bodies and callers,
keeps its connections alive, says what it does on `/metrics` and in JSON logs,
and lets several replicas share one folder of runs, a run walked by one at a
time. `leash-client` drives it from a Rust application. `leash test` filters
tests and says which steps and branches of the plan no test played. Versions
2.4.0 and 2.5.0 were never published: their changes, below, come with this
one. Linux on ARM (aarch64) has its own binary from this release on.

Nothing changes for a program; a second, different answer to a question is
now a 409 (was 400), and the same answer again a 200.

- **`leash repl` at a terminal** edits the line (arrows, Home/End,
  Ctrl-A/E/W/U, Ctrl-R), keeps its history in `$LEASH_HOME/repl_history` (or
  `~/.leash/repl_history`), and completes with Tab the commands, the names of
  the session and of the program, and the methods after a `.`. Ctrl-C clears
  the line; Ctrl-D on an empty line leaves. Piped input is read as before.

- **`leash test --filter TEXT`**: only the tests whose name holds the text
  (repeated, or `--filter a,b`: any of them), as `cargo test NAME`; the last
  line says how many were left out (`2 test(s), 0 failed, 3 filtered out`).
- **`leash test --coverage yes|json`**: what of the plan the tests played,
  read from their journals as `leash audit` reads a run. For each workflow,
  the steps no test reached (tasks, questions, calls, runs, `say`, `emit`,
  waits, an `ensure` of the workflow...) and the branches none took (an `if`
  never true or never false, a `match` arm never matched, a loop never
  entered, a `break` or `continue` never hit, an `on fail` never played, an
  `on error` or `on cancel`, an approval never answered no, a timeout), each
  at its file and line, then a total percentage. `json`: the report alone on
  stdout, the tests on stderr; `--coverage-out FILE` writes it to a file.
  For a workspace, member by member. SPEC §9, *Which tests, and what of the
  plan they played*.
- **`leash test --coverage-min N`**: exits 1 when the total coverage is
  under N percent, for a pipeline.

- **`leash-client`, Leash from a Rust backend** (`clients/rust/`): an async
  crate (`tokio`, `reqwest` with rustls, `serde`) for an application that
  runs Leash beside it as its own process or container. It starts runs
  (`start_run`, `start` with context, tenant and who started it), reads them
  (`run`, `runs`), follows a run's live feed as a `Stream` of typed events
  that is taken up again after a lost connection without giving an event
  twice, waits until a run ends or waits on someone, answers questions,
  sends signals (idempotent with their own id), stops runs, and reads
  `/workflows`, `/tenants`, `/rules`, `/health` and `/ready`. Every answer of
  the server is a typed value that keeps what it does not name; every
  refusal an error with the status and the server's words. Read calls are
  tried again on a refused connection or a 503, a call that changes
  something never. `examples/axum_backend.rs` relays a run to an `axum`
  service's own server-sent events. Its tests play against a real `leash
  serve`, with a stand-in model. The book's new section, [Calling Leash from
  a Rust server](docs/src/ch15-05-rust-client.md), shows the deployment:
  Leash beside the backend, the backend's tools given to Leash over MCP, a
  token each way.

`leash serve` is ready to run in production: it drains on `SIGTERM`, keeps
what it accepted across a stop or a crash, bounds what callers can hold,
and says what it does in metrics and structured logs. Several servers may
share one folder of runs. Nothing changes for a program; a caller sees a
few new headers and fields.

- **Stopping.** `SIGTERM` or `SIGINT` drains the server: `/ready` answers
  503 `draining`, a call that would begin or change something is answered
  503 with `Retry-After`, reads are still answered, schedules, sweeps and
  NATS consumers begin nothing more, and the walks under way have
  `--drain-timeout` seconds (25) to end before the process exits 0. A run
  still walking is resumed from its journal at the next start. A second
  signal exits at once.
- **Nothing accepted is lost.** A run accepted and still waiting for a place
  (`--max-runs`) had only an empty journal and its inputs in memory: a stop
  or a crash lost it. What it is begun with is now kept beside the journal
  (`<id>.jsonl.launch`) until its first line is written, and the next start
  begins it.
- **Idempotency.** `POST /runs` takes `Idempotency-Key` (or `"key"`): sent
  again, it answers the run the first one began (200, `"new": false`; 409 for
  another workflow). The secret that endpoint ids and these keys are made from
  is kept in the runs folder (`.server-secret`): before, a restart made a new
  one, and a key asked again after a restart began a second run. The same
  answer sent twice to a question is 200 `"again": true`; another answer to a
  question already answered is 409, not 400.
- **Limits.** `--max-connections N` (1024): one more connection is answered
  503 with `Retry-After`. A request's head must arrive within 10 s and its
  body within 60 s (408), however slowly the bytes come; a body too large is
  413 (it was 400), a line or headers too long 431. Chunked bodies and
  `Expect: 100-continue` are read. A connection the system has no thread for
  is closed, where it brought the server down.
- **Observability.** `GET /metrics` in the Prometheus text format (requests,
  durations, connections, runs by state, walking and queued, run durations,
  model turns, tokens and cost, tool calls and errors), behind `LEASH_TOKEN`
  unless `--metrics open` (`off`: not served). Every answer carries
  `x-request-id`, the caller's or one made. `--log json`: every line as one
  JSON object, and a line per request with its id, status and duration.
- **Tokens.** `LEASH_TOKEN_PREVIOUS` is let in beside `LEASH_TOKEN` while
  callers move to a new token. Tokens are compared as SHA-256 digests in
  constant time, so the time says nothing of their length either.
- **Replicas.** Two servers over one folder could make the same run id in the
  same millisecond; ids now carry a part of each process's own. A process
  renews the marks of the runs it walks every minute, so a long model call is
  never taken for an abandoned run by a replica on another machine. SPEC §12
  says which topologies are supported.
- **The owner's feed.** `GET /runs/{id}/events` honours `Last-Event-ID` (or
  `?after=N`); it sends a comment at once and every 5 s of quiet, and reads
  only what the journal gained since its last look.
- **Building in a git worktree** no longer runs the build script and links
  again on every `cargo build`.
- **Connections kept open.** An HTTP/1.1 connection now answers request
  after request instead of one (`connection: keep-alive`): it waits
  `--keep-alive` seconds (5; `0` for one request a connection) for the next,
  answers at most `--keep-alive-requests` (1000), honours `Connection:
  close` and HTTP/1.0, answers requests sent back to back in order, and is
  closed when the server drains or three quarters of `--max-connections`
  are taken. Feeds and sockets keep a connection of their own. Answers are
  written in one piece, with no delay; one the caller does not read in 60
  seconds ends the connection. 1000 sequential `GET /workflows` on this
  machine: 0.17 s to 0.10 s with `leash-client`, 0.14 s to 0.08 s with
  `curl`. `leash_http_connection_reuses_total` counts the requests that
  found a connection open.
- **`--rate-limit N/s`** (or `/min`, `/h`; `--rate-burst N`): each caller
  of the owner's routes, by its token and role or by its address, has a
  bucket of calls; one more is 429 with `Retry-After`, counted as
  `leash_http_refused_total{reason="rate"}`. Off by default. The probes,
  `/metrics` and exposed workflows (which have their own `limit`) are not
  counted.
- **A panic does not spread.** The server's shared tables are taken as
  they are when a thread panicked while holding one, where every later
  request used to panic too.
- **The sweeper looks at the runs still going.** Every 30 seconds it read
  every journal of the folder; it now reads those not seen to end (kept as
  they are begun and walked), and every journal at the start and every 10
  minutes. A tick costs the runs under way, not the folder's history.
  `leash_sweep_watched_runs` and `leash_sweep_full_scans_total` say so.
- **Idempotency under a race.** Two `POST /runs` with one
  `Idempotency-Key` at the same moment could both answer 201; one now
  answers 201 and the other 200 `"new": false` with the same id.
- **`leash deploy` with replicas.** `replicas` over 1 is allowed: compose
  runs them over the member's named volume (`deploy.replicas`, no fixed
  `hostname`, a range of published ports); Kubernetes needs
  `runs_access = "ReadWriteMany"` (a `storage_class` that provides it) and
  then mounts one claim in every pod, and refuses a `ReadWriteOnce` volume
  with the reason. The generated files give the server 30 seconds to stop:
  `stop_grace_period: 30s` under compose (also in `leash docker`'s),
  `terminationGracePeriodSeconds: 30` on Kubernetes (it was 60).

## 2.5.0 (2026-12-16)

Leash code can now be shared between repositories as packages, pinned to a
commit and checked offline. Loops can be left early with `break` and
`continue`, on record so that an audit and a replay agree. `leash repl` tries
a line at a time, and `leash doc` writes a program's documentation. `web_search` can be answered by a search tool the program
imports. Version 2.4.0 was never published: its changes, below, come with
this one.

`break` and `continue` are now words of the language: a value named so is
renamed. Nothing else changes for a program that uses none of this.

- **`leash doc [program] [--out DIR] [--format md|html] [--all yes]`**: the
  program's documentation, as rustdoc or godoc write theirs. A page for each
  module and an index, from the program as `leash check` reads it, modules
  and packages with it: each workflow, task, `fn`, rule, type (its fields
  with their `///`), enum (its variants), trait, signal, rubric, agent (its
  provider and model, never its key), set of tools and `api` (each tool's
  inputs, output, whether it reads or acts, whether it is `untrusted`),
  schedule and role, with its signature as written, laid out by `leash fmt`,
  its `///` text, its file and line, and whether it is `public`. A type named
  in a signature links to its declaration. A package's own pages are under its
  name, with its `public` names only (`--all yes`: all of them). Markdown by
  default; `--format html` writes a static site of one CSS file, no script and
  nothing fetched, every text escaped. Written to `<program>/.leash/doc`
  unless `--out` says where, and the same for the same program: sorted, no
  date. `leash doc --check` writes nothing and exits 1 listing each `public`
  declaration of the program with no `///`, for CI.

- **`leash repl [program]`**: Leash a line at a time, as `python`, `node` or
  `ghci`. An expression is printed with its value and its type (`[1, 2,
  3].map(x => x * 2)` gives `[2, 4, 6]  : List<Int>`), `let` names a value
  for the lines after it, and `fn`, `type`, `enum`, `trait`, `impl` and
  `rule` are kept (declared again, replaced). Given a program, or in a folder
  with a `main.leash`, its declarations and modules are at hand. Each line is
  written into the program and held to the compiler's every rule, then worked
  out by the engine's own evaluator: a refusal is the compiler's, with the
  line under it, and the session goes on. Nothing reaches a model, a tool or a
  person: a task, a workflow, `run`, `ask`, `call` or a rule that asks a tool
  is refused with what it needs, `leash run`. Commands: `:type`, `:list`,
  `:load FILE`, `:reset`, `:help`, `:quit` (or the end of the input). The
  prompt (`leash> `, `....> ` while a bracket or a `"""` is open) is shown
  only in a terminal; piped, `printf '1 + 2\n' | leash repl` prints `3  :
  Int`.

- **Packages: Leash code from another repository.** `package support from
  "https://github.com/acme/leash-support" at "v1.2.0"` in `main.leash` reads
  another program's folder under a name: its `public` tasks, workflows, `fn`s,
  types, rubrics and signals are `support::tasks::classify` and the like, and a
  test scripts them as the program's own (`task support::tasks::classify
  returns ...`). `leash fetch` is the only command that fetches: it clones each
  package with `git`, turns the tag or branch into a full commit, keeps the
  files in `.leash/packages/<name>-<commit>/` and writes `packages.lock` with
  a sha256 of them; every other command reads the lock and those files, never
  the network, and refuses a package not fetched or changed since. `package lib
  from "../shared/lib"` reads a folder as it is, for working on a package. A
  package's agents, policy, roles and tools stay with it: its tasks run under
  the program's agents and policy, and a tool a package uses must be declared
  by the program. Packages may need packages; a ring, or two versions of one,
  is refused. A package's commit is part of the plan, so a run finishes on the
  code it began with, and a kept version holds a copy of its packages.
  `package` is a word at the top of a file only: it names anything elsewhere.

- **`web_search { tool: set.tool }`**: a search tool the program declares,
  such as a search MCP server imported with `leash tools add`, can answer
  `web_search` instead of a service by its address. It takes `query: Text`
  (any other input optional) and answers a `Text`; its answer stays untrusted.
- **`break` and `continue`** leave the innermost `for` or `repeat` early,
  usually from an `if` or a `match` inside it: `continue` ends the item under
  way (what it yielded stays), `break` ends it and begins no later one. The
  journal says where (`item.skipped`, `loop.broke`), a run played again leaves
  at the same item, and `leash audit` does not owe the steps left out. They
  are refused outside a loop, in a `parallel { }` block, between `start` and
  `await`, and in a `for … parallel N`. `break` and `continue` are now words
  of the language: a value named so is renamed.

## 2.4.0 (2026-12-16)

Leash brings, as its own tools, what an agent needs to use a computer: files
read and edited exactly, the web read and searched, code and commands run in a
sandbox, programs kept running. A packaged MCP server (npm, PyPI, crates.io)
becomes a set of tools with one command, `leash tools add`. Agents can make
their own tasks and write workflows, held to the same compiler as the
program. The language gains patterns and raw texts, maps, more on lists and
texts, and dates by months, working days and time zones. A Python
application can run Leash workflows through `leashlang`.

`Map` is now a type's name: a program that declared its own `type Map`
renames it. Nothing else changes for a program that uses none of this.

- **Leash from Python.** The `leashlang` package (`python/`) runs a workflow from a Python application, reads
  its result, lists the questions it waits on and answers them, through the `leash` program and its journal.

- **`leash tools add <program> <package> --from npm|pypi|crates`** reads a package's latest version, pins it,
  starts the server once to list its tools and writes the `tools` set into `main.leash`. A server started on
  the machine now also gets the machine's proxy and certificate settings, so `npx` and `uvx` can fetch it.

- **Dates and moments.** On a date: `.add_months`, `.add_years`, `.add_workdays`, `.workdays_until`,
  `.is_weekend`, `.month_start`, `.month_end`, `.week_start`, `.year_of`, `.month_of`, `.day_of`, `.iso_week`,
  `.formatted("D MMMM YYYY")`. On a moment (`started`): `.add_minutes`, `.add_hours`, `.minutes_until`,
  `.day_in("Europe/Paris")`, `.time_in(zone)`, `.is_moment`.

- **MCP servers started on this machine.** `tools git { command: "uvx" args: ["mcp-server-git==…"] env: [NAME] use: [...] }`
  starts a packaged MCP server (`npx`, `uvx`, a `cargo install`ed binary) at the first call of a run and
  speaks to it over its standard input and output. One process serves the whole run; it gets only the basic
  variables and those named in `env`; its tools are locked, described and gated like those of any server.

### Language

- **Tasks and workflows an agent makes.** `use tools { new_task, new_workflow }`
  and `tools: [..., new_task, new_workflow]` let a task's agent hand part of its
  work to a task it describes (goal, tools among its own, checks on `result`)
  or write a workflow in Leash and run it. Both are compiled as the program is,
  in its context, and refused for anything the calling task could not do
  itself (another tool, workflow or agent; `spawn`, `start`, `emit`, a
  schedule, any declaration but the workflow); the compiler's words go back to
  the agent, which may mend and send again. They are played inside the run as
  a workflow offered as a tool is, journaled (`task.made`, `workflow.made`,
  `made.refused`, with the source), replayed from the journal, two deep at
  most, `makes:` of them a task (10 by default), their turns and money the
  run's. The policy names them `leash.new_task` and `leash.new_workflow`; an
  approval shows the source. `delegates: [writer]` names the agents a task's
  agent may hand work to. `leash adopt <program> <RUN.jsonl> [--as NAME]`
  keeps a workflow an agent wrote as `workflows/NAME.leash`.
- **A task that looks**: an `Image`, or a list of them, named in a task's
  `reads:` is shown to its model as the picture itself (`anthropic` and
  `openai` agents), so a model can look at what it made and mend it.
- **Patterns**: `.matches`, `.find_all`, `.capture`, `.captures`,
  `.replace_all` and `.split_by` search a text with a regular expression (Rust's
  `regex`: linear time, whoever wrote the pattern). A pattern written in the
  program is read by `leash check`.
- **Raw texts**: `r"..."` and `r"""..."""` are read as written, with no escape
  and no value between braces: `r"PO-(\d{4})"`.
- **More on texts**: `.slice`, `.first_chars`, `.last_chars`, `.pad_start`,
  `.pad_end`, `.shortened`, `.capitalized`, `.line_count`, `.sha256`,
  `.to_base64` / `.from_base64`, `.url_encoded` / `.url_decoded`.
- **Lists as sets**: `.intersect`, `.union`, `.minus`; and `.windows(n)`,
  `.slice(from, n)`, `.average`.
- **Maps**: `Map<Text, T>`, values under texts, in the order the keys came.
  Written `Map { "nord": 3, "{name}": 4 }`, or made from a list
  (`pairs.to_map`, `leads.to_map(l => l.company)`); read with `.get` (`T?`),
  `.has`, `.keys`, `.values`, `.entries`, `.len`, `.is_empty` and `for (k, v)
  in m`; made anew with `.with`, `.without`, `.merge`, `.map_values`,
  `.filter`. Outside the program a map is a JSON object: a model is told
  `additionalProperties` of the value's type, and what it hands in is held to
  it. Keys are texts, as JSON's are; `Map` is now a name of the language.

### Working on a project's files

- **New file tools** (`use tools { ... }`): `read_lines` (a file's lines,
  each after its number, 2,000 at a time, saying where to read on),
  `edit_file` (`old_text` replaced by `new_text` where it is in the file
  once; refused, saying how many times and on which lines, when it is there
  several times, unless `all: true`), `append_file`, `make_dir`,
  `move_file` (replaces nothing; a folder holding a kept file is not
  moved), `delete_file` (a file, or an empty folder; never a tree),
  `diff_files` and `diff_text` (a unified diff), and `file_info` (size,
  lines, when it was changed). They keep to the program's directory, follow
  no link and never touch the files an agent never writes, as `read_file`
  and `write_file` do. Those that change files are `acts`, and write
  nothing in `leash test` unless the test says what they answer.
- `read_file` takes `from_line` and `lines` to read a part; a file over
  200,000 characters is given in whole lines, its last line saying where to
  read on.
- `find_files` (and `files(...)`) read globs: `**`, `?`, `{a,b}`, `[abc]`.
  `*` still crosses folders, as before.
- `grep` takes `regex: true` (a regular expression), `ignore_case`, `files`
  (a pattern the paths must match) and `context` (lines around each line
  found). Without them it answers as before.
- An input of a tool's contract that may be left out is no longer asked for
  by the checker in a `call` or a `check`.
- `edit_file` and `write_file` keep a file's permissions (an executable
  script stays one).

### The web, as the engine's own tools

- **`fetch_page(url)`** reads a page as text: headings, lists, links as
  `text (address)`, code (blocks fenced), no script or style; JSON and plain
  text as they are; a PDF by its text. Up to 10 MB in 30 seconds, and the
  first 100,000 characters, saying where a longer page was cut.
- **`web_search(query)`** asks the search service a `web_search { url: …
  key: NAME  protocol: brave | searxng | tavily }` block names, and answers
  the first eight results (title, address, a few words). A program with no
  block fails at the first search, saying which block to write.
- **`download_file(url, path)`** keeps what an address holds (up to 50 MB)
  in a file of the program's directory, under `write_file`'s rules. It acts.
- **Held to `egress`, and harder:** https (http only to a host an `egress
  allow` names), never this machine or its network unless an `egress allow`
  names that host exactly, by name and by the address it resolves to, the
  connection pinned to the address checked; five redirects at most, each
  held the same. A refusal before the call is `tool.denied`, reason `egress`.
- **Untrusted, and scripted in tests:** what `fetch_page` and `web_search`
  answer is marked untrusted (a task offered them is refused a tool that acts
  without a person's approval); in `leash test` they answer only as the test
  says and touch no network.

### Running things

- **`run_shell` and `run_js`**: a bash script, or JavaScript run by Node.js,
  in the sandbox `run_python` runs in (a folder of its own, no network, none
  of the engine's environment, limits on time, memory, files and
  processes); a shell script's error output follows what it printed. The
  sandbox is one for the three, and what code leaves running is stopped
  when it ends, a program that left its group included.
- **Kept to its folder**: on a kernel with Landlock (Linux 5.13 and later),
  code reads nothing of the machine but the system's folders and writes
  nothing but its own folder.
- **`sandbox { root: "work"  timeout: 60s }`**: the code works on a folder
  of the program's files (made if missing; never the program's directory,
  nor one holding `.env`, a journal or the program), with that much time.
  It needs Landlock and is refused without; the code tools then act. A test
  runs no code there: it says what the tool answers.
- **Processes**: `start_process`, `process_output`, `wait_process` and
  `stop_process` run a program a `tools ... { allow: [...] }` set lists and
  keep it running while the agent works (a dev server, a watcher); every one
  still running is stopped when the run's play ends. Starting one acts; a
  program whose policy holds a listed program must hold
  `leash.start_process` too. A test says what they answer.
- **`which` and `machine_info`**: whether a program is on the machine, and
  what the machine is (system, processors, memory, which code can run),
  with nothing of a person or of the engine.
- `run_python`, and the other engine tools that run things, can now be
  scripted in a test (`tool run_python returns "42"`), as the specification
  already said; a tool input the contract marks optional may be left out of
  a `call` or a `check`.

## 2.3.0 (2026-12-15)

Each client chooses what its agents do alone: one rule for every action of a
program, set per client for a tool, an agent or a workflow, within bounds the
code keeps. Agents start small workflows themselves, as tools, and every such
call is easy to follow in traces, status and across runs. Turns over
Anthropic read the whole conversation back from the cache.

Nothing changes for a program that uses none of this.

### A workflow an agent starts itself

- **A workflow offered as a tool:** a task's `tools:` may name a workflow of
  the program by its path (`tools: [read_products,
  workflows::design::make_banner]`). Its agent is offered a tool named after
  the workflow, described by the `///` lines above it, whose arguments are its
  inputs (a JSON schema of their types; an input with a default may be left
  out) and whose answer is its result. A call plays the workflow inside the
  run, as `run` does, as the run's role, and hands its result back; its
  failure is a tool error the agent reads.
- **The same guardrails as any tool:** the policy names it
  `workflow.<name>` (`approve tool_call workflow.publish_visual by owner`,
  `limit tool_call workflow.* to 6`, gates, rules); what its tasks spend
  counts toward the run's limits; it acts unless the compiler finds it acts on
  nothing (every tool it reaches only reads, no `spawn`, no signal), so a task
  that reads untrusted text is refused one that acts, and what the agent
  writes as its arguments is untrusted input of the workflow. Its `access` is
  held. A workflow offered to a task it starts itself is refused, and no run
  holds more than 8 inside one another.
- **Journaled and resumed:** `workflow.called`, `workflow.returned` and
  `workflow.waiting` under the task; a call that ended is read back, never
  begun twice, after a crash or in a later attempt; a person asked inside the
  workflow parks the task, which goes on as the same attempt.
- **The model can tell it from a tool:** it is shown as
  `workflow_make_banner`, and its description ends with a sentence saying
  that calling it starts a workflow of the program, which may take a while
  and may wait for a person's approval. Only the model sees the prefix (a
  call by the bare name is read the same); the policy keeps
  `workflow.make_banner`, and tests name it by its path, its name or
  `workflow_make_banner`.
- **Easy to find and follow:** every journal line of a call, and inside the
  workflow it started, carries `call` (the workflow's path, the call's key,
  its place), and `workflow.called` says the task and the agent. `leash
  trace` makes the workflow a span of its own, `workflow make_banner`, under
  the call in the task's attempt (attributes `leash.workflow`,
  `leash.call.key`, `leash.call.task`, `gen_ai.agent.name`,
  `leash.call.outcome`, `leash.call.waiting_on_person`), with its steps under
  it. `leash status` and the tree of a run draw it under the task with its
  state (running, waiting on a person, done, failed), and the task waits with
  it; `leash audit` and `leash explain` list the calls. **`leash calls
  <program> --workflow make_banner`** lists every call across the runs of a
  folder (run, when, task, agent, state, result; `--since`, `--state`,
  `--json`), and `GET /runs?called=make_banner` does the same on a server.
- **In tests, the editor and `leash org`:** `task t calls
  workflows::design::make_banner(...)` scripts the call and the workflow's own
  tasks are scripted as usual; `expect begun` says it was started. Hover and
  go to definition work on the name in `tools:`, an unknown path is told the
  workflows it could be, `leash doctor` lists the set and `leash org` says
  which agent can start which workflow. `examples/toolbox` is a creative
  producer with a toolbox of design workflows.

### One rule for every action, set by each client

- **`rule actions for every action { ... }`:** one adjustable rule speaks of
  every tool that acts (a contract that says `acts` or `once`, an api tool
  that is not a `get`, a tool its set does not list in `reads:`, a tool
  nothing describes); `for every action in [mail, shop]` keeps to some sets
  and `for [mail.send, shop.*]` names tools. Tools that only read are not
  asked about.
- **Arms and bounds for some tools:** `ask owner for mail.send`, `never for
  shop.close_account`, `owner may change it up to auto for [mail.send]`. A
  condition reads the inputs of the tool its line names.
- **`always`:** `always ask owner for shop.refund when cents > 5000` keeps
  that level against every setting, as `never` does.
- **Backups and timeouts on an `ask` arm:** `, else admin after 4h`, `,
  timeout 20h`, `, timeout 20h skip "why"`, as on `approve` (`ask.escalated`,
  `approval.skipped`). One rule can replace many `approve` lines without
  losing what they did.
- **Settings by scope:** a setting speaks of every call, or of a tool, a set,
  an agent (and the agents that start from it), a workflow, or several
  together: `leash rules prog set actions auto for send --as owner`, `… for
  agent billing`, `… reset actions for send`; `POST /rules/{name}` takes
  `"for"` or `"scope"`; in a test, `rule actions set auto for send as owner`.
  The most specific setting decides (tool, then set; then workflow, then
  agent), always held to the code's bounds; stricter rules, `approve`, gates
  and limits still win. `approve always` on a rule over several tools sets
  that tool alone. Settings are kept on the tenant's board.
- **What a client can set:** `leash rules` and `GET /rules` list each rule's
  scopes (the program, each set and tool, each agent, each workflow) with
  what the code says there, what each role may set, the level that holds now
  and where it comes from: enough for a screen of settings.
- **A rule that asks is a way out for untrusted text,** as `approve` is: a
  task that reads a customer's mail may be offered a tool that a rule asks a
  person about for every call. A bound that lets a role make such calls
  automatic must end with `even untrusted`, or the compiler refuses it on its
  own line; the `rule.applied` line of each call that goes out on such a
  setting then says `untrusted: true`, with the setting's scope, who set it,
  when and the version.
- **`examples/client-rules`:** a whole program with one rule for every
  action, a client who makes emails automatic, refunds over 50.00 always
  asked, and closing an account never.
- **Nothing changes for a program that says nothing new:** a rule over one
  tool, its settings with no scope, `approve` and `autonomy` are as they
  were. `rule.applied` lines gain `scope`, `set_by` and `set_at` where a
  setting decided, and `workflow` where the call was made in one.

### Cheaper turns over Anthropic

- **A task's conversation is kept from one turn to the next.** Over
  Anthropic's API each turn re-sent everything said so far (a skill the
  model loaded, every tool's answer) at the full input price; only the
  tools and the system text were kept. Now the last message of each turn
  is marked too, and the message the turn before ended on keeps its mark,
  so the next turn reads all of it back from the provider's cache. Four
  marks at most, as the API takes; the model's own turns are sent back
  untouched. A first turn is marked only where the model has a tool to
  work with, since a turn that only answers would never read it back. On
  by default, with nothing to say; other providers are unchanged.
- **`leash status` says what the cache served**: under the money, the
  tokens read back from the provider's cache and written to it, when there
  are any. The journal and `cost` already counted them apart.

## 2.2.0 (2026-12-15)

Teams of agents that keep their own day: a program's work in queues with an
owner, handoffs with terms, notes shared by several workflows, events that
begin a short workflow of their own, retries that do nothing twice (`once`),
short tool contracts, and `today` in the client's time zone.

### Upgrading

- **Tests may need a line less.** Waiting for an approval no longer counts as
  an attempt, so a test that scripted three `calls … then` stages for two
  attempts now scripts one too many: remove the first stage.
- **A scripted line that never answered fails the test**, as the book always
  said: remove `task t returns …` lines the run never uses.
- **Nothing else changes for a program that says nothing new**: no `zone`
  means the day is UTC's, as before.

### The day in the client's time zone

- **`zone "Europe/Paris"`:** at the top of a file, once per program, the
  time zone a run reads its day in. `today` is the day the run began there
  (a run at 00:30 in Paris on 2 January reads `"2027-01-02"`); `started` is
  still the moment in UTC. A name that is not an IANA zone is refused with
  the one most likely meant; a second `zone` is refused. A `schedule` that
  names no zone counts its hours in the program's. Programs that say nothing
  are unchanged: their day is UTC's.
- **A tenant's own zone:** a field `zone: Text` of the `tenant` profile names
  each tenant's zone, which wins over the program's; an empty one leaves the
  program's, and one that is not a zone refuses the run like any profile that
  does not hold (`leash check` says so of `tenants/*.json`).
- **Recorded on the first line:** the zone a run uses is written on its first
  line (`"zone"`, nothing when UTC), and every replay, resume, audit and
  migration reads `today` in it, whatever the program or the profile say
  later. Runs recorded before read UTC. A test's `clock` is read in the zone.

### Several workflows, several employees

- **Notes shared by several workflows:** `notes care { last_run: Text = ""
  ... }` at the top of a file, read by any workflow that begins a run as
  `care.last_run` and written with `note care.last_run = today`. A routine
  can be split into workflows on their own schedules that keep one past.
  Versions and conflicts, `note.written` lines, the rules for untrusted text,
  retention, `leash notes <program> care` and `/notes/care` are as for a
  workflow's own; a run reads the sets it uses as it begins, on its first
  line under `shared`. In a test, `given care.week = 3`, `expect care.week ==
  0`.
- **Urgent signals in a gathering workflow:** `on signal ... gather 2m at
  most 6 per hour urgent e when e.kind == "site.down"`. A signal the
  condition holds for is a batch of its own, begun at the first look, with no
  window and neither held back nor counted by `at most`; the batch and the
  run say `urgent`, and it is never in a routine batch.
- **A queue's owner:** `queue reviews: Review by id owned by reputation`.
  Only the workflows that agent works in take (`.ready`), close or begin on
  (`on ready`) its items; any workflow hands work over with `add` and
  `defer`. `leash carried`, `GET /carried` and `leash org` (text, JSON and
  Mermaid) show the owner, and each item says which workflow handled it last
  (`by`). `leash org` also lists the shared notes, who reads them, and each
  urgent path.
- **Where an item stands, without taking it:** `let s =
  reviews.status(r.id)` answers a `Carried`: `s.state` (`"none"`,
  `"ready"`, `"deferred"`, `"taken"`, `"done"`, `"blocked"`), `s.by`,
  `s.owner`, `s.reason`, `s.attempts`. Each look is a line `queue.looked`,
  read back when the run is played again.
- `examples/shared-work`: two employees, one owned queue, a routine in three
  workflows over one set of shared notes, and an urgent path.

### Work items, handoffs and the figures of the work

- **What a work item says:** `add`, `defer` and `close` take, on the same
  line, `priority urgent|high|normal|low`, `due "2026-12-20"` or `due in 2d`,
  `assign <agent>`, `stage "..."`, `next "..."`, `evidence <value>` and
  `comment "..."`; `mark q f ...` changes them without taking the item. A
  taken item reads `f.priority`, `f.due`, `f.assignee`, `f.stage`, `f.next`,
  `f.evidence`, `f.reopened`, `f.overdue`. `q.ready` takes the urgent first,
  then the earliest due, then the oldest. An item put again after it was
  closed counts `reopened`. `evidence Photo` after a queue gives the
  evidence a type. `leash carried` writes each item's priority, due date
  (`OVERDUE`), who has it, stage, next and evidence.
- **Handing over with terms:** `hand fixes f to pricing within 1d done within
  3d else notify owner "..."` closes the item where it was and puts it in
  the other queue; it is accepted when a workflow of the receiver takes it.
  Not taken (or not done) in time, it is escalated once: made `urgent`, with
  the role to tell named on it. `leash serve`, `leash tick` and the next take
  look at the terms. `refuse pricing p "why"` says no: the item is blocked
  there and open again where it came from, `reopened`. `q.status(key)` adds
  `responsible`, `handed_by`, `accepted`, `accept_by`, `done_by`,
  `escalated`, `refused`. New journal events `queue.marked`, `queue.handed`,
  `queue.refused`, `queue.counted`.
- **Helpers, and how much is taken at once:** `queue fixes: Fix by store
  owned by ops helped by care, sales at most 2 taken`. Helpers may add
  evidence and comments with `mark` and hand items in; the compiler refuses
  a helper's take, close or change of priority. No more than two items are
  held at once.
- **Work figures:** `let w = fixes.figures()` (a `CarriedFigures`: open,
  ready, taken, done, blocked, overdue, reopened, escalated, handed_in, and
  mean minutes to take, to close, to accept). `leash carried <program>
  --figures` and `GET /carried/figures` give them per queue and per owner,
  with how long approvals waited (by agent and role, sent to a backup,
  unanswered).
- **When an approver is away:** `approve tool_call shop.refund by finance,
  else admin after 4h, timeout 24h`: a question nobody answered in four
  hours may be answered by `admin` too (`ask.escalated`, once). `timeout 24h
  skip "why"` lets an agent's call go unmade and the agent go on
  (`approval.skipped`); `fail` (the default) is a no. An `ask` step takes
  `else admin after 4h` too.
- **Events say what they are:** `signal site_down: Alert priority urgent`; a
  workflow begun by signals reads `received` (`id`, `at`, `by`, `priority`
  of each). A signal delivered again under its id says `already received
  at ...: the same event`, and the server's answer gives the moment it first
  came.
- **In a test:** `given queue fixes has [{ store: "a", problem: "x",
  priority: "urgent" }]` fills a queue before the run (with `state`, `due`,
  `stage`, `handoff` ...); `later 2d` after the run lets the board look at
  its terms again; `expect` reads `history`, `accepted`, `escalated`,
  `refused`, `reopened`.

### Commands

- **A file's path names its one workflow outside the program too:** `leash run
  . workflows::refund_desk`, `leash plan --workflow` and `POST /runs` take the
  short path a `run` step already took, for `workflows::refund_desk::refund_desk`.

### Tools

- **A tool's own name, under a name of the program:** `use: ["notion-fetch"
  as notion_fetch, create_branch as gitlab_create_branch]`. The program, its
  policy, its tests and the journal say the name after `as`; the server is
  sent its own in `tools/call`, and it is looked for in `tools/list` and in
  `tools.lock`. A contract takes it too: `tool "notion-fetch" as
  notion_fetch(...)`. A name in quotes without `as` is refused.
- **A short contract for a set:** `reads: [...]` and `untrusted: [...]`
  beside `use:`. A tool named in `reads:` only reads, every other tool of the
  set acts; a tool named in `untrusted:` answers untrusted text. With
  `reads:` written, the compiler no longer asks for a contract for each tool
  of the set in a program that marks something untrusted.

### Retries do nothing twice

- **`once` holds across the attempts of a task.** A call of a `once` tool
  that an earlier attempt made with the same arguments, and that was
  answered, is not sent again by a retry, a person's `retry` or an attempt
  played again after a crash: the agent is told it was done and given the
  answer (`once.found` in the journal). Before, it was sent again under the
  same key, and only a service that honours `Idempotency-Key` did it once.
  A `call` step cut by a crash after its answer came reads it back.
- **`once by <input>`: once across runs.** `tool refund(order: Text, cents:
  Int) -> Text once by order ...`: the call is made once for each order,
  whichever run asks. What was done is kept on the board (run, key, answer,
  state, version), claimed as the call goes (`once.claimed`), given back to
  the next run that asks (`once.found`), and sent again under its first key
  when it failed. `leash once <program> [tool]`, `leash once <program> clear
  <tool> [value]`, `GET /once[/{tool}]` and `DELETE /once/{tool}[/{value}]`
  show and clear it; `given refund("A-17") = "..."` sets it in a test.
- **`once:` in a short contract:** `once: [refund_order by order,
  send_reply]` beside `reads:` and `untrusted:`, for the tools of a set
  without a contract.
- **`leash check` warns of a retry that could act twice:** each task that
  can be tried again (its `on fail`, its agent's, a workflow's, the engine's
  own retries, a crash) and is offered a tool that acts and is not `once`,
  with the retry it comes from and the line to write. `retries idempotent
  only` in the policy makes it an error, and a tool nothing describes too.

### Fixed

- **Waiting for an approval is not a new attempt:** a task whose call waits
  for a person's yes (`approve tool_call …`, a rule that asks) goes on as the
  same attempt once the answer is in (`task.attempt_resumed` in the
  journal), where it was taken for an attempt a dead process had cut and
  went on as the next. The attempt number, what a test's `then` answers and
  the `once` record agree: a test that wants a retry to find the approved
  call (`once.found`) scripts two attempts, not three. Journals already
  written read as they were. A test written for the old numbering (three
  `calls … then` for two attempts) now scripts one attempt too many.
- **A scripted line that never answered fails the test, as documented:** a
  `task t returns …` line with no `when` that never answered (the task never
  ran, or other lines answered every time it ran) now fails the test, like an
  `answer` nobody asked for and a `when` line that never held; so does a
  `tool x returns …` line the other lines for `x` always answered first. A
  `tool` line for a call that was never made stays allowed: it is how a test
  shows the call a gate, a no or a limit keeps from being made; and so does a
  `task` line for a task the run reached but stopped before its model was
  asked (a `parallel` sibling failing first races with it).
- **A queue or a rule declared in one file is used in another:** the parser
  now knows every file's queues and rules before it reads any, so `for r in
  public_reviews.ready`, `close`, `hand`, `mark` and `q.status(k)` work in a
  file that does not declare the queue.
- **A vouched list stays vouched in a lambda:** the items of `xs.vouch("…")`
  read in `.map(m => m.field)` are no longer marked untrusted because some
  other type marks a field of the same name.

## 2.1.0 (2026-12-15)

Leash in every editor: the analyzer, `leash lsp`, now runs in VS Code, Vim,
Neovim, Emacs, Helix and Zed, each tested in the real editor, and the
mistakes those tests found in the analyzer and the commands are fixed. See
[Setting up an editor](https://nooticr.github.io/leash/book/ch01-04-editors.html).

### Editors

- **VS Code and its relatives:** the extension *Leashlang*
  (`nooticr.leashlang`, on the Marketplace and Open VSX), with snippets,
  commands to check a program and run its tests, and a status bar item. It
  finds `leash` in `~/.leash/bin` or offers to install it.
- **Vim and Neovim:** the plugin `editors/vim` (colours, indentation as
  `leash fmt` lays it out, `:make`, `gq`, `:help leash`), and the analyzer in
  Neovim through `require("leash").setup()` or `vim.lsp.enable("leash")`; in
  Vim through ALE, vim-lsp or coc.nvim.
- **Emacs:** `leash-mode` (colours, indentation, Imenu, `compile`), and the
  analyzer through Eglot or lsp-mode.
- **Helix and Zed:** a tree-sitter grammar, `editors/tree-sitter-leash`, that
  reads every program of the repository and every listing of the book, and a
  Zed extension, `editors/zed`.
- **Quick fixes:** a remark that says `did you mean ...` comes with the fix.
- **Remarks where the mistake is written:** a mistake in an `ensure` is shown
  on that `ensure`, under the name at fault, not on the line that opens the
  task.

### Commands and the analyzer

- **`leash check` says every error, where it is written**: `path:line:column:
  message`, with the line under it and the place marked. On a program it
  refuses, every pass that can still be made is made (not only the first
  that objects), and the passes an error kept from being made are named.
  Every command that reads a program says a refusal so.
- **A single file is a program of its own**: `leash check file.leash` reads
  that file and what it imports, not the files beside it; given a file of a
  program, `leash check` checks the program it is part of. A folder with no
  `main.leash` is told that it is not a program.
- **`leash fmt -`** lays out its standard input on its standard output (for
  an editor's `formatprg`); `leash fmt` takes several paths.
- **The language server**: hover on a name an item binds (an input, a
  `let`, a task's result) says its type and what gives it; a rename is made
  in a program with errors where no file it writes in has one; the
  formatting edit ends at the last character of the file; a type the
  language declares itself is no longer said to be unused.
- **Vim, Neovim and Emacs**: the program's folder is the nearest with a
  `main.leash` or a `workspace.leash`; `:make` and `compile` read the
  column; Vim's `formatprg` is `leash fmt -`, and the buffer is formatted
  through standard input.

## 2.0.0 (2026-12-15)

Leash 2.0.0 makes the language stricter in places where it used to accept a
program that could not mean what it said. Most programs written for 1.0.0
still compile; the ones that do not get a message that says what to change.
See [Breaking changes](#breaking-changes) below.

### Breaking changes

- **Reserved words cannot name anything.** `true false none self Self if else
  match for in let fn return yield not and` are refused as names. Step words
  (`task run ask say` …) cannot name a value, but can still name a workflow or
  an agent.
- **A program's method cannot take the name of a built-in method** (`len`,
  `map`, `filter`, `to_*`, `is_*` …). In 1.0.0 the program's own method came
  first.
- **`.first`, `.last` and `Text.int` are optional** (`T?`, `Int?`): write
  `.first ?? x`, or `.at(1)` when the list cannot be empty.
- **An `Approval` cannot be a condition.** A rejection still fails the `ask`
  and goes to `on fail`; for a real choice, ask for one of a few words.
- **Refused at compile time:** `+` between a text and a non-text, lists that
  mix types, unknown fields on a record written without a type, `.sort` on
  anything but numbers and texts (use `.sort_by(x => …)`).
- **`labelled` needs the whole label followed by `:` or `=`.**
- **`.or` stands in for `""` and `[]` as well as none**, the same rule as
  `.exists`.
- **`leash audit` exit codes:** 0 when the run is done, 1 when the journal is
  broken (with or without `--verify`), unchained under `--verify`, or ended
  with steps left, and 2 when the run is still waiting.
- **`leash versions plan --check`** exits 1 when a `never` policy leaves runs
  on an earlier version.
- **`leash tenants show`** prints text; pass `--format json` for JSON.

### Organizations and deployment

- **Workspaces:** several programs, each an employee, in one organization,
  with contracts between them checked by the compiler, and `leash org`.
- **NATS JetStream** as the transport between members on several machines,
  with TLS, NKey and JWT credentials, and no clear-text secrets.
- **Tenants:** one program serving many client businesses, with every piece
  of data kept apart per tenant, a typed tenant record, quotas and a fair
  queue.
- **Waiting runs move to a new version by themselves** when the compiler
  proves it safe (`migrate: auto | ask | never`); `leash versions plan` shows
  what a deploy would do.
- **`leash deploy`:** Docker Compose and Kubernetes from a `deploy.toml`;
  `/health` and `/ready` on the server.

### Agents, judges and learning

- **Rules the owner can adjust:** `auto`, `notify`, `ask`, `never` per call,
  changed live with `leash rules`, `leash answer --always` or the server's
  `/rules`, within limits the program sets.
- **Policies for one agent,** limits over time windows and keys, separation
  of duties.
- **House rules on the agent,** model settings, limit tokens and moderation
  screens.
- **Skills:** folders of instructions an agent loads when it needs them.
- **Memory, knowledge and sessions:** read before the model, written after
  the checks; `leash memory` and `leash knowledge`.
- **Judges:** `ensure judge by <agent>`, quorums of judges, rubrics, best of
  N, cascading judges, sampled judging and judges that see pictures.
- **Learning from refusals:** lessons, `leash learn` (proposals checked in a
  folder of their own) and `leash judges`.
- **`leash steps`:** per task, whether a small model holds it.

### Safety and audit

- Journals chained so an edit shows; policies put to past runs; live scoring.
- Data in flight: egress rules and hardening against prompt injection.

### Modules

- One declaration per file can be reached by the file's path alone:
  `run tasks::classify(...)`.

### Commands

- `leash clean` removes downloaded models and built servers.
- A progress bar while a model downloads.
- `leash check` and `leash test` with no argument take the current folder.
- `leash knowledge` takes its arguments in either order.
- A run without `--as` takes the first role written in the program.

### Fixes

- Two runs begun in the same second each get their own journal.
- Two tenants could get the same run id when their runs began in the same
  millisecond, and one could then read the other's run.
- `leash learn` works with a relative path.
- `leash help` lists every command.
- `leash explain`, `leash status`, `leash history` and `leash eval` give more
  accurate and complete information.
- Re-emitting a signal with the same `--id` begins nothing.
- `leash answer` on a missing journal says so.
- Tests answer questions asked side by side in the order of the plan.
- `x.len` and `x.len()` are both accepted for every built-in that takes
  nothing; `-5.abs` is 5; `\t` is accepted; clearer error messages.
- The installer adds Leash to `PATH` by default.

### Documentation

- A new book in the style of the Rust book, a standard library reference and
  appendices, at https://nooticr.github.io/leash/. Every listing in it is
  checked against the compiler.

## 1.0.0 (2026-12-14)

The first release.

# Teams, signals and waiting

So far each program has had one job, done in one run: a ticket arrives, it is
answered, the run ends. Real work is rarely shaped like that. A company has
someone who watches the figures, someone who writes the public posts, and
someone who deals with incidents, and they react to each other: a spike in
sign-ups is worth a post; an incident puts all posts on hold. Some work also
lasts longer than a run should stay in memory: a customer has three days to
answer, a refund is paid when the bank gets round to it.

A popular answer to the first problem is to let agents talk: one agent sends
another a message in plain words, and the second decides what to make of it.
That is hard to check and harder to audit. Nobody can say in advance what one
agent may ask of another, a message can carry instructions it should not,
and when something goes wrong there is no typed record of who told whom to
do what. **In Leash, agents never chat.** Workflows of one program form a
*team*, and what passes between them is one of three things, each typed and
on record:

- a **signal**: a workflow says that something happened (`emit`), and every
  workflow that listens for it begins a run of its own. The one that speaks
  does not know who listens, and waits for nobody;
- a **figure**: a number, a text or a flag on a shared board, which every run
  reads and moves (`post`), and which a gate may read;
- the **goal**: a sentence, and the targets that say when it is met, which
  every agent of the team is told.

Waiting is handled the same way, without a process kept alive. A run that
must wait three days, or until a customer answers, is *parked* on its
journal: the process ends, and the run is played on when the moment comes or
the signal arrives. A watcher looks at an outside service on a clock with no
model, and turns what is new into signals. A follow-up looks at one thing
again and again until it is done.

This chapter has eight sections:

- [Signals](ch11-01-signals.md): declaring a signal, emitting it, beginning
  a workflow on it, sending one from outside, and what the compiler refuses.
- [Waiting](ch11-02-waiting.md): `wait 3d`, `wait for signal … timeout …`,
  waits the run works out, and how a listener copes with a flood of signals
  (`gather`, `at most`, `skip`).
- [Watchers and follow-ups](ch11-03-watchers.md): `schedule`, `watch` and
  `follow`, which start and continue work on the clock.
- [Shared figures and team rules](ch11-04-figures.md): the `team` block,
  `post`, a policy gate that reads the figures, and `leash team`.
- [Side by side, and whichever comes first](ch11-05-side-by-side.md):
  `parallel`, `race` and `first N`, for work that goes on at the same time.
- [A run that lives for years](ch11-06-long-lives.md): `begin again`, for a run that
  stands for an account or a subscription and has no end.
- [One run for each, and asking how it stands](ch11-07-one-for-each.md): `one per user`,
  and how a run looks at another, speaks to it, or stops it.
- [Work given to people](ch11-08-people.md): a question for one person, or for anyone but the
  starter; taking it in hand and passing it on; a queue that people work; and what waits for each of them.

A team is the workflows of one program. Several programs that work together,
each with its own agents and people, form an organisation, which [Workspaces
and the organisation](ch13-02-workspaces.md) covers.

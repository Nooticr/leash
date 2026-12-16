# Running

A workflow that calls models and waits for people does not run the way a
script does. A run can wait three days for the owner to approve a refund.
The machine it runs on can be restarted in the middle. The program can be
edited and deployed again while a hundred runs still wait on the old one.
One server may play runs for many client businesses at once, each of which
must never see another's data. And afterwards, someone will ask what exactly
the run did, and whether the record of it was changed.

This chapter is about the machinery that makes all of that safe, and about
the commands and routes you use to drive it. It rests on one idea: **the
journal is the run**. Every change of state is one line appended to a file.
Resuming, answering, auditing, watching and serving all read those lines,
and nothing else holds the state of a run.

- [Runs and journals](ch15-01-runs.md) plays a run from the command line:
  the journal, waiting and answering, resuming after a crash, stopping a run,
  the chain of hashes and signatures that show an edit, and `leash audit`.
- [Serving](ch15-02-serving.md) puts the program behind `leash serve` and
  drives the same runs over HTTP: starting runs, answering, signals, the
  live feed, tokens, and the `/health` and `/ready` probes.
- [Versions and migration](ch15-03-versions.md) is what happens to parked
  runs when you deploy a new version: each finishes on its own, unless the
  compiler proves it can move, and the policy lets it.
- [Tenants](ch15-04-tenants.md) serves many client businesses from one
  program: a profile for each, a folder for each, quotas and a fair queue.
- [Calling Leash from a Rust server](ch15-05-rust-client.md) drives a
  served program from a Rust backend that runs beside it, with the
  `leash-client` crate, and gives Leash the backend's own tools over MCP.

The examples are programs with no model in them, so that every output shown
here could be produced on any machine; a run with models writes the same
journal, with more lines in it.

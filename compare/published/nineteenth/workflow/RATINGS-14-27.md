# Ratings of reader r2: Open Workflow Specification, O14 to O27 (Leash 2.8.0)

`+` 10, `+/-` 4, `-` 0. Every test named here passes with `leash test --holes off`; "real" is `leash run` or `leash serve` against stand-ins of my own.

## O14 Call MCP: +/-
Asks: seven methods, protocolVersion, parameters, timeout, client, transport http (endpoint, headers, authentication) or stdio (command, arguments, environment).
File: `o14/main.leash`, test "all seven methods"; real over HTTP and over stdio (`logs/http.log`, `logs/stdio.log`): protocol version, client, headers, key and variables all seen by the server; `isError`, a wrong protocol version and a timeout each fail the call.
Decided: the endpoint and the headers cannot be worked out by the run (`url: "http://127.0.0.1:{port}/mcp"` and `headers { "X-Run": "{id}" }` refused; `as header` is for an `api` only); the arguments cannot be one worked-out value (`greet(...a)` refused); an address learnt from `resources/list` cannot be read as it is (`resource "{+uri}"` refused, only `docs://{+rest}`).

## O15 Call a function: +/-
Asks: a function by name, declared in the program or in a catalogue, with arguments.
Files: `o15/full.leash` (own), `o15/app` (package from git at `~1.1`, pure functions), `o15/app2` (function that calls a service); real for each.
Decided: a package brings no tools. A catalogue function that calls a service is refused until each using program declares that service again, even when the program uses only a pure function of the package.

## O16 Do: +
`16-17-do-fork.leash`, "in the order they are written"; real.

## O17 Fork: +
Same file: "both, side by side", "one branch fails", "the doctor is faster", "one way fails, and the other wins"; real, timed. A losing call that acts is waited for before the run goes on (documented).

## O18 Emit: +
`18-emit.leash`, `o18/main.leash`; real: CloudEvents over HTTP with every attribute, MQTT; sent again when the other side came back.

## O19 For: +
`19-for.leash`, 4 tests (item, index, while, value carried on); real.

## O20 Listen: +/-
Asks: all / any / one; any `until` a condition or a strategy; filters on the envelope and data; correlation, with `expect` or by the first value heard; read as data, envelope or raw.
`o20/main.leash`, 7 tests; real with `leash serve` and CloudEvents, structured and binary: one by source, subject and data with its whole envelope, raw XML body, all with correlation, an event sent twice counted once.
Decided: `until` two events have both come is refused (`t/until-all.leash`), marks are kept by hand (`until_both`); correlation by the first value heard in a `listen` is filtered by hand in the steps (`follow_first`), and the `where` that would say it passes the check and fails the run (`bugs/listen-where-reads-its-list.leash`).

## O21 Raise: +
Asks: type, status, instance, title, detail; written there or named and reused.
`21-raise.leash`, 3 tests: a `fn` returning a `Failure` with `code` (the URI), `status`, `step`, `title`, `reason`; the caller reads each part. Real: `o21`, `GET /runs/{id}` shows all of it. A `kind` of nine words must be given too. The route itself answers 500, not the status said.

## O22 Container: +
Asks: image, name, command, arguments, ports, volumes, environment, stdin, cleanup always/never/after, pull policy, not waited for.
`o22/main.leash`, `o22b/main.leash`; real with busybox: all of it, a time limit that stops the container, `pull: never` on a missing image, `start_process` serving a page on a port, `spawn` past the run's end. Folders outside the program go by `options: ["-v", …]`. `cleanup: after 5s` was removed 60 to 90 s later under `leash serve`, and under `leash run` only at the next container call.

## O23 Script: +
Asks: language, code here or at an address, arguments, environment, stdin.
`o23/main.leash`, `o23b/main.leash`; real: JavaScript and Python inline, from a file, from an address locked by `leash fetch`, fetched by the run with a key; Perl as a program of the machine; error and endless loop. Named arguments are given as a list or as JSON on stdin.

## O24 Shell: +
Asks: command, arguments, stdin, directory, environment.
`o24/main.leash`, `shell`; real, both in the system's shell and shut in the sandbox. The set's `root` must lie inside the program's folder; the command itself may `cd` out.

## O25 Run a workflow: +/-
Asks: namespace, name, version (latest by default), input checked, waited for or not.
`o25/app` (package at `v0.1.0` and at `>=0.1`, bad input refused, `spawn`), test "both versions"; real. `o25/served` + `o25/client`: a workflow with a service of its own, on another server, by `provider: remote`, by a route, and not waited for; real.
Decided: a workflow kept elsewhere that has a service or an agent of its own cannot be run by name and version (`t/p`, `t/q`: agent refused, tool must be declared again; members of a workspace may not start each other's workflows). It must be served apart and declared by address, and the caller cannot choose a version of it.

## O26 What a run gives back: +
Asks: stdout, stderr, code, all, none; waited for or not.
`o24/main.leash`, `gives_back`, `not_waited_for`; real: each, a bad end fails when read as Text, 3 MB came back whole.

## O27 Set: +
Asks: data written out or worked out, for the steps after it.
`27-set.leash`; real, also killed in its wait and taken up again from the journal with the same values.

## Bugs
- `bugs/listen-where-reads-its-list.leash`
- `bugs/when-reads-an-argument-not-given.leash`
- `bugs/backslash-dollar-is-refused-as-a-path.leash`

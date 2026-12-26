# Packages: code from another repository

Modules split one program into files. A workspace puts several programs of
one organisation side by side. Neither lets two repositories share code: the
classifier your support team tuned for a year, or the house types every
desk uses, would be copied from one repository to the next and drift apart.

A **package** is another program's folder, read with yours under a name,
the way a crate, an npm package or a Go module is. It is declared in
`main.leash`, with the git address and the tag, branch or commit to read:

```leash,fragment
package support from "https://github.com/acme/leash-support" at "v1.2.0"

workflow handle(ticket: Ticket) -> Text {
  agent: care
  run support::tasks::classify(ticket.body) -> kind
  ...
}
```

`leash fetch` is the one command that goes to the network for packages. It
clones each one, turns `v1.2.0` into a full commit, keeps the files in
`.leash/packages/` and writes `packages.lock`, which you commit:

```text
$ leash fetch
support          https://github.com/acme/leash-support at v1.2.0  391459407d7e  fetched
written to /home/ana/desk/packages.lock
```

From then on `leash check`, `test`, `run` and `serve` read the lock and the
fetched files, never the network, and refuse to run a package whose files
changed since. A package of your own that you are working on is read from
its folder, as it is: `package lib from "../shared/lib"`.

## A package that brings its tools

A package keeps its agents and its tools for itself: its tasks run under your
agents. A catalogue of services is of use only if its tools come with it. You
say which ones may, and what they may reach:

```leash,fragment
package calendar from "lib/calendar" {
  tools: [days]
  hosts: ["calendar.example"]
  env:   [CALENDAR_KEY]
}
```

You need not know these lists beforehand. Name the set, and `leash check` says
the rest:

```text
`package calendar`: `calendar::days` speaks to `calendar.example`, and reads `CALENDAR_KEY`, which the program does not say. A package reaches what the program names and no more, a later version of it too. Write `package calendar from ... { tools: [days]  hosts: ["calendar.example"]  env: [CALENDAR_KEY] }`
```

The same error stops a later version of the package that sends your key to
another host. Your policy holds for what it brings, and the package's own policy
does not come with it.

[`examples/packages`](https://github.com/nooticr/leash/tree/main/examples/packages/)
reads two packages, each from a folder:

```text
$ leash test examples/packages
ok    the packages' tasks and tools are scripted like the program's own  (16 events)
1 test(s), 0 failed
```

What follows is the specification.

<!-- spec:begin "Packages: code from another repository" level=2 -->

## Packages: code from another repository

A module is a folder of the program; a **package** is another program's
folder, kept in a repository of its own and read with this one under a
name. The program says which, in its `main.leash`:

```
package support from "https://github.com/acme/leash-support" at "v1.2.0"
package lib from "../shared/lib"                // a folder: for working on it

workflow handle(ticket: Ticket) -> Text {
  agent: care
  run support::tasks::classify(ticket.body) -> kind
  ...
}

test "a refund" {
  run handle(ticket: Ticket { body: "my money back" }) as owner
  task support::tasks::classify returns "refund"
  expect done
}
```

- **A package is a program's folder**: a `main.leash` and its modules, as
  above. One with no workflow is a library. Its files are modules under the
  package's name: its `tasks/classify.leash` is `support::tasks::classify`,
  its top is `support`. What it declares `public` (a task, a workflow, an
  `fn`, a type, an enum, a rule, a rubric, a signal) is reached by that path
  from anywhere in the program, a test's `task support::tasks::classify
  returns ...` included; the rest is refused with the name and the word to
  add, as a module's private name is. A skill a package declares
  (`skill refunds from "skills/refunds"`) is read from the package's own
  folder.
- **From git, `at` a tag, a branch, a full commit or a range.** Any address
  `git` clones (`https://`, `ssh://`, `git@`, `file://`, a path ending `.git`)
  is fetched; `at` is required, so that every machine reads the same code. A
  range is read as Cargo reads one: `^1.2` (from 1.2.0, below 2.0.0; `^0.3`
  below 0.4.0), `~1.2` (below 1.3.0), or bounds `>=1.2.0, <2` (`>`, `<`, `<=`,
  `=`), and takes the highest tag of the server that is a version in it
  (`v1.4.0` or `1.4.0`; a pre-release such as `1.5.0-rc1` is none). The lock
  holds the commit it took: the range moves only with `--update yes`. Two
  declarations of one package that take two commits are refused, as two tags
  are. A
  `from` that is a folder (`"../shared/lib"`, from the folder of the file
  that declares it) is read as it is, every time, and is not locked: it is
  for working on a package. Packages are declared in the program's
  `main.leash`; a `package` line elsewhere is refused.
- **`leash fetch [program]`** is the only command that goes to the network
  for packages. It asks the server, with the `git` command (its arguments
  given directly, no shell), which commit `at` names, fetches that one commit
  and not the history before it (a server that will not give a commit by its
  hash is cloned whole), puts its files in `.leash/packages/<name>-<commit>/`
  in the program's folder (the files only: no `.git`, no symbolic link), and
  writes `packages.lock` beside `main.leash`: for each package its address,
  its `at`, the commit and a sha256 of its files. A package whose lock line
  still says what the program declares stays at its commit; `--update yes`
  looks each tag, branch and range up again. The lock is committed with the
  program; `.leash/` is not (`leash fetch` writes it again from the lock).
  The files of each commit fetched are also kept for the whole machine
  (`LEASH_PACKAGES`, or `~/.cache/leash/packages/<commit>/`): another program
  that needs that commit copies them from there, held to its lock's sha256,
  and a program whose lock names it needs no network at all.
- **Every other command reads the lock and the cache, never the network.**
  `leash check`, `test`, `run`, `serve` and the rest refuse a package that is
  not fetched, one declared otherwise than the lock says (another address,
  another `at`), and one whose files are not the ones fetched (a file
  changed, added or removed since, by its sha256): each time with the file,
  the line, and `leash fetch` to run. A changed package is not run.
- **A package's agents, models, roles, policy, tools and the `around`s at its top stay with it.** They
  are for running and testing it alone, as a program; the program that reads
  it does not read them, nor its tests, evals, `zone`, `sandbox`, `team` or
  `tenant`. A package's task runs under the agent of the program's workflow
  that runs it and under the program's policy; a workflow or task of the
  package that uses one of the package's own agents, models or sets of
  tools (its `main`, most often), or that runs one that does, is the package's
  to run alone and is left out: the rest of the package is read all the same,
  and naming what is left out from the program is refused with why and what to
  write. Such a tool is there when the program declares it too (a `tools` or `api`
  set of its own, `use tools { ... }` for a tool of the engine), and is then the
  program's; or when the program lets the package bring it (below). A package
  does not hold state or
  knowledge yet (`memory`, `session`, `queue`, shared `notes`, `knowledge`
  are refused in one), takes nothing from a workspace (`use member`), and
  its workflows begin only when the program runs them (a `schedule`, an `on
  signal` or an `expose` in one is refused).
- **A package brings the tools and agents that the program lets it bring**, each by
  its path in the package, with everything they reach:

  ```
  package shared from "https://github.com/acme/leash-catalog" at "^1.2" {
    tools:    [store, crm::desk(search as crm_search)]   // its `tools`, `api`, `db` and `handlers`
    agents:   [care]                                     // and the models they name
    hosts:    ["petstore.example", "*.crm.example"]      // each host written in them
    env:      [STORE_KEY, CRM_TOKEN]                     // each variable of the machine they read
    programs: ["npx"]                                    // each program they start, each image of a container
    folders:  ["data"]                                   // each folder an `allow` or a container works in, each SQLite file
  }
  ```

  What they reach and the program does not say is refused, with the lists to
  write: a later version of the package that speaks to another host or reads
  another key does not pass unseen. `*.crm.example` stands for each host under it,
  as in `egress` ([§9](https://github.com/nooticr/leash/blob/main/SPEC.md#9-tests-checking-the-whole-loop-inside-the-language)). An address held in a variable is said by its variable, and an `api` whose address comes
  with each call, held to no host, by `"*"`. The key an agent takes from its
  provider when it names none (`ANTHROPIC_API_KEY`) needs no word. A program
  started by a `command` is held to no folder by the engine: `programs` says all there is to say of it.
  A workflow of the package that is read with the program and reads `env("NAME")` is held to `env` too.
- **What it brings is under the program's policy** and in its `tools.lock`, as `shared::store`
  (`approve tool_call shared::store.refund by owner`). The package's own `policy` does not come with it:
  `leash check` says so where it has one. The tools are for the package's own
  workflows, unless their set is `public`: then the program's steps and agents use them too.
  A tool's name is the whole program's: where two have the same, the package's
  is called otherwise by the program (`store(get as store_get)`), and wherever the package names it, that is what it means.
  What a package says after a package of its own counts for running it alone: the program says itself what
  that one may bring, and declares it.
- **A package reads its own names**, and those of the packages its own
  `main.leash` declares: a name of the program that reads it is refused
  ("not declared in the package"), so that a package means the same in
  every program. The program reaches the packages it declares, not theirs:
  `text::shout` from the program, where only `support` declares `text`, is
  refused with the package to declare.
- **Packages may need packages.** They are fetched and locked with the
  program's, in its one `packages.lock`. A ring (`a` needs `b`, which needs
  `a`) is refused, the ring said; so are two versions of one package (two
  addresses, two commits, two folders under one name), saying who wants
  which: a program reads one version of each package. A package fetched from
  git names its own packages by git address, never by a folder. A package
  is named by one word in small letters, unlike the program's own top
  folders and top names.
- **A run goes on with the code it began with.** A package's files are part
  of the program, and its name, address and commit are part of the plan's
  fingerprint ([§11](https://github.com/nooticr/leash/blob/main/SPEC.md#11-how-a-task-runs)): another commit is another plan, and a run begun on the
  old one finishes on the old one. The run's `run.started` line says each
  package and its commit. A kept version ([§11](https://github.com/nooticr/leash/blob/main/SPEC.md#11-how-a-task-runs), "A run finishes on its own
  version") holds a copy of each package and of `packages.lock`, and is read
  back from them, without the cache and without the network.

<!-- spec:end -->

# Modules and workspaces

Every program in this book so far has fitted in one file. Real programs grow:
a support desk has a dozen tasks, a few workflows, the types they share, and
the long prompts its agents are given. One file of a thousand lines is hard
to read and harder to review. And past a certain size, a program is not one
program any more: a shop has people who answer customers, people who bill,
people who ship, each with their own tools, rules and approvals, who should
not be able to reach into each other's work.

Leash answers each of these at its own scale.

**Inside one program, files and modules.** Every `.leash` file in a
program's folder is part of the program; nothing needs to be imported. A
file at the top shares the program's namespace. A file in a folder is a
*module*, named by its path, and what it declares is private to it unless it
says `public`. One task or one workflow per file reads naturally: the task
`classify` in `tasks/classify.leash` is `tasks::classify`. Long texts (an
agent's instructions, a goal with blanks to fill) live in their own files and
are brought in with `import`.

**Several programs, one workspace.** A folder with a `workspace.leash` is an
organisation whose members are programs. Each member stays a program of its
own, with its own agents, roles, policy, tests and runs, and can be run
alone. What a member makes `public` (a signal, and the types it carries) is
its contract with the others; what it takes from another, it names with
`use`. Nothing else passes between members: no member starts another's
workflow or reads its notes. They hear each other's
[signals](ch11-01-signals.md), and the compiler checks that the whole
organisation fits together: nobody hears a signal no one says, and no ring of
signals runs for ever.

**Several repositories, packages.** A program reads another program's folder,
kept in a repository of its own, under a name: `package support from
"https://github.com/acme/leash-support" at "v1.2.0"`, then
`support::tasks::classify`. `leash fetch` fetches it once, at a commit
written in `packages.lock`; every other command reads what was fetched and
nothing else.

This chapter has four sections:

- [Files and modules](ch13-01-files.md): splitting a program into files,
  `public` and `private`, the single-declaration shortcut, and `import` of
  text files, with and without inputs.
- [Workspaces and the organisation](ch13-02-workspaces.md): `workspace.leash`,
  members, the contracts between them, `leash org`, `leash new --workspace`,
  and serving an organisation.
- [Packages](ch13-03-packages.md): `package`, `leash fetch`, `packages.lock`,
  and what a package brings and keeps for itself.
- [Documents kept at an address](ch13-04-documents.md): a schema, a service's
  document, a prompt or a script that is kept on a server, fetched once and
  held to what it was.

The examples are
[`examples/modules`](https://github.com/nooticr/leash/tree/main/examples/modules/),
[`examples/org`](https://github.com/nooticr/leash/tree/main/examples/org/)
and [`examples/packages`](https://github.com/nooticr/leash/tree/main/examples/packages/).

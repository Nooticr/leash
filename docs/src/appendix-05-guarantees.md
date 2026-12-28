# What the engine protects

The engine runs where keys are, and its journals hold customers' words
(SPEC [§3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code), *What the engine fetches, sends and keeps*).

- **What it downloads is what was named.** Build tools, model-server sources
  and models are fetched at a pinned version and checked against a SHA-256 or
  a commit hash; a model comes from the commit the hub listed it at and is
  kept only if it is the file the hub holds. `leash models lock` writes a
  `models.lock` beside the program, so that a repository that changes under
  it changes nothing that runs.
- **A key goes where the program addressed it.** To `https://` or to this
  machine; never in the clear to another machine, never after a redirect, and
  never into a journal or an error: its value is replaced by `[secret:NAME]`.
- **Journals are private, and as short-lived as the policy says.** Created
  `0600`; `policy { keep journals 90d  redact emails, cards after 7d }` and
  `leash prune` delete finished runs and take personal data out of them.
- **A person who signed in reaches what is theirs.** At a door that is `signed_in`, who is calling comes from a token
  that their sign-in signed, not from what they say; the inputs that `claims` names cannot be given, by the caller or by an agent; and a run
  is there for the person who began it and for no other caller ([Callers who signed in](ch15-02-serving.md#callers-who-signed-in-signed_in)).
- **No stranger names a file of yours.** A caller of an exposed workflow sends the
  file itself; a path is refused, whether or not it is there. What an agent hands in is a
  file of the program or one it was given. A server shows a model no file from elsewhere,
  whatever text names it, and gives a caller only what the engine made and what is in the
  folders the endpoint names ([Files, sent and given](ch15-02-serving.md#files-sent-and-given)).
- **The server is not a page's to use.** Without a `LEASH_TOKEN` it answers
  the programs of this machine and no browser page, and it will not listen
  beyond this machine without one (`--open yes` says it is meant).

`deny.toml` holds the crates the engine may be built from (`cargo deny
check`, run in CI).

## The specification: what the engine fetches, sends and keeps

<!-- spec:begin "What the engine fetches, sends and keeps" level=3 -->

### What the engine fetches, sends and keeps

The engine runs on machines that hold keys, and its journals hold customers'
words. What it does with the network and the disk is written down, and held.

**What it fetches is what was named.**

- *Tools of the build* (CMake, Ninja, Zig) are archives of a version and a
  SHA-256 written in the engine; one whose checksum differs is deleted
  unopened.
- *Sources of a server* (llama.cpp, whisper.cpp, stable-diffusion.cpp) are
  fetched at a commit written in the engine. By git, the commit is its own
  hash: what is built is checked to be that commit, and a nested repository
  too. Without git, the host's archive must say it is of that commit (the
  pax header `git archive` writes), and where the engine holds a digest of
  the sources (`tree`: the checksum of each file with its path, summed) the
  unpacked files must have it. `LEASH_BUILD=latest` is the one way out: it
  builds the sources of the day.
- *Models of the hub* are fetched at the commit the hub's listing was read
  at (not at `main` by the time the file is asked for), and kept only if
  their size and SHA-256 are the ones the hub keeps for the file (it stores
  every large file by that checksum). A file that is not that is deleted, not
  kept, not run. The hub is spoken to over `https://` only
  (`LEASH_PLAIN_HTTP=allow` for a mirror on a private network). A file the
  hub keeps no checksum for is refused from the hub itself and taken, with a
  line saying so, from a mirror that was named (`LEASH_HUB_VERIFY=off` takes
  it from the hub too).
- ***models.lock*** pins models in the program, as `Cargo.lock` does crates:

  ```
  leash models lock  <program>     # writes models.lock beside the program
  leash models check <program>     # has a locked model changed on the hub?
  ```

  For each model of the hub the program names, the lock holds the file the
  pattern meant, the commit the listing was read at, the SHA-256 and the
  size. Writing it reads the listing and downloads nothing; it is a
  person's yes. A program with a lock fetches each model at the locked commit
  without asking for a listing, and refuses a file that is not the locked
  one: a repository that changes under the program (another file under the
  same name, a rewritten history) changes nothing that runs. A file in the
  cache is used only if it is the locked one (it is read through once, then
  remembered). A model that the lock does not name was let in after it was
  written, and the run does not begin. Commit the lock with the program.

**What it does not read.** The rules on data (`mask`, `deny … to`) are held to words: what is in the bytes of a picture, a PDF or
any other file that is sent is not looked at. Decide by the tool or the agent which files go where.

**What it sends.** A request that carries a key goes to `https://` or to this
machine; to plain `http://` on another machine it does not go (the error
says so, without the key; `LEASH_PLAIN_HTTP=allow` says a private network is
meant). A redirect is never followed by the engine's own requests: a 3xx
answer is the tool's failure, with where it pointed, since a key sent to the
address the program wrote is not meant for the one a service names; a tool `-> HttpReply`, or one that says `fails 302 as ok`, has it for its answer, and it is not followed there either. The one
exception is the web's `fetch_page` and `download_file`, which carry no key:
they follow five redirects at most, each held to the policy (*The web*, [§3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code)), and so does a `get` whose whole address comes with
the call, which carries none either. The host
of an address is read as a server reads it (`http://127.0.0.1@evil.example/`
is `evil.example`). What a service says is read through the keys of the
machine: a value that a program names as a key (`key: NAME`, or a model's),
or that a variable of the machine called `*_API_KEY`, `*_TOKEN`, `*_SECRET`
or `*_PASSWORD` holds, is replaced by `[secret:NAME]` in an error before an
agent or a person reads it, and an address in an error is shown without its
name and password or its query. In a tool's answer, what opened its own
service is replaced the same way before the program has it, so that a service
that says a request back shows a model no key: its `key:`, its password and
the tokens of its sign-in, a header that holds a key, a secret given to the
run, and a variable named `*KEY`, `*TOKEN`, `*SECRET` or `*PASSWORD` that a
program of the machine or an MCP server is given. Other words of an answer
stay as they are, one that happens to be the key of another service too.

**What it starts.** The model servers the engine builds are told to listen on
`127.0.0.1`, on a port the system picks for each run, whatever their defaults
or `LLAMA_ARG_HOST` say. A server it starts does not get the keys of the
machine in its environment (`LEASH_SERVE_ENV=inherit` hands them over, for a
`serve` that is a proxy to a hosted model). The code a model writes
(`run_python`, `run_shell`, `run_js`), the tools of the machine (`root`)
and the processes they start have only the environment they are given.

**What it keeps.** Journals, their feeds, the journals of evals and the log of a
model server are created for their owner alone (`0600` in a folder `0700`)
where the system has such things; a file that exists keeps its mode. No key
is ever written to a journal: the values of the keys of the machine, as
above, are replaced by `[secret:NAME]` in every event before it is written, however they are written there (as an address writes them, `%2B` for a `+`,
as JSON or HTML does), and
in what a person writes beside it (a word to an agent, the reason of a stop).
Where each stood is written with the event (`keys`), so a run that goes on from
its journal has the value it had, with the key this machine has now: the words
`[secret:NAME]` in what somebody sent stay words. If nothing holds that key any
more, the run stops where it is, names the variable, and goes on once it is set. A
`.env` that other accounts can read is said so, at the start of a run.

Personal data is what a program says it is, in the policy:

```
policy {
  keep   journals 90d                   // a finished run's journal is deleted this long after its last line
  redact emails, cards after 7d         // and loses these kinds of data once it is this old
}
```

`redact` takes `emails`, `phones` (nine to fifteen digits that begin with `+`
or `0`), `cards` (thirteen to nineteen digits that add up as a card's do),
`ibans` (checked by their digits) and `ssns` (`078-05-1120`). The data goes
from each event's `data` (inputs, prompts, answers, tool arguments and
results) and becomes a mark (`[email]`); the events, their order and their
addresses stay, so that the run still reads as the run it was. `after` is
required: a run's result is read from its journal, and whoever began the run
needs the time to read it. `leash serve` looks when it starts and then once an
hour, and `leash prune` when it is run. Only a run that has ended is touched; one that
waits for a person is read again when they answer. A run scrubbed can still
be read, audited and forked from, with what is left. What is beside the journal
goes the same way: the words said to its agents (`.told`) and the logs of a run
played in the background lose these data too, and the pieces of the models'
answers (`.stream`) are deleted, because a value is cut across them. A journal
deleted takes all of these with it.

The engine does not encrypt what it keeps. The runs folder holds what your
customers wrote, in plain text: put it on an encrypted disk or volume, which
covers every file in it, whoever writes it.

`leash prune <program> [--runs DIR] [--dry-run yes]` carries it out on the
journals in `runs/` and in `.leash/`; `leash serve` does it when it starts and
every hour. Nothing else deletes a journal.

<!-- spec:end -->

<!-- spec:begin "Where the engine may go" level=3 -->

### Where the engine may go: `egress`

What the engine fetches, sends and keeps (above) is about its own network
use. A program says where *its* requests may go, as it says what its tools
may do:

```
policy {
  egress allow [api.crm.example, "*.shop.example"]   // the hosts, and no others
  egress deny private                                // loopback, link-local, RFC 1918
}
policy for support { egress allow [api.crm.example] }  // narrower, for one agent
```

- *What is covered.* The `url` of every set of tools (an `api` or an MCP
  server) and of handlers, the `url` of an agent (a `local` model that the
  engine starts is on this machine and is not), and every argument a tool's
  contract types `Url`: `tool fetch(url: Url) -> Text`, and so the `url` of
  the engine's `fetch_page` and `download_file` (held harder: *The web*, [§3](https://github.com/nooticr/leash/blob/main/SPEC.md#3-tools-and-the-applications-code)),
  and the service of `web_search` (a search that the model's own provider makes,
  `protocol: anthropic`, is held by the block's `allow` and `deny`). A model's default
  provider address (`api.anthropic.com`) is not an address the program wrote,
  and is not held to the list; an agent that names a `url` is. A host is a
  name (`api.crm.example`, or `"*.shop.example"` for every name below it, not
  the name itself). `"http://a.example"` is that host over plain http too, and
  `"http://*"` any host over it, for a program that reads the pages people name.
- *A part of a service.* `"https://api.crm.example/orders/"` lets what is below
  that address and nothing else of the host: the scheme, the host (which may
  begin with `*.`), the port (443 or 80 where none is written) and the
  beginning of the path are held to. `/orders/` is what comes after that slash;
  `/orders` is that address and what is below it, never `/orders-of-others`;
  `"https://api.crm.example"` is the whole of it, over https alone. The path of
  a request is read as a server reads it, so `/orders/../customers`,
  `/orders/%2e%2e/customers` and `/orders/..%2Fcustomers` are not below
  `/orders/`, and each redirect that is followed is held to the entry again.
  A tool of an `api` is held to it with its path filled in; an MCP server, an
  agent and handlers with their `url`, below which they are asked. Code in the
  sandbox and programs in a container are let to a host, by its name: such an
  entry lets them nothing, unless it is a whole service. An entry with a
  query, or with a name and password, is refused.
- *A list and a rule.* A host must be on every `egress allow` that holds for
  the call: the program's and, for an agent, its own (and its base's). An
  agent's list narrows the program's and cannot widen it. `egress deny
  private` refuses an address that is a machine's own or its network's:
  loopback, unspecified, link-local (`169.254.169.254`, where clouds keep their
  keys), RFC 1918, shared (`100.64.0.0/10`), unique local and multicast; an
  IPv4 address written as an IPv6 one, or as a single number (`2130706433`),
  is read as what it is. `localhost` and its subdomains are this machine.
- *The resolved address.* A rule that names a host cannot tell where the name
  goes, so `deny private` is also checked on the address the name resolves
  to, by the host that reaches the network, and a name that resolves to any
  private address is refused whole. The addresses that were checked are the
  ones the call connects to: the connection is made to them and the name is
  not looked up again, so a name that answers differently a moment later
  gains nothing. Behind an HTTP proxy it is the proxy that resolves the name;
  there the address is checked and not pinned. A test (`leash test`) looks no
  name up: it holds the names, the literal addresses and the lists.
- *At compile time.* The addresses the program writes are held to its own
  policy: a tool set, a handler or an agent whose literal `url` is not
  allowed, a task offered a tool that an agent that may perform it is not
  allowed to reach, and an `egress allow` that names an agent that does not
  exist, are refused. An address kept in a variable (`url: CRM_URL`) is read
  when the program runs. `leash doctor` lists each host the program speaks to
  and what the policy says of it.
- *At run time.* The address of a tool, and each `Url` argument of a call, are
  held to the policy before anything else is asked of anyone (a person is not
  asked to approve a call that cannot go). A refusal is `tool.denied` with the
  reason `egress` (and `why`), and fails the task as a shut gate does; the same
  for the address of an agent's model (before the turn), of a handler (the
  hook's `handler.failed`), and of a call the engine itself makes with `call`
  or `check`. A run played again reads those lines and looks nothing up.
- *What it does not do.* It holds the engine's own requests: not what a tool
  does on the other side, nor a `cli` program of the machine or a process it
  starts. The code a model writes (`run_python`, `run_shell`, `run_js`) has no
  network, or speaks to the hosts of `sandbox { network }` alone, which are
  held to the policy like the engine's own.

<!-- spec:end -->


# Installation

Leash is one program, `leash`. It is the compiler, the engine that plays
runs, the test runner, the HTTP server and the auditor, all in one binary
with nothing else to install beside it. This section installs it, checks
that it works, and explains the two things a *real* run may need later: a
key for a hosted model, and the first download of a model that runs on your
own machine.

Nothing in the first chapters needs either of those. `leash check`,
`leash test` and every program that asks no model work with no key and no
network.

## Installing with the installer

The current release of Leash, **v2.0.0**, ships a binary for **Linux on
x86_64**. On such a machine, run this in a terminal:

```bash
curl --proto '=https' --tlsv1.2 -sSf https://nooticr.github.io/leash/install.sh | sh
```

The command downloads the installer over HTTPS only (`--proto '=https'`),
with TLS 1.2 or later (`--tlsv1.2`), failing on any HTTP error (`-f`) and
quietly (`-sS`), and hands it to `sh`. The installer then does five things:

1. It works out which platform you are on (Linux or macOS, x86_64 or
   aarch64), and the name of the archive for it, such as
   `leash-x86_64-unknown-linux-musl.tar.gz`.
2. It downloads that archive from the latest release on GitHub, and the
   release's `SHA256SUMS` file beside it.
3. It checks the archive's SHA-256 hash against the line for it in
   `SHA256SUMS`. If they differ it stops and installs nothing.
4. It puts `leash` in `~/.leash/bin`, and writes `~/.leash/env`, a small
   script that puts that folder on your `PATH`.
5. It adds a line that reads `~/.leash/env` to your shell profile
   (`~/.profile`, and `~/.bashrc` and `~/.zshenv` if you have them), so that
   `leash` works in every new terminal.

In the terminal you installed from, the profile has not been read again
yet. Either open a new terminal or read the file yourself:

```bash
. ~/.leash/env
```

The Linux binary is built with musl and linked statically, so it runs on any
distribution with no library to install. The installer needs `curl` or
`wget`, `tar`, and one of `sha256sum`, `shasum` or `openssl` to check the
hash. It refuses to run as root unless you pass `--allow-root`, because a
program installed in root's home is rarely what you meant.

### Options of the installer

Through a pipe, options for the script follow `sh -s --`:

```bash
curl --proto '=https' --tlsv1.2 -sSf https://nooticr.github.io/leash/install.sh | sh -s -- --no-modify-path
```

| Option or variable | What it does |
|---|---|
| (none) | installs, and adds Leash to your `PATH` in your shell profile |
| `--no-modify-path` | leaves your profile alone, and only prints the line to add |
| `--uninstall` | removes `leash`, and the `PATH` lines the installer added |
| `--allow-root` | lets the script run as root |
| `--help` | prints what the script does and its options |
| `LEASH_HOME` | where Leash goes, instead of `~/.leash` |
| `LEASH_VERSION` | a version to install, such as `1.0.0`, instead of the latest |
| `LEASH_DOWNLOAD_URL` | a base address that holds the archives and `SHA256SUMS`, instead of the GitHub release (a mirror inside a company network, for instance) |
| `LEASH_TARGET` | the platform to fetch, instead of the one detected |

The variables go before `sh`: `curl ... | LEASH_VERSION=1.0.0 sh`.

### Other platforms

The installer already knows the names of the macOS archives
(`x86_64-apple-darwin`, `aarch64-apple-darwin`) and of Linux on ARM
(`aarch64-unknown-linux-musl`), but v2.0.0 does not ship them yet. On those
machines the installer stops with a message that names the archive it could
not find; build from source instead, as described below.

### Windows

On Windows, the installer is a PowerShell script, `install.ps1`. In
PowerShell 5.1 or later:

```powershell
irm https://nooticr.github.io/leash/install.ps1 | iex
```

`irm` (`Invoke-RestMethod`) downloads the script and `iex`
(`Invoke-Expression`) runs it. It takes the same steps as the Linux
installer: it downloads the archive (a `.zip` on Windows) and
`SHA256SUMS`, checks the hash, puts `leash.exe` in
`%USERPROFILE%\.leash\bin`, and adds that folder to your user `PATH`.

A script piped to `iex` has no arguments, so its options are environment
variables, set before the command:

```powershell
$env:LEASH_NO_MODIFY_PATH = "yes"   # leave the user PATH alone
irm https://nooticr.github.io/leash/install.ps1 | iex
```

`$env:LEASH_UNINSTALL = "yes"` removes Leash, and `$env:LEASH_ALLOW_ROOT =
"yes"` lets the script run in an elevated (administrator) shell, which it
otherwise refuses. `LEASH_HOME`, `LEASH_VERSION` and `LEASH_DOWNLOAD_URL`
work as on Linux. Saved as a file, the script takes the same options as
switches: `.\install.ps1 -NoModifyPath`.

The Windows archive (`x86_64-pc-windows-msvc`) is not part of v2.0.0 either;
until it is, build from source.

### Without the installer

Every archive, and the `SHA256SUMS` file, are on the
[releases page](https://github.com/nooticr/leash/releases). An archive
`leash-<target>.tar.gz` holds a folder with the binary, both licences and the
README. You can download one, check its hash yourself with `sha256sum`, and
put `leash` anywhere on your `PATH`.

## Building from source

Leash is written in Rust, and builds with Cargo, Rust's build tool. If you
do not have Rust, install it with [rustup](https://rustup.rs). Then:

```bash
git clone https://github.com/nooticr/leash.git
cd leash
cargo install --path .
```

`cargo install --path .` builds Leash in release mode and copies the binary
to `~/.cargo/bin`, which rustup has already put on your `PATH`. If you would
rather keep the binary in the repository, build it there:

```bash
cargo build --release
```

The binary is then `target/release/leash`. The build compiles nearly two hundred
crates the first time and takes several minutes; on a machine with little
memory, `cargo build --release -j 2` builds with two jobs at a time instead
of one per processor.

## Checking the installation

Whichever way you installed it, ask Leash for its version:

```bash
leash --version
```

```text
leash 2.0.0 (1f629f60e 2026-12-15)
```

The line holds the version, and in brackets the commit the binary was
built from. A binary from a release also prints the day it was built; one
built with a plain `cargo build`, like the one above, has no day to print. If
you see the version, Leash is installed. If the shell says `command not
found`, the folder that holds `leash` is not on your `PATH` yet: open a new
terminal, or read `~/.leash/env` as above.

`leash` with no arguments lists every command, with a line on what each one
does:

```bash
leash
```

The same list, with every flag explained, is
[Appendix D](appendix-04-cli.md).

### An editor

**Visual Studio Code.** Install the extension *Leashlang* (publisher
`nooticr`): search for "Leashlang" in the Extensions view, or run

```bash
code --install-extension nooticr.leashlang
```

VSCodium, Cursor and the other editors built on VS Code find the same
extension on Open VSX. It colours `.leash` files and starts the analyzer,
`leash lsp`, which puts what the compiler says under the characters it is
about as you type, with a quick fix when the message proposes one, hover, go
to definition, find references, rename, the outline, formatting and
completion. It finds `leash` on the `PATH` or in `~/.leash/bin`, where the
installer puts it, and offers to install it when it is not there.

**Other editors.** Any editor that speaks the Language Server Protocol can
start `leash lsp`, and any editor that reads TextMate grammars can load
`editors/vscode/syntaxes/leash.tmLanguage.json`. The extension's
[README](https://github.com/Nooticr/leash/tree/main/editors/vscode) has the
lines for Neovim and Helix.

## What a real run needs

A program that asks no model needs nothing more: no key, no network, no
model. Neither do `leash check`, `leash plan`, `leash test` and
`leash explain`, whatever the program asks, because the compiler calls no
model and a test scripts the models' answers. You can read the whole of
[Chapter 2](ch02-00-support-desk.md) and most of the book on a machine with
no network at all.

A *run* of a program that asks a model needs that model. There are two kinds,
and each agent of a program says which kind it uses with its `provider`
([Chapter 5](ch05-00-agents.md)).

### A hosted model needs a key

A hosted model (`provider: anthropic`, `provider: openai`) is reached over
the network and needs an API key from that provider. A Leash program never
holds the key itself. An agent names the *variable* that holds it:

```leash,fragment
agent writer {
  provider: anthropic
  model:    "claude-haiku-5-5"
  key:      ANTHROPIC_API_KEY
}
```

The compiler refuses a key written into the file
(`key: "sk-..."`), because a program is meant to be committed and shared
and a key is not. The value comes, in this order, from a file named with
`--env-file`, from the environment of the shell, or from a file named
`.env` in the program's directory, one `NAME=value` a line:

```text
ANTHROPIC_API_KEY=...
```

Keep `.env` out of version control. `leash new --agent anthropic` writes a
`.gitignore` that already leaves it out.

To know what a program needs before you run it, ask `leash doctor`. For the
program that `leash new note --agent anthropic` writes (you will meet it in
[Hello, agent!](ch01-03-hello-agent.md)), on a machine with no key set:

```bash
leash doctor note
```

```text
agent writer             ANTHROPIC_API_KEY          MISSING
agent writer             anthropic claude-haiku-5-5
```

`leash doctor` lists every key and address the program reads, and whether
this machine holds each one; it exits with status 1 when one is missing.
`leash run` makes the same check before anything begins, and refuses to
start a run that would fail at its first model call:

```text
this machine is missing 1 variable(s):
  agent writer needs the variable ANTHROPIC_API_KEY
Set them in the environment, in a `.env` file beside the program, or in a file given with --env-file. For instance:
  echo 'ANTHROPIC_API_KEY=...' >> /home/ana/note/.env
(`leash doctor` lists what a program needs and where each comes from; keep `.env` out of version control.)
```

(The path in the last lines is the program's own directory, written out in
full; here it is shortened to a home folder.)

### A local model is fetched the first time

A local model (`provider: local`) runs on your own machine, with no account
and no key. The agent names a model from the engine's catalogue:

```leash,fragment
agent writer {
  provider: local
  model:    hub::text::qwen_0_5b
}
```

`leash models` prints the catalogue: each model's name, its size on disk,
and what it is good for. The smallest that follows an instruction,
`qwen_0_5b`, is 491 MB; the larger ones run to several gigabytes.

Nothing has to be installed for a local model, but the first run of one does
two slow things, once:

1. **It downloads the model** from the Hugging Face hub into a cache,
   `~/.cache/leash/models` (or the folder `LEASH_MODELS` names). A file
   already in the cache is used as it is, and a download is kept only if
   its size is the one the hub announced.
2. **It builds the model's server.** The engine has no model runtime of its
   own: it starts llama.cpp's `llama-server` and talks to it. If the
   machine already has a `llama-server`, the engine uses it. If not, the
   engine fetches the sources at a fixed version and builds them with CMake,
   into `~/.cache/leash/servers`. A machine with no CMake or no C++ compiler
   is not asked to install them: the engine fetches its own (CMake, Ninja
   and Zig's compiler, about 500 MB, checked against checksums it carries)
   and keeps them with what it builds. The server is built for the graphics
   card where the machine can build for one (Metal, CUDA, Vulkan), and for
   the processor otherwise. On four processors this takes about four
   minutes.

Both are kept, so every later run starts at once. The run's screen shows a
progress bar while the model downloads and says how long the build has
been going. To do the waiting before the first run, rather than during it:

```bash
leash prepare note
```

`leash prepare` fetches every model the program names and builds every
server it needs, then stops. After it, the machine can go offline and the
program still runs. For the same program with a local agent, `leash doctor`
says whether the server is there yet:

```text
this program names no key and no variable
agent writer             local Qwen/Qwen2.5-0.5B-Instruct-GGUF (q4_k_m), answers in words; served by `llama-server`: not on this machine: the engine builds it at the first run (minutes, once)
```

Models take room. `leash clean` removes every downloaded model (with
`--keep <program>`, all but those that program names; with `--dry-run yes`,
it only says what it would free).

## Summary

You have `leash` on your `PATH`, from the installer, a release archive or a
build from source. You know that the compiler, the tests and any program
that asks no model need nothing more; that a hosted model needs a key, named
in the program and held in `.env`; and that a local model is downloaded and
its server built once, at the first run or with `leash prepare`. Next, write
[your first program](ch01-02-hello-world.md).

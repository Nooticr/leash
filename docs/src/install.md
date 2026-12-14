# Install

## Linux and macOS

```bash
curl --proto '=https' --tlsv1.2 -sSf https://nooticr.github.io/leash/install.sh | sh
```

The script finds your system (Linux or macOS, x86_64 or aarch64), downloads the
matching archive from the [latest release](https://github.com/nooticr/leash/releases/latest), checks its
SHA-256 against the release's `SHA256SUMS`, and puts `leash` in `~/.leash/bin`.
It also puts that folder on your `PATH`, through your shell profile, so `leash`
works in every new terminal; in the terminal you installed from, run
`. ~/.leash/env` or open a new one. To leave your profile alone:

```bash
curl --proto '=https' --tlsv1.2 -sSf https://nooticr.github.io/leash/install.sh | sh -s -- --no-modify-path
```

| Option or variable | Meaning |
|---|---|
| (default) | add Leash to your `PATH` in `~/.profile` (and in `~/.bashrc` and `~/.zshenv` if you have them) |
| `--no-modify-path` | leave the profile alone; only print the line to add |
| `--uninstall` | remove `leash`, and the PATH lines the installer added |
| `--allow-root` | the script refuses to run as root unless told so |
| `--help` | what it does |
| `LEASH_HOME` | where Leash goes (default `~/.leash`) |
| `LEASH_VERSION` | a version instead of the latest, for example `1.0.0` |
| `LEASH_DOWNLOAD_URL` | a base URL holding the archives and `SHA256SUMS`, in place of the GitHub release |

The first release holds the Linux x86_64 binary only; macOS, Windows and Linux ARM
follow. On those, build from the repository for now.

The Linux binaries are static (musl) and run on any distribution. The script
needs `curl` or `wget`, `tar`, and one of `sha256sum`, `shasum` or `openssl`.
It stops, and installs nothing, if the checksum does not match.

## Windows

In PowerShell:

```powershell
irm https://nooticr.github.io/leash/install.ps1 | iex
```

The same steps, into `%USERPROFILE%\.leash\bin`, which it adds to your user
`PATH`. A piped script has no arguments, so its options are variables: set
`$env:LEASH_NO_MODIFY_PATH = "yes"` first to leave your `PATH` alone, `$env:LEASH_UNINSTALL = "yes"` to
remove Leash, `$env:LEASH_ALLOW_ROOT = "yes"` to allow an elevated shell.
`LEASH_HOME`, `LEASH_VERSION` and `LEASH_DOWNLOAD_URL` work as above.

## Check it

```
$ leash --version
leash 1.0.0 (abc123def 2026-12-14)
```

The version, then the commit and the day the binary was built from (the line
above is an example).

## Without the script

Every archive and the checksums are on the [releases page](https://github.com/nooticr/leash/releases).
`leash-<target>.tar.gz` (`.zip` on Windows) holds the binary, both licences and
the README, and `SHA256SUMS` lists their hashes. The targets are
`x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl`,
`x86_64-apple-darwin`, `aarch64-apple-darwin` and `x86_64-pc-windows-msvc`.

## From source

Leash is written in Rust and builds with `cargo`.

```bash
git clone https://github.com/nooticr/leash.git && cd leash
cargo install --path .          # puts `leash` on your PATH
```

## What a model needs

A workflow that asks nothing of an agent needs no agent, no key and no
network. A hosted model needs its key in a `.env` file beside the program
(`leash doctor <program>` says which). A model on this machine needs nothing
installed first: the engine fetches the model, and builds the model's server
([llama.cpp](https://github.com/ggml-org/llama.cpp)'s `llama-server`) if the
machine has none. Both happen once, at the first run, and are kept.

A `llama-server` already on the machine is used as it is. A machine with no
CMake or no C++ compiler is not asked to install one: the engine fetches
its own, checked against the checksums it knows, and keeps them with what
it builds. Where the machine can build for its graphics card (Metal, CUDA,
Vulkan), the server is built for it, and for the processor otherwise: the
engine tells the build what that processor has, so a server built in a
container or a virtual machine runs there.

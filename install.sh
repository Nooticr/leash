#!/bin/sh
# The Leash installer for Linux and macOS.
#
#   curl --proto '=https' --tlsv1.2 -sSf https://nooticr.github.io/leash/install.sh | sh
#   curl --proto '=https' --tlsv1.2 -sSf https://nooticr.github.io/leash/install.sh | sh -s -- --help
#
# It downloads the archive of your system from the latest GitHub release,
# checks it against the release's SHA256SUMS, and puts `leash` in
# ${LEASH_HOME:-$HOME/.leash}/bin. It also adds that folder to your PATH in
# your shell profile, unless told not to (--no-modify-path).
#
# Environment:
#   LEASH_HOME          where Leash goes (default: $HOME/.leash)
#   LEASH_VERSION       a version to install, e.g. 1.0.0 (default: the latest)
#   LEASH_DOWNLOAD_URL  a base URL holding the archives and SHA256SUMS, in
#                       place of the GitHub release (used by the tests)
#   LEASH_TARGET        the platform to fetch, in place of the one detected,
#                       e.g. x86_64-unknown-linux-musl

set -eu

REPO="nooticr/leash"
MARK="# added by the Leash installer"

say() { printf '%s\n' "leash-install: $*"; }
err() { printf '%s\n' "leash-install: error: $*" >&2; exit 1; }
need() { command -v "$1" >/dev/null 2>&1 || err "'$1' is needed and was not found"; }

usage() {
    cat <<'USAGE'
The Leash installer

Usage: install.sh [options]

Options:
  --no-modify-path    leave your shell profile alone; only print the line
                      that puts Leash on your PATH
  -y, --modify-path   add Leash to your PATH (the default; kept for scripts)
  --uninstall         remove Leash (and the PATH lines it added)
  --allow-root        run as root (refused otherwise)
  -h, --help          this text

Environment:
  LEASH_HOME          where Leash goes (default: $HOME/.leash)
  LEASH_VERSION       the version to install, e.g. 1.0.0 (default: the latest)
  LEASH_DOWNLOAD_URL  a base URL holding the archives and SHA256SUMS
  LEASH_TARGET        the platform to fetch, instead of the one detected

Through a pipe, options follow `sh -s --`:
  curl --proto '=https' --tlsv1.2 -sSf https://nooticr.github.io/leash/install.sh | sh -s -- --no-modify-path
USAGE
}

MODIFY_PATH=yes
UNINSTALL=no
ALLOW_ROOT=no
while [ $# -gt 0 ]; do
    case "$1" in
        -y | --modify-path) MODIFY_PATH=yes ;;
        --no-modify-path) MODIFY_PATH=no ;;
        --uninstall) UNINSTALL=yes ;;
        --allow-root) ALLOW_ROOT=yes ;;
        -h | --help) usage; exit 0 ;;
        *) usage >&2; err "unknown option '$1'" ;;
    esac
    shift
done

[ -n "${HOME:-}" ] || err "HOME is not set"
LEASH_HOME="${LEASH_HOME:-$HOME/.leash}"
BIN_DIR="$LEASH_HOME/bin"

if [ "$(id -u)" = 0 ] && [ "$ALLOW_ROOT" != yes ]; then
    err "refusing to run as root; run as your own user, or pass --allow-root"
fi

# Shell start-up files the installer may touch. Only existing ones, except
# .profile, which is made if missing.
profiles() {
    printf '%s\n' "$HOME/.profile"
    [ -f "$HOME/.bashrc" ] && printf '%s\n' "$HOME/.bashrc"
    [ -f "$HOME/.zshenv" ] && printf '%s\n' "$HOME/.zshenv"
    return 0
}

source_line() { printf '. "%s/env"' "$LEASH_HOME"; }

uninstall() {
    say "removing Leash from $LEASH_HOME"
    rm -f "$BIN_DIR/leash" "$BIN_DIR/leash.new" "$LEASH_HOME/env"
    rmdir "$BIN_DIR" 2>/dev/null || true
    rmdir "$LEASH_HOME" 2>/dev/null || true
    line="$(source_line)"
    profiles | while IFS= read -r f; do
        [ -f "$f" ] || continue
        if grep -F "$line" "$f" >/dev/null 2>&1; then
            tmp="$f.leash-tmp.$$"
            grep -v -F -e "$line" -e "$MARK" "$f" >"$tmp" || true
            cat "$tmp" >"$f"
            rm -f "$tmp"
            say "removed the PATH line from $f"
        fi
    done
    if [ -d "$LEASH_HOME" ]; then
        say "$LEASH_HOME still holds other files; it was left alone"
    fi
    say "done. Models and servers Leash fetched are kept in ~/.cache/leash; remove that folder to free the space."
}

if [ "$UNINSTALL" = yes ]; then
    uninstall
    exit 0
fi

# --- which platform ---------------------------------------------------------

detect_target() {
    if [ -n "${LEASH_TARGET:-}" ]; then
        printf '%s' "$LEASH_TARGET"
        return
    fi
    os="$(uname -s)"
    arch="$(uname -m)"
    case "$arch" in
        x86_64 | amd64) arch=x86_64 ;;
        aarch64 | arm64) arch=aarch64 ;;
        *) err "unsupported processor '$arch' (Leash is built for x86_64 and aarch64)" ;;
    esac
    case "$os" in
        Linux)
            printf '%s-unknown-linux-musl' "$arch"
            ;;
        Darwin)
            # A shell run under Rosetta says x86_64 on an Apple-silicon Mac.
            if [ "$arch" = x86_64 ] &&
                [ "$(sysctl -n hw.optional.arm64 2>/dev/null || true)" = 1 ]; then
                arch=aarch64
            fi
            printf '%s-apple-darwin' "$arch"
            ;;
        MINGW* | MSYS* | CYGWIN*)
            err "this is Windows: use install.ps1 instead (irm https://nooticr.github.io/leash/install.ps1 | iex)"
            ;;
        *) err "unsupported system '$os' (Leash is built for Linux and macOS; Windows has install.ps1)" ;;
    esac
}

# --- fetching ---------------------------------------------------------------

if command -v curl >/dev/null 2>&1; then
    DOWNLOADER=curl
elif command -v wget >/dev/null 2>&1; then
    DOWNLOADER=wget
else
    err "neither curl nor wget was found; install one of them and run this again"
fi

# fetch URL FILE
fetch() {
    case "$DOWNLOADER" in
        curl)
            case "$1" in
                https://*) curl --proto '=https' --tlsv1.2 -fsSL -o "$2" "$1" ;;
                *) curl -fsSL -o "$2" "$1" ;;
            esac
            ;;
        wget) wget -q -O "$2" "$1" ;;
    esac
}

sha256_of() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | cut -d ' ' -f 1
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | cut -d ' ' -f 1
    elif command -v openssl >/dev/null 2>&1; then
        openssl dgst -sha256 "$1" | sed 's/^.*= *//'
    else
        err "no way to check the download: sha256sum, shasum and openssl are all missing"
    fi
}

need uname
need tar
need mktemp

TARGET="$(detect_target)"
ARCHIVE="leash-$TARGET.tar.gz"

if [ -n "${LEASH_DOWNLOAD_URL:-}" ]; then
    BASE="${LEASH_DOWNLOAD_URL%/}"
elif [ -n "${LEASH_VERSION:-}" ]; then
    v="${LEASH_VERSION#v}"
    BASE="https://github.com/$REPO/releases/download/v$v"
else
    BASE="https://github.com/$REPO/releases/latest/download"
fi

TMP="$(mktemp -d "${TMPDIR:-/tmp}/leash-install.XXXXXX")"
trap 'rm -rf "$TMP"' EXIT INT TERM HUP

say "platform: $TARGET"
say "downloading $BASE/$ARCHIVE"
fetch "$BASE/$ARCHIVE" "$TMP/$ARCHIVE" ||
    err "could not download $BASE/$ARCHIVE
  Is there a Leash release for $TARGET (and for LEASH_VERSION, if you set it)?
  See https://github.com/$REPO/releases"
fetch "$BASE/SHA256SUMS" "$TMP/SHA256SUMS" ||
    err "could not download $BASE/SHA256SUMS, which the download is checked against"

# --- checking ---------------------------------------------------------------

expected="$(awk -v f="$ARCHIVE" '($2 == f || $2 == "*" f) { print $1; exit }' "$TMP/SHA256SUMS")"
[ -n "$expected" ] || err "SHA256SUMS has no line for $ARCHIVE"
actual="$(sha256_of "$TMP/$ARCHIVE")"
if [ "$expected" != "$actual" ]; then
    err "checksum mismatch for $ARCHIVE
  expected $expected
  got      $actual
  Nothing was installed."
fi
say "checksum ok ($actual)"

# --- installing -------------------------------------------------------------

mkdir "$TMP/x"
tar -xzf "$TMP/$ARCHIVE" -C "$TMP/x" || err "could not unpack $ARCHIVE"
SRC="$TMP/x/leash-$TARGET/leash"
[ -f "$SRC" ] || err "the archive holds no leash-$TARGET/leash"

mkdir -p "$BIN_DIR"
cp "$SRC" "$BIN_DIR/leash.new"
chmod 755 "$BIN_DIR/leash.new"
mv -f "$BIN_DIR/leash.new" "$BIN_DIR/leash"

cat >"$LEASH_HOME/env" <<ENV
#!/bin/sh
# Puts Leash on PATH (once, however often this is sourced).
case ":\${PATH}:" in
    *:"$BIN_DIR":*) ;;
    *) export PATH="$BIN_DIR:\$PATH" ;;
esac
ENV

say "installed: $("$BIN_DIR/leash" --version)"
say "in $BIN_DIR/leash"

# --- PATH -------------------------------------------------------------------

if [ "$MODIFY_PATH" = yes ]; then
    # The profile gets the line even when this shell already has the folder on
    # PATH, so every new terminal has it too. Once, however often we run.
    line="$(source_line)"
    profiles | while IFS= read -r f; do
        if [ -f "$f" ] && grep -F "$line" "$f" >/dev/null 2>&1; then
            continue
        fi
        printf '\n%s\n%s\n' "$MARK" "$line" >>"$f"
        say "added Leash to the PATH in $f"
    done
    case ":${PATH}:" in
        *:"$BIN_DIR":*) ;;
        *) say "open a new terminal, or run:  $line" ;;
    esac
else
    case ":${PATH}:" in
        *:"$BIN_DIR":*)
            say "$BIN_DIR is already on your PATH"
            ;;
        *)
            say "to use it, add $BIN_DIR to your PATH. For this terminal:"
            say "    export PATH=\"$BIN_DIR:\$PATH\""
            say "For every terminal, add that line to your shell profile, or run this"
            say "installer again without --no-modify-path and it will do that for you."
            ;;
    esac
fi
say "try:  leash new hello && cd hello && leash run"

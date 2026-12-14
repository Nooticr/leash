#!/bin/sh
# test-install.sh [LEASH_BINARY]
#
# install.sh, end to end, with no network but the loopback: the binary is
# packed as the release workflow packs it (scripts/package.sh, scripts/sums.sh),
# the folder is served over HTTP, and the installer is run against it with
# LEASH_DOWNLOAD_URL into a temporary LEASH_HOME and HOME.
#
#   cargo build --release && scripts/test-install.sh target/release/leash
set -eu

root="$(cd "$(dirname "$0")/.." && pwd)"
bin="${1:-$root/target/release/leash}"
[ -x "$bin" ] || { echo "test-install: no binary at $bin (build it first)" >&2; exit 2; }
command -v python3 >/dev/null 2>&1 || { echo "test-install: python3 is needed for the local server" >&2; exit 2; }

work="$(mktemp -d)"
server_pid=""
cleanup() {
    [ -n "$server_pid" ] && kill "$server_pid" 2>/dev/null || true
    rm -rf "$work"
}
trap cleanup EXIT INT TERM HUP

pass=0
fail() { echo "FAIL: $*" >&2; exit 1; }
ok() { pass=$((pass + 1)); echo "ok   $*"; }

# The target the installer will detect on this machine.
case "$(uname -s)-$(uname -m)" in
    Linux-x86_64) target=x86_64-unknown-linux-musl ;;
    Linux-aarch64 | Linux-arm64) target=aarch64-unknown-linux-musl ;;
    Darwin-x86_64) target=x86_64-apple-darwin ;;
    Darwin-arm64 | Darwin-aarch64) target=aarch64-apple-darwin ;;
    *) echo "test-install: unsupported test machine" >&2; exit 2 ;;
esac
# Under Rosetta the installer says aarch64 for an x86_64 shell on Apple silicon.
if [ "$target" = x86_64-apple-darwin ] && [ "$(sysctl -n hw.optional.arm64 2>/dev/null || true)" = 1 ]; then
    target=aarch64-apple-darwin
fi

# --- a release folder, good and bad -----------------------------------------
good="$work/good"
bad="$work/bad"
mkdir "$good" "$bad"
"$root/scripts/package.sh" "$target" "$bin" "$good" >/dev/null
"$root/scripts/sums.sh" "$good" >/dev/null
cp "$good/leash-$target.tar.gz" "$bad/"
# The same archive, with a checksum that is not its own.
sed 's/^[0-9a-f]\{64\}/0000000000000000000000000000000000000000000000000000000000000000/' \
    "$good/SHA256SUMS" >"$bad/SHA256SUMS"

# What the archive holds: binary, both licences, README.
listing="$(tar -tzf "$good/leash-$target.tar.gz")"
for f in leash LICENSE-APACHE LICENSE-MIT README.md; do
    echo "$listing" | grep -qx "leash-$target/$f" || fail "archive lacks $f"
done
ok "archive holds the binary, both licences and the README"

# --- a local server ---------------------------------------------------------
port="$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')"
python3 -m http.server "$port" --bind 127.0.0.1 --directory "$work" >"$work/server.log" 2>&1 &
server_pid=$!
i=0
until python3 -c "import socket; socket.create_connection(('127.0.0.1', $port), 1)" 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -lt 50 ] || fail "the local server did not start"
    sleep 0.2
done
good_url="http://127.0.0.1:$port/good"
bad_url="http://127.0.0.1:$port/bad"

allow=""
[ "$(id -u)" = 0 ] && allow="--allow-root"

# run_install NAME URL [args]: fresh HOME and LEASH_HOME under $work/NAME.
# Output is in $work/NAME.out; the status is returned.
run_install() {
    name="$1"
    url="$2"
    shift 2
    mkdir -p "$work/$name/home"
    HOME="$work/$name/home" LEASH_HOME="$work/$name/leash" LEASH_DOWNLOAD_URL="$url" \
        sh "$root/install.sh" "$@" >"$work/$name.out" 2>&1
}

# --- help, unknown option ---------------------------------------------------
sh "$root/install.sh" --help | grep -q -- '--uninstall' || fail "--help does not describe --uninstall"
ok "--help"
if sh "$root/install.sh" --nonsense >/dev/null 2>&1; then fail "an unknown option was accepted"; fi
ok "unknown option is refused"

# --- root is refused --------------------------------------------------------
if [ "$(id -u)" = 0 ]; then
    if run_install asroot "$good_url"; then fail "ran as root without --allow-root"; fi
    grep -q 'refusing to run as root' "$work/asroot.out" || fail "no clear root message"
    [ ! -e "$work/asroot/leash/bin/leash" ] || fail "installed as root without --allow-root"
    ok "root is refused without --allow-root"
else
    echo "skip root refusal (not root)"
fi

# --- a good install ---------------------------------------------------------
# shellcheck disable=SC2086
run_install plain "$good_url" $allow || { cat "$work/plain.out" >&2; fail "install failed"; }
installed="$work/plain/leash/bin/leash"
[ -x "$installed" ] || fail "no executable at $installed"
ver="$("$installed" --version)"
echo "$ver" | grep -Eq '^leash [0-9]+\.[0-9]+\.[0-9]+' || fail "odd --version: $ver"
[ "$("$installed" -V)" = "$ver" ] || fail "-V differs from --version"
grep -q 'checksum ok' "$work/plain.out" || fail "the checksum was not reported"
[ -f "$work/plain/leash/env" ] || fail "no env file"
ok "installs and runs: $ver"

# By default it puts Leash on PATH through the shell profile.
grep -q "leash/env" "$work/plain/home/.profile" || fail "the default install did not add the PATH line"
grep -q 'added Leash to the PATH' "$work/plain.out" || fail "the PATH change was not reported"
ok "adds Leash to the PATH by default"

# A new version over an old one.
# shellcheck disable=SC2086
run_install plain "$good_url" $allow || fail "reinstall over an existing install failed"
ok "installs over an existing install"

# --- the profile gets the line even if this shell already has the folder ---
mkdir -p "$work/onpath/home"
HOME="$work/onpath/home" LEASH_HOME="$work/onpath/leash" LEASH_DOWNLOAD_URL="$good_url" \
    PATH="$work/onpath/leash/bin:$PATH" sh "$root/install.sh" $allow >"$work/onpath.out" 2>&1 ||
    fail "install with the folder already on PATH failed"
grep -q "leash/env" "$work/onpath/home/.profile" || fail "no PATH line when the folder was already on this shell's PATH"
ok "writes the PATH line even when this shell already has the folder"

# --- --no-modify-path leaves the profile alone -------------------------------
# shellcheck disable=SC2086
run_install keep "$good_url" --no-modify-path $allow || fail "install --no-modify-path failed"
grep -q 'export PATH=' "$work/keep.out" || fail "no PATH instructions with --no-modify-path"
[ ! -e "$work/keep/home/.profile" ] || fail "profile changed with --no-modify-path"
ok "--no-modify-path prints PATH instructions and leaves the profile alone"

# --- -y adds one line, once -------------------------------------------------
# shellcheck disable=SC2086
run_install modify "$good_url" -y $allow || fail "install -y failed"
# shellcheck disable=SC2086
run_install modify "$good_url" --modify-path $allow || fail "second install -y failed"
n="$(grep -c "leash/env" "$work/modify/home/.profile")"
[ "$n" = 1 ] || fail "expected one PATH line in .profile, found $n"
# The env file puts the folder on PATH, once however often it is read.
p="$(HOME="$work/modify/home" PATH=/usr/bin:/bin sh -c ". '$work/modify/leash/env'; . '$work/modify/leash/env'; echo \"\$PATH\"")"
[ "$(echo "$p" | tr ':' '\n' | grep -c "modify/leash/bin")" = 1 ] || fail "env file does not add the folder once: $p"
ok "-y adds one PATH line to the profile, once; the env file works"

# --- uninstall --------------------------------------------------------------
HOME="$work/modify/home" LEASH_HOME="$work/modify/leash" sh "$root/install.sh" --uninstall $allow >"$work/un.out" 2>&1 ||
    { cat "$work/un.out" >&2; fail "--uninstall failed"; }
[ ! -e "$work/modify/leash" ] || fail "--uninstall left $work/modify/leash"
if grep -q "leash/env" "$work/modify/home/.profile"; then fail "--uninstall left the PATH line"; fi
ok "--uninstall removes the binary, the env file and the PATH line"
HOME="$work/modify/home" LEASH_HOME="$work/modify/leash" sh "$root/install.sh" --uninstall $allow >/dev/null 2>&1 ||
    fail "--uninstall of nothing failed"
ok "--uninstall twice is harmless"

# --- a wrong checksum -------------------------------------------------------
# shellcheck disable=SC2086
if run_install mismatch "$bad_url" $allow; then fail "a checksum mismatch was installed"; fi
grep -q 'checksum mismatch' "$work/mismatch.out" || { cat "$work/mismatch.out" >&2; fail "no checksum message"; }
[ ! -e "$work/mismatch/leash/bin/leash" ] || fail "a bad download was installed"
ok "checksum mismatch fails and installs nothing"

# --- a missing archive ------------------------------------------------------
# shellcheck disable=SC2086
if run_install missing "http://127.0.0.1:$port/nowhere" $allow; then fail "a missing download succeeded"; fi
grep -q 'could not download' "$work/missing.out" || fail "no download message"
ok "a missing download is reported"

# --- an unsupported system --------------------------------------------------
mkdir "$work/fake"
# shellcheck disable=SC2016
printf '#!/bin/sh\ncase "$1" in -m) echo x86_64 ;; *) echo FreeBSD ;; esac\n' >"$work/fake/uname"
chmod +x "$work/fake/uname"
# shellcheck disable=SC2086
if PATH="$work/fake:$PATH" run_install unsupported "$good_url" $allow; then fail "FreeBSD was accepted"; fi
grep -q "unsupported system 'FreeBSD'" "$work/unsupported.out" || fail "no unsupported-system message"
ok "an unsupported system is reported"

# --- wget alone, and neither ------------------------------------------------
tools="sh uname tar gzip mktemp awk cut sed grep cat mv cp chmod mkdir rm rmdir id tr sysctl head dirname date sleep sha256sum shasum openssl"
mkpath() { # mkpath DIR [extra tools]: a PATH holding only what the installer needs
    mkdir -p "$1"
    for t in $tools $2; do
        p=""
        for d in /usr/bin /bin /usr/sbin /sbin /usr/local/bin; do
            [ -x "$d/$t" ] && { p="$d/$t"; break; }
        done
        if [ -n "$p" ]; then ln -sf "$p" "$1/$t"; fi
    done
}
mkpath "$work/nocurl" wget
mkpath "$work/nothing" ""
if [ -x "$work/nocurl/wget" ]; then
    # shellcheck disable=SC2086
    PATH="$work/nocurl" run_install withwget "$good_url" $allow || { cat "$work/withwget.out" >&2; fail "install with wget alone failed"; }
    "$work/withwget/leash/bin/leash" --version >/dev/null || fail "wget-installed binary does not run"
    ok "installs with wget alone"
else
    echo "skip wget (not installed)"
fi
# shellcheck disable=SC2086
if PATH="$work/nothing" run_install nodl "$good_url" $allow; then fail "installed with no curl or wget"; fi
grep -q 'neither curl nor wget' "$work/nodl.out" || fail "no curl/wget message"
ok "no curl or wget is reported"

echo "install.sh: $pass checks passed"

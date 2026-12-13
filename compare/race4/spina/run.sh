#!/usr/bin/env bash
# Plays the loan run (main.spina), or goes on with the run already here.
#   ./run.sh                     play, or resume after a stop or a kill
#   ./run.sh --answer '<json>'   answer what the run waits for, then go on
# The run itself writes status.json when it waits and when it is done; this
# script writes it only when the run has failed.
cd "$(dirname "$0")" || exit 1
HERE="$(pwd)"
SPINA="$HERE/bin/spina"
STATE="$HERE/.run"
J="$STATE/run.jsonl"
LOG="$STATE/run.log"
mkdir -p "$STATE"

: "${BUREAU_URL:?BUREAU_URL must be set}"
: "${ANTHROPIC_BASE_URL:?ANTHROPIC_BASE_URL must be set}"
export ANTHROPIC_API_KEY="${ANTHROPIC_API_KEY:-dummy}"

write_failed() {
  python3 - "$J" "$1" <<'PY'
import json, sys
journal, fallback = sys.argv[1], sys.argv[2]
reason, told = "", []
try:
    for line in open(journal, encoding="utf-8"):
        try:
            e = json.loads(line)
        except Exception:
            continue
        k, d = e.get("kind"), e.get("data") or {}
        if k == "run.failed":
            reason = d.get("reason") or d.get("error") or json.dumps(d)
        if k == "workflow.failed" and not reason:
            reason = d.get("reason") or json.dumps(d)
        if k == "notify.sent":
            told.append(d.get("message") or d.get("text") or json.dumps(d))
except FileNotFoundError:
    pass
reason = reason or fallback
told = "\n".join(told) or ("The run failed: " + reason)
json.dump({"state": "failed", "reason": reason, "told": told}, open("status.json", "w"), ensure_ascii=False, indent=2)
PY
}

# The question the run waits on, and who answers it.
open_ask() {
  python3 - "$J" <<'PY'
import json, sys
asks = {}
try:
    for line in open(sys.argv[1], encoding="utf-8"):
        try:
            e = json.loads(line)
        except Exception:
            continue
        k, d = e.get("kind"), e.get("data") or {}
        if k == "ask.waiting":
            asks[d.get("id") or e.get("addr")] = (d.get("roles") or ["owner"])[0]
        elif k in ("ask.answered", "ask.done"):
            asks.pop(d.get("id") or e.get("addr"), None)
except FileNotFoundError:
    pass
for a, r in asks.items():
    print(a, r)
    break
PY
}

# A run.sh killed with -9 leaves its spina behind, still playing the run:
# that one is stopped (the journal keeps everything it finished) so this
# call can take the run over.
if pgrep -f -- "$SPINA run $HERE" >/dev/null 2>&1; then
  pkill -9 -f -- "$SPINA run $HERE" >/dev/null 2>&1
  sleep 1
fi

if [ "$1" = "--answer" ]; then
  ANSWER="$2"
  read -r ASK ROLE <<<"$(open_ask)"
  if [ -n "$ASK" ]; then
    echo "== answer to $ASK as $ROLE" >>"$LOG"
    "$SPINA" answer "$J" "$ASK" provide --as "$ROLE" --value "$ANSWER" >>"$LOG" 2>&1
  else
    echo "== --answer given, but no question is open: going on" >>"$LOG"
  fi
fi

echo "== run $(date -u +%FT%TZ)" >>"$LOG"
if [ -f "$J" ] && grep -q '"run.started"' "$J"; then
  "$SPINA" run "$HERE" --journal "$J" --view lines >>"$LOG" 2>&1 </dev/null
else
  rm -f "$J" "$J.playing"
  "$SPINA" run "$HERE" bureau="$BUREAU_URL" --journal "$J" --view lines >>"$LOG" 2>&1 </dev/null
fi
CODE=$?

case "$CODE" in
  0) ;;                                  # done: the run wrote status.json
  2) ;;                                  # waiting: the run wrote status.json
  *) write_failed "spina exited with code $CODE (see .run/run.log)" ;;
esac
cat status.json 2>/dev/null
echo
exit 0

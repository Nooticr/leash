#!/usr/bin/env bash
# Plays the supplier choice (main.leash), or goes on with the run already here.
#   ./run.sh                                  play, or resume after a stop or a crash
#   ./run.sh --answer '{"ok": true, "note": ""}'   the manager's answer, then go on
#   ./run.sh --show                           what the run did, step by step
# Ends by writing status.json.
cd "$(dirname "$0")" || exit 1
DIR="$(pwd)"
LEASH="$DIR/bin/leash"
J="$DIR/run.jsonl"
export ANTHROPIC_API_KEY="${ANTHROPIC_API_KEY:-dummy}"

write_status() { # $1 = json
  printf '%s\n' "$1" > status.json.tmp && mv -f status.json.tmp status.json
}

failed() { # $1 = reason, $2 = told
  write_status "$(jq -n --arg r "$1" --arg t "$2" '{state: "failed", reason: $r, told: $t}')"
}

if [ "${1:-}" = "--show" ]; then
  [ -f "$J" ] || { echo "no run yet"; exit 0; }
  jq -r '"\(.addr)\t\(.path)\t\(.kind)\t\(.data | tostring | .[0:160])"' "$J"
  echo
  "$LEASH" status "$J"
  "$LEASH" audit . "$J"
  exit 0
fi

# Without the model's address the engine would fall back on its default one
# when it resumes a run: stop here, and leave the run as it is.
if [ -z "${ANTHROPIC_BASE_URL:-}" ]; then
  failed "ANTHROPIC_BASE_URL is not set: the model cannot be reached. Set it and run ./run.sh again to go on." \
         "The supplier choice cannot go on: the model's address (ANTHROPIC_BASE_URL) is not set. Nothing was ordered."
  exit 0
fi

# A process left over from a run.sh that was killed may still be playing:
# let it reach a resting point rather than pay for its model call twice.
wait_holder() {
  local f="$J.playing" pid n=0
  while [ -f "$f" ]; do
    pid="$(grep -o '[0-9]\+' "$f" | head -1)"
    [ -n "$pid" ] && kill -0 "$pid" 2>/dev/null || break
    [ "$pid" = "$$" ] && break
    sleep 1; n=$((n + 1))
    [ $n -gt 3600 ] && break
  done
}
wait_holder

open_ask() { # the question the run waits on, if any
  [ -f "$J" ] || return 0
  jq -rs '([.[] | select(.kind == "ask.answered") | .data.id]) as $done
          | [.[] | select(.kind == "ask.waiting") | .data.id | select(. as $i | $done | index($i) | not)]
          | last // empty' "$J"
}

# The manager's answer. A call that was killed and started again the same way
# must not give its answer a second time, to the next question: `.answer`
# holds the last answer given, the question it went to, and whether the call
# that gave it got to its end.
STATE="$DIR/.answer"
if [ "${1:-}" = "--answer" ]; then
  ANSWER="${2:-}"
  VALUE="$(printf '%s' "$ANSWER" | jq -c '{ok: (.ok == true), note: ((.note // "") | tostring)}' 2>/dev/null)"
  if [ -z "$VALUE" ]; then
    echo "the answer is not JSON: $ANSWER" >&2
  else
    SUM="$(printf '%s' "$VALUE" | sha256sum | cut -c1-32)"
    LSUM=""; LASK=""; LST=""
    [ -f "$STATE" ] && read -r LSUM LASK LST < "$STATE"
    ASK="$(open_ask)"
    if [ "$LSUM" = "$SUM" ] && [ "$LST" = "pending" ]; then
      # the same call, started again: give the answer only if it never got there
      if [ -n "$ASK" ] && [ "$ASK" = "$LASK" ]; then
        "$LEASH" answer "$J" "$ASK" provide --value "$VALUE" --as manager
      fi
    elif [ -n "$ASK" ]; then
      echo "$SUM $ASK pending" > "$STATE"
      "$LEASH" answer "$J" "$ASK" provide --value "$VALUE" --as manager
    else
      echo "nothing is waiting for an answer" >&2
    fi
  fi
fi

# The engine runs in a session of its own and writes to a file, not a pipe:
# if this script is killed, the engine still finishes the model call it is
# in and records it (the next ./run.sh waits for it above), instead of
# dying on a closed pipe after a call that was already paid for.
LOG="$DIR/run.log"
for try in 1 2 3; do
  setsid "$LEASH" run . main --journal "$J" --as buyer > "$LOG" 2>&1 < /dev/null &
  SP=$!
  wait "$SP"
  CODE=$?
  # the engine itself was killed (a signal): the journal holds the run, go on with it
  [ $CODE -ge 128 ] || break
  wait_holder
done
OUT="$(tail -40 "$LOG")"
printf '%s\n' "$OUT"

case $CODE in
  0)
    write_status "$(jq -cs '[.[] | select(.kind == "run.done")] | last | {state: "done"} + .data.output' "$J")"
    ;;
  2)
    ASK="$(open_ask)"
    write_status "$(jq -cs --arg a "$ASK" '{state: "waiting", memo: ([.[] | select(.kind == "ask.waiting" and .data.id == $a)] | last | .data.context.show | if type == "string" then . else tostring end)}' "$J")"
    ;;
  *)
    REASON=""; TOLD=""
    if [ -f "$J" ]; then
      REASON="$(jq -rs '[.[] | select(.kind == "run.failed" or .kind == "run.cancelled") | (.data.reason // "cancelled")] | last // empty' "$J")"
      TOLD="$(jq -rs '[.[] | select(.kind == "notify.sent" and .data.to == "buyer") | .data.message] | unique | join(" ")' "$J")"
    fi
    [ -n "$REASON" ] || REASON="$(printf '%s' "$OUT" | tail -5 | tr '\n' ' ')"
    [ -n "$TOLD" ] || TOLD="The supplier choice could not be finished and nothing was ordered."
    failed "$REASON" "$TOLD Reason: $REASON"
    ;;
esac
# this call got to its end: its answer is spent
if [ -f "$STATE" ]; then
  read -r LSUM LASK LST < "$STATE"
  [ "$LST" = "pending" ] && echo "$LSUM $LASK done" > "$STATE"
fi
exit 0

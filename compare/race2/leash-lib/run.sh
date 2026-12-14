#!/usr/bin/env bash
# Plays the payment run, or goes on with the run already in this folder.
#   ./run.sh                                   start, or go on
#   ./run.sh --answer '{"ok": false, "note": "..."}'   the controller's answer, then go on
# Ends by writing status.json (the program writes "waiting" and "done" itself;
# this script writes "failed" from the run's journal).
cd "$(dirname "$0")" || exit 1
J=run.jsonl
LEASH=./bin/leash
MARK=.shown_ask        # the question whose write-up status.json last showed

open_ask() {   # "<id> <line>" of the question still open, or nothing
  [ -f "$J" ] || return 0
  jq -rs '
    [ to_entries[] | {i: .key, e: .value} ] as $all
    | [ $all[] | select(.e.kind == "ask.waiting") ] | last as $w
    | if $w == null then empty
      elif ([ $all[] | select(.i > $w.i and .e.kind == "ask.done" and .e.addr == $w.e.addr) ] | length) > 0 then empty
      else "\($w.e.data.id) \($w.i)" end' "$J" 2>/dev/null
}

if [ "$1" = "--answer" ]; then
  ANSWER="$2"
  OPEN="$(open_ask)"
  # Answer only the question the controller was shown; after a kill the same
  # answer given again finds it answered already, and is not given twice.
  if [ -n "$OPEN" ] && { [ ! -f "$MARK" ] || [ "$(cat "$MARK")" = "$OPEN" ]; }; then
    if "$LEASH" answer "$J" "${OPEN%% *}" provide --as marc --value "$ANSWER" >> run.log 2>&1; then
      echo "answered $OPEN" > "$MARK.tmp" && mv -f "$MARK.tmp" "$MARK"
    else
      echo "the answer was refused: $ANSWER" >> run.log
    fi
  fi
fi

"$LEASH" run . --journal "$J" --as claire --view lines >> run.log 2>&1
CODE=$?

state_now() { [ -f status.json ] && jq -r '.state // empty' status.json 2>/dev/null; }

if [ "$CODE" -eq 2 ]; then                       # waiting for the controller
  open_ask > "$MARK.tmp" && mv -f "$MARK.tmp" "$MARK"
  exit 0
fi

FAILED="$(jq -rs '[.[] | select(.kind == "run.failed")] | last | .data.reason // empty' "$J" 2>/dev/null)"
if [ "$CODE" -eq 0 ] && [ -z "$FAILED" ] && [ "$(state_now)" = "done" ]; then
  exit 0
fi

# The run failed (or never began): say why, and what the person who asked was told.
REASON="$FAILED"
[ -z "$REASON" ] && REASON="the run could not be played (exit $CODE): $(tail -n 5 run.log | tr '\n' ' ')"
TOLD="$(jq -rs '[.[] | select(.kind == "notify.sent") | .data.message] | join("\n")' "$J" 2>/dev/null)"
jq -n --arg r "$REASON" --arg t "$TOLD" '{state: "failed", reason: $r, told: $t}' > status.json
exit 0

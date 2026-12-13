#!/usr/bin/env bash
# Plays the support run, or goes on with the run already in this folder.
#   ./run.sh                                   play / resume
#   ./run.sh --answer '{"approve": [...], "deny": [...], "note": "..."}'
# The run itself (main.spina) writes status.json when it waits and when it is
# done; this wrapper writes it when the run failed.
set -u
cd "$(dirname "$0")"

SPINA=./bin/spina
RUNDIR=.run
JOURNAL="$RUNDIR/run.jsonl"
LOG="$RUNDIR/log"
JOURNAL="${SPINA_JOURNAL:-$JOURNAL}"
mkdir -p "$RUNDIR"

write_failed() {
  # $1 reason, $2 told
  jq -n --arg reason "$1" --arg told "$2" '{state: "failed", reason: $reason, told: $told}' > status.json.tmp \
    && mv status.json.tmp status.json
}

if [ "${1:-}" = "--answer" ]; then
  ANSWER="${2:-}"
  if ! printf '%s' "$ANSWER" | jq -e 'type == "object"' > /dev/null 2>&1; then
    echo "--answer needs a JSON object: {\"approve\": [...], \"deny\": [...], \"note\": \"...\"}" >&2
    exit 64
  fi
  # Only the fields the run takes.
  ANSWER=$(printf '%s' "$ANSWER" | jq -c '{approve: (.approve // []), deny: (.deny // [])} + (if (.note // null) == null then {} else {note: (.note | tostring)} end)')
  ASK=""
  if [ -f "$JOURNAL" ]; then
    ASK=$(jq -r 'select(.kind == "ask.waiting") | .data.id' "$JOURNAL" 2>/dev/null | tail -n 1)
  fi
  if [ -n "$ASK" ]; then
    echo "== answer $ASK $(date -u +%FT%TZ): $ANSWER" >> "$LOG"
    "$SPINA" answer "$JOURNAL" "$ASK" provide --as supervisor --value "$ANSWER" >> "$LOG" 2>&1 \
      || echo "(the answer was not taken; the run goes on as it stands)" >> "$LOG"
  else
    echo "== answer given, but no question is open: $ANSWER" >> "$LOG"
  fi
fi

echo "== run $(date -u +%FT%TZ)" >> "$LOG"
"$SPINA" run . main --journal "$JOURNAL" --as lead --view lines >> "$LOG" 2>&1
CODE=$?
echo "== exit $CODE" >> "$LOG"

# How the run stands, from its journal.
STATE=$(jq -r 'select(.kind == "run.done" or .kind == "run.failed" or .kind == "run.cancelled") | .kind' "$JOURNAL" 2>/dev/null | tail -n 1)

case "$STATE" in
  run.done)
    if [ "$(jq -r .state status.json 2>/dev/null)" != "done" ]; then
      write_failed "The run ended but its status was not written." "Nothing was sent to the support lead about this."
      exit 1
    fi
    exit 0
    ;;
  run.failed|run.cancelled)
    REASON=$(jq -r 'select(.kind == "run.failed" or .kind == "run.cancelled") | (.data.reason // .data.error // (.data | tostring))' "$JOURNAL" | tail -n 1)
    TOLD=$(jq -r 'select(.kind == "notify.sent") | (.data.message // (.data | tostring))' "$JOURNAL" | paste -sd ' ' -)
    [ -z "$TOLD" ] && TOLD="The support lead was not told by the run itself."
    write_failed "${REASON:-the run failed}" "$TOLD"
    exit 1
    ;;
  *)
    if [ "$CODE" -eq 2 ] && jq -e 'select(.kind == "ask.waiting")' "$JOURNAL" > /dev/null 2>&1 \
       && [ "$(jq -r .state status.json 2>/dev/null)" = "waiting" ]; then
      exit 0
    fi
    # The engine stopped without the run ending (refused to start, crashed...).
    REASON="The run could not go on (spina exited with $CODE): $(tail -n 5 "$LOG" | tr '\n' ' ' | cut -c1-600)"
    write_failed "$REASON" "The support lead was not told by the run: it stopped before it could tell anyone."
    exit 1
    ;;
esac

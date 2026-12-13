#!/bin/bash
# usage: killtest.sh DIR EXPECTED_STATE_SUBSTRING args...
cd "$1"; shift; want="$1"; shift
for i in $(seq 1 40); do
  ./run.sh "$@" >/dev/null 2>&1 &
  pid=$!
  t=$(awk -v s=$RANDOM 'BEGIN{srand(s); printf "%.2f", 0.3+rand()*'${KMAX:-4}'}')
  sleep $t
  if kill -0 $pid 2>/dev/null; then
    pkill -9 -P $pid 2>/dev/null; kill -9 $pid 2>/dev/null; wait $pid 2>/dev/null
    echo "killed after ${t}s"
  else
    wait $pid
    if grep -q "$want" status.json 2>/dev/null; then echo "reached: $want after $i starts"; exit 0; fi
    echo "finished but status: $(head -c 200 status.json)"; 
  fi
done
echo "did not reach $want"; exit 1

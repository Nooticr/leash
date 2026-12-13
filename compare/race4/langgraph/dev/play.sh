#!/bin/bash
# test driver: fresh run, answers; KILL=1 kills -9 at random moments
cd "$(dirname "$0")/.." || exit 1
export ANTHROPIC_BASE_URL=http://127.0.0.1:18703 ANTHROPIC_API_KEY=dummy BUREAU_URL=http://127.0.0.1:18803
rm -rf state status.json outbox.jsonl data/applications/A03/tax_return.pdf data/applications/A10/statement.csv
A1='{"replies":[{"application":"A03","text":"Bonjour, veuillez trouver ci-joint notre liasse fiscale 2026. Cordialement, Hélène Marchand","files":["tax_return.pdf"]},{"application":"A06","text":"Bonjour, toutes nos excuses, il y avait une coquille : notre SIREN est le 803 512 447. Bien à vous, Julien Vasseur","files":[]},{"application":"A10","text":"Buongiorno, in allegato gli estratti conto di marzo, aprile e maggio 2027. Cordiali saluti, Marta Fontana","files":["statement.csv"]}]}'
A2='{"approve":["A02","A04"],"decline":["A05"],"note":"A05: premises purchase at grade C, too much concentration."}'
step() {  # run with args until it exits by itself
  while true; do
    if [ -n "$KILL" ]; then
      ./run.sh "$@" & pid=$!
      d=$(python3 -c "import random;print(round(random.uniform(0.5,$KILL),2))")
      for k in $(seq 1 $(python3 -c "print(int($d*10))")); do sleep 0.1; kill -0 $pid 2>/dev/null || break; done
      if kill -0 $pid 2>/dev/null; then kill -9 $pid; wait $pid 2>/dev/null; echo "killed after ${d}s"; continue; fi
      wait $pid; echo "exit $?"; break
    else
      ./run.sh "$@"; echo "exit $?"; break
    fi
  done
  python3 -c "import json;s=json.load(open('status.json'));print('STATE',s['state'],s.get('for',''),s.get('reason',''))"
}
step
cp dev/A03_tax_return.pdf data/applications/A03/tax_return.pdf; cp dev/A10_statement.csv data/applications/A10/statement.csv
step --answer "$A1"
step --answer "$A2"
rm -f data/applications/A03/tax_return.pdf data/applications/A10/statement.csv

#!/bin/bash
cd "$(dirname "$0")/.."; rm -rf 31-tls/runs 31-tls/*.log
python3 30-auth/idp.py 23320 31-tls/idp.log "$@" & I=$!
python3 31-mcp/mcp.py 23333 31-tls/mcp.log http oauth=http://127.0.0.1:23320 2>31-tls/err.log & M=$!
../bin/leash serve 31-tls --port 23321 --runs 31-tls/runs > 31-tls/serve.log 2>&1 & S=$!; sleep 1.5
ID=$(curl -s -XPOST http://127.0.0.1:23321/runs -H 'Content-Type: application/json' -d '{"workflow":"signed","as":"member","inputs":{"user":"ana"}}' | python3 -c 'import json,sys; print(json.load(sys.stdin)["id"])'); sleep 1
URL=$(curl -s http://127.0.0.1:23321/runs/$ID | python3 -c 'import json,sys; d=json.load(sys.stdin); w=[x for x in d["waits_until"] if x.get("connect")]; print(w[0]["connect"]["url"] if w else "")')
bash 30-auth/person.sh "$URL"; sleep 4
curl -s http://127.0.0.1:23321/runs/$ID | python3 -c 'import json,sys; d=json.load(sys.stdin); print(d["state"], d.get("error"))'
kill $S $I $M; for i in 1 2 3 4 5 6 7 8 9 10; do pgrep -f "port 23321" >/dev/null || break; sleep 1; done

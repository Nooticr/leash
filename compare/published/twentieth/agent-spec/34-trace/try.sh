#!/bin/bash
# try.sh NAME [--trace-words yes]
cd "$(dirname "$0")/.."; N=$1; shift; export MADE_UP_KEY=made-up-key-1; rm -rf 34-trace/runs-$N 34-trace/$N-*.log
python3 stand/model.py 23300 34-trace/rules.py 34-trace/$N-model.log & A=$!; python3 34-trace/stand.py 23342 34-trace/$N-shop.log & B=$!
OTEL_EXPORTER_OTLP_HEADERS="authorization=Bearer col-token" ../bin/leash serve 34-trace --port 23321 --runs 34-trace/runs-$N --trace http://127.0.0.1:23343 --service desk "$@" > 34-trace/$N-serve.log 2>&1 & S=$!; sleep 1.5
U=http://127.0.0.1:23321; J="Content-Type: application/json"
ID=$(curl -s -XPOST $U/runs -H "$J" -H 'traceparent: 00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01' -d '{"workflow":"desk","as":"member","inputs":{"id":"o-1","why":"broken-by-ana"}}' | python3 -c 'import json,sys; print(json.load(sys.stdin)["id"])')
timeout 12 curl -s -N "$U/runs/$ID/events?as=member" > 34-trace/$N-live.log & 
ans() { P=$(curl -s $U/runs/$ID | python3 -c 'import json,sys; d=json.load(sys.stdin); print(json.dumps([[p.get("ask"),p.get("role"),p.get("n",0)] for p in d["pending"]]))'); echo "pending $P"; curl -s -XPOST $U/runs/$ID/answers -H "$J" -d "$1"; echo; }
sleep 2; ASK=$(curl -s $U/runs/$ID | python3 -c 'import json,sys; d=json.load(sys.stdin); print(d["pending"][0]["id"])'); ans "{\"ask\":\"$ASK\",\"answer\":\"approve\",\"as\":\"owner\",\"who\":\"Olga\"}"
python3 34-trace/stand.py 23343 34-trace/$N-otlp.log & C=$!        # the collector comes up only now
sleep 3; ASK=$(curl -s $U/runs/$ID | python3 -c 'import json,sys; d=json.load(sys.stdin); print(d["pending"][0]["id"])'); ans "{\"ask\":\"$ASK\",\"answer\":\"provide\",\"value\":true,\"as\":\"member\",\"who\":\"Ana\"}"
sleep 14; curl -s $U/runs/$ID | python3 -c 'import json,sys; d=json.load(sys.stdin); print(d["state"])'
kill $S; for i in 1 2 3 4 5 6 7 8 9 10; do pgrep -f "port 23321" >/dev/null || break; sleep 1; done; kill $A $B $C

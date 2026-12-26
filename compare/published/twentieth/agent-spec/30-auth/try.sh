#!/bin/bash
# try.sh WORKFLOW FLAGS... : a server, a person who signs in with the link, what came of it
cd "$(dirname "$0")/.."; W=$1; shift
export DESK_ID=desk-1 DESK_SECRET=s3cret-of-the-desk PUBLIC_ID=public-1
rm -rf 30-auth/runs-$W; rm -f 30-auth/idp-$W.log
python3 30-auth/idp.py 23320 30-auth/idp-$W.log "$@" & I=$!
../bin/leash serve 30-auth --port 23321 --runs 30-auth/runs-$W > 30-auth/serve-$W.log 2>&1 & S=$!
sleep 1.5
case $W in alone) IN='{}';; *) IN='{"user":"ana"}';; esac
KEY=$(grep -o 'operator[^ ]*key[^ ]*' 30-auth/serve-$W.log | head -1)
RID=$(curl -s -XPOST http://127.0.0.1:23321/runs -H 'Content-Type: application/json' -d "{\"workflow\":\"$W\",\"as\":\"member\",\"inputs\":$IN}"); echo "$RID" | cut -c1-600
sleep 1; ID=$(echo "$RID" | python3 -c 'import json,sys; print(json.load(sys.stdin).get("id",""))')
URL=$(curl -s http://127.0.0.1:23321/runs/$ID | python3 -c 'import json,sys; d=json.load(sys.stdin); w=[x for x in d["waits_until"] if x.get("connect")]; print(w[0]["connect"]["url"] if w else "")')
if [ -n "$URL" ]; then
  bash 30-auth/person.sh "$URL"
fi
sleep 7; curl -s http://127.0.0.1:23321/runs/$ID | python3 -c 'import json,sys; d=json.load(sys.stdin); print(d["state"], d.get("result"), d.get("error"))'
curl -s http://127.0.0.1:23321/accounts; echo
[ $W = with_found ] && curl -s -i -XDELETE http://127.0.0.1:23321/accounts/found/ana | sed -n '1p;$p'; echo
kill $S $I; for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do pgrep -f "port 23321" >/dev/null || break; sleep 1; done

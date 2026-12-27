cd "$(dirname "$0")/.."; L=leash
python3 srv/model.py 23250 p12/standin.py p12/log.jsonl & A=$!
go(){ # state workflow
 cp p12/$1.json p12/state.json; : > p12/mcp.log; python3 srv/mcp.py 23251 p12/state.json p12/mcp.log & B=$!; sleep 0.7
 echo "== $1 $2"; timeout 40 $L run p12 $2 q=tea --quiet yes 2>&1 | head -4 | cut -c1-420
 python3 -c "
import json;r=[json.loads(l) for l in open('p12/mcp.log')];print('   server saw:',[x['method']+(':'+x['params']['name'] if x['method']=='tools/call' else '') for x in r],[round(b['t']-a['t'],2) for a,b in zip(r,r[1:])])"
 kill $B; wait $B 2>/dev/null; }
for s in ok nosearch othertype othername onemore unknown2 iserror2 busy2 http2; do go $s w_one; done
for s in ok noweather nostock; do go $s w_some; done
go ok w_all
kill $A

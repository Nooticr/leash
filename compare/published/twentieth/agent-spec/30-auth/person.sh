#!/bin/bash
# A person with a browser: opens the link, presses the button, is sent to the service and back.
J=$(mktemp -p .); curl -s -c $J -b $J "$1" > 30-auth/page.html
strip() { python3 -c 'import sys,re,html; print(re.sub(r"\s+"," ",html.unescape(re.sub(r"<style.*?</style>|<script.*?</script>|<[^>]+>"," ",sys.stdin.read(),flags=re.S)))[:500])'; }
echo -n "PAGE:"; strip < 30-auth/page.html
A=$(grep -o 'action="[^"]*"' 30-auth/page.html | head -1 | cut -d'"' -f2)
BASE=${1%/*}/; U="$BASE$A"
curl -s -L -c $J -b $J -d "" -w '\nBACK AT: %{url_effective} %{http_code}' "$U" > 30-auth/back.html; tail -1 30-auth/back.html | sed -E 's/(code|state)=[^&]*/\1=.../g'; echo -n "SAYS:"; head -n -1 30-auth/back.html | strip; rm -f $J

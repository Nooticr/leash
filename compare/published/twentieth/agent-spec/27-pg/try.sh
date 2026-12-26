#!/bin/bash
# try.sh NAME CONNECTION [CA file]
cd "$(dirname "$0")/.."
echo "== $1"
if [ -n "$3" ]; then SHOP_DB="$2" SSL_CERT_FILE="$3" ../bin/leash run 27-pg asked --as owner --quiet yes 2>&1 | cut -c1-600
else SHOP_DB="$2" ../bin/leash run 27-pg asked --as owner --quiet yes 2>&1 | cut -c1-600; fi

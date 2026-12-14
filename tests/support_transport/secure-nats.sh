#!/usr/bin/env bash
# Starts four throwaway NATS servers for `tests/nats_secure.rs` and prints the
# variables that test reads. Needs nats-server, nk, nsc and openssl.
#
#   eval "$(tests/support_transport/secure-nats.sh /tmp/leash-nats)"   # starts them
#   cargo test --release --test nats_secure -- --ignored
#   kill $(cat /tmp/leash-nats/pids)
#
#   4301  TLS               (server certificate from a CA made here)
#   4302  mutual TLS        (the client must present a certificate of that CA)
#   4303  NKey user         (no TLS)
#   4304  JWT user          (a `.creds` file, TLS)
set -euo pipefail
D=$(realpath -m "${1:?a directory to work in}")
mkdir -p "$D" && cd "$D"
export PATH="$PATH:/root/go/bin:$HOME/go/bin"

# A CA, a server certificate for localhost, a client certificate.
openssl req -x509 -newkey ed25519 -nodes -keyout ca.key -out ca.pem -days 2 -subj "/CN=leash test CA" 2>/dev/null
for who in server client; do
  openssl req -newkey ed25519 -nodes -keyout $who.key -out $who.csr -subj "/CN=$who" 2>/dev/null
  printf "subjectAltName=DNS:localhost,IP:127.0.0.1\nextendedKeyUsage=serverAuth,clientAuth\n" > $who.ext
  openssl x509 -req -in $who.csr -CA ca.pem -CAkey ca.key -CAcreateserial -out $who.pem -days 2 -extfile $who.ext 2>/dev/null
done
# A second CA that signed nothing the server has: a client that trusts only it must refuse the server.
openssl req -x509 -newkey ed25519 -nodes -keyout other.key -out other-ca.pem -days 2 -subj "/CN=another CA" 2>/dev/null

# An NKey user.
nk -gen user -pubout > user.nk
SEED=$(sed -n 1p user.nk); PUB=$(sed -n 2p user.nk)
printf '%s\n' "$SEED" > user.seed; chmod 600 user.seed

# A JWT user, in an operator and an account made here.
export NSC_HOME="$D/nsc" NKEYS_PATH="$D/nkeys" XDG_CONFIG_HOME="$D/xdg" XDG_DATA_HOME="$D/xdgdata"
nsc add operator -n op --sys >/dev/null
nsc add account -n A >/dev/null
nsc edit account -n A --js-mem-storage -1 --js-disk-storage -1 --js-streams -1 --js-consumer -1 >/dev/null
nsc add user -a A -n U >/dev/null
nsc generate creds -a A -n U > user.creds ; chmod 600 user.creds
nsc generate config --mem-resolver --config-file jwt.conf >/dev/null

cat > tls.conf <<C
port: 4301
jetstream { store_dir: "$D/js1" }
tls { cert_file: "$D/server.pem", key_file: "$D/server.key" }
C
cat > mtls.conf <<C
port: 4302
jetstream { store_dir: "$D/js2" }
tls { cert_file: "$D/server.pem", key_file: "$D/server.key", ca_file: "$D/ca.pem", verify: true }
C
cat > nkey.conf <<C
port: 4303
jetstream { store_dir: "$D/js3" }
authorization { users: [ { nkey: "$PUB" } ] }
C
{
  echo "port: 4304"
  echo "jetstream { store_dir: \"$D/js4\" }"
  echo "tls { cert_file: \"$D/server.pem\", key_file: \"$D/server.key\" }"
  cat jwt.conf
} > jwt4.conf

: > pids
for c in tls mtls nkey jwt4; do
  nats-server -c $c.conf > $c.log 2>&1 &
  echo $! >> pids
done
sleep 1.5
cat <<E
export LEASH_NATS_SECURE_DIR=$D
E

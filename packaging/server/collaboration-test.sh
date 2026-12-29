#!/bin/sh
# Three workstations open one project of the shared library, and their
# Resolves (fake-resolve.pl) must reach each other: two on one network, the
# third on another, from which only the server can be reached. Needs Docker, no
# fixed port.
# Usage: collaboration-test.sh [server image] [depot image] [PostgreSQL image]
set -eu

here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
server_image="${1:-banc-server:latest}"
depot_image="${2:-banc-server:depot}"
postgres_image="${3:-banc-server:postgres}"

net=banc-collaboration
server=$net-server
postgres=$net-postgres
caddy=$net-caddy
relay=$net-relay
stations="suite1 suite2 home"
work=$(mktemp -d)

cleanup() {
  status=$?
  if [ "$status" != 0 ]; then
    for name in $server $postgres; do
      echo "--- $name" >&2
      docker logs --tail 15 "$name" >&2 || true
    done
    for name in $stations; do
      echo "--- $name" >&2
      docker logs --tail 25 "$net-$name" >&2 || true
      docker logs --tail 12 "$net-$name-resolve" >&2 || true
    done
  fi
  for name in $stations; do
    docker rm -f -v "$net-$name-resolve" "$net-$name" >/dev/null 2>&1 || true
    docker volume rm "$net-$name" >/dev/null 2>&1 || true
  done
  docker rm -f -v "$server" "$postgres" "$caddy" "$relay" >/dev/null 2>&1 || true
  docker volume rm "$net-secret" >/dev/null 2>&1 || true
  docker network rm "$net-office" "$net-away" "$net-library" >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT

fail() {
  echo "FAILED: $1" >&2
  exit 1
}

# wait_for <seconds> <message> <command...>
wait_for() {
  left=$1
  message=$2
  shift 2
  until "$@" >/dev/null 2>&1; do
    left=$((left - 1))
    [ "$left" -gt 0 ] || fail "$message"
    sleep 1
  done
}

# --------------------------------------------- the server and its library

for place in office away; do
  docker network create "$net-$place" >/dev/null
done
docker network create --internal "$net-library" >/dev/null
# As in docker-compose.yml: nothing may ask for more rights.
closed="--read-only --cap-drop ALL --security-opt no-new-privileges:true"
docker run -d --name "$postgres" --network "$net-library" --network-alias banc-postgres $closed \
  --tmpfs /tmp --tmpfs /var/run/postgresql:uid=999,gid=999,mode=0775 \
  -v "$net-secret:/var/lib/banc-postgres" "$postgres_image" >/dev/null
# Its own address, for the direct iroh connections of the office: the only
# network it has when it starts.
docker run -d --name "$server" --network "$net-office" -p 127.0.0.1::8080 $closed \
  --tmpfs /run/banc:uid=10001,gid=10001,mode=0700 -v "$net-secret:/var/lib/banc-postgres:ro" \
  -e BANC_DOMAIN=banc.test --entrypoint sh "$server_image" \
  -c 'BANC_ADDRESS_DISCOVERY=off BANC_PUBLIC_IP=$(hostname -i) exec banc-entrypoint' >/dev/null
docker network connect "$net-library" "$server"
docker create --name "$caddy" --network "$net-office" --network-alias banc.test caddy:2-alpine \
  caddy reverse-proxy --from https://banc.test --to "$server:8080" --internal-certs >/dev/null
docker network connect --alias banc.test "$net-away" "$caddy"
docker start "$caddy" >/dev/null
# The agents only trust the public authorities for the relay of the server,
# and Caddy has a certificate of its own here: another way in, without TLS.
docker create --name "$relay" --network "$net-office" --network-alias relay.test caddy:2-alpine \
  caddy reverse-proxy --from http://relay.test --to "$server:8080" >/dev/null
docker network connect --alias relay.test "$net-away" "$relay"
docker start "$relay" >/dev/null

api="http://$(docker port "$server" 8080/tcp | head -n 1)/api/v1"
wait_for 60 "the server does not answer" curl -fsS --max-time 5 "$api/info"
root=/data/caddy/pki/authorities/local/root.crt
wait_for 30 "Caddy has no certificate" docker exec "$caddy" test -s "$root"
docker exec "$caddy" cat "$root" >"$work/root.crt"
chmod 644 "$work/root.crt"
wait_for 90 "PostgreSQL does not start" docker exec "$postgres" \
  pg_isready --quiet --host=127.0.0.1 --username=banc --dbname=banc
password=$(docker exec "$postgres" cat /var/lib/banc-postgres/password)

# The relay connects from inside the container: PostgreSQL asks for the
# password there too.
docker exec "$postgres" psql -X -w -h 127.0.0.1 -U banc -d banc -c 'SELECT 1' >/dev/null 2>&1 &&
  fail "the library opens without a password from its own container"
docker exec -e PGPASSWORD="$password" "$postgres" psql -X -q -v ON_ERROR_STOP=1 \
  -h 127.0.0.1 -U banc -d banc \
  -c 'CREATE TABLE collaborators (name text PRIMARY KEY, address inet, port int)'

# --------------------------------------------------------- the workstations

# The key of packaging/depot/smoke-test.sh.
token=$(docker exec "$server" cat /var/lib/banc/setup-token)
json='Content-Type: application/json'
cookie=$(curl -fsS -D - -o /dev/null -H "$json" "$api/admin/setup" \
  -d "{\"token\":\"$token\",\"name\":\"smoke\",\"password\":\"correct horse battery\"}" |
  sed -n 's/^[Ss]et-[Cc]ookie: \(banc_session=[^;]*\).*/\1/p')
[ -n "$cookie" ] || fail "no admin session"
curl -fsS -o /dev/null -X PUT -H "$json" -H "Cookie: $cookie" "$api/admin/admin-key" \
  -d '{"public_key":"9109db55f79797a396462fb895c2adcea7e8683c2f3056c07a5475155537b73e","signature":"8bfc37dbec608e6c112c5f3d9493a11a3a7b7e2f23e5aea248dab6f8b5a07aee30442b186fd91eb3d2f6248b76ac51110ec32bbe0f76d6455e588bb1bc672a03"}' ||
  fail "admin key refused"

invite() {
  curl -fsS -H "$json" -H "Cookie: $cookie" "$api/admin/invites" \
    -d "{\"user_name\":\"$1\",\"person_role\":\"editor\",\"machine_role\":\"workstation\"}" |
    sed -n 's/.*"link":"\([^"]*\)".*/\1/p'
}
connected() {
  docker exec "$1" banc-agent status | grep -q '"connection": "connected"'
}
# A workstation is the depot's agent with another invitation.
station() {
  docker run -d --name "$net-$1" --network "$net-$2" --init \
    -v "$net-$1:/var/lib/banc" \
    -v "$work/root.crt:/root.crt:ro" -e SSL_CERT_FILE=/root.crt -e BANC_NAME="$1" \
    -e BANC_INVITE="$(invite "$1")" "$depot_image" >/dev/null
}
joined() {
  docker exec "$1" test -s /var/lib/banc/agent.json
}
station suite1 office
station suite2 office
station home away
for name in $stations; do
  wait_for 60 "$name does not join" joined "$net-$name"
  docker exec "$net-$name" sed -i 's|\("relay_url": *\)"[^"]*"|\1"http://relay.test"|' /var/lib/banc/agent.json
done
for name in $stations; do
  docker restart -t 5 "$net-$name" >/dev/null &
done
wait
for name in $stations; do
  wait_for 60 "$name does not connect" connected "$net-$name"
done

resolve() {
  docker run -d --name "$net-$1-resolve" --network "container:$net-$1" --pid "container:$net-$1" \
    -v "$here/fake-resolve.pl:/fake-resolve.pl:ro" -e PGPASSWORD="$password" \
    --entrypoint perl "$postgres_image" /fake-resolve.pl "$1" >/dev/null
}
said() {
  docker logs "$net-$1-resolve" 2>&1 | grep -q "$2"
}
# ports <workstation>: the ports of collaboration that someone listens on.
ports() {
  docker exec "$net-$1" cat /proc/net/tcp | awk '$4 == "0A" { print $2 }' | grep -c ':C3[89A-F]' || true
}

[ "$(ports suite1)" = 0 ] || fail "ports are open while Resolve is closed"

# One after the other, then the third joins a project already shared.
resolve suite1
wait_for 60 "the first Resolve does not open its project" said suite1 'listening on'
resolve suite2
resolve home
for name in $stations; do
  for other in $stations; do
    [ "$name" = "$other" ] ||
      wait_for 60 "$name does not reach $other" said "$name" "connected to $other on 127\.77\."
  done
done
addresses=$(docker exec -e PGPASSWORD="$password" "$postgres" psql -X -A -t -h 127.0.0.1 -U banc \
  -d banc -c 'SELECT count(DISTINCT address), count(DISTINCT port) FROM collaborators')
[ "$addresses" = "3|3" ] || fail "the workstations share an address or a port: $addresses"
# A Resolve sees each colleague at an address of their own.
for name in $stations; do
  said "$name" 'called from 127\.0\.0\.1' && fail "$name sees a colleague as itself"
  [ "$(docker logs "$net-$name-resolve" 2>&1 | grep 'called from 127\.77\.' | sort -u | wc -l)" = 2 ] ||
    fail "$name does not tell its colleagues apart"
done

# ---------------------------------------------- direct, or through the relay

# Without its proxy, the relay is gone: the office still talks, not the home.
docker stop -t 1 "$relay" >/dev/null
sleep 5
since=$(date +%s)
sleep 4
docker logs --since "$since" "$net-suite1-resolve" 2>&1 >"$work/heard"
grep -q 'heard suite2' "$work/heard" || fail "two workstations of one network need the relay"
grep -q 'heard home' "$work/heard" && fail "the test proves nothing: the home reaches the office"
docker start "$relay" >/dev/null

# --------------------------------------------------- nothing is left behind

docker rm -f "$net-suite1-resolve" >/dev/null
wait_for 30 "the ports stay open once Resolve is closed" sh -c \
  "[ \$(docker exec $net-suite1 cat /proc/net/tcp | grep -c ':C3[89A-F].* 0A ') = 0 ]"
wait_for 60 "the others do not see that someone left" said suite2 'suite1 left'

echo "collaboration: all checks passed"

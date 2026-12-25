#!/bin/sh
# Loses a server for good and rebuilds it from the backup of the depot, with
# the commands of README.md: another server, a depot, a workstation and the
# shared library, in containers. Needs Docker, no fixed port.
# Usage: restore-test.sh [server image] [depot image] [PostgreSQL image]
set -eu

server_image="${1:-banc-server:latest}"
depot_image="${2:-banc-server:depot}"
postgres_image="${3:-banc-server:postgres}"

net=banc-restore-smoke
caddy=$net-caddy
depot=$net-depot
station=$net-station
work=$(mktemp -d)
# Which server runs, and in which containers and volumes.
turn=old
service() { echo "$net-$turn-$1"; }

lose_server() {
  for name in server postgres dumps; do
    docker rm -f -v "$(service "$name")" >/dev/null 2>&1 || true
  done
  for name in data secret backups requests socket library; do
    docker volume rm "$(service "$name")" >/dev/null 2>&1 || true
  done
}

cleanup() {
  status=$?
  if [ "$status" != 0 ]; then
    for name in "$(service server)" "$(service postgres)" "$(service dumps)" "$depot" "$station"; do
      echo "--- $name" >&2
      docker logs --tail 20 "$name" >&2 || true
    done
  fi
  docker rm -f -v "$caddy" "$depot" "$station" >/dev/null 2>&1 || true
  docker volume rm "$depot" "$station" >/dev/null 2>&1 || true
  for turn in old new; do lose_server; done
  docker network rm "$net" >/dev/null 2>&1 || true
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

start_server() {
  # Its own address, for the direct iroh connections: a new server has another.
  docker run -d --name "$(service server)" --network "$net" --network-alias banc-server \
    -p 127.0.0.1::8080 -e BANC_DOMAIN=banc.test \
    -v "$(service data):/var/lib/banc" \
    -v "$(service secret):/var/lib/banc-postgres:ro" \
    -v "$(service backups):/var/lib/banc-backups:ro" \
    -v "$(service requests):/var/lib/banc-backup-requests" \
    --entrypoint sh "$server_image" \
    -c 'BANC_ADDRESS_DISCOVERY=off BANC_PUBLIC_IP=$(hostname -i) exec banc-entrypoint' >/dev/null
  answers
}
answers() {
  api="http://$(docker port "$(service server)" 8080/tcp | head -n 1)/api/v1"
  wait_for 60 "the server does not answer" curl -fsS --max-time 5 "$api/info"
}
start_library() {
  docker run -d --name "$(service postgres)" --network "$net" --network-alias banc-postgres \
    -v "$(service library):/var/lib/postgresql" -v "$(service secret):/var/lib/banc-postgres" \
    -v "$(service socket):/var/run/postgresql" "$postgres_image" >/dev/null
  wait_for 90 "PostgreSQL does not start" docker exec "$(service postgres)" \
    pg_isready --quiet --host=127.0.0.1 --username=banc --dbname=banc
  docker run -d --name "$(service dumps)" --network none --entrypoint banc-postgres-backup \
    -v "$(service backups):/var/lib/banc-backups" -v "$(service socket):/var/run/postgresql" \
    "$postgres_image" --loop >/dev/null
  wait_for 60 "no backup of the library" docker exec "$(service dumps)" banc-postgres-backup --check
}
# Through the network and with the password, like a workstation.
library() {
  docker exec -e PGPASSWORD="$password" "$(service postgres)" \
    psql -X -q -A -t -v ON_ERROR_STOP=1 -h banc-postgres -d banc -U banc "$@"
}

json='Content-Type: application/json'
sign_in() {
  cookie=$(curl -fsS -D - -o /dev/null -H "$json" "$api/admin/$1" -d "$2" |
    sed -n 's/^[Ss]et-[Cc]ookie: \(banc_session=[^;]*\).*/\1/p')
  [ -n "$cookie" ] || fail "no admin session"
}
admin() {
  path=$1
  shift
  curl -fsS -H "$json" -H "Cookie: $cookie" "$@" "$api/admin/$path"
}
invite() {
  admin invites -d "{\"user_name\":\"$1\",\"person_role\":\"editor\",\"machine_role\":\"$1\"}" |
    sed -n 's/.*"link":"\([^"]*\)".*/\1/p'
}
join_team() {
  docker run -d --name "$1" --network "$net" -v "$1:/var/lib/banc" \
    -v "$work/root.crt:/root.crt:ro" -e SSL_CERT_FILE=/root.crt -e BANC_NAME="$1" -e BANC_INVITE="$(invite "$2")" \
    "$depot_image" >/dev/null
  wait_for 60 "$1 does not join" connected "$1"
}
connected() {
  docker exec "$1" banc-agent status | grep -q '"connection": "connected"'
}
# Asks for a backup, and waits for the depot to confirm one that holds the
# library.
back_up() {
  wait_for 60 "no backup on request" admin backups -X POST
  wait_for 60 "the depot confirms no backup" backed_up
}
backed_up() {
  admin backups | grep '"busy":false' | grep '"alert":null' | grep -q '"state":"included"'
}

# ------------------------------------------------------------ a team at work

docker network create "$net" >/dev/null
start_server
start_library
docker run -d --name "$caddy" --network "$net" --network-alias banc.test caddy:2-alpine \
  caddy reverse-proxy --from https://banc.test --to banc-server:8080 --internal-certs >/dev/null
root=/data/caddy/pki/authorities/local/root.crt
wait_for 30 "Caddy has no certificate" docker exec "$caddy" test -s "$root"
docker exec "$caddy" cat "$root" >"$work/root.crt"
chmod 644 "$work/root.crt"

token=$(docker exec "$(service server)" cat /var/lib/banc/setup-token)
sign_in setup "{\"token\":\"$token\",\"name\":\"smoke\",\"password\":\"correct horse battery\"}"
# The key of packaging/depot/smoke-test.sh: 32 bytes 38. Its recovery code is
# the only thing of the admin that the restore needs.
admin admin-key -X PUT -o /dev/null \
  -d '{"public_key":"9109db55f79797a396462fb895c2adcea7e8683c2f3056c07a5475155537b73e","signature":"8bfc37dbec608e6c112c5f3d9493a11a3a7b7e2f23e5aea248dab6f8b5a07aee30442b186fd91eb3d2f6248b76ac51110ec32bbe0f76d6455e588bb1bc672a03"}' ||
  fail "admin key refused"
code=4RK2C-9H64R-K2C9H-64RK2-C9H64-RK2C9-H64RK-2C9H6-4RK2C-9H64R-K0NCR

admin backups | grep -q '"alert":"no_depot"' || fail "no warning without a depot"
join_team "$depot" depot
join_team "$station" workstation
docker exec "$station" sh -c 'head -c 3000000 /dev/urandom >/tmp/clip.mov'
hash=$(docker exec "$station" banc-agent publish /tmp/clip.mov)
stored() {
  docker exec "$depot" sh -c "test -s /var/lib/banc/identities/*/store/data/$hash"
}
wait_for 60 "the file does not reach the depot" stored

password=$(docker exec "$(service postgres)" cat /var/lib/banc-postgres/password)
library -c "CREATE TABLE project (name text); INSERT INTO project VALUES ('episode 1');"
docker exec "$(service dumps)" banc-postgres-backup >/dev/null
back_up
old_id=$(curl -fsS "$api/info" | sed -n 's/.*"endpoint_id":"\([^"]*\)".*/\1/p')
[ -z "$(docker exec "$(service server)" sh -c 'ls /var/lib/banc/backup')" ] ||
  fail "the server keeps a backup that the depot has"

# ----------------------------------------------------- the server is lost

secret_key=$(docker exec "$(service server)" cat /var/lib/banc/server.key)
lose_server
turn=new

# 1. The backup leaves the depot: nobody can read it there.
docker exec "$depot" banc-latest-backup --list | grep -q '^20.*\.backup$' || fail "no list of the backups"
docker exec "$depot" banc-latest-backup >"$work/banc.backup"
for text in "$secret_key" "$password" 'SQLite format' PGDMP; do
  if grep -aFq "$text" "$work/banc.backup"; then fail "the backup can be read without the key"; fi
done

# 2. The admin opens it on a workstation, here without any network.
chmod 777 "$work"
open_backup() {
  echo "$1" | docker run --rm -i --network none --user "$(id -u):$(id -g)" -v "$work:/work" \
    --entrypoint banc-agent "$depot_image" backup open "/work/$2" /work/opened
}
if open_backup "$(echo "$code" | tr 0-9 1-90)" banc.backup 2>/dev/null; then
  fail "a wrong recovery code opens the backup"
fi
head -c "$(($(wc -c <"$work/banc.backup") - 1000))" "$work/banc.backup" >"$work/cut.backup"
if open_backup "$code" cut.backup 2>/dev/null; then fail "a cut backup is accepted"; fi
[ ! -e "$work/opened" ] || fail "a refused backup leaves files"
open_backup "$code" banc.backup

# 3. A new server, given that file.
start_server
if head -c 5000 "$work/opened/server.restore" |
  docker exec -i "$(service server)" banc-restore 2>/dev/null; then
  fail "half a backup is accepted"
fi
docker exec -i "$(service server)" banc-restore <"$work/opened/server.restore"
docker restart --time 15 "$(service server)" >/dev/null
answers
[ "$(curl -fsS "$api/info" | sed -n 's/.*"endpoint_id":"\([^"]*\)".*/\1/p')" = "$old_id" ] ||
  fail "the new server has another identity"

# 4. The shared library, with the password the workstations know.
start_library
docker exec -i "$(service postgres)" banc-postgres-password <"$work/opened/library.password"
docker exec -i "$(service dumps)" banc-postgres-restore - <"$work/opened/library.backup"
[ "$(library -c 'SELECT name FROM project')" = "episode 1" ] || fail "the library is not restored"

# ---------------------------------------------------- the team works again

sign_in login '{"name":"smoke","password":"correct horse battery"}'
# Asked to the server: the agents take a while to see that the old one is gone.
online() {
  [ "$(admin machines | grep -o '"online":true' | wc -l)" = 2 ]
}
wait_for 120 "the depot and the workstation do not come back" online
docker rm -f -v "$station" >/dev/null
docker volume rm "$station" >/dev/null
join_team "$station" workstation
docker exec "$station" banc-agent fetch "$hash" /tmp/copy.mov || fail "the depot does not give its files"
docker exec "$(service dumps)" banc-postgres-backup >/dev/null
back_up
[ "$(docker exec "$depot" banc-latest-backup --list | wc -l)" -ge 2 ] ||
  fail "the new server is not backed up"

echo "restore: all checks passed"

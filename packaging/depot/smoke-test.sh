#!/bin/sh
# Starts a server and a depot in containers, publishes a file from a third one
# and finds it in the depot. Needs Docker, no fixed port.
# Usage: smoke-test.sh [server image] [depot image]
set -eu

here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
server_image="${1:-banc-server:latest}"
depot_image="${2:-banc-server:depot}"

net=banc-depot-smoke
server=$net-server
caddy=$net-caddy
source=$net-source
other=$net-other
work=$(mktemp -d)
compose="docker compose -p $net -f $here/compose.yaml -f $work/override.yaml"

cleanup() {
  status=$?
  if [ "$status" != 0 ]; then
    $compose logs --no-color --tail 40 >&2 || true
    for name in "$server" "$source" "$other"; do
      docker logs --tail 15 "$name" >&2 || true
    done
  fi
  $compose down -v --timeout 5 >/dev/null 2>&1 || true
  docker rm -f -v "$server" "$caddy" "$source" "$other" >/dev/null 2>&1 || true
  docker volume rm "$source" "$other" >/dev/null 2>&1 || true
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

# ------------------------------------------------- the server, behind HTTPS

docker network create "$net" >/dev/null
# Its own address, for the direct iroh connections.
docker run -d --name "$server" --network "$net" -p 127.0.0.1::8080 -e BANC_DOMAIN=banc.test \
  --entrypoint sh "$server_image" \
  -c 'BANC_ADDRESS_DISCOVERY=off BANC_PUBLIC_IP=$(hostname -i) exec banc-entrypoint' >/dev/null
docker run -d --name "$caddy" --network "$net" --network-alias banc.test caddy:2-alpine \
  caddy reverse-proxy --from https://banc.test --to "$server:8080" --internal-certs >/dev/null
api="http://$(docker port "$server" 8080/tcp | head -n 1)/api/v1"
wait_for 60 "the server does not answer" curl -fsS --max-time 5 "$api/info"
root=/data/caddy/pki/authorities/local/root.crt
wait_for 30 "Caddy has no certificate" docker exec "$caddy" test -s "$root"
docker exec "$caddy" cat "$root" >"$work/root.crt"
chmod 644 "$work/root.crt"

# The admin, and the public half of a key that only exists for this test, with
# its signature: `AdminKeyRegistration::signed`, secret key of 32 bytes 38.
token=$(docker exec "$server" cat /var/lib/banc/setup-token)
json='Content-Type: application/json'
cookie=$(curl -fsS -D - -o /dev/null -H "$json" "$api/admin/setup" \
  -d "{\"token\":\"$token\",\"name\":\"smoke\",\"password\":\"correct horse battery\"}" |
  sed -n 's/^[Ss]et-[Cc]ookie: \(banc_session=[^;]*\).*/\1/p')
[ -n "$cookie" ] || fail "no admin session"
curl -fsS -o /dev/null -X PUT -H "$json" -H "Cookie: $cookie" "$api/admin/admin-key" \
  -d '{"public_key":"9109db55f79797a396462fb895c2adcea7e8683c2f3056c07a5475155537b73e","signature":"8bfc37dbec608e6c112c5f3d9493a11a3a7b7e2f23e5aea248dab6f8b5a07aee30442b186fd91eb3d2f6248b76ac51110ec32bbe0f76d6455e588bb1bc672a03"}' || fail "admin key refused"

invite() {
  curl -fsS -H "$json" -H "Cookie: $cookie" "$api/admin/invites" \
    -d "{\"user_name\":\"$1\",\"person_role\":\"editor\",\"machine_role\":\"$1\"}" |
    sed -n 's/.*"link":"\([^"]*\)".*/\1/p'
}
machines() {
  curl -fsS -H "Cookie: $cookie" "$api/admin/machines"
}

# -------------------------------------------------------------- the machines

link=$(invite depot)
[ -n "$link" ] || fail "no invitation"
cat >"$work/override.yaml" <<YAML
services:
  depot:
    image: "$depot_image"
    pull_policy: never
    environment:
      BANC_INVITE: "$link"
      SSL_CERT_FILE: /root.crt
    volumes:
      - "$work/root.crt:/root.crt:ro"
networks:
  default:
    name: $net
    external: true
YAML

docker run --rm --entrypoint test "$depot_image" -s /etc/ssl/certs/ca-certificates.crt ||
  fail "the image has no certificate authorities"
docker run --rm --entrypoint find "$depot_image" /var/lib/banc -mindepth 1 | grep -q . &&
  fail "the image contains a state"

depot() {
  $compose exec -T depot "$@"
}
connected() {
  "$@" banc-agent status | grep -q '"connection": "connected"'
}
$compose up -d
wait_for 60 "the depot does not join" connected depot
depot banc-agent status | grep -q '"machine_role": "depot"' || fail "joined with another role"

managed() {
  curl -fsS -H "Cookie: $cookie" "$api/admin/depot-updates" | grep -q '"managed":true'
}
wait_for 30 "the supervisor does not report to the admin" managed
[ "$(curl -s -o /dev/null -w '%{http_code}' -H "$json" -d '{"machines":[1],"target":"1.0.0"}' "$api/admin/depot-updates")" = 401 ] ||
  fail "a visitor could request an update"

# A workstation is the same agent with another invitation.
# start <name> <invitation> [option of docker run...]
start() {
  name=$1
  link_of=$2
  shift 2
  docker run -d --name "$name" --network "$net" -v "$work/root.crt:/root.crt:ro" \
    -e SSL_CERT_FILE=/root.crt -e BANC_NAME="$name" -e BANC_INVITE="$link_of" "$@" \
    "$depot_image" >/dev/null
}
station() {
  start "$1" "${2:-$(invite workstation)}" -v "$1:/var/lib/banc"
  wait_for 60 "$1 does not join" connected docker exec "$1"
}
# Without a storage, an update would lose the depot: it does not join, and the
# invitation still works afterwards.
unused=$(invite workstation)
start "$source" "$unused"
refused() {
  docker logs "$source" 2>&1 | grep -q 'NOT joining'
}
wait_for 30 "a volume without a name is accepted" refused
docker exec "$source" test ! -e /var/lib/banc/agent.json || fail "joined without a storage"
docker rm -f -v "$source" >/dev/null
station "$source" "$unused"
docker logs "$source" 2>&1 | grep -q 'NOT as a depot' || fail "no warning about the wrong role"

# -------------------------------------------------------- a normal, closed box

[ "$(depot id -u)" = 10001 ] || fail "the depot runs as root"
id=$($compose ps -q depot)
[ -z "$(docker port "$id")" ] || fail "the depot has an open port"
depot cat /proc/1/environ | tr '\0' '\n' | grep -q '^BANC_' &&
  fail "the invitation stays in the agent's environment"
[ "$(depot stat -c %a /var/lib/banc/secrets/machine-key)" = 600 ] ||
  fail "the machine key has other rights than expected"
secret=$(echo "$link" | sed 's/.*[?&]k=\([^&]*\).*/\1/')
$compose logs --no-color 2>&1 | grep -Fq "$secret" && fail "the invitation is in the logs"
depot grep -rFq "$secret" /var/lib/banc/logs && fail "the invitation is in the log files"
# The local workstation command cannot bypass the admin queue.
update=$(depot banc-agent update || true)
echo "$update" | grep -q updates_unavailable || fail "the depot can update itself: $update"

# ------------------------------------------------------ a file, to the depot

docker exec "$source" sh -c 'head -c 5000000 /dev/urandom >/tmp/clip.mov'
hash=$(docker exec "$source" banc-agent publish /tmp/clip.mov)
sum=$(docker exec "$source" sha256sum </dev/null /tmp/clip.mov | cut -d' ' -f1)
stored() {
  depot sh -c "sha256sum /var/lib/banc/identities/*/store/data/$hash" | grep -q "^$sum "
}
wait_for 60 "the file does not reach the depot" stored

# ------------------------------------------- a new container, the same depot

identity() {
  depot sh -c 'ls /var/lib/banc/identities; sha256sum /var/lib/banc/secrets/machine-key'
}
before=$(identity)
$compose stop --timeout 8
[ "$(docker inspect -f '{{.State.ExitCode}}' "$id")" = 0 ] || fail "the depot does not stop cleanly"
$compose up -d --force-recreate
[ "$($compose ps -q depot)" != "$id" ] || fail "the container was not replaced"
wait_for 60 "the new container does not connect" connected depot
[ "$(identity)" = "$before" ] || fail "the depot has another identity"
$compose logs --no-color 2>&1 | grep -q 'BANC_INVITE is ignored' || fail "the used invitation is not ignored"
[ "$(machines | grep -o '"machine_role":"depot"\|"role":"depot"' | wc -l)" = 1 ] ||
  fail "the depot enrolled again: $(machines)"

# Only the depot is left to give the file.
docker rm -f -v "$source" >/dev/null
station "$other"
docker exec "$other" banc-agent fetch "$hash" /tmp/copy.mov || fail "the depot does not give the file"
[ "$(docker exec "$other" sha256sum /tmp/copy.mov | cut -d' ' -f1)" = "$sum" ] ||
  fail "the depot gave another content"

echo "depot image: all checks passed"

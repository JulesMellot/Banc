#!/bin/sh
# Starts the Compose setup on this machine and checks what a VPS would serve.
# Needs Docker, and ports 80 and 443 free. Usage: smoke-test.sh [image]
set -eu

here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
export BANC_IMAGE="${1:-banc-server:latest}"
export BANC_DOMAIN=localhost
export BANC_PUBLIC_IP=127.0.0.1
compose="docker compose -p banc-smoke -f $here/compose.yaml"

alone=banc-smoke-alone

cleanup() {
  $compose logs --no-color --tail 40 >&2 || true
  $compose down -v --timeout 10 >/dev/null 2>&1 || true
  docker rm -f "$alone" >/dev/null 2>&1 || true
}
trap cleanup EXIT

fail() {
  echo "FAILED: $1" >&2
  exit 1
}

info() {
  curl -fsSk --max-time 5 https://localhost/api/v1/info
}

wait_for_info() {
  tries=0
  until info >/dev/null 2>&1; do
    tries=$((tries + 1))
    [ "$tries" -lt 60 ] || fail "the API does not answer through Caddy"
    sleep 1
  done
}

$compose up -d --wait --wait-timeout 90 banc-server
$compose up -d caddy
wait_for_info

first=$(info)
echo "$first" | grep -q '"setup_required":true' || fail "first start: $first"
echo "$first" | grep -q '"relay_url":"https://localhost"' || fail "relay URL: $first"
echo "$first" | grep -q '127.0.0.1:443' || fail "public address: $first"

curl -fsSk --max-time 5 https://localhost/ | grep -qi '<!doctype html' ||
  fail "the web admin is not served"
status=$(curl -sk --max-time 5 -o /dev/null -w '%{http_code}' https://localhost/generate_204)
[ "$status" = 204 ] || fail "the relay answers $status on /generate_204"
alt=$(curl -skI --max-time 5 https://localhost/ | grep -i '^alt-svc' || true)
[ -z "$alt" ] || fail "Caddy announces HTTP/3, which belongs to iroh: $alt"

[ "$($compose exec -T banc-server id -u)" = 10001 ] || fail "the server runs as root"
$compose exec -T banc-server test -s /var/lib/banc/setup-token ||
  fail "no setup token written"

report=$($compose exec -T banc-server banc-server --config /run/banc/banc-server.toml --diagnostics)
echo "$report" | grep -q '"code":"started"' || fail "server startup missing from diagnostics"
if [ -n "${GITHUB_SHA:-}" ]; then
  echo "$report" | grep -Fq "\"server_revision\":\"$GITHUB_SHA\"" || fail "wrong server revision"
fi
status=$(curl -sk --max-time 5 -o /dev/null -w '%{http_code}' https://localhost/api/v1/admin/diagnostics)
[ "$status" = 401 ] || fail "unauthenticated diagnostics request answered $status"

# The server keeps its identity when the container is replaced.
$compose up -d --force-recreate --wait --wait-timeout 90 banc-server
wait_for_info
key() { sed -n 's/.*"endpoint_id":"\([^"]*\)".*/\1/p'; }
[ "$(echo "$first" | key)" = "$(info | key)" ] || fail "the server key changed on restart"

# Behind a hosting platform: the image alone, one HTTP port, no setting.
docker compose -f "$here/../../docker-compose.yml" config -q
docker run -d --name "$alone" --read-only --tmpfs /run/banc:uid=10001,gid=10001,mode=0700 \
  -v /var/lib/banc -p 127.0.0.1:18080:8080 "$BANC_IMAGE" >/dev/null
tries=0
until [ "$(docker inspect -f '{{.State.Health.Status}}' "$alone")" = healthy ]; do
  tries=$((tries + 1))
  [ "$tries" -lt 60 ] || fail "the image alone never becomes healthy"
  sleep 1
done
status=$(curl -s --max-time 5 -o /dev/null -w '%{http_code}' http://127.0.0.1:18080/generate_204)
[ "$status" = 204 ] || fail "the HTTP port answers $status on /generate_204"

# The first admin, through the platform's HTTPS proxy, teaches it its address.
token=$(docker exec "$alone" cat /var/lib/banc/setup-token)
curl -fsS --max-time 20 -o /dev/null -H 'Content-Type: application/json' \
  -H 'X-Forwarded-Host: banc.example.com' -H 'X-Forwarded-Proto: https' \
  -d "{\"token\":\"$token\",\"name\":\"smoke\",\"password\":\"correct horse battery\"}" \
  http://127.0.0.1:18080/api/v1/admin/setup || fail "first admin refused"
alone_info=$(curl -fsS --max-time 5 http://127.0.0.1:18080/api/v1/info)
echo "$alone_info" | grep -q '"relay_url":"https://banc.example.com"' ||
  fail "address not learned: $alone_info"

# A forgotten password: the new one logs in, the old one no longer does.
login() {
  curl -s --max-time 20 -o /dev/null -w '%{http_code}' -H 'Content-Type: application/json' \
    -d "{\"name\":\"smoke\",\"password\":\"$1\"}" http://127.0.0.1:18080/api/v1/admin/login
}
password=$(docker exec "$alone" banc-reset-password | sed -n 's/^New password: //p')
[ "$(login "$password")" = 200 ] || fail "the reset password is refused"
[ "$(login "correct horse battery")" = 401 ] || fail "the forgotten password still works"

echo "server image: all checks passed"

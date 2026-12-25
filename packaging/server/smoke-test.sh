#!/bin/sh
# Starts the Compose setup on this machine and checks what a VPS would serve.
# Needs Docker, and ports 80 and 443 of 127.0.0.1 free.
# Usage: smoke-test.sh [server image] [PostgreSQL image]
set -eu

here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
export BANC_IMAGE="${1:-banc-server:latest}"
export BANC_POSTGRES_IMAGE="${2:-banc-server:postgres}"
export BANC_DOMAIN=localhost
export BANC_PUBLIC_IP=127.0.0.1
# Nobody outside is asked anything during a test.
export BANC_ADDRESS_DISCOVERY=off

# Caddy on 127.0.0.1 only: some of GitHub's machines have a program that
# listens on 127.0.0.2:443, and Docker then refuses 0.0.0.0:443.
loopback=$(mktemp)
cat >"$loopback" <<YAML
services:
  caddy:
    ports: !override
      - "127.0.0.1:80:80/tcp"
      - "127.0.0.1:443:443/tcp"
YAML
compose="docker compose -p banc-smoke -f $here/compose.yaml -f $loopback"

alone=banc-smoke-alone

# The platforms' file, with the images under test instead of the published ones.
platform_images=$(mktemp)
terminal=$(mktemp)
cat >"$platform_images" <<YAML
services:
  banc: { image: "$BANC_IMAGE" }
  banc-postgres: { image: "$BANC_POSTGRES_IMAGE" }
  banc-postgres-backup: { image: "$BANC_POSTGRES_IMAGE" }
YAML
platform="docker compose -p banc-smoke-platform --project-directory $here/../..
  -f $here/../../docker-compose.yml -f $platform_images"

cleanup() {
  export COMPOSE_PROFILES=collaboration
  $compose logs --no-color --tail 40 >&2 || true
  $compose down -v --timeout 10 >/dev/null 2>&1 || true
  $platform down -v --timeout 10 >/dev/null 2>&1 || true
  docker rm -f -v "$alone" >/dev/null 2>&1 || true
  rm -f "$platform_images" "$loopback" "$terminal"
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

# The shared library is off until asked for, and turning it on leaves the
# server's container alone.
only_the_server() {
  [ "$($1 ps --all --services | grep -c postgres)" = 0 ] || fail "PostgreSQL runs without being asked for"
}
only_the_server "$compose"
server=$($compose ps -q banc-server)
# Asked to the running server: did it notice the library by itself?
library_offered() {
  $1 exec -T "$2" banc-server --config /run/banc/banc-server.toml --diagnostics |
    grep -q '"code":"library_available"'
}
if library_offered "$compose" banc-server; then fail "a library is offered without PostgreSQL"; fi
export COMPOSE_PROFILES=collaboration
$compose up -d --wait --wait-timeout 90 banc-server banc-postgres
$compose up -d banc-postgres-backup
[ "$($compose ps -q banc-server)" = "$server" ] || fail "turning PostgreSQL on replaced the server"

# Can `docker run` with these options reach the database of a setup?
reaches() {
  setup=$1
  shift
  address=$(docker inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}' \
    "$($setup ps -q banc-postgres)")
  docker run --rm --entrypoint pg_isready "$@" "$BANC_POSTGRES_IMAGE" -q -t 3 -h "$address"
}
unreachable_from_outside() {
  [ -z "$(docker port "$($1 ps -q banc-postgres)")" ] || fail "PostgreSQL has a published port"
  if reaches "$1" --network bridge; then
    fail "PostgreSQL answers a container of another network"
  fi
}
server_reaches_postgres() {
  $1 exec -T "$2" bash -c 'exec 3<>/dev/tcp/banc-postgres/5432' ||
    fail "the server cannot reach PostgreSQL"
}
server_reaches_postgres "$compose" banc-server
wait_for_library() {
  tries=0
  until library_offered "$1" "$2"; do
    tries=$((tries + 1))
    [ "$tries" -lt 30 ] || fail "the running server does not notice the library"
    sleep 1
  done
}
wait_for_library "$compose" banc-server
reaches "$compose" --network banc-smoke_library || fail "PostgreSQL does not answer on its own network"
unreachable_from_outside "$compose"
if reaches "$compose" --network "container:$($compose ps -q caddy)"; then
  fail "PostgreSQL answers Caddy, which faces the Internet"
fi

# One account, one database, never Resolve's default password.
library_password=$($compose exec -T banc-postgres cat /var/lib/banc-postgres/password)
[ "${#library_password}" -ge 32 ] || fail "no password generated for the shared library"
# The server's account reads it, another one does not, and nobody writes there.
secret=/var/lib/banc-postgres
[ "$($compose exec -T banc-server cat $secret/password)" = "$library_password" ] ||
  fail "the server cannot read the library's password"
[ "$($compose exec -T banc-server stat -c '%a %g' $secret $secret/password | tr '\n' ' ')" = "2750 10001 640 10001 " ] ||
  fail "the password of the library has other rights than expected"
if $compose exec -T --user 12345:12345 banc-server cat $secret/password 2>/dev/null; then
  fail "any account can read the library's password"
fi
dumps=/var/lib/banc-backups
[ "$($compose exec -T banc-server stat -c '%a %g' $dumps)" = "2750 10001" ] ||
  fail "the backups of the library have other rights than expected"
if $compose exec -T banc-server touch $dumps/new 2>/dev/null; then
  fail "the server can write in the backups of the library"
fi
if $compose exec -T banc-server touch $secret/new 2>/dev/null; then
  fail "the server can write next to the library's password"
fi
if $compose logs --no-color | grep -Fq "$library_password"; then
  fail "the library's password is in the logs"
fi
# Through the network, like the server: the socket is the superuser's.
library() {
  $compose exec -T -e PGPASSWORD="$library_password" banc-postgres \
    psql -X -q -A -t -v ON_ERROR_STOP=1 -h banc-postgres -d banc -U banc "$@"
}
library -c 'SELECT 1' >/dev/null || fail "the generated password is refused"
if library -d postgres -U postgres -c 'SELECT 1' 2>/dev/null; then
  fail "the superuser can connect from the network"
fi
if (library_password=DaVinci && library -c 'SELECT 1') 2>/dev/null; then
  fail "Resolve's default password is accepted"
fi

# The first backup is made at once, without waiting an hour.
backups() {
  $compose exec -T banc-postgres-backup sh -c 'ls /var/lib/banc-backups'
}
tries=0
until $compose exec -T banc-postgres-backup banc-postgres-backup --check; do
  tries=$((tries + 1))
  [ "$tries" -lt 30 ] || fail "no backup after the first start"
  sleep 1
done

# The server reads them, even in a volume made before it did.
readable() {
  $1 exec -T "$2" sh -c 'cat /var/lib/banc-backups/*Z.backup | head -c 5' 2>/dev/null | grep -q PGDMP
}
readable "$compose" banc-server || fail "the server cannot read the backups of the library"
$compose exec -T banc-postgres-backup sh -c \
  'cd /var/lib/banc-backups && chgrp -R postgres . && chmod 0600 -- *.backup && chmod 0700 .'
if readable "$compose" banc-server; then fail "the old rights are not set up"; fi
$compose restart banc-postgres-backup
tries=0
until readable "$compose" banc-server; do
  tries=$((tries + 1))
  [ "$tries" -lt 30 ] || fail "an old volume stays closed to the server"
  sleep 1
done

# The server asks for a backup without waiting an hour, and can do no more: the
# other container only reads the request.
request=/var/lib/banc-backup-requests/library
$compose exec -T banc-server sh -c "echo now >$request" || fail "the server cannot ask for a backup"
if $compose exec -T banc-postgres-backup touch $request 2>/dev/null; then
  fail "PostgreSQL's container can write a request"
fi
tries=0
until backups | grep -q 'Z-before-switchover\.backup$'; do
  tries=$((tries + 1))
  [ "$tries" -lt 60 ] || fail "no backup when the server asks for one"
  sleep 1
done
# Under both names, and a request is answered once.
asked=$(backups | grep 'before-switchover' | sed 's/-before-switchover//')
backups | grep -qx "$asked" || fail "the backup asked for is not among the hourly ones"
$compose restart banc-postgres-backup
sleep 15
[ "$(backups | grep -c 'before-switchover')" = 1 ] || fail "a request is answered twice"

# A backup restored into an empty database: the data volume is lost, the
# password stays.
library -c "CREATE TABLE project (name text); INSERT INTO project VALUES ('episode 1');"
$compose exec -T banc-postgres-backup banc-postgres-backup
saved=$(backups | tail -n 1)
$compose rm --stop --force banc-postgres
docker volume rm banc-smoke_banc-postgres-data >/dev/null
$compose up -d --wait --wait-timeout 90 banc-postgres
[ "$(library -c "SELECT to_regclass('project') IS NULL")" = t ] || fail "the database is not empty"
$compose exec -T banc-postgres-backup banc-postgres-restore "$saved"
projects() { library -c 'SELECT string_agg(name, $$, $$ ORDER BY name) FROM project'; }
[ "$(projects)" = "episode 1" ] || fail "the backup is not restored"
library -c "INSERT INTO project VALUES ('episode 2')" || fail "the restored library is read-only"

# A damaged backup changes nothing. A good one replaces the library, whose
# last state is saved first.
$compose exec -T banc-postgres-backup sh -c \
  "head -c 900 /var/lib/banc-backups/$saved >/tmp/damaged.backup"
if $compose exec -T banc-postgres-backup banc-postgres-restore /tmp/damaged.backup; then
  fail "a damaged backup is accepted"
fi
[ "$(projects)" = "episode 1, episode 2" ] || fail "a failed restore changed the library"
$compose exec -T banc-postgres-backup banc-postgres-restore "$saved"
[ "$(projects)" = "episode 1" ] || fail "the library is not replaced"
$compose exec -T banc-postgres-backup banc-postgres-restore \
  "$(backups | grep before-restore | tail -n 1)"
[ "$(projects)" = "episode 1, episode 2" ] || fail "the state before the restore is lost"

# Retention, on empty files: 30 days of 24 backups.
$compose run --rm -T --no-deps --entrypoint bash banc-postgres-backup -euc '
  mkdir /tmp/old && cd /tmp/old
  for day in $(seq -w 1 30); do
    for hour in $(seq -w 0 23); do echo "202001${day}T${hour}0000Z.backup"; done
  done | xargs touch
  mv /tmp/old/* /var/lib/banc-backups/'
$compose exec -T banc-postgres-backup banc-postgres-backup >/dev/null
backups | grep -q 'before-switchover' || fail "the backup before the change of version is gone"
kept=$(backups | grep -c 'Z\.backup$')
# The latest 24, then the last one of 12 more days: the days of those 24,
# today and one in 2020, count among the 14. One less if midnight just passed.
[ "$kept" = 36 ] || [ "$kept" = 35 ] || fail "$kept backups kept"

# A lost password is replaced, and the library is still there.
$compose exec -T banc-postgres rm /var/lib/banc-postgres/password
$compose restart banc-postgres
$compose up -d --wait --wait-timeout 90 banc-postgres
old_password=$library_password
library_password=$($compose exec -T banc-postgres cat /var/lib/banc-postgres/password)
[ "$library_password" != "$old_password" ] || fail "the password is not generated again"
[ "$(projects)" = "episode 1, episode 2" ] || fail "the new password does not open the library"
[ "$($compose exec -T banc-server cat $secret/password)" = "$library_password" ] ||
  fail "the server does not see the new password"
[ "$($compose ps -q banc-server)" = "$server" ] || fail "the server was replaced"

# On a hosting platform: an installed server, updated, then the library.
unset COMPOSE_PROFILES
$platform up -d --wait --wait-timeout 90
only_the_server "$platform"
server=$($platform ps -q banc)
export COMPOSE_PROFILES=collaboration
$platform up -d
$platform up -d --wait --wait-timeout 90 banc banc-postgres
[ "$($platform ps -q banc)" = "$server" ] || fail "turning PostgreSQL on replaced the platform's server"
server_reaches_postgres "$platform" banc
wait_for_library "$platform" banc
$platform exec -T banc test -r $secret/password || fail "the platform's server cannot read the password"
unreachable_from_outside "$platform"
unset COMPOSE_PROFILES
# Coolify pulls the image of every service: off, there is only the server's.
[ "$(docker compose -f "$here/../../docker-compose.yml" --profile collaboration config --images | sort -u | wc -l)" = 1 ] ||
  fail "a server without the shared library would download PostgreSQL"

# Behind a hosting platform: the image alone, one HTTP port, no setting.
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

# One that a person chooses, typed twice in a terminal, which `script` gives.
shown() {
  tries=0
  until grep -q "$1" "$terminal"; do
    tries=$((tries + 1))
    [ "$tries" -lt 100 ] || return 1
    sleep 0.2
  done
}
choose() {
  : >"$terminal"
  {
    shown "New password for smoke" && echo "$1"
    shown "same password again" && echo "$2"
    shown "$3"
  } | docker exec -i "$alone" script -qec "banc-reset-password --choose smoke" /dev/null \
    >"$terminal" 2>&1
}
if docker exec -i "$alone" banc-reset-password --choose </dev/null 2>"$terminal"; then
  fail "a password is chosen without a terminal"
fi
grep -q "needs a terminal" "$terminal" || fail "no word about the terminal: $(cat "$terminal")"
if docker exec "$alone" banc-reset-password --choose smoke "in the arguments" 2>/dev/null; then
  fail "a password is taken from the command line"
fi
if choose "chosen in a terminal" "chosen in a terminaL" "nothing was changed"; then
  fail "two different passwords are accepted"
fi
[ "$(login "$password")" = 200 ] || fail "a refused choice changed the password"
choose "chosen in a terminal" "chosen in a terminal" "two-step sign-in is off" ||
  fail "the chosen password is refused: $(cat "$terminal")"
if grep -q "chosen in a" "$terminal"; then fail "the password typed is shown"; fi
[ "$(login "chosen in a terminal")" = 200 ] || fail "the chosen password does not sign in"
[ "$(login "$password")" = 401 ] || fail "the password before the chosen one still works"
if docker logs "$alone" 2>&1 | grep -q "chosen in a"; then fail "the password is in the logs"; fi

echo "server and PostgreSQL images: all checks passed"

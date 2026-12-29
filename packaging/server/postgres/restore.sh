#!/bin/bash
# Replaces the shared library with one of its backups.
#
#   banc-postgres-restore           lists the backups
#   banc-postgres-restore latest    restores the last hourly one
#   banc-postgres-restore <name>    restores that one, or a file by its path
#   banc-postgres-restore -         restores the one given on standard input
#
# The backup is loaded next to the library, which stays in use meanwhile and
# is untouched if anything fails. Then every connection is closed, the library
# is backed up one last time, and the two are swapped.
set -euo pipefail

dir=/var/lib/banc-backups
export PGHOST=/var/run/postgresql PGUSER=postgres PGDATABASE=postgres

if [ "$#" -eq 0 ]; then
  ls -lh --time-style=long-iso "$dir"
  exit 0
fi

case "$1" in
  -)
    # On the volume: /tmp is in memory.
    file="$dir/received-$$.partial"
    trap 'rm -f -- "$file"' EXIT
    cat >"$file"
    ;;
  latest) file=$(find "$dir" -maxdepth 1 -name '*Z.backup' | sort | tail -n 1) ;;
  */*) file=$1 ;;
  *) file="$dir/$1" ;;
esac
if [ ! -f "$file" ]; then
  echo "no such backup: $1" >&2
  exit 1
fi

sql() {
  psql --no-psqlrc --quiet --set ON_ERROR_STOP=1 "$@"
}

# Left by a restore that was cut short.
sql --command 'SET client_min_messages = warning' \
  --command 'DROP DATABASE IF EXISTS banc_restoring WITH (FORCE)' \
  --command 'DROP DATABASE IF EXISTS banc_replaced WITH (FORCE)'

echo "loading $(basename "$file")"
sql --command 'CREATE DATABASE banc_restoring OWNER banc TEMPLATE template0'
if ! pg_restore --dbname=banc_restoring --exit-on-error --single-transaction \
  --no-owner --no-privileges --role=banc "$file"; then
  sql --command 'DROP DATABASE banc_restoring WITH (FORCE)'
  echo "the backup cannot be restored, the library is unchanged" >&2
  exit 1
fi

# Workstations reconnect by themselves: keep them out until the swap is done.
trap 'sql --command "ALTER ROLE banc LOGIN"; rm -f -- "$dir/received-$$.partial"' EXIT
trap 'exit 1' HUP INT TERM
close_connections() {
  sql --output=/dev/null --command \
    "SELECT pg_terminate_backend(pid, 10000) FROM pg_stat_activity WHERE datname = 'banc'"
}
sql --command 'ALTER ROLE banc NOLOGIN'
close_connections
banc-postgres-backup --before-restore
close_connections
sql <<'SQL'
BEGIN;
ALTER DATABASE banc RENAME TO banc_replaced;
ALTER DATABASE banc_restoring RENAME TO banc;
COMMIT;
DROP DATABASE banc_replaced WITH (FORCE);
SQL
echo "restored $(basename "$file")"

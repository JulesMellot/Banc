#!/bin/bash
# Gives the shared library the password it had, so that the workstations keep
# the one they know. For a server rebuilt from a backup of the depot.
# Usage: docker exec -i <container> banc-postgres-password <library.password
set -euo pipefail
umask 027

password_file=/var/lib/banc-postgres/password
export PGHOST=/var/run/postgresql PGUSER=postgres PGDATABASE=postgres

read -r password || true
case "$password" in
  '' | *[!0-9a-zA-Z]*)
    echo "this is not a password made by Banc, nothing changes" >&2
    exit 1
    ;;
esac

trap 'rm -f -- "$password_file.new"' EXIT
printf '%s\n' "$password" >"$password_file.new"
psql --no-psqlrc --quiet --set ON_ERROR_STOP=1 <<'SQL'
\set password `cat /var/lib/banc-postgres/password.new`
ALTER ROLE banc PASSWORD :'password';
SQL
# A cut before this line: the server offers a password that no longer opens
# the library. Run the command again.
mv "$password_file.new" "$password_file"
echo "the shared library has its former password"

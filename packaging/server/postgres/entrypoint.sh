#!/bin/bash
# Generates the password of the shared library, then starts PostgreSQL.
# The password is in its own volume, so it survives an emptied database.
set -euo pipefail
umask 027

password_file=/var/lib/banc-postgres/password
created="$PGDATA/banc-library-created"

# A first start cut short leaves files that PostgreSQL would take for a
# finished database. Set them aside and start over.
if [ -s "$PGDATA/PG_VERSION" ] && [ ! -e "$created" ]; then
  aside="$PGDATA.unfinished.$(date -u +%Y%m%dT%H%M%SZ)"
  echo "the first start did not finish, its files are moved to $aside" >&2
  mv "$PGDATA" "$aside"
fi

if [ ! -s "$password_file" ]; then
  password=$(openssl rand -hex 20)
  printf '%s\n' "$password" >"$password_file.new"
  # The database outlived its password: give it the new one.
  if [ -e "$created" ]; then
    postgres --single -D "$PGDATA" postgres \
      <<<"ALTER ROLE banc PASSWORD '$password';" >/dev/null
  fi
  mv "$password_file.new" "$password_file"
  unset password
fi

# Left by a container that was killed. Only this one uses the volume.
rm -f /var/run/postgresql/.s.PGSQL.*

# The image asks for a superuser password. Nobody needs it: see pg_hba.conf.
POSTGRES_PASSWORD=$(openssl rand -hex 20)
export POSTGRES_PASSWORD

# Beside PostgreSQL: the way by which the server gives each workstation its own
# address there (docs/server.md). PostgreSQL never waits for it, and the loop
# never ends: PostgreSQL takes the death of a child it does not know for a
# crash of its own.
while :; do
  banc-library-relay /var/lib/banc-postgres/relay.sock 127.0.0.1:5432 || true
  sleep 1
done &

# jit: compiling queries costs memory in every connection, for short queries.
exec docker-entrypoint.sh postgres \
  -c hba_file=/etc/banc-postgres/pg_hba.conf \
  -c jit=off \
  "$@"

#!/bin/bash
# Run once by the PostgreSQL image, on an empty data volume.
set -euo pipefail

psql --no-psqlrc --quiet --set ON_ERROR_STOP=1 --username postgres --dbname postgres <<'SQL'
\set password `cat /var/lib/banc-postgres/password`
CREATE ROLE banc LOGIN PASSWORD :'password';
CREATE DATABASE banc OWNER banc;
SQL
touch "$PGDATA/banc-library-created"

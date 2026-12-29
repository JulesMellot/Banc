#!/bin/bash
# Backs up the shared library, in the custom format of pg_dump (`.backup`),
# which Resolve can restore.
#
#   banc-postgres-backup                   one backup now
#   banc-postgres-backup --before-restore  the same, kept apart by the restore
#   banc-postgres-backup --before-switchover  one now, with a second name that
#                                          stays when the hourly ones go
#   banc-postgres-backup --loop            one every hour, and one each time the
#                                          server asks, until stopped
#   banc-postgres-backup --check           is the last one recent?
#
# BANC_BACKUP_KEEP_HOURLY  optional, how many of the latest backups to keep (24)
# BANC_BACKUP_KEEP_DAILY   optional, then the last one of how many days (14)
set -euo pipefail
# The server reads them, to send the latest one to the depot.
umask 027

dir=/var/lib/banc-backups
# Written by the server, which can write nothing else here. Only its date is
# looked at: this is a request for a backup, and nothing more can be asked.
request=/var/lib/banc-backup-requests/library
keep_hourly=${BANC_BACKUP_KEEP_HOURLY:-24}
keep_daily=${BANC_BACKUP_KEEP_DAILY:-14}
keep_before_restore=5
keep_before_switchover=3
every=3600
retry=300
look=10
export PGHOST=/var/run/postgresql PGUSER=postgres

for number in "$keep_hourly" "$keep_daily"; do
  case "$number" in
    '' | *[!0-9]*)
      echo "not a number of backups to keep: $number" >&2
      exit 1
      ;;
  esac
done
# The backup just made is never removed.
[ "$keep_hourly" -ge 1 ] || keep_hourly=1

# Names start with the date, in UTC: their order is the order in time.
hourly() {
  find "$dir" -maxdepth 1 -name '*Z.backup' -printf '%f\n' | sort -r
}

kept_apart() {
  find "$dir" -maxdepth 1 -name "*Z-before-$1.backup" -printf '%f\n' | sort -r
}

# Counts files rather than days on the calendar: after a month without a
# backup, the old ones are still there.
prune() {
  {
    hourly | awk -v hourly="$keep_hourly" -v daily="$keep_daily" '
      {
        day = substr($0, 1, 8)
        last_of_day = !(day in seen)
        if (last_of_day) { seen[day] = 1; days++ }
        if (NR > hourly && !(last_of_day && days <= daily)) print
      }'
    kept_apart restore | tail -n "+$((keep_before_restore + 1))"
    kept_apart switchover | tail -n "+$((keep_before_switchover + 1))"
  } | while read -r name; do
    rm -f -- "$dir/$name"
    echo "removed $name"
  done
}

backup() {
  started=$(date -u +%Y%m%dT%H%M%SZ)
  name="$started$1.backup"
  partial="$dir/$name.partial"
  trap 'rm -f -- "$partial"' EXIT
  pg_dump --format=custom --quote-all-identifiers --file="$partial" banc
  # Reads it back whole before it counts as a backup.
  pg_restore --file=/dev/null "$partial"
  sync "$partial"
  mv "$partial" "$dir/$name"
  echo "saved $name ($(stat -c %s "$dir/$name") bytes)"
  if [ -n "${2:-}" ]; then
    ln "$dir/$name" "$dir/$started$2.backup"
    echo "kept as $started$2.backup"
  fi
  prune
}

pause() {
  sleep "$1" &
  wait $!
}

# A volume made before the server read it was closed to everyone else.
share() {
  chgrp banc "$dir" && chmod 2750 "$dir"
  find "$dir" -maxdepth 1 -name '*.backup' ! -group banc \
    -exec chgrp banc {} + -exec chmod 0640 {} +
}

# Did the server ask for a backup since the newest one ($1) began? A date to
# come is a wrong clock, and would ask for ever.
requested() {
  asked=$(stat -c %Y "$request" 2>/dev/null) || return 1
  [ "$asked" -le "$(date +%s)" ] || return 1
  [ -n "$1" ] || return 0
  began=$(date -u +%s -d "${1:0:8} ${1:9:2}:${1:11:2}:${1:13:2}") || return 1
  [ "$asked" -ge "$began" ]
}

loop() {
  trap 'exit 0' TERM INT
  share || echo "the server cannot read these backups, the depot will not have them" >&2
  rm -f -- "$dir"/*.partial
  while :; do
    newest=$(hourly | sed -n 1p)
    age=$every
    if [ -n "$newest" ]; then
      age=$(($(date +%s) - $(stat -c %Y "$dir/$newest")))
    fi
    kind=()
    if requested "$newest"; then
      kind=(--before-switchover)
    elif [ "$age" -ge 0 ] && [ "$age" -lt "$every" ]; then
      left=$((every - age))
      pause $((left < look ? left : look))
      continue
    fi
    if ! "$0" "${kind[@]}"; then
      echo "backup failed, next try in $((retry / 60)) minutes" >&2
      pause "$retry"
    fi
  done
}

case "${1:-}" in
  '') backup '' ;;
  --before-restore) backup -before-restore ;;
  --before-switchover) backup '' -before-switchover ;;
  --loop) loop ;;
  --check) [ -n "$(find "$dir" -maxdepth 1 -name '*Z.backup' -mmin -130)" ] ;;
  *)
    echo "unknown option: $1" >&2
    exit 1
    ;;
esac

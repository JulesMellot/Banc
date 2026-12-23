#!/bin/sh
# The backups of the Banc server that this depot keeps, sealed: only the
# recovery code of the admin key opens them.
#
#   banc-latest-backup           writes the most recent one to standard output
#   banc-latest-backup --list    their names, oldest first: the date they
#                                arrived, in UTC
#   banc-latest-backup <name>    writes that one
set -eu

# One folder per identity: a depot that joined again has older ones.
list() {
  find /var/lib/banc/identities -path '*/backups/*Z-*.backup' -type f |
    awk -F/ '{ print $NF "\t" $0 }' | sort
}

case "${1:-}" in
  --list) list | cut -f1 ;;
  *)
    file=$(list | awk -F'\t' -v name="${1:-}" 'name == "" || $1 == name { file = $2 } END { print file }')
    if [ -z "$file" ]; then
      echo "no such backup on this depot" >&2
      exit 1
    fi
    if [ -t 1 ]; then
      echo "send it to a file: docker exec <container> banc-latest-backup >banc.backup" >&2
      exit 1
    fi
    exec cat "$file"
    ;;
esac

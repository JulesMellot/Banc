#!/bin/sh
# Rebuilds this server from a backup of the depot, that `banc-agent backup
# open` opened on the admin's workstation. Steps: packaging/server/README.md.
# Usage: docker exec -i <container> banc-restore <server.restore
#
# Checks everything before it changes anything, and takes effect at the next
# start of the container.
set -eu

exec /usr/local/bin/banc-server --config /run/banc/banc-server.toml --restore

#!/bin/sh
# Writes the server configuration from the environment, then starts the server.
#
# BANC_DOMAIN       optional, the domain name of the server; without it, the
#                   server learns it from the request of the first admin
# BANC_PUBLIC_IP    optional, public IPv4 address for direct iroh connections;
#                   without it, agents reach the server through its relay
# BANC_IROH_PORT    optional, public UDP port that leads to UDP 443 here
# BANC_TRUSTED_PROXIES  optional, addresses or networks of the proxy in front,
#                   separated by commas, whose X-Forwarded-For is believed
# BANC_INVITE_PAGE  optional, address of the page that an invitation links to;
#                   nothing: Banc's own. `off`: invitations are banc:// links
# BANC_CACHE_QUOTA_GB  optional, disk space of the media cache, in GB; 0 or
#                   nothing: no cache
# BANC_ADDRESS_DISCOVERY  optional, the services that tell the server and the
#                   workstations their public address, separated by commas;
#                   nothing: two public ones. `off`: no direct links
# BANC_REVIEW_DISCOVERY  optional, the same for a browser that watches an export
#                   straight from the depot: STUN services; nothing: two public
#                   ones, or none if BANC_ADDRESS_DISCOVERY is set. `off`: every
#                   video goes through the server
# BANC_LOG_LEVEL    optional, error, warn, info, debug or trace
set -eu

# Pasted from a browser: https://banc.example.com/
domain=${BANC_DOMAIN:-}
domain=${domain#https://}
domain=${domain#http://}
domain=${domain%%/*}
public_ip=${BANC_PUBLIC_IP:-}
iroh_port=${BANC_IROH_PORT:-443}
trusted_proxies=${BANC_TRUSTED_PROXIES:-}
invite_page=${BANC_INVITE_PAGE:-https://julesmellot.github.io/Banc/}
cache_quota=${BANC_CACHE_QUOTA_GB:-0}
address_discovery=${BANC_ADDRESS_DISCOVERY:-}
review_discovery=${BANC_REVIEW_DISCOVERY:-}
log_level=${BANC_LOG_LEVEL:-info}

refuse() {
  echo "$1" >&2
  exit 1
}

case "$domain" in
  *[!A-Za-z0-9.-]*) refuse "BANC_DOMAIN is not a domain name: $BANC_DOMAIN" ;;
esac
case "$public_ip" in
  *[!0-9.]*) refuse "BANC_PUBLIC_IP is not an IPv4 address: $public_ip" ;;
esac
case "$iroh_port" in
  '' | *[!0-9]*) refuse "BANC_IROH_PORT is not a port: $iroh_port" ;;
esac
case "$trusted_proxies" in
  *[!0-9A-Fa-f.:/,]*) refuse "BANC_TRUSTED_PROXIES is not a list of networks: $trusted_proxies" ;;
esac
case "$invite_page" in
  *[!A-Za-z0-9.:/_~-]*) refuse "BANC_INVITE_PAGE is not an address: $invite_page" ;;
esac
case "$cache_quota" in
  *[!0-9]*) refuse "BANC_CACHE_QUOTA_GB is not a number of GB: $cache_quota" ;;
esac
case "$address_discovery" in
  *[!A-Za-z0-9.:,-]*) refuse "BANC_ADDRESS_DISCOVERY is not a list of names: $address_discovery" ;;
esac
case "$review_discovery" in
  *[!A-Za-z0-9.:,-]*) refuse "BANC_REVIEW_DISCOVERY is not a list of names: $review_discovery" ;;
esac
case "$log_level" in
  error | warn | info | debug | trace) ;;
  *) refuse "BANC_LOG_LEVEL is not a log level: $log_level" ;;
esac

public_addrs=""
# Any free port, another one at each start: what the host remembers of the
# container before, or of another program on UDP 443, cannot get in the way of
# direct links. A published port must stay the same.
iroh_listen="0.0.0.0:0"
if [ -n "$public_ip" ]; then
  iroh_listen="0.0.0.0:443"
  public_addrs="\"$public_ip:$iroh_port\""
fi

proxies=""
if [ -n "$trusted_proxies" ]; then
  proxies="\"$(echo "$trusted_proxies" | sed 's/,/", "/g')\""
fi

public_url=""
if [ -n "$domain" ]; then
  public_url="public_url = \"https://$domain\""
fi

page=""
if [ "$invite_page" != off ]; then
  page="invite_page = \"$invite_page\""
fi

config=/run/banc/banc-server.toml
cat >"$config" <<TOML
data_dir = "/var/lib/banc"
$public_url
$page

[http]
listen = "0.0.0.0:8080"
admin_ui = "/usr/share/banc/admin"
trusted_proxies = [$proxies]

[iroh]
listen = "$iroh_listen"
public_addrs = [$public_addrs]
address_discovery = "$address_discovery"

[review]
address_discovery = "$review_discovery"

# Off until banc-postgres has written its password (COMPOSE_PROFILES).
[collaboration]
postgres = "banc-postgres:5432"
relay = "/var/lib/banc-postgres/relay.sock"
password_file = "/var/lib/banc-postgres/password"
backups_dir = "/var/lib/banc-backups"
dump_request = "/var/lib/banc-backup-requests/library"

[relay]
enabled = true
listen = "127.0.0.1:3340"

[cache]
quota_gb = $cache_quota

[logs]
dir = "/var/lib/banc/logs"
level = "$log_level"
keep_days = 30
TOML

exec /usr/local/bin/banc-server --config "$config" --stderr

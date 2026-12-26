#!/usr/bin/env bash
# The video of a review link, straight from the NAS to a browser: the real
# server, two agents (a workstation that publishes an export, and the depot)
# in one home, a browser in another, between routers made of network
# namespaces. Needs Linux, nft, iproute2, Node, ffmpeg and Playwright with its
# browsers, and no right. Not in CI: see dev/direct-links.sh.
#
# Usage: PLAYWRIGHT=<folder with node_modules/playwright> dev/direct-video.sh
#        dev/direct-video.sh <case> <browser>
#
# Cases: plain       two common home routers: the video must be direct
#        changing    the viewer's router gives a port to each destination
#        nas         the same for the router of the NAS
#        blocked     UDP does not leave the viewer's network
#        lost        UDP is cut while the video plays
#        cut         the admin cuts the link while the video plays
# Browsers: chromium, firefox, webkit (which is not the player of an iPhone).
# FILM: another film than the one made here. Its length must be a minute.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
drive="$root/dev/direct-video.mjs"

# ------------------------------------------------------- one case, inside

at() { # <namespace> <command...>
  local name=$1
  shift
  ip netns exec "$name" "$@"
}
public() { # <namespace> <host number> <delay each way>
  ip link add "v_$1" type veth peer name pub
  ip link set pub netns "$1"
  ip link set "v_$1" netns inet
  ip -n inet link set "v_$1" master br0 up
  # Addresses that Banc takes for public ones. They stay in here.
  ip -n "$1" addr add "5.6.7.$2/24" dev pub
  ip -n "$1" link set pub up
  at "$1" tc qdisc add dev pub root netem delay "$3" limit 20000
  at inet tc qdisc add dev "v_$1" root netem delay "$3" limit 20000
}
home() { # <router> <host number> <network> <kind>
  local how=masquerade blocked=
  public "$1" "$2" 5ms
  ip -n "$1" link add lan type bridge
  ip -n "$1" addr add "$3.1/24" dev lan
  ip -n "$1" link set lan up
  [ "$4" = changing ] && how="masquerade fully-random"
  [ "$4" = blocked ] && blocked="meta l4proto udp drop"
  at "$1" nft -f - <<N
table ip t {
  chain post { type nat hook postrouting priority 100; ip saddr $3.0/24 oifname "pub" $how; }
  chain forw {
    type filter hook forward priority 0; policy drop
    $blocked
    ct state established,related accept
    iifname != "pub" accept
  }
  chain inp { type filter hook input priority 0; iifname "pub" meta l4proto udp drop; }
}
N
}
machine() { # <router> <machine> <network> <host number>
  ip link add "l_$2" type veth peer name eth0
  ip link set eth0 netns "$2"
  ip link set "l_$2" netns "$1"
  ip -n "$1" link set "l_$2" master lan up
  ip -n "$2" addr add "$3.$4/24" dev eth0
  ip -n "$2" link set eth0 up
  ip -n "$2" route add default via "$3.1"
}
wait_for() { # <seconds> <command...>
  local left=$(($1 * 5))
  shift
  until "$@" >/dev/null 2>&1; do
    left=$((left - 1))
    [ "$left" -gt 0 ] || { echo "FAILED: $*" >&2; exit 1; }
    sleep 0.2
  done
}

inside() { # <case> <browser> <folder of the programs> <folder of the case> <film>
  local name=$1 browser=$2 bin=$3 dir=$4 film=$5
  local nas=plain viewer=plain ns
  case $name in
    changing) viewer=changing ;;
    blocked) viewer=blocked ;;
    nas) nas=changing ;;
  esac
  mount -t tmpfs none /run
  mkdir -p /run/netns
  for ns in inet srv nat1 nat2 depot station web one two; do
    ip netns add "$ns"
    ip -n "$ns" link set lo up
    at "$ns" sysctl -qw net.ipv4.ip_forward=1 net.ipv6.conf.all.disable_ipv6=1
  done
  ip -n inet link add br0 type bridge
  ip -n inet link set br0 up
  public srv 10 10ms
  public one 53 5ms
  public two 54 5ms
  home nat1 31 192.168.1 $nas
  home nat2 32 192.168.2 $viewer
  machine nat1 depot 192.168.1 2
  machine nat1 station 192.168.1 3
  machine nat2 web 192.168.2 2
  echo "nameserver 5.6.7.53" >/run/resolv
  mount --bind /run/resolv "$(readlink -f /etc/resolv.conf)"
  echo "hosts: files dns" >/run/nss
  mount --bind /run/nss /etc/nsswitch.conf

  cat >"$dir/server.toml" <<TOML
data_dir = "$dir/server"
public_url = "http://localhost:8080"
[http]
listen = "0.0.0.0:8080"
admin_ui = "$root/ui/dist"
[iroh]
listen = "0.0.0.0:4433"
public_addrs = ["5.6.7.10:4433"]
address_discovery = "one.example"
[review]
address_discovery = "one.example, two.example"
[logs]
dir = "$dir/logs"
[relay]
listen = "127.0.0.1:3340"
TOML
  at one node "$drive" services &
  at two node "$drive" services &
  at srv "$bin/banc-server" --config "$dir/server.toml" --stderr 2>"$dir/server.log" &
  # The server is at http://localhost:8080 for everyone: Banc takes no other
  # address without TLS, and neither does a browser for WebRTC.
  for ns in depot station; do
    at "$ns" node "$drive" forward &
    mkdir -p "$dir/$ns"
    # `exec`: the number kept is the agent's own.
    (exec ip netns exec "$ns" "$bin/banc-agent" --state-dir "$dir/$ns" \
      --socket "$dir/$ns/agent.sock" --log-dir "$dir/$ns" --stderr 2>"$dir/$ns.log") &
    echo $! >"$dir/$ns.pid"
  done
  wait_for 20 test -s "$dir/server/setup-token"
  export BANC_STATE="$dir" BANC_AGENT="$bin/banc-agent" BANC_FILM="$film" BANC_CASE=$name
  export PLAYWRIGHT_BROWSERS_PATH=${PLAYWRIGHT_BROWSERS_PATH:-$HOME/.cache/ms-playwright}
  # A browser that finds nobody's settings.
  export HOME="$dir/home"
  mkdir -p "$HOME"
  at srv node "$drive" prepare
  at depot "$bin/banc-agent" --state-dir "$dir/depot" --socket "$dir/depot/agent.sock" enroll "$(cat "$dir/depot.link")" --name nas >/dev/null
  at station "$bin/banc-agent" --state-dir "$dir/station" --socket "$dir/station/agent.sock" enroll "$(cat "$dir/station.link")" --name poste >/dev/null
  local volume="$dir/volume" agent
  agent=("$bin/banc-agent" --state-dir "$dir/station" --socket "$dir/station/agent.sock" project)
  mkdir -p "$volume"
  wait_for 20 at station "${agent[@]}" create Film
  at station "${agent[@]}" sync --volume "$volume" Film >"$dir/first.log"
  mkdir -p "$volume/Film/Exports"
  # An old date: a file still being written waits for a minute.
  cp -p "$film" "$volume/Film/Exports/film.mov"
  at station "${agent[@]}" sync --volume "$volume" Film >"$dir/sync.log"
  at srv node "$drive" share
  if [ "$name" = lost ]; then
    # The page says when it plays.
    (
      until [ -e "$dir/plays" ]; do sleep 0.1; done
      at nat2 nft insert rule ip t forw meta l4proto udp drop
    ) &
  fi
  at web node "$drive" watch "$browser"
}

if [ "${1:-}" = --inside ]; then
  shift
  inside "$@"
  exit 0
fi

# --------------------------------------------------------------- outside

cd "$root"
[ -d "${PLAYWRIGHT:-}/node_modules/playwright" ] || {
  echo "PLAYWRIGHT: a folder where \`npm install playwright\` and \`npx playwright install\` were run" >&2
  exit 2
}
export PLAYWRIGHT
node=$(dirname "$(readlink -f "$(command -v node)")")
export PATH="$node:$PATH"
if [ -z "${BANC_BIN:-}" ]; then
  cargo build --quiet --release -p banc-server
  cargo build --quiet --release -p banc-agent --features viewers
  BANC_BIN=$(cargo metadata --no-deps --format-version 1 |
    sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')/release
fi
[ -s ui/dist/review/worker.js ] || (cd ui && pnpm build >/dev/null)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
film=${FILM:-$work/film.mov}
if [ -z "${FILM:-}" ]; then
  # Noise, for a rate like that of a real export: about 20 Mbit/s.
  ffmpeg -loglevel error -f lavfi -i testsrc2=size=1920x1080:rate=25 -f lavfi -i sine=440 \
    -t 60 -vf noise=alls=12:allf=t -c:v libx264 -preset veryfast -pix_fmt yuv420p \
    -b:v 20M -maxrate 24M -bufsize 24M -c:a aac "$film"
fi

one() { # <case> <browser>
  mkdir "$work/$1"
  echo "== $1, $2"
  if ! timeout "${LIMIT:-90}" unshare -Urnmpf --mount-proc --kill-child \
    bash "$0" --inside "$1" "$2" "$BANC_BIN" "$work/$1" "$film" 2>"$work/$1.err"; then
    echo "   FAILED"
    tail -n 40 "$work/$1.err" >&2
    tail -n 12 "$work/$1"/*.log >&2
    [ -z "${KEEP:-}" ] || cp "$work/$1"/*.log "$KEEP"
    failed=1
  fi
  rm -rf "${work:?}/$1"
}
failed=0
if [ $# -gt 0 ]; then
  one "$1" "${2:-chromium}"
else
  # One after the other: a browser that decodes takes the whole computer.
  for browser in chromium firefox webkit; do one plain "$browser"; done
  for name in changing nas blocked lost cut; do one "$name" chromium; done
fi
exit $failed

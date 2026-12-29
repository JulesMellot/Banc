#!/usr/bin/env bash
# Direct links with no open port, between routers made of network namespaces:
# a server behind the NAT of its host, reached by a proxy that only lets TCP
# in, two homes, and two services that tell an address. Needs Linux 6.12, nft,
# iproute2 and no right: everything lives in a user namespace and goes with
# it. Not in CI, whose machines may refuse user namespaces.
#
# Usage: dev/direct-links.sh            every case, four at a time
#        dev/direct-links.sh <case>...  these ones
# With KEEP=<folder>, what each program said stays there, and
# TOPOLOGY_LOG=banc_link=debug makes them say more.
# STATION=<program> has the workstations run another version of it.
# The programs: crates/banc-link/examples/topology.rs
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)

# ------------------------------------------------------- one case, inside

nat() { # <namespace> <network> <kind>
  local how=masquerade blocked=
  [ "$3" = changing ] && how="masquerade fully-random"
  [ "$3" = blocked ] && blocked="meta l4proto udp drop"
  at "$1" nft -f - <<N
table ip t {
  chain post { type nat hook postrouting priority 100; ip saddr $2.0/24 oifname "pub" $how; }
  chain forw {
    type filter hook forward priority 0; policy drop
    $blocked
    ct state established,related accept
    iifname != "pub" accept
    ct status dnat accept
  }
  chain inp { type filter hook input priority 0; iifname "pub" meta l4proto udp drop; }
}
N
}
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
  ip -n "$1" addr add "203.0.113.$2/24" dev pub
  ip -n "$1" link set pub up
  at "$1" tc qdisc add dev pub root netem delay "$3" limit 20000
  at inet tc qdisc add dev "v_$1" root netem delay "$3" limit 20000
}
private() { # <router> <machine> <network>
  ip link add "l_$2" type veth peer name eth0
  ip link set eth0 netns "$2"
  ip link set "l_$2" netns "$1"
  ip -n "$1" addr add "$3.1/24" dev "l_$2"
  ip -n "$1" link set "l_$2" up
  ip -n "$2" addr add "$3.2/24" dev eth0
  ip -n "$2" link set eth0 up
  ip -n "$2" route add default via "$3.1"
}

network() { # <home 1> <home 2> <host of the server>
  local name
  mount -t tmpfs none /run
  mkdir -p /run/netns
  for name in inet vps srv proxy nat1 nat2 w1 w2 one two; do
    ip netns add "$name"
    ip -n "$name" link set lo up
    at "$name" sysctl -qw net.ipv4.ip_forward=1 net.ipv6.conf.all.disable_ipv6=1
  done
  ip -n inet link add br0 type bridge
  ip -n inet link set br0 up
  public vps 10 2ms
  public proxy 20 10ms
  public nat1 31 5ms
  public nat2 32 5ms
  # On another continent, as the default ones may be.
  public one 53 50ms
  public two 54 70ms
  private vps srv 172.18.0
  # The same network in both homes, as with two boxes of one brand.
  private nat1 w1 192.168.1
  private nat2 w2 192.168.1
  nat vps 172.18.0 plain
  nat nat1 192.168.1 "$1"
  nat nat2 192.168.1 "$2"
  # The way in: the proxy, over TCP.
  at vps nft add chain ip t pre '{ type nat hook prerouting priority -100; }'
  at vps nft add rule ip t pre ip saddr 203.0.113.20 tcp dport 8080 dnat to 172.18.0.2:8080
  at proxy nft -f - <<N
table ip t {
  chain pre { type nat hook prerouting priority -100; tcp dport 80 dnat to 203.0.113.10:8080; }
  chain post { type nat hook postrouting priority 100; oifname "pub" masquerade; }
}
N
  case $3 in
    # The host has no firewall at all.
    bare) at vps nft flush chain ip t inp ;;
    # Another container has UDP 443 of the host, as the proxy of Coolify does
    # for HTTP/3: whoever sends there first is noted as talking to it.
    published)
      ip -n srv addr add 172.18.0.3/24 dev eth0
      at srv nft -f - <<N
table ip t {
  chain inp { type filter hook input priority 0; ip daddr 172.18.0.3 drop; }
}
N
      at vps nft add rule ip t pre iifname pub udp dport 443 dnat to 172.18.0.3:443
      ;;
    # Nor a recent kernel: before 6.12, a packet that nobody expects leaves a
    # trace for 30 s, and what a container sends there gets another port.
    old)
      at vps nft -f - <<N
flush chain ip t inp
flush chain ip t post
table ip t {
  set seen { type ipv4_addr . inet_service; flags dynamic,timeout; timeout 30s; }
  chain first {
    type filter hook prerouting priority -50
    iifname "pub" meta l4proto udp ct state new add @seen { ip saddr . udp sport }
  }
  chain post {
    ip saddr 172.18.0.0/24 oifname "pub" meta l4proto udp ip daddr . udp dport @seen masquerade fully-random
    ip saddr 172.18.0.0/24 oifname "pub" masquerade
  }
}
N
      ;;
  esac
}

cut_udp() { # <seconds> [<port the router gives afterwards>]
  at nat1 nft insert rule ip t forw meta l4proto udp drop
  sleep "$1"
  if [ -n "${2:-}" ]; then
    at nat1 nft flush chain ip t post
    at nat1 nft add rule ip t post ip saddr 192.168.1.0/24 oifname pub \
      meta l4proto udp masquerade to ":$2"
    at nat1 nft add rule ip t post ip saddr 192.168.1.0/24 oifname pub masquerade
  fi
  at nat1 nft delete rule ip t forw handle \
    "$(at nat1 nft -a list chain ip t forw | sed -n 's/.*udp drop # handle //p' | head -n 1)"
}

inside() { # <case> <folder> <program>
  local name=$1 dir=$2 run=$3
  local home1=plain home2=plain host=firewall asks=on to=1 lasts=8 crowd= cold= between=0
  case $name in
    bare) host=bare ;;
    old) host=old ;;
    published) host=published ;; # 443, below: the same port as the other.
    # Three workstations at the same moment, two of them in one home, as
    # after a new version of the server.
    crowd-*) host=${name#crowd-} crowd=yes lasts=12 ;;
    # The same, but the workstations wait for a server that starts, and only
    # learn from it whom to ask.
    cold-*) host=${name#cold-} crowd=yes cold=yes lasts=12 asks=later ;;
    # They had a direct link to the server that a new one replaces.
    redeploy-*) host=${name#redeploy-} crowd=yes lasts=12 asks=again ;;
    # One after the other: each one arrives while the server shows its address
    # to the one before, and does not know its own yet.
    queue-*) host=${name#queue-} crowd=yes lasts=12 asks=later between=0.7 ;;
    # They were linked to an older server, without all this, which gives its
    # place to a new one.
    update-*) host=${name#update-} crowd=yes lasts=12 asks=update ;;
    changing) home1=changing ;;
    blocked) home1=blocked lasts=12 ;;
    off) asks=off ;;
    homes) to=3 ;;
    homes-changing) to=3 home2=changing ;;
    cut) lasts=32 host=old ;;
    twice) lasts=48 ;;
  esac
  case $name in
    # As with a published port: the hardest, since the host knows it already.
    published | queue-*) export TOPOLOGY_PORT=443 ;;
  esac
  network $home1 $home2 $host
  at one "$run" service "$dir" >"$dir/$name.one" 2>&1 &
  at two "$run" service "$dir" >"$dir/$name.two" 2>&1 &
  if [ -n "$cold" ]; then
    (sleep 3 && at srv "$run" server "$dir" on) >"$dir/$name.server" 2>&1 &
  elif [ "$asks" = update ]; then
    (at srv "$run" server "$dir" before && at srv "$run" server "$dir" on) >"$dir/$name.server" 2>&1 &
  elif [ "$asks" = again ]; then
    (at srv "$run" server "$dir" first && at srv "$run" server "$dir" on) >"$dir/$name.server" 2>&1 &
  else
    at srv "$run" server "$dir" "${asks/later/on}" >"$dir/$name.server" 2>&1 &
  fi
  sleep 1.5
  if [ "$to" = 3 ]; then
    at w2 "${STATION:-$run}" station "$dir" 3 0 60 "$asks" >"$dir/$name.other" 2>&1 &
    sleep 1.5
  fi
  if [ -n "$crowd" ]; then
    at w1 "${STATION:-$run}" station "$dir" 3 1 "$lasts" "$asks" >"$dir/$name.third" 2>&1 &
    sleep "$between"
    at w2 "${STATION:-$run}" station "$dir" 4 1 "$lasts" "$asks" >"$dir/$name.other" 2>&1 &
    sleep "$between"
  fi
  at w1 "${STATION:-$run}" station "$dir" 2 "$to" "$lasts" "$asks" >"$dir/$name.said" 2>&1 &
  local station=$!
  case $name in
    cut)
      sleep 5
      cut_udp 12 61000
      ;;
    twice)
      sleep 5
      cut_udp 10
      sleep 12
      cut_udp 10
      ;;
  esac
  wait "$station" || echo "FAILED" >>"$dir/$name.said"
  # The others end with this process, the first of its namespace.
}

if [ "${1:-}" = --inside ]; then
  shift
  inside "$@"
  exit 0
fi

# --------------------------------------------------------- all the cases

cd "$root"
cargo build --quiet --release -p banc-link --example topology
program=$(cargo metadata --no-deps --format-version 1 |
  sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')/release/examples/topology
work=$(mktemp -d)
trap '[ -n "${KEEP:-}" ] && cp -r "$work" "$KEEP"; rm -rf "$work"' EXIT
"$program" cert "$work"

# expect <case>: how it must end, and how many times the way is told, which
# must see each fall and each return.
expect() {
  case $1 in
    plain | bare | old | published | crowd-* | cold-* | update-* | redeploy-* | queue-* | homes) echo "direct 2" ;;
    changing | blocked | off | homes-changing) echo "relayed 1" ;;
    cut) echo "direct 4" ;;
    twice) echo "direct 6" ;;
    *) return 1 ;;
  esac
}
# The long ones first.
cases=${*:-twice cut queue-published queue-old queue-bare queue-firewall cold-old update-published redeploy-published plain bare old published homes changing blocked off homes-changing}
for name in $cases; do
  expect "$name" >/dev/null || {
    echo "unknown case: $name" >&2
    exit 2
  }
done
for name in $cases; do
  while [ "$(jobs -pr | wc -l)" -ge 4 ]; do wait -n || true; done
  timeout 90 unshare -Urnmpf --mount-proc --kill-child bash "$0" --inside "$name" "$work" "$program" \
    >"$work/$name.log" 2>&1 &
done
wait

failed=0
for name in $cases; do
  read -r end moves <<<"$(expect "$name")"
  said="$work/$name.said"
  problem=
  grep -q "^END $end " "$said" || problem="must end $end"
  told=$(grep -cE '^[0-9.]+ (direct|relayed),' "$said" || true)
  case $name in
    cut | twice) [ "$told" = "$moves" ] ;;
    *) [ "$told" -le "$moves" ] ;; # The first one may already be direct.
  esac || problem="$problem, $told ways told instead of $moves"
  for one in third other; do
    case $name in crowd-* | cold-* | update-* | redeploy-* | queue-*) ;; *) continue ;; esac
    grep -E '^[0-9.]+ (direct|relayed),' "$work/$name.$one" | tail -n 1 | grep -q direct ||
      problem="$problem, a workstation stayed relayed"
  done
  grep -hq HTTPS "$work/$name.one" "$work/$name.two" && problem="$problem, a service was used as a relay"
  # Only ever the relay of the team.
  grep -h "own relay" "$said" "$work/$name.server" |
    grep -v 'own relay \[\]' |
    grep -qv 'Url(\?"\?http://\(203.0.113.20\|127.0.0.1:8080\)/' &&
    problem="$problem, another relay was chosen"
  echo "== $name: ${problem:-ok}"
  sed 's/^/   /' "$said" || true
  for one in third other; do
    [ -e "$work/$name.$one" ] && sed "s/^/   $one: /" "$work/$name.$one" || true
  done
  grep STOPPED "$work/$name.server" | sed 's/^/   server: /' || true
  if [ -n "$problem" ]; then
    failed=1
    tail -n 5 "$work/$name.log" "$work/$name.server" >&2 || true
  fi
done
exit $failed

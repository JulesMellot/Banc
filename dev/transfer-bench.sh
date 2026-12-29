#!/usr/bin/env bash
# Measures transfers between agents on a simulated network, without root.
# Linux only: network namespaces inside a user namespace, and `tc`.
#
#   dev/transfer-bench.sh <scenario> [<size in MB>]
#
#   lan      two sources on the reader's network, no limit on the links
#   one      the same with a single source
#   direct   two sources through the Internet, 80 Mbit/s of upload each
#   relay    one source, reached through the relay only for 12 seconds
#   cache    one source sends the file to the cache of the server and stops,
#            the reader then takes it from there
#
# Build first: cargo build --release -p banc-agent --bin banc-agent --example bench_server
# The results are in docs/measurements.md.
set -euo pipefail
cd "$(dirname "$0")/.."

if [[ ${1:-} != --inside ]]; then
    exec unshare --user --map-root-user --net --mount "$0" --inside "$@"
fi
scenario=${2:?scenario}
size=${3:-400}
bin=$PWD/target/release
mount -t tmpfs tmpfs /run
work=$(mktemp -d)
trap 'kill $(jobs -p) 2>/dev/null || true; wait 2>/dev/null || true; rm -rf "$work"' EXIT

sources=2 net=203.0.113 rate=
case $scenario in
    lan) net=192.168.77 ;;
    one) net=192.168.77 sources=1 ;;
    direct) rate=80mbit ;;
    relay) sources=1 ;;
    cache) sources=1; export BENCH_CACHE_GB=100 ;;
    *) echo "unknown scenario" >&2; exit 2 ;;
esac

# The server is node 1, the reader node 2, the sources from 3 on.
last=$((sources + 2))
ip link add br0 type bridge
ip link set br0 up
for i in $(seq 1 $last); do
    ip netns add "n$i"
    ip link add "v$i" type veth peer name eth0 netns "n$i"
    ip link set "v$i" master br0 up
    ip -n "n$i" link set lo up
    ip -n "n$i" addr add "$net.$i/24" dev eth0
    ip -n "n$i" link set eth0 up
    [[ $i == 1 ]] && continue
    # The relay is only allowed without TLS on localhost: take it there.
    ip netns exec "n$i" sh -c 'echo 1 >/proc/sys/net/ipv4/conf/all/route_localnet'
    ip netns exec "n$i" nft "add table ip relay
        add chain ip relay out { type nat hook output priority -100; }
        add chain ip relay post { type nat hook postrouting priority 100; }
        add rule ip relay out ip daddr 127.0.0.1 meta l4proto tcp dnat to $net.1
        add rule ip relay post ip daddr $net.1 ip saddr 127.0.0.1 masquerade"
done

mkfifo "$work/stdin"
BENCH_ADDRESS=$net.1 BENCH_INVITES=$((sources + 1)) \
    ip netns exec n1 "$bin/examples/bench_server" "$work/server" <"$work/stdin" >"$work/links" &
server=$!
exec 9>"$work/stdin"
until [[ $(wc -l <"$work/links") -gt $sources ]]; do
    kill -0 $server
    sleep 0.1
done
# Like the relay, the API is only allowed without TLS on localhost.
mapfile -t links < <(sed "s/$net.1/127.0.0.1/" "$work/links")

agent() { ip netns exec "n$1" "$bin/banc-agent" "${@:2}" --socket "$work/$1.sock"; }
declare -A pids
for i in $(seq 2 $last); do
    ip netns exec "n$i" "$bin/banc-agent" --state-dir "$work/$i" --log-dir "$work/log$i" \
        --socket "$work/$i.sock" >/dev/null 2>&1 &
    pids[$i]=$!
    until [[ -S $work/$i.sock ]]; do sleep 0.1; done
    agent "$i" enroll "${links[$((i - 2))]}" >/dev/null
    until agent "$i" status | grep -q '"connected"'; do sleep 0.2; done
done

server_memory() { echo "server, $1: $(grep -h "VmHWM\|VmRSS" /proc/$server/status | tr -s '\t\n ' ' ')"; }
if [[ $scenario == cache ]]; then
    # The bench removes the folder at the end: nothing of a real volume.
    agent 3 project create Bench >/dev/null
    mkdir -p "$work/volume/Bench/Audio"
    file=$work/volume/Bench/Audio/file.wav
    head -c "${size}M" /dev/urandom >"$file"
    touch -d '1 hour ago' "$file"
    server_memory "at rest"
    seconds=$SECONDS
    agent 3 project hand-over --volume "$work/volume" >"$work/out"
    tail -n 1 "$work/out"
    server_memory "received in $((SECONDS - seconds)) s"
    hash=$(agent 3 publish "$file")
    kill "${pids[3]}"
    wait "${pids[3]}" 2>/dev/null || true
    seconds=$SECONDS
    agent 2 fetch "$hash" "$work/received" >/dev/null
    cmp "$file" "$work/received"
    server_memory "sent in $((SECONDS - seconds)) s"
    echo "agent 2, peak memory: $(grep VmHWM "/proc/${pids[2]}/status" | tr -s '\t ' ' ')"
    exit
fi

head -c "${size}M" /dev/urandom >"$work/file"
for i in $(seq 3 $last); do
    hash=$(agent "$i" publish "$work/file")
    [[ -z $rate ]] || ip netns exec "n$i" tc qdisc add dev eth0 root tbf rate $rate burst 64kb latency 100ms
done
if [[ $scenario == relay ]]; then
    ip netns exec n2 tc qdisc add dev eth0 root netem rate 80mbit
    ip netns exec n3 tc qdisc add dev eth0 root netem rate 80mbit
    ip netns exec n2 nft "add table ip t; add chain ip t in { type filter hook input priority 0; }; add rule ip t in ip saddr $net.3 drop
        add chain ip t out { type filter hook output priority 0; }; add rule ip t out ip daddr $net.3 drop"
    (sleep 12; ip netns exec n2 nft delete table ip t; echo "direct path open") &
fi

# What each source sent, second by second.
sent() { ip -n "n$1" -s -j link show eth0 | grep -o '"tx":{"bytes":[0-9]*' | grep -o '[0-9]*$'; }
agent 2 fetch "$hash" "$work/received" &
fetch=$!
declare -A before
for i in $(seq 1 $last); do before[$i]=$(sent "$i"); done
second=0
while kill -0 $fetch 2>/dev/null; do
    sleep 1
    second=$((second + 1))
    line="$second s, MB/s sent by"
    for i in 1 $(seq 3 $last); do
        now=$(sent "$i")
        line+="  $i: $(((now - before[$i]) / 1000000))"
        before[$i]=$now
    done
    echo "$line"
done
wait $fetch
cmp "$work/file" "$work/received"
grep -h "verified a file\|source failed" "$work"/log2/* | sed 's/^/reader: /'
for i in $(seq 2 $last); do
    echo "agent $i, peak memory: $(grep VmHWM "/proc/${pids[$i]}/status" | tr -s '\t ' ' ')"
done
